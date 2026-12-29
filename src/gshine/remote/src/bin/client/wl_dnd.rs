//! Dépôt de fichiers Wayland (TK-19) sur la fenêtre winit existante.
//!
//! winit 0.30 n'implémente pas le glisser-déposer Wayland (`DroppedFile` est
//! X11/macOS/Windows seulement). On greffe donc un `wl_data_device` sur la
//! **même connexion Wayland** que winit (pointeur `wl_display` via
//! `raw-window-handle`, backend libwayland « invité ») dans un fil dédié avec
//! sa propre file d'événements : le compositeur envoie `enter`/`drop` pour la
//! surface focalisée du client, on accepte `text/uri-list`, on lit le tube et
//! on transmet les chemins locaux à la boucle principale.

use std::ffi::c_void;
use std::fs::File;
use std::io::Read;
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use winit::event_loop::EventLoopProxy;

use wayland_client::backend::Backend;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle};

use crate::UserEvent;

#[derive(Default)]
struct OfferData {
    mimes: Mutex<Vec<String>>,
}

struct DndState {
    proxy: EventLoopProxy<UserEvent>,
    drag_offer: Option<WlDataOffer>,
    drag_serial: u32,
    finishing: Option<(WlDataOffer, Arc<AtomicBool>)>,
}

impl Dispatch<WlRegistry, GlobalListContents> for DndState {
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

impl Dispatch<WlDataDeviceManager, ()> for DndState {
    fn event(
        _state: &mut Self,
        _proxy: &WlDataDeviceManager,
        _event: <WlDataDeviceManager as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for DndState {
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

impl Dispatch<WlDataOffer, OfferData> for DndState {
    fn event(
        _state: &mut Self,
        _proxy: &WlDataOffer,
        event: wl_data_offer::Event,
        data: &OfferData,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_offer::Event::Offer { mime_type } => {
                if let Ok(mut list) = data.mimes.lock() {
                    list.push(mime_type);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for DndState {
    event_created_child!(DndState, WlDataDevice, [
        0 => (WlDataOffer, OfferData::default()),
    ]);

    fn event(
        state: &mut Self,
        _proxy: &WlDataDevice,
        event: wl_data_device::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { .. } => {}
            wl_data_device::Event::Enter {
                serial, id, ..
            } => {
                if let Some(old) = state.drag_offer.take() {
                    old.destroy();
                }
                let Some(offer) = id else { return };
                let accepts = offer
                    .data::<OfferData>()
                    .map(|d| {
                        d.mimes
                            .lock()
                            .map(|m| m.iter().any(|s| s == "text/uri-list"))
                            .unwrap_or(false)
                    })
                    .unwrap_or(false);
                if accepts {
                    if offer.version() >= 3 {
                        offer.set_actions(DndAction::Copy, DndAction::Copy);
                    }
                    offer.accept(serial, Some("text/uri-list".to_string()));
                    state.drag_offer = Some(offer);
                    state.drag_serial = serial;
                } else {
                    offer.accept(serial, None);
                    offer.destroy();
                }
            }
            wl_data_device::Event::Leave => {
                if let Some(offer) = state.drag_offer.take() {
                    offer.destroy();
                }
            }
            wl_data_device::Event::Motion { .. } => {}
            wl_data_device::Event::Drop => {
                let Some(offer) = state.drag_offer.take() else {
                    return;
                };
                let serial = state.drag_serial;
                let mut fds = [0i32; 2];
                if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
                    offer.destroy();
                    return;
                }
                let read_fd = unsafe { OwnedFd::from_raw_fd(fds[0]) };
                let write_fd = unsafe { OwnedFd::from_raw_fd(fds[1]) };
                offer.receive("text/uri-list".to_string(), write_fd.as_fd());
                drop(write_fd);
                if offer.version() >= 3 {
                    offer.set_actions(DndAction::Copy, DndAction::Copy);
                }
                offer.accept(serial, Some("text/uri-list".to_string()));
                let done = Arc::new(AtomicBool::new(false));
                state.finishing = Some((offer, done.clone()));
                let proxy = state.proxy.clone();
                thread::spawn(move || {
                    let mut file = File::from(read_fd);
                    let mut data = Vec::new();
                    let _ = file.by_ref().take(2 * 1024 * 1024).read_to_end(&mut data);
                    let text = String::from_utf8_lossy(&data);
                    let paths = gremote_stream::transfer::parse_clipboard_paths(&text);
                    if !paths.is_empty() {
                        let _ = proxy.send_event(UserEvent::FilesDropped(paths));
                    }
                    done.store(true, Ordering::SeqCst);
                });
            }
            wl_data_device::Event::Selection { .. } => {
                if std::env::var("GREMOTE_CLIENT_DEBUG").ok().as_deref() == Some("1") {
                    eprintln!("[WL-DND] sélection Wayland annoncée");
                }
            }
            _ => {}
        }
    }
}

fn poll_fd(fd: std::os::fd::BorrowedFd<'_>, timeout_ms: i32) -> bool {
    let mut pfd = libc::pollfd {
        fd: {
            use std::os::fd::AsRawFd;
            fd.as_raw_fd()
        },
        events: libc::POLLIN,
        revents: 0,
    };
    let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
    rc > 0 && (pfd.revents & libc::POLLIN) != 0
}

/// Démarre l'écouteur Wayland dans un fil dédié ; `stop` l'arrête proprement.
pub fn spawn(
    display_ptr: *mut c_void,
    proxy: EventLoopProxy<UserEvent>,
    stop: Arc<AtomicBool>,
) -> Option<thread::JoinHandle<()>> {
    let addr = display_ptr as usize;
    thread::Builder::new()
        .name("gremote-wl-dnd".to_string())
        .spawn(move || run(addr as *mut c_void, proxy, stop))
        .ok()
}

fn run(display_ptr: *mut c_void, proxy: EventLoopProxy<UserEvent>, stop: Arc<AtomicBool>) {
    let backend = unsafe { Backend::from_foreign_display(display_ptr as *mut _) };
    let conn = Connection::from_backend(backend);
    let (globals, mut queue) = match registry_queue_init::<DndState>(&conn) {
        Ok(v) => v,
        Err(_) => return,
    };
    let qh = queue.handle();
    let Ok(manager) =
        globals.bind::<WlDataDeviceManager, DndState, ()>(&qh, 1..=3, ())
    else {
        return;
    };
    let Ok(seat) = globals.bind::<WlSeat, DndState, ()>(&qh, 1..=7, ()) else {
        return;
    };
    let _device = manager.get_data_device(&seat, &qh, ());
    let mut state = DndState {
        proxy,
        drag_offer: None,
        drag_serial: 0,
        finishing: None,
    };
    let _ = conn.flush();
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let _ = queue.dispatch_pending(&mut state);
        if let Some((offer, done)) = &state.finishing {
            if done.load(Ordering::SeqCst) {
                if offer.version() >= 3 {
                    offer.finish();
                }
                offer.destroy();
                state.finishing = None;
            }
        }
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let _ = conn.flush();
        if let Some(guard) = conn.prepare_read() {
            if poll_fd(guard.connection_fd(), 50) {
                let _ = guard.read();
            }
            // Sinon le garde est abandonné : libwayland annule la lecture.
        } else {
            thread::sleep(Duration::from_millis(10));
        }
    }
    if let Some((offer, _)) = state.finishing.take() {
        offer.destroy();
    }
    if let Some(offer) = state.drag_offer.take() {
        offer.destroy();
    }
    let _ = conn.flush();
    // Le backend invité ne ferme pas la connexion de winit.
}
