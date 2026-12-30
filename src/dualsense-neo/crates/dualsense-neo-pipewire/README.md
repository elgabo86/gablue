# dualsense-neo-pipewire

Streams audio to a Sony DualSense over **Bluetooth**, where the controller is
HID-only and mainline Linux does not support audio. Presents the pad as PipeWire
nodes - a speaker/headset sink, a microphone source, and a haptics sink - and
ships a supervising `daemon` for a systemd user service. Installs the
`dualsense-neo` binary.

Part of the [dualsense-neo](https://github.com/forgerpl/dualsense-neo) workspace.
See the repo `README.md` for install and usage, and `SPEC.md` for the wire
format.

## License

Licensed under either of MIT or Apache-2.0 at your option.
