use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::fs::{self, OpenOptions};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::util::log;

pub const MAX_GAMEPADS: u8 = 4;
pub const VIRTUAL_PAD_NAME: &str = "Xbox 360 Controller (Gshine)";

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const EV_FF: u16 = 0x15;
const EV_UINPUT: u16 = 0x0101;
const SYN_REPORT: u16 = 0;
const UI_FF_UPLOAD: u16 = 1;
const UI_FF_ERASE: u16 = 2;

const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const ABS_Z: u16 = 2;
const ABS_RX: u16 = 3;
const ABS_RY: u16 = 4;
const ABS_RZ: u16 = 5;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT0Y: u16 = 0x11;

const BTN_SOUTH: u16 = 0x130;
const BTN_EAST: u16 = 0x131;
const BTN_NORTH: u16 = 0x133;
const BTN_WEST: u16 = 0x134;
const BTN_TL: u16 = 0x136;
const BTN_TR: u16 = 0x137;
const BTN_SELECT: u16 = 0x13a;
const BTN_START: u16 = 0x13b;
const BTN_THUMBL: u16 = 0x13d;
const BTN_THUMBR: u16 = 0x13e;

const FF_RUMBLE: u16 = 0x50;
const FF_GAIN: u16 = 0x60;
const FF_AUTOCENTER: u16 = 0x61;

const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;
const UI_DEV_SETUP: libc::c_ulong = 0x405c5503;
const UI_ABS_SETUP: libc::c_ulong = 0x401c5504;
const UI_SET_EVBIT: libc::c_ulong = 0x40045564;
const UI_SET_KEYBIT: libc::c_ulong = 0x40045565;
const UI_SET_ABSBIT: libc::c_ulong = 0x40045567;
const UI_SET_FFBIT: libc::c_ulong = 0x4004556b;
const UI_SET_PHYS: libc::c_ulong = 0x4008556c;
const UI_BEGIN_FF_UPLOAD: libc::c_ulong = 0xc06855c8;
const UI_END_FF_UPLOAD: libc::c_ulong = 0x406855c9;
const UI_BEGIN_FF_ERASE: libc::c_ulong = 0xc00c55ca;
const UI_END_FF_ERASE: libc::c_ulong = 0x400c55cb;

const AXES: &[(u16, i32, i32)] = &[
    (ABS_X, 0, 255),
    (ABS_Y, 0, 255),
    (ABS_RX, 0, 255),
    (ABS_RY, 0, 255),
    (ABS_Z, 0, 255),
    (ABS_RZ, 0, 255),
    (ABS_HAT0X, -1, 1),
    (ABS_HAT0Y, -1, 1),
];

// BTN_MODE (Home/Guide, bouton 16) volontairement absent : gpad-trigger de
// Gablue scanne /sys/class/input et un BTN_MODE émis ouvrirait l'overlay gpad
// de l'hôte (TK-23).
const BUTTON_CODES: &[u16] = &[
    BTN_SOUTH, BTN_EAST, BTN_NORTH, BTN_WEST, BTN_TL, BTN_TR, BTN_SELECT, BTN_START, BTN_THUMBL,
    BTN_THUMBR,
];

const BTN_INDEX: &[(usize, u16)] = &[
    (0, BTN_SOUTH),
    (1, BTN_EAST),
    (2, BTN_NORTH),
    (3, BTN_WEST),
    (4, BTN_TL),
    (5, BTN_TR),
    (8, BTN_SELECT),
    (9, BTN_START),
    (10, BTN_THUMBL),
    (11, BTN_THUMBR),
];

#[repr(C)]
#[derive(Clone, Copy)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InputAbsinfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

#[repr(C)]
struct UinputAbsSetup {
    code: u16,
    _pad: u16,
    absinfo: InputAbsinfo,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FfEffect {
    type_: u16,
    id: i16,
    direction: u16,
    trig_button: u16,
    trig_interval: u16,
    replay_length: u16,
    replay_delay: u16,
    _pad: u16,
    u: [u8; 32],
}

impl FfEffect {
    fn strong(&self) -> u16 {
        u16::from_le_bytes([self.u[0], self.u[1]])
    }
    fn weak(&self) -> u16 {
        u16::from_le_bytes([self.u[2], self.u[3]])
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct UinputFfUpload {
    request_id: u32,
    retval: i32,
    effect: FfEffect,
    old: FfEffect,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct UinputFfErase {
    request_id: u32,
    retval: i32,
    effect_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Timeval {
    tv_sec: i64,
    tv_usec: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    time: Timeval,
    type_: u16,
    code: u16,
    value: i32,
}

pub type RumbleCallback = Arc<dyn Fn(i32, f64, f64, i32) + Send + Sync>;

#[allow(dead_code)]
#[derive(Clone, Copy)]
struct FfEffectData {
    strong: u16,
    weak: u16,
    duration: u16,
    delay: u16,
}

struct FfState {
    effects: HashMap<i16, FfEffectData>,
    gain: Option<i32>,
    active: Option<i16>,
    upload_logged: bool,
    log_at: f64,
}

pub struct VirtualGamepad {
    fd: RawFd,
    pub slot: i32,
    pub path: String,
    on_rumble: RumbleCallback,
    state_lock: Mutex<PadWriteState>,
    ff_state: Arc<Mutex<FfState>>,
    ff_stop: Arc<AtomicBool>,
    ff_thread: Option<std::thread::JoinHandle<()>>,
}

struct PadWriteState {
    axes: HashMap<u16, i32>,
    buttons: HashMap<u16, i32>,
}

fn existing_pad_paths() -> HashSet<String> {
    let mut out = HashSet::new();
    if let Ok(entries) = fs::read_dir("/sys/class/input") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("event") {
                out.insert(name);
            }
        }
    }
    out
}

fn find_pad_path(previous: &HashSet<String>) -> Option<String> {
    for _ in 0..50 {
        if let Ok(entries) = fs::read_dir("/sys/class/input") {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.starts_with("event") || previous.contains(&name) {
                    continue;
                }
                let name_path = entry.path().join("device/name");
                if let Ok(n) = fs::read_to_string(&name_path) {
                    if n.trim() == VIRTUAL_PAD_NAME {
                        return Some(format!("/dev/input/{}", name));
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

fn ioctl_ptr<T>(fd: RawFd, req: libc::c_ulong, arg: &mut T) -> i32 {
    unsafe { libc::ioctl(fd, req, arg as *mut T) }
}
fn ioctl_int(fd: RawFd, req: libc::c_ulong, arg: i32) -> i32 {
    unsafe { libc::ioctl(fd, req, arg as libc::c_int) }
}

impl VirtualGamepad {
    pub fn new(slot: i32, on_rumble: RumbleCallback) -> Result<Self, String> {
        Self::with_identity(slot, on_rumble, false)
    }

    /// `steam_identity` expose la manette en `28de:11ff` (Steam Input) au lieu
    /// de `045e:028e` (Xbox 360). VacuumTube ne traite QUE ce gamepad quand il
    /// le voit, ce qui évite qu'il cumule la manette physique du PC (visible
    /// dans gamescope) et la manette virtuelle Gshine (double pression).
    pub fn with_identity(
        slot: i32,
        on_rumble: RumbleCallback,
        steam_identity: bool,
    ) -> Result<Self, String> {
        let path = "/dev/uinput";
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).custom_flags(libc::O_NONBLOCK);
        let file = opts
            .open(path)
            .map_err(|e| format!("ouverture {} impossible: {}", path, e))?;
        let fd = file.as_raw_fd();
        // garde le fichier en vie en le dupliquant
        let dup_fd = unsafe { libc::dup(fd) };
        if dup_fd < 0 {
            return Err("dup(/dev/uinput) échoué".to_string());
        }
        drop(file);

        let phys = CString::new("py-evdev-uinput").unwrap();
        let r = unsafe { libc::ioctl(dup_fd, UI_SET_PHYS, phys.as_ptr()) };
        if r < 0 {
            let e = std::io::Error::last_os_error();
            unsafe { libc::close(dup_fd) };
            return Err(format!("UI_SET_PHYS : {}", e));
        }
        // EV_KEY + touches
        if ioctl_int(dup_fd, UI_SET_EVBIT, EV_KEY as i32) < 0 {
            // continue, l'erreur sera visible à la création
        }
        for &code in BUTTON_CODES {
            ioctl_int(dup_fd, UI_SET_KEYBIT, code as i32);
        }
        // EV_ABS + axes
        ioctl_int(dup_fd, UI_SET_EVBIT, EV_ABS as i32);
        for &(code, min, max) in AXES {
            ioctl_int(dup_fd, UI_SET_ABSBIT, code as i32);
            let mut setup = UinputAbsSetup {
                code,
                _pad: 0,
                absinfo: InputAbsinfo {
                    value: 0,
                    minimum: min,
                    maximum: max,
                    fuzz: 0,
                    flat: 0,
                    resolution: 0,
                },
            };
            let rr = ioctl_ptr(dup_fd, UI_ABS_SETUP, &mut setup);
            if rr < 0 {
                let e = std::io::Error::last_os_error();
                unsafe { libc::close(dup_fd) };
                return Err(format!("UI_ABS_SETUP : {}", e));
            }
        }
        // EV_FF + FF_RUMBLE
        ioctl_int(dup_fd, UI_SET_EVBIT, EV_FF as i32);
        ioctl_int(dup_fd, UI_SET_FFBIT, FF_RUMBLE as i32);

        let mut usetup = UinputSetup {
            id: InputId {
                bustype: 0x0003,
                vendor: if steam_identity { 0x28de } else { 0x045e },
                product: if steam_identity { 0x11ff } else { 0x028e },
                version: 0x0110,
            },
            name: [0u8; 80],
            ff_effects_max: 96,
        };
        let name_bytes = VIRTUAL_PAD_NAME.as_bytes();
        let n = name_bytes.len().min(79);
        usetup.name[..n].copy_from_slice(&name_bytes[..n]);
        if ioctl_ptr(dup_fd, UI_DEV_SETUP, &mut usetup) < 0 {
            let e = std::io::Error::last_os_error();
            unsafe { libc::close(dup_fd) };
            return Err(format!("UI_DEV_SETUP : {}", e));
        }
        let previous_events = existing_pad_paths();
        if unsafe { libc::ioctl(dup_fd, UI_DEV_CREATE) } < 0 {
            let e = std::io::Error::last_os_error();
            unsafe { libc::close(dup_fd) };
            return Err(format!("UI_DEV_CREATE : {}", e));
        }
        // laisse le noeud apparaître
        let dev_path = find_pad_path(&previous_events).unwrap_or_else(|| "?".to_string());
        let pad = VirtualGamepad {
            fd: dup_fd,
            slot,
            path: dev_path.clone(),
            on_rumble,
            state_lock: Mutex::new(PadWriteState {
                axes: HashMap::new(),
                buttons: HashMap::new(),
            }),
            ff_state: Arc::new(Mutex::new(FfState {
                effects: HashMap::new(),
                gain: None,
                active: None,
                upload_logged: false,
                log_at: 0.0,
            })),
            ff_stop: Arc::new(AtomicBool::new(false)),
            ff_thread: None,
        };
        pad.write_state(&neutral_axes(), &zero_buttons());
        let mut pad = pad;
        if dev_path != "?" {
            let stop = pad.ff_stop.clone();
            let ff_state = pad.ff_state.clone();
            let cb = pad.on_rumble.clone();
            let slot = pad.slot;
            let fd = pad.fd;
            pad.ff_thread = Some(std::thread::spawn(move || {
                ff_loop(fd, slot, cb, ff_state, stop);
            }));
        }
        if steam_identity {
            log(
                "PAD",
                &format!(
                    "manette virtuelle créée ({}) (profil Steam Input 28de:11ff pour VacuumTube)",
                    dev_path
                ),
            );
        } else {
            log(
                "PAD",
                &format!("manette virtuelle Xbox 360 créée ({})", dev_path),
            );
        }
        Ok(pad)
    }

    fn write_events(&self, events: &[(u16, u16, i32)]) {
        if events.is_empty() {
            return;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let tv = Timeval {
            tv_sec: now.as_secs() as i64,
            tv_usec: now.subsec_micros() as i64,
        };
        let buf = encode_events(events, tv);
        let _ = unsafe { libc::write(self.fd, buf.as_ptr() as *const libc::c_void, buf.len()) };
    }

    fn write_state(&self, axes: &HashMap<u16, i32>, buttons: &HashMap<u16, i32>) -> bool {
        let mut state = self.state_lock.lock().unwrap();
        let mut events = diff_state(&mut state, axes, buttons);
        drop(state);
        if !events.is_empty() {
            events.push((EV_SYN, SYN_REPORT, 0));
            self.write_events(&events);
            true
        } else {
            false
        }
    }

    pub fn reset(&self) {
        self.write_state(&neutral_axes(), &zero_buttons());
        release_ff(&self.ff_state, self.slot, &self.on_rumble);
    }

    pub fn apply_pad(&self, msg: &Value) {
        let (axes, buttons) = pad_axes_buttons(msg);
        self.write_state(&axes, &buttons);
    }

    pub fn close(&mut self) {
        self.ff_stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.ff_thread.take() {
            let _ = t.join();
        }
        self.reset();
        unsafe {
            libc::ioctl(self.fd, UI_DEV_DESTROY);
            libc::close(self.fd);
        }
    }
}

fn diff_state(
    state: &mut PadWriteState,
    axes: &HashMap<u16, i32>,
    buttons: &HashMap<u16, i32>,
) -> Vec<(u16, u16, i32)> {
    let mut events: Vec<(u16, u16, i32)> = Vec::new();
    for (name, value) in axes {
        if state.axes.get(name).copied() != Some(*value) {
            events.push((EV_ABS, *name, *value));
            state.axes.insert(*name, *value);
        }
    }
    for (name, value) in buttons {
        if state.buttons.get(name).copied() != Some(*value) {
            events.push((EV_KEY, *name, *value));
            state.buttons.insert(*name, *value);
        }
    }
    events
}

fn encode_events(events: &[(u16, u16, i32)], time: Timeval) -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::with_capacity(events.len() * std::mem::size_of::<InputEvent>());
    let tv = Timeval {
        tv_sec: time.tv_sec,
        tv_usec: time.tv_usec,
    };
    for &(typ, code, val) in events {
        let ev = InputEvent {
            time: tv,
            type_: typ,
            code,
            value: val,
        };
        let bytes = unsafe {
            std::slice::from_raw_parts(
                &ev as *const InputEvent as *const u8,
                std::mem::size_of::<InputEvent>(),
            )
        };
        buf.extend_from_slice(bytes);
    }
    buf
}

fn pad_axes_buttons(msg: &Value) -> (HashMap<u16, i32>, HashMap<u16, i32>) {
    let aval = |i: usize| -> f64 {
        msg.get("a")
            .and_then(|v| v.as_array())
            .and_then(|a| a.get(i))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
    };
    let bval = |i: usize| -> f64 {
        msg.get("b")
            .and_then(|v| v.as_array())
            .and_then(|a| a.get(i))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
    };
    let tval = |i: usize| -> f64 {
        msg.get("tr")
            .and_then(|v| v.as_array())
            .and_then(|a| a.get(i))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
    };
    let pressed = |i: usize| -> i32 {
        if bval(i) > 0.5 {
            1
        } else {
            0
        }
    };
    let hat_x = pressed(15) - pressed(14);
    let hat_y = pressed(13) - pressed(12);
    let mut axes = HashMap::new();
    axes.insert(ABS_X, axis_raw(aval(0)));
    axes.insert(ABS_Y, axis_raw(aval(1)));
    axes.insert(ABS_RX, axis_raw(aval(2)));
    axes.insert(ABS_RY, axis_raw(aval(3)));
    axes.insert(ABS_Z, trigger_raw(tval(0)));
    axes.insert(ABS_RZ, trigger_raw(tval(1)));
    axes.insert(ABS_HAT0X, hat_x.clamp(-1, 1));
    axes.insert(ABS_HAT0Y, hat_y.clamp(-1, 1));
    let mut buttons = HashMap::new();
    for &(idx, code) in BTN_INDEX {
        buttons.insert(code, pressed(idx));
    }
    (axes, buttons)
}

fn release_ff(state: &Mutex<FfState>, slot: i32, cb: &RumbleCallback) {
    let mut ff = state.lock().unwrap();
    if ff.active.is_some() {
        ff.active = None;
        drop(ff);
        cb(slot, 0.0, 0.0, 0);
    }
}

fn neutral_axes() -> HashMap<u16, i32> {
    let mut m = HashMap::new();
    m.insert(ABS_X, 128);
    m.insert(ABS_Y, 128);
    m.insert(ABS_RX, 128);
    m.insert(ABS_RY, 128);
    m.insert(ABS_Z, 0);
    m.insert(ABS_RZ, 0);
    m.insert(ABS_HAT0X, 0);
    m.insert(ABS_HAT0Y, 0);
    m
}

fn zero_buttons() -> HashMap<u16, i32> {
    BUTTON_CODES.iter().map(|&c| (c, 0)).collect()
}

fn axis_raw(v: f64) -> i32 {
    let mut v = v.clamp(-1.0, 1.0);
    if v.abs() < 0.08 {
        v = 0.0;
    }
    ((v + 1.0) * 127.5).round() as i32
}

fn trigger_raw(v: f64) -> i32 {
    (v.clamp(0.0, 1.0) * 255.0).round() as i32
}

fn ff_loop(
    fd: RawFd,
    slot: i32,
    cb: RumbleCallback,
    state: Arc<Mutex<FfState>>,
    stop: Arc<AtomicBool>,
) {
    let mut pfd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    while !stop.load(Ordering::SeqCst) {
        let rc = unsafe { libc::poll(&mut pfd, 1, 100) };
        if rc <= 0 {
            continue;
        }
        let mut raw = [0u8; 24 * 16];
        let n = unsafe { libc::read(fd, raw.as_mut_ptr() as *mut libc::c_void, raw.len()) };
        if n <= 0 {
            if n < 0 {
                let e = std::io::Error::last_os_error();
                if e.kind() != std::io::ErrorKind::WouldBlock
                    && e.raw_os_error() != Some(libc::EINTR)
                {
                    break;
                }
            }
            continue;
        }
        let count = (n as usize) / 24;
        for i in 0..count {
            let off = i * 24;
            let ev: InputEvent = unsafe {
                std::ptr::read_unaligned(raw.as_ptr().add(off) as *const InputEvent)
            };
            if ev.type_ == EV_UINPUT {
                if ev.code == UI_FF_UPLOAD {
                    handle_ff_upload(fd, slot, &state, ev.value as u32);
                } else if ev.code == UI_FF_ERASE {
                    handle_ff_erase(fd, slot, &state, ev.value as u32, &cb);
                }
            } else if ev.type_ == EV_FF {
                handle_ff_play(slot, ev.code, ev.value, &state, &cb);
            }
        }
    }
}

fn handle_ff_upload(fd: RawFd, slot: i32, state: &Arc<Mutex<FfState>>, request_id: u32) {
    let mut up = UinputFfUpload {
        request_id,
        ..Default::default()
    };
    if ioctl_ptr(fd, UI_BEGIN_FF_UPLOAD, &mut up) != 0 {
        return;
    }
    if up.effect.type_ == FF_RUMBLE {
        let data = FfEffectData {
            strong: up.effect.strong(),
            weak: up.effect.weak(),
            duration: up.effect.replay_length,
            delay: up.effect.replay_delay,
        };
        let mut st = state.lock().unwrap();
        st.effects.insert(up.effect.id, data);
        if !st.upload_logged {
            st.upload_logged = true;
            log(
                "PAD",
                &format!(
                    "FF slot {}: effet {} uploadé (strong={}, weak={}, durée={} ms)",
                    slot, up.effect.id, data.strong, data.weak, data.duration
                ),
            );
        }
        up.retval = 0;
    } else {
        up.retval = -22;
    }
    ioctl_ptr(fd, UI_END_FF_UPLOAD, &mut up);
}

fn handle_ff_erase(
    fd: RawFd,
    slot: i32,
    state: &Arc<Mutex<FfState>>,
    request_id: u32,
    cb: &RumbleCallback,
) {
    let mut er = UinputFfErase {
        request_id,
        ..Default::default()
    };
    if ioctl_ptr(fd, UI_BEGIN_FF_ERASE, &mut er) != 0 {
        return;
    }
    let mut st = state.lock().unwrap();
    st.effects.remove(&(er.effect_id as i16));
    let was_active = st.active == Some(er.effect_id as i16);
    if was_active {
        st.active = None;
    }
    drop(st);
    if was_active {
        cb(slot, 0.0, 0.0, 0);
    }
    er.retval = 0;
    ioctl_ptr(fd, UI_END_FF_ERASE, &mut er);
}

fn handle_ff_play(
    slot: i32,
    code: u16,
    value: i32,
    state: &Arc<Mutex<FfState>>,
    cb: &RumbleCallback,
) {
    if code == FF_GAIN {
        state.lock().unwrap().gain = Some(value);
        return;
    }
    if code == FF_AUTOCENTER {
        return;
    }
    if value <= 0 {
        let mut st = state.lock().unwrap();
        let was = st.active == Some(code as i16);
        if was {
            st.active = None;
        }
        drop(st);
        if was {
            cb(slot, 0.0, 0.0, 0);
        }
        return;
    }
    let st = state.lock().unwrap();
    let Some(eff) = st.effects.get(&(code as i16)).copied() else {
        return;
    };
    let gain = st.gain.map(|g| g as f64 / 255.0).unwrap_or(1.0);
    let round3 = |v: f64| ((v.clamp(0.0, 1.0) * 1000.0).round()) / 1000.0;
    let strong = round3(eff.strong as f64 / 65535.0 * gain);
    let weak = round3(eff.weak as f64 / 65535.0 * gain);
    let duration = if eff.duration > 0 {
        eff.duration as i32
    } else {
        60000
    };
    drop(st);
    {
        let mut st = state.lock().unwrap();
        st.active = Some(code as i16);
    }
    log_throttled(slot, strong, weak, duration, state);
    cb(slot, strong, weak, duration);
}

fn log_throttled(slot: i32, strong: f64, weak: f64, duration: i32, state: &Arc<Mutex<FfState>>) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let mut st = state.lock().unwrap();
    if now - st.log_at >= 1.0 {
        st.log_at = now;
        drop(st);
        log(
            "PAD",
            &format!(
                "FF slot {}: lecture strong={:.2} weak={:.2} durée={} ms",
                slot, strong, weak, duration
            ),
        );
    }
}

pub trait PadDevice: Send {
    fn apply_pad(&self, msg: &Value);
    fn reset(&self);
    fn close(&mut self);
    fn path(&self) -> String;
}

impl PadDevice for VirtualGamepad {
    fn apply_pad(&self, msg: &Value) {
        VirtualGamepad::apply_pad(self, msg);
    }
    fn reset(&self) {
        VirtualGamepad::reset(self);
    }
    fn close(&mut self) {
        VirtualGamepad::close(self);
    }
    fn path(&self) -> String {
        self.path.clone()
    }
}

pub type PadFactory =
    Arc<dyn Fn(i32, RumbleCallback) -> Result<Box<dyn PadDevice>, String> + Send + Sync>;

pub struct GamepadSet {
    pub pads: HashMap<u8, Box<dyn PadDevice>>,
    on_rumble: RumbleCallback,
    bindings: HashMap<(String, String), u8>,
    meta: std::collections::BTreeMap<u8, Value>,
    known_stations: HashSet<String>,
    factory: PadFactory,
    steam_profile: Option<Arc<AtomicBool>>,
}

fn clean_text(raw: Option<&Value>, limit: usize) -> String {
    let Some(s) = raw.and_then(|v| v.as_str()) else {
        return String::new();
    };
    let cleaned: String = s.chars().filter(|c| !c.is_control()).collect();
    cleaned.trim().chars().take(limit).collect()
}

impl GamepadSet {
    pub fn new(on_rumble: RumbleCallback) -> Self {
        let steam = Arc::new(AtomicBool::new(false));
        let steam_factory = steam.clone();
        let factory: PadFactory = Arc::new(move |slot, cb| {
            VirtualGamepad::with_identity(
                slot,
                cb,
                steam_factory.load(Ordering::SeqCst),
            )
            .map(|p| Box::new(p) as Box<dyn PadDevice>)
        });
        let mut set = Self::with_factory(on_rumble, factory);
        set.steam_profile = Some(steam);
        set
    }

    pub fn with_factory(on_rumble: RumbleCallback, factory: PadFactory) -> Self {
        Self {
            pads: HashMap::new(),
            on_rumble,
            bindings: HashMap::new(),
            meta: std::collections::BTreeMap::new(),
            known_stations: HashSet::new(),
            factory,
            steam_profile: None,
        }
    }

    /// Bascule l'identité des manettes virtuelles vers le profil Steam Input
    /// (`28de:11ff`) ou Xbox 360. Les manettes existantes sont recréées dans
    /// leur slot pour que Chromium/VacuumTube voie la nouvelle identité.
    pub fn set_steam_profile(&mut self, on: bool) {
        let Some(flag) = self.steam_profile.clone() else {
            return;
        };
        if flag.load(Ordering::SeqCst) == on {
            return;
        }
        flag.store(on, Ordering::SeqCst);
        let slots: Vec<u8> = self.pads.keys().copied().collect();
        for slot in slots {
            if let Some(mut old) = self.pads.remove(&slot) {
                old.close();
            }
            match (self.factory)(slot as i32, self.on_rumble.clone()) {
                Ok(pad) => {
                    self.pads.insert(slot, pad);
                }
                Err(e) => {
                    log(
                        "PAD",
                        &format!("recréation manette slot {} impossible: {}", slot, e),
                    );
                }
            }
        }
        if !self.pads.is_empty() {
            log(
                "PAD",
                &format!(
                    "identité des manettes virtuelles : {}",
                    if on { "Steam Input 28de:11ff" } else { "Xbox 360 045e:028e" }
                ),
            );
        }
    }

    fn ensure_pad(&mut self, slot: u8) -> bool {
        if self.pads.contains_key(&slot) {
            return true;
        }
        match (self.factory)(slot as i32, self.on_rumble.clone()) {
            Ok(pad) => {
                self.pads.insert(slot, pad);
                true
            }
            Err(e) => {
                log("PAD", &format!("création manette slot {} impossible: {}", slot, e));
                false
            }
        }
    }

    pub fn roster(&self) -> Vec<Value> {
        self.meta.values().cloned().collect()
    }

    pub fn update_roster(&mut self, station_id: Option<&Value>, pc_name: Option<&Value>, pads: Option<&Value>) -> Vec<Value> {
        let sid = clean_text(station_id, 64);
        if sid.is_empty() {
            return self.roster();
        }
        self.known_stations.insert(sid.clone());
        let pc_raw = clean_text(pc_name, 32);
        let pc = if pc_raw.is_empty() { "PC".to_string() } else { pc_raw };
        let mut entries: Vec<(String, String)> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        if let Some(arr) = pads.and_then(|v| v.as_array()) {
            for item in arr {
                if !item.is_object() {
                    continue;
                }
                let key = clean_text(item.get("key"), 64);
                if key.is_empty() || seen.contains(&key) {
                    continue;
                }
                let name_raw = clean_text(item.get("name"), 64);
                let name = if name_raw.is_empty() {
                    "Manette".to_string()
                } else {
                    name_raw
                };
                entries.push((key.clone(), name));
                seen.insert(key);
                if entries.len() >= MAX_GAMEPADS as usize {
                    break;
                }
            }
        }
        let keys: Vec<String> = entries.iter().map(|(k, _)| k.clone()).collect();
        let old_map: HashMap<String, u8> = self
            .bindings
            .iter()
            .filter(|((s, _k), _)| s == &sid)
            .map(|((_, k), slot)| (k.clone(), *slot))
            .collect();
        let affected: HashSet<u8> = old_map.values().copied().collect();
        self.bindings.retain(|(s, _), _| s != &sid);
        self.meta.retain(|_, m| m.get("station_id").and_then(|v| v.as_str()) != Some(sid.as_str()));
        let other_slots: HashSet<u8> = self.bindings.values().copied().collect();
        let mut new_map: HashMap<String, u8> = HashMap::new();
        let old_keys: HashSet<String> = old_map.keys().cloned().collect();
        if !keys.is_empty() && keys.iter().cloned().collect::<HashSet<_>>() == old_keys {
            let mut slots: Vec<u8> = old_map.values().copied().collect();
            slots.sort();
            for (i, key) in keys.iter().enumerate() {
                if i < slots.len() {
                    new_map.insert(key.clone(), slots[i]);
                }
            }
        } else {
            for key in &keys {
                if let Some(slot) = old_map.get(key) {
                    new_map.insert(key.clone(), *slot);
                }
            }
            let mut used: HashSet<u8> = other_slots.clone();
            used.extend(new_map.values().copied());
            let mut free: Vec<u8> = (1..=MAX_GAMEPADS).filter(|s| !used.contains(s)).collect();
            for key in &keys {
                if !new_map.contains_key(key) {
                    if let Some(slot) = free.first().copied() {
                        free.remove(0);
                        new_map.insert(key.clone(), slot);
                    }
                }
            }
        }
        let mut slots_touched: HashSet<u8> = affected.clone();
        slots_touched.extend(new_map.values().copied());
        for slot in &slots_touched {
            if let Some(pad) = self.pads.get(slot) {
                pad.reset();
            }
        }
        for (key, name) in &entries {
            let Some(&slot) = new_map.get(key) else { continue };
            self.bindings.insert((sid.clone(), key.clone()), slot);
            self.meta.insert(
                slot,
                json!({
                    "slot": slot,
                    "station_id": sid,
                    "pc_name": pc,
                    "key": key,
                    "name": name,
                }),
            );
        }
        let new_slots: HashSet<u8> = new_map.values().copied().collect();
        let to_drop: Vec<u8> = affected
            .difference(&new_slots)
            .copied()
            .filter(|s| !other_slots.contains(s))
            .collect();
        for slot in to_drop {
            self.drop_pad(slot);
        }
        self.roster()
    }

    /// Réordonne le roster global (toutes stations, manette tactile incluse)
    /// selon la liste `order: [{station_id, key}, ...]`. Les slots occupés
    /// restent les mêmes (1..N ou trous existants) mais sont réassignés aux
    /// entrées dans le nouvel ordre ; les manettes virtuelles concernées sont
    /// remises à zéro.
    pub fn reorder_roster(&mut self, order: Option<&Value>) -> (bool, Vec<Value>) {
        let Some(arr) = order.and_then(|v| v.as_array()) else {
            return (false, self.roster());
        };
        let current: Vec<Value> = self.meta.values().cloned().collect();
        if current.len() < 2 {
            return (false, self.roster());
        }
        let mut remaining: Vec<Value> = current.clone();
        let mut ordered: Vec<Value> = Vec::new();
        for item in arr {
            if !item.is_object() {
                continue;
            }
            let sid = clean_text(item.get("station_id"), 64);
            let key = clean_text(item.get("key"), 64);
            if sid.is_empty() || key.is_empty() {
                continue;
            }
            if let Some(pos) = remaining.iter().position(|e| {
                e.get("station_id").and_then(|v| v.as_str()) == Some(sid.as_str())
                    && e.get("key").and_then(|v| v.as_str()) == Some(key.as_str())
            }) {
                ordered.push(remaining.remove(pos));
            }
        }
        ordered.extend(remaining);
        let same = ordered.len() == current.len()
            && ordered.iter().zip(current.iter()).all(|(a, b)| {
                a.get("station_id") == b.get("station_id") && a.get("key") == b.get("key")
            });
        if same {
            return (false, self.roster());
        }
        let mut slots: Vec<u8> = current
            .iter()
            .filter_map(|e| e.get("slot").and_then(|v| v.as_u64()).map(|s| s as u8))
            .collect();
        slots.sort();
        for slot in &slots {
            if let Some(pad) = self.pads.get(slot) {
                pad.reset();
            }
        }
        self.bindings.clear();
        self.meta.clear();
        for (i, entry) in ordered.iter().enumerate() {
            let Some(&slot) = slots.get(i) else {
                break;
            };
            let sid = entry
                .get("station_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let key = entry
                .get("key")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if sid.is_empty() || key.is_empty() {
                continue;
            }
            let mut meta = entry.clone();
            if let Some(obj) = meta.as_object_mut() {
                obj.insert("slot".to_string(), json!(slot));
            }
            self.bindings.insert((sid, key), slot);
            self.meta.insert(slot, meta);
        }
        (true, self.roster())
    }

    pub fn apply_station_pad(
        &mut self,
        station_id: Option<&Value>,
        key: Option<&Value>,
        msg: &Value,
    ) -> (bool, Option<u8>) {
        let sid = clean_text(station_id, 64);
        let pad_key = clean_text(key, 64);
        if sid.is_empty() || pad_key.is_empty() {
            return (false, None);
        }
        let mut changed = false;
        let mut slot_opt = self.bindings.get(&(sid.clone(), pad_key.clone())).copied();
        if slot_opt.is_none() {
            if self.known_stations.contains(&sid) {
                return (false, None);
            }
            let used: HashSet<u8> = self.bindings.values().copied().collect();
            let Some(slot) = (1..=MAX_GAMEPADS).find(|s| !used.contains(s)) else {
                return (false, None);
            };
            let pc_raw = clean_text(msg.get("pc_name"), 32);
            let pc = if pc_raw.is_empty() { "PC".to_string() } else { pc_raw };
            let name_raw = clean_text(msg.get("name"), 64);
            let name = if name_raw.is_empty() { "Manette".to_string() } else { name_raw };
            self.bindings.insert((sid.clone(), pad_key.clone()), slot);
            self.meta.insert(
                slot,
                json!({
                    "slot": slot,
                    "station_id": sid,
                    "pc_name": pc,
                    "key": pad_key,
                    "name": name,
                }),
            );
            changed = true;
            slot_opt = Some(slot);
        }
        let slot = slot_opt.unwrap();
        self.ensure_pad(slot);
        if let Some(pad) = self.pads.get(&slot) {
            pad.apply_pad(msg);
        }
        (changed, Some(slot))
    }

    pub fn reset_station(&mut self, station_id: Option<&Value>, key: Option<&Value>) {
        let sid = clean_text(station_id, 64);
        if sid.is_empty() {
            return;
        }
        let pad_key = key.and_then(|v| v.as_str()).map(|s| clean_text(Some(&json!(s)), 64));
        let slots: Vec<u8> = self
            .bindings
            .iter()
            .filter(|((s, k), _)| {
                s == &sid
                    && match &pad_key {
                        Some(pk) => k == pk,
                        None => true,
                    }
            })
            .map(|(_, slot)| *slot)
            .collect();
        for slot in slots {
            if let Some(pad) = self.pads.get(&slot) {
                pad.reset();
            }
        }
    }

    pub fn remove_pad(&mut self, station_id: Option<&Value>, key: Option<&Value>) -> (bool, Option<u8>) {
        let sid = clean_text(station_id, 64);
        let pad_key = clean_text(key, 64);
        if sid.is_empty() || pad_key.is_empty() {
            return (false, None);
        }
        let Some(slot) = self.bindings.remove(&(sid, pad_key)) else {
            return (false, None);
        };
        self.meta.remove(&slot);
        if let Some(pad) = self.pads.get(&slot) {
            pad.reset();
        }
        self.drop_pad(slot);
        (true, Some(slot))
    }

    pub fn remove_station(&mut self, station_id: &str) -> Vec<Value> {
        let sid = clean_text(Some(&json!(station_id)), 64);
        if sid.is_empty() {
            return self.roster();
        }
        self.known_stations.remove(&sid);
        let slots: Vec<u8> = self
            .bindings
            .iter()
            .filter(|((s, _), _)| s == &sid)
            .map(|(_, slot)| *slot)
            .collect();
        self.bindings.retain(|(s, _), _| s != &sid);
        self.meta.retain(|_, m| m.get("station_id").and_then(|v| v.as_str()) != Some(sid.as_str()));
        for slot in slots {
            if let Some(pad) = self.pads.get(&slot) {
                pad.reset();
            }
            self.drop_pad(slot);
        }
        self.roster()
    }

    fn drop_pad(&mut self, slot: u8) {
        if let Some(mut pad) = self.pads.remove(&slot) {
            pad.close();
        }
    }

    pub fn apply_pad(&mut self, msg: &Value) {
        let Some(slot) = Self::slot_of(msg) else {
            return;
        };
        if !self.pads.contains_key(&slot) {
            log("PAD", &format!("création de la manette virtuelle du slot {}", slot));
            if !self.ensure_pad(slot) {
                return;
            }
        }
        if let Some(pad) = self.pads.get(&slot) {
            pad.apply_pad(msg);
        }
    }

    pub fn slot_of(msg: &Value) -> Option<u8> {
        let raw = msg.get("slot").cloned().unwrap_or(json!(1));
        let slot = match raw {
            Value::Bool(_) => {
                log("PAD", "slot de manette invalide");
                return None;
            }
            Value::Number(n) => n.as_i64()?,
            Value::String(s) => s.parse::<i64>().ok()?,
            _ => {
                log("PAD", "slot de manette invalide");
                return None;
            }
        };
        if slot < 1 || slot > MAX_GAMEPADS as i64 {
            log("PAD", &format!("slot de manette hors plage (1..{})", MAX_GAMEPADS));
            return None;
        }
        Some(slot as u8)
    }

    pub fn reset(&mut self, slot: Option<u8>) {
        match slot {
            None => {
                for pad in self.pads.values() {
                    pad.reset();
                }
            }
            Some(s) => {
                if let Some(pad) = self.pads.get(&s) {
                    pad.reset();
                }
            }
        }
    }

    pub fn slots(&self) -> serde_json::Map<String, Value> {
        let mut m = serde_json::Map::new();
        let mut keys: Vec<u8> = self.pads.keys().copied().collect();
        keys.sort();
        for k in keys {
            let pad = &self.pads[&k];
            m.insert(k.to_string(), Value::String(pad.path()));
        }
        m
    }

    pub fn close(&mut self) {
        let keys: Vec<u8> = self.pads.keys().copied().collect();
        for k in keys {
            if let Some(mut pad) = self.pads.remove(&k) {
                pad.close();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    #[derive(Default)]
    struct FakeLog {
        applied: Vec<Value>,
        resets: usize,
        closed: bool,
    }

    struct FakePad {
        slot: i32,
        path: String,
        log: Arc<StdMutex<FakeLog>>,
    }

    impl PadDevice for FakePad {
        fn apply_pad(&self, msg: &Value) {
            self.log.lock().unwrap().applied.push(msg.clone());
        }
        fn reset(&self) {
            self.log.lock().unwrap().resets += 1;
        }
        fn close(&mut self) {
            self.log.lock().unwrap().closed = true;
        }
        fn path(&self) -> String {
            self.path.clone()
        }
    }

    fn fake_set() -> (
        GamepadSet,
        Arc<StdMutex<HashMap<i32, Arc<StdMutex<FakeLog>>>>>,
        Arc<StdMutex<Vec<(i32, RumbleCallback)>>>,
    ) {
        let logs: Arc<StdMutex<HashMap<i32, Arc<StdMutex<FakeLog>>>>> =
            Arc::new(StdMutex::new(HashMap::new()));
        let created: Arc<StdMutex<Vec<(i32, RumbleCallback)>>> = Arc::new(StdMutex::new(Vec::new()));
        let logs_f = logs.clone();
        let created_f = created.clone();
        let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter_f = counter.clone();
        let factory: PadFactory = Arc::new(move |slot, cb| {
            let counter = counter_f.fetch_add(1, Ordering::SeqCst) + 1;
            let log = Arc::new(StdMutex::new(FakeLog::default()));
            logs_f.lock().unwrap().insert(slot, log.clone());
            created_f.lock().unwrap().push((slot, cb));
            Ok(Box::new(FakePad {
                slot,
                path: format!("/dev/input/fake{}", counter),
                log,
            }))
        });
        let received: Arc<StdMutex<Vec<(i32, f64, f64, i32)>>> = Arc::new(StdMutex::new(Vec::new()));
        let rec_cb = received.clone();
        let on_rumble: RumbleCallback = Arc::new(move |slot, s, w, d| {
            rec_cb.lock().unwrap().push((slot, s, w, d));
        });
        (GamepadSet::with_factory(on_rumble, factory), logs, created)
    }

    #[test]
    fn slots_a_la_demande_et_defaut_slot1() {
        let (mut pads, logs, created) = fake_set();
        pads.apply_pad(&json!({"t": "pad", "a": [0, 0, 0, 0], "b": [], "tr": [0, 0]}));
        assert_eq!(pads.pads.keys().copied().collect::<Vec<_>>(), vec![1]);
        pads.apply_pad(&json!({"t": "pad", "slot": 2, "a": [0, 0, 0, 0], "b": [], "tr": [0, 0]}));
        let mut keys: Vec<u8> = pads.pads.keys().copied().collect();
        keys.sort();
        assert_eq!(keys, vec![1, 2]);
        assert_eq!(created.lock().unwrap().len(), 2);
        let mut slots: Vec<(String, String)> = pads.slots().into_iter().map(|(k, v)| (k, v.as_str().unwrap_or("").to_string())).collect();
        slots.sort();
        assert_eq!(slots, vec![("1".into(), "/dev/input/fake1".into()), ("2".into(), "/dev/input/fake2".into())]);
        for bad in [json!(0), json!(5), json!("x"), json!(true), Value::Null, json!(-1)] {
            pads.apply_pad(&json!({"t": "pad", "slot": bad, "a": [], "b": [], "tr": []}));
        }
        assert_eq!(created.lock().unwrap().len(), 2);
        pads.reset(Some(2));
        assert_eq!(logs.lock().unwrap()[&1].lock().unwrap().resets, 0);
        assert_eq!(logs.lock().unwrap()[&2].lock().unwrap().resets, 1);
        pads.reset(None);
        assert_eq!(logs.lock().unwrap()[&1].lock().unwrap().resets, 1);
        assert_eq!(logs.lock().unwrap()[&2].lock().unwrap().resets, 2);
        pads.close();
        assert!(logs.lock().unwrap().values().all(|l| l.lock().unwrap().closed));
        assert!(pads.pads.is_empty());
    }

    #[test]
    fn slot_par_defaut_compat_single() {
        assert_eq!(GamepadSet::slot_of(&json!({})), Some(1));
        assert_eq!(GamepadSet::slot_of(&json!({"slot": 4})), Some(4));
        assert_eq!(GamepadSet::slot_of(&json!({"slot": 9})), None);
        assert_eq!(GamepadSet::slot_of(&json!({"slot": true})), None);
        assert_eq!(GamepadSet::slot_of(&json!({"slot": 0})), None);
    }

    #[test]
    fn roster_multi_poste_et_slots() {
        let (mut pads, logs, _) = fake_set();
        let roster = pads.update_roster(
            Some(&json!("gen1")),
            Some(&json!("Gen1")),
            Some(&json!([{"key": "wireless#1", "name": "Wireless Controller"}])),
        );
        assert_eq!(roster, vec![json!({"slot": 1, "station_id": "gen1", "pc_name": "Gen1", "key": "wireless#1", "name": "Wireless Controller"})]);
        let msg = json!({"t": "pad", "station_id": "gen1", "key": "wireless#1", "a": [0.5, 0, 0, 0], "b": [1], "tr": [0, 0]});
        let (changed, slot) = pads.apply_station_pad(Some(&json!("gen1")), Some(&json!("wireless#1")), &msg);
        assert!(!changed, "binding déjà connu par le roster");
        assert_eq!(slot, Some(1));
        assert_eq!(pads.pads.keys().copied().collect::<Vec<_>>(), vec![1]);
        assert_eq!(logs.lock().unwrap()[&1].lock().unwrap().applied.last().unwrap()["b"][0], 1);

        let roster = pads.update_roster(
            Some(&json!("gigafed")),
            Some(&json!("Gigafed")),
            Some(&json!([{"key": "wireless#1", "name": "Wireless Controller"}])),
        );
        assert_eq!(roster.iter().map(|e| e["slot"].as_u64().unwrap()).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(roster.iter().map(|e| e["station_id"].as_str().unwrap()).collect::<Vec<_>>(), vec!["gen1", "gigafed"]);
        let msg2 = json!({"t": "pad", "station_id": "gigafed", "key": "wireless#1", "a": [0, 0.8, 0, 0], "b": [], "tr": []});
        let (changed, slot) = pads.apply_station_pad(Some(&json!("gigafed")), Some(&json!("wireless#1")), &msg2);
        assert!(!changed);
        assert_eq!(slot, Some(2));
        assert_eq!(logs.lock().unwrap()[&1].lock().unwrap().applied.len(), 1);
        assert_eq!(logs.lock().unwrap()[&2].lock().unwrap().applied.len(), 1);
        let mut slots: Vec<(String, String)> = pads.slots().into_iter().map(|(k, v)| (k, v.as_str().unwrap_or("").to_string())).collect();
        slots.sort();
        assert_eq!(slots, vec![("1".into(), "/dev/input/fake1".into()), ("2".into(), "/dev/input/fake2".into())]);

        pads.reset_station(Some(&json!("gen1")), None);
        assert_eq!(logs.lock().unwrap()[&1].lock().unwrap().resets, 1);
        assert_eq!(logs.lock().unwrap()[&2].lock().unwrap().resets, 0);
        pads.reset_station(Some(&json!("gigafed")), Some(&json!("wireless#1")));
        assert_eq!(logs.lock().unwrap()[&2].lock().unwrap().resets, 1);

        let (changed, slot) = pads.apply_station_pad(Some(&json!("gen1")), Some(&json!("touchpad")), &json!({"t": "pad", "station_id": "gen1", "key": "touchpad"}));
        assert!(!changed);
        assert_eq!(slot, None);
        assert_eq!(pads.pads.len(), 2);

        let _ = pads.apply_station_pad(Some(&json!("gen1")), Some(&json!("wireless#1")), &json!({"t": "pad", "station_id": "gen1", "key": "wireless#1"}));
        let roster = pads.update_roster(
            Some(&json!("gen1")),
            Some(&json!("Gen1")),
            Some(&json!([{"key": "keyboard#1", "name": "Clavier"}, {"key": "wireless#1", "name": "Wireless Controller"}])),
        );
        assert_eq!(
            roster.iter().map(|e| (e["slot"].as_u64().unwrap(), e["station_id"].as_str().unwrap().to_string(), e["key"].as_str().unwrap().to_string())).collect::<Vec<_>>(),
            vec![(1, "gen1".into(), "wireless#1".into()), (2, "gigafed".into(), "wireless#1".into()), (3, "gen1".into(), "keyboard#1".into())]
        );
        let roster = pads.remove_station("gen1");
        assert_eq!(roster.iter().map(|e| (e["slot"].as_u64().unwrap(), e["station_id"].as_str().unwrap().to_string())).collect::<Vec<_>>(), vec![(2, "gigafed".into())]);
        pads.close();
        assert!(pads.pads.is_empty());
    }

    #[test]
    fn reordonner_roster_global_et_tactile() {
        let (mut pads, logs, _) = fake_set();
        pads.update_roster(
            Some(&json!("gab")),
            Some(&json!("Gab")),
            Some(&json!([
                {"key": "wireless#1", "name": "Wireless Controller"},
                {"key": "touchpad", "name": "Manette tactile"}
            ])),
        );
        pads.update_roster(
            Some(&json!("pote")),
            Some(&json!("Pote")),
            Some(&json!([{"key": "wireless#1", "name": "Wireless Controller"}])),
        );
        pads.apply_station_pad(Some(&json!("gab")), Some(&json!("wireless#1")), &json!({"t": "pad", "station_id": "gab", "key": "wireless#1"}));
        pads.apply_station_pad(Some(&json!("gab")), Some(&json!("touchpad")), &json!({"t": "pad", "station_id": "gab", "key": "touchpad"}));
        pads.apply_station_pad(Some(&json!("pote")), Some(&json!("wireless#1")), &json!({"t": "pad", "station_id": "pote", "key": "wireless#1"}));
        // Ordre initial : gab wireless=1, gab touchpad=2, pote wireless=3
        assert_eq!(
            pads.roster().iter().map(|e| (e["slot"].as_u64().unwrap(), e["station_id"].as_str().unwrap().to_string(), e["key"].as_str().unwrap().to_string())).collect::<Vec<_>>(),
            vec![(1, "gab".into(), "wireless#1".into()), (2, "gab".into(), "touchpad".into()), (3, "pote".into(), "wireless#1".into())]
        );
        // Tactile en Joueur 1, le reste décalé.
        let (changed, roster) = pads.reorder_roster(Some(&json!([
            {"station_id": "gab", "key": "touchpad"},
            {"station_id": "gab", "key": "wireless#1"},
            {"station_id": "pote", "key": "wireless#1"}
        ])));
        assert!(changed);
        assert_eq!(
            roster.iter().map(|e| (e["slot"].as_u64().unwrap(), e["station_id"].as_str().unwrap().to_string(), e["key"].as_str().unwrap().to_string())).collect::<Vec<_>>(),
            vec![(1, "gab".into(), "touchpad".into()), (2, "gab".into(), "wireless#1".into()), (3, "pote".into(), "wireless#1".into())]
        );
        assert!(logs.lock().unwrap()[&1].lock().unwrap().resets >= 1);
        // Le routage par poste/clé suit le nouveau slot.
        let (_, slot) = pads.apply_station_pad(Some(&json!("gab")), Some(&json!("touchpad")), &json!({"t": "pad", "station_id": "gab", "key": "touchpad", "b": [1]}));
        assert_eq!(slot, Some(1));
        let (_, slot2) = pads.apply_station_pad(Some(&json!("gab")), Some(&json!("wireless#1")), &json!({"t": "pad", "station_id": "gab", "key": "wireless#1", "b": [0]}));
        assert_eq!(slot2, Some(2));
        // Même ordre : inchangé. Liste partielle : les absents sont ajoutés à la fin.
        assert!(!pads.reorder_roster(Some(&json!([
            {"station_id": "gab", "key": "touchpad"},
            {"station_id": "gab", "key": "wireless#1"},
            {"station_id": "pote", "key": "wireless#1"}
        ]))).0);
        let (changed2, roster2) = pads.reorder_roster(Some(&json!([
            {"station_id": "pote", "key": "wireless#1"}
        ])));
        assert!(changed2);
        assert_eq!(
            roster2.iter().map(|e| (e["slot"].as_u64().unwrap(), e["station_id"].as_str().unwrap().to_string())).collect::<Vec<_>>(),
            vec![(1, "pote".into()), (2, "gab".into()), (3, "gab".into())]
        );
        // Le binding de l'ancienne tactile (slot 1) pointe maintenant vers pote ;
        // la tactile de gab est repassée en slot 2.
        let (_, slot3) = pads.apply_station_pad(Some(&json!("gab")), Some(&json!("touchpad")), &json!({"t": "pad", "station_id": "gab", "key": "touchpad"}));
        assert_eq!(slot3, Some(2));
        pads.close();
    }

    #[test]
    fn pad_virtuelle_fermee_quand_slot_libere() {
        let (mut pads, logs, _) = fake_set();
        pads.update_roster(Some(&json!("gen1")), Some(&json!("Gen1")), Some(&json!([{"key": "wireless#1", "name": "Wireless Controller"}])));
        pads.apply_station_pad(Some(&json!("gen1")), Some(&json!("wireless#1")), &json!({"t": "pad", "station_id": "gen1", "key": "wireless#1"}));
        let roster = pads.update_roster(Some(&json!("gen1")), Some(&json!("Gen1")), Some(&json!([])));
        assert!(roster.is_empty());
        assert!(pads.pads.is_empty());
        assert!(logs.lock().unwrap()[&1].lock().unwrap().closed);
        pads.update_roster(Some(&json!("gigafed")), Some(&json!("Gigafed")), Some(&json!([{"key": "wireless#1", "name": "Wireless Controller"}])));
        pads.apply_station_pad(Some(&json!("gigafed")), Some(&json!("wireless#1")), &json!({"t": "pad", "station_id": "gigafed", "key": "wireless#1"}));
        pads.remove_station("gigafed");
        assert!(pads.pads.is_empty());
        assert!(logs.lock().unwrap()[&1].lock().unwrap().closed);
    }

    #[test]
    fn retirer_manette_libere_slot_et_ferme_uinput() {
        let (mut pads, logs, _) = fake_set();
        for sid in ["gen1", "gigafed"] {
            pads.update_roster(Some(&json!(sid)), Some(&json!(sid)), Some(&json!([{"key": "wireless#1", "name": "Wireless Controller"}])));
        }
        for sid in ["gen1", "gigafed"] {
            pads.apply_station_pad(Some(&json!(sid)), Some(&json!("wireless#1")), &json!({"t": "pad", "station_id": sid, "key": "wireless#1"}));
        }
        let (removed, slot) = pads.remove_pad(Some(&json!("gen1")), Some(&json!("wireless#1")));
        assert!(removed);
        assert_eq!(slot, Some(1));
        {
            let l = logs.lock().unwrap();
            assert_eq!(l[&1].lock().unwrap().resets, 1);
            assert!(l[&1].lock().unwrap().closed);
            assert!(!l[&2].lock().unwrap().closed);
            assert_eq!(l[&2].lock().unwrap().resets, 0);
        }
        assert_eq!(pads.pads.keys().copied().collect::<Vec<_>>(), vec![2]);
        assert_eq!(pads.roster().iter().map(|e| (e["slot"].as_u64().unwrap(), e["station_id"].as_str().unwrap().to_string())).collect::<Vec<_>>(), vec![(2, "gigafed".into())]);
        let (changed, again) = pads.apply_station_pad(Some(&json!("gen1")), Some(&json!("wireless#1")), &json!({"t": "pad", "station_id": "gen1", "key": "wireless#1"}));
        assert!(!changed);
        assert_eq!(again, None);
        assert!(!pads.pads.contains_key(&1));
        assert_eq!(pads.remove_pad(Some(&json!("gen1")), Some(&json!("wireless#1"))), (false, None));
        assert_eq!(pads.remove_pad(Some(&json!("")), Some(&json!("wireless#1"))), (false, None));
        assert_eq!(pads.remove_pad(Some(&json!("gen1")), Some(&json!(""))), (false, None));
        let roster = pads.update_roster(Some(&json!("pote")), Some(&json!("Pote")), Some(&json!([{"key": "wireless#1", "name": "Wireless Controller"}])));
        assert_eq!(roster.iter().map(|e| (e["slot"].as_u64().unwrap(), e["station_id"].as_str().unwrap().to_string())).collect::<Vec<_>>(), vec![(1, "pote".into()), (2, "gigafed".into())]);
        pads.apply_station_pad(Some(&json!("pote")), Some(&json!("wireless#1")), &json!({"t": "pad", "station_id": "pote", "key": "wireless#1"}));
        let mut keys: Vec<u8> = pads.pads.keys().copied().collect();
        keys.sort();
        assert_eq!(keys, vec![1, 2]);
        assert!(!logs.lock().unwrap()[&2].lock().unwrap().closed);
        pads.update_roster(Some(&json!("pote")), Some(&json!("Pote")), Some(&json!([{"key": "touchpad", "name": "Manette tactile"}, {"key": "wireless#1", "name": "Wireless Controller"}])));
        let own: Vec<(u64, String)> = pads.roster().into_iter().filter(|e| e["station_id"] == "pote").map(|e| (e["slot"].as_u64().unwrap(), e["key"].as_str().unwrap().to_string())).collect();
        assert_eq!(own, vec![(1, "wireless#1".into()), (3, "touchpad".into())]);
        pads.apply_station_pad(Some(&json!("pote")), Some(&json!("touchpad")), &json!({"t": "pad", "station_id": "pote", "key": "touchpad"}));
        let (removed_touch, slot_touch) = pads.remove_pad(Some(&json!("pote")), Some(&json!("touchpad")));
        assert!(removed_touch);
        assert_eq!(slot_touch, Some(3));
        assert!(!pads.pads.contains_key(&3));
        pads.update_roster(Some(&json!("pote")), Some(&json!("Pote")), Some(&json!([{"key": "wireless#1", "name": "Wireless Controller"}, {"key": "clavier#1", "name": "Clavier"}])));
        let own: Vec<(u64, String)> = pads.roster().into_iter().filter(|e| e["station_id"] == "pote").map(|e| (e["slot"].as_u64().unwrap(), e["key"].as_str().unwrap().to_string())).collect();
        assert_eq!(own, vec![(1, "wireless#1".into()), (3, "clavier#1".into())]);
        pads.close();
    }

    #[test]
    fn rumble_callback_route_par_slot() {
        let (mut pads, _, created) = fake_set();
        pads.apply_pad(&json!({"t": "pad", "slot": 1}));
        pads.apply_pad(&json!({"t": "pad", "slot": 2}));
        {
            let c = created.lock().unwrap();
            let (_, cb) = c.iter().find(|(s, _)| *s == 2).unwrap();
            cb(2, 0.8, 0.3, 250);
        }
        assert_eq!(created.lock().unwrap().len(), 2);
    }

    #[test]
    fn home_neutralise_et_mapping_boutons() {
        assert!(!BUTTON_CODES.contains(&0x2c0));
        assert!(BTN_INDEX.iter().all(|(i, _)| *i != 16));
        for (idx, code) in [
            (0, BTN_SOUTH),
            (1, BTN_EAST),
            (2, BTN_NORTH),
            (3, BTN_WEST),
            (4, BTN_TL),
            (5, BTN_TR),
            (8, BTN_SELECT),
            (9, BTN_START),
            (10, BTN_THUMBL),
            (11, BTN_THUMBR),
        ] {
            assert!(BTN_INDEX.iter().any(|(i, c)| *i == idx && *c == code));
            assert!(BUTTON_CODES.contains(&code));
        }
        let mut b = vec![0.0; 17];
        b[16] = 1.0;
        b[0] = 1.0;
        b[9] = 1.0;
        let (axes, buttons) = pad_axes_buttons(&json!({"a": [0.5, -0.25, 0.0, 1.0], "b": b, "tr": [0.5, 1.0]}));
        assert!(!buttons.contains_key(&0x2c0));
        assert!(!buttons.contains_key(&16));
        assert_eq!(buttons[&BTN_SOUTH], 1);
        assert_eq!(buttons[&BTN_START], 1);
        assert_eq!(buttons[&BTN_EAST], 0);
        assert_eq!(axes[&ABS_X], axis_raw(0.5));
        assert_eq!(axes[&ABS_Y], axis_raw(-0.25));
        assert_eq!(axes[&ABS_Z], trigger_raw(0.5));
        assert_eq!(axes[&ABS_RZ], trigger_raw(1.0));
    }

    #[test]
    fn evenements_et_diff_state() {
        let mut st = PadWriteState { axes: HashMap::new(), buttons: HashMap::new() };
        let mut axes = HashMap::new();
        axes.insert(ABS_X, 128);
        let mut buttons = HashMap::new();
        buttons.insert(BTN_SOUTH, 0);
        let evs = diff_state(&mut st, &axes, &buttons);
        assert_eq!(evs.len(), 2);
        assert!(diff_state(&mut st, &axes, &buttons).is_empty());
        let encoded = encode_events(&[(EV_KEY, BTN_SOUTH, 1), (EV_SYN, SYN_REPORT, 0)], Timeval { tv_sec: 1, tv_usec: 2 });
        assert_eq!(encoded.len(), 2 * std::mem::size_of::<InputEvent>());
        assert_eq!(std::mem::size_of::<InputEvent>(), 24);
        let ev0: InputEvent = unsafe { std::ptr::read_unaligned(encoded.as_ptr() as *const InputEvent) };
        assert_eq!((ev0.type_, ev0.code, ev0.value), (EV_KEY, BTN_SOUTH, 1));
        let ev1: InputEvent = unsafe { std::ptr::read_unaligned(encoded.as_ptr().add(24) as *const InputEvent) };
        assert_eq!((ev1.type_, ev1.code, ev1.value), (EV_SYN, SYN_REPORT, 0));
    }

    fn make_ff(events: Arc<StdMutex<Vec<(i32, f64, f64, i32)>>>) -> (Arc<StdMutex<FfState>>, RumbleCallback) {
        let state = FfState {
            effects: HashMap::from([
                (0, FfEffectData { strong: 65535, weak: 32768, duration: 400, delay: 0 }),
                (1, FfEffectData { strong: 0, weak: 0, duration: 0, delay: 0 }),
            ]),
            gain: None,
            active: None,
            upload_logged: false,
            log_at: 0.0,
        };
        let cb: RumbleCallback = Arc::new(move |slot, s, w, d| events.lock().unwrap().push((slot, s, w, d)));
        (Arc::new(StdMutex::new(state)), cb)
    }

    #[test]
    fn ff_play_stop_et_normalisation() {
        let events = Arc::new(StdMutex::new(Vec::new()));
        let (state, cb) = make_ff(events.clone());
        handle_ff_play(2, 0, 1, &state, &cb);
        assert_eq!(events.lock().unwrap().last().copied(), Some((2, 1.0, 0.5, 400)));
        handle_ff_play(2, 0, 0, &state, &cb);
        assert_eq!(events.lock().unwrap().last().copied(), Some((2, 0.0, 0.0, 0)));
        let n = events.lock().unwrap().len();
        handle_ff_play(2, 0, 0, &state, &cb);
        assert_eq!(events.lock().unwrap().len(), n);
    }

    #[test]
    fn ff_continu_gain_et_inconnu() {
        let events = Arc::new(StdMutex::new(Vec::new()));
        let (state, cb) = make_ff(events.clone());
        state.lock().unwrap().gain = Some(128);
        handle_ff_play(2, 1, 1, &state, &cb);
        let last = *events.lock().unwrap().last().unwrap();
        assert_eq!(last.0, 2);
        assert_eq!(last.1, 0.0);
        assert_eq!(last.3, 60000);
        state.lock().unwrap().gain = Some(255);
        state.lock().unwrap().effects.insert(1, FfEffectData { strong: 65535, weak: 0, duration: 0, delay: 0 });
        handle_ff_play(2, 1, 1, &state, &cb);
        assert_eq!(events.lock().unwrap().last().copied(), Some((2, 1.0, 0.0, 60000)));
        let n = events.lock().unwrap().len();
        handle_ff_play(2, 42, 1, &state, &cb);
        handle_ff_play(2, FF_GAIN, 200, &state, &cb);
        handle_ff_play(2, FF_AUTOCENTER, 100, &state, &cb);
        assert_eq!(events.lock().unwrap().len(), n);
        assert_eq!(state.lock().unwrap().gain, Some(200));
        handle_ff_play(2, 0, 1, &state, &cb);
        assert_eq!(events.lock().unwrap().last().copied(), Some((2, 0.784, 0.392, 400)));
    }

    #[test]
    fn reset_relache_vibration_active() {
        let events = Arc::new(StdMutex::new(Vec::new()));
        let (state, cb) = make_ff(events.clone());
        state.lock().unwrap().active = Some(0);
        release_ff(&state, 2, &cb);
        assert_eq!(events.lock().unwrap().last().copied(), Some((2, 0.0, 0.0, 0)));
        state.lock().unwrap().active = None;
        let n = events.lock().unwrap().len();
        release_ff(&state, 2, &cb);
        assert_eq!(events.lock().unwrap().len(), n);
    }
}
