//! Curseur personnalisé Wayland (TK-24).
//!
//! winit 0.30.13 ne pose pas `CustomCursor` sur le `wl_pointer` de la
//! fenêtre (seuls les `CursorIcon` nommés passent) : on greffe un `wl_pointer`
//! sur la **même connexion Wayland** que winit (même technique que `wl_dnd.rs`
//! pour le dépôt de fichiers), on crée une surface `wl_shm` avec la bitmap
//! RGBA reçue du serveur et on appelle `set_cursor(serial, surface, hotx,
//! hoty)` avec le serial du dernier `enter`. Le curseur local reste celui du
//! client (aucun curseur incrusté dans la vidéo).

use std::ffi::c_void;
use std::fs::File;
use std::os::fd::{AsFd, AsRawFd, FromRawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use wayland_client::backend::Backend;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_compositor::{self, WlCompositor};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::{self, WlShmPool};
use wayland_client::protocol::wl_surface::{self, WlSurface};
use wayland_client::{Connection, Dispatch, QueueHandle};

use gremote_stream::cursor::CursorShape;

/// Handle côté boucle principale : pousse la dernière forme reçue au fil
/// Wayland qui la pose sur le pointeur.
pub struct WaylandCursor {
    pending: Arc<Mutex<Option<CursorShape>>>,
    stop: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}

impl WaylandCursor {
    pub fn spawn(display_ptr: *mut c_void) -> Option<Self> {
        let pending = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let p = pending.clone();
        let s = stop.clone();
        let addr = display_ptr as usize;
        let join = thread::Builder::new()
            .name("gremote-wl-cursor".to_string())
            .spawn(move || run(addr, p, s))
            .ok()?;
        Some(Self {
            pending,
            stop,
            join: Some(join),
        })
    }

    pub fn set_shape(&self, shape: CursorShape) {
        if let Ok(mut slot) = self.pending.lock() {
            *slot = Some(shape);
        }
    }
}

impl Drop for WaylandCursor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

struct CursorRender {
    surface: WlSurface,
    _buffer: WlBuffer,
    _pool: WlShmPool,
    _file: File,
    map: *mut c_void,
    map_len: usize,
    hotx: i32,
    hoty: i32,
}

impl Drop for CursorRender {
    fn drop(&mut self) {
        self._buffer.destroy();
        self._pool.destroy();
        self.surface.destroy();
        if !self.map.is_null() && self.map_len > 0 {
            unsafe {
                libc::munmap(self.map, self.map_len);
            }
        }
    }
}

struct CursorState {
    compositor: WlCompositor,
    shm: WlShm,
    pointer: WlPointer,
    last_serial: Option<u32>,
    desired: Option<CursorShape>,
    applied_id: Option<u64>,
    current: Option<CursorRender>,
}

impl Dispatch<WlRegistry, GlobalListContents> for CursorState {
    fn event(
        _state: &mut Self,
        _proxy: &WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlCompositor, ()> for CursorState {
    fn event(
        _state: &mut Self,
        _proxy: &WlCompositor,
        _event: wl_compositor::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlShm, ()> for CursorState {
    fn event(
        _state: &mut Self,
        _proxy: &WlShm,
        _event: wl_shm::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlShmPool, ()> for CursorState {
    fn event(
        _state: &mut Self,
        _proxy: &WlShmPool,
        _event: wl_shm_pool::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSurface, ()> for CursorState {
    fn event(
        _state: &mut Self,
        _proxy: &WlSurface,
        _event: wl_surface::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlBuffer, ()> for CursorState {
    fn event(
        _state: &mut Self,
        _proxy: &WlBuffer,
        _event: wl_buffer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for CursorState {
    fn event(
        _state: &mut Self,
        _proxy: &WlSeat,
        _event: wl_seat::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlPointer, ()> for CursorState {
    fn event(
        state: &mut Self,
        pointer: &WlPointer,
        event: wl_pointer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter { serial, .. } => {
                state.last_serial = Some(serial);
                // Le compositeur peut avoir perdu le curseur précédent en
                // quittant la fenêtre : le reposer avec le serial d'enter.
                if let Some(desired) = state.desired.as_ref() {
                    if desired.hidden {
                        pointer.set_cursor(serial, None, 0, 0);
                        state.current = None;
                        state.applied_id = Some(0);
                    } else if let Some(cur) = state.current.as_ref() {
                        pointer.set_cursor(serial, Some(&cur.surface), cur.hotx, cur.hoty);
                    }
                }
            }
            wl_pointer::Event::Leave { .. } => {}
            _ => {}
        }
    }
}

fn poll_fd(fd: std::os::fd::BorrowedFd<'_>, timeout_ms: i32) -> bool {
    use std::os::fd::AsRawFd;
    let mut pfd = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
    rc > 0 && (pfd.revents & libc::POLLIN) != 0
}

fn create_render(
    state: &mut CursorState,
    qh: &QueueHandle<CursorState>,
    shape: &CursorShape,
) -> Option<CursorRender> {
    let w = shape.width as i32;
    let h = shape.height as i32;
    let stride = w * 4;
    let len = (stride * h) as usize;
    let fd = unsafe { libc::memfd_create(b"gremote-cursor\0".as_ptr() as *const libc::c_char, libc::MFD_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    if unsafe { libc::ftruncate(fd, len as libc::off_t) } != 0 {
        unsafe { libc::close(fd) };
        return None;
    }
    let file = unsafe { File::from_raw_fd(fd) };
    let map = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            len,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            file.as_raw_fd(),
            0,
        )
    };
    if map == libc::MAP_FAILED {
        return None;
    }
    let dst = unsafe { std::slice::from_raw_parts_mut(map as *mut u8, len) };
    for (src_px, dst_px) in shape.rgba.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
        let a = src_px[3] as u32;
        // wl_shm ARGB8888 : octets B,G,R,A prémultipliés (alpha d'abord).
        dst_px[0] = ((src_px[2] as u32 * a + 127) / 255) as u8;
        dst_px[1] = ((src_px[1] as u32 * a + 127) / 255) as u8;
        dst_px[2] = ((src_px[0] as u32 * a + 127) / 255) as u8;
        dst_px[3] = src_px[3];
    }
    let pool = state.shm.create_pool(file.as_fd(), len as i32, qh, ());
    let buffer = pool.create_buffer(0, w, h, stride, wl_shm::Format::Argb8888, qh, ());
    let surface = state.compositor.create_surface(qh, ());
    surface.attach(Some(&buffer), 0, 0);
    surface.damage(0, 0, w, h);
    let hotx = shape.hotx.clamp(0, w.saturating_sub(1));
    let hoty = shape.hoty.clamp(0, h.saturating_sub(1));
    Some(CursorRender {
        surface,
        _buffer: buffer,
        _pool: pool,
        _file: file,
        map,
        map_len: len,
        hotx,
        hoty,
    })
}

fn run(
    display_addr: usize,
    pending: Arc<Mutex<Option<CursorShape>>>,
    stop: Arc<AtomicBool>,
) {
    let display_ptr = display_addr as *mut c_void;
    let backend = unsafe { Backend::from_foreign_display(display_ptr as *mut _) };
    let conn = Connection::from_backend(backend);
    let (globals, mut queue) = match registry_queue_init::<CursorState>(&conn) {
        Ok(v) => v,
        Err(_) => return,
    };
    let qh = queue.handle();
    let Ok(compositor) = globals.bind::<WlCompositor, CursorState, ()>(&qh, 1..=4, ()) else {
        return;
    };
    let Ok(shm) = globals.bind::<WlShm, CursorState, ()>(&qh, 1..=1, ()) else {
        return;
    };
    let Ok(seat) = globals.bind::<WlSeat, CursorState, ()>(&qh, 1..=7, ()) else {
        return;
    };
    let pointer = seat.get_pointer(&qh, ());
    let mut state = CursorState {
        compositor,
        shm,
        pointer: pointer.clone(),
        last_serial: None,
        desired: None,
        applied_id: None,
        current: None,
    };
    let _ = conn.flush();
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let _ = queue.dispatch_pending(&mut state);
        if let Ok(mut slot) = pending.lock() {
            if let Some(shape) = slot.take() {
                state.applied_id = None;
                state.desired = Some(shape);
            }
        }
        let desired = state.desired.clone();
        if state.applied_id != desired.as_ref().map(|s| s.id) {
            if let (Some(serial), Some(shape)) = (state.last_serial, desired.as_ref()) {
                if shape.hidden {
                    state.pointer.set_cursor(serial, None, 0, 0);
                    state.current = None;
                    state.applied_id = Some(0);
                    let _ = conn.flush();
                } else if let Some(render) = create_render(&mut state, &qh, shape) {
                    render
                        .surface
                        .commit();
                    state
                        .pointer
                        .set_cursor(serial, Some(&render.surface), render.hotx, render.hoty);
                    // Le destructeur de l'ancien curseur part après set_cursor
                    // sur la même connexion (ordre des requêtes garanti).
                    state.current = Some(render);
                    state.applied_id = Some(shape.id);
                    let _ = conn.flush();
                }
            }
        }
        let _ = conn.flush();
        if let Some(guard) = conn.prepare_read() {
            if poll_fd(guard.connection_fd(), 30) {
                let _ = guard.read();
            }
        } else {
            thread::sleep(Duration::from_millis(10));
        }
    }
    let _ = conn.flush();
    // Le backend invité ne ferme pas la connexion de winit.
}
