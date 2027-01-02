//! The unified sink: the DualSense as a full set of PipeWire nodes.
//!
//! One process, one device owner, three nodes: the speaker/headset
//! `Audio/Sink`, the haptics `Audio/Sink` and the microphone `Audio/Source`
//! (the latter two optional via `--no-haptics` / `--no-mic`). Audio and
//! haptic frames share each output report and the mic-enable bit rides the
//! control sub-packet (SPEC §3.1, combined sub-packets), which is what makes
//! one coherent seq/counter stream - and therefore one writer - mandatory.
//!
//! Threads, sharing bounded lock-free rings ([`crate::ring`]):
//!
//! - the **PipeWire data thread** runs the `process` callbacks (`RT_PROCESS`):
//!   they copy each quantum between graph and rings and touch nothing else -
//!   no locks, no allocation (the main loop thread only carries signals);
//! - the **writer thread** owns the hidraw [`Device`] and the [`Encoder`]: per
//!   tick it pulls one report's worth of audio, resamples 48→45 kHz, encodes
//!   Opus, appends the haptics frame and writes the HID report. On a brief
//!   underrun it emits silence frames rather than skipping reports, so the
//!   pad's decoder clock never stalls - and re-enters the prebuffer phase,
//!   leaving the ring untouched until the slack is rebuilt (the pacing nudge
//!   alone would take minutes to climb back from empty). After `--idle-ms`
//!   with no audio, haptics or mic capture it **pauses** the reports entirely
//!   (no Bluetooth traffic while the sink is unused), then re-sends the `0x31`
//!   routing and prebuffers on the first activity. Every `0x31` (routing, mic
//!   gate) also leaves through this thread;
//! - the **reader thread** consumes the pad's input reports on a second
//!   (unlocked) handle: mic Opus → mic ring while a client captures, and
//!   jack-detect → routing target.
//!
//! ## Clocking - three crystals, two of them handled
//!
//! There are three independent clocks: the PipeWire graph (fills the ring), the
//! writer (drains it), and the pad's DAC (consumes what we send).
//!
//! - **Graph vs writer** is closed by [`paced_interval`]: the writer steers its
//!   report interval by the ring fill level, so its *average* rate locks to the
//!   graph's. Without this the ring drifts on the ppm crystal mismatch until it
//!   under/overruns - audible as "clean for a while, then jitter."
//! - **Graph vs pad** stays **open loop**: the pad exposes no consumption signal
//!   we have found, so this residual drift lands in the pad's own (deeper) buffer
//!   rather than our ring (SPEC §4.2). It is the one term we cannot yet correct.
//!
//! PipeWire's adaptive resampler separately matches any *application* rate to our
//! sink, so the ring only ever sees a clean 48 kHz stream.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::graph;
use crate::ring;
use dualsense_neo::Target;
use dualsense_neo::control as routing; // the 0x31 SetStateData report
use dualsense_neo::device::{Device, Status};
use dualsense_neo_audio::encoder::{self, Encoder};
// report::control - the 0x11 sub-packet payloads
use dualsense_neo_audio::report::{self, Builder, SubPacket, control as ctl};

/// Default report ID: `0x35` holds one Opus frame plus control and is what the
/// only known-working speaker example uses. Same choice the `Play` command makes.
pub const DEFAULT_REPORT_ID: u8 = 0x35;

/// Default sink buffer (operating latency in ms). Overridable via `--buffer-ms`.
///
/// Hardware-calibrated 2026-07-23 (RT_PROCESS + the lock-free ring in place,
/// RTKit realtime active): 70 ms played clean, 60 ms audibly underran, so the
/// default is ~2× the measured floor - headroom for machines without realtime
/// scheduling and for load spikes. The old default was 1000: it was absorbing
/// the `process` callback being bounced through the main-loop thread, which
/// RT_PROCESS has since eliminated. Bigger = fewer underruns, more latency.
pub const DEFAULT_BUFFER_MS: u64 = 150;

/// Pause the Bluetooth reports after this long without audio, haptics or mic
/// capture. The sink stays registered (PipeWire keeps routing apps to it); the
/// writer simply stops writing `0x35` silence frames until something plays.
/// 0 disables the idle pause (continuous silence reports, the old behaviour).
pub const DEFAULT_IDLE_MS: u64 = 2000;

/// Idle polling period while reports are paused: bounds wake latency without
/// waking the CPU often (the RT process callback cannot signal a condvar).
const IDLE_POLL_INTERVAL: Duration = Duration::from_millis(5);

/// Where the sink should send audio, mirroring the `Play` command's option.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TargetSelect {
    /// Follow the jack-detect bit in the input report.
    Auto,
    Speaker,
    Headset,
}

/// Resolve the routing target from the selection and the current jack state.
///
/// The pad does not auto-route (SPEC §7.1): sub-packet `0x13` plays the speaker
/// even with headphones in, so we must pick the sub-packet ourselves.
pub fn resolve_target(select: TargetSelect, headphones_present: bool) -> Target {
    match select {
        TargetSelect::Speaker => Target::Speaker,
        TargetSelect::Headset => Target::Headset,
        TargetSelect::Auto if headphones_present => Target::Headset,
        TargetSelect::Auto => Target::Speaker,
    }
}

/// Encodes ring audio into wire-ready HID reports, one per call.
///
/// Holds the Opus encoder and the per-report sequence/counter state. Kept free of
/// any hardware or timing so the report-production logic is unit-testable; the
/// writer thread owns the [`Device`] and the clock.
pub struct ReportStream {
    enc: Encoder,
    report_id: u8,
    seq: u8,
    counter: u8,
    underruns: u64,
    reports: u64,
    /// Declick state: whether the last produced chunk ended in silence, and
    /// the final L/R samples it ended on (the value a fade-out starts from).
    silent_out: bool,
    last_out: [i16; encoder::CHANNELS],
}

/// One produced report plus whether it was a silence (underrun) frame.
pub struct Produced {
    pub bytes: Vec<u8>,
    pub underrun: bool,
}

/// Declick fade length: ~5 ms at 48 kHz, per channel.
///
/// Players pause and resume mid-waveform (mpv's PipeWire output does exactly
/// this) and rely on the sink to declick; hardware sinks do. Without it the
/// speaker is hit with a step - measured on the pad as an onset transient up
/// to ~3.5× the tone peak, audible as a pop/stutter at pause and resume. A
/// 5 ms ramp is far below perception but spreads the step's energy away from
/// the audible click.
const FADE_FRAMES: usize = 240;

/// Trailing all-zero frames needed to call a mid-chunk cut a *cut* (rather
/// than a zero-crossing that happens to land on frame boundaries). 8 frames =
/// 16 consecutive zero samples: real audio essentially never does that.
const MIN_CUT_RUN: usize = 8;

impl ReportStream {
    pub fn new(report_id: u8) -> Result<Self> {
        Ok(Self {
            enc: Encoder::new()?,
            report_id,
            seq: 0,
            counter: 0,
            underruns: 0,
            reports: 0,
            silent_out: true, // nothing sent yet: the first audio fades in
            last_out: [0; encoder::CHANNELS],
        })
    }

    pub fn underruns(&self) -> u64 {
        self.underruns
    }

    pub fn reports(&self) -> u64 {
        self.reports
    }

    /// Produce the next report, routed to `target`.
    ///
    /// Pulls one frame from `ring`; on a short read encodes silence so the report
    /// cadence - and thus the pad's decoder clock - is never interrupted.
    pub fn next(
        &mut self,
        ring: &mut ring::Consumer,
        target: Target,
        haptics: Option<&[u8; crate::haptics::HAPTIC_FRAME_BYTES]>,
        mic: bool,
    ) -> Result<Produced> {
        let mut chunk = [0i16; encoder::INPUT_INTERLEAVED_PER_FRAME];
        let underrun = !ring.pull(&mut chunk);
        if underrun {
            self.underruns += 1;
            chunk.fill(0);
        }
        self.declick(&mut chunk);
        self.produce(&chunk, target, underrun, haptics, mic)
    }

    /// A silence report that leaves the ring untouched.
    ///
    /// Used while prebuffering: the cadence to the pad continues (its decoder
    /// clock never stalls) while the ring is left alone to fill at the graph's
    /// full rate. Deliberately not counted as an underrun - it is the recovery
    /// from one, not another instance of it.
    pub fn next_silence(
        &mut self,
        target: Target,
        haptics: Option<&[u8; crate::haptics::HAPTIC_FRAME_BYTES]>,
        mic: bool,
    ) -> Result<Produced> {
        let mut chunk = [0i16; encoder::INPUT_INTERLEAVED_PER_FRAME];
        self.declick(&mut chunk); // lays the fade-out tail if audio just cut
        self.produce(&chunk, target, false, haptics, mic)
    }

    /// Smooth silence↔audio boundaries so the speaker never sees a step.
    ///
    /// Every outgoing chunk passes through here. Audio returning after silence
    /// is ramped in from its first non-zero frame; audio cutting to silence
    /// (a client pausing mid-waveform, an underrun, a mid-chunk cut from the
    /// graph mixing to zeros) gets a synthesized ramp from the last sent
    /// samples down to zero. Measured on hardware: the raw step excites the
    /// pad's speaker to ~3.5× the signal peak - the audible pause/resume pop.
    fn declick(&mut self, chunk: &mut [i16; encoder::INPUT_INTERLEAVED_PER_FRAME]) {
        const C: usize = encoder::CHANNELS;
        let frames = chunk.len() / C;
        // Locate the first and last frames carrying signal before any edits.
        let (mut first, mut last) = (None, 0usize);
        for f in 0..frames {
            if (0..C).any(|c| chunk[f * C + c] != 0) {
                if first.is_none() {
                    first = Some(f);
                }
                last = f;
            }
        }

        let Some(first_nz) = first else {
            // All-silent chunk. If audio was flowing, its last chunk ended on
            // an arbitrary sample: lay a fade-out tail from that value here.
            if !self.silent_out {
                for f in 0..FADE_FRAMES.min(frames) {
                    let g = (FADE_FRAMES - f) as i32;
                    for c in 0..C {
                        chunk[f * C + c] =
                            ((self.last_out[c] as i32 * g) / FADE_FRAMES as i32) as i16;
                    }
                }
                self.silent_out = true;
            }
            self.last_out = [0; C];
            return;
        };

        if self.silent_out {
            // Audio (re)starting after established silence: ramp in from the
            // first non-zero frame. Clients resume mid-waveform; without this
            // the first sample is a step.
            for (k, f) in (first_nz..(first_nz + FADE_FRAMES).min(frames)).enumerate() {
                for c in 0..C {
                    chunk[f * C + c] =
                        ((chunk[f * C + c] as i32 * k as i32) / FADE_FRAMES as i32) as i16;
                }
            }
        }

        let last_nz = last;
        if frames - 1 - last_nz >= MIN_CUT_RUN {
            // Audio cut mid-chunk (enough trailing zeros to rule out a mere
            // zero-crossing): fade the cut value into the trailing silence.
            let v: [i16; C] = [chunk[last_nz * C], chunk[last_nz * C + 1]];
            for (k, f) in ((last_nz + 1)..(last_nz + 1 + FADE_FRAMES).min(frames)).enumerate() {
                let g = (FADE_FRAMES.saturating_sub(1 + k)) as i32;
                for c in 0..C {
                    chunk[f * C + c] = ((v[c] as i32 * g) / FADE_FRAMES as i32) as i16;
                }
            }
            self.silent_out = true;
            self.last_out = [0; C];
        } else {
            self.silent_out = false;
            self.last_out = [chunk[(frames - 1) * C], chunk[(frames - 1) * C + 1]];
        }
    }

    /// Resample, encode and frame one report from `chunk`.
    ///
    /// `haptics` appends a `0x12` frame after the audio sub-packet; `mic` sets
    /// bit 0 of the control mask (`variant_fe_mic`), asking the pad to stream
    /// its microphone back. Control + one Opus frame + one haptic frame is
    /// 277 B of sub-packets - it still fits report `0x35` (330 B available),
    /// and keeping control+audio first leaves the known-working audio stream
    /// as a byte-identical prefix (SPEC §3: sub-packet order).
    fn produce(
        &mut self,
        chunk: &[i16],
        target: Target,
        underrun: bool,
        haptics: Option<&[u8; crate::haptics::HAPTIC_FRAME_BYTES]>,
        mic: bool,
    ) -> Result<Produced> {
        // 512 input samples/ch → exactly 480 output frames at the 45 kHz DAC rate.
        let step = encoder::SAMPLE_RATE as f64 / encoder::DAC_RATE as f64;
        let mut pcm = encoder::resample_stereo_n(chunk, step, encoder::FRAME_SAMPLES);
        if target == Target::Speaker {
            downmix_stereo_to_mono(&mut pcm);
        }
        let opus = self.enc.encode(&pcm)?;

        let mut b = Builder::new(self.report_id, self.seq)?;
        let control_payload = if mic {
            ctl::variant_fe_mic(self.counter)
        } else {
            ctl::variant_fe(self.counter)
        };
        b.push(SubPacket::Control, &control_payload)?;
        b.push(report::sub_packet(target), opus)?;
        if let Some(frame) = haptics {
            b.push(SubPacket::Haptics, frame)?;
        }
        let bytes = b.finish();

        self.seq = self.seq.wrapping_add(1);
        self.counter = self.counter.wrapping_add(1); // 0xFE variant steps by 1
        self.reports += 1;
        Ok(Produced { bytes, underrun })
    }
}

/// Mix each stereo frame to mono and duplicate it on both channels.
///
/// The controller's internal-speaker path is `X-X-R` (control.rs `PATH_SPEAKER`,
/// kernel comment: "Mute HP and route R channel to SP"): only the **right**
/// channel reaches the mono transducer. Sending `(L+R)/2` on both channels makes
/// the speaker play the full stereo mix instead of dropping left-panned sounds;
/// the headset path (`L-R-X`) is left untouched stereo.
fn downmix_stereo_to_mono(pcm: &mut [i16]) {
    for frame in pcm.chunks_exact_mut(encoder::CHANNELS) {
        let mix = ((frame[0] as i32 + frame[1] as i32) / 2) as i16;
        frame[0] = mix;
        frame[1] = mix;
    }
}

/// Shared, lock-free view of the currently selected routing target.
///
/// The jack-follow thread writes it; the writer thread reads it each tick and
/// re-sends the `0x31` routing report when it changes.
struct SharedTarget(AtomicU8);

impl SharedTarget {
    const SPEAKER: u8 = 0;
    const HEADSET: u8 = 1;

    fn new(t: Target) -> Self {
        Self(AtomicU8::new(Self::encode(t)))
    }

    fn encode(t: Target) -> u8 {
        match t {
            Target::Speaker => Self::SPEAKER,
            Target::Headset => Self::HEADSET,
        }
    }

    fn load(&self) -> Target {
        match self.0.load(Ordering::Relaxed) {
            Self::HEADSET => Target::Headset,
            _ => Target::Speaker,
        }
    }

    fn store(&self, t: Target) {
        self.0.store(Self::encode(t), Ordering::Relaxed);
    }
}

/// Runtime knobs for the writer thread.
#[derive(Copy, Clone, Debug)]
pub struct WriterConfig {
    pub report_id: u8,
    pub volume: u8,
    pub pre_gain: u8,
    pub select: TargetSelect,
    pub frame_interval_us: u64,
    pub buffer_ms: u64,
    /// Idle pause threshold in ms (0 = never pause the reports).
    pub idle_ms: u64,
    /// Expose the microphone source node (mic streams only while captured).
    pub mic: bool,
    /// Expose the haptics sink node (frames ride the audio reports).
    pub haptics: bool,
}

/// Shared, lock-free view of the hardware microphone mute state.
///
/// The kernel `hid-playstation` driver owns the physical mute button, the mute
/// gate and the mute LED. Over Bluetooth it reports the current state in the
/// input report (`status[1]` bit 2, MIC_MUTE); the reader mirrors it here and
/// the writer only enables microphone capture while it is open.
struct SharedMuted(AtomicBool);

impl SharedMuted {
    fn new(muted: bool) -> Self {
        Self(AtomicBool::new(muted))
    }

    fn load(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    fn store(&self, muted: bool) {
        self.0.store(muted, Ordering::Relaxed);
    }
}

/// Fixed Opus frame length inside the 78-byte mic-unique 0x31 report:
/// 3 header bytes + 71 Opus bytes + 4 trailing bytes.
const MIC_OPUS_SIZE: usize = 71;

/// The `0x31` routing report for the current jack target.
///
/// Writer-owned: the single-writer invariant means every `0x31` goes through
/// here. Uses `routing_audio` so the microphone mute gate and LED stay under
/// the kernel's control (physical mute button works as expected).
fn routing_for(cfg: &WriterConfig, target: Target, mic_select: u8) -> Result<Vec<u8>> {
    routing::routing_audio(0, target, cfg.volume, cfg.pre_gain, mic_select)
}

/// Whether the writer should pause the reports now: nothing to send (no audio
/// in the ring, no haptics, no mic capture), the idle gate is enabled, and the
/// sink has been quiet for at least `idle_ms`.
pub(crate) fn should_enter_idle(
    busy: bool,
    empty_since: Option<Instant>,
    idle_ms: u64,
) -> bool {
    !busy
        && idle_ms > 0
        && empty_since.is_some_and(|since| since.elapsed() >= Duration::from_millis(idle_ms))
}

/// One haptics tick: the audio prebuffer's little sibling.
///
/// Pull once the ring holds `target` samples; on a drained ring go back to
/// waiting (zero frames out - a fine resting state for actuators, so no
/// deadline machinery is needed). The haptics producer runs on the same graph
/// clock as the audio producer, so the audio pacing serves both rings.
fn haptic_tick(
    h: &mut ring::Consumer,
    streaming: &mut bool,
    target: usize,
) -> [u8; crate::haptics::HAPTIC_FRAME_BYTES] {
    let mut chunk = [0i16; encoder::INPUT_INTERLEAVED_PER_FRAME];
    if !*streaming && h.len() >= target {
        *streaming = true;
    }
    if *streaming && !h.pull(&mut chunk) {
        *streaming = false; // drained: rest until the ring refills
    }
    crate::haptics::haptic_frame(&chunk)
}

/// Drain the rings to the controller until `stop` is set.
///
/// Owns the [`Device`] outright - the single writer: audio, haptics and every
/// `0x31` (routing, mic gate) leave through this thread, which is what keeps
/// seq/counter streams coherent. Audio streaming is preceded by a prebuffer
/// phase (silence out, ring left to fill) which a drained ring **re-enters**;
/// while streaming, the report interval is steered by ring fill
/// ([`paced_interval`]) so the writer's average rate tracks the PipeWire
/// graph's instead of free-running - a fixed interval drifts into
/// under/overrun over minutes because the two clocks are independent crystals
/// (SPEC §4.2).
fn writer_loop(
    mut dev: Device,
    mut ring: ring::Consumer,
    mut haptics: Option<ring::Consumer>,
    mic_internal_active: Arc<AtomicBool>,
    mic_headset_active: Arc<AtomicBool>,
    muted: Arc<SharedMuted>,
    cfg: WriterConfig,
    target: Arc<SharedTarget>,
    stop: Arc<AtomicBool>,
) -> Result<()> {
    // Try for realtime priority so this thread is not preempted long enough to
    // starve the pad. Failure is fine - the buffer then has to absorb the stalls.
    request_realtime();

    let mut stream = ReportStream::new(cfg.report_id)?;

    let mut active = target.load();
    let mut mic_on = false;
    // Route micro matérielle (bits 0-1 de audio_control) : pilotée par la
    // source PipeWire réellement capturée (interne vs casque).
    let mut mic_select = routing::MIC_SELECT_AUTO;
    let mut last_mic_select = routing::MIC_SELECT_AUTO;
    dev.write_report(&routing_for(&cfg, active, mic_select)?)
        .context("sending the initial 0x31 routing report")?;

    let hap_target = haptics.as_ref().map(|h| h.capacity() / 2).unwrap_or(0);
    let mut hap_streaming = false;

    let nominal_us = cfg.frame_interval_us;
    let target_fill = ring.capacity() / 2;

    // Prebuffer horizon: bounded, so a slow-feeding application still starts
    // (just with less slack).
    let prebuf_limit = Duration::from_millis(cfg.buffer_ms + 400);

    // The writer starts in - and on a drained ring **re-enters** - a prebuffer
    // phase: it keeps ticking and sends *silence* (the pad's decoder cadence
    // never breaks) but leaves the ring untouched so it refills at the graph's
    // full rate, reaching target in ~buffer_ms. Without this, restoring the
    // slack after an underrun would fall to the pacing nudge alone, whose
    // ±200 µs clamp takes minutes to climb back - all of it spent glitch-prone
    // and near-empty.
    let mut prebuffering = true;
    let mut prebuf_deadline: Option<Instant> = None; // arms when data arrives

    let mut in_overflow = false;
    let mut last_overflow = Instant::now();
    let mut dropped_prev = 0usize;
    let mut stalls = 0u64;
    let mut worst_stall = Duration::ZERO;
    let mut rebuffers = 0u64;
    let mut streamed_any = false; // real audio sent since the last prebuffer
    let mut next = Instant::now();
    // Idle pause: when the sink has had no audio/haptics/mic for `idle_ms`, stop
    // writing reports altogether (no Bluetooth traffic for an unused sink).
    let mut empty_since: Option<Instant> = None;
    let mut idle = false;

    while !stop.load(Ordering::Relaxed) {
        // The reader thread may have re-routed us (jack change), or the
        // selected capture source changed (internal/headset mic); re-arm the
        // routing control report if so.
        let want = target.load();
        let want_int = mic_internal_active.load(Ordering::Relaxed);
        let want_hd = mic_headset_active.load(Ordering::Relaxed);
        let next_mic_select = match (want_int, want_hd) {
            (true, false) => routing::MIC_SELECT_INTERNAL,
            (false, true) => routing::MIC_SELECT_EXTERNAL,
            (true, true) => last_mic_select,
            (false, false) => routing::MIC_SELECT_AUTO,
        };
        if next_mic_select != routing::MIC_SELECT_AUTO {
            last_mic_select = next_mic_select;
        }
        let mut rearm = false;
        if want != active {
            active = want;
            rearm = true;
        }
        if next_mic_select != mic_select {
            mic_select = next_mic_select;
            if mic_select != routing::MIC_SELECT_AUTO || last_mic_select != routing::MIC_SELECT_AUTO {
                rearm = true;
            }
        }
        if rearm {
            dev.write_report(&routing_for(&cfg, active, mic_select)?)
                .context("re-sending 0x31 after a jack/mic route change")?;
        }

        // Microphone capture: demand-gated by a capture stream AND by the
        // hardware mute state owned by hid-playstation (physical mute button).
        // Only the 0x11 control bit 0 changes; the mute gate/LED are never
        // written here.
        let want_mic = cfg.mic && (want_int || want_hd) && !muted.load();
        if want_mic != mic_on {
            mic_on = want_mic;
            eprintln!(
                "note: microphone {}",
                if mic_on {
                    "capture on (a client is capturing and the hardware mute is open)"
                } else if muted.load() {
                    "capture paused (hardware muted by the controller button)"
                } else {
                    "capture off (idle)"
                }
            );
        }

        // Idle gate: pause every write once the sink has been quiet for
        // `idle_ms`. A client playing into the sink (or the haptics sink)
        // fills the ring from the RT callback without waking us, so while
        // paused we poll cheaply; the first activity re-arms routing and
        // re-enters the normal prebuffer phase.
        let busy = ring.len() > 0
            || haptics.as_ref().is_some_and(|h| h.len() > 0)
            || want_mic;
        if idle {
            if !busy {
                thread::sleep(IDLE_POLL_INTERVAL);
                next = Instant::now();
                continue;
            }
            idle = false;
            prebuffering = true;
            prebuf_deadline = None;
            streamed_any = false;
            empty_since = None;
            next = Instant::now();
            dev.write_report(&routing_for(&cfg, active, mic_select)?)
                .context("re-arming audio routing when waking from idle")?;
            eprintln!("note: stream active - resuming reports");
        } else if !busy {
            empty_since.get_or_insert_with(Instant::now);
        } else {
            empty_since = None;
        }
        if !idle && should_enter_idle(busy, empty_since, cfg.idle_ms) {
            idle = true;
            prebuffering = true;
            prebuf_deadline = None;
            streamed_any = false;
            empty_since = None;
            next = Instant::now();
            eprintln!(
                "note: stream idle - pausing Bluetooth reports (no audio for {} ms)",
                cfg.idle_ms
            );
            continue;
        }

        // One haptic frame per report when the haptics node exists; zero
        // frames buzz nothing.
        let hap_frame = haptics
            .as_mut()
            .map(|h| haptic_tick(h, &mut hap_streaming, hap_target));

        // Leave prebuffer when the slack is restored, or at the bounded
        // deadline so a slow feeder still plays. The deadline arms when data
        // *first arrives*, not when the phase was entered: measured from entry,
        // a resume landing mid-pause inherits a partly spent window, exits
        // short of target and micro-drains - audible as a subtle stutter right
        // at resume. While the ring stays empty there is no deadline at all:
        // the writer holds silence instead of cycling through pointless
        // one-tick "streaming" phases (which also polluted the underrun stat).
        if prebuffering {
            if prebuf_deadline.is_none() && ring.len() > 0 {
                prebuf_deadline = Some(Instant::now() + prebuf_limit);
            }
            if ring.len() >= target_fill || prebuf_deadline.is_some_and(|d| Instant::now() >= d) {
                eprintln!(
                    "note: prebuffered {} ms of audio - streaming",
                    (ring.len() * 1000) / (encoder::SAMPLE_RATE as usize * encoder::CHANNELS)
                );
                prebuffering = false;
                prebuf_deadline = None;
            }
        }
        let produced = if prebuffering {
            stream.next_silence(active, hap_frame.as_ref(), mic_on)?
        } else {
            stream.next(&mut ring, active, hap_frame.as_ref(), mic_on)?
        };
        let write_start = Instant::now();
        dev.write_report(&produced.bytes)?;
        let write_took = write_start.elapsed();
        if write_took > Duration::from_millis(20) {
            // A single report is ~10 ms of audio; a write that blocks far longer
            // than that is the Bluetooth link backing up, not us. This is the
            // clearest tell of a link-side stall vs a producer underrun.
            eprintln!(
                "note: hidraw write blocked {} ms (Bluetooth link congestion)",
                write_took.as_millis()
            );
        }

        // A drained ring means the producer paused, stopped or stalled: go back
        // to prebuffering rather than limping along near-empty, where every
        // scheduling hiccup is audible. Log only when real audio was flowing.
        if !prebuffering && produced.underrun {
            if streamed_any {
                rebuffers += 1;
                eprintln!("note: ring drained - rebuffering (application paused or behind?)");
                streamed_any = false;
            }
            prebuffering = true; // the deadline re-arms when data returns
        } else if !prebuffering {
            streamed_any = true;
        }

        // Overflow edge: the ring dropping samples means we could not drain
        // fast enough - the tell-tale of a writer stall (the pad starves at the
        // same time, which our ring metrics otherwise cannot see). An episode
        // ends only after a clean second: overflow arrives in bursts (one per
        // graph quantum, not per writer tick), and resetting on any quiet tick
        // would log every burst as a fresh episode.
        let dropped_now = ring.dropped();
        if dropped_now > dropped_prev {
            if !in_overflow {
                eprintln!("note: ring overflow - writer behind, dropping newest");
                in_overflow = true;
            }
            last_overflow = Instant::now();
        } else if in_overflow && last_overflow.elapsed() > Duration::from_secs(1) {
            in_overflow = false;
        }
        dropped_prev = dropped_now;

        // Steer the interval by ring fill so the writer's average rate tracks the
        // graph's, instead of free-running and drifting into under/overrun.
        // While prebuffering the ring is not being drained, so there is nothing
        // to steer - tick at nominal.
        let interval = if prebuffering {
            nominal_us
        } else {
            paced_interval(nominal_us, ring.len(), target_fill)
        };
        next += Duration::from_micros(interval);
        let now = Instant::now();
        if now >= next {
            // Fell behind: this thread was preempted (no realtime priority), which
            // starves the pad - the audible "big" glitch. Log it and resync rather
            // than firing catch-up reports that would overrun the pad.
            let late = now - next;
            if late > Duration::from_millis(25) {
                stalls += 1;
                worst_stall = worst_stall.max(late);
                eprintln!(
                    "note: writer fell {} ms behind (link congestion or preemption)",
                    late.as_millis()
                );
            }
            next = now;
        } else {
            thread::sleep(next - now);
        }
    }

    // Stop asking the pad for microphone audio (clear 0x11 bit 0). The
    // hardware mute gate/LED stay untouched - hid-playstation owns them.
    if mic_on
        && let Ok(p) = stream.next_silence(active, None, false)
    {
        let _ = dev.write_report(&p.bytes);
    }

    println!(
        "\nwriter stopped: {} reports, {} ring-underruns, {} rebuffers, \
         {} stalls (worst {} ms), {} samples dropped, {} buffered",
        stream.reports(),
        stream.underruns(),
        rebuffers,
        stalls,
        worst_stall.as_millis(),
        ring.dropped(),
        ring.len()
    );
    Ok(())
}

/// Request realtime (SCHED_FIFO) scheduling for the calling thread.
///
/// Glitches that are *not* ring underruns come from this thread being preempted
/// long enough to starve the pad's buffer. We try direct `SCHED_FIFO` first (works
/// with an `RLIMIT_RTPRIO` ceiling or `CAP_SYS_NICE`); a systemd *user* service
/// usually has neither - `LimitRTPRIO=` there is capped by the login session's
/// hard limit, which is 0 on most desktops - so we fall back to **RTKit**, the
/// D-Bus service PipeWire itself uses to get realtime with no `limits.conf` edits.
/// Failure is logged, not fatal; the buffer then absorbs the stalls.
pub(crate) fn request_realtime() {
    const PRIORITY: i32 = 20;
    if set_fifo_direct(PRIORITY) {
        eprintln!("writer: realtime scheduling (SCHED_FIFO {PRIORITY}) enabled");
        return;
    }
    match request_realtime_via_rtkit(PRIORITY) {
        Ok(()) => eprintln!("writer: realtime scheduling via RTKit (priority {PRIORITY}) enabled"),
        Err(e) => eprintln!(
            "writer: no realtime priority ({e:#}); normal scheduling, the buffer absorbs stalls"
        ),
    }
}

/// Set `SCHED_FIFO` directly. Succeeds only with an `RLIMIT_RTPRIO` grant or
/// `CAP_SYS_NICE`.
fn set_fifo_direct(priority: i32) -> bool {
    // SAFETY: a standard POSIX scheduler call targeting our own thread.
    unsafe {
        let param = libc::sched_param {
            sched_priority: priority,
        };
        libc::pthread_setschedparam(libc::pthread_self(), libc::SCHED_FIFO, &param) == 0
    }
}

/// Ask `rtkit-daemon` to make the calling thread realtime - how PipeWire gets RT
/// under a normal user session with no `RLIMIT_RTPRIO` grant.
fn request_realtime_via_rtkit(priority: i32) -> Result<()> {
    // RTKit refuses (or later demotes) a thread whose RLIMIT_RTTIME is unbounded:
    // an RT thread that burns more than this much CPU without blocking gets SIGXCPU.
    // Our ~100 Hz writer sleeps every ~10 ms, so 200 ms is never approached.
    // SAFETY: setrlimit on our own process with a valid struct.
    let rlimit_ok = unsafe {
        let lim = libc::rlimit {
            rlim_cur: 200_000,
            rlim_max: 200_000,
        };
        libc::setrlimit(libc::RLIMIT_RTTIME, &lim) == 0
    };
    if !rlimit_ok {
        // Not fatal, but the likeliest cause of the refusal that follows.
        eprintln!("note: setting RLIMIT_RTTIME failed; RTKit will likely refuse realtime");
    }
    // RTKit keys on the kernel thread id, not the pthread handle.
    // SAFETY: gettid has no memory effects and cannot fail.
    let tid = unsafe { libc::syscall(libc::SYS_gettid) } as u64;

    let conn = zbus::blocking::Connection::system().context("connecting to the system D-Bus")?;
    conn.call_method(
        Some("org.freedesktop.RealtimeKit1"),
        "/org/freedesktop/RealtimeKit1",
        Some("org.freedesktop.RealtimeKit1"),
        "MakeThreadRealtime",
        &(tid, priority as u32),
    )
    .context("RTKit MakeThreadRealtime")?;
    Ok(())
}

/// The pacer's authority: the most it will move the interval off nominal.
/// ~2 % of the 10.667 ms nominal - hundreds of times any real ppm mismatch,
/// yet small enough to stay inaudible during the initial settle.
pub(crate) const MAX_ADJ_US: i64 = 200;

/// Nudge the report interval to hold the ring near `target` fill.
///
/// The writer and the PipeWire graph run on independent crystals, so a *fixed*
/// interval lets the ring level drift until it under- or overruns - the "clean
/// for a while, then jitter" failure. Steering the interval by the fill error
/// locks the writer's average rate to the graph's, holding the level and
/// absorbing the ppm mismatch (the residual graph-vs-pad drift then lives in the
/// pad's own deeper buffer, which we cannot observe).
///
/// The gain is deliberately gentle: correcting a ~200 ppm drift needs only a
/// sub-microsecond average nudge, so in steady state the interval barely moves
/// (well under 1 %, inaudible); it only approaches the clamp during the initial
/// settle or a large transient.
pub(crate) fn paced_interval(nominal_us: u64, fill: usize, target: usize) -> u64 {
    const GAIN_DIV: i64 = 256; // 1 µs of correction per 256 samples of error
    let err = fill as i64 - target as i64; // >0 = too full → drain faster
    let adj = (err / GAIN_DIV).clamp(-MAX_ADJ_US, MAX_ADJ_US);
    (nominal_us as i64 - adj).max(1000) as u64
}

/// Vrai si l'erreur (y compris enveloppée par anyhow) est une interruption
/// signal (EINTR) : lecture à retenter, ce n'est pas une panne du micro.
fn est_interrompue(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::Interrupted)
    })
}

/// Consume the pad's ~478 Hz input-report stream: decode mic Opus into the
/// mic ring (only while a client captures) and follow the jack from the
/// gamepad-state reports.
///
/// One blocking reader replaces the old 2 Hz jack poll - jack changes now
/// land within a couple of milliseconds. Uses its own **unlocked** read
/// handle so it never contends with the writer's fd (and never conflicts
/// with our own exclusive flock). Mic frames start at report byte 3
/// (SPEC §7); gamepad-state vs mic-audio is bit 1 of report byte 1.
fn reader_loop(
    mut dev: Device,
    mut mic_internal: Option<ring::Producer>,
    mut mic_headset: Option<ring::Producer>,
    mic_internal_active: Arc<AtomicBool>,
    mic_headset_active: Arc<AtomicBool>,
    muted: Arc<SharedMuted>,
    select: TargetSelect,
    target: Arc<SharedTarget>,
    stop: Arc<AtomicBool>,
    initial_mic: bool,
    mic_status_tx: Option<pipewire::channel::Sender<bool>>,
) -> Result<()> {
    let mut headset_mic = initial_mic;
    let mut dec = opus::Decoder::new(encoder::SAMPLE_RATE, opus::Channels::Mono)
        .context("reader: no Opus decoder")?;
    let mut decbuf = vec![0i16; 5760];
    let mut inbuf = [0u8; 256];

    while !stop.load(Ordering::Relaxed) {
        // Blocking, but the pad streams continuously so this wakes in ~2 ms;
        // `stop` is therefore observed promptly. Ne jamais sortir en silence
        // sur une erreur de lecture (une seule EINTR tuait le décodeur micro
        // pour de bon : sink actif, source ds-mic à zéro jusqu'au redémarrage) :
        // EINTR se retente, toute autre erreur est propagée pour que le daemon
        // relance le sink.
        let n = match dev.read_input(&mut inbuf) {
            Ok(n) => n,
            Err(e) if est_interrompue(&e) => continue,
            Err(e) => {
                return Err(e.context("reader: hidraw read failed"));
            }
        };
        if n == 0 {
            anyhow::bail!("reader: hidraw EOF (device gone)");
        }
        if inbuf[0] != 0x31 {
            continue;
        }
        if (inbuf[1] >> 1) & 1 == 1 {
            // Mic-audio report. Decode only while at least one source is being
            // captured: after the gate closes a few frames may still arrive,
            // and pushing them would smear stale audio into the next capture.
            let want_int = mic_internal_active.load(Ordering::Relaxed);
            let want_hd = mic_headset_active.load(Ordering::Relaxed);
            if (want_int || want_hd)
                && !muted.load()
                && n >= 3 + MIC_OPUS_SIZE
                && let Ok(got) = dec.decode(&inbuf[3..3 + MIC_OPUS_SIZE], &mut decbuf, false)
            {
                if want_int
                    && let Some(ring) = mic_internal.as_mut()
                {
                    ring.push(&decbuf[..got]);
                }
                if want_hd
                    && let Some(ring) = mic_headset.as_mut()
                {
                    ring.push(&decbuf[..got]);
                }
            }
        } else if let Some(s) = Status::from_report(&inbuf[..n]) {
            target.store(resolve_target(select, s.headphones));
            muted.store(s.mic_muted);
            if s.mic != headset_mic {
                headset_mic = s.mic;
                if let Some(tx) = &mic_status_tx {
                    let _ = tx.send(s.mic);
                }
            }
        }
    }
    Ok(())
}

/// Start the unified sink: register the audio sink plus (by default) the
/// haptics sink and the microphone source, and stream to the pad.
///
/// Blocks until interrupted (Ctrl-C). Spawns the writer thread (which owns
/// the hidraw node - the single writer) and a reader thread (mic capture +
/// jack follow on an unlocked second handle); the PipeWire main loop then
/// runs on the calling thread.
pub fn run(
    cfg: WriterConfig,
    device: Option<std::path::PathBuf>,
    node_name: Option<String>,
    node_desc: Option<String>,
) -> Result<()> {
    // Block SIGINT/SIGTERM in this thread *before* spawning any others, so the
    // worker threads inherit the blocked mask and PipeWire's signalfd (installed
    // below, on this thread's loop) is the sole consumer. Without this the signal
    // is delivered to whichever thread has it unblocked and kills the process at
    // its default disposition - so Ctrl-C never reaches the clean shutdown path.
    block_shutdown_signals();

    // Seed routing from the current jack state using the writer's own handle.
    let mut wdev = match &device {
        Some(p) => Device::open_path(p)?,
        None => Device::open()?,
    };
    // The reader thread reopens the same node (unlocked) later, after `wdev`
    // has moved into the writer thread.
    let reader_path = wdev.path().to_path_buf();
    let controller_mac = wdev.uniq();
    let initial_status = wdev.status()?;
    let initial = resolve_target(cfg.select, initial_status.headphones);
    let target = Arc::new(SharedTarget::new(initial));
    let muted = Arc::new(SharedMuted::new(initial_status.mic_muted));
    let initial_mic = initial_status.mic;
    // Canal lecteur -> boucle PipeWire : ajout/retrait de la source casque
    // quand le micro casque est branché/débranché (sans couper le sink audio).
    let (mic_status_tx, mic_status_rx) = pipewire::channel::channel::<bool>();

    // The controller holds the ring near half full, so `buffer_ms` of audio is the
    // operating latency and there is ~`buffer_ms` of slack each way to absorb
    // producer (graph) jitter before an underrun. Bigger = fewer underruns, more
    // latency (`--buffer-ms`).
    let fill = encoder::SAMPLE_RATE as usize * encoder::CHANNELS * cfg.buffer_ms as usize / 1000;
    let (producer, consumer) = ring::with_capacity(fill * 2);
    // The haptics ring mirrors the audio ring's size: both producers run on
    // the same graph clock and both consumers on the same writer tick, so
    // equal targets keep sound and touch time-aligned.
    let (hap_pair, hap_consumer) = if cfg.haptics {
        let (p, c) = ring::with_capacity(fill * 2);
        (Some(p), Some(c))
    } else {
        (None, None)
    };
    // ~1 s of 48 kHz mono of mic slack par source (interne toujours, casque
    // quand le micro casque est détecté).
    let (mic_internal_prod, mic_internal_cons) = if cfg.mic {
        let (p, c) = ring::with_capacity(encoder::SAMPLE_RATE as usize);
        (Some(p), Some(c))
    } else {
        (None, None)
    };
    let (mic_headset_prod, mic_headset_cons) = if cfg.mic {
        let (p, c) = ring::with_capacity(encoder::SAMPLE_RATE as usize);
        (Some(p), Some(c))
    } else {
        (None, None)
    };
    // Set by the graph while a client captures each source; le writer en déduit
    // le routage micro matériel (interne/casque) et la gate du micro.
    let mic_internal_active = Arc::new(AtomicBool::new(false));
    let mic_headset_active = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));

    let name = node_name.as_deref().unwrap_or("dualsense-neo");
    let desc = node_desc.as_deref().unwrap_or("DualSense (Bluetooth)");

    println!("sink:     registering as PipeWire Audio/Sink \"{desc}\" (node.name={name})");
    if cfg.haptics {
        println!("haptics:  registering as PipeWire Audio/Sink \"DualSense Haptics (Bluetooth)\"");
    }
    if cfg.mic {
        println!("mic:      registering as PipeWire Audio/Source \"DualSense Internal Microphone (Bluetooth)\"");
        if initial_mic {
            println!("mic:      headset mic detected - registering \"DualSense Headset Microphone (Bluetooth)\"");
        }
        println!("          (mic runs only while a client captures; its LED blinks in firmware)");
    }
    println!("device:   {}", wdev.path().display());
    println!(
        "routing:  {initial:?}{}",
        match cfg.select {
            TargetSelect::Auto => " (auto, follows the jack)",
            _ => "",
        }
    );
    println!("interval: {} us  (Ctrl-C to stop)", cfg.frame_interval_us);
    // The pacer can only steer ±MAX_ADJ_US around the configured interval; an
    // interval further than that from the true frame period cannot be
    // corrected and *guarantees* a steady drift into under/overrun.
    if cfg.frame_interval_us.abs_diff(encoder::FRAME_INTERVAL_US) > MAX_ADJ_US as u64 {
        eprintln!(
            "warning: --frame-interval-us {} is more than {} us from the nominal {} - \
             beyond the pacer's authority, expect steady under/overrun",
            cfg.frame_interval_us,
            MAX_ADJ_US,
            encoder::FRAME_INTERVAL_US
        );
    }

    let writer = {
        let target = target.clone();
        let stop = stop.clone();
        let mic_internal_active = mic_internal_active.clone();
        let mic_headset_active = mic_headset_active.clone();
        let muted = muted.clone();
        thread::Builder::new()
            .name("ds-writer".into())
            .spawn(move || {
                if let Err(e) = writer_loop(
                    wdev,
                    consumer,
                    hap_consumer,
                    mic_internal_active,
                    mic_headset_active,
                    muted,
                    cfg,
                    target,
                    stop,
                ) {
                    eprintln!("writer thread error: {e:#}");
                    // Take the main loop down too - without a writer this node
                    // is a sink that eats audio forever.
                    request_shutdown();
                }
            })
            .context("spawning writer thread")?
    };

    // The reader serves the mic and jack-follow; skip it only when neither is
    // wanted (fixed routing target and --no-mic).
    let reader = if cfg.mic || cfg.select == TargetSelect::Auto {
        // Unlocked: the writer's handle holds the exclusive flock, and a
        // second locked open from our own process would collide with it.
        match Device::open_path_unlocked(&reader_path) {
            Ok(rdev) => {
                let target = target.clone();
                let stop = stop.clone();
                let mic_internal_active = mic_internal_active.clone();
                let mic_headset_active = mic_headset_active.clone();
                let muted = muted.clone();
                Some(
                    thread::Builder::new()
                        .name("ds-reader".into())
                        .spawn(move || {
                            if let Err(e) = reader_loop(
                                rdev,
                                mic_internal_prod,
                                mic_headset_prod,
                                mic_internal_active,
                                mic_headset_active,
                                muted,
                                cfg.select,
                                target,
                                stop,
                                initial_mic,
                                if cfg.mic { Some(mic_status_tx) } else { None },
                            ) {
                                eprintln!("reader thread error: {e:#}");
                                // Sans reader, la source ds-mic ne sortirait que
                                // du silence : relancer le sink (le daemon le
                                // respawn) plutôt que rester muet pour toujours.
                                request_shutdown();
                            }
                        })
                        .context("spawning reader thread")?,
                )
            }
            Err(e) => {
                eprintln!("mic + jack-follow disabled (second hidraw handle failed): {e:#}");
                None
            }
        }
    } else {
        None
    };

    let mut sinks = vec![graph::SinkSpec {
        producer,
        name: name.to_string(),
        desc: desc.to_string(),
        latency_ms: cfg.buffer_ms,
    }];
    if let Some(hp) = hap_pair {
        sinks.push(graph::SinkSpec {
            producer: hp,
            name: "ds-haptics".to_string(),
            desc: "DualSense Haptics (Bluetooth)".to_string(),
            latency_ms: cfg.buffer_ms,
        });
    }
    let mut sources = Vec::new();
    let mut dynamic_source = None;
    if let (Some(int_c), Some(hd_c)) = (mic_internal_cons, mic_headset_cons) {
        sources.push(graph::SourceSpec {
            consumer: Arc::new(std::sync::Mutex::new(int_c)),
            active: mic_internal_active.clone(),
            name: "ds-mic".to_string(),
            desc: "DualSense Internal Microphone (Bluetooth)".to_string(),
        });
        dynamic_source = Some(graph::DynamicSource {
            spec: graph::SourceSpec {
                consumer: Arc::new(std::sync::Mutex::new(hd_c)),
                active: mic_headset_active.clone(),
                name: "ds-mic-headset".to_string(),
                desc: "DualSense Headset Microphone (Bluetooth)".to_string(),
            },
            rx: mic_status_rx,
            initial_present: initial_mic,
        });
    }

    let result = graph::run(sinks, sources, dynamic_source, &stop, controller_mac);

    stop.store(true, Ordering::Relaxed);
    let _ = writer.join();
    if let Some(r) = reader {
        let _ = r.join();
    }
    result
}

/// Shut the process down as if Ctrl-C'd: raise a process-directed SIGINT for
/// the PipeWire loop's signalfd to consume, quitting the main loop cleanly.
///
/// Worker threads call this when they die of a fatal error (typically ENODEV
/// when the pad drops). Without it the main loop keeps advertising a node
/// whose device thread is gone - a sink that eats audio forever, silently.
/// SIGINT must be process-directed (`kill`, not `raise`): a thread-directed
/// signal stays pending on the worker thread, where no signalfd ever reads it.
pub(crate) fn request_shutdown() {
    // SAFETY: kill(2) on our own pid with a signal every thread blocks and the
    // main loop's signalfd consumes (see block_shutdown_signals).
    unsafe {
        libc::kill(libc::getpid(), libc::SIGINT);
    }
}

/// Block SIGINT and SIGTERM process-wide so PipeWire's signalfd can own them.
///
/// Must run before spawning worker threads: the mask is inherited, and signalfd
/// only delivers a signal that is blocked in every thread - otherwise the default
/// disposition (terminate) races the loop handler. Shared with the capture source.
pub(crate) fn block_shutdown_signals() {
    // SAFETY: standard libc signal-mask calls on a zeroed sigset_t.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dualsense_neo_audio::report::report_size;

    #[test]
    fn interrupted_hidraw_read_is_retried_not_fatal() {
        let interrupted = anyhow::Context::context(
            Result::<(), std::io::Error>::Err(std::io::Error::from(
                std::io::ErrorKind::Interrupted,
            )),
            "reading input reports",
        )
        .unwrap_err();
        assert!(est_interrompue(&interrupted));
        let other = anyhow::Context::context(
            Result::<(), std::io::Error>::Err(std::io::Error::from(std::io::ErrorKind::Other)),
            "reading input reports",
        )
        .unwrap_err();
        assert!(!est_interrompue(&other));
    }

    #[test]
    fn idle_gate_needs_quiet_time_and_can_be_disabled() {
        let old = Instant::now()
            .checked_sub(Duration::from_secs(3))
            .expect("monotonic clock has 3 s of history");
        assert!(should_enter_idle(false, Some(old), 2000));
        assert!(!should_enter_idle(true, Some(old), 2000), "activity keeps it awake");
        assert!(!should_enter_idle(false, Some(Instant::now()), 2000));
        assert!(!should_enter_idle(false, None, 2000));
        assert!(!should_enter_idle(false, Some(old), 0), "0 disables idle");
    }

    #[test]
    fn speaker_downmix_keeps_left_only_content_on_right_channel() {
        // Frame 1 : L seul (panné à gauche), frame 2 : stéréo asymétrique.
        let mut pcm = [10_000i16, 0, 4_000, 8_000, -3_000, 1_000];
        downmix_stereo_to_mono(&mut pcm);
        assert_eq!(pcm, [5_000, 5_000, 6_000, 6_000, -1_000, -1_000]);
        // Le canal droit seul suffit désormais (chemin X-X-R du haut-parleur).
        assert!(pcm.chunks_exact(2).all(|f| f[0] == f[1]));
        // Taille impaire : la trame incomplète reste intacte.
        let mut odd = [7i16, 9, 11];
        downmix_stereo_to_mono(&mut odd);
        assert_eq!(odd, [8, 8, 11]);
    }

    #[test]
    fn resolve_target_honours_explicit_and_auto() {
        assert_eq!(resolve_target(TargetSelect::Speaker, true), Target::Speaker);
        assert_eq!(
            resolve_target(TargetSelect::Headset, false),
            Target::Headset
        );
        assert_eq!(resolve_target(TargetSelect::Auto, true), Target::Headset);
        assert_eq!(resolve_target(TargetSelect::Auto, false), Target::Speaker);
    }

    #[test]
    fn report_stream_emits_wire_sized_reports() {
        let mut rs = ReportStream::new(0x35).unwrap();
        let (mut prod, mut cons) = ring::with_capacity(encoder::INPUT_INTERLEAVED_PER_FRAME * 4);
        // A real signal, not silence: exercises the full encode path.
        let frame: Vec<i16> = (0..encoder::INPUT_INTERLEAVED_PER_FRAME)
            .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
            .collect();
        prod.push(&frame);
        let p = rs.next(&mut cons, Target::Headset, None, false).unwrap();
        assert!(!p.underrun);
        assert_eq!(p.bytes.len(), report_size(0x35).unwrap());
        // Header carries the headset sub-packet ID (0x16 | sized).
        assert_eq!(p.bytes[11], SubPacket::Headset as u8 | 0x80);
    }

    #[test]
    fn empty_ring_yields_a_silence_frame_not_a_stall() {
        let mut rs = ReportStream::new(0x35).unwrap();
        let (_prod, mut cons) = ring::with_capacity(encoder::INPUT_INTERLEAVED_PER_FRAME);
        let p = rs.next(&mut cons, Target::Speaker, None, false).unwrap();
        assert!(p.underrun, "no audio available");
        // Still a complete, valid-sized report so the cadence never breaks.
        assert_eq!(p.bytes.len(), report_size(0x35).unwrap());
        assert_eq!(rs.underruns(), 1);
        assert_eq!(p.bytes[11], SubPacket::Speaker as u8 | 0x80);
    }

    fn loud_chunk(v: i16) -> [i16; encoder::INPUT_INTERLEAVED_PER_FRAME] {
        [v; encoder::INPUT_INTERLEAVED_PER_FRAME]
    }

    /// The unified report: control + audio + haptics all fit 0x35, with
    /// control+audio staying a byte-identical prefix of the audio-only layout.
    #[test]
    fn combined_report_carries_audio_and_haptics() {
        let (_p, mut cons) = ring::with_capacity(1);
        let hap = [0x42u8; crate::haptics::HAPTIC_FRAME_BYTES];

        let mut plain = ReportStream::new(0x35).unwrap();
        let a = plain.next(&mut cons, Target::Speaker, None, false).unwrap();
        let mut combi = ReportStream::new(0x35).unwrap();
        let b = combi
            .next(&mut cons, Target::Speaker, Some(&hap), false)
            .unwrap();

        assert_eq!(a.bytes.len(), report_size(0x35).unwrap());
        assert_eq!(b.bytes.len(), report_size(0x35).unwrap());
        // Identical prefix through control + audio (bytes 0..213)...
        assert_eq!(a.bytes[..213], b.bytes[..213], "known-working prefix");
        // ...then the haptics sub-packet: 0x12|sized, len 64, payload.
        assert_eq!(b.bytes[213], 0x12 | 0x80);
        assert_eq!(b.bytes[214], 64);
        assert!(b.bytes[215..279].iter().all(|&x| x == 0x42));
        // The plain report has zero padding there instead.
        assert!(a.bytes[213..279].iter().all(|&x| x == 0));
    }

    /// The mic-enable request is bit 0 of the control mask, nothing else.
    #[test]
    fn mic_flag_flips_only_the_control_mask() {
        let (_p, mut cons) = ring::with_capacity(1);
        let mut off = ReportStream::new(0x35).unwrap();
        let a = off.next(&mut cons, Target::Speaker, None, false).unwrap();
        let mut on = ReportStream::new(0x35).unwrap();
        let b = on.next(&mut cons, Target::Speaker, None, true).unwrap();
        // Control payload starts at byte 4 (id, seq, hdr, len); mask is first.
        assert_eq!(a.bytes[4], 0xFE);
        assert_eq!(b.bytes[4], 0xFF, "bit 0 = mic enable");
        // Everything else in the control + audio region matches (CRC differs).
        assert_eq!(a.bytes[5..213], b.bytes[5..213]);
    }

    /// Steady audio passes through the declicker untouched.
    #[test]
    fn declick_leaves_steady_audio_alone() {
        let mut rs = ReportStream::new(0x35).unwrap();
        let mut a = loud_chunk(1000);
        rs.declick(&mut a); // first chunk after start: fades in...
        let mut b = loud_chunk(1000);
        rs.declick(&mut b); // ...second chunk is steady
        assert_eq!(b, loud_chunk(1000), "steady chunk must be bit-identical");
    }

    /// Audio arriving after silence ramps in instead of stepping.
    #[test]
    fn declick_fades_audio_in_after_silence() {
        let mut rs = ReportStream::new(0x35).unwrap();
        let mut chunk = loud_chunk(10000);
        rs.declick(&mut chunk);
        assert_eq!(chunk[0], 0, "fade starts from zero");
        assert!(chunk[100] < 5000, "still ramping at frame 50");
        assert_eq!(
            chunk[encoder::INPUT_INTERLEAVED_PER_FRAME - 1],
            10000,
            "full level by chunk end"
        );
    }

    /// A cut to silence gets a synthesized fade-out from the last sent value.
    #[test]
    fn declick_fades_out_into_silence() {
        let mut rs = ReportStream::new(0x35).unwrap();
        let mut a = loud_chunk(10000);
        rs.declick(&mut a);
        let mut b = loud_chunk(10000);
        rs.declick(&mut b); // established, ends at 10000
        let mut s = [0i16; encoder::INPUT_INTERLEAVED_PER_FRAME];
        rs.declick(&mut s);
        assert!(s[0] > 9000, "fade-out starts near the cut value");
        assert!(s[200] < s[0], "decaying");
        assert_eq!(s[FADE_FRAMES * 2 + 2], 0, "silent after the fade");
        // A further silence chunk stays pure silence.
        let mut s2 = [0i16; encoder::INPUT_INTERLEAVED_PER_FRAME];
        rs.declick(&mut s2);
        assert!(s2.iter().all(|&v| v == 0));
    }

    /// A zero-crossing landing on a frame boundary is not mistaken for a cut.
    #[test]
    fn declick_ignores_ordinary_zero_crossings() {
        let mut rs = ReportStream::new(0x35).unwrap();
        let mut a = loud_chunk(1000);
        rs.declick(&mut a);
        let mut b = loud_chunk(1000);
        // a few zero frames at the tail, fewer than MIN_CUT_RUN
        for v in b[encoder::INPUT_INTERLEAVED_PER_FRAME - 4..].iter_mut() {
            *v = 0;
        }
        let before = b;
        rs.declick(&mut b);
        assert_eq!(b, before, "short zero run must pass through untouched");
        // and the next full chunk is treated as continuing audio (no fade-in)
        let mut c = loud_chunk(1000);
        rs.declick(&mut c);
        assert_eq!(c, loud_chunk(1000));
    }

    /// The prebuffer phase depends on both halves of this: the ring must keep
    /// filling (nothing consumed) and the stats must not read as an underrun.
    #[test]
    fn next_silence_leaves_the_ring_alone_and_counts_no_underrun() {
        let mut rs = ReportStream::new(0x35).unwrap();
        let (mut prod, cons) = ring::with_capacity(encoder::INPUT_INTERLEAVED_PER_FRAME * 4);
        prod.push(&[7i16; encoder::INPUT_INTERLEAVED_PER_FRAME]);
        let p = rs.next_silence(Target::Speaker, None, false).unwrap();
        assert!(!p.underrun);
        assert_eq!(rs.underruns(), 0);
        assert_eq!(
            cons.len(),
            encoder::INPUT_INTERLEAVED_PER_FRAME,
            "prebuffer silence must not consume the filling ring"
        );
        // Still a complete, wire-sized report so the cadence never breaks.
        assert_eq!(p.bytes.len(), report_size(0x35).unwrap());
    }

    #[test]
    fn paced_interval_steers_toward_target_fill() {
        let nominal = 10_667;
        let target = 24_000;
        // At target: no correction.
        assert_eq!(paced_interval(nominal, target, target), nominal);
        // Too full → shorter interval (drain faster).
        assert!(paced_interval(nominal, target + 5_000, target) < nominal);
        // Too empty → longer interval (let it refill).
        assert!(paced_interval(nominal, target - 5_000, target) > nominal);
        // Correction is clamped and gentle: never more than ~2 % off nominal.
        let extreme = paced_interval(nominal, 0, target);
        assert!(extreme >= nominal - 200 && extreme <= nominal + 200);
        assert_eq!(
            paced_interval(nominal, usize::MAX / 2, target),
            nominal - 200
        );
        // Small steady-state error barely moves the interval (inaudible).
        assert_eq!(paced_interval(nominal, target + 128, target), nominal); // 128/256 → 0 µs
    }

    #[test]
    fn seq_and_counter_advance_per_report() {
        let mut rs = ReportStream::new(0x35).unwrap();
        let (_prod, mut cons) = ring::with_capacity(1);
        let a = rs.next(&mut cons, Target::Speaker, None, false).unwrap(); // underrun, seq 0
        let b = rs.next(&mut cons, Target::Speaker, None, false).unwrap(); // underrun, seq 1
        assert_eq!(a.bytes[1], 0x00, "seq 0 in high nibble");
        assert_eq!(b.bytes[1], 0x10, "seq 1 in high nibble");
        assert_eq!(rs.reports(), 2);
    }
}
