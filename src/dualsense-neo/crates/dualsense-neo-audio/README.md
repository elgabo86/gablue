# dualsense-neo-audio

The DualSense Bluetooth **audio channel**: the `0x32`-`0x39` output-report
framing (speaker/headset Opus and waveform-haptics sub-packets) and the Opus
encoder, including the 48->45 kHz resample the pad's DAC needs. Builds on the
[`dualsense-neo`](https://crates.io/crates/dualsense-neo) core.

Part of the [dualsense-neo](https://github.com/forgerpl/dualsense-neo) workspace;
the wire format lives in the repo's `SPEC.md`.

## License

Licensed under either of MIT or Apache-2.0 at your option.
