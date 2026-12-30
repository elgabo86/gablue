//! `dualsense-neo-audio`: the DualSense Bluetooth audio channel.
//!
//! The `0x32`-`0x39` output-report framing (`report`) that carries the
//! speaker/headset Opus and waveform-haptics sub-packets, and the Opus `encoder`
//! (with the 48->45 kHz resample the pad's DAC needs). Depends only on
//! `dualsense-neo` core.

pub mod encoder;
pub mod report;
