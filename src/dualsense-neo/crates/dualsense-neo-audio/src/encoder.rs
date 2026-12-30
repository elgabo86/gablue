//! Opus encoding, pinned to the parameters the controller expects.
//!
//! 48 kHz stereo, 10 ms frames, CBR 160 kbit/s → **exactly 200 bytes per frame**
//! (SPEC.md §4). The constant frame size is what makes the audio sub-packet's
//! length byte a constant, so we assert on it rather than trusting the encoder.

use anyhow::{Result, bail, ensure};

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
/// 10 ms at 48 kHz, per channel.
pub const FRAME_SAMPLES: usize = 480;
/// Interleaved stereo samples in one frame.
pub const FRAME_INTERLEAVED: usize = FRAME_SAMPLES * CHANNELS;
/// 160 kbit/s at 100 frames/s.
pub const BITRATE: i32 = 200 * 8 * 100;
/// The size every encoded frame must come out at.
pub const FRAME_BYTES: usize = 200;

/// The controller's true audio clock, measured on hardware.
///
/// A 440 Hz tone encoded at 48 kHz comes out of the headphone jack at exactly
/// 412.50 Hz - a ratio of 0.93750 = 480/512, stable to five decimal places
/// across a 20 s recording. The pad plays each 480-sample (10 ms) Opus frame
/// over 10.667 ms, i.e. its DAC runs at 45000 Hz.
///
/// Consequences: audio encoded straight from 48 kHz plays a semitone flat, and
/// feeding frames every 10 ms overruns the pad's buffer by 6.25 %. Resampling
/// to this rate before encoding fixes both at once. See SPEC.md §4.1.
pub const DAC_RATE: u32 = 45_000;

/// Frame period implied by DAC_RATE: 480 samples / 45000 Hz.
pub const FRAME_INTERVAL_US: u64 = 10_667;

/// Interleaved stereo samples of 48 kHz input that make one output frame.
///
/// One report carries a 480-sample (10 ms) frame at the 45 kHz DAC rate. That
/// is `480 * 48000 / 45000 = 512` input samples per channel - exactly integer,
/// which is why per-report chunking stays phase-aligned across chunk boundaries
/// (sample 512 of chunk N maps to output 480, i.e. the start of chunk N+1).
pub const INPUT_INTERLEAVED_PER_FRAME: usize = 512 * CHANNELS;

/// Resample interleaved stereo by `out_rate / in_rate`, linear interpolation.
///
/// Linear is adequate here: the ratio is a mild 0.9375 and the alternative is
/// pulling in a resampler crate for what is ultimately a 6 % correction. If
/// audible aliasing ever shows up, this is the place to improve.
pub fn resample_stereo(pcm: &[i16], in_rate: u32, out_rate: u32) -> Vec<i16> {
    if in_rate == out_rate {
        return pcm.to_vec();
    }
    let frames_in = pcm.len() / CHANNELS;
    let step = in_rate as f64 / out_rate as f64;
    let frames_out = ((frames_in as f64) / step).floor() as usize;
    resample_stereo_n(pcm, step, frames_out)
}

/// Resample to an **exact** output frame count, given the input:output step.
///
/// The streaming sink pulls fixed 512-sample chunks and needs exactly 480 output
/// frames from each. [`resample_stereo`] derives the count from `floor(512/step)`,
/// which lands on 480 with the current rates on this platform - but that depends
/// on floating-point rounding of `48000/45000`, and a value of 479 would violate
/// the encoder's strict 960-sample input contract. Asking for the count
/// explicitly removes the dependence on how that rounds.
///
/// Samples past the end of `pcm` clamp to the last available sample rather than
/// panicking; the sink sizes its chunks so this never bites (max index read for
/// 480 frames at the 48→45 step is 511, and it passes 512 samples per channel).
pub fn resample_stereo_n(pcm: &[i16], step: f64, out_frames: usize) -> Vec<i16> {
    let frames_in = pcm.len() / CHANNELS;
    let mut out = Vec::with_capacity(out_frames * CHANNELS);
    for i in 0..out_frames {
        let pos = i as f64 * step;
        let j = pos as usize;
        let frac = pos - j as f64;
        for c in 0..CHANNELS {
            let a = pcm.get(j * CHANNELS + c).copied().unwrap_or(0) as f64;
            let b = if j + 1 < frames_in {
                pcm[(j + 1) * CHANNELS + c] as f64
            } else {
                a
            };
            out.push((a + (b - a) * frac).round() as i16);
        }
    }
    out
}

pub struct Encoder {
    inner: opus::Encoder,
    buf: Vec<u8>,
}

impl Encoder {
    pub fn new() -> Result<Self> {
        let mut inner = opus::Encoder::new(
            SAMPLE_RATE,
            opus::Channels::Stereo,
            opus::Application::Audio,
        )?;
        inner.set_bitrate(opus::Bitrate::Bits(BITRATE))?;
        // CBR. With VBR on, frames vary in size and the fixed 200-byte
        // sub-packet length would be a lie.
        inner.set_vbr(false)?;
        Ok(Self {
            inner,
            buf: vec![0u8; FRAME_BYTES * 2],
        })
    }

    /// Encode one 10 ms frame of interleaved stereo i16.
    ///
    /// Returns exactly [`FRAME_BYTES`]; anything else is a bug (usually VBR
    /// having crept back in) and is reported rather than silently padded.
    pub fn encode(&mut self, pcm: &[i16]) -> Result<&[u8]> {
        ensure!(
            pcm.len() == FRAME_INTERLEAVED,
            "expected {} interleaved samples (10 ms stereo), got {}",
            FRAME_INTERLEAVED,
            pcm.len()
        );
        let n = self.inner.encode(pcm, &mut self.buf)?;
        if n != FRAME_BYTES {
            bail!(
                "Opus produced {n} bytes, expected exactly {FRAME_BYTES}. \
                 CBR at {BITRATE} bit/s with 10 ms frames should be constant \
                 - has VBR been re-enabled?"
            );
        }
        Ok(&self.buf[..n])
    }

    /// A frame of digital silence.
    ///
    /// Used on underrun: the controller's decoder wants a steady frame rate, so
    /// feeding silence is safer than skipping a report and stalling its clock.
    ///
    /// Unused until the PipeWire sink (milestone 2), where underruns are real;
    /// file playback never starves.
    #[allow(dead_code)]
    pub fn silence(&mut self) -> Result<&[u8]> {
        // Borrow rules: encode() takes &mut self, so build the input separately.
        let quiet = [0i16; FRAME_INTERLEAVED];
        let n = self.inner.encode(&quiet, &mut self.buf)?;
        Ok(&self.buf[..n])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_exactly_200_bytes() {
        let mut enc = Encoder::new().unwrap();
        // A real signal, not silence: silence can compress differently.
        let pcm: Vec<i16> = (0..FRAME_INTERLEAVED)
            .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
            .collect();
        // Opus has internal state; check several frames, not just the first.
        for _ in 0..5 {
            assert_eq!(enc.encode(&pcm).unwrap().len(), FRAME_BYTES);
        }
    }

    #[test]
    fn wrong_frame_length_is_rejected() {
        let mut enc = Encoder::new().unwrap();
        let err = enc.encode(&[0i16; 100]).unwrap_err();
        assert!(err.to_string().contains("interleaved samples"));
    }

    #[test]
    fn ten_ms_at_48k_is_480_samples() {
        assert_eq!(FRAME_SAMPLES * 100, SAMPLE_RATE as usize);
        assert_eq!(FRAME_INTERLEAVED, 960);
    }

    /// The streaming path pulls exactly [`INPUT_INTERLEAVED_PER_FRAME`] and must
    /// get back exactly one encoder frame. `resample_stereo_n` guarantees this
    /// no matter how `floor(512/step)` rounds (it happens to be 480 here, but the
    /// explicit count is what the encoder's 960-sample contract relies on).
    #[test]
    fn per_chunk_resample_yields_exactly_one_frame() {
        assert_eq!(INPUT_INTERLEAVED_PER_FRAME, 1024);
        let step = SAMPLE_RATE as f64 / DAC_RATE as f64;
        let chunk = vec![1234i16; INPUT_INTERLEAVED_PER_FRAME];
        let out = resample_stereo_n(&chunk, step, FRAME_SAMPLES);
        assert_eq!(out.len(), FRAME_INTERLEAVED);
    }

    /// Per-chunk resampling must be phase-continuous: resampling two back-to-back
    /// 512-sample chunks separately must match resampling the 1024-sample whole,
    /// because 512 maps exactly onto output frame 480 (a chunk boundary).
    #[test]
    fn per_chunk_resample_is_phase_continuous() {
        let step = SAMPLE_RATE as f64 / DAC_RATE as f64;
        // A ramp makes any phase discontinuity at the seam obvious.
        let whole: Vec<i16> = (0..1024 * CHANNELS)
            .map(|i| ((i / CHANNELS) as i16).wrapping_mul(3))
            .collect();
        let one = resample_stereo_n(&whole, step, 2 * FRAME_SAMPLES);
        let a = resample_stereo_n(&whole[..INPUT_INTERLEAVED_PER_FRAME], step, FRAME_SAMPLES);
        let b = resample_stereo_n(&whole[INPUT_INTERLEAVED_PER_FRAME..], step, FRAME_SAMPLES);
        let seam: Vec<i16> = a.into_iter().chain(b).collect();
        assert_eq!(seam.len(), one.len());
        // Allow ±1 for independent rounding, but the seam must not jump.
        for (x, y) in seam.iter().zip(one.iter()) {
            assert!((x - y).abs() <= 1, "seam {x} vs whole {y}");
        }
    }

    #[test]
    fn resample_still_matches_old_floor_behaviour() {
        // The whole-file path is unchanged: length is floor(frames_in / step).
        let pcm = vec![0i16; 1000 * CHANNELS];
        let out = resample_stereo(&pcm, SAMPLE_RATE, DAC_RATE);
        let step = SAMPLE_RATE as f64 / DAC_RATE as f64;
        assert_eq!(out.len() / CHANNELS, (1000.0 / step).floor() as usize);
    }
}
