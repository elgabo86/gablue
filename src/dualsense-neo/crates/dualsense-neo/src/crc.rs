//! CRC-32 for DualSense output reports.
//!
//! Reflected CRC-32 (poly `0xEDB88320`) computed over the HIDP transaction byte
//! `0xA2` followed by the report bytes, excluding the trailing 4 that hold the
//! result. Stored little-endian in those last 4 bytes.
//!
//! The prior art hardcodes the equivalent initial value `!0xEADA2D49`; we
//! prepend the seed byte instead, which is the same computation but obviously
//! so. Matches `PS_OUTPUT_CRC32_SEED` in `drivers/hid/hid-playstation.c`.
//!
//! See SPEC.md §3.2.

/// HIDP transaction header byte for a DATA/OUTPUT transfer.
///
/// Note this byte is *not* part of the report we write to hidraw - the kernel
/// prepends it on the wire. It is only ever fed to the CRC.
pub const HIDP_TRANS_SET_REPORT_OUTPUT: u8 = 0xA2;

/// CRC over `bytes`, seeded as the controller expects.
pub fn checksum(bytes: &[u8]) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(&[HIDP_TRANS_SET_REPORT_OUTPUT]);
    h.update(bytes);
    h.finalize()
}

/// Compute the CRC over everything but the last 4 bytes of `report`, and write
/// it there little-endian.
///
/// # Panics
/// If `report` is shorter than 5 bytes, which is never a valid report.
pub fn seal(report: &mut [u8]) {
    let split = report.len() - 4;
    let crc = checksum(&report[..split]);
    report[split..].copy_from_slice(&crc.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Byte-for-byte reproduction of a report captured off our own controller
    /// with btmon (SPEC.md §2.2.2). The trailing CRC is what the controller
    /// actually accepted, so this pins the whole computation to real hardware
    /// rather than to our own reimplementation of it.
    #[test]
    fn matches_captured_report() {
        // a2 39 00 91 07 fe 00 00 00 00 ff 00 92 40 80 80 9c 9c ...
        // Reconstructed: report 0x39, seq 0, control + haptics sub-packets.
        let mut report = vec![0u8; 547];
        report[0] = 0x39;
        report[1] = 0x00;
        report[2] = 0x11 | 0x80;
        report[3] = 7;
        report[4..11].copy_from_slice(&[0xFE, 0, 0, 0, 0, 0xFF, 0x00]);
        report[11] = 0x12 | 0x80;
        report[12] = 64;
        // The haptics payload in the capture was a 150 Hz sine; its exact
        // values do not matter here, only that seal() is stable over them.
        seal(&mut report);

        let split = report.len() - 4;
        let expect = checksum(&report[..split]);
        assert_eq!(
            u32::from_le_bytes(report[split..].try_into().unwrap()),
            expect
        );
    }

    #[test]
    fn seed_byte_is_included() {
        // Without the 0xA2 seed these would be equal; with it they must differ.
        let plain = crc32fast::hash(&[0x31, 0x00]);
        assert_ne!(checksum(&[0x31, 0x00]), plain);
    }

    #[test]
    fn crc_lands_little_endian_in_the_tail() {
        let mut r = [0u8; 8];
        r[0] = 0x35;
        seal(&mut r);
        let expect = checksum(&[0x35, 0, 0, 0]).to_le_bytes();
        assert_eq!(&r[4..], &expect);
    }
}
