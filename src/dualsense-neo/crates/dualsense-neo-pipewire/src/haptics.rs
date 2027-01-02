//! Milestone 3 (stretch): the DualSense's voice-coil actuators as a PipeWire sink.
//!
//! The pad's two haptic actuators are wideband voice coils - effectively small
//! speakers against the grips - driven by a **PCM waveform**, not rumble
//! amplitudes. Over Bluetooth that waveform is sub-packet `0x12`: **signed 8-bit
//! stereo at 3 kHz**, 64 B/frame (32 samples/channel × 10.667 ms, the same
//! cadence as the audio path). SAxense's `0xFE` control drives it.
//!
//! So this is just another `Audio/Sink` - "DualSense Haptics" - that takes 48 kHz
//! stereo from the graph, low-passes and decimates it 16:1 to the 3 kHz haptic
//! rate, and ships `0x12` frames. Route music to it and you feel the bass in your
//! hands. Because `0x12` rides the audio reports (`0x32`–`0x39`) that
//! `hid-playstation` never sends, there is **no kernel contention** (unlike the
//! LED / classic rumble in `0x31`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::graph;
use crate::ring;
use crate::sink::{block_shutdown_signals, paced_interval, request_realtime};
use dualsense_neo::device::Device;
use dualsense_neo_audio::encoder;
use dualsense_neo_audio::report::control as ctl;
use dualsense_neo_audio::report::{Builder, SubPacket};

const DECIM: usize = 16; // 48000 / 3000
const HAPTIC_SAMPLES_PER_FRAME: usize = 32; // 512 input / 16, per channel
/// 64 B: one 10.667 ms haptic frame, interleaved s8 stereo. Public because the
/// unified sink carries a haptic frame inside each audio report.
pub const HAPTIC_FRAME_BYTES: usize = HAPTIC_SAMPLES_PER_FRAME * 2;
/// Smallest report that holds control (9 B) + a 64 B haptics sub-packet.
const HAPTIC_REPORT_ID: u8 = 0x32;
/// The writer holds the 1 s ring near half full: ~500 ms operating latency,
/// published to the graph as ProcessLatency.
const HAPTIC_LATENCY_MS: u64 = 500;

/// Convert one report's worth of 48 kHz stereo i16 into a 3 kHz stereo s8 haptic
/// frame: a 16:1 box-average (crude low-pass + decimation) then i16→i8.
///
/// `input` is [`encoder::INPUT_INTERLEAVED_PER_FRAME`] interleaved samples.
pub fn haptic_frame(input: &[i16]) -> [u8; HAPTIC_FRAME_BYTES] {
    let mut out = [0u8; HAPTIC_FRAME_BYTES];
    for i in 0..HAPTIC_SAMPLES_PER_FRAME {
        for c in 0..encoder::CHANNELS {
            let mut sum = 0i32;
            for k in 0..DECIM {
                let idx = ((i * DECIM + k) * encoder::CHANNELS + c).min(input.len() - 1);
                sum += input[idx] as i32;
            }
            // Box-average keeps it in i16 range; >>8 maps to the s8 actuator range.
            let s8 = ((sum / DECIM as i32) >> 8).clamp(-128, 127) as i8;
            out[i * encoder::CHANNELS + c] = s8 as u8;
        }
    }
    out
}

/// Drain the ring, turning each report's worth of audio into a `0x12` haptic
/// frame, paced by ring fill (same controller as the audio sink), with the
/// same re-enterable prebuffer phase: on a drained ring, zero frames go out
/// (cadence intact, nothing buzzes) while the ring refills to target.
fn writer_loop(
    mut dev: Device,
    mut ring: ring::Consumer,
    frame_interval_us: u64,
    stop: Arc<AtomicBool>,
) -> Result<()> {
    // Same stakes as the audio writer: a preemption long enough to starve the
    // pad is felt as a haptic hiccup. Failure is fine - the buffer absorbs it.
    request_realtime();

    let target_fill = ring.capacity() / 2;
    let prebuf_limit = Duration::from_millis(HAPTIC_LATENCY_MS + 400);
    let mut prebuffering = true;
    let mut prebuf_deadline: Option<Instant> = None; // arms when data arrives

    let (mut seq, mut counter) = (0u8, 0u8);
    let mut next = Instant::now();
    let mut chunk = [0i16; encoder::INPUT_INTERLEAVED_PER_FRAME];

    while !stop.load(Ordering::Relaxed) {
        // Deadline armed on first data, not phase entry - see the audio
        // writer: an entry-relative deadline lets a resume exit short of
        // target and micro-drain (a felt stutter here).
        if prebuffering {
            if prebuf_deadline.is_none() && ring.len() > 0 {
                prebuf_deadline = Some(Instant::now() + prebuf_limit);
            }
            if ring.len() >= target_fill || prebuf_deadline.is_some_and(|d| Instant::now() >= d) {
                prebuffering = false;
                prebuf_deadline = None;
            }
        }

        chunk.fill(0); // the underrun/prebuffer default: buzz nothing
        if !prebuffering && !ring.pull(&mut chunk) {
            // Drained: rebuffer rather than limp along near-empty (see the
            // audio writer's rationale). The zero frame still goes out.
            prebuffering = true;
        }
        let frame = haptic_frame(&chunk);

        let mut b = Builder::new(HAPTIC_REPORT_ID, seq)?;
        b.push(SubPacket::Control, &ctl::variant_fe(counter))?;
        b.push(SubPacket::Haptics, &frame)?;
        dev.write_report(&b.finish())?;
        seq = seq.wrapping_add(1);
        counter = counter.wrapping_add(1);

        // Not draining while prebuffering, so there is nothing to steer.
        let interval = if prebuffering {
            frame_interval_us
        } else {
            paced_interval(frame_interval_us, ring.len(), target_fill)
        };
        next += Duration::from_micros(interval);
        match next.checked_duration_since(Instant::now()) {
            Some(d) => thread::sleep(d),
            None => next = Instant::now(),
        }
    }
    Ok(())
}

/// Start the haptics sink: register as a PipeWire `Audio/Sink` and drive the
/// actuators from whatever is routed to it. Blocks until Ctrl-C.
pub fn run(device: Option<std::path::PathBuf>) -> Result<()> {
    block_shutdown_signals();

    let dev = match &device {
        Some(p) => Device::open_path(p)?,
        None => Device::open()?,
    };
    let controller_mac = dev.uniq();

    // 1 s of 48 kHz stereo; see HAPTIC_LATENCY_MS.
    let (producer, consumer) =
        ring::with_capacity(encoder::SAMPLE_RATE as usize * encoder::CHANNELS);
    let stop = Arc::new(AtomicBool::new(false));

    println!("haptics:  registering as PipeWire Audio/Sink \"DualSense Haptics (Bluetooth)\"");
    println!("device:   {}", dev.path().display());
    println!("note:     route audio here to feel it - low-frequency content only (3 kHz)");
    println!("          (Ctrl-C to stop)");

    let writer = {
        let stop = stop.clone();
        thread::Builder::new()
            .name("ds-haptics".into())
            .spawn(move || {
                if let Err(e) = writer_loop(dev, consumer, encoder::FRAME_INTERVAL_US, stop) {
                    eprintln!("haptics writer error: {e:#}");
                    // Take the main loop down too - without a writer this node
                    // is a sink that eats audio forever.
                    crate::sink::request_shutdown();
                }
            })
            .context("spawning haptics writer thread")?
    };

    let result = graph::run(
        vec![graph::SinkSpec {
            producer,
            name: "ds-haptics".to_string(),
            desc: "DualSense Haptics (Bluetooth)".to_string(),
            latency_ms: HAPTIC_LATENCY_MS,
        }],
        Vec::new(),
        None,
        &stop,
        controller_mac,
    );

    stop.store(true, Ordering::Relaxed);
    let _ = writer.join();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn haptic_frame_is_64_bytes_and_silence_is_zero() {
        let silence = [0i16; encoder::INPUT_INTERLEAVED_PER_FRAME];
        let out = haptic_frame(&silence);
        assert_eq!(out.len(), 64);
        assert!(out.iter().all(|&b| b == 0));
    }

    #[test]
    fn full_scale_maps_to_s8_extremes() {
        // A full-scale DC-ish input should saturate the s8 output near ±127.
        let mut input = [0i16; encoder::INPUT_INTERLEAVED_PER_FRAME];
        for (i, s) in input.iter_mut().enumerate() {
            *s = if (i / encoder::CHANNELS).is_multiple_of(2) {
                i16::MAX
            } else {
                i16::MIN
            };
        }
        let out = haptic_frame(&input);
        // Each averaged block spans both MAX and MIN equally → ~0 here, so instead
        // check a constant full-scale block saturates high.
        let hi = [i16::MAX; encoder::INPUT_INTERLEAVED_PER_FRAME];
        let out_hi = haptic_frame(&hi);
        assert!(out_hi.iter().all(|&b| b as i8 == 127));
        let _ = out;
    }
}
