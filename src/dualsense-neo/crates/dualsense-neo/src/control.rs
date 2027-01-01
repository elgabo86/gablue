//! The `0x31` control report: audio routing, volume and mute.
//!
//! This is **not** a stream enable - there is no "turn on Bluetooth audio" bit
//! anywhere. Audio starts simply by sending `0x11` + `0x13`/`0x16` sub-packets.
//! What `0x31` does is decide where sound comes out and how loud (SPEC.md §6).
//!
//! Field offsets mirror `struct dualsense_output_report_common` in
//! `drivers/hid/hid-playstation.c` rather than being re-derived. Layout over
//! Bluetooth (78 bytes total):
//!
//! ```text
//! [0]      report_id = 0x31
//! [1]      seq << 4 | tag(0)
//! [2]      tag = 0x10          "Tag must be set. Exact meaning is unclear."
//! [3..50]  common (47 bytes)
//! [50..74] reserved
//! [74..78] CRC-32 LE
//! ```

use anyhow::Result;

use crate::crc;

/// Where audio is routed. Lives in core because the `0x31` control plane selects
/// the output path; `dualsense-neo-audio`'s `report::sub_packet` maps it to the
/// sub-packet ID that carries the Opus frame.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The controller's built-in speaker.
    Speaker,
    /// Headphones in the 3.5 mm jack.
    Headset,
}

pub const REPORT_ID: u8 = 0x31;
pub const REPORT_SIZE: usize = 78;

/// `bt->tag`, which the kernel sets unconditionally with the comment
/// "Tag must be set. Exact meaning is unclear."
const OUTPUT_TAG: u8 = 0x10;

/// Offset of the `common` struct inside the Bluetooth report.
const COMMON: usize = 3;

// Offsets within `common`, from the kernel struct.
const VALID_FLAG0: usize = COMMON;
const VALID_FLAG1: usize = COMMON + 1;
const HEADPHONE_VOLUME: usize = COMMON + 4;
const SPEAKER_VOLUME: usize = COMMON + 5;
const MIC_VOLUME: usize = COMMON + 6;
const AUDIO_CONTROL: usize = COMMON + 7;
/// The mute LED. Independent of the actual mic gate (`POWER_SAVE_CONTROL`),
/// which is the whole point of the light-vs-mic test.
const MUTE_BUTTON_LED: usize = COMMON + 8;
const POWER_SAVE_CONTROL: usize = COMMON + 9;
const AUDIO_CONTROL2: usize = COMMON + 37;

// valid_flag0
//
// Bit 4 is *not* in hid-playstation.c: the kernel never sets headphone volume,
// so it never needed the enable bit. The controllers wiki documents it as
// `AllowHeadphoneVolume`. Without it the headphone_volume byte is ignored,
// which is easy to miss when mirroring the kernel struct.
const HEADPHONE_VOLUME_ENABLE: u8 = 1 << 4;
const SPEAKER_VOLUME_ENABLE: u8 = 1 << 5;
const MIC_VOLUME_ENABLE: u8 = 1 << 6;
const AUDIO_CONTROL_ENABLE: u8 = 1 << 7;
// valid_flag1
const MIC_MUTE_LED_CONTROL_ENABLE: u8 = 1 << 0;
const POWER_SAVE_CONTROL_ENABLE: u8 = 1 << 1;
const AUDIO_CONTROL2_ENABLE: u8 = 1 << 7;

// audio_control: bits 1..0 select the microphone route (same over USB and BT :
// 0 = auto, 1 = micro interne, 2 = micro casque, 3 = muet/désactivé), bits 5..4
// select the output path.
//   0 = L-R-X   1 = L-L-X   2 = L-L-R   3 = X-X-R
const OUTPUT_PATH_SHIFT: u8 = 4;
pub const MIC_SELECT_AUTO: u8 = 0;
pub const MIC_SELECT_INTERNAL: u8 = 1;
pub const MIC_SELECT_EXTERNAL: u8 = 2;
const MIC_SELECT_MASK: u8 = 0x03;
const PATH_STEREO_HEADSET: u8 = 0; // L-R-X: stereo to the jack
const PATH_SPEAKER: u8 = 3; // X-X-R: internal speaker

// power_save_control
const MIC_MUTE: u8 = 1 << 4;

/// Volume limits, per the kernel struct comments.
pub const HEADPHONE_VOLUME_MAX: u8 = 0x7F;
/// The PS5 itself only ever uses 0x3d–0x64 for the speaker, so full scale is
/// probably louder than intended. Default conservatively.
pub const SPEAKER_VOLUME_PS5_MAX: u8 = 0x64;
/// Speaker pre-amp gain (`audio_control2` bits 2..0). 5 is the loudest clean value
/// measured by ear on hardware; 6 distorts the low end on bass-heavy content at full
/// volume (the kernel itself only uses 2). Overridable via `--pre-gain` (SPEC §6).
pub const SPEAKER_PRE_GAIN: u8 = 5;
/// Documented ceiling; we always send 0, but the limit is worth recording.
#[allow(dead_code)]
pub const MIC_VOLUME_MAX: u8 = 0x40;

/// Build a `0x31` report that routes audio and sets volume.
///
/// `volume` is 0–255 and is scaled into each path's documented range.
pub fn routing(seq: u8, target: Target, volume: u8, pre_gain: u8) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; REPORT_SIZE];
    buf[0] = REPORT_ID;
    buf[1] = (seq & 0x0F) << 4;
    buf[2] = OUTPUT_TAG;

    buf[VALID_FLAG0] =
        AUDIO_CONTROL_ENABLE | HEADPHONE_VOLUME_ENABLE | SPEAKER_VOLUME_ENABLE | MIC_VOLUME_ENABLE;
    buf[VALID_FLAG1] = AUDIO_CONTROL2_ENABLE | POWER_SAVE_CONTROL_ENABLE;

    let path = match target {
        Target::Speaker => PATH_SPEAKER,
        Target::Headset => PATH_STEREO_HEADSET,
    };
    buf[AUDIO_CONTROL] = path << OUTPUT_PATH_SHIFT;

    // Scale into each path's range rather than blasting full scale.
    buf[HEADPHONE_VOLUME] = scale(volume, HEADPHONE_VOLUME_MAX);
    buf[SPEAKER_VOLUME] = scale(volume, SPEAKER_VOLUME_PS5_MAX);
    buf[MIC_VOLUME] = 0;

    // Hardware-mute the mic: we are not capturing, and leaving it live on a
    // device sitting in someone's room is not a neutral default.
    buf[POWER_SAVE_CONTROL] = MIC_MUTE;

    // audio_control2 bits 2..0 are the speaker pre-amp gain. Default 5 is the loudest
    // clean value found by ear (6 distorts the lows at full volume); overridable via
    // `--pre-gain`. Headset routing does not use it.
    buf[AUDIO_CONTROL2] = match target {
        Target::Speaker => pre_gain & 0x07,
        Target::Headset => 0,
    };

    crc::seal(&mut buf);
    Ok(buf)
}

/// Build a `0x31` report that only routes audio and sets volumes.
///
/// Used by the unified sink: the microphone mute gate and mute LED are owned by
/// the kernel `hid-playstation` driver (physical mute button), so this report
/// deliberately leaves `POWER_SAVE_CONTROL_ENABLE` and
/// `MIC_MUTE_LED_CONTROL_ENABLE` clear and never writes the mute bit or LED.
pub fn routing_audio(
    seq: u8,
    target: Target,
    volume: u8,
    pre_gain: u8,
    mic_select: u8,
) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; REPORT_SIZE];
    buf[0] = REPORT_ID;
    buf[1] = (seq & 0x0F) << 4;
    buf[2] = OUTPUT_TAG;

    buf[VALID_FLAG0] =
        AUDIO_CONTROL_ENABLE | HEADPHONE_VOLUME_ENABLE | SPEAKER_VOLUME_ENABLE | MIC_VOLUME_ENABLE;
    buf[VALID_FLAG1] = AUDIO_CONTROL2_ENABLE;

    let path = match target {
        Target::Speaker => PATH_SPEAKER,
        Target::Headset => PATH_STEREO_HEADSET,
    };
    buf[AUDIO_CONTROL] = (path << OUTPUT_PATH_SHIFT) | (mic_select & MIC_SELECT_MASK);

    buf[HEADPHONE_VOLUME] = scale(volume, HEADPHONE_VOLUME_MAX);
    buf[SPEAKER_VOLUME] = scale(volume, SPEAKER_VOLUME_PS5_MAX);
    buf[MIC_VOLUME] = MIC_VOLUME_MAX;
    buf[AUDIO_CONTROL2] = match target {
        Target::Speaker => pre_gain & 0x07,
        Target::Headset => 0,
    };

    crc::seal(&mut buf);
    Ok(buf)
}

/// A `0x31` report for microphone experiments, with mic gate and mute LED set
/// **independently** so we can determine whether the LED actually gates the mic.
///
/// - `mic_muted` drives `POWER_SAVE_CONTROL` bit 4 - the audio-path gate.
/// - `led_on` drives `mute_button_led` - the LED only.
///
/// The kernel always ties these together (honest); decoupling them is exactly
/// how we test whether the light can lie.
pub fn routing_mic(
    seq: u8,
    target: Target,
    volume: u8,
    pre_gain: u8,
    mic_muted: bool,
    led_on: bool,
    mic_volume: u8,
) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; REPORT_SIZE];
    buf[0] = REPORT_ID;
    buf[1] = (seq & 0x0F) << 4;
    buf[2] = OUTPUT_TAG;

    buf[VALID_FLAG0] =
        AUDIO_CONTROL_ENABLE | HEADPHONE_VOLUME_ENABLE | SPEAKER_VOLUME_ENABLE | MIC_VOLUME_ENABLE;
    buf[VALID_FLAG1] =
        AUDIO_CONTROL2_ENABLE | POWER_SAVE_CONTROL_ENABLE | MIC_MUTE_LED_CONTROL_ENABLE;

    let path = match target {
        Target::Speaker => PATH_SPEAKER,
        Target::Headset => PATH_STEREO_HEADSET,
    };
    buf[AUDIO_CONTROL] = path << OUTPUT_PATH_SHIFT;

    buf[HEADPHONE_VOLUME] = scale(volume, HEADPHONE_VOLUME_MAX);
    buf[SPEAKER_VOLUME] = scale(volume, SPEAKER_VOLUME_PS5_MAX);
    buf[MIC_VOLUME] = mic_volume.min(MIC_VOLUME_MAX);
    buf[MUTE_BUTTON_LED] = u8::from(led_on);
    buf[POWER_SAVE_CONTROL] = if mic_muted { MIC_MUTE } else { 0 };
    buf[AUDIO_CONTROL2] = match target {
        Target::Speaker => pre_gain & 0x07,
        Target::Headset => 0,
    };

    crc::seal(&mut buf);
    Ok(buf)
}

fn scale(volume: u8, max: u8) -> u8 {
    ((volume as u16 * max as u16) / 255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_the_kernel_struct() {
        let r = routing(0, Target::Speaker, 255, SPEAKER_PRE_GAIN).unwrap();
        assert_eq!(r.len(), 78, "BT report is 78 bytes incl. CRC");
        assert_eq!(r[0], 0x31);
        assert_eq!(r[2], 0x10, "tag must be set");
        // common starts at 3, and audio_control is common+7.
        assert_eq!(AUDIO_CONTROL, 10);
        assert_eq!(AUDIO_CONTROL2, 40);
        // reserved[24] then crc32 => common ends at 50.
        assert_eq!(COMMON + 47, 50);
    }

    #[test]
    fn speaker_and_headset_select_different_paths() {
        let sp = routing(0, Target::Speaker, 128, SPEAKER_PRE_GAIN).unwrap();
        let hs = routing(0, Target::Headset, 128, SPEAKER_PRE_GAIN).unwrap();
        assert_eq!(sp[AUDIO_CONTROL] >> OUTPUT_PATH_SHIFT, PATH_SPEAKER);
        assert_eq!(hs[AUDIO_CONTROL] >> OUTPUT_PATH_SHIFT, PATH_STEREO_HEADSET);
    }

    #[test]
    fn volume_stays_inside_documented_ranges() {
        let r = routing(0, Target::Speaker, 255, SPEAKER_PRE_GAIN).unwrap();
        assert!(r[HEADPHONE_VOLUME] <= HEADPHONE_VOLUME_MAX);
        assert!(r[SPEAKER_VOLUME] <= SPEAKER_VOLUME_PS5_MAX);
        assert!(r[MIC_VOLUME] <= MIC_VOLUME_MAX);
    }

    #[test]
    fn mic_is_muted_by_default() {
        let r = routing(0, Target::Speaker, 128, SPEAKER_PRE_GAIN).unwrap();
        assert_eq!(r[POWER_SAVE_CONTROL] & MIC_MUTE, MIC_MUTE);
        assert_eq!(r[MIC_VOLUME], 0);
    }
}
