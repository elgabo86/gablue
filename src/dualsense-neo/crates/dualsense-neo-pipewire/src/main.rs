//! `dualsense-neo` - stream audio to a DualSense over Bluetooth.
//!
//! Milestone 1: play a WAV file. See SPEC.md for the wire format and for what is
//! still unknown; the pacing flag exists precisely because open question 2 is
//! unresolved.

mod daemon;
mod graph;
mod haptics;
mod ring;
mod sink;
mod source;

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};

use dualsense_neo::Target;
use dualsense_neo::device::Device;
use dualsense_neo::{control, device};
use dualsense_neo_audio::encoder::{self, Encoder};
use dualsense_neo_audio::report::{self, SubPacket};

#[derive(Parser)]
#[command(
    name = "dualsense-neo",
    about = "Stream audio to a DualSense over Bluetooth"
)]
struct Cli {
    /// hidraw node to use. Default: auto-detect the Bluetooth DualSense.
    #[arg(long, global = true)]
    device: Option<std::path::PathBuf>,

    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show the detected controller.
    Find,
    /// Encode->decode a test tone locally and measure distortion.
    ///
    /// No hardware involved. Isolates our resampler and Opus settings from
    /// anything the controller or the Bluetooth link may be doing.
    Selftest {
        #[arg(long, default_value_t = 440.0)]
        freq: f64,
        #[arg(long, default_value_t = 0.8)]
        amplitude: f64,
        #[arg(long, default_value_t = 10.0)]
        seconds: f64,
    },
    /// Play a 48 kHz 16-bit WAV file.
    Play {
        file: std::path::PathBuf,

        /// Where to send the audio.
        #[arg(long, value_enum, default_value_t = TargetArg::Auto)]
        target: TargetArg,

        /// Volume, 0-255, scaled into each path's documented range.
        #[arg(long, default_value_t = 255)]
        volume: u8,

        /// Microseconds between reports.
        ///
        /// Each report carries 10 ms of Opus, so 10000 is the nominal value.
        /// The reference implementations use 10667 instead, which underfeeds by
        /// 6.7 %. Both cannot be right - this flag exists so the question can be
        /// settled by ear rather than by argument (SPEC.md risk item 2).
        #[arg(long, default_value_t = encoder::FRAME_INTERVAL_US)]
        frame_interval_us: u64,

        /// Output report ID. Default picks the smallest that fits.
        #[arg(long, value_parser = parse_u8_maybe_hex)]
        report: Option<u8>,

        /// AudioBufferLength, only used by the 7e control variant (16-127).
        #[arg(long, default_value_t = report::control::DEFAULT_BUFFER_LEN)]
        buffer_len: u8,

        /// Skip resampling to the controller's 45000 Hz DAC rate.
        ///
        /// Without compensation audio plays 6.25 % flat (a semitone) because the
        /// pad stretches each 480-sample frame over 10.667 ms. Use this to
        /// reproduce the prior art's behaviour.
        #[arg(long)]
        no_pitch_fix: bool,

        /// How much to advance the 0x11 counter byte per report.
        ///
        /// Diagnostic. The counter is a u8, so step 1 wraps every 256 reports
        /// and step 2 every 128. If glitches track the wrap period, the counter
        /// is implicated rather than the pacing (SPEC.md risk item 9).
        /// 0 holds it constant.
        #[arg(long)]
        counter_step: Option<u8>,

        /// Skip the 0x31 routing report entirely.
        ///
        /// HeadsetPlayMusic never sends one, so this reproduces it exactly. If
        /// audio works only with this flag, our routing report is the problem.
        #[arg(long)]
        no_routing: bool,

        /// Which 0x11 control payload to send.
        ///
        /// `fe` is what the only known-working speaker example uses; `7e` is
        /// DS5Dongle's. They differ in mask, length and counter step, and the
        /// meaning of the fields is still unknown (SPEC.md risk item 1).
        #[arg(long, value_enum, default_value_t = ControlVariant::Fe)]
        control: ControlVariant,
    },
    /// Register as a PipeWire Audio/Sink and stream whatever the system plays.
    ///
    /// Milestone 2: the daemon appears in `wpctl`/`pavucontrol` as an output
    /// device. PipeWire matches any application's rate to ours; the pad-side
    /// clock stays open-loop (SPEC §4.2). Ctrl-C to stop.
    Sink {
        /// Where to send the audio.
        #[arg(long, value_enum, default_value_t = TargetArg::Auto)]
        target: TargetArg,

        /// Volume, 0-255, scaled into each path's documented range.
        #[arg(long, default_value_t = 255)]
        volume: u8,

        /// Speaker pre-amp gain, 0-7. Default 5 is the loudest clean value (6 distorts
        /// the lows at full volume). No effect on the headset jack.
        #[arg(long, default_value_t = control::SPEAKER_PRE_GAIN, value_parser = clap::value_parser!(u8).range(0..=7))]
        pre_gain: u8,

        /// Output report ID. Default is 0x35 (one Opus frame + control).
        #[arg(long, value_parser = parse_u8_maybe_hex, default_value_t = sink::DEFAULT_REPORT_ID)]
        report: u8,

        /// Microseconds between reports (nominal 10.667 ms at the 45 kHz DAC).
        #[arg(long, default_value_t = encoder::FRAME_INTERVAL_US)]
        frame_interval_us: u64,

        /// Ring-buffer / operating latency in ms. Raise if you hear underruns (the
        /// graph starving the sink); costs that much latency. Default 150 (~2x the
        /// hardware-measured floor). Below 10 ms the ring cannot hold one frame.
        #[arg(long, default_value_t = sink::DEFAULT_BUFFER_MS, value_parser = clap::value_parser!(u64).range(10..=60_000))]
        buffer_ms: u64,

        /// Pause the Bluetooth reports after this many ms without audio, haptics
        /// or mic capture (0 = never pause: continuous silence reports). While
        /// paused the sink stays registered in PipeWire and resumes on playback.
        #[arg(long, default_value_t = sink::DEFAULT_IDLE_MS, value_parser = clap::value_parser!(u64).range(0..=600_000))]
        idle_ms: u64,

        /// Override the PipeWire node.name (e.g. to impersonate the USB DualSense
        /// speaker so a game routes to us). Default: "dualsense-neo".
        #[arg(long)]
        node_name: Option<String>,

        /// Override the PipeWire node.description. Default: "DualSense (Bluetooth)".
        #[arg(long)]
        node_desc: Option<String>,

        /// Do not expose the microphone source node.
        #[arg(long)]
        no_mic: bool,

        /// Do not expose the haptics sink node.
        #[arg(long)]
        no_haptics: bool,
    },
    /// Milestone 3 ground-truth probe for microphone capture.
    ///
    /// Enables the mic and classifies incoming `0x31` reports into gamepad-state
    /// vs mic-audio (bit 1 of report byte 1), decoding the mic Opus frames. Also
    /// drives the mute LED and the mic gate independently, to test whether the
    /// light truthfully reflects the mic.
    MicProbe {
        #[arg(long, default_value_t = 5.0)]
        seconds: f64,

        /// Force the mute LED on while the mic streams - tests if the light lies.
        #[arg(long)]
        led_on: bool,

        /// Gate the mic (POWER_SAVE_CONTROL mute); expect no mic reports.
        #[arg(long)]
        mic_muted: bool,

        /// Play this tone (Hz) out the speaker: a self-contained mic loopback.
        #[arg(long)]
        tone: Option<f64>,

        /// Write decoded mic PCM (48 kHz mono) to this WAV for analysis.
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// Register the DualSense microphone as a PipeWire Audio/Source.
    ///
    /// Milestone 3: the pad's mic appears in `wpctl`/`pavucontrol` as a capture
    /// device any app can record from. The mute LED blinks in firmware while
    /// capturing (cannot be suppressed), and `hid-playstation` may raise harmless
    /// false low-battery alerts. Ctrl-C to stop.
    Source,
    /// Set the mic mute and mute-LED state (one-shot).
    ///
    /// Useful to reset the LED after capture. On this firmware a **muted** mic
    /// forces the LED **lit**, so the only way to get the LED **off** is an
    /// **unmuted, idle** mic (nothing is capturing) - the normal default state.
    Mic {
        /// Unmute the mic so the LED can go off. Default keeps it muted (LED lit).
        #[arg(long)]
        unmute: bool,

        /// Command the mute LED on (independent of mute - proves the LED can lie).
        #[arg(long)]
        led_on: bool,
    },
    /// Register a PipeWire Audio/Sink that drives the pad's haptic actuators.
    ///
    /// Milestone 3 (stretch): "DualSense Haptics" appears as an output device.
    /// Route audio to it and feel the low-frequency content in the grips - the
    /// waveform (`0x12`) haptics mode, not classic rumble. Ctrl-C to stop.
    Haptics,
    /// Supervise the unified sink across controller connect/disconnect.
    ///
    /// The deployment entry point: run as a `systemd --user` service (see
    /// packaging/dualsense-neo.service). Waits for the DualSense on Bluetooth,
    /// runs the sink (audio + haptics + mic nodes), and restarts it on
    /// reconnect. SIGINT/SIGTERM to stop.
    Daemon {
        /// Where to send the audio.
        #[arg(long, value_enum, default_value_t = TargetArg::Auto)]
        target: TargetArg,

        /// Volume, 0-255.
        #[arg(long, default_value_t = 255)]
        volume: u8,

        /// Speaker pre-amp gain, 0-7 (default 5). Passed through to the sink.
        #[arg(long, default_value_t = control::SPEAKER_PRE_GAIN, value_parser = clap::value_parser!(u8).range(0..=7))]
        pre_gain: u8,

        /// Microseconds between reports.
        #[arg(long, default_value_t = encoder::FRAME_INTERVAL_US)]
        frame_interval_us: u64,

        /// Ring-buffer / operating latency in ms (passed to the sink). Default 150.
        #[arg(long, default_value_t = sink::DEFAULT_BUFFER_MS, value_parser = clap::value_parser!(u64).range(10..=60_000))]
        buffer_ms: u64,

        /// Pause the Bluetooth reports after this many ms without audio, haptics
        /// or mic capture (0 = never pause). Default 2000.
        #[arg(long, default_value_t = sink::DEFAULT_IDLE_MS, value_parser = clap::value_parser!(u64).range(0..=600_000))]
        idle_ms: u64,

        /// Do not expose the microphone source node.
        #[arg(long)]
        no_mic: bool,

        /// Do not expose the haptics sink node.
        #[arg(long)]
        no_haptics: bool,

        /// Exit when the controller disconnects (systemd path activation).
        #[arg(long)]
        exit_on_disconnect: bool,
    },
}

/// Which `0x11` control payload variant to send.
#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
enum ControlVariant {
    /// mask 0xFE, length 7, counter +1. SAxense and HeadsetPlayMusic.
    Fe,
    /// mask 0x7E, length 6, carries buffer_len, counter +2. DS5Dongle.
    #[value(name = "7e")]
    SevenE,
}

#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
enum TargetArg {
    /// Pick from the jack-detect bit in the input report.
    Auto,
    /// The controller's built-in speaker.
    Speaker,
    /// Headphones in the 3.5 mm jack.
    Headset,
}

fn parse_u8_maybe_hex(s: &str) -> Result<u8, String> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u8::from_str_radix(hex, 16).map_err(|e| e.to_string()),
        None => s
            .parse()
            .map_err(|e: std::num::ParseIntError| e.to_string()),
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Find => {
            let path = match &cli.device {
                Some(p) => p.clone(),
                None => device::find_node()?,
            };
            println!("{}", path.display());
            Ok(())
        }
        Cmd::Selftest {
            freq,
            amplitude,
            seconds,
        } => selftest(freq, amplitude, seconds),
        Cmd::Play {
            file,
            target,
            volume,
            frame_interval_us,
            report,
            buffer_len,
            control,
            no_routing,
            counter_step,
            no_pitch_fix,
        } => {
            let dev = match &cli.device {
                Some(p) => Device::open_path(p)?,
                None => Device::open()?,
            };
            play(
                dev,
                &file,
                target,
                volume,
                frame_interval_us,
                report,
                buffer_len,
                control,
                no_routing,
                counter_step,
                no_pitch_fix,
            )
        }
        Cmd::Sink {
            target,
            volume,
            pre_gain,
            report,
            frame_interval_us,
            buffer_ms,
            idle_ms,
            node_name,
            node_desc,
            no_mic,
            no_haptics,
        } => {
            let cfg = sink::WriterConfig {
                report_id: report,
                volume,
                pre_gain,
                select: target.into(),
                frame_interval_us,
                buffer_ms,
                idle_ms,
                mic: !no_mic,
                haptics: !no_haptics,
            };
            sink::run(cfg, cli.device, node_name, node_desc)
        }
        Cmd::MicProbe {
            seconds,
            led_on,
            mic_muted,
            tone,
            out,
        } => {
            let dev = match &cli.device {
                Some(p) => Device::open_path(p)?,
                None => Device::open()?,
            };
            mic_probe(dev, seconds, led_on, mic_muted, tone, out)
        }
        Cmd::Source => source::run(cli.device),
        Cmd::Mic { unmute, led_on } => {
            let mut dev = match &cli.device {
                Some(p) => Device::open_path(p)?,
                None => Device::open()?,
            };
            let mic_vol = if unmute { 0x40 } else { 0 };
            dev.write_report(&control::routing_mic(
                0,
                Target::Speaker,
                0,
                2, // pre-gain: keep the probe-era byte
                !unmute,
                led_on,
                mic_vol,
            )?)?;
            println!(
                "mic {}, LED commanded {}",
                if unmute { "unmuted (idle)" } else { "muted" },
                if led_on { "on" } else { "off" }
            );
            Ok(())
        }
        Cmd::Haptics => haptics::run(cli.device),
        Cmd::Daemon {
            target,
            volume,
            pre_gain,
            frame_interval_us,
            buffer_ms,
            idle_ms,
            no_mic,
            no_haptics,
            exit_on_disconnect,
        } => {
            let target = match target {
                TargetArg::Auto => "auto",
                TargetArg::Speaker => "speaker",
                TargetArg::Headset => "headset",
            };
            let mut sink_args = vec![
                "--target".to_string(),
                target.to_string(),
                "--volume".to_string(),
                volume.to_string(),
                "--pre-gain".to_string(),
                pre_gain.to_string(),
                "--frame-interval-us".to_string(),
                frame_interval_us.to_string(),
                "--buffer-ms".to_string(),
                buffer_ms.to_string(),
                "--idle-ms".to_string(),
                idle_ms.to_string(),
            ];
            if no_mic {
                sink_args.push("--no-mic".to_string());
            }
            if no_haptics {
                sink_args.push("--no-haptics".to_string());
            }
            daemon::run(sink_args, cli.device, exit_on_disconnect)
        }
    }
}

impl From<TargetArg> for sink::TargetSelect {
    fn from(t: TargetArg) -> Self {
        match t {
            TargetArg::Auto => sink::TargetSelect::Auto,
            TargetArg::Speaker => sink::TargetSelect::Speaker,
            TargetArg::Headset => sink::TargetSelect::Headset,
        }
    }
}

/// Read a WAV file as interleaved 48 kHz stereo i16.
fn read_wav(path: &std::path::Path) -> Result<Vec<i16>> {
    let mut r =
        hound::WavReader::open(path).with_context(|| format!("opening {}", path.display()))?;
    let spec = r.spec();

    // Deliberately no resampling: a rough resampler would muddy the very pacing
    // experiments this binary exists to run. Convert up front instead.
    if spec.sample_rate != encoder::SAMPLE_RATE {
        bail!(
            "{} is {} Hz; this needs {} Hz. Convert it first, e.g.\n  \
             ffmpeg -i {} -ar 48000 -ac 2 -c:a pcm_s16le out.wav",
            path.display(),
            spec.sample_rate,
            encoder::SAMPLE_RATE,
            path.display()
        );
    }
    if spec.bits_per_sample != 16 || spec.sample_format != hound::SampleFormat::Int {
        bail!("{} must be 16-bit integer PCM", path.display());
    }

    let samples: std::result::Result<Vec<i16>, _> = r.samples::<i16>().collect();
    let samples = samples.context("reading samples")?;

    Ok(match spec.channels {
        2 => samples,
        1 => samples.iter().flat_map(|&s| [s, s]).collect(),
        n => bail!("{} has {n} channels; want mono or stereo", path.display()),
    })
}

// A CLI dispatch entry point: each parameter is a distinct command-line flag,
// so a config struct would only add indirection.
#[allow(clippy::too_many_arguments)]
fn play(
    mut dev: Device,
    file: &std::path::Path,
    target_arg: TargetArg,
    volume: u8,
    frame_interval_us: u64,
    report_id: Option<u8>,
    buffer_len: u8,
    control_variant: ControlVariant,
    no_routing: bool,
    counter_step: Option<u8>,
    no_pitch_fix: bool,
) -> Result<()> {
    // The pad does NOT auto-route: sub-packet 0x13 plays from the speaker even
    // with headphones plugged in. So we must read the jack bit and choose.
    let status = dev.status()?;
    let target = match target_arg {
        TargetArg::Auto if status.headphones => Target::Headset,
        TargetArg::Auto => Target::Speaker,
        TargetArg::Speaker => Target::Speaker,
        TargetArg::Headset => Target::Headset,
    };

    let raw = read_wav(file)?;
    // The pad's DAC runs at 45000 Hz (SPEC.md §4.1), so resample before encoding
    // or everything plays a semitone flat.
    let pcm = if no_pitch_fix {
        raw
    } else {
        encoder::resample_stereo(&raw, encoder::SAMPLE_RATE, encoder::DAC_RATE)
    };
    let mut enc = Encoder::new()?;

    // Default to 0x35: it is what HeadsetPlayMusic uses, and staying on the
    // known-working report ID removes one variable. smallest_fitting() would
    // pick 0x34, which no working implementation uses.
    let id = report_id.unwrap_or(0x35);
    let size = report::report_size(id).context("unknown report ID")?;

    let interval = Duration::from_micros(frame_interval_us);
    let frames = pcm.len() / encoder::FRAME_INTERLEAVED;
    if frames == 0 {
        bail!("{} is shorter than one 10 ms frame", file.display());
    }

    println!("device:   {}", dev.path().display());
    println!(
        "file:     {} ({frames} frames, {:.1}s)",
        file.display(),
        frames as f64 * frame_interval_us as f64 / 1e6
    );
    println!(
        "pitch:    {}",
        if no_pitch_fix {
            "UNCOMPENSATED - will play 6.25% flat".to_string()
        } else {
            format!("resampled 48000 -> {} Hz", encoder::DAC_RATE)
        }
    );
    println!(
        "target:   {target:?}{}",
        if target_arg == TargetArg::Auto {
            " (auto)"
        } else {
            ""
        }
    );
    println!(
        "jack:     headphones={} mic={}",
        status.headphones, status.mic
    );
    println!("report:   0x{id:02X} ({size} B on the wire)");
    println!(
        "interval: {frame_interval_us} us ({:.3} ms)",
        frame_interval_us as f64 / 1000.0
    );
    let step = counter_step.unwrap_or(match control_variant {
        ControlVariant::Fe => 1,
        ControlVariant::SevenE => 2,
    });
    if step > 0 {
        println!(
            "counter:  +{step} per report, wraps every {} reports ({:.2}s)",
            256 / step as u32,
            256.0 / step as f64 * frame_interval_us as f64 / 1e6
        );
    } else {
        println!("counter:  held constant at 0");
    }
    match control_variant {
        ControlVariant::Fe => println!("control:  0xFE variant (len 7, counter +1)"),
        ControlVariant::SevenE => {
            println!("control:  0x7E variant (len 6, counter +2, buf_len {buffer_len})")
        }
    }
    if frame_interval_us != 10_000 {
        let drift = (frame_interval_us as f64 - 10_000.0) / 100.0;
        println!("          note: {drift:+.1}% vs the 10 ms of audio per report");
    }

    // Route audio before streaming. Not a stream enable - it only decides where
    // the sound comes out (SPEC.md §6).
    if no_routing {
        println!("routing:  skipped (--no-routing)");
    } else {
        dev.write_report(&control::routing(
            0,
            target,
            volume,
            control::SPEAKER_PRE_GAIN,
        )?)
        .context("sending the 0x31 routing report")?;
    }

    let start = Instant::now();
    let mut seq: u8 = 0;
    let mut counter: u8 = 0;
    let mut late = 0usize;
    let mut worst = Duration::ZERO;

    for i in 0..frames {
        let at = i * encoder::FRAME_INTERLEAVED;
        let opus = enc.encode(&pcm[at..at + encoder::FRAME_INTERLEAVED])?;

        let mut b = report::Builder::new(id, seq)?;
        match control_variant {
            ControlVariant::Fe => {
                b.push(SubPacket::Control, &report::control::variant_fe(counter))?
            }
            ControlVariant::SevenE => b.push(
                SubPacket::Control,
                &report::control::variant_7e(counter, false, buffer_len),
            )?,
        };
        b.push(report::sub_packet(target), opus)?;
        dev.write_report(&b.finish())?;

        seq = seq.wrapping_add(1);
        // Counter step differs per variant, and neither author explains why.
        counter = counter.wrapping_add(counter_step.unwrap_or(match control_variant {
            ControlVariant::Fe => 1,
            ControlVariant::SevenE => 2,
        }));

        // Monotonic deadline, so error cannot accumulate across a long file.
        let deadline = start + interval * (i as u32 + 1);
        match deadline.checked_duration_since(Instant::now()) {
            Some(d) => std::thread::sleep(d),
            None => {
                late += 1;
                worst = worst.max(Instant::now() - deadline);
            }
        }
    }

    let elapsed = start.elapsed();
    let audio_secs = frames as f64 * frame_interval_us as f64 / 1e6;
    println!(
        "\nsent {frames} reports in {:.2}s (audio content {audio_secs:.2}s, \
         drift {:+.2}s)",
        elapsed.as_secs_f64(),
        elapsed.as_secs_f64() - audio_secs
    );
    if late > 0 {
        println!(
            "{late} frames missed their deadline (worst {:.1} ms) - pacing \
             measurements from this run are unreliable",
            worst.as_secs_f64() * 1000.0
        );
    }
    Ok(())
}

/// Ground-truth probe for microphone capture (Milestone 3).
///
/// Enables the mic via `0x31` + a mic-flagged `0x11`, streams output (silence, or
/// a tone to the speaker for a loopback content test), and classifies incoming
/// `0x31` reports: gamepad-state vs mic-audio (bit 1 of report byte 1). Mic Opus
/// frames start at report byte 3 (DS5Dongle `data + 4`) and are decoded to PCM.
fn mic_probe(
    mut dev: Device,
    seconds: f64,
    led_on: bool,
    mic_muted: bool,
    tone: Option<f64>,
    out: Option<std::path::PathBuf>,
) -> Result<()> {
    use std::collections::BTreeMap;

    println!(
        "mic-probe: {seconds:.0}s  mic_gate={}  led={}  tone={:?}",
        if mic_muted { "MUTED" } else { "open" },
        if led_on { "ON" } else { "off" },
        tone
    );
    println!(
        ">>> WATCH THE MUTE LED - it should be {} throughout <<<",
        if led_on { "ON" } else { "OFF" }
    );

    // Enable/disable the mic and set the LED independently (SPEC risk item 6).
    dev.write_report(&control::routing_mic(
        0,
        Target::Speaker,
        200,
        2, // pre-gain: keep the probe-era byte
        mic_muted,
        led_on,
        0x40,
    )?)
    .context("sending the mic-enable 0x31 report")?;

    // Output audio: a tone out the speaker (loopback source) or silence.
    let mut enc = Encoder::new()?;
    let out_frames: Vec<Vec<u8>> = if let Some(freq) = tone {
        let n = encoder::SAMPLE_RATE as usize; // 1 s
        let src: Vec<i16> = (0..n)
            .flat_map(|i| {
                let t = i as f64 / encoder::SAMPLE_RATE as f64;
                let v = (2.0 * std::f64::consts::PI * freq * t).sin() * 0.6 * 32767.0;
                [v as i16, v as i16]
            })
            .collect();
        let rs = encoder::resample_stereo(&src, encoder::SAMPLE_RATE, encoder::DAC_RATE);
        let frames = rs.len() / encoder::FRAME_INTERLEAVED;
        (0..frames)
            .map(|i| {
                let at = i * encoder::FRAME_INTERLEAVED;
                enc.encode(&rs[at..at + encoder::FRAME_INTERLEAVED])
                    .map(<[u8]>::to_vec)
            })
            .collect::<Result<_>>()?
    } else {
        vec![enc.encode(&[0i16; encoder::FRAME_INTERLEAVED])?.to_vec()]
    };

    let mut dec = opus::Decoder::new(encoder::SAMPLE_RATE, opus::Channels::Mono)?;
    let mut decoded: Vec<i16> = Vec::new();
    let mut decode_buf = vec![0i16; 5760];

    let start = Instant::now();
    let interval = Duration::from_micros(encoder::FRAME_INTERVAL_US);
    let (mut seq, mut counter, mut i) = (0u8, 0u8, 0u64);
    let (mut gamepad, mut micrep) = (0u64, 0u64);
    let mut sizes: BTreeMap<usize, u64> = BTreeMap::new();
    let mut first_dump: Option<Vec<u8>> = None;
    let mut inbuf = [0u8; 256];

    while start.elapsed().as_secs_f64() < seconds {
        // Re-assert the LED/mic state ~5x/s so we test *continuous* host control,
        // not a one-shot the firmware can reclaim.
        if i % 20 == 0 {
            dev.write_report(&control::routing_mic(
                (i / 20) as u8,
                Target::Speaker,
                200,
                2, // pre-gain: keep the probe-era byte
                mic_muted,
                led_on,
                0x40,
            )?)?;
        }
        let audio = &out_frames[i as usize % out_frames.len()];
        let mut b = report::Builder::new(0x35, seq)?;
        b.push(
            SubPacket::Control,
            &report::control::variant_fe_mic(counter),
        )?;
        b.push(SubPacket::Speaker, audio)?;
        dev.write_report(&b.finish())?;
        seq = seq.wrapping_add(1);
        counter = counter.wrapping_add(1);
        i += 1;

        // Drain the ~478 Hz input stream (≈5 reports per 10 ms output tick).
        for _ in 0..6 {
            let n = dev.read_input(&mut inbuf)?;
            if n == 0 || inbuf[0] != 0x31 {
                continue;
            }
            if (inbuf[1] >> 1) & 1 == 1 {
                micrep += 1;
                *sizes.entry(n).or_default() += 1;
                if first_dump.is_none() {
                    first_dump = Some(inbuf[..n].to_vec());
                }
                // Mic Opus frame: report byte 3 to end (== DS5Dongle data + 4).
                if n >= 3 + 71
                    && let Ok(got) = dec.decode(&inbuf[3..3 + 71], &mut decode_buf, false)
                {
                    decoded.extend_from_slice(&decode_buf[..got]);
                }
            } else {
                gamepad += 1;
            }
        }

        if let Some(d) = (start + interval * i as u32).checked_duration_since(Instant::now()) {
            std::thread::sleep(d);
        }
    }

    // Restore the safe default: mic gated, LED off.
    let _ = dev.write_report(&control::routing_mic(
        0,
        Target::Speaker,
        200,
        2, // pre-gain: keep the probe-era byte
        true,
        false,
        0,
    )?);

    println!("\n--- results ---");
    println!("gamepad-state reports: {gamepad}");
    println!("mic-audio reports:     {micrep}");
    if micrep == 0 {
        println!("=> NO mic reports. The enable path may need more, or the mic is gated.");
        return Ok(());
    }
    println!("mic frame sizes (hidraw bytes -> count): {sizes:?}");
    if let Some(d) = &first_dump {
        let hex: String = d[..d.len().min(12)]
            .iter()
            .map(|b| format!("{b:02x} "))
            .collect();
        println!("first mic report ({}B): {hex}...", d.len());
    }
    let secs = decoded.len() as f64 / encoder::SAMPLE_RATE as f64;
    let rms = if decoded.is_empty() {
        0.0
    } else {
        (decoded
            .iter()
            .map(|&v| (v as f64 / 32768.0).powi(2))
            .sum::<f64>()
            / decoded.len() as f64)
            .sqrt()
    };
    println!(
        "decoded mic PCM: {} samples ({secs:.2}s @ 48k mono), RMS {:+.1} dBFS",
        decoded.len(),
        20.0 * rms.max(1e-9).log10()
    );

    if let Some(path) = out {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: encoder::SAMPLE_RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&path, spec)
            .with_context(|| format!("creating {}", path.display()))?;
        for &s in &decoded {
            w.write_sample(s)?;
        }
        w.finalize()?;
        println!("wrote decoded mic audio to {}", path.display());
    }
    Ok(())
}

/// Run a tone through resample -> Opus encode -> Opus decode and report how much
/// distortion our own chain adds. Nothing here touches the controller.
fn selftest(freq: f64, amplitude: f64, seconds: f64) -> Result<()> {
    let n = (encoder::SAMPLE_RATE as f64 * seconds) as usize;
    let src: Vec<i16> = (0..n)
        .flat_map(|i| {
            let t = i as f64 / encoder::SAMPLE_RATE as f64;
            let v = (2.0 * std::f64::consts::PI * freq * t).sin() * amplitude * 32767.0;
            [v as i16, v as i16]
        })
        .collect();

    let rs = encoder::resample_stereo(&src, encoder::SAMPLE_RATE, encoder::DAC_RATE);
    let mut enc = Encoder::new()?;
    let mut dec = opus::Decoder::new(encoder::SAMPLE_RATE, opus::Channels::Stereo)?;

    let frames = rs.len() / encoder::FRAME_INTERLEAVED;
    let mut out = Vec::with_capacity(frames * encoder::FRAME_INTERLEAVED);
    let mut pcm = vec![0i16; encoder::FRAME_INTERLEAVED];
    for i in 0..frames {
        let at = i * encoder::FRAME_INTERLEAVED;
        let packet = enc.encode(&rs[at..at + encoder::FRAME_INTERLEAVED])?;
        let got = dec.decode(packet, &mut pcm, false)?;
        out.extend_from_slice(&pcm[..got * encoder::CHANNELS]);
    }

    // Goertzel at the expected output frequency. After resampling to 45 kHz the
    // tone sits at freq * 48000/45000 in the decoded stream's own timebase --
    // which the pad then plays back at the correct pitch.
    let f_out = freq * encoder::SAMPLE_RATE as f64 / encoder::DAC_RATE as f64;
    let mono: Vec<f64> = out.iter().step_by(2).map(|&v| v as f64 / 32768.0).collect();
    // Skip the first 200 ms: the encoder needs to converge.
    let skip = (encoder::SAMPLE_RATE as f64 * 0.2) as usize;
    let sig = &mono[skip.min(mono.len())..];

    // Mean power, to match goertzel()'s per-sample normalisation.
    let total: f64 = sig.iter().map(|v| v * v).sum::<f64>() / sig.len() as f64;
    let fund = goertzel(sig, f_out, encoder::SAMPLE_RATE as f64);
    let harm: f64 = (2..=6)
        .map(|h| goertzel(sig, f_out * h as f64, encoder::SAMPLE_RATE as f64))
        .sum();

    println!("self-test: {freq} Hz @ {amplitude} for {seconds}s");
    println!(
        "  resampled {} -> {} samples/ch",
        src.len() / 2,
        rs.len() / 2
    );
    println!(
        "  {frames} Opus frames, all exactly {} bytes",
        encoder::FRAME_BYTES
    );
    println!("  fundamental      {:8.2} dBFS", 10.0 * fund.log10());
    println!(
        "  harmonics 2-6    {:8.2} dB rel",
        10.0 * (harm / fund).log10()
    );
    println!(
        "  residual (THD+N) {:8.2} dB rel",
        10.0 * ((total - fund).max(1e-30) / fund).log10()
    );
    println!("\n  A clean chain should show harmonics below about -50 dB.");
    Ok(())
}

/// Power at `f` via the Goertzel algorithm.
fn goertzel(x: &[f64], f: f64, rate: f64) -> f64 {
    let k = 2.0 * std::f64::consts::PI * f / rate;
    let coeff = 2.0 * k.cos();
    let (mut s1, mut s2) = (0.0, 0.0);
    for &v in x {
        let s0 = v + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    (s1 * s1 + s2 * s2 - coeff * s1 * s2) / (x.len() as f64).powi(2) * 2.0
}
