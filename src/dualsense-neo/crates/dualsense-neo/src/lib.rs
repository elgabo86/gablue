//! `dualsense-neo` core: the low-level protocol for a DualSense over Bluetooth.
//!
//! The three things every feature needs and nothing it does not: hidraw
//! transport (`device`), the CRC seal shared by every report (`crc`), and the
//! `0x31` control plane (`control`) - audio routing and volume today, LEDs,
//! rumble and adaptive triggers as the driver grows.
//!
//! Deliberately free of the audio codec and PipeWire: the `0x32`-`0x39` audio
//! channel lives in `dualsense-neo-audio`, and system integration in
//! `dualsense-neo-pipewire`. That keeps this crate a lean dependency for
//! non-audio consumers (input, feedback, the suite).

pub mod control;
pub mod crc;
pub mod device;

pub use control::Target;
