# DualSense Bluetooth audio - protocol specification

Wire-format reference for streaming audio to a Sony DualSense (`054C:0CE6`) over
Bluetooth. This document is the single source of truth for the driver and is
**updated as part of any change that teaches us something new**.

## How to read this document

Every factual claim carries a confidence tag. This project is mostly reverse
engineering, and the main way it goes wrong is an undocumented guess quietly
hardening into an assumed fact. So:

| Tag | Meaning |
|---|---|
| `VERIFIED` | Read directly from a primary source (kernel source, a device's own report descriptor, or working implementation code). Source is cited inline. |
| `INFERRED` | Deduced from correlated evidence across sources. Plausible, unconfirmed. |
| `UNKNOWN` | We are guessing, or copying a magic number without understanding it. |
| `OBSERVED` | Established on our own hardware. Outranks everything above it. |

**Rule: do not silently promote a tag.** Moving a claim to `OBSERVED` or
`VERIFIED` requires naming the evidence in the changelog at the bottom.

Last updated: 2026-07-22. **Audio works**: clean, correctly-pitched, continuous
playback to the headphone jack, verified by measurement rather than by ear (§4.1).
8 of 11 risk-register entries closed. Still open: the meaning of the `0x11`
control fields, and the two-frame header bit.

---

## 1. Overview

Over **USB**, the DualSense is a plain UAC1 audio device. `snd-usb-audio` binds it
with no quirks and exposes a 4-channel 48 kHz playback PCM and a 2-channel capture
PCM. Nothing needs writing. `VERIFIED` -
<https://github.com/nondebug/dualsense/blob/main/lsusb-descriptor-info.txt>

Over **Bluetooth**, the controller is HID-only. **There is no A2DP sink, and no
standard Bluetooth audio profile of any kind.** Speaker audio, microphone and
haptics all travel inside Sony-proprietary HID output reports on the L2CAP
interrupt channel.

`OBSERVED` - `bluetoothctl info` on our own paired controller
(`<controller-bdaddr>`, connected) advertises exactly two services:

```
UUID: Human Interface Device...  (00001124-...)
UUID: PnP Information            (00001200-...)
Class: 0x00002508
Modalias: usb:v054Cp0CE6d0100
```

No Audio Sink (`0x110B`), no AVDTP, no Headset/Handsfree. The Class of Device
confirms it independently: major class `0x05` (Peripheral), minor class Gamepad,
and of the service-class bits only bit 13 (Limited Discoverable) is set - **bit 21,
the Audio service class, is clear**. The controller does not present itself as an
audio-capable Bluetooth device at all, so the HID path is not a workaround for an
unusable profile; it is the only path in existence.

Mainline `drivers/hid/hid-playstation.c` states the driver-side position outright:

```c
/* Bluetooth audio is currently not supported. */
```

`VERIFIED` - mainline source.

> **The DualShock 4 is not a guide here.** The DS4 carried **SBC** in reports
> `0x14`-`0x19`. The DualSense carries **Opus** in a different, TLV-framed
> container. The parameters widely quoted from the SensePost blog post
> (`rate=32000, bitpool=25, blocks=16, subbands=8`) are DS4 figures and do not
> apply. Press coverage describing Sony as "repurposing the A2DP channels" is
> also imprecise - no AVDTP is involved anywhere in this path.

---

## 2. Transport

### 2.1 Report ladder

The Bluetooth HID report descriptor declares these output reports. **`OBSERVED`** - dumped
from our own controller (`hidraw1`, `HID_ID=0005:0000054C:00000CE6`, firmware as of
2026-07-21) and decoded item by item; every size below matches exactly. Independently
`VERIFIED` against
<https://github.com/nondebug/dualsense/blob/main/report-descriptor-bluetooth.txt>

| Report ID | Payload bytes | Total (incl. ID) |
|---|---|---|
| `0x31` | 77 | 78 (also the only **input** report) |
| `0x32` | 141 | 142 |
| `0x33` | 205 | 206 |
| `0x34` | 269 | 270 |
| `0x35` | 333 | 334 |
| `0x36` | 397 | 398 |
| `0x37` | 461 | 462 |
| `0x38` | 525 | 526 |
| `0x39` | 546 | 547 |

This is the DS4 ladder (`0x11`…`0x19`) shifted by `0x20`. Since only input `0x31`
is declared, **microphone data comes back inside the 78-byte input report**, not
on a large input report. `OBSERVED` - in our own dump, `0x31` is the only report ID
in the vendor collection carrying an `Input` (`81 02`) item; `0x32`-`0x39` are
`Output` (`91 02`) only.

Decoded from our dump, for reference (`06 00 ff` Usage Page Vendor, `75 08` Report
Size 8 apply throughout):

```
85 31  09 31  95 4d  91 02      Output 0x31, 77 B
       09 3b         81 02      Input  0x31, 77 B
85 32  09 32  95 8d  91 02      Output 0x32, 141 B
85 33  09 33  95 cd  91 02      Output 0x33, 205 B
85 34  09 34  96 0d 01  91 02   Output 0x34, 269 B
85 35  09 35  96 4d 01  91 02   Output 0x35, 333 B
85 36  09 36  96 8d 01  91 02   Output 0x36, 397 B
85 37  09 37  96 cd 01  91 02   Output 0x37, 461 B
85 38  09 38  96 0d 02  91 02   Output 0x38, 525 B
85 39  09 39  96 22 02  91 02   Output 0x39, 546 B
```

The descriptor also declares feature reports `0x05`, `0x08`, `0x09`, `0x20`, `0x22`,
`0x80`-`0x83`, `0xF0`-`0xF7` under vendor usage page `0xFF80` (calibration, pairing
info, firmware info, and Sony's test/service reports). Not needed for audio.

### 2.2 Size limits

hidraw does **not** validate write length against the report descriptor;
`hidraw_send_report()` only rejects `count > HID_MAX_BUFFER_SIZE` (16 KiB) and
`count < 2`. The real ceiling is the L2CAP outgoing MTU: `l2cap_chan_send()`
returns `-EMSGSIZE` when `len > chan->omtu`, and BlueZ's input plugin leaves
`omtu` at `L2CAP_DEFAULT_MTU` = **672**. The largest report (`0x39`: 547 B + the
1-byte HIDP header) is 548 B, so everything fits. `VERIFIED` by source reading;
**not yet confirmed empirically at 547 B on hardware** - see open question 7.

Empirically confirmed by others at smaller sizes: 142 B (SAxense, Linux hidraw),
334 B (dual-pod-shock on Linux hidraw; HeadsetPlayMusic on Windows hidapi).

### 2.2.1 `write()` success proves NOTHING about delivery

**`OBSERVED` 2026-07-21, and it invalidates the obvious test.** Every report in
the ladder returned its full byte count from `write()` on `/dev/hidraw1`:

```
0x32 142B -> 142    0x36 398B -> 398
0x33 206B -> 206    0x37 462B -> 462
0x34 270B -> 270    0x38 526B -> 526
0x35 334B -> 334    0x39 547B -> 547
```

So did a deliberately over-MTU **673-byte** write, which *cannot* have been
delivered: 673 + the 1-byte HIDP header = 674 > the 672-byte L2CAP MTU.

The reason is the uhid path. `write()` → `hidraw` → `__hid_hw_output_report()` →
uhid only **queues** the report to the uhid character device. `bluetoothd` reads
it from there and performs the L2CAP send later, in userspace. There is no path
for that send's error to propagate back to our already-returned `write()`.

**But delivery itself is fine - confirmed independently.** `btmon` plus a
physical haptics buzz show that reports really do reach the controller and are
acted on. See §2.2.2. The problem is purely that `write()` cannot *tell* you.

**Consequences for the driver:**

1. Never treat a successful `write()` as confirmation. It reports queueing only.
2. Delivery must be confirmed out-of-band - `btmon` on the interrupt channel, or
   an observable physical effect (haptics buzzing, audio, lightbar change).
3. There is no in-band backpressure signal, so pacing cannot be driven by
   `write()` blocking. It must be driven by a clock. (See open question 2.)

**Side effect - over-MTU writes appear to kill the HID session silently.**
Shortly after the 673-byte write, the controller's hidraw node disappeared and
`/proc/bus/input/devices` showed zero Bluetooth input devices. Critically,
BlueZ still reported the device as **`Connected: yes`** with its full UUID list
intact. `OBSERVED`

So the ACL link stayed up while the **HID session was torn down** - presumably
bluetoothd's input plugin hit an error on the interrupt channel and dropped the
uhid device without disconnecting. This is a nasty failure mode for a driver:

- It is **silent**. Our `write()` had already returned success (§2.2.1), and
  BlueZ's device state still says connected.
- It does **not self-heal**. Nothing in BlueZ considers the device broken, so no
  reconnect is attempted. It needs an explicit `disconnect` + `connect`, or a
  controller power-cycle.
- **Detection must be by hidraw node disappearance**, not by BlueZ connection
  state. A long-running daemon has to watch for its fd going stale (udev, or
  `write()` finally returning `ENODEV`) and re-resolve the device.

Causation is `INFERRED`, not proven - an idle timeout would look identical - but
the timing was immediate and the mechanism is plausible. **Never send a report
larger than the declared size for its ID.** The ladder exists for a reason.

### 2.2.2 Delivery confirmed on the wire, at every declared size

**`OBSERVED` 2026-07-21.** With `btmon` capturing the HCI transport, 25 haptics
reports were sent at each of three sizes. All 75 appeared on the air, on the HID
interrupt channel (CID 66), with **zero errors and zero disconnects** in a 159 s
capture - and the controller physically vibrated.

| Report | On-wire bytes | ACL `dlen` | Sent | Seen |
|---|---|---|---|---|
| `0x32` | 142 | 147 | 25 | 25 |
| `0x35` | 334 | 339 | 25 | 25 |
| `0x39` | **547** | 552 | 25 | 25 |

`dlen` = 4 (L2CAP header) + 1 (HIDP `0xA2`) + report size. The largest declared
report therefore transits fine, well inside the 672-byte MTU. **Nothing needs
splitting, and raw L2CAP is not required.**

Captured `0x39` report, decoded - the framing in §3 is confirmed byte-for-byte:

```
a2 39 00 91 07 fe 00 00 00 00 ff 00 92 40 80 80 9c 9c b5 b5 ...
│  │  │  │  │  └───── control payload ─────┘  │  │  └ haptics PCM
│  │  │  │  └ len 7                           │  └ len 0x40 = 64
│  │  │  └ 0x11 | sized                       └ 0x12 | sized
│  │  └ seq 0   (next report: 0x10 = seq 1, and counter byte 0x01)
│  └ report ID
└ HIDP transaction byte
```

**Inbound load.** The controller streams input reports (`0x31`, ACL `dlen` 83)
continuously at a measured **~478 Hz** - nominally 500 Hz. That traffic shares
the ACL link with our audio, which at 100 reports/s of 548 B is a much smaller
packet count but a much larger byte count. Relevant to open question 2 (pacing)
and 4 (contention).

### 2.3 Access path

Modern BlueZ connects BT HID via **uhid**, so the controller appears as a normal
hidraw node (`/sys/devices/virtual/misc/uhid/0005:054C:0CE6.*/hidraw`) and a plain
`write(2)` is sufficient. **No BlueZ reconfiguration is required.** `VERIFIED`

Raw L2CAP is a **fallback only**, if hidraw proves unusable or we need to own
packet timing: set `DisablePlugins=input` in `/etc/bluetooth/main.conf`, restart
bluetoothd, connect `AF_BLUETOOTH`/`BTPROTO_L2CAP` sockets to PSM `0x11` (control)
and `0x13` (interrupt), and prefix outbound data with the HIDP transaction byte
`0xA2`. Requires root.

---

## 3. Framing

Inside output reports `0x32`-`0x39`:

```
[0]        report ID
[1]        seq << 4                 4-bit sequence number, wraps at 16
[2..]      one or more sub-packets:
             hdr  = pktID(bits 5..0) | twoFrames << 6 | sized << 7
             len                      present only when `sized`
             payload[len]
...        zero padding to the fixed report size
[N-4..N-1] CRC-32, little-endian
```

`VERIFIED` - struct `packet_t { uint8_t pid:6; bool unk:1, sized:1; uint8_t
length; uint8_t data[]; }` in
<https://github.com/egormanga/SAxense/blob/HEAD/SAxense.c>, corroborated by
DS5Dongle and HeadsetPlayMusic.

### 3.1 Sub-packet IDs

| ID | Meaning | Payload |
|---|---|---|
| `0x11` | audio/haptics control + config | 7 B (also seen as 6 and 1) |
| `0x12` | haptics PCM | 64 B |
| `0x13` | internal speaker, Opus | 200 B |
| `0x16` | 3.5 mm headset jack, Opus | 200 B |

`VERIFIED` by use in working code. The `0x13` vs `0x16` distinction is confirmed
by an explicit comment in HeadsetPlayMusic: `// Speaker: 0x13 Headset: 0x16`.

**Combining sub-packets in one report** - `OBSERVED` 2026-07-23 on our hardware:
a single `0x35` carrying `0x11` control (mask `0xFE` *or* `0xFF` with the
mic-enable bit) + one 200 B Opus frame (`0x13`) + one 64 B haptics frame
(`0x12`), in that order, is accepted: audio plays cleanly, the actuators run,
and mic capture streams back concurrently (full triple-duplex; verified in an
18 s three-path acoustic test - speaker tone recorded via microphone, 80 Hz
haptic energy likewise, `ds-mic` capture live during playback - plus ~80 s of
combined-report streaming). Order chosen so control+audio stay a byte-identical
prefix of
the known-working audio-only stream; other orders untested. Prior art never
combines audio and haptics in one report - each reference implementation sends
only its own pair.

### 3.2 CRC-32

CRC-32, reflected, polynomial `0xEDB88320`, computed over the HIDP transaction
byte `0xA2` followed by the report bytes **excluding** the trailing 4. Stored
little-endian in the last 4 bytes. Equivalent to initialising the running CRC to
`~0xEADA2D49` and starting at report byte 0. `VERIFIED` - matches
`PS_OUTPUT_CRC32_SEED 0xA2` in `hid-playstation.c` and the identical `crc32()` in
SAxense.c and HeadsetPlayMusic.

Implementation note: prepend `0xA2` to the buffer you hash rather than
hand-rolling the magic initial value. Same result, obviously correct.

---

## 4. Codec

Speaker and headphone audio is **Opus**. `VERIFIED` - identical parameters in two
independent implementations:

```c
opus_encoder_create(48000, 2, OPUS_APPLICATION_AUDIO, &error);
opus_encoder_ctl(encoder, OPUS_SET_EXPERT_FRAME_DURATION(OPUS_FRAMESIZE_10_MS));
opus_encoder_ctl(encoder, OPUS_SET_BITRATE(200 * 8 * 100));   /* 160 kbit/s */
opus_encoder_ctl(encoder, OPUS_SET_VBR(false));
```

160 000 bit/s CBR at 10 ms per frame yields **exactly 200 bytes per frame**, which
is why the audio sub-packet length is a constant. If a frame ever encodes to
anything other than 200 B, VBR has leaked in - assert on this.

- **Microphone** (controller → host): Opus, 48 kHz **mono**, 480 samples (10 ms),
  **71 bytes** per frame. `VERIFIED` - DS5Dongle.
- **Haptics**: raw **signed** 8-bit PCM (`s8`), 2 channels interleaved,
  **3000 Hz**, 64 B per frame (= 32 samples/channel = 10.667 ms).
  `VERIFIED` (rate/size/layout, SAxense) + **`OBSERVED`** (signedness, below).

  Signedness was ambiguous in the prior art - SAxense's own README shows
  `ffmpeg -f s8` in one example and `audio.format=u8` in another - and was
  settled by a **wraparound** experiment on our controller. A small sine
  (amplitude ±20, 60 Hz) sits harmlessly inside one format's range but straddles
  the other's sign boundary, where consecutive samples slam between `+127` and
  `-128`:

  | Test | Felt |
  |---|---|
  | sine centred `0x00`, ±20 | **subtle and quiet** → no wrap → `s8` |
  | sine centred `0x80`, ±20 | harsh → wraps → not `u8` |
  | DC hold `0x80` | thump → `0x80` = −128, full deflection |

  Note ±90 sine tests are **useless** as a discriminator: at that amplitude both
  interpretations wrap, and both feel harsh.

  Residual doubt: a DC hold of `0x00` also produced a thump, where `s8` predicts
  silence. Best explanation is the onset transient of the haptics stream starting
  (the `0x11` control sub-packet appears to click the coil regardless of sample
  values), since a DC hold of `0x80` thumped too. That is an explanation, not a
  proof - if haptics ever sound wrong, re-open this.

  **Actuator character (`OBSERVED` 2026-07-22, `dualsense-neo haptics`).** Driving a
  real 40→400 Hz waveform sweep through `0x12`, the actuators are **tactile at low
  frequency and audible at high**: the *felt* vibration is strongest **low, in the
  ~40-130 Hz band**, and toward ~350-400 Hz the coil stops shaking and starts
  making *sound* (it is a wideband voice coil, i.e. a tiny speaker). Consequences:
  a pure low **sine** is felt much better than a low **square** (the square's
  energy leaks into the audible harmonics), and **"feel the bass" is the natural
  use case** - a 120 BPM kick bassline at ~40-60 Hz is felt as distinct pulses.
  The waveform-haptics sink (`src/haptics.rs`) exposes exactly this as a second
  PipeWire `Audio/Sink`; because `0x12` rides the audio reports, there is **no
  `hid-playstation` contention** (unlike `0x31` LED/rumble). Delivery reconfirmed
  on the wire: 740 `0x12` sub-packets in a 6 s play.


### 4.1 The controller's DAC runs at 45000 Hz, not 48000

**`OBSERVED` 2026-07-22. This is the single most consequential finding here, and
it does not appear in any prior art.**

Encode a 440 Hz tone at 48 kHz, send it as 480-sample (10 ms) Opus frames, and it
comes out of the headphone jack at **412.50 Hz**:

```
412.50 / 440 = 0.93750 = 480/512   exactly
```

Measured from a recording of the jack output, stable to five decimal places
across 20 s. The pad plays each 480-sample frame over **10.667 ms** - i.e. its
audio clock is **45000 Hz**, and a 10 ms Opus frame is stretched to 10.667 ms.

Two things follow, and they explain every symptom we chased:

1. **Audio encoded straight from 48 kHz plays 6.25 % flat** - 109 cents, near
   enough a semitone. On a sine it just sounds like a different note, which is
   why it is easy to miss; on music it is obvious once you know.
2. **Frames must be sent every 10.667 ms, not 10 ms.** At 10 ms we deliver 100
   frames/s to a device consuming 93.75, overrunning its buffer. It plays
   cleanly until the buffer fills - about 8 s in our case - and is then silent
   until the buffer drains. This is exactly the "worked once, never again"
   behaviour recorded in risk item 9.

**The fix is to resample to 45000 Hz before encoding.** Then 480 encoded samples
represent 10.667 ms of real audio, the frame rate matches the pad's consumption
rate, and pitch is correct. One change fixes both problems, because they are the
same problem.

Verified after implementing it - same tone, same 60 s file, recorded from the
jack:

| | 48 kHz, 10 ms interval | 45 kHz, 10.667 ms interval |
|---|---|---|
| pitch | 412.50 Hz (−109 cents) | **439.91 Hz (−0.4 cents)** |
| dropouts | 7 in 21 s | **0 in 46 s** |
| pitch stability | drifts | ±0.02 Hz over 45 s |

The residual −0.4 cents is within the error of a phone microphone and AAC
compression; we cannot distinguish it from zero.

**On the prior art.** The reference implementations use a 10.667 ms send
interval, which is *correct* - we were wrong to doubt it, and the reasoning that
"10 ms of audio per report means 10 ms per report" is the trap. But they encode
from 48 kHz without resampling, so their output should be a semitone flat too.
None of them mention it. `INFERRED` - we have not tested their binaries.

**Both output paths share this clock.** The internal speaker (`0x13`) measures
439.90-439.98 Hz (−0.1 to −0.4 cents) over 58 s of continuous audio, matching the
headphone jack (`0x16`) at 439.91 Hz. So the 45 kHz rate is a property of the
controller, not of one output path, and the same compensation serves both.
Speaker second-harmonic distortion is about −45 dB, which is respectable for a
transducer that size. `OBSERVED`

Tooling: `tools/glitch_period.py` measures dropout timing and pitch from a
recording. Recording the jack and measuring beats listening: the difference
between "a fixed number of reports" and "a rate mismatch" is a standard
deviation, not something an ear can judge.


### 4.2 Buffer behaviour, clock drift, and why repeated plays glitch

**`OBSERVED` 2026-07-22.** A single **90 s continuous** tone, measured from a
fixed mic (Scarlett + ZDM-1), was flawless: 0.0 % glitch windows in every 10 s
block, THD flat at −42.4 dB (= the Opus floor) end to end. Continuous playback is
solid.

But **repeated short plays with short gaps glitch progressively**: three 30 s
runs 2 s apart went clean → glitchy-from-20 s → glitchy-throughout. The pad's
audio buffer **persists between our streams and does not drain in 2 s**, so each
run starts fuller than the last until it overflows. With an 8 s idle before each
run, single runs are clean again. This is not distortion in the codec sense - it
is buffer over/underrun, audible as crackle.

**There is a small host-vs-pad clock offset (~200 ppm).** An interval sweep from
a cold buffer:

| send interval | glitch rate (25 s) |
|---|---|
| 10665 µs | 0.8 % clean |
| 10667 µs (= 480/45000) | 2.4 % clean, slight late drift |
| 10669 µs | 0.8 % clean, flattest |
| 10671 µs | 78 % - glitchy |

The minimum sits near **10669 µs**, matching the −0.4-cent pitch measurement
(§4.1) - both point to an effective rate of ~44991 Hz rather than the nominal
45000. The most likely cause is ordinary crystal tolerance between the host
oscillator and the pad's: 200 ppm between two independent clocks is normal, and
we **cannot tell from this rig** whether the pad is exactly 45000 and our clock
runs slow, or the reverse. So the difference between 10667 and 10669 is chasing
*this session's* clock offset, not a fixed property of the controller.

**Consequences for the driver:**

- The default interval stays the principled `480 / 45000 = 10667 µs`. It gives
  clean continuous playback; the residual drift is ~1 frame per ~50 s, tens of
  frames below the point where a single song would glitch.
- **A robust sink cannot rely on any fixed interval.** Open-loop, *some* drift is
  unavoidable because the two clocks are independent. Milestone 2 needs to (a)
  start each stream from a drained/known buffer, and (b) ideally track the pad's
  consumption so the buffer level self-regulates - which is what a PipeWire
  clock/resampler does anyway.
- Whatever `0x11 AudioBufferLength` controls (risk item 1), it did not prevent
  the overrun; buffer depth is not obviously tunable from our side yet.

**`OBSERVED` 2026-07-22 - Milestone 2 outcome (the PipeWire sink).** With a
proper sink there are *three* clocks, not two: the PipeWire graph (fills a ring),
the writer thread (drains it), and the pad DAC. Findings:

- A fixed writer interval reproduces the drift exactly as predicted: audio is
  clean for a few minutes, then the ring slowly walks into underrun and jitters.
  Steering the writer interval by ring-fill level (a gentle proportional
  controller, `sink::paced_interval`) locks the writer's *average* rate to the
  graph's and holds the ring steady - **0 ring underruns over 3+ min** of
  continuous playback, verified from the daemon's own counter. This closes the
  *graph-vs-writer* term.
- The *graph-vs-pad* term stays open: the pad still exposes no consumption signal
  we have found, so that residual drift now lives in the pad's own buffer instead
  of our ring. Not yet corrected.
- A separate, **non-protocol** glitch showed up: rare "big" dropouts that are
  *not* ring underruns. Cause is the writer thread being preempted (the dev
  container denies realtime scheduling - `rtprio` limit 0, no `CAP_SYS_NICE`),
  which starves the pad directly. A bigger ring cannot help a *writer* stall; the
  fix is `SCHED_FIFO`, i.e. an environment/capability change, not a driver one.

---

## 5. Reference report layout

Report `0x35` (334 B) carrying one Opus frame to the speaker or the headset jack.
This is the smallest known-good complete example; mirror it byte-for-byte before
attempting anything cleverer. `VERIFIED` -
<https://github.com/awalol/dualsense-bt-haptics/blob/HEAD/Tools/HeadsetPlayMusic/HeadsetPlayMusic/Program.cs>

| Offset | Value | Notes |
|---|---|---|
| `[0]` | `0x35` | report ID |
| `[1]` | `seq << 4` | seq increments per report, wraps at 16 |
| `[2]` | `0x91` | `0x11 \| sized` - control sub-packet |
| `[3]` | `0x07` | control payload length |
| `[4]` | `0b01111110` | mic off; `0b01111111` = mic on. Bit 6 is mandatory. `UNKNOWN` semantics |
| `[5..8]` | see §6 | volume-ish fields; the reference calls these guesses |
| `[9]` | counter | `+= 2` per report `UNKNOWN` why 2 |
| `[10]` | - | remainder of the 7-byte control payload |
| `[11]` | `0x93` or `0x96` | `0x13 \| sized` speaker / `0x16 \| sized` headset jack |
| `[12]` | `0xC8` (200) | Opus frame length |
| `[13..212]` | Opus frame | exactly 200 B |
| `[213..329]` | `0x00` | padding to the fixed report size |
| `[330..333]` | CRC-32 LE | over `0xA2` + `[0..329]` |

DS5Dongle uses report `0x39` (547 B) instead, packing two haptics frames and two
Opus frames per report with header bit 6 set. That is the more efficient target
once `0x35` works.

---

## 6. Control plane - report `0x31`

Report `0x31` (`SetStateData`, 78 B over BT) carries **routing and volume**, not a
stream enable. There is no "enable BT audio" bit anywhere; the working
implementations enable audio purely by *sending* a `0x11` control sub-packet
followed by audio data. `VERIFIED` by absence and by implementation behaviour.

Field offsets are already exact in `struct dualsense_output_report_common` in
`drivers/hid/hid-playstation.c` - **mirror that struct rather than re-deriving
it**. Relevant bits: `VALID_FLAG0` bits 5/6/7 (speaker volume, mic volume, audio
control enables), `VALID_FLAG1` bit 7 (audio control 2),
`DS_OUTPUT_AUDIO_FLAGS_OUTPUT_PATH_SEL` = `GENMASK(5,4)` with
`0=L-R-X 1=L-L-X 2=L-L-R 3=X-X-R`, `DS_OUTPUT_AUDIO_FLAGS2_SP_PREAMP_GAIN` =
`GENMASK(2,0)`, and the mute bits in `power_save_control`. Ranges:
`VolumeHeadphones` max `0x7f`, `VolumeSpeaker` (the PS5 itself uses `0x3d`-`0x64`),
`VolumeMic` max `0x40`. `VERIFIED`

The `0x11` sub-packet's own volume-looking bytes are a **separate, undocumented
thing** - DS5Dongle's source comments them as "guess but no work". Prefer the
`0x31` control plane for volume until proven otherwise.

### 6.1 `valid_flag0` bit 4 is required, and the kernel does not define it

**`OBSERVED` 2026-07-21 - this is what stood between us and first sound.**

`valid_flag0` bit 4 is `AllowHeadphoneVolume`. It gates whether the
`headphone_volume` byte is honoured. **Without it, headphone output is silent no
matter what else is correct.**

It is **absent from `hid-playstation.c`**, which defines only bits 5/6/7
(speaker volume, mic volume, audio control). The kernel never sets headphone
volume, so it never needed the bit. Mirroring the kernel struct - normally the
right move, and what this document recommends elsewhere - therefore inherits a
hole exactly where audio needs it. The bit is documented only in the Game
Controller Collective wiki's `SetStateData` (`0.4 AllowHeadphoneVolume`).

```
VALID_FLAG0: 0x10 headphone volume | 0x20 speaker volume
           | 0x40 mic volume       | 0x80 audio control
```

**The `0x31` report is required at all**, which the prior art obscures:
HeadsetPlayMusic never sends one and still produced sound, presumably because
its controller had been configured by a PS5 beforehand and retained the volume.
A pad that has only ever been paired to a PC has no such state, and stays silent
until told its headphone volume.

Confirmed by single-variable change: the same binary, same report bytes, same
Opus stream, silent without bit 4 and audible with it.

> **Resolved.** This bit is necessary but was not sufficient: the first run
> played for 8 seconds and then everything went silent, which looked like
> mysterious state. It was a buffer overrun from sending frames 6.25 % too fast.
> See §4.1.

### 6.2 Speaker pre-amp gain: 5 is the clean ceiling

**`OBSERVED` 2026-07-22.** `audio_control2` bits 2..0
(`DS_OUTPUT_AUDIO_FLAGS2_SP_PREAMP_GAIN`) set the internal speaker's pre-amp gain.
`hid-playstation` uses **2**, and we had assumed higher distorted - but that was
never tested. Swept by ear on bass-heavy music at full `VolumeSpeaker`: **5 is the
loudest value that stays clean; 6 audibly distorts the low end.** The driver now
defaults to **5** (overridable via `--pre-gain 0..7`), a large and clearly audible
gain over the kernel's 2 - the speaker was badly under-driven before. Only the
speaker path uses it; the headset jack keeps 0.

---

## 7. Microphone (input direction)

**`0x31` is two report variants sharing one ID**, told apart by **bit 1 of report
byte 1**: a *gamepad-state* report, or a *mic-audio* report. They interleave on
the wire - measured ~99 mic reports/s alongside ~464 gamepad reports/s, so the
gamepad keeps working during capture (full duplex). `OBSERVED` 2026-07-22, our
own capture. (DS5Dongle `main.cpp` handles the mic variant then `return`s, never
mixing it with gamepad parsing - consistent.)

**Enabling capture:** send a `0x11` control with the mic bit set (mask `0xFF` -
our `variant_fe_mic`, which keeps the working `0xFE` audio family) in the output
stream, plus a `0x31` clearing the mic gate (`POWER_SAVE_CONTROL` MIC_MUTE) and
setting mic volume. The pad then streams mic-audio reports. `OBSERVED`.

**Mic-audio report layout** (78 B as read from hidraw, no HIDP header):

```
[0]     0x31
[1]     (seq<<4) | 0x03      bit 0 set, bit 1 = mic flag
[2]     UNKNOWN              seen 0x00 and 0x10
[3..]   Opus frame - 48 kHz MONO, 480 samples (10 ms)
```

Every frame decodes to exactly 480 samples; real room audio recovered at useful
level (peak −7.6 dBFS, clearly structured spectrum, not decode garbage).
`OBSERVED`. Report byte 2 still `UNKNOWN` (risk item 12).

### 7.0 The mute LED can lie: covert capture is demonstrated

**`OBSERVED` 2026-07-22.** The mic recorded **real audio while the mute LED was
solid lit**, and on the DualSense a solid-lit mute LED means **muted**. So the
displayed LED did not reflect the true state: the light can lie, and covert
capture is possible on this firmware.

**Why it works, and why it needs no LED trickery on our part.** Mic capture rides
the **audio channel** entirely: enable via the `0x11` control inside the
`0x32`-`0x39` output reports, mic audio returns in the `0x31` mic-variant input
(§7). The **mute LED** is driven by a *separate* mechanism -- the `0x31`
`SetStateData` mute state / mute gate, which `hid-playstation` and the firmware
manage and which **has no knowledge that BT audio exists**. The two subsystems are
orthogonal. So while we streamed the mic through the audio channel, the mute state
sat in its lit "muted" condition, untouched. This holds in **normal operation of
`dualsense-neo source`** -- we do not command the LED at all; it simply stays lit while
we record. Verified capture: 700 mic reports over 7 s, real audio at -24 dBFS,
with the LED solid lit throughout.

**The one thing we could NOT cleanly isolate** (and where earlier drafts of this
section over-reached, then over-retracted): whether the *host* can
**deterministically command** `mute_button_led` to an arbitrary value. That is
confounded because **`hid-playstation` co-writes `0x31` at ~50 Hz** whenever the
mute/LED state changes (`btmon`: 0 host->pad TX idle, then ~250 `0x31` in ~5 s
after one poke, with `dualsense-neo` already exited), out-writing us ~50:1. So the LED
*control* question is open pending a single-writer setup (the suite). **But that
narrower question does not affect the conclusion above:** covert capture follows
from capture being orthogonal to the LED, which is demonstrated -- not from
winning the LED-write race.

The byte offset itself is not in doubt: `mute_button_led` at **common+8** (report
byte 11), enable `valid_flag1` bit 0, confirmed by `hid-playstation` and
DS5Dongle's `SetStateData` (`/* 8 */ MuteLightMode`). `VERIFIED`.

Stated plainly for anyone worried about privacy: on this firmware you **can**
record over Bluetooth while the mute light shows "muted." Risk item 13 (can the
host *choose* the LED state) remains open; the covert *outcome* does not.


### 7.1 Jack detection, and the fact that the pad does NOT auto-route

**`OBSERVED` 2026-07-22.**

**Routing is entirely the host's choice.** Sub-packet `0x13` plays from the
internal speaker *even with headphones plugged in*, and plugging them in
mid-stream changes nothing. The controller does not mute the speaker, does not
re-route, and does not care. Whatever we address, it plays. Convenient - the
behaviour is deterministic - but it means the host is responsible for choosing.

**The jack state is readable from input report `0x31`, byte 55:**

```
byte 55 = status[1]
  bit 0  HP_DETECT    headphones present
  bit 1  MIC_DETECT   a microphone is present
  bit 2  MIC_MUTE     mic hardware-muted (reads back what we set via 0x31)
```

Offsets follow `struct dualsense_input_report` in `hid-playstation.c`:
`status[3]` sits at offset 52 of the common report, and over Bluetooth the common
report starts at **byte 2** (the kernel parses `&data[2]`; USB uses `&data[1]`),
putting `status[1]` at byte 55.

Measured across two captures with the controller held still:

| | reports | byte 55 | HP | MIC | MUTE |
|---|---|---|---|---|---|
| unplugged | 1488 | `0x04` | 0 | 0 | 1 |
| headphones in | 2534 | `0x05` | 1 | 0 | 1 |

**Zero variance** in either capture. `MIC_DETECT` stayed 0 because the headphones
used have no microphone. `MIC_MUTE` reading 1 in both is a self-consistency
check: that is the hardware mute our own `0x31` requested, read back.

The driver therefore reads this bit and picks `0x16` or `0x13` accordingly.
`hid-playstation` implements the same detection but **only over USB**, since it
treats Bluetooth audio as unsupported - over Bluetooth we read it ourselves.

Method note: `tools/jack_watch.py` finds bits like this by capturing two labelled
states and reporting bits that are *stable within* each but *differ between*
them. A naive diff is useless here - sticks, gyro, timestamps and the sequence
counter change constantly and swamp the signal.

---

## 8. Open questions / risk register

| # | Question | Tag | How we settle it |
|---|---|---|---|
| 1 | `0x11` control payload **field meanings**. The length rule is now understood: the first byte is a field-presence mask and `popcount(mask & 0xFE)` equals the payload length. What the individual bytes *mean* is still unknown. | `INFERRED` (length rule) / `UNKNOWN` (fields) | Bit-flip sweep now that audio plays |
| ~~2~~ | ~~Pacing: 10 ms vs 10.667 ms~~ | **CLOSED** | **10.667 ms is correct.** The pad's DAC runs at 45000 Hz, so a 480-sample frame occupies 10.667 ms. There was no contradiction - resample to 45 kHz and both the rate and the pitch come right. See §4.1 |
| 3 | Header bit 6 = "two frames follow" | `INFERRED` | Only matters when we move to report `0x39` |
| ~~4~~ | ~~Contention with `hid-playstation`~~ | **CLOSED** | **Not a problem.** Audio plays with the kernel driver still bound to the device; no unbinding needed |
| ~~5~~ | ~~Does the DualSense advertise an A2DP sink (UUID `0x110B`)?~~ | **CLOSED** | **No - and no audio profile at all.** Only HID + PnP are advertised, and the CoD Audio service-class bit is clear. See §1 |
| ~~6~~ | ~~Haptics PCM sample signedness (s8 vs u8)~~ | **CLOSED** | **`s8`.** Settled by a wraparound test, not by ear alone. See §4 |
| ~~7~~ | ~~Does a 547-byte report actually reach the controller?~~ | **CLOSED** | **Yes.** All of `0x32`/`0x35`/`0x39` seen on the interrupt channel via `btmon`, no errors, and the pad buzzed. See §2.2.2 |
| ~~8~~ | ~~Does this firmware's report descriptor match the published one?~~ | **CLOSED** | **Yes, exactly.** Dumped and decoded 2026-07-21; see §2.1 |
| ~~11~~ | ~~Audio transient / distortion~~ | **EXPLAINED** | **Buffer over/underrun from clock drift, not codec distortion.** Continuous playback is clean (90 s, 0 glitches); repeated short plays glitch because the pad's buffer persists between streams and does not drain in a 2 s gap. A ~200 ppm host-vs-pad clock offset means open-loop drift is unavoidable over long runs. See §4.2 |
| ~~10~~ | ~~Jack detection~~ | **CLOSED** | **Input `0x31` byte 55 bit 0.** Also established: the pad never auto-routes, so the host chooses. Still open for a sink: re-reading it *during* playback to follow mid-stream changes. See §7.1 |
| ~~9~~ | ~~Audio played once and did not reproduce~~ | **CLOSED** | **Buffer overrun.** At 10 ms we fed 100 frames/s to a device consuming 93.75; it played until the buffer filled (~8 s) then stayed silent. Not a power-save or state-change issue. See §4.1 |
| 12 | Mic-audio report **byte 2** meaning (seen `0x00` and `0x10`). Capture itself is now working and decoded (§7). | `UNKNOWN` | Correlate byte 2 against mic state / frame index |
| 13 | **Can the host deterministically *choose* the mute-LED state** (e.g. drive `mute_button_led` to any value at will)? Distinct from the covert *outcome*, which is **settled**: we recorded real audio with the LED solid "muted" (§7.0), because capture is orthogonal to the LED. Only the fine-grained *control* is blocked: `hid-playstation` co-writes `0x31` at ~50 Hz, out-writing us ~50:1. | `UNKNOWN` (control only) | Single-writer setup - bind the pad to `hid-generic` (the suite plan), then re-run |
| 14 | Mic **sample-rate quirk**: 440 Hz played out the speaker returned as ~487 Hz through the mic loopback - a rate mismatch, not the clean 48/45 of the DAC. | `OBSERVED` (shift real) / `UNKNOWN` (exact rate) | Cleaner loopback with a level high above room noise |

---

## 9. Prior art

| Project | BT audio? | Value to us |
|---|---|---|
| [nondebug/dualsense](https://github.com/nondebug/dualsense) | docs only | Authoritative USB + BT report descriptors, `lsusb -v` |
| [egormanga/SAxense](https://github.com/egormanga/SAxense) | haptics | MPL-2.0. First public RE of this channel. Cleanest framing struct |
| [awalol/DS5Dongle](https://github.com/awalol/DS5Dongle) | **yes**, both ways | Most complete: speaker + mic + haptics, report `0x39` |
| [awalol/dualsense-bt-haptics](https://github.com/awalol/dualsense-bt-haptics) | **yes** | `Tools/HeadsetPlayMusic` - smallest complete speaker example |
| [hid-playstation.c](https://github.com/torvalds/linux/blob/master/drivers/hid/hid-playstation.c) | no, by design | Authoritative `0x31` struct + CRC seed |
| `dualsensectl`, `pydualsense`, `DualSense-Windows`, `ds4drv` | no | Control plane only; `DualSense-Windows` issue #7 is an unimplemented lead |
| DSX / DualSenseX | yes, shipping | Closed source, paid. Internals unknown |

**Attribution:** this protocol was reverse-engineered by other people. SAxense is
MPL-2.0 and its README asks for credit; credit DS5Dongle and dualsense-bt-haptics
regardless of licence. Check licences before copying code verbatim as opposed to
re-implementing from the layout documented here.

---

## Changelog

Record what moved between confidence tags, and what evidence moved it.

### 2026-07-23 - combined audio + haptics + mic in one report stream

The unified sink sends control + Opus + haptics sub-packets in every `0x35`
(§3.1) with the mic-enable bit riding the control mask on demand. Verified
acoustically: 440 Hz speaker tone clean through combined reports, 80 Hz to the
grip coils audible via microphone, and `ds-mic` capture live while both ran.
New claim tagged `OBSERVED` (single firmware, single pad). This closes the
"single coordinated multiplexer" future-work note - one process now owns the
device and exposes all three PipeWire nodes.

### 2026-07-22 - speaker pre-amp gain swept: 5 is the clean ceiling

The internal speaker was badly under-driven. Raised the default sink volume from
180 to 255, and swept `audio_control2`'s pre-amp gain by ear on bass-heavy music at
full volume: **5 is the loudest clean value, 6 distorts the low end** (§6.2). Default
pre-gain is now 5 (was the kernel's 2), exposed as `--pre-gain 0..7`. The earlier
"anything higher than 2 distorts" was an assumption that had never been tested;
`INFERRED` → `OBSERVED`.

### 2026-07-22 - waveform haptics as a PipeWire sink

`dualsense-neo haptics` - the pad's voice-coil actuators exposed as a second
`Audio/Sink` ("DualSense Haptics"). 48 kHz stereo in → 16:1 box-average to the
3 kHz haptic rate → i16→s8 → `0x12` frames. Confirmed felt on hardware; a
40-400 Hz sweep shows the tactile band is **low (~40-130 Hz)**, going audible
toward 400 Hz (§4). No `hid-playstation` contention (`0x12` rides the audio
reports the kernel never sends). Completes the audio driver: speaker + headset +
mic + haptics, all over Bluetooth.

### 2026-07-22 - microphone capture works; LED behaviour partial

Milestone 3 ground truth, from `dualsense-neo mic-probe` on hardware.

- **Mic capture works.** Enabling the mic (`0x11` mask `0xFF` + `0x31` mic-gate
  clear) makes the pad stream mic-audio `0x31` reports - ~99/s alongside the
  gamepad reports (full duplex). Each decodes to exactly 480 samples of 48 kHz
  **mono** Opus; real room audio recovered (peak −7.6 dBFS, structured spectrum).
  §7 promoted to `OBSERVED`; the "71-byte Opus at offset 3" is confirmed in shape.
- **Mic-enable latches.** Once enabled it keeps streaming after we stop sending
  output; a mic-off `0x11` (`0xFE`) must be sent to actually stop it. Relevant to
  the kernel contention below.
- **Kernel contention (new).** While mic-audio `0x31` reports flow, `hid-playstation`
  misparses their Opus bytes as gamepad/battery state → **false "battery critical"
  alerts** via UPower. Old risk item 4 only covered audio *out*; mic *in* reopens it.
- **Mute LED behaviour - recorded but NOT concluded (§7.0).** With the mic live and
  `led=0` commanded, the LED blinked in sync with the captured signal. But the LED
  is a *mute* indicator (on=muted, off=live), so light-off-while-live is normal; and
  `led=1`-while-live (the covert question) was never tested. **Earlier "the light
  can't lie" claim retracted as premature** - see risk item 13. A cautionary tale
  for the tag discipline: an under-tested observation nearly hardened into fact.
- Risk register: added items 12 (mic byte 2), 13 (LED covert test), 14 (mic rate).

### 2026-07-21 - first audio over Bluetooth

Sound out of the controller's 3.5 mm jack, from `dualsense-neo play`.

- Added §6.1. The blocker was **`valid_flag0` bit 4** (`AllowHeadphoneVolume`),
  which gates the `headphone_volume` byte and is **not defined in
  `hid-playstation.c`** - the kernel never sets headphone volume, so mirroring
  its struct leaves exactly the hole that matters here. **`OBSERVED`**
- Also established: the `0x31` routing report is **required**, contrary to the
  impression given by HeadsetPlayMusic, which omits it. That tool's pad had
  presumably been configured by a PS5; a PC-only pad has no such state.
- Risk register item 4 (contention with `hid-playstation`): **closed, and the
  answer is benign** - audio plays with the kernel driver still bound. It had
  been the leading suspect for the silence, wrongly.
- Risk register item 1 partially advanced: the `0x11` payload **length rule** is
  now understood - the first byte is a field-presence mask and
  `popcount(mask & 0xFE)` gives the payload length, which explains why SAxense
  uses length 7 with `0xFE`, DS5Dongle length 6 with `0x7E`, and the mic-only
  packet length 1. Field *meanings* remain unknown.
- Recorded that the two control variants are not interchangeable: the `0xFE`
  form is what the working speaker example uses, and it is now our default.

### 2026-07-21 - haptics samples are signed

- §4 haptics signedness: `UNKNOWN` → **`OBSERVED` (`s8`)**. Resolved by a
  wraparound experiment rather than by ear: a ±20 sine centred on `0x00` is
  subtle and quiet, while the same sine centred on `0x80` is harsh, because in
  `s8` the latter straddles the sign boundary and slams between `+127`/`-128`.
- Risk register item 6: **closed**.
- Recorded two dead ends so they are not repeated. Large-amplitude (±90) sine
  tests cannot discriminate - both interpretations wrap and both feel harsh.
  A DC-silence test cannot either: *both* `0x00` and `0x80` produce a thump,
  apparently because starting the haptics stream clicks the coil regardless of
  sample values. The `0x00` thump is the one datum inconsistent with `s8`, and
  it is explained rather than proven; noted in §4 as a re-open trigger.

### 2026-07-21 - delivery proven on the wire; framing confirmed

With `btmon` working (the image needed `setcap cap_net_raw` - it runs
unprivileged), we can finally see the interrupt channel instead of inferring.

- Added §2.2.2. 25 haptics reports at each of `0x32`/`0x35`/`0x39` - **all 75
  transited**, on CID 66, zero errors, zero disconnects in 159 s. The controller
  physically vibrated, so the reports were not merely delivered but acted upon.
  **`OBSERVED`**
- §3 framing: `VERIFIED` → **`OBSERVED`**. The captured bytes match the
  documented sub-packet layout exactly, including the `sized` bit, the 7-byte
  `0x11` payload, the `seq` high-nibble, and the per-report counter.
- Risk register item 7: **closed**. The largest declared report (`0x39`, 547 B)
  transits fine. Raw L2CAP is not needed; the primary hidraw path works.
- New measurement: the pad streams input reports at **~478 Hz**, sharing the ACL
  link with anything we send.
- Tools: added `tools/probe.py` (stdlib-only) implementing the framing, device
  resolution by `HID_ID`, and the haptics/DC experiments.

### 2026-07-21 - `write()` is not a delivery signal (correction)

First writes to the real controller, against the real hardware.

- Added §2.2.1. Every report in the ladder `0x32`-`0x39` returns its full byte
  count from `write()` - **and so does a 673-byte report that exceeds the L2CAP
  MTU and cannot possibly have been sent.** The uhid path only queues; bluetoothd
  does the real L2CAP send afterwards in userspace, so send errors never reach
  our `write()`. **`OBSERVED`**
- This retracts a claim made earlier the same day. The planned Milestone 0
  go/no-go ("if `write()` returns 334, the transport is proven") was **invalid**:
  it would have returned 334 whether or not anything reached the controller.
  Delivery has to be confirmed by `btmon` or by an observable physical effect.
- Risk register item 7 reworded accordingly - still open, and now with a test
  that can actually answer it.
- Noted the suspected link teardown following the over-MTU write. `INFERRED`

### 2026-07-21 - first hardware observations

Dumped the BT report descriptor from our own controller (`hidraw1`,
`HID_ID=0005:0000054C:00000CE6`, `DRIVER=playstation`, connected over Bluetooth)
and decoded the vendor collection item by item.

- §2.1 report ladder: `VERIFIED` → **`OBSERVED`**. All eight output reports
  `0x32`-`0x39` are present at exactly the documented payload sizes
  (141/205/269/333/397/461/525/546), and `0x31` is the only report ID in the
  collection carrying an `Input` item. The published descriptor matches this
  firmware exactly.
- Risk register item 8 (does this firmware match the published descriptor?):
  **closed**.
- Added the decoded descriptor excerpt and the feature-report list to §2.1.

Ran `bluetoothctl info <controller-bdaddr>` against the connected controller.

- §1 "no A2DP sink": `VERIFIED`-by-inference → **`OBSERVED`**, and strengthened.
  The pad advertises only HID (`0x1124`) and PnP Information (`0x1200`) - not
  merely no A2DP sink but no Bluetooth audio profile whatsoever. Corroborated
  independently by Class of Device `0x2508`: Peripheral/Gamepad with the Audio
  service-class bit (21) clear.
- Risk register item 5: **closed**.

Worth noting: the prior art had only ever inferred this from "every working
implementation treats the pad as HID-only". No SDP/UUID dump for a DualSense
appears to have been published anywhere, so this is direct evidence where
previously there was only circumstantial evidence.

### 2026-07-21 - initial

Seeded from a literature review. `hid-playstation.c`, the nondebug report
descriptors, `HeadsetPlayMusic/Program.cs` and `DS5Dongle/src/audio.cpp` were
fetched and read directly rather than taken on trust; everything tagged `VERIFIED`
above traces to one of those. Nothing is `OBSERVED` - no hardware test has been
run yet.

Corrected before it could do damage: the initial working assumption was the
DualShock 4's SBC-in-`0x14`-`0x19` scheme. Wrong codec, wrong report IDs, wrong
framing. The DualSense uses Opus.
