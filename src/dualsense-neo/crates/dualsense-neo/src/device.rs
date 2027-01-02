//! Locating and writing to the controller's hidraw node.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

/// `HID_ID=<bus>:<vendor>:<product>` for a DualSense over **Bluetooth**.
///
/// Bus `0005` is `BUS_BLUETOOTH`. Matching on it is deliberate: over USB the pad
/// is a plain UAC1 audio device that works natively, and grabbing that node
/// would be both useless and confusing.
const HID_ID_BT: &str = "HID_ID=0005:0000054C:00000CE6";

/// A DualSense hidraw node open for writing.
pub struct Device {
    file: File,
    path: PathBuf,
}

impl Device {
    /// Find the Bluetooth DualSense by scanning sysfs.
    ///
    /// Never hardcode `hidrawN`: the index changes across reconnects.
    pub fn open() -> Result<Self> {
        let node = find_node()?;
        Self::open_path(&node)
    }

    pub fn open_path(path: &Path) -> Result<Self> {
        let dev = Self::open_path_unlocked(path)?;
        // hidraw happily allows any number of concurrent opens, and two driver
        // instances interleave their reports on the wire - two independent
        // seq/counter streams shuffled together (observed live: a forgotten
        // sink plus a second one, both writing). An exclusive advisory lock
        // makes the second instance fail fast and explainably instead.
        // SAFETY: flock(2) on our own open fd.
        let rc = unsafe { libc::flock(dev.file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            bail!(
                "{} is already claimed by another dualsense-neo instance \
                 (concurrent writers would interleave reports and corrupt the \
                 stream). Stop the other instance first - a daemon, perhaps?",
                path.display()
            );
        }
        Ok(dev)
    }

    /// Open **without** the exclusive lock.
    ///
    /// For secondary read-only-in-spirit handles inside the same process (the
    /// jack-follow thread), which would otherwise collide with our own lock -
    /// flock exclusivity is per open file description, not per process.
    pub fn open_path_unlocked(path: &Path) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .with_context(|| {
                format!(
                    "opening {}. If this is a permission error, the udev rule \
                     matching KERNELS==\"0005:054C:0CE6.*\" is missing or did \
                     not fire",
                    path.display()
                )
            })?;
        Ok(Self {
            file,
            path: path.to_path_buf(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Identifiant unique du contrôleur (`HID_UNIQ`, MAC Bluetooth en
    /// minuscules). Sert de propriété `gablue.controller.mac` sur les nœuds
    /// PipeWire pour que WirePlumber associe la carte USB à la même manette.
    pub fn uniq(&self) -> Option<String> {
        let name = self.path.file_name()?;
        let uevent = Path::new("/sys/class/hidraw")
            .join(name)
            .join("device/uevent");
        let text = std::fs::read_to_string(uevent).ok()?;
        text.lines()
            .find_map(|line| line.strip_prefix("HID_UNIQ="))
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty())
    }

    /// Read the current jack/mic state.
    ///
    /// The pad streams input reports at ~478 Hz, so this returns almost
    /// immediately. Reports other than `0x31` are skipped rather than trusted.
    pub fn status(&mut self) -> Result<Status> {
        let mut buf = [0u8; 128];
        for _ in 0..64 {
            let n = self
                .file
                .read(&mut buf)
                .with_context(|| format!("reading input reports from {}", self.path.display()))?;
            if n > STATUS1
                && buf[0] == 0x31
                && let Some(s) = Status::from_report(&buf[..n])
            {
                return Ok(s);
            }
        }
        bail!("no 0x31 input report seen in 64 reads")
    }

    /// Read one raw input report (blocking). Returns the byte count.
    ///
    /// Unlike [`status`](Self::status) this does not filter or parse - the mic
    /// probe needs to see every `0x31` variant, including the audio ones.
    pub fn read_input(&mut self, buf: &mut [u8]) -> Result<usize> {
        self.file
            .read(buf)
            .with_context(|| format!("reading input report from {}", self.path.display()))
    }

    /// Write one output report.
    ///
    /// **A successful return does not mean the report was delivered.** The uhid
    /// path only queues it; bluetoothd performs the L2CAP send afterwards in
    /// userspace, so send errors never reach us (SPEC.md §2.2.1). Confirm
    /// delivery with btmon or an observable effect.
    ///
    /// What this *can* catch is the node going away - which is how a torn-down
    /// HID session eventually surfaces.
    pub fn write_report(&mut self, report: &[u8]) -> Result<()> {
        match self.file.write(report) {
            Ok(n) if n == report.len() => Ok(()),
            Ok(n) => bail!("short write: {n} of {} bytes", report.len()),
            Err(e) => Err(e).with_context(|| {
                format!(
                    "writing to {}. ENODEV here usually means the HID session \
                     was torn down while BlueZ still reports the device as \
                     connected (SPEC.md §2.2.1)",
                    self.path.display()
                )
            }),
        }
    }
}

/// Jack and mic state, read from the input `0x31` report.
///
/// Offsets follow `struct dualsense_input_report` in `hid-playstation.c`, whose
/// `status[3]` sits at offset 52 of the common report. Over Bluetooth the common
/// report starts at byte 2 (the kernel parses `&data[2]`), so `status[1]` is
/// byte 55. Confirmed on hardware: 0x04 unplugged, 0x05 with headphones, across
/// 4000+ reports with zero variance (SPEC.md §7.1).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub headphones: bool,
    pub mic: bool,
    pub mic_muted: bool,
}

/// Byte offset of `status[1]` in a Bluetooth input report.
const STATUS1: usize = 55;
const HP_DETECT: u8 = 1 << 0;
const MIC_DETECT: u8 = 1 << 1;
const MIC_MUTE: u8 = 1 << 2;

impl Status {
    /// Parse from a raw `0x31` input report (gamepad-state variant). Public so
    /// a reader thread that already consumes the input stream (mic capture)
    /// can jack-follow from the same reports instead of polling separately.
    pub fn from_report(report: &[u8]) -> Option<Self> {
        let b = *report.get(STATUS1)?;
        Some(Self {
            headphones: b & HP_DETECT != 0,
            mic: b & MIC_DETECT != 0,
            mic_muted: b & MIC_MUTE != 0,
        })
    }
}

/// Scan `/sys/class/hidraw` for the Bluetooth DualSense.
pub fn find_node() -> Result<PathBuf> {
    let mut candidates: Vec<_> = std::fs::read_dir("/sys/class/hidraw")
        .context("reading /sys/class/hidraw")?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name())
        .collect();
    candidates.sort();

    for name in candidates {
        let uevent = Path::new("/sys/class/hidraw")
            .join(&name)
            .join("device/uevent");
        let Ok(text) = std::fs::read_to_string(&uevent) else {
            continue;
        };
        if text.lines().any(|l| l.trim() == HID_ID_BT) {
            return Ok(Path::new("/dev").join(name));
        }
    }

    bail!(
        "no Bluetooth DualSense found.\n\
         \x20 - over USB it appears as HID_ID=0003:... and needs none of this; \
         the pad is a normal UAC1 audio device there\n\
         \x20 - if BlueZ reports Connected but no node exists, the HID session \
         was torn down underneath the ACL link: disconnect and reconnect the \
         controller (SPEC.md §2.2.1)"
    )
}
