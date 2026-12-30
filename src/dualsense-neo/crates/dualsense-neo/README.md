# dualsense-neo

Core protocol for talking to a Sony DualSense over **Bluetooth** HID: hidraw
transport, the CRC-32 seal every report needs, and the `0x31` control plane
(audio routing, volume, mute, and - as the driver grows - LEDs, rumble and
adaptive triggers). No audio codec and no PipeWire, so non-audio consumers depend
on it without pulling in libopus.

Part of the [dualsense-neo](https://github.com/forgerpl/dualsense-neo) workspace.
The wire format is documented, with sources and confidence tags, in the repo's
`SPEC.md`.

## License

Licensed under either of MIT or Apache-2.0 at your option.
