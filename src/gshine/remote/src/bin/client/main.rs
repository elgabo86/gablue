//! gremote-client — client natif du bureau distant Gablue.
//!
//! Fenêtre native (winit + softbuffer), flux H.264 VAAPI décodé par
//! GStreamer, audio Opus (libopus → pacat), clavier/souris envoyés par le
//! même WebSocket, redimensionnement de la session virtuelle distante et
//! presse-papiers texte bidirectionnel. Se connecte à `ws://127.0.0.1:PORT`
//! (tunnel `ssh -L` ou banc local), jamais à un serveur exposé.

mod audio;
mod decoder;
mod proto;
mod render;
mod transfer;
mod wl_cursor;
mod wl_dnd;

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{CustomCursor, Window, WindowId};
use winit::platform::wayland::WindowAttributesExtWayland;

use gshine_core::util::now_ms;
use gremote_stream::clipboard::{ClipboardCmd, ClipboardHandle};

use audio::{AudioCmd, spawn_audio};
use decoder::{DecodeCmd, FrameSink, spawn_decoder};
use proto::{NetConfig, spawn_net};
use render::DestRect;
use transfer::{TransferContext, TransferUi};

pub enum UserEvent {
    /// Une nouvelle image décodée est disponible.
    Frame,
    Hello {
        kind: String,
        width: u32,
        height: u32,
        audio: bool,
        clipboard: bool,
        xfer: String,
    },
    VideoInit {
        width: u32,
        height: u32,
    },
    AudioInit,
    Clipboard(String),
    ResizeAck {
        width: u32,
        height: u32,
        applied: bool,
    },
    /// Le serveur est passé en session virtuelle (écran physique disparu).
    Kind {
        kind: String,
        width: u32,
        height: u32,
    },
    Closed(String),
    /// État de transfert de fichiers mis à jour (progression/annulation).
    Transfer,
    /// Fichiers déposés sur la fenêtre via Wayland (`text/uri-list`).
    FilesDropped(Vec<PathBuf>),
    /// Nouvelle forme du curseur distant (TK-24).
    Cursor(gremote_stream::cursor::CursorShape),
}

struct Args {
    url: String,
    token: Option<String>,
    title: String,
    no_clipboard: bool,
    no_audio: bool,
    local_cursor: bool,
    fullscreen: bool,
    width: u32,
    height: u32,
    /// Taille de fenêtre fournie explicitement (prioritaire sur le `hello`).
    size_explicit: bool,
    exit_after: Option<f64>,
    stats: bool,
    download_dir: Option<PathBuf>,
}

fn parse_test_resize() -> Option<(u32, u32)> {
    let raw = std::env::var("GREMOTE_CLIENT_TEST_RESIZE").ok()?;
    let (w, h) = raw.split_once('x')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

fn usage() -> ! {
    eprintln!(
        "gremote-client — fenêtre native du bureau distant Gablue\n\
         Usage : gremote-client --url ws://127.0.0.1:PORT/ws [--token JETON]\n\
         Options :\n\
           --token T          jeton éphémère de session (ajouté à ?token=)\n\
           --token-stdin      lire le jeton sur stdin (absent d'argv, donc de ps)\n\
           --title T          titre de la fenêtre\n\
           --no-clipboard     désactiver le presse-papiers texte\n\
           --no-audio         ne pas lire le son\n\
           --local-cursor     garder le curseur local visible (défaut : le curseur distant est masqué de la vidéo)\n\
           --hide-local-cursor  masquer le curseur local (curseurs distants non embarqués)\n\
           --fullscreen       démarrer en plein écran (F11 bascule aussi)\n\
           --width W --height H  taille initiale si le serveur ne l'annonce pas\n\
           --stats            journaliser débit/images/s/RTT toutes les 2 s\n\
           --exit-after S     quitter après S secondes (banc)\n\
           --download-dir D   destination locale des téléchargements (défaut ~/Téléchargements)\n\
           Transfert : déposer des fichiers/dossiers sur la fenêtre les envoie\n\
           vers le poste distant ; Ctrl+Maj+D télécharge le fichier/chemin copié\n\
           dans le presse-papiers distant ; Échap annule un transfert en cours.\n\
           -h, --help"
    );
    std::process::exit(2);
}

fn parse_args() -> Args {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut args = Args {
        url: String::new(),
        token: None,
        title: "gremote — bureau distant".to_string(),
        no_clipboard: false,
        no_audio: false,
        local_cursor: true,
        fullscreen: false,
        width: 1280,
        height: 720,
        size_explicit: false,
        exit_after: None,
        stats: false,
        download_dir: std::env::var_os("GREMOTE_DOWNLOAD_DIR").map(PathBuf::from),
    };
    let mut i = 0usize;
    let val = |i: &mut usize, name: &str| -> String {
        *i += 1;
        argv.get(*i)
            .cloned()
            .unwrap_or_else(|| {
                eprintln!("gremote-client : {} attend une valeur", name);
                std::process::exit(2);
            })
    };
    while i < argv.len() {
        match argv[i].as_str() {
            "--url" => args.url = val(&mut i, "--url"),
            "--token" => args.token = Some(val(&mut i, "--token")),
            "--token-stdin" => {
                let mut line = String::new();
                let _ = std::io::stdin().read_line(&mut line);
                let token = line.trim().to_string();
                if !token.is_empty() {
                    args.token = Some(token);
                }
            }
            "--title" => args.title = val(&mut i, "--title"),
            "--no-clipboard" => args.no_clipboard = true,
            "--no-audio" => args.no_audio = true,
            "--local-cursor" => args.local_cursor = true,
            "--hide-local-cursor" => args.local_cursor = false,
            "--fullscreen" => args.fullscreen = true,
            "--width" => {
                args.width = val(&mut i, "--width").parse().unwrap_or(1280).max(160);
                args.size_explicit = true;
            }
            "--height" => {
                args.height = val(&mut i, "--height").parse().unwrap_or(720).max(90);
                args.size_explicit = true;
            }
            "--exit-after" => {
                args.exit_after = val(&mut i, "--exit-after").parse().ok();
            }
            "--stats" => args.stats = true,
            "--download-dir" => args.download_dir = Some(PathBuf::from(val(&mut i, "--download-dir"))),
            "-h" | "--help" => usage(),
            other if other.starts_with("ws://") && args.url.is_empty() => {
                args.url = other.to_string();
            }
            other => {
                eprintln!("gremote-client : option inconnue : {}", other);
                usage();
            }
        }
        i += 1;
    }
    if args.url.is_empty() {
        eprintln!("gremote-client : --url ws://127.0.0.1:PORT/ws obligatoire");
        usage();
    }
    if let Some(token) = args.token.as_ref() {
        let sep = if args.url.contains('?') { '&' } else { '?' };
        args.url = format!("{}{}token={}", args.url, sep, token);
    }
    args
}

/// Code clavier DOM (`KeyboardEvent.code`) depuis une touche physique winit.
fn dom_code(code: KeyCode) -> Option<&'static str> {
    Some(match code {
        KeyCode::Backquote => "Backquote",
        KeyCode::Backslash => "Backslash",
        KeyCode::BracketLeft => "BracketLeft",
        KeyCode::BracketRight => "BracketRight",
        KeyCode::Comma => "Comma",
        KeyCode::Digit0 => "Digit0",
        KeyCode::Digit1 => "Digit1",
        KeyCode::Digit2 => "Digit2",
        KeyCode::Digit3 => "Digit3",
        KeyCode::Digit4 => "Digit4",
        KeyCode::Digit5 => "Digit5",
        KeyCode::Digit6 => "Digit6",
        KeyCode::Digit7 => "Digit7",
        KeyCode::Digit8 => "Digit8",
        KeyCode::Digit9 => "Digit9",
        KeyCode::Equal => "Equal",
        KeyCode::IntlBackslash => "IntlBackslash",
        KeyCode::KeyA => "KeyA",
        KeyCode::KeyB => "KeyB",
        KeyCode::KeyC => "KeyC",
        KeyCode::KeyD => "KeyD",
        KeyCode::KeyE => "KeyE",
        KeyCode::KeyF => "KeyF",
        KeyCode::KeyG => "KeyG",
        KeyCode::KeyH => "KeyH",
        KeyCode::KeyI => "KeyI",
        KeyCode::KeyJ => "KeyJ",
        KeyCode::KeyK => "KeyK",
        KeyCode::KeyL => "KeyL",
        KeyCode::KeyM => "KeyM",
        KeyCode::KeyN => "KeyN",
        KeyCode::KeyO => "KeyO",
        KeyCode::KeyP => "KeyP",
        KeyCode::KeyQ => "KeyQ",
        KeyCode::KeyR => "KeyR",
        KeyCode::KeyS => "KeyS",
        KeyCode::KeyT => "KeyT",
        KeyCode::KeyU => "KeyU",
        KeyCode::KeyV => "KeyV",
        KeyCode::KeyW => "KeyW",
        KeyCode::KeyX => "KeyX",
        KeyCode::KeyY => "KeyY",
        KeyCode::KeyZ => "KeyZ",
        KeyCode::Minus => "Minus",
        KeyCode::Period => "Period",
        KeyCode::Quote => "Quote",
        KeyCode::Semicolon => "Semicolon",
        KeyCode::Slash => "Slash",
        KeyCode::AltLeft => "AltLeft",
        KeyCode::AltRight => "AltRight",
        KeyCode::Backspace => "Backspace",
        KeyCode::CapsLock => "CapsLock",
        KeyCode::ContextMenu => "ContextMenu",
        KeyCode::ControlLeft => "ControlLeft",
        KeyCode::ControlRight => "ControlRight",
        KeyCode::Enter => "Enter",
        KeyCode::SuperLeft => "MetaLeft",
        KeyCode::SuperRight => "MetaRight",
        KeyCode::ShiftLeft => "ShiftLeft",
        KeyCode::ShiftRight => "ShiftRight",
        KeyCode::Space => "Space",
        KeyCode::Tab => "Tab",
        KeyCode::Delete => "Delete",
        KeyCode::End => "End",
        KeyCode::Home => "Home",
        KeyCode::Insert => "Insert",
        KeyCode::PageDown => "PageDown",
        KeyCode::PageUp => "PageUp",
        KeyCode::ArrowDown => "ArrowDown",
        KeyCode::ArrowLeft => "ArrowLeft",
        KeyCode::ArrowRight => "ArrowRight",
        KeyCode::ArrowUp => "ArrowUp",
        KeyCode::NumLock => "NumLock",
        KeyCode::Numpad0 => "Numpad0",
        KeyCode::Numpad1 => "Numpad1",
        KeyCode::Numpad2 => "Numpad2",
        KeyCode::Numpad3 => "Numpad3",
        KeyCode::Numpad4 => "Numpad4",
        KeyCode::Numpad5 => "Numpad5",
        KeyCode::Numpad6 => "Numpad6",
        KeyCode::Numpad7 => "Numpad7",
        KeyCode::Numpad8 => "Numpad8",
        KeyCode::Numpad9 => "Numpad9",
        KeyCode::NumpadAdd => "NumpadAdd",
        KeyCode::NumpadDecimal => "NumpadDecimal",
        KeyCode::NumpadDivide => "NumpadDivide",
        KeyCode::NumpadEnter => "NumpadEnter",
        KeyCode::NumpadMultiply => "NumpadMultiply",
        KeyCode::NumpadSubtract => "NumpadSubtract",
        KeyCode::Escape => "Escape",
        KeyCode::PrintScreen => "PrintScreen",
        KeyCode::ScrollLock => "ScrollLock",
        KeyCode::Pause => "Pause",
        KeyCode::F1 => "F1",
        KeyCode::F2 => "F2",
        KeyCode::F3 => "F3",
        KeyCode::F4 => "F4",
        KeyCode::F5 => "F5",
        KeyCode::F6 => "F6",
        KeyCode::F7 => "F7",
        KeyCode::F8 => "F8",
        KeyCode::F9 => "F9",
        KeyCode::F10 => "F10",
        KeyCode::F11 => "F11",
        KeyCode::F12 => "F12",
        KeyCode::F13 => "F13",
        KeyCode::F14 => "F14",
        KeyCode::F15 => "F15",
        KeyCode::F16 => "F16",
        KeyCode::F17 => "F17",
        KeyCode::F18 => "F18",
        KeyCode::F19 => "F19",
        KeyCode::F20 => "F20",
        KeyCode::F21 => "F21",
        KeyCode::F22 => "F22",
        KeyCode::F23 => "F23",
        KeyCode::F24 => "F24",
        _ => return None,
    })
}

struct App {
    proxy: winit::event_loop::EventLoopProxy<UserEvent>,
    outbox: Sender<String>,
    sink: Arc<FrameSink>,
    decoder_tx: Sender<DecodeCmd>,
    audio_tx: Option<std::sync::mpsc::SyncSender<AudioCmd>>,
    clipboard: Option<ClipboardHandle>,
    args: Args,
    window: Option<Arc<Window>>,
    surface: Option<Surface<Arc<Window>, Arc<Window>>>,
    surface_size: (u32, u32),
    window_size: (u32, u32),
    dest: Option<DestRect>,
    kind: String,
    remote_size: (u32, u32),
    size_applied: bool,
    cursor_hidden: bool,
    last_move_at: Instant,
    pending_resize: Option<(u32, u32, Instant)>,
    last_resize_sent: Option<(u32, u32, Instant)>,
    header_logged: bool,
    last_resize_window: Option<(u32, u32)>,
    test_resize: Option<(u32, u32)>,
    test_resize_done: bool,
    test_resize_at: Option<Instant>,
    clock_offset: Arc<AtomicU64>,
    display_ages: Vec<f64>,
    last_display_stats: Instant,
    exit_code: i32,
    xfer_token: String,
    http_base: Option<String>,
    transfer_ui: Arc<Mutex<TransferUi>>,
    transfer_cancel: Arc<AtomicBool>,
    pending_drops: Vec<PathBuf>,
    drop_deadline: Option<Instant>,
    modifiers: ModifiersState,
    test_drop_done: bool,
    test_download_done: bool,
    base_title: String,
    wl_dnd_stop: Option<Arc<AtomicBool>>,
    wl_dnd_join: Option<std::thread::JoinHandle<()>>,
    wl_cursor: Option<wl_cursor::WaylandCursor>,
}

impl App {
    fn send(&self, text: String) {
        let _ = self.outbox.send(text);
    }

    fn send_mouse_abs(&self, pos: PhysicalPosition<f64>) {
        let (ww, wh) = self.window_size;
        if ww == 0 || wh == 0 {
            return;
        }
        let (dx, dy, dw, dh) = match self.dest {
            Some(r) => (r.x, r.y, r.w, r.h),
            None => (0.0, 0.0, ww as f64, wh as f64),
        };
        if dw <= 0.0 || dh <= 0.0 {
            return;
        }
        let nx = ((pos.x - dx) / dw).clamp(0.0, 1.0);
        let ny = ((pos.y - dy) / dh).clamp(0.0, 1.0);
        self.send(
            json!({"t": "mouse", "kind": "move", "abs": [nx, ny]}).to_string(),
        );
    }

    fn schedule_virtual_resize(&mut self, size: PhysicalSize<u32>) {
        if self.kind != "virtual" || !self.header_logged {
            return;
        }
        if size.width == 0 || size.height == 0 {
            return;
        }
        let raw = (size.width, size.height);
        if self.last_resize_window == Some(raw) {
            return;
        }
        self.last_resize_window = Some(raw);
        let w = (size.width.clamp(320, 3840) / 2 * 2).max(320);
        let h = (size.height.clamp(180, 2160) / 2 * 2).max(180);
        if (w, h) == self.remote_size {
            self.pending_resize = None;
            return;
        }
        self.pending_resize = Some((w, h, Instant::now()));
    }

    fn transfer_context(&self) -> Option<TransferContext> {
        if self.xfer_token.is_empty() {
            return None;
        }
        let http_base = self.http_base.clone()?;
        Some(TransferContext {
            http_base,
            xfer: self.xfer_token.clone(),
            ui: self.transfer_ui.clone(),
            cancel: self.transfer_cancel.clone(),
            proxy: self.proxy.clone(),
            download_dir: self.args.download_dir.clone(),
        })
    }

    fn transfer_active(&self) -> bool {
        self.transfer_ui.lock().map(|u| u.active).unwrap_or(false)
    }

    fn start_upload(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        if self.transfer_active() {
            eprintln!("[XFER] transfert déjà en cours — dépôt ignoré");
            return;
        }
        let Some(ctx) = self.transfer_context() else {
            eprintln!("[XFER] session sans jeton de transfert");
            return;
        };
        transfer::spawn_upload(ctx, paths);
    }

    fn start_download_clipboard(&mut self) {
        if self.transfer_active() {
            eprintln!("[XFER] transfert déjà en cours");
            return;
        }
        let Some(ctx) = self.transfer_context() else {
            eprintln!("[XFER] session sans jeton de transfert");
            return;
        };
        transfer::spawn_download_clipboard(ctx);
    }

    fn start_download_text(&mut self, text: String) {
        if self.transfer_active() {
            return;
        }
        let Some(ctx) = self.transfer_context() else {
            return;
        };
        transfer::spawn_download_text(ctx, text);
    }

    fn draw(&mut self) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let (ww, wh) = self.window_size;
        if ww == 0 || wh == 0 {
            return;
        }
        if self.surface_size != (ww, wh) {
            if let Some(surface) = self.surface.as_mut() {
                if let (Some(nw), Some(nh)) = (NonZeroU32::new(ww), NonZeroU32::new(wh)) {
                    if surface.resize(nw, nh).is_ok() {
                        self.surface_size = (ww, wh);
                    }
                }
            }
        }
        let Some(surface) = self.surface.as_mut() else {
            return;
        };
        let frame = self
            .sink
            .take_pending()
            .or_else(|| self.sink.current());
        let Ok(mut buffer) = surface.buffer_mut() else {
            return;
        };
        let mut first_frame = false;
        if let Some(frame) = frame {
            if frame.sent_ms > 0.0 {
                let off = f64::from_bits(self.clock_offset.load(Ordering::SeqCst));
                let age = (now_ms() - frame.sent_ms + off).max(0.0);
                self.display_ages.push(age);
            }
            let rect = render::blit(&frame, &mut buffer, ww as usize, wh as usize);
            self.dest = Some(rect);
            if self.args.stats
                && self.last_display_stats.elapsed() >= Duration::from_secs(2)
                && !self.display_ages.is_empty()
            {
                let mut ages = self.display_ages.clone();
                ages.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let med = ages[ages.len() / 2];
                let p95 = ages[(ages.len() * 95 / 100).min(ages.len() - 1)];
                eprintln!(
                    "[CLIENT] âge image affichée : méd {:.1} ms, p95 {:.1} ms, max {:.1} ms ({} images)",
                    med,
                    p95,
                    *ages.last().unwrap_or(&0.0),
                    ages.len()
                );
                self.display_ages.clear();
                self.last_display_stats = Instant::now();
            }
            if !self.header_logged {
                self.header_logged = true;
                first_frame = true;
                eprintln!(
                    "[CLIENT] flux {}×{} décodé (fenêtre {}×{})",
                    frame.width, frame.height, ww, wh
                );
            }
            if !self.args.local_cursor && !self.cursor_hidden {
                window.set_cursor_visible(false);
                self.cursor_hidden = true;
            }
        } else {
            render::fill(&mut buffer, 0x0014_181c);
            self.dest = None;
        }
        if let Ok(ui) = self.transfer_ui.lock() {
            if ui.active {
                render::progress_bar(&mut buffer, ww as usize, wh as usize, ui.fraction());
            }
        }
        let _ = buffer.present();
        if first_frame {
            // Session virtuelle : aligne la sortie distante sur la zone
            // cliente réelle (la décoration serveur KWin réduit la hauteur
            // demandée) pour un rendu 1:1 sans bandes noires.
            self.schedule_virtual_resize(PhysicalSize::new(ww, wh));
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        // Fenêtre créée masquée puis dimensionnée et affichée sur `hello` :
        // la taille exacte du bureau distant est connue avant le premier map
        // (pas de recadrage par le compositeur sur un petit écran local).
        // app_id Wayland / WM_CLASS X11 = `gremote-client` : nom stable
        // requis par la règle KWin de désactivation VRR (`kwinrulesrc`).
        let attrs = Window::default_attributes()
            .with_name("gremote-client", "gremote-client")
            .with_title(self.args.title.clone())
            .with_inner_size(PhysicalSize::new(self.args.width, self.args.height))
            .with_min_inner_size(PhysicalSize::new(320, 180))
            .with_visible(false);
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                eprintln!("[CLIENT] création fenêtre impossible : {}", e);
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        self.window_size = (size.width, size.height);
        if self.args.fullscreen {
            window.set_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
        }
        match Context::new(window.clone())
            .and_then(|ctx| Surface::new(&ctx, window.clone()))
        {
            Ok(surface) => self.surface = Some(surface),
            Err(e) => {
                eprintln!("[CLIENT] surface logicielle indisponible : {}", e);
                event_loop.exit();
                return;
            }
        }
        window.focus_window();
        window.request_redraw();
        // Wayland : winit 0.30 n'émet pas DroppedFile ; on greffe un
        // wl_data_device sur la connexion/la surface de winit pour le dépôt
        // natif de fichiers. X11 garde les événements DroppedFile de winit.
        #[cfg(target_os = "linux")]
        if self.wl_dnd_stop.is_none() {
            use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
            if let Ok(handle) = window.display_handle() {
                if let RawDisplayHandle::Wayland(wl) = handle.as_raw() {
                    let stop = Arc::new(AtomicBool::new(false));
                    let ptr = wl.display.as_ptr();
                    self.wl_dnd_join = wl_dnd::spawn(ptr, self.proxy.clone(), stop.clone());
                    self.wl_dnd_stop = Some(stop);
                    if self.args.local_cursor && self.wl_cursor.is_none() {
                        self.wl_cursor = wl_cursor::WaylandCursor::spawn(ptr);
                    }
                }
            }
        }
        self.window = Some(window);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Frame => {
                if let Some(window) = self.window.as_ref() {
                    window.request_redraw();
                }
            }
            UserEvent::Hello {
                kind,
                width,
                height,
                audio,
                clipboard,
                xfer,
            } => {
                self.xfer_token = xfer;
                self.http_base = transfer::http_base_from_ws(&self.args.url);
                self.kind = kind.clone();
                if width > 0 && height > 0 {
                    self.remote_size = (width, height);
                }
                if !self.size_applied {
                    self.size_applied = true;
                    // Taille demandée par gremote (ratio du distant réduit
                    // pour tenir sur l'écran local) prioritaire ; sinon la
                    // taille annoncée par le serveur.
                    let (w, h) = if self.args.size_explicit {
                        (self.args.width, self.args.height)
                    } else if width > 0 && height > 0 {
                        (width, height)
                    } else {
                        (self.args.width, self.args.height)
                    };
                    if let Some(window) = self.window.as_ref() {
                        if window.inner_size().width != w || window.inner_size().height != h {
                            let _ = window.request_inner_size(PhysicalSize::new(w, h));
                        }
                        window.set_visible(true);
                        window.focus_window();
                    }
                }
                if let Some(h) = self.clipboard.as_ref() {
                    h.enabled
                        .store(!self.args.no_clipboard && clipboard, Ordering::SeqCst);
                }
                eprintln!(
                    "[CLIENT] session {} {}×{} (son serveur {}, presse-papiers {})",
                    kind, width, height, audio, clipboard
                );
            }
            UserEvent::VideoInit { width, height } => {
                if (width, height) != self.remote_size {
                    eprintln!("[CLIENT] résolution du flux → {}×{}", width, height);
                }
                self.remote_size = (width, height);
            }
            UserEvent::AudioInit => {}
            UserEvent::Clipboard(text) => {
                if let Some(h) = self.clipboard.as_ref() {
                    let _ = h.tx.send(ClipboardCmd::SetRemote(text));
                }
            }
            UserEvent::ResizeAck {
                width,
                height,
                applied,
            } => {
                if !applied {
                    eprintln!(
                        "[CLIENT] redimensionnement {}×{} refusé par le serveur",
                        width, height
                    );
                }
            }
            UserEvent::Kind {
                kind,
                width,
                height,
            } => {
                self.kind = kind;
                if width > 0 && height > 0 {
                    self.remote_size = (width, height);
                }
                let (ww, wh) = self.window_size;
                self.schedule_virtual_resize(PhysicalSize::new(ww, wh));
            }
            UserEvent::Cursor(shape) => {
                if !self.args.local_cursor {
                    return;
                }
                if let Some(wc) = self.wl_cursor.as_ref() {
                    wc.set_shape(shape);
                } else if let Some(window) = self.window.as_ref() {
                    if shape.hidden {
                        // Curseur distant invisible (KWin id=0) : retirer la
                        // forme précédente et masquer le pointeur local.
                        window.set_cursor_visible(false);
                        return;
                    }
                    window.set_cursor_visible(true);
                    let w = shape.width.min(u16::MAX as u32) as u16;
                    let h = shape.height.min(u16::MAX as u32) as u16;
                    if w == 0 || h == 0 {
                        return;
                    }
                    let hotx = shape.hotx.clamp(0, w as i32 - 1) as u16;
                    let hoty = shape.hoty.clamp(0, h as i32 - 1) as u16;
                    if let Ok(source) =
                        CustomCursor::from_rgba(shape.rgba, w, h, hotx, hoty)
                    {
                        let cursor = event_loop.create_custom_cursor(source);
                        window.set_cursor(cursor);
                    }
                }
            }
            UserEvent::FilesDropped(paths) => {
                self.start_upload(paths);
            }
            UserEvent::Transfer => {
                if let Some(window) = self.window.as_ref() {
                    let title = match self.transfer_ui.lock() {
                        Ok(ui) if ui.active => format!(
                            "{} — {} {} % (Échap : annuler)",
                            self.base_title,
                            ui.label,
                            ui.percent()
                        ),
                        _ => self.base_title.clone(),
                    };
                    window.set_title(&title);
                    window.request_redraw();
                }
            }
            UserEvent::Closed(reason) => {
                if reason != "durée de test écoulée" {
                    self.exit_code = 1;
                }
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if std::env::var("GREMOTE_CLIENT_DEBUG").ok().as_deref() == Some("1") {
                    eprintln!("[CLIENT] resize {}×{}", size.width, size.height);
                }
                self.window_size = (size.width, size.height);
                self.schedule_virtual_resize(size);
                if let Some(window) = self.window.as_ref() {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::DroppedFile(path) => {
                self.pending_drops.push(path);
                self.drop_deadline = Some(Instant::now() + Duration::from_millis(150));
            }
            WindowEvent::HoveredFile(_) => {}
            WindowEvent::HoveredFileCancelled => {
                if !self.pending_drops.is_empty() {
                    self.drop_deadline = Some(Instant::now());
                }
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods.state();
            }
            WindowEvent::Focused(focused) => {
                if std::env::var("GREMOTE_CLIENT_DEBUG").ok().as_deref() == Some("1") {
                    eprintln!("[CLIENT] focus {}", focused);
                }
                if !focused {
                    self.send("{\"t\":\"input_reset\"}".to_string());
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if self.last_move_at.elapsed() >= Duration::from_micros(500) {
                    self.last_move_at = Instant::now();
                    self.send_mouse_abs(position);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if std::env::var("GREMOTE_CLIENT_DEBUG").ok().as_deref() == Some("1") {
                    eprintln!("[CLIENT] souris {:?} {:?}", button, state);
                }
                let btn: i64 = match button {
                    MouseButton::Left => 0,
                    MouseButton::Middle => 1,
                    MouseButton::Right => 2,
                    MouseButton::Back => 3,
                    MouseButton::Forward => 4,
                    MouseButton::Other(n) => 5 + n as i64,
                };
                let down = state == ElementState::Pressed;
                self.send(
                    json!({"t": "mouse", "kind": "button", "button": btn, "down": down})
                        .to_string(),
                );
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x as f64, -(y as f64)),
                    MouseScrollDelta::PixelDelta(p) => (p.x / 40.0, p.y / 40.0),
                };
                self.send(
                    json!({"t": "mouse", "kind": "wheel", "dx": dx, "dy": dy}).to_string(),
                );
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.repeat {
                    return;
                }
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                let down = event.state == ElementState::Pressed;
                // F11 : plein écran local, jamais envoyé au poste distant.
                if code == KeyCode::F11 {
                    if down {
                        if let Some(window) = self.window.as_ref() {
                            if window.fullscreen().is_some() {
                                window.set_fullscreen(None);
                            } else {
                                window.set_fullscreen(Some(
                                    winit::window::Fullscreen::Borderless(None),
                                ));
                            }
                        }
                    }
                    return;
                }
                // Échap : annule le transfert en cours sans l'envoyer au distant.
                if down && code == KeyCode::Escape {
                    let active = self
                        .transfer_ui
                        .lock()
                        .map(|u| u.active)
                        .unwrap_or(false);
                    if active {
                        self.transfer_cancel.store(true, Ordering::SeqCst);
                        eprintln!("[XFER] annulation demandée (Échap)");
                        return;
                    }
                }
                // Ctrl+Maj+D : télécharge le fichier/chemin copié dans le
                // presse-papiers distant (raccourci local, non transféré).
                if down
                    && code == KeyCode::KeyD
                    && self.modifiers.control_key()
                    && self.modifiers.shift_key()
                {
                    self.start_download_clipboard();
                    return;
                }
                let Some(dom) = dom_code(code) else {
                    return;
                };
                if std::env::var("GREMOTE_CLIENT_DEBUG").ok().as_deref() == Some("1") {
                    eprintln!("[CLIENT] touche {} {}", dom, down);
                }
                self.send(
                    json!({"t": "key", "code": dom, "down": down}).to_string(),
                );
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let mut next_deadline: Option<Instant> = None;
        if !self.test_drop_done && !self.xfer_token.is_empty() && self.http_base.is_some() {
            if let Ok(raw) = std::env::var("GREMOTE_CLIENT_TEST_DROP") {
                if !raw.is_empty() {
                    self.test_drop_done = true;
                    let paths: Vec<PathBuf> = raw.split(':').map(PathBuf::from).collect();
                    self.start_upload(paths);
                }
            }
        }
        if !self.test_download_done
            && !self.xfer_token.is_empty()
            && self.http_base.is_some()
        {
            if let Ok(raw) = std::env::var("GREMOTE_CLIENT_TEST_DOWNLOAD") {
                if !raw.is_empty() {
                    self.test_download_done = true;
                    self.start_download_text(raw);
                }
            }
        }
        if let Some(due) = self.drop_deadline {
            if Instant::now() >= due {
                self.drop_deadline = None;
                let drops = std::mem::take(&mut self.pending_drops);
                self.start_upload(drops);
            } else {
                next_deadline = Some(match next_deadline {
                    Some(d) if d < due => d,
                    _ => due,
                });
            }
        }
        if let Some((w, h)) = self.test_resize {
            if !self.test_resize_done && self.header_logged {
                let at = *self
                    .test_resize_at
                    .get_or_insert_with(|| Instant::now() + Duration::from_secs(3));
                if Instant::now() >= at {
                    self.test_resize_done = true;
                    if let Some(window) = self.window.as_ref() {
                        eprintln!("[CLIENT] (banc) redimensionnement demandé {}×{}", w, h);
                        let _ = window.request_inner_size(PhysicalSize::new(w, h));
                    }
                } else {
                    next_deadline = Some(match next_deadline {
                        Some(d) if d < at => d,
                        _ => at,
                    });
                }
            }
        }
        if let Some((w, h, at)) = self.pending_resize {
            let due = at + Duration::from_millis(250);
            if Instant::now() >= due {
                self.pending_resize = None;
                self.last_resize_sent = Some((w, h, Instant::now()));
                self.send(
                    json!({"t": "resize", "width": w, "height": h}).to_string(),
                );
            } else {
                next_deadline = Some(match next_deadline {
                    Some(d) if d < due => d,
                    _ => due,
                });
            }
        }
        match next_deadline {
            Some(d) => event_loop.set_control_flow(ControlFlow::WaitUntil(d)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.wl_cursor = None;
        if let Some(stop) = self.wl_dnd_stop.take() {
            stop.store(true, Ordering::SeqCst);
        }
        if let Some(join) = self.wl_dnd_join.take() {
            let _ = join.join();
        }
        self.transfer_cancel.store(true, Ordering::SeqCst);
        let _ = self.decoder_tx.send(DecodeCmd::Shutdown);
        if let Some(tx) = self.audio_tx.as_ref() {
            let _ = tx.try_send(AudioCmd::Shutdown);
        }
        self.clipboard = None;
    }
}

fn main() {
    let args = parse_args();
    // Wayland par défaut quand WAYLAND_DISPLAY est présent (bureau Gablue) ;
    // X11/XWayland seulement si winit n'a pas de Wayland (ou X11 seul).
    let event_loop = match EventLoop::<UserEvent>::with_user_event().build() {
        Ok(el) => el,
        Err(e) => {
            eprintln!("[CLIENT] boucle d'événements indisponible : {}", e);
            std::process::exit(1);
        }
    };
    let proxy = event_loop.create_proxy();
    let (outbox_tx, outbox_rx) = std::sync::mpsc::channel::<String>();
    let sink = Arc::new(FrameSink::new());
    let clock_offset = Arc::new(AtomicU64::new(0.0f64.to_bits()));
    let wake: Arc<dyn Fn() + Send + Sync> = {
        let proxy = proxy.clone();
        Arc::new(move || {
            let _ = proxy.send_event(UserEvent::Frame);
        })
    };
    let decoder_tx = spawn_decoder(sink.clone(), wake, outbox_tx.clone());
    let audio_tx = if args.no_audio {
        None
    } else {
        Some(spawn_audio())
    };
    let clipboard = if args.no_clipboard {
        None
    } else {
        let tx = outbox_tx.clone();
        Some(ClipboardHandle::spawn(
            true,
            Arc::new(move |text: String| {
                let _ = tx.send(json!({"t": "clipboard", "text": text}).to_string());
            }),
        ))
    };
    let net_cfg = NetConfig {
        url: args.url.clone(),
        audio_enabled: !args.no_audio,
        clipboard_enabled: !args.no_clipboard,
        exit_after: args.exit_after,
        stats: args.stats,
    };
    spawn_net(
        net_cfg,
        proxy.clone(),
        outbox_rx,
        decoder_tx.clone(),
        audio_tx.clone(),
        sink.clone(),
        clock_offset.clone(),
    );
    let base_title = args.title.clone();
    let mut app = App {
        proxy,
        outbox: outbox_tx,
        sink,
        decoder_tx,
        audio_tx,
        clipboard,
        window: None,
        surface: None,
        surface_size: (0, 0),
        window_size: (args.width, args.height),
        dest: None,
        kind: "physical".to_string(),
        remote_size: (args.width, args.height),
        size_applied: false,
        cursor_hidden: false,
        last_move_at: Instant::now() - Duration::from_secs(1),
        pending_resize: None,
        last_resize_sent: None,
        header_logged: false,
        last_resize_window: None,
        test_resize: parse_test_resize(),
        test_resize_done: false,
        test_resize_at: None,
        clock_offset: clock_offset.clone(),
        display_ages: Vec::new(),
        last_display_stats: Instant::now(),
        exit_code: 0,
        xfer_token: String::new(),
        http_base: None,
        transfer_ui: Arc::new(Mutex::new(TransferUi::default())),
        transfer_cancel: Arc::new(AtomicBool::new(false)),
        pending_drops: Vec::new(),
        drop_deadline: None,
        modifiers: ModifiersState::empty(),
        test_drop_done: false,
        test_download_done: false,
        base_title,
        wl_dnd_stop: None,
        wl_dnd_join: None,
        wl_cursor: None,
        args,
    };
    event_loop.set_control_flow(ControlFlow::Wait);
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("[CLIENT] boucle graphique : {}", e);
        std::process::exit(1);
    }
    // Arrêt propre du décodeur et du lecteur audio.
    let _ = app.decoder_tx.send(DecodeCmd::Shutdown);
    if let Some(tx) = app.audio_tx.as_ref() {
        let _ = tx.try_send(AudioCmd::Shutdown);
    }
    app.clipboard = None;
    if app.exit_code != 0 {
        std::process::exit(app.exit_code);
    }
}
