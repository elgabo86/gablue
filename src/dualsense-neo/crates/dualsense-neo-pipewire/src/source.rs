//! Milestone 3: expose the DualSense microphone as a PipeWire `Audio/Source`.
//!
//! The mirror image of the sink. A **reader thread** owns the hidraw node: it
//! keeps the mic enabled (a mic-flagged `0x11` control plus an unmuted `0x31`,
//! re-asserted ~10×/s since the enable latches but we want it robust), reads the
//! mic-audio `0x31` reports, decodes their 48 kHz mono Opus frames and pushes the
//! PCM into a ring. A PipeWire **`Audio/Source`** fills the graph from that ring
//! (silence on underrun), so the pad appears as a normal microphone.
//!
//! Two caveats, both documented in SPEC §7:
//! - the pad's mute LED **blinks in firmware while capturing** and cannot be
//!   suppressed (§7.0);
//! - while capturing, `hid-playstation` misreads the mic reports as battery,
//!   producing **harmless false low-battery alerts** (changelog 2026-07-22).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::graph;
use crate::ring;
use dualsense_neo::Target;
use dualsense_neo::control;
use dualsense_neo::device::Device;
use dualsense_neo_audio::encoder::{self, Encoder};
use dualsense_neo_audio::report::{self, SubPacket};

/// Mic audio is 48 kHz mono - frame-counted at exactly 100 frames/s × 480
/// samples on hardware (SPEC §7), so no resampling is needed on the way in.
const MIC_RATE: u32 = encoder::SAMPLE_RATE;
/// Fixed Opus frame length inside the 78-byte mic-unique 0x31 report:
/// 3 header bytes + 71 Opus bytes + 4 trailing bytes.
const MIC_OPUS_SIZE: usize = 71;
/// Output report used to carry the mic-enable control (one Opus frame + control).
const ENABLE_REPORT_ID: u8 = 0x35;

/// Own the hidraw node: keep the mic enabled and push decoded PCM into `ring`.
fn reader_loop(mut dev: Device, mut ring: ring::Producer, stop: Arc<AtomicBool>) -> Result<()> {
    // Unmute the mic and set its volume. The LED is left to firmware - it blinks
    // while live regardless of what we command (SPEC §7.0).
    dev.write_report(&control::routing_audio(
        0,
        Target::Speaker,
        0,
        2, // pre-gain: keep the probe-era byte
        control::MIC_SELECT_AUTO,
    )?)
    .context("sending the mic-enable 0x31 report")?;

    let mut enc = Encoder::new()?;
    let silence = enc.encode(&[0i16; encoder::FRAME_INTERLEAVED])?.to_vec();
    let mut dec = opus::Decoder::new(MIC_RATE, opus::Channels::Mono)?;
    let mut decbuf = vec![0i16; 5760];
    let mut inbuf = [0u8; 256];

    let (mut seq, mut counter) = (0u8, 0u8);
    // Fire the first enable immediately.
    let mut last_enable = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);
    let mut frames = 0u64;

    while !stop.load(Ordering::Relaxed) {
        // Keep the mic enabled: a mic-flagged 0x11 + silence out, ~10×/s.
        if last_enable.elapsed() >= Duration::from_millis(100) {
            let mut b = report::Builder::new(ENABLE_REPORT_ID, seq)?;
            b.push(
                SubPacket::Control,
                &report::control::variant_fe_mic(counter),
            )?;
            b.push(SubPacket::Speaker, &silence)?;
            dev.write_report(&b.finish())?;
            seq = seq.wrapping_add(1);
            counter = counter.wrapping_add(1);
            last_enable = Instant::now();
        }

        // Blocking read; input streams at ~478 Hz so this returns in ~2 ms.
        let n = dev.read_input(&mut inbuf)?;
        if n >= 3 + MIC_OPUS_SIZE
            && inbuf[0] == 0x31
            && (inbuf[1] >> 1) & 1 == 1
            && let Ok(got) = dec.decode(&inbuf[3..3 + MIC_OPUS_SIZE], &mut decbuf, false)
        {
            ring.push(&decbuf[..got]);
            frames += 1;
        }
    }

    // Disable the mic cleanly: a mic-off `0x11` (0xFE family) then re-mute via
    // `0x31`. Just stopping is not enough - the enable latches (SPEC §7).
    if let Ok(mut b) = report::Builder::new(ENABLE_REPORT_ID, seq) {
        let _ = b.push(SubPacket::Control, &report::control::variant_fe(counter));
        let _ = b.push(SubPacket::Speaker, &silence);
        let _ = dev.write_report(&b.finish());
    }
    let _ = dev.write_report(&control::routing_audio(
        0,
        Target::Speaker,
        0,
        2, // pre-gain: keep the probe-era byte
        control::MIC_SELECT_AUTO,
    )?);
    println!("\ncapture stopped: {frames} mic frames decoded");
    Ok(())
}

/// Start the capture source: register as a PipeWire `Audio/Source` and stream the
/// pad's microphone. Blocks until interrupted (Ctrl-C).
pub fn run(device: Option<std::path::PathBuf>) -> Result<()> {
    crate::sink::block_shutdown_signals();

    let mut dev = match &device {
        Some(p) => Device::open_path(p)?,
        None => Device::open()?,
    };
    let initial_mic = dev.status()?.mic;
    let controller_mac = dev.uniq();
    let desc = graph::mic_description(initial_mic);

    // ~1 s of 48 kHz mono of slack.
    let (producer, consumer) = ring::with_capacity(MIC_RATE as usize);
    let stop = Arc::new(AtomicBool::new(false));

    println!("source:   registering as PipeWire Audio/Source \"{desc}\"");
    println!("device:   {}", dev.path().display());
    println!("note:     the pad's mute LED blinks while capturing (firmware, cannot suppress),");
    println!("          and hid-playstation may raise false low-battery alerts (both harmless)");
    println!("          (Ctrl-C to stop)");

    let reader = {
        let stop = stop.clone();
        thread::Builder::new()
            .name("ds-reader".into())
            .spawn(move || {
                if let Err(e) = reader_loop(dev, producer, stop) {
                    eprintln!("reader thread error: {e:#}");
                    // Take the main loop down too - without a reader this node
                    // is a microphone that only ever produces silence.
                    crate::sink::request_shutdown();
                }
            })
            .context("spawning reader thread")?
    };

    let result = graph::run(
        vec![],
        vec![graph::SourceSpec {
            consumer: Arc::new(Mutex::new(consumer)),
            // Standalone mode captures unconditionally (the reader keeps the
            // mic enabled the whole time), so the activity flag is unused.
            active: Arc::new(AtomicBool::new(true)),
            name: "ds-mic".to_string(),
            desc: desc.to_string(),
        }],
        None,
        &stop,
        controller_mac,
    );

    stop.store(true, Ordering::Relaxed);
    let _ = reader.join();
    result
}
