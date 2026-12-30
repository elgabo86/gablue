# dualsense-neo - Bluetooth audio for the DualSense on Linux

A userspace driver that gives a Sony **DualSense** controller (`054C:0CE6`) its
**speaker, headset jack, microphone, and haptics over Bluetooth** - where
mainline Linux explicitly does not support any of it. Over USB the pad is a plain
audio device that already works; over **Bluetooth** it is HID-only, and
`drivers/hid/hid-playstation.c` says so verbatim: *"Bluetooth audio is currently
not supported."* This fills that gap.

It encodes audio to **Opus**, frames it into Sony's proprietary HID output
reports, writes them to the controller's `hidraw` node, and presents itself to the
system as normal **PipeWire** devices.

## What you get

| PipeWire device | What it is |
|---|---|
| **DualSense (Bluetooth)** - sink | Play system audio out the pad's speaker or 3.5 mm headset jack |
| **DualSense Microphone (Bluetooth)** - source | Record from the pad's built-in mic |
| **DualSense Haptics (Bluetooth)** - sink | Route audio to the grip actuators - *feel the bass* |

## Requirements

- Linux with **PipeWire**, **BlueZ** (pad paired over Bluetooth), and **libopus**.
- A logged-in desktop session - the shipped udev rule grants hidraw access to the
  active user via `uaccess`, so no group setup is needed.
- Rust toolchain, only if building from source.

## Install

### Ubuntu 24.04 / 26.04 (`.deb`)

From the [releases page](https://github.com/forgerpl/dualsense-neo/releases), download the `.deb` matching your Ubuntu release, then:

```sh
sudo apt install ./dualsense-neo_*.deb
systemctl --user enable --now dualsense-neo
```

The package installs the binary, the udev rule and the user service; the second
command enables it in your session (it is a *user* service, so it is not started
at install time).

### From source

```sh
cargo build --release
sudo install -Dm755 target/release/dualsense-neo            /usr/bin/dualsense-neo
sudo install -Dm644 packaging/dualsense-neo.service         /usr/lib/systemd/user/dualsense-neo.service
sudo install -Dm644 packaging/70-dualsense-bt.rules         /usr/lib/udev/rules.d/70-dualsense-bt.rules
sudo udevadm control --reload
systemctl --user daemon-reload
systemctl --user enable --now dualsense-neo.service
```

Now pair the pad over Bluetooth and it appears in `pavucontrol` / `wpctl` as an
output device. The service waits for it and (re)starts automatically on
connect/disconnect. See [`packaging/README.md`](packaging/README.md) for details.

## Usage

Once installed, it "just works" as a normal audio device. You can also run the
pieces by hand:

```sh
dualsense-neo daemon              # what the service runs: supervise the sink, hotplug-aware
dualsense-neo sink                # ALL THREE nodes: speaker/headset sink (auto-routes on
                                  #   jack detect) + haptics sink + microphone source;
                                  #   --no-mic / --no-haptics to opt out
dualsense-neo source              # standalone mic source only (diagnostic)
dualsense-neo haptics             # standalone haptics sink only (diagnostic)
dualsense-neo play file.wav       # play a 48 kHz WAV directly
dualsense-neo find                # show the detected controller
dualsense-neo mic --unmute        # mic mute / LED helpers
```

The microphone node is demand-gated: the pad's mic (and its firmware-driven
blinking LED) only runs while some application actually captures from it.

> **One at a time:** each command claims the controller exclusively - concurrent
> writers would interleave HID reports and corrupt the stream, so a second
> instance fails fast instead. The standalone `source` / `haptics` commands are
> diagnostic; normally you don't need them, because `sink` (and therefore the
> service) already exposes all three nodes.

Route audio with `pavucontrol` (or `wpctl set-default`). The 3.5 mm **jack** is
the good, loud, stereo path; the built-in speaker is a small mono transducer.

## How it works (in one breath)

PipeWire hands us 48 kHz audio → we resample to the pad's true **45000 Hz** DAC
rate (a hardware quirk that, uncorrected, plays everything a semitone flat - see
`SPEC.md`) → Opus-encode 10 ms frames → wrap them in HID output reports with a
CRC-32 → write to `hidraw`. The microphone comes back inside the input reports as
Opus and is decoded to PCM. Haptics are raw PCM sent to the grip voice-coils.

The full reverse-engineered wire format lives in [`SPEC.md`](SPEC.md), kept
honestly confidence-tagged.

## Notes & limitations

- **Bluetooth only.** Over USB the DualSense is a standard audio device already -
  this driver isn't needed (and won't grab the USB node).
- **The speaker is small and mono.** Fine for chimes/voice; for real audio use the
  headset **jack**.
- **Haptics are low-frequency** (3 kHz, 8-bit): great for bass/beats, not fidelity.
- **Mic capture can trigger harmless "battery low" notifications.** That's the
  kernel's `hid-playstation` misreading our mic reports as battery - the battery is
  fine. (A full driver that replaces `hid-playstation` would avoid this.)
- **Realtime scheduling** (`LimitRTPRIO` in the unit, or RTKit) prevents rare
  dropouts under load; it still runs without it.

## Acknowledgements - this stands on others' reverse engineering

The DualSense Bluetooth protocol was reverse-engineered by other people. This
project **re-implements from their documented layouts** rather than copying code,
but it would not exist without them - thank you:

- **[egormanga/SAxense](https://github.com/egormanga/SAxense)** (MPL-2.0) - the
  first public reverse engineering of this audio/haptics channel, and the cleanest
  framing struct. Credit requested by its README, and gladly given.
- **[awalol/DS5Dongle](https://github.com/awalol/DS5Dongle)** - the most complete
  reference: speaker, microphone, and haptics, both directions.
- **[awalol/dualsense-bt-haptics](https://github.com/awalol/dualsense-bt-haptics)**
  - its `Tools/HeadsetPlayMusic` is the smallest complete speaker example.
- **[nondebug/dualsense](https://github.com/nondebug/dualsense)** - authoritative
  USB and Bluetooth HID report descriptors.
- **[`hid-playstation.c`](https://github.com/torvalds/linux/blob/master/drivers/hid/hid-playstation.c)**
  (Linux kernel, GPL-2.0) - authoritative `0x31` control-report struct and the
  CRC-32 seed.
- Control-plane references consulted: `dualsensectl`, `pydualsense`,
  `DualSense-Windows`.

Please preserve these credits in derivative work, and mind the upstream licences
(notably SAxense's MPL-2.0) before reusing any of their code directly.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
