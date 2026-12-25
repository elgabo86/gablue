use std::cell::Cell;
use std::collections::HashSet;
use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use libloading::Library;
use serde_json::Value;

use crate::keycodes::evdev_code_for_name;

#[repr(C)]
struct XWindowAttributes {
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    border_width: c_int,
    depth: c_int,
    visual: *mut c_void,
    root: c_ulong,
    class: c_int,
    bit_gravity: c_int,
    win_gravity: c_int,
    backing_store: c_int,
    backing_planes: c_ulong,
    backing_pixel: c_ulong,
    save_under: c_int,
    colormap: c_ulong,
    map_installed: c_int,
    map_state: c_int,
    all_event_masks: c_long,
    your_event_mask: c_long,
    do_not_propagate_mask: c_long,
    override_redirect: c_int,
    screen: *mut c_void,
}
#[allow(non_camel_case_types)]
type c_long = libc::c_long;

type XOpenDisplayFn = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type XCloseDisplayFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type XDefaultRootWindowFn = unsafe extern "C" fn(*mut c_void) -> c_ulong;
type XQueryTreeFn = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    *mut c_ulong,
    *mut c_ulong,
    *mut *mut c_ulong,
    *mut c_uint,
) -> c_int;
type XFreeFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type XGetWindowAttributesFn =
    unsafe extern "C" fn(*mut c_void, c_ulong, *mut XWindowAttributes) -> c_int;
type XTranslateCoordinatesFn = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_ulong,
    c_int,
    c_int,
    *mut c_int,
    *mut c_int,
    *mut c_ulong,
) -> c_int;
type XWarpPointerFn = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_ulong,
    c_int,
    c_int,
    c_uint,
    c_uint,
    c_int,
    c_int,
) -> c_int;
type XFlushFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type XQueryPointerFn = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    *mut c_ulong,
    *mut c_ulong,
    *mut c_int,
    *mut c_int,
    *mut c_int,
    *mut c_int,
    *mut c_uint,
) -> c_int;
type XTestFakeKeyEventFn =
    unsafe extern "C" fn(*mut c_void, c_uint, c_int, c_ulong) -> c_int;
type XTestFakeButtonEventFn =
    unsafe extern "C" fn(*mut c_void, c_uint, c_int, c_ulong) -> c_int;
type XTestFakeRelativeMotionFn = unsafe extern "C" fn(*mut c_void, c_int, c_int, c_ulong) -> c_int;
type XIOErrorHandlerFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type XSetIOErrorHandlerFn =
    unsafe extern "C" fn(Option<XIOErrorHandlerFn>) -> Option<XIOErrorHandlerFn>;

extern "C" {
    fn _setjmp(env: *mut c_void) -> c_int;
    fn longjmp(env: *mut c_void, val: c_int) -> !;
}

thread_local! {
    static XIO_JMP: Cell<*mut c_void> = const { Cell::new(std::ptr::null_mut()) };
}

/// Par défaut Xlib appelle exit(1) sur toute erreur d'E/S X (Xwayland mort
/// avec gamescope) : le serveur Gshine entier disparaissait. Le gestionnaire
/// personnalisé revient dans `guarded_xcall` par longjmp et marque seulement
/// cette connexion XTest morte.
unsafe extern "C" fn x_io_error_handler(_display: *mut c_void) -> c_int {
    let ptr = XIO_JMP.with(|c| c.get());
    if !ptr.is_null() {
        longjmp(ptr, 1);
    }
    libc::pthread_exit(std::ptr::null_mut());
}

#[repr(C, align(16))]
struct JmpBuf([u8; 256]);

fn guarded_xcall<R>(dead: &AtomicBool, default: R, f: impl FnOnce() -> R) -> R {
    if dead.load(Ordering::SeqCst) {
        return default;
    }
    let mut jmp = JmpBuf([0u8; 256]);
    let prev = XIO_JMP.with(|c| c.replace(jmp.0.as_mut_ptr() as *mut c_void));
    let rc = unsafe { _setjmp(jmp.0.as_mut_ptr() as *mut c_void) };
    let out = if rc == 0 {
        f()
    } else {
        dead.store(true, Ordering::SeqCst);
        default
    };
    XIO_JMP.with(|c| c.set(prev));
    out
}

struct X11 {
    _libx11: Library,
    _libxtst: Library,
    open_display: XOpenDisplayFn,
    close_display: XCloseDisplayFn,
    default_root: XDefaultRootWindowFn,
    query_tree: XQueryTreeFn,
    xfree: XFreeFn,
    get_attrs: XGetWindowAttributesFn,
    translate: XTranslateCoordinatesFn,
    warp_pointer: XWarpPointerFn,
    flush: XFlushFn,
    query_pointer: XQueryPointerFn,
    test_key: XTestFakeKeyEventFn,
    test_button: XTestFakeButtonEventFn,
    test_rel_motion: XTestFakeRelativeMotionFn,
}

impl X11 {
    fn load() -> Result<Self, String> {
        unsafe {
            let libx11 = Library::new("libX11.so.6").map_err(|e| format!("libX11.so.6 : {}", e))?;
            let libxtst = Library::new("libXtst.so.6").map_err(|e| format!("libXtst.so.6 : {}", e))?;
            macro_rules! sym {
                ($lib:expr, $name:literal, $ty:ty) => {{
                    let s: libloading::Symbol<$ty> = $lib
                        .get(concat!($name, "\0").as_bytes())
                        .map_err(|e| format!("{} : {}", $name, e))?;
                    *s
                }};
            }
            let open_display = sym!(libx11, "XOpenDisplay", XOpenDisplayFn);
            let close_display = sym!(libx11, "XCloseDisplay", XCloseDisplayFn);
            let default_root = sym!(libx11, "XDefaultRootWindow", XDefaultRootWindowFn);
            let query_tree = sym!(libx11, "XQueryTree", XQueryTreeFn);
            let xfree = sym!(libx11, "XFree", XFreeFn);
            let get_attrs = sym!(libx11, "XGetWindowAttributes", XGetWindowAttributesFn);
            let translate = sym!(libx11, "XTranslateCoordinates", XTranslateCoordinatesFn);
            let warp_pointer = sym!(libx11, "XWarpPointer", XWarpPointerFn);
            let flush = sym!(libx11, "XFlush", XFlushFn);
            let query_pointer = sym!(libx11, "XQueryPointer", XQueryPointerFn);
            let test_key = sym!(libxtst, "XTestFakeKeyEvent", XTestFakeKeyEventFn);
            let test_button = sym!(libxtst, "XTestFakeButtonEvent", XTestFakeButtonEventFn);
            let test_rel_motion =
                sym!(libxtst, "XTestFakeRelativeMotionEvent", XTestFakeRelativeMotionFn);
            let set_io_error_handler =
                sym!(libx11, "XSetIOErrorHandler", XSetIOErrorHandlerFn);
            set_io_error_handler(Some(x_io_error_handler));
            Ok(X11 {
                _libx11: libx11,
                _libxtst: libxtst,
                open_display,
                close_display,
                default_root,
                query_tree,
                xfree,
                get_attrs,
                translate,
                warp_pointer,
                flush,
                query_pointer,
                test_key,
                test_button,
                test_rel_motion,
            })
        }
    }
}

pub struct XTestInput {
    x11: Option<X11>,
    display: *mut c_void,
    root: c_ulong,
    width: i32,
    height: i32,
    keys: Mutex<HashSet<c_uint>>,
    buttons: Mutex<HashSet<c_uint>>,
    // Géométrie de la fenêtre active mise en cache : active_window_rect() fait
    // des requêtes X synchrones (QueryTree/GetWindowAttributes/Translate),
    // coûteuses à chaque mouvement souris ; la fenêtre change rarement.
    window_cache: Mutex<Option<((i32, i32, i32, i32), std::time::Instant)>>,
    // Dernière position absolue visée (rect de fenêtre utilisé + cible écran) :
    // les mouvements suivants sont envoyés en XTest relatif (même delta) pour
    // que les jeux qui lisent XI_RawMotion (souris capturée en mode relatif)
    // voient aussi le mouvement en mode souris non réel ; XWarpPointer reste
    // utilisé au premier mouvement et quand la fenêtre/le mappage change.
    last_abs: Mutex<Option<(Option<(i32, i32, i32, i32)>, i32, i32)>>,
    closed: AtomicBool,
    x_dead: AtomicBool,
    #[cfg(test)]
    test_calls: Mutex<Vec<TestCall>>,
    #[cfg(test)]
    test_window: Mutex<Option<(i32, i32, i32, i32)>>,
    #[cfg(test)]
    test_cursor: Mutex<Option<(i32, i32)>>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum TestCall {
    Key(u32, bool),
    Button(u32, bool),
    Flush,
    Warp(i32, i32),
    Rel(i32, i32),
}

unsafe impl Send for XTestInput {}
unsafe impl Sync for XTestInput {}

pub fn evdev_key_name_for_code(code: &str) -> Option<String> {
    const SPECIAL: &[(&str, &str)] = &[
        ("Space", "KEY_SPACE"),
        ("Enter", "KEY_ENTER"),
        ("Tab", "KEY_TAB"),
        ("Backspace", "KEY_BACKSPACE"),
        ("Escape", "KEY_ESC"),
        ("Delete", "KEY_DELETE"),
        ("Insert", "KEY_INSERT"),
        ("Home", "KEY_HOME"),
        ("End", "KEY_END"),
        ("PageUp", "KEY_PAGEUP"),
        ("PageDown", "KEY_PAGEDOWN"),
        ("ArrowUp", "KEY_UP"),
        ("ArrowDown", "KEY_DOWN"),
        ("ArrowLeft", "KEY_LEFT"),
        ("ArrowRight", "KEY_RIGHT"),
        ("ShiftLeft", "KEY_LEFTSHIFT"),
        ("ShiftRight", "KEY_RIGHTSHIFT"),
        ("ControlLeft", "KEY_LEFTCTRL"),
        ("ControlRight", "KEY_RIGHTCTRL"),
        ("AltLeft", "KEY_LEFTALT"),
        ("AltRight", "KEY_RIGHTALT"),
        ("MetaLeft", "KEY_LEFTMETA"),
        ("MetaRight", "KEY_RIGHTMETA"),
        ("CapsLock", "KEY_CAPSLOCK"),
        ("NumLock", "KEY_NUMLOCK"),
        ("ScrollLock", "KEY_SCROLLLOCK"),
        ("Pause", "KEY_PAUSE"),
        ("PrintScreen", "KEY_SYSRQ"),
        ("ContextMenu", "KEY_COMPOSE"),
        ("Minus", "KEY_MINUS"),
        ("Equal", "KEY_EQUAL"),
        ("BracketLeft", "KEY_LEFTBRACE"),
        ("BracketRight", "KEY_RIGHTBRACE"),
        ("Backslash", "KEY_BACKSLASH"),
        ("Semicolon", "KEY_SEMICOLON"),
        ("Quote", "KEY_APOSTROPHE"),
        ("Backquote", "KEY_GRAVE"),
        ("Comma", "KEY_COMMA"),
        ("Period", "KEY_DOT"),
        ("Slash", "KEY_SLASH"),
        ("IntlBackslash", "KEY_102ND"),
        ("NumpadAdd", "KEY_KPPLUS"),
        ("NumpadSubtract", "KEY_KPMINUS"),
        ("NumpadMultiply", "KEY_KPASTERISK"),
        ("NumpadDivide", "KEY_KPSLASH"),
        ("NumpadEnter", "KEY_KPENTER"),
        ("NumpadDecimal", "KEY_KPDOT"),
    ];
    for (k, v) in SPECIAL {
        if code == *k {
            return Some((*v).to_string());
        }
    }
    let bytes = code.as_bytes();
    if bytes.len() == 4 && code.starts_with("Key") && bytes[3].is_ascii_uppercase() {
        return Some(format!("KEY_{}", bytes[3] as char));
    }
    if bytes.len() == 6
        && code.starts_with("Digit")
        && bytes[5].is_ascii_digit()
    {
        return Some(format!("KEY_{}", bytes[5] as char));
    }
    if bytes.len() == 7
        && code.starts_with("Numpad")
        && bytes[6].is_ascii_digit()
    {
        return Some(format!("KEY_KP{}", bytes[6] as char));
    }
    if let Some(rest) = code.strip_prefix('F') {
        if let Ok(n) = rest.parse::<u32>() {
            if (1..=24).contains(&n) {
                return Some(format!("KEY_F{}", n));
            }
        }
    }
    None
}

pub fn x11_keycode_for_code(code: &str) -> Option<u32> {
    let name = evdev_key_name_for_code(code)?;
    let ev = evdev_code_for_name(&name)?;
    Some((ev + 8) as u32)
}

pub fn map_output_to_window(
    nx: f64,
    ny: f64,
    out_w: u32,
    out_h: u32,
    win_x: i32,
    win_y: i32,
    win_w: i32,
    win_h: i32,
) -> (i32, i32) {
    let out_w = out_w.max(1) as f64;
    let out_h = out_h.max(1) as f64;
    let win_wf = win_w.max(1) as f64;
    let win_hf = win_h.max(1) as f64;
    let scale = (out_w / win_wf).min(out_h / win_hf);
    let disp_w = win_wf * scale;
    let disp_h = win_hf * scale;
    let off_x = (out_w - disp_w) / 2.0;
    let off_y = (out_h - disp_h) / 2.0;
    let ox = nx.clamp(0.0, 1.0) * (out_w - 1.0);
    let oy = ny.clamp(0.0, 1.0) * (out_h - 1.0);
    let lx = ((ox - off_x) / scale).clamp(0.0, win_wf - 1.0);
    let ly = ((oy - off_y) / scale).clamp(0.0, win_hf - 1.0);
    (
        win_x + (lx.round() as i32),
        win_y + (ly.round() as i32),
    )
}

impl XTestInput {
    pub fn new(display_name: &str, width: u32, height: u32) -> Result<Self, String> {
        let x11 = X11::load()?;
        let c_name = CString::new(display_name).map_err(|_| "nom d'affichage invalide".to_string())?;
        let open_dead = AtomicBool::new(false);
        let display = guarded_xcall(&open_dead, std::ptr::null_mut(), || unsafe {
            (x11.open_display)(c_name.as_ptr())
        });
        if display.is_null() {
            return Err(format!("impossible d'ouvrir l'affichage X {}", display_name));
        }
        let root = guarded_xcall(&open_dead, 0, || unsafe { (x11.default_root)(display) });
        if open_dead.load(Ordering::SeqCst) || root == 0 {
            return Err(format!("affichage X {} perdu à l'ouverture", display_name));
        }
        Ok(Self {
            x11: Some(x11),
            display,
            root,
            width: width.max(1) as i32,
            height: height.max(1) as i32,
            keys: Mutex::new(HashSet::new()),
            buttons: Mutex::new(HashSet::new()),
            window_cache: Mutex::new(None),
            last_abs: Mutex::new(None),
            closed: AtomicBool::new(false),
            x_dead: AtomicBool::new(false),
            #[cfg(test)]
            test_calls: Mutex::new(Vec::new()),
            #[cfg(test)]
            test_window: Mutex::new(None),
            #[cfg(test)]
            test_cursor: Mutex::new(None),
        })
    }

    #[cfg(test)]
    pub fn new_test(width: i32, height: i32) -> Self {
        Self {
            x11: None,
            display: std::ptr::null_mut(),
            root: 0,
            width,
            height,
            keys: Mutex::new(HashSet::new()),
            buttons: Mutex::new(HashSet::new()),
            window_cache: Mutex::new(None),
            last_abs: Mutex::new(None),
            closed: AtomicBool::new(false),
            x_dead: AtomicBool::new(false),
            test_calls: Mutex::new(Vec::new()),
            test_window: Mutex::new(None),
            test_cursor: Mutex::new(None),
        }
    }

    #[cfg(test)]
    pub fn take_calls(&self) -> Vec<TestCall> {
        std::mem::take(&mut *self.test_calls.lock().unwrap())
    }

    #[cfg(test)]
    pub fn set_test_window(&self, rect: Option<(i32, i32, i32, i32)>) {
        *self.test_window.lock().unwrap() = rect;
        *self.window_cache.lock().unwrap() = None;
    }

    #[cfg(test)]
    pub fn set_test_cursor(&self, pos: Option<(i32, i32)>) {
        *self.test_cursor.lock().unwrap() = pos;
    }

    fn record(&self, #[allow(unused_variables)] call: TestCall) {
        #[cfg(test)]
        self.test_calls.lock().unwrap().push(call);
    }

    fn send_key_event(&self, keycode: u32, press: bool) {
        self.record(TestCall::Key(keycode, press));
        if let Some(x11) = &self.x11 {
            guarded_xcall(&self.x_dead, 0, || unsafe {
                (x11.test_key)(self.display, keycode as c_uint, if press { 1 } else { 0 }, 0)
            });
        }
    }

    fn send_button_event(&self, button: u32, press: bool) {
        self.record(TestCall::Button(button, press));
        if let Some(x11) = &self.x11 {
            guarded_xcall(&self.x_dead, 0, || unsafe {
                (x11.test_button)(self.display, button, if press { 1 } else { 0 }, 0)
            });
        }
    }

    /// XFlush envoie les requêtes X sans attendre de réponse du serveur :
    /// XSync ajoutait un aller-retour bloquant par événement souris/clavier,
    /// d'où un backlog et un input lag sensible en capture souris.
    fn flush(&self) {
        self.record(TestCall::Flush);
        if let Some(x11) = &self.x11 {
            guarded_xcall(&self.x_dead, 0, || unsafe {
                (x11.flush)(self.display)
            });
        }
    }

    /// Position réelle du pointeur X dans la racine : le jeu peut déplacer ou
    /// recentrer le pointeur (capture relative SDL/Wine, confinement), donc
    /// la position supposée par `last_abs` n'est plus fiable pour un delta.
    fn query_pointer_root(&self) -> Option<(i32, i32)> {
        #[cfg(test)]
        {
            return *self.test_cursor.lock().unwrap();
        }
        let x11 = self.x11.as_ref()?;
        guarded_xcall(&self.x_dead, None, || unsafe {
            let mut root_ret: c_ulong = 0;
            let mut child_ret: c_ulong = 0;
            let mut rx: c_int = 0;
            let mut ry: c_int = 0;
            let mut wx: c_int = 0;
            let mut wy: c_int = 0;
            let mut mask: c_uint = 0;
            let ok = (x11.query_pointer)(
                self.display,
                self.root,
                &mut root_ret,
                &mut child_ret,
                &mut rx,
                &mut ry,
                &mut wx,
                &mut wy,
                &mut mask,
            );
            if ok == 0 {
                None
            } else {
                Some((rx, ry))
            }
        })
    }

    fn warp_pointer(&self, x: i32, y: i32) {
        self.record(TestCall::Warp(x, y));
        if let Some(x11) = &self.x11 {
            guarded_xcall(&self.x_dead, 0, || unsafe {
                (x11.warp_pointer)(self.display, 0, self.root, 0, 0, 0, 0, x, y)
            });
        }
    }

    fn relative_motion(&self, dx: i32, dy: i32) {
        self.record(TestCall::Rel(dx, dy));
        if let Some(x11) = &self.x11 {
            guarded_xcall(&self.x_dead, 0, || unsafe {
                (x11.test_rel_motion)(self.display, dx, dy, 0)
            });
        }
    }

    fn active_window_rect(&self) -> Option<(i32, i32, i32, i32)> {
        #[cfg(test)]
        if let Some(rect) = *self.test_window.lock().unwrap() {
            return Some(rect);
        }
        const CACHE_TTL: std::time::Duration = std::time::Duration::from_millis(500);
        if let Some((rect, at)) = *self.window_cache.lock().unwrap() {
            if at.elapsed() < CACHE_TTL {
                return Some(rect);
            }
        }
        let rect = self.query_active_window_rect();
        if rect.is_some() {
            *self.window_cache.lock().unwrap() = Some((rect.unwrap(), std::time::Instant::now()));
        }
        rect
    }

    fn query_active_window_rect(&self) -> Option<(i32, i32, i32, i32)> {
        if self.x11.is_none() {
            return None;
        }
        guarded_xcall(&self.x_dead, None, || self.query_active_window_rect_inner())
    }

    fn query_active_window_rect_inner(&self) -> Option<(i32, i32, i32, i32)> {
        let x11 = self.x11.as_ref()?;
        unsafe {
            let mut root_ret: c_ulong = 0;
            let mut parent_ret: c_ulong = 0;
            let mut children: *mut c_ulong = std::ptr::null_mut();
            let mut nchildren: c_uint = 0;
            let ok = (x11.query_tree)(
                self.display,
                self.root,
                &mut root_ret,
                &mut parent_ret,
                &mut children,
                &mut nchildren,
            );
            if ok == 0 || nchildren == 0 || children.is_null() {
                if !children.is_null() {
                    (x11.xfree)(children as *mut c_void);
                }
                return None;
            }
            let slice = std::slice::from_raw_parts(children, nchildren as usize);
            let mut result = None;
            for &win in slice.iter().rev() {
                let mut attrs: XWindowAttributes = std::mem::zeroed();
                if (x11.get_attrs)(self.display, win, &mut attrs) == 0 {
                    continue;
                }
                if attrs.map_state != 2 {
                    continue;
                }
                if attrs.width < 16 || attrs.height < 16 {
                    continue;
                }
                let mut dx: c_int = 0;
                let mut dy: c_int = 0;
                let mut child: c_ulong = 0;
                if (x11.translate)(
                    self.display,
                    win,
                    self.root,
                    0,
                    0,
                    &mut dx,
                    &mut dy,
                    &mut child,
                ) != 0
                {
                    result = Some((dx, dy, attrs.width, attrs.height));
                    break;
                }
            }
            (x11.xfree)(children as *mut c_void);
            result
        }
    }

    pub fn apply_key(&self, msg: &Value) -> bool {
        let down = msg
            .get("down")
            .and_then(|v| v.as_bool())
            .or_else(|| msg.get("pressed").and_then(|v| v.as_bool()));
        let Some(down) = down else { return false };
        let Some(code) = msg.get("code").and_then(|v| v.as_str()) else {
            return false;
        };
        let Some(keycode) = x11_keycode_for_code(code) else {
            return false;
        };
        if self.closed.load(Ordering::SeqCst) {
            return false;
        }
        let mut keys = self.keys.lock().unwrap();
        if down {
            if keys.contains(&keycode) {
                return true;
            }
            keys.insert(keycode);
            drop(keys);
            self.send_key_event(keycode, true);
            self.flush();
        } else {
            if !keys.contains(&keycode) {
                return true;
            }
            keys.remove(&keycode);
            drop(keys);
            self.send_key_event(keycode, false);
            self.flush();
        }
        true
    }

    pub fn apply_mouse(&self, msg: &Value) -> bool {
        let kind = msg.get("kind").and_then(|v| v.as_str()).unwrap_or("move");
        if kind == "move" {
            if let Some(rel) = msg.get("rel").and_then(|v| v.as_array()) {
                if rel.len() == 2 {
                    let Some(dx0) = rel[0].as_f64() else { return false };
                    let Some(dy0) = rel[1].as_f64() else { return false };
                    let mut dx = dx0.round() as i32;
                    let mut dy = dy0.round() as i32;
                    dx = dx.clamp(-2000, 2000);
                    dy = dy.clamp(-2000, 2000);
                    if dx == 0 && dy == 0 {
                        return true;
                    }
                    if self.closed.load(Ordering::SeqCst) {
                        return false;
                    }
                    // Le pointeur quitte la position suivie par `last_abs` :
                    // le prochain mouvement absolu doit re-warper au lieu de
                    // calculer un delta depuis une position périmée.
                    *self.last_abs.lock().unwrap() = None;
                    self.relative_motion(dx, dy);
                    self.flush();
                    return true;
                }
            }
            if let Some(abs) = msg.get("abs").and_then(|v| v.as_array()) {
                if abs.len() == 2 {
                    let Some(nx0) = abs[0].as_f64() else { return false };
                    let Some(ny0) = abs[1].as_f64() else { return false };
                    let nx = nx0.clamp(0.0, 1.0);
                    let ny = ny0.clamp(0.0, 1.0);
                    if self.closed.load(Ordering::SeqCst) {
                        return false;
                    }
                    let rect = self.active_window_rect();
                    let (px, py) = match rect {
                        Some((wx, wy, ww, wh)) => map_output_to_window(
                            nx, ny, self.width as u32, self.height as u32, wx, wy, ww, wh,
                        ),
                        None => (
                            (nx * (self.width - 1) as f64).round() as i32,
                            (ny * (self.height - 1) as f64).round() as i32,
                        ),
                    };
                    // Position réelle du pointeur : si le jeu l'a récentré/
                    // confiné entre deux mouvements, un delta calculé depuis
                    // `last_abs` laissait un décalage permanent entre le
                    // curseur du jeu et celui du navigateur (clics décalés).
                    // On calcule donc le delta depuis la position réelle lue
                    // par XQueryPointer (le mouvement relatif produit aussi
                    // XI_RawMotion pour les jeux en souris capturée).
                    if let Some((ax, ay)) = self.query_pointer_root() {
                        let dx = px - ax;
                        let dy = py - ay;
                        *self.last_abs.lock().unwrap() = Some((rect, px, py));
                        if dx != 0 || dy != 0 {
                            self.relative_motion(dx, dy);
                            self.flush();
                        }
                        return true;
                    }
                    let mut last = self.last_abs.lock().unwrap();
                    if let Some((prev_rect, lx, ly)) = *last {
                        if prev_rect == rect {
                            let dx = px - lx;
                            let dy = py - ly;
                            *last = Some((rect, px, py));
                            drop(last);
                            if dx != 0 || dy != 0 {
                                // Mouvement relatif : le pointeur X avance du même
                                // delta et les consommateurs XI_RawMotion (SDL
                                // relatif, Wine) reçoivent aussi le mouvement.
                                self.relative_motion(dx, dy);
                                self.flush();
                            }
                            return true;
                        }
                    }
                    *last = Some((rect, px, py));
                    drop(last);
                    self.warp_pointer(px, py);
                    self.flush();
                    return true;
                }
            }
            return false;
        }
        if kind == "button" {
            let button = msg.get("button").and_then(|v| v.as_i64());
            let down = msg.get("down").and_then(|v| v.as_bool());
            let (Some(button), Some(down)) = (button, down) else {
                return false;
            };
            let xbutton: u32 = match button {
                0 => 1,
                1 => 2,
                2 => 3,
                3 => 8,
                4 => 9,
                _ => return false,
            };
            if self.closed.load(Ordering::SeqCst) {
                return false;
            }
            let mut buttons = self.buttons.lock().unwrap();
            if down {
                if buttons.contains(&xbutton) {
                    return true;
                }
                buttons.insert(xbutton);
                drop(buttons);
                self.send_button_event(xbutton, true);
                self.flush();
            } else {
                if !buttons.contains(&xbutton) {
                    return true;
                }
                buttons.remove(&xbutton);
                drop(buttons);
                self.send_button_event(xbutton, false);
                self.flush();
            }
            return true;
        }
        if kind == "wheel" {
            let dx = msg.get("dx").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let dy = msg.get("dy").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let mut buttons: Vec<u32> = Vec::new();
            if dy > 0 {
                for _ in 0..dy.min(10) {
                    buttons.push(5);
                }
            } else if dy < 0 {
                for _ in 0..(-dy).min(10) {
                    buttons.push(4);
                }
            }
            if dx > 0 {
                for _ in 0..dx.min(10) {
                    buttons.push(7);
                }
            } else if dx < 0 {
                for _ in 0..(-dx).min(10) {
                    buttons.push(6);
                }
            }
            if buttons.is_empty() {
                return true;
            }
            if self.closed.load(Ordering::SeqCst) {
                return false;
            }
            for b in buttons {
                self.send_button_event(b, true);
                self.send_button_event(b, false);
            }
            self.flush();
            return true;
        }
        false
    }

    fn release_all_inner(&self) {
        let keys: Vec<u32> = {
            let mut guard = self.keys.lock().unwrap();
            let v = guard.iter().copied().collect();
            guard.clear();
            v
        };
        let buttons: Vec<u32> = {
            let mut guard = self.buttons.lock().unwrap();
            let v = guard.iter().copied().collect();
            guard.clear();
            v
        };
        let changed = !keys.is_empty() || !buttons.is_empty();
        for k in keys {
            self.send_key_event(k, false);
        }
        for b in buttons {
            self.send_button_event(b, false);
        }
        if changed {
            self.flush();
        }
    }

    pub fn release_all(&self) {
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        self.release_all_inner();
    }

    pub fn close(&self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        self.release_all_inner();
        if let Some(x11) = &self.x11 {
            if !self.x_dead.load(Ordering::SeqCst) {
                guarded_xcall(&self.x_dead, 0, || unsafe {
                    (x11.close_display)(self.display)
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn codes_physiques() {
        assert_eq!(evdev_key_name_for_code("KeyA").as_deref(), Some("KEY_A"));
        assert_eq!(x11_keycode_for_code("KeyA"), Some(38));
        assert_eq!(evdev_key_name_for_code("KeyQ").as_deref(), Some("KEY_Q"));
        assert_eq!(x11_keycode_for_code("KeyQ"), Some(24));
        assert_eq!(x11_keycode_for_code("Digit1"), Some(10));
        assert_eq!(x11_keycode_for_code("Space"), Some(65));
        assert_eq!(x11_keycode_for_code("ShiftLeft"), Some(50));
        assert_eq!(x11_keycode_for_code("ArrowUp"), Some(111));
        assert_eq!(x11_keycode_for_code("F12"), Some(96));
        assert_eq!(x11_keycode_for_code("NumpadAdd"), Some(86));
        for bad in ["Bogus", "Keya", "KeyAA", ""] {
            assert!(evdev_key_name_for_code(bad).is_none(), "{}", bad);
            assert!(x11_keycode_for_code(bad).is_none(), "{}", bad);
        }
    }

    #[test]
    fn touche_maintenue_et_repetition_evitee() {
        let inp = XTestInput::new_test(1280, 720);
        assert!(inp.apply_key(&json!({"t": "key", "code": "KeyW", "down": true})));
        assert_eq!(inp.take_calls(), vec![TestCall::Key(25, true), TestCall::Flush]);
        assert!(inp.apply_key(&json!({"t": "key", "code": "KeyW", "down": true})));
        assert!(inp.take_calls().is_empty());
        assert!(inp.apply_key(&json!({"t": "key", "code": "KeyW", "down": false})));
        assert_eq!(inp.take_calls(), vec![TestCall::Key(25, false), TestCall::Flush]);
        inp.apply_key(&json!({"t": "key", "code": "KeyW", "down": false}));
        assert!(inp.take_calls().is_empty());
        assert!(!inp.apply_key(&json!({"code": "Bogus", "down": true})));
        assert!(!inp.apply_key(&json!({"code": "KeyA", "down": "yes"})));
        assert!(inp.apply_key(&json!({"code": "KeyA", "pressed": true})));
        assert_eq!(inp.take_calls(), vec![TestCall::Key(38, true), TestCall::Flush]);
    }

    #[test]
    fn relachement_de_toutes_les_touches() {
        let inp = XTestInput::new_test(1280, 720);
        inp.apply_key(&json!({"code": "KeyA", "down": true}));
        inp.apply_key(&json!({"code": "ShiftLeft", "down": true}));
        inp.take_calls();
        inp.release_all();
        let calls = inp.take_calls();
        assert!(calls.contains(&TestCall::Key(38, false)));
        assert!(calls.contains(&TestCall::Key(50, false)));
        assert!(calls.contains(&TestCall::Flush));
        assert!(inp.keys.lock().unwrap().is_empty());
        inp.release_all();
        assert!(inp.take_calls().is_empty());
    }

    #[test]
    fn souris_absolue_relative_boutons_molette() {
        let inp = XTestInput::new_test(960, 540);
        assert!(inp.apply_mouse(&json!({"t": "mouse", "kind": "move", "abs": [0.25, 0.75]})));
        assert_eq!(inp.take_calls(), vec![TestCall::Warp(240, 404), TestCall::Flush]);
        // Mouvement absolu suivant : delta relatif (les jeux en souris relative
        // reçoivent le mouvement, le pointeur X arrive au même endroit).
        assert!(inp.apply_mouse(&json!({"kind": "move", "abs": [-1, 2]})));
        assert_eq!(inp.take_calls(), vec![TestCall::Rel(-240, 135), TestCall::Flush]);
        assert!(inp.apply_mouse(&json!({"kind": "move", "abs": [0.5, 0.5]})));
        assert_eq!(inp.take_calls(), vec![TestCall::Rel(480, -269), TestCall::Flush]);
        assert!(inp.apply_mouse(&json!({"kind": "move", "rel": [10, -5]})));
        assert_eq!(inp.take_calls(), vec![TestCall::Rel(10, -5), TestCall::Flush]);
        // Après un mouvement relatif, l'absolu suivant re-warpe (le pointeur
        // n'est plus à la position suivie par last_abs).
        assert!(inp.apply_mouse(&json!({"kind": "move", "abs": [0.5, 0.5]})));
        assert_eq!(inp.take_calls(), vec![TestCall::Warp(480, 270), TestCall::Flush]);
        assert!(inp.apply_mouse(&json!({"kind": "button", "button": 2, "down": true})));
        assert!(inp.apply_mouse(&json!({"kind": "button", "button": 2, "down": true})));
        assert_eq!(inp.take_calls(), vec![TestCall::Button(3, true), TestCall::Flush]);
        assert!(inp.apply_mouse(&json!({"kind": "button", "button": 2, "down": false})));
        assert_eq!(inp.take_calls(), vec![TestCall::Button(3, false), TestCall::Flush]);
        assert!(inp.apply_mouse(&json!({"kind": "button", "button": 2, "down": false})));
        assert!(inp.take_calls().is_empty());
        assert!(inp.apply_mouse(&json!({"kind": "wheel", "dy": 1, "dx": 0})));
        assert_eq!(
            inp.take_calls(),
            vec![TestCall::Button(5, true), TestCall::Button(5, false), TestCall::Flush]
        );
        assert!(inp.apply_mouse(&json!({"kind": "wheel", "dy": -2, "dx": -1})));
        let calls = inp.take_calls();
        assert_eq!(calls.iter().filter(|c| **c == TestCall::Button(4, true)).count(), 2);
        assert!(calls.contains(&TestCall::Button(6, true)));
        assert!(!inp.apply_mouse(&json!({"kind": "button", "button": 9, "down": true})));
        assert!(!inp.apply_mouse(&json!({"kind": "button", "button": true, "down": true})));
        assert!(!inp.apply_mouse(&json!({"kind": "nope"})));
    }

    #[test]
    fn abs_corrige_position_reelle_apres_deplacement_du_jeu() {
        let inp = XTestInput::new_test(1280, 720);
        inp.set_test_cursor(Some((300, 200)));
        assert!(inp.apply_mouse(&json!({"kind": "move", "abs": [0.5, 0.5]})));
        assert_eq!(inp.take_calls(), vec![TestCall::Rel(340, 160), TestCall::Flush]);
        // Le jeu a recentré/déplacé le pointeur : le delta suivant repart de
        // la position réelle lue par XQueryPointer pour retomber exactement
        // sur la cible demandée.
        inp.set_test_cursor(Some((500, 400)));
        assert!(inp.apply_mouse(&json!({"kind": "move", "abs": [0.5, 0.5]})));
        assert_eq!(inp.take_calls(), vec![TestCall::Rel(140, -40), TestCall::Flush]);
        inp.set_test_cursor(Some((640, 360)));
        assert!(inp.apply_mouse(&json!({"kind": "move", "abs": [0.5, 0.5]})));
        assert!(inp.take_calls().is_empty());
        inp.set_test_cursor(Some((640, 360)));
        assert!(inp.apply_mouse(&json!({"kind": "move", "abs": [0.25, 0.25]})));
        assert_eq!(inp.take_calls(), vec![TestCall::Rel(-320, -180), TestCall::Flush]);
        // Le repli last_abs reste utilisé si XQueryPointer échoue.
        inp.set_test_cursor(None);
        assert!(inp.apply_mouse(&json!({"kind": "move", "abs": [0.75, 0.75]})));
        let calls = inp.take_calls();
        assert!(matches!(calls.as_slice(), [TestCall::Rel(_, _), TestCall::Flush]));
    }

    #[test]
    fn abs_suivi_fenetre_gamescope_contain() {
        let inp = XTestInput::new_test(1280, 720);
        inp.set_test_window(Some((257, 81, 575, 488)));
        assert!(inp.apply_mouse(&json!({"kind": "move", "abs": [0.5, 0.5]})));
        assert_eq!(inp.take_calls(), vec![TestCall::Warp(544, 325), TestCall::Flush]);
        assert!(inp.apply_mouse(&json!({"kind": "move", "abs": [0.6, 0.5]})));
        let calls = inp.take_calls();
        assert!(matches!(calls.as_slice(), [TestCall::Rel(_, 0), TestCall::Flush]));
        inp.set_test_window(Some((475, 289, 330, 141)));
        assert!(inp.apply_mouse(&json!({"kind": "move", "abs": [0.5, 0.5]})));
        assert_eq!(inp.take_calls(), vec![TestCall::Warp(640, 359), TestCall::Flush]);
        assert_eq!(map_output_to_window(0.0, 0.0, 1280, 720, 475, 289, 330, 141), (475, 289));
        assert_eq!(map_output_to_window(1.0, 1.0, 1280, 720, 475, 289, 330, 141), (804, 429));
    }

    #[test]
    fn xio_error_handler_ne_tue_pas_le_processus() {
        let dead = AtomicBool::new(false);
        let out = guarded_xcall(&dead, 42u32, || {
            unsafe {
                x_io_error_handler(std::ptr::null_mut());
            }
            7u32
        });
        assert_eq!(out, 42);
        assert!(dead.load(Ordering::SeqCst));
        assert_eq!(guarded_xcall(&dead, 99u32, || 7u32), 99);
    }

    #[test]
    fn close_relache_puis_ferme() {
        let inp = XTestInput::new_test(1280, 720);
        inp.apply_key(&json!({"code": "KeyA", "down": true}));
        inp.apply_mouse(&json!({"kind": "button", "button": 0, "down": true}));
        inp.take_calls();
        inp.close();
        let calls = inp.take_calls();
        assert!(calls.contains(&TestCall::Key(38, false)));
        assert!(calls.contains(&TestCall::Button(1, false)));
        assert!(calls.contains(&TestCall::Flush));
        assert!(inp.closed.load(Ordering::SeqCst));
        assert!(!inp.apply_key(&json!({"code": "KeyA", "down": true})));
        assert!(!inp.apply_mouse(&json!({"kind": "move", "rel": [1, 1]})));
        assert!(inp.take_calls().is_empty());
    }
}
