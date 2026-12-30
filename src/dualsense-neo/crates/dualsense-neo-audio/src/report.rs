//! Output report framing for the audio/haptics channel (reports `0x32`–`0x39`).
//!
//! Layout, confirmed on the wire (SPEC.md §2.2.2, §3):
//!
//! ```text
//! [0]        report ID
//! [1]        seq << 4                 4-bit sequence, wraps at 16
//! [2..]      sub-packets:  hdr = pktID(bits 5..0) | twoFrames << 6 | sized << 7
//!                          len       present when `sized`
//!                          payload[len]
//! ...        zero padding to the fixed report size
//! [N-4..N-1] CRC-32, little-endian
//! ```

use anyhow::{Context, Result, bail};

use dualsense_neo::crc;

/// Declared payload sizes for each audio report ID. On-wire size is payload + 1
/// (the report ID byte). Dumped from our own controller's report descriptor and
/// confirmed to match the published one exactly (SPEC.md §2.1).
pub const LADDER: [(u8, usize); 8] = [
    (0x32, 141),
    (0x33, 205),
    (0x34, 269),
    (0x35, 333),
    (0x36, 397),
    (0x37, 461),
    (0x38, 525),
    (0x39, 546),
];

/// Total on-wire size for a report ID, or `None` if not in the ladder.
///
/// Sending anything other than the declared size appears to tear down the HID
/// session silently (SPEC.md §2.2.1), so this is a hard constraint, not a hint.
pub fn report_size(id: u8) -> Option<usize> {
    LADDER
        .iter()
        .find(|(rid, _)| *rid == id)
        .map(|(_, payload)| payload + 1)
}

/// Smallest report in the ladder that can hold `content` bytes of sub-packets.
///
/// Every report is a fixed size and the remainder is zero padding, so picking
/// the smallest that fits keeps airtime down. The pad already streams input
/// reports at ~478 Hz on the same link (SPEC.md §2.2.2). Not used by the current
/// code paths (which pin `0x35`) but kept as the documented sizing rule.
#[allow(dead_code)]
pub fn smallest_fitting(content: usize) -> Option<u8> {
    // 2 header bytes + content + 4 CRC bytes.
    let need = 2 + content + 4;
    LADDER
        .iter()
        .find(|(_, payload)| payload + 1 >= need)
        .map(|(id, _)| *id)
}

/// Sub-packet IDs. Values verified in working implementations and, for `0x11`
/// and `0x12`, observed on our own wire.
///
/// `Haptics` is unused by the audio path but kept deliberately: it is proven
/// working on our hardware and is how the delivery of large reports was
/// confirmed at all (SPEC.md §2.2.2). Deleting it would discard knowledge.
#[allow(dead_code)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SubPacket {
    /// Audio/haptics control and configuration.
    Control = 0x11,
    /// Haptics PCM: signed 8-bit stereo at 3000 Hz, 64 B/frame (SPEC.md §4).
    Haptics = 0x12,
    /// Internal speaker, Opus.
    Speaker = 0x13,
    /// 3.5 mm headset jack, Opus.
    Headset = 0x16,
}

/// Bit 7 of a sub-packet header: a length byte follows.
const SIZED: u8 = 0x80;

/// Which sub-packet ID carries the Opus frame for a given routing target.
///
/// `Target` lives in `dualsense-neo` core (the `0x31` control plane selects the
/// output path); this maps it to the audio-channel sub-packet.
pub fn sub_packet(target: dualsense_neo::Target) -> SubPacket {
    use dualsense_neo::Target;
    match target {
        Target::Speaker => SubPacket::Speaker,
        Target::Headset => SubPacket::Headset,
    }
}

/// Incremental builder for one output report.
#[derive(Debug)]
pub struct Builder {
    id: u8,
    buf: Vec<u8>,
    /// Write cursor; everything from here to the CRC stays zero padding.
    at: usize,
}

impl Builder {
    /// Start a report. `seq` is masked to 4 bits and must advance per report.
    pub fn new(id: u8, seq: u8) -> Result<Self> {
        let size = report_size(id)
            .with_context(|| format!("report 0x{id:02X} is not in the declared ladder"))?;
        let mut buf = vec![0u8; size];
        buf[0] = id;
        buf[1] = (seq & 0x0F) << 4; // seq high nibble, tag 0 low nibble
        Ok(Self { id, buf, at: 2 })
    }

    /// Append a length-prefixed sub-packet.
    pub fn push(&mut self, kind: SubPacket, payload: &[u8]) -> Result<&mut Self> {
        if payload.len() > u8::MAX as usize {
            bail!(
                "sub-packet payload of {} B exceeds the length byte",
                payload.len()
            );
        }
        // 2 bytes of sub-packet header, then the payload, and the CRC must survive.
        let end = self.at + 2 + payload.len();
        if end > self.buf.len() - 4 {
            bail!(
                "sub-packet {:?} ({} B) does not fit in report 0x{:02X}; \
                 use a larger report ID",
                kind,
                payload.len(),
                self.id
            );
        }
        self.buf[self.at] = kind as u8 | SIZED;
        self.buf[self.at + 1] = payload.len() as u8;
        self.buf[self.at + 2..end].copy_from_slice(payload);
        self.at = end;
        Ok(self)
    }

    /// Seal with the CRC and yield the bytes to write to hidraw.
    pub fn finish(mut self) -> Vec<u8> {
        crc::seal(&mut self.buf);
        self.buf
    }
}

/// The `0x11` control sub-packet payload.
///
/// The first byte is a **field-presence bitmask**: the number of set bits among
/// bits 1..7 equals the payload length, mask byte included. Bit 0 is a separate
/// mic-enable flag and does not contribute a field. Bit 6 is mandatory.
///
/// This is `INFERRED` from DS5Dongle's source comments plus four consistent
/// samples (SPEC.md risk register item 1); the meaning of the individual field
/// bytes is still unknown. DS5Dongle's own author notes that the three
/// volume-looking bytes have no observable effect.
pub mod control {
    /// Default audio buffer length. DS5Dongle's config clamps to [16, 127] and
    /// defaults to 64. This one appears to matter: sending 0 here produced
    /// silence on our hardware.
    pub const DEFAULT_BUFFER_LEN: u8 = 64;

    /// Controller-side audio buffer depth (report byte 9 of the `0x11`
    /// sub-packet). Measured by ds5-native on firmware 06.30: `0x10` ≈ 28 ms
    /// onset (clean with a steady writer), `0x20` ≈ 40 ms, `0x40` 50-75 ms,
    /// `0x08` ≈ 20 ms with occasional dropouts, `0xFF` ≈ 200 ms. Upstream
    /// SAxense/dualsense-neo sent `0xFF`, which added ~200 ms of latency.
    /// Gablue (30/12/2026) : `0x10` et `0x20` donnent des sacades constantes
    /// sur le lien Bluetooth de cette machine ; `0x40` est le premier palier
    /// fluide (latence perçue validée à l'oreille) — ne pas redescendre sans
    /// réessayer sur du son réel.
    pub const AUDIO_BUFFER_DEPTH: u8 = 0x40;

    /// Number of payload bytes a given mask implies.
    pub fn payload_len_for(mask: u8) -> u32 {
        (mask & 0xFE).count_ones()
    }

    /// The `0xFE` variant: mask `0b11111110`, length 7, audio buffer depth in
    /// slot 5.
    ///
    /// Used by **both** SAxense (haptics) and HeadsetPlayMusic (speaker audio),
    /// which is the only complete known-working speaker example. Its counter
    /// steps by **1** per report. This is the default for audio because it is
    /// the variant actually demonstrated to produce sound.
    pub fn variant_fe(counter: u8) -> [u8; 7] {
        debug_assert_eq!(payload_len_for(0xFE), 7);
        [0xFE, 0, 0, 0, 0, AUDIO_BUFFER_DEPTH, counter]
    }

    /// [`variant_fe`] with the mic-enable bit (bit 0) set: mask `0xFF`, length 7.
    ///
    /// Bit 0 asks the controller to stream its microphone back inside `0x31`
    /// input reports; it is not a field, so the length stays 7 (SPEC risk item 1).
    /// Keeps the `0xFE` family that actually drives audio out, so full-duplex
    /// (speaker out + mic in) works from one control.
    pub fn variant_fe_mic(counter: u8) -> [u8; 7] {
        debug_assert_eq!(payload_len_for(0xFF), 7);
        [0xFF, 0, 0, 0, 0, AUDIO_BUFFER_DEPTH, counter]
    }

    /// The `0x7E` variant: mask `0b01111110`, length 6, carrying `buffer_len`.
    ///
    /// Used by DS5Dongle, whose counter steps by **2** per report. Its author
    /// labels the first three field bytes as volume guesses that have no
    /// observable effect, leaving only `AudioBufferLength` as meaningful.
    /// Kept for experimentation; it has not produced sound on our hardware.
    pub fn variant_7e(counter: u8, mic_enabled: bool, buffer_len: u8) -> [u8; 6] {
        let mask = if mic_enabled {
            0b0111_1111
        } else {
            0b0111_1110
        };
        debug_assert_eq!(payload_len_for(mask), 6);
        [
            mask, buffer_len, buffer_len, buffer_len, buffer_len, counter,
        ]
    }

    /// Alias for [`variant_fe`], which is what SAxense uses for haptics.
    /// Confirmed working on our hardware (SPEC.md §2.2.2). Kept for the haptics
    /// path even though the audio milestones do not drive it.
    #[allow(dead_code)]
    pub fn haptics(counter: u8) -> [u8; 7] {
        variant_fe(counter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ladder_sizes_match_the_descriptor() {
        assert_eq!(report_size(0x32), Some(142));
        assert_eq!(report_size(0x35), Some(334));
        assert_eq!(report_size(0x39), Some(547));
        assert_eq!(
            report_size(0x31),
            None,
            "0x31 is the control report, not audio"
        );
        assert_eq!(report_size(0x40), None);
    }

    #[test]
    fn smallest_fitting_picks_the_tightest_report() {
        // One Opus frame: 2 control hdr + 7 + 2 audio hdr + 200 = 211 content.
        // Needs 2 + 211 + 4 = 217 on the wire, so 0x34 (270) is the first fit.
        assert_eq!(smallest_fitting(211), Some(0x34));
        // A haptics-only report is tiny; 0x32 suffices.
        assert_eq!(smallest_fitting(9 + 66), Some(0x32));
        // Nothing in the ladder holds this.
        assert_eq!(smallest_fitting(9999), None);
    }

    /// Reproduces the exact bytes btmon captured off our controller, which the
    /// controller demonstrably acted on. This is the anchor test: if the framing
    /// ever drifts, this fails.
    #[test]
    fn matches_captured_wire_bytes() {
        let mut b = Builder::new(0x39, 0).unwrap();
        b.push(SubPacket::Control, &control::haptics(0)).unwrap();
        b.push(SubPacket::Haptics, &[0x80; 64]).unwrap();
        let out = b.finish();

        // a2 39 00 91 07 fe 00 00 00 00 ff 00 92 40 80 80 ...
        // (the a2 is the HIDP byte, not part of what we write)
        assert_eq!(out[0], 0x39);
        assert_eq!(out[1], 0x00);
        assert_eq!(out[2], 0x91, "0x11 | sized");
        assert_eq!(out[3], 0x07);
        assert_eq!(&out[4..11], &[0xFE, 0, 0, 0, 0, control::AUDIO_BUFFER_DEPTH, 0x00]);
        assert_eq!(out[12 - 1], 0x92, "0x12 | sized");
        assert_eq!(out[13 - 1], 0x40, "64 bytes of haptics");
        assert_eq!(out.len(), 547);
    }

    #[test]
    fn seq_goes_in_the_high_nibble() {
        let out = Builder::new(0x32, 1).unwrap().finish();
        assert_eq!(out[1], 0x10);
        let out = Builder::new(0x32, 0x0F).unwrap().finish();
        assert_eq!(out[1], 0xF0);
        // Sequence wraps rather than bleeding into the tag nibble.
        let out = Builder::new(0x32, 0x11).unwrap().finish();
        assert_eq!(out[1], 0x10);
    }

    #[test]
    fn oversized_content_is_refused_not_truncated() {
        let mut b = Builder::new(0x32, 0).unwrap();
        // 0x32 holds 141 payload bytes; a 200-byte Opus frame cannot fit.
        let err = b.push(SubPacket::Speaker, &[0u8; 200]).unwrap_err();
        assert!(err.to_string().contains("does not fit"));
    }

    /// The mask's set-bit count must equal the payload length. Verified against
    /// every sample we have from the working implementations.
    #[test]
    fn control_mask_popcount_matches_payload_len() {
        use control::payload_len_for;
        assert_eq!(payload_len_for(0b0111_1110), 6, "DS5Dongle audio, len 6");
        assert_eq!(payload_len_for(0b0111_1111), 6, "same, mic enabled");
        assert_eq!(payload_len_for(0b1111_1110), 7, "SAxense haptics, len 7");
        assert_eq!(payload_len_for(0b0000_0010), 1, "mic-only, len 1");
        assert_eq!(payload_len_for(0b0000_0011), 1, "bit 0 is not a field");

        assert_eq!(control::variant_7e(0, false, 64).len(), 6);
        assert_eq!(control::haptics(0).len(), 7);
    }

    #[test]
    fn audio_control_carries_the_buffer_length() {
        let p = control::variant_7e(4, false, control::DEFAULT_BUFFER_LEN);
        assert_eq!(p[0], 0b0111_1110);
        // All four field bytes carry it, as DS5Dongle does.
        assert_eq!(&p[1..5], &[64, 64, 64, 64]);
        assert_eq!(p[5], 4, "counter is last");
    }

    #[test]
    fn padding_stays_zero() {
        let mut b = Builder::new(0x39, 0).unwrap();
        b.push(SubPacket::Control, &control::variant_7e(0, false, 64))
            .unwrap();
        let out = b.finish();
        // Between the sub-packet and the CRC, everything is untouched.
        assert!(out[11..out.len() - 4].iter().all(|&x| x == 0));
    }
}
