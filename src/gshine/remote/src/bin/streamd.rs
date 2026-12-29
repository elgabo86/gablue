//! gremote-streamd — serveur de streaming du bureau distant Gablue.
//!
//! Capture la sortie KWin (screencast PipeWire, sans dialogue de permission),
//! l'encode en H.264 VAAPI (helper GStreamer du cœur Gshine) et le son en Opus,
//! sert le tout sur un WebSocket binaire authentifié par jeton éphémère, lié
//! uniquement à 127.0.0.1 (le client passe par `ssh -L`). L'entrée clavier et
//! souris arrive par le même WebSocket et est injectée par `fake_input` ;
//! le presse-papiers texte est synchronisé dans les deux sens (plafonné,
//! interruptible).

use std::collections::HashMap;
use std::io::Write;
use std::net::SocketAddr;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::{mpsc as tokio_mpsc, Notify};

use gshine_core::auth::{constant_eq, token_from_query};
use gshine_core::media::{CaptureSource, LiveSource, AUDIO_CHANNELS, AUDIO_RATE};
use gshine_core::stream::{
    audio_session_task, stale_audio_packet, video_can_send, video_inflight_window,
    video_session_thread, OutMsg, SessionQuality, VideoBacklog, VideoCtl,
};
use gshine_core::util::{log, now_ms};
use gremote_stream::clipboard::{ClipboardCmd, ClipboardHandle, MAX_CLIP_BYTES};
use gremote_stream::keymap::evdev_for_code;
use gremote_stream::kwin::{
    InputEvent, KwinBridge, KwinCmd, KwinConfig, KwinEvent, KwinMode,
};
use gremote_stream::output;

const KEY_INT_MAX_FPS: u32 = 60;

struct Config {
    port: u16,
    token: String,
    kind: String,
    force_virtual: bool,
    width: u32,
    height: u32,
    scale: f64,
    quality: u32,
    audio: bool,
    clipboard: bool,
    keep_alive: bool,
}

struct ServerState {
    config: Config,
    live: Arc<LiveSource>,
    kwin: Mutex<Option<KwinBridge>>,
    current_source: Mutex<Option<Arc<CaptureSource>>>,
    audio_sink: String,
    audio_enabled: bool,
    bitrate: u32,
    output_name: Mutex<String>,
    is_virtual: AtomicBool,
    capture_size: Mutex<(u32, u32)>,
    clipboard_tx: std::sync::mpsc::Sender<ClipboardCmd>,
    clipboard_enabled: Arc<AtomicBool>,
    clipboard_broadcast: tokio::sync::broadcast::Sender<String>,
    /// Bascule physique → virtuel (écran disparu) : notifiée au client pour
    /// qu'il reprenne le redimensionnement de la sortie virtuelle.
    kind_broadcast: tokio::sync::broadcast::Sender<String>,
    ever_connected: AtomicBool,
    shutdown: Notify,
    next_source_id: AtomicU64,
}

impl ServerState {
    fn kwin_send(&self, cmd: KwinCmd) {
        if let Some(bridge) = self.kwin.lock().unwrap().as_ref() {
            bridge.send(cmd);
        }
    }
}

fn die(msg: &str) -> ! {
    eprintln!("gremote-streamd : {}", msg);
    std::process::exit(1);
}

fn parse_args() -> Config {
    let mut port: u16 = 0;
    let mut token = String::new();
    let mut kind = "physical".to_string();
    let mut force_virtual = false;
    let mut width: u32 = 1920;
    let mut height: u32 = 1080;
    let mut scale: f64 = 1.0;
    let mut quality: u32 = 75;
    let mut audio = true;
    let mut clipboard = true;
    let mut keep_alive = false;
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    let val = |i: &mut usize, name: &str| -> String {
        *i += 1;
        argv.get(*i).cloned().unwrap_or_else(|| die(&format!("{} attend une valeur", name)))
    };
    while i < argv.len() {
        match argv[i].as_str() {
            "--port" => port = val(&mut i, "--port").parse().unwrap_or_else(|_| die("port invalide")),
            "--token-stdin" => {
                let mut line = String::new();
                let _ = std::io::stdin().read_line(&mut line);
                token = line.trim().to_string();
            }
            "--kind" => kind = val(&mut i, "--kind"),
            "--force-virtual" => force_virtual = true,
            "--width" => width = val(&mut i, "--width").parse().unwrap_or(1920),
            "--height" => height = val(&mut i, "--height").parse().unwrap_or(1080),
            "--scale" => scale = val(&mut i, "--scale").parse().unwrap_or(1.0),
            "--quality" => quality = val(&mut i, "--quality").parse().unwrap_or(75),
            "--no-audio" => audio = false,
            "--no-clipboard" => clipboard = false,
            "--keep-alive" => keep_alive = true,
            "-h" | "--help" => {
                println!("gremote-streamd --port N --token-stdin --kind virtual|physical [--force-virtual]");
                println!("  [--width W] [--height H] [--scale S] [--quality 0-100] [--no-audio] [--no-clipboard] [--keep-alive]");
                std::process::exit(0);
            }
            other => die(&format!("option inconnue : {}", other)),
        }
        i += 1;
    }
    if token.is_empty() {
        die("jeton absent (stdin)");
    }
    if kind != "virtual" && kind != "physical" {
        die("--kind attend virtual ou physical");
    }
    Config {
        port,
        token,
        kind,
        force_virtual,
        width: width.max(16),
        height: height.max(16),
        scale,
        quality: quality.clamp(1, 100),
        audio,
        clipboard,
        keep_alive,
    }
}

fn quality_bitrate(percent: u32) -> u32 {
    (percent as u64 * 16_000_000 / 100).clamp(1_500_000, 16_000_000) as u32
}

fn default_sink() -> String {
    if let Ok(out) = Command::new("pactl").arg("get-default-sink").output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() && !s.starts_with("gremote-") {
                return s;
            }
        }
    }
    if let Ok(out) = Command::new("pactl")
        .args(["list", "short", "sinks"])
        .output()
    {
        if out.status.success() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() >= 2 && !cols[1].starts_with("gremote-") {
                    return cols[1].to_string();
                }
            }
        }
    }
    String::new()
}

fn start_capture(
    state_live: &Arc<LiveSource>,
    id: u64,
    node_id: u32,
    serial: &str,
    sink: &str,
    audio_enabled: bool,
) -> Result<Arc<CaptureSource>, String> {
    let node = serial
        .parse::<i32>()
        .ok()
        .filter(|n| *n > 0)
        .unwrap_or(node_id as i32);
    // Largeur/hauteur max : le vrai format vient de la SPS/scale à chaud ;
    // `CaptureSource::start` ne s'en sert que pour ses journaux et l'encodeur
    // reçoit out_w/out_h par `SessionQuality::stream_cap` (1:1).
    let source = CaptureSource::start(id, node, sink, 7680, 4320, KEY_INT_MAX_FPS, audio_enabled, false)?;
    state_live.attach(source.clone());
    Ok(source)
}

fn spawn_kwin_events_thread(
    state: Arc<ServerState>,
    ev_rx: mpsc::Receiver<KwinEvent>,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("gremote-kwin-events".to_string())
        .spawn(move || {
            while let Ok(event) = ev_rx.recv() {
                match event {
                    KwinEvent::SourceReady {
                        node_id,
                        serial,
                        output_name,
                        virtual_output,
                    } => {
                        *state.output_name.lock().unwrap() = output_name.clone();
                        state.is_virtual.store(virtual_output, Ordering::SeqCst);
                        let id = state.next_source_id.fetch_add(1, Ordering::SeqCst);
                        let audio = state.audio_enabled;
                        let sink = state.audio_sink.clone();
                        match start_capture(&state.live, id, node_id, &serial, &sink, audio) {
                            Ok(source) => {
                                let old = state.current_source.lock().unwrap().replace(source);
                                if let Some(old) = old {
                                    old.stop();
                                }
                                log(
                                    "KWIN",
                                    &format!(
                                        "source prête : nœud {} (serial {}) sur {} ({})",
                                        node_id,
                                        serial,
                                        output_name,
                                        if virtual_output { "virtuelle" } else { "physique" }
                                    ),
                                );
                            }
                            Err(e) => log("KWIN", &format!("capture impossible : {}", e)),
                        }
                    }
                    KwinEvent::SourceClosed { reason } => {
                        log("KWIN", &format!("flux fermé : {}", reason));
                        let virtual_now = state.is_virtual.load(Ordering::SeqCst);
                        if !virtual_now && !state.config.force_virtual {
                            // Écran physique disparu : bascule sur une sortie
                            // virtuelle à la taille courante, comme l'ancien
                            // gremote/KRdp --virtual-monitor.
                            let (w, h) = *state.capture_size.lock().unwrap();
                            log(
                                "KWIN",
                                &format!(
                                    "écran physique disparu — bascule sur une sortie virtuelle {}x{}",
                                    w, h
                                ),
                            );
                            state.is_virtual.store(true, Ordering::SeqCst);
                            state.kwin_send(KwinCmd::CreateVirtual {
                                width: w,
                                height: h,
                                name: "gremote".to_string(),
                            });
                            let _ = state.kind_broadcast.send(
                                json!({"t": "kind", "kind": "virtual", "width": w, "height": h})
                                    .to_string(),
                            );
                        }
                    }
                    KwinEvent::Error { message } => {
                        log("KWIN", &format!("erreur : {}", message));
                    }
                }
            }
        })
        .ok()
        .unwrap_or_else(|| std::thread::spawn(|| {}))
}

fn ws_response(status: StatusCode, body: &str) -> Response {
    (status, body.to_string()).into_response()
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<ServerState>>,
    Query(query): Query<HashMap<String, String>>,
    headers: axum::http::HeaderMap,
) -> Response {
    let raw_query = query
        .iter()
        .map(|(k, v)| format!("{}={}", k, v))
        .collect::<Vec<_>>()
        .join("&");
    let auth_header = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    let cookie = headers
        .get(axum::http::header::COOKIE)
        .and_then(|v| v.to_str().ok());
    let token = token_from_query(Some(&raw_query), auth_header, cookie)
        .or_else(|| query.get("token").cloned());
    let ok = token
        .as_deref()
        .map(|t| constant_eq(t.as_bytes(), state.config.token.as_bytes()))
        .unwrap_or(false);
    if !ok {
        return ws_response(StatusCode::UNAUTHORIZED, "jeton invalide");
    }
    ws.on_upgrade(move |socket| handle_ws(socket, state))
}

async fn handle_ws(socket: WebSocket, state: Arc<ServerState>) {
    let (mut sink, mut stream) = socket.split();
    let (out_tx, mut out_rx) = tokio_mpsc::unbounded_channel::<OutMsg>();
    let video_backlog = Arc::new(Mutex::new(VideoBacklog::new()));
    let video_notify = Arc::new(Notify::new());
    let (w, h) = *state.capture_size.lock().unwrap();
    let quality = Arc::new(Mutex::new(SessionQuality {
        mode: "manual".to_string(),
        effective: "manual".to_string(),
        bitrate: state.bitrate,
        scale: 1.0,
        stream_cap: Some(format!("{}x{}", w, h)),
        stream_fps: Some(KEY_INT_MAX_FPS),
        // Flux KWin : changement de taille par recréation du pipeline.
        restart_on_scale: true,
        // Défaut 60 i/s max, y compris sur un écran 120/144 Hz.
        fps_cap: Some(KEY_INT_MAX_FPS),
    }));
    let ctl = Arc::new(VideoCtl::new(&quality.lock().unwrap()));
    ctl.bitrate.store(state.bitrate, Ordering::SeqCst);
    ctl.scale_bits.store(1.0f64.to_bits(), Ordering::SeqCst);
    state.ever_connected.store(true, Ordering::SeqCst);

    let clip_rx = state.clipboard_broadcast.subscribe();
    let kind_rx = state.kind_broadcast.subscribe();
    let welcome = json!({
        "t": "hello",
        "kind": if state.is_virtual.load(Ordering::SeqCst) { "virtual" } else { "physical" },
        "width": w,
        "height": h,
        "audio": state.audio_enabled,
        "clipboard": state.config.clipboard,
    });
    let _ = out_tx.send(OutMsg::Text(welcome.to_string()));
    if state.audio_enabled {
        let audio_init = json!({
            "t": "audio_init",
            "codec": "opus",
            "sampleRate": AUDIO_RATE,
            "channels": AUDIO_CHANNELS,
            "frameMs": 10,
        });
        let _ = out_tx.send(OutMsg::Text(audio_init.to_string()));
    }

    // Écrivain WebSocket : vidéo prioritaire sous fenêtre en vol, audio/texte
    // prioritaires, file vidéo bornée (cœur Gshine).
    let writer_backlog = video_backlog.clone();
    let writer_notify = video_notify.clone();
    let writer_ctl = ctl.clone();
    let writer = tokio::spawn(async move {
        loop {
            let mut stop = false;
            while let Ok(msg) = out_rx.try_recv() {
                match msg {
                    OutMsg::Text(s) => {
                        if sink.send(Message::Text(s.into())).await.is_err() {
                            stop = true;
                            break;
                        }
                    }
                    OutMsg::Binary(b) => {
                        if stale_audio_packet(&b, now_ms()) {
                            continue;
                        }
                        if sink.send(Message::Binary(b.into())).await.is_err() {
                            stop = true;
                            break;
                        }
                    }
                    OutMsg::Close => {
                        let _ = sink.send(Message::Close(None)).await;
                        stop = true;
                        break;
                    }
                }
            }
            if stop {
                break;
            }
            let rtt = writer_ctl.client_rtt_ms.load(Ordering::SeqCst);
            let window = video_inflight_window(
                writer_ctl.bitrate.load(Ordering::SeqCst),
                if rtt > 0 { Some(rtt) } else { None },
            );
            let inflight = writer_ctl.inflight_video_bytes();
            let ack_seen = writer_ctl.ack_seen.load(Ordering::SeqCst);
            if video_can_send(ack_seen, inflight, window) {
                let next = writer_backlog.lock().unwrap().items.pop_front();
                if let Some(item) = next {
                    writer_ctl
                        .video_bytes_sent
                        .fetch_add(item.packet.len() as u64, Ordering::SeqCst);
                    if let Some(init) = item.init {
                        if sink.send(Message::Text(init.into())).await.is_err() {
                            break;
                        }
                    }
                    if sink
                        .send(Message::Binary(item.packet.into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                    continue;
                }
            }
            tokio::select! {
                msg = out_rx.recv() => {
                    match msg {
                        Some(OutMsg::Text(s)) => {
                            if sink.send(Message::Text(s.into())).await.is_err() { break; }
                        }
                        Some(OutMsg::Binary(b)) => {
                            if stale_audio_packet(&b, now_ms()) { continue; }
                            if sink.send(Message::Binary(b.into())).await.is_err() { break; }
                        }
                        Some(OutMsg::Close) | None => {
                            let _ = sink.send(Message::Close(None)).await;
                            break;
                        }
                    }
                }
                _ = writer_notify.notified() => {}
            }
        }
    });

    // Encodeur vidéo par spectateur (cœur partagé) et audio Opus.
    {
        let live = state.live.clone();
        let backlog = video_backlog.clone();
        let notify = video_notify.clone();
        let ctl_v = ctl.clone();
        let q_v = quality.clone();
        std::thread::spawn(move || {
            video_session_thread(live, backlog, notify, ctl_v, q_v);
        });
    }
    let audio_handle = if state.audio_enabled {
        let live = state.live.clone();
        let out_a = out_tx.clone();
        let ctl_a = ctl.clone();
        Some(tokio::spawn(async move {
            audio_session_task(live, out_a, ctl_a).await;
        }))
    } else {
        None
    };

    let mut clip_rx = clip_rx;
    let mut kind_rx = kind_rx;
    loop {
        tokio::select! {
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        handle_ws_text(&state, &ctl, &quality, &out_tx, &video_notify, text.as_str());
                    }
                    Some(Ok(Message::Binary(_))) => {}
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
            clip = clip_rx.recv() => {
                if let Ok(text) = clip {
                    if state.config.clipboard && state.clipboard_enabled.load(Ordering::SeqCst) {
                        let _ = out_tx.send(OutMsg::Text(json!({"t": "clipboard", "text": text}).to_string()));
                    }
                }
            }
            kind = kind_rx.recv() => {
                if let Ok(text) = kind {
                    let _ = out_tx.send(OutMsg::Text(text));
                }
            }
        }
    }

    ctl.closed.store(true, Ordering::SeqCst);
    if let Some(handle) = audio_handle {
        handle.abort();
    }
    let _ = out_tx.send(OutMsg::Close);
    let _ = tokio::time::timeout(Duration::from_secs(1), writer).await;
    log("WS", "client déconnecté");
    if !state.config.keep_alive {
        state.shutdown.notify_one();
    }
}

fn handle_ws_text(
    state: &Arc<ServerState>,
    ctl: &Arc<VideoCtl>,
    quality: &Arc<Mutex<SessionQuality>>,
    out_tx: &tokio_mpsc::UnboundedSender<OutMsg>,
    notify: &Arc<Notify>,
    raw: &str,
) {
    let Ok(msg) = serde_json::from_str::<Value>(raw) else {
        return;
    };
    let typ = msg
        .get("t")
        .and_then(|v| v.as_str())
        .or_else(|| msg.get("type").and_then(|v| v.as_str()))
        .unwrap_or("");
    match typ {
        "ws_ack" => {
            if let Some(v) = msg.get("v").and_then(|v| v.as_u64()) {
                ctl.ack_video_bytes(v);
                if let Some(rtt) = msg.get("rtt").and_then(|r| r.as_u64()) {
                    ctl.set_client_rtt_ms(rtt);
                }
                notify.notify_one();
            }
        }
        "ws_ping" => {
            if let Some(v) = msg.get("v").and_then(|v| v.as_u64()) {
                ctl.ack_video_bytes(v);
            }
            notify.notify_one();
            let t0 = msg.get("t0").cloned().unwrap_or(Value::Null);
            let _ = out_tx.send(OutMsg::Text(
                json!({"t": "ws_pong", "t0": t0, "ts": now_ms()}).to_string(),
            ));
        }
        "keyframe" | "ws_keyframe" => {
            ctl.force_key.store(true, Ordering::SeqCst);
            notify.notify_one();
        }
        "audio" => {
            let enabled = msg.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            ctl.audio_enabled.store(enabled, Ordering::SeqCst);
        }
        "resize" => {
            let w = msg.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let h = msg.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let w = w.clamp(320, 3840) / 2 * 2;
            let h = h.clamp(180, 2160) / 2 * 2;
            if state.is_virtual.load(Ordering::SeqCst) && w >= 320 && h >= 180 {
                let name = state.output_name.lock().unwrap().clone();
                let applied = match output::resize_virtual(&name, w, h) {
                    Ok(()) => true,
                    Err(e) => {
                        log("RESIZE", &format!("échec {}x{} sur {} : {}", w, h, name, e));
                        false
                    }
                };
                if applied {
                    *state.capture_size.lock().unwrap() = (w, h);
                    {
                        let mut q = quality.lock().unwrap();
                        q.stream_cap = Some(format!("{}x{}", w, h));
                    }
                    ctl.sync_quality(&quality.lock().unwrap());
                    state.kwin_send(KwinCmd::SetSize { width: w, height: h });
                    log("RESIZE", &format!("sortie {} → {}x{}", name, w, h));
                }
                let _ = out_tx.send(OutMsg::Text(
                    json!({"t": "resize_ack", "width": w, "height": h, "applied": applied})
                        .to_string(),
                ));
            } else {
                let _ = out_tx.send(OutMsg::Text(
                    json!({"t": "resize_ack", "width": w, "height": h, "applied": false})
                        .to_string(),
                ));
            }
        }
        "key" => {
            if let (Some(code), Some(down)) = (
                msg.get("code").and_then(|v| v.as_str()),
                msg.get("down").and_then(|v| v.as_bool()),
            ) {
                if let Some(evdev) = evdev_for_code(code) {
                    state.kwin_send(KwinCmd::Input(InputEvent::Key {
                        code: evdev,
                        down,
                    }));
                }
            }
        }
        "mouse" => {
            let kind = msg.get("kind").and_then(|v| v.as_str()).unwrap_or("move");
            match kind {
                "move" => {
                    if let Some(abs) = msg.get("abs").and_then(|v| v.as_array()) {
                        if abs.len() == 2 {
                            if let (Some(nx), Some(ny)) = (abs[0].as_f64(), abs[1].as_f64()) {
                                state.kwin_send(KwinCmd::Input(InputEvent::MouseAbs { nx, ny }));
                            }
                        }
                    } else if let Some(rel) = msg.get("rel").and_then(|v| v.as_array()) {
                        if rel.len() == 2 {
                            if let (Some(dx), Some(dy)) = (rel[0].as_f64(), rel[1].as_f64()) {
                                state.kwin_send(KwinCmd::Input(InputEvent::MouseRel { dx, dy }));
                            }
                        }
                    }
                }
                "button" => {
                    if let (Some(button), Some(down)) = (
                        msg.get("button").and_then(|v| v.as_i64()),
                        msg.get("down").and_then(|v| v.as_bool()),
                    ) {
                        let evdev = match button {
                            0 => 272, // BTN_LEFT
                            1 => 274, // BTN_MIDDLE
                            2 => 273, // BTN_RIGHT
                            3 => 275, // BTN_SIDE
                            4 => 276, // BTN_EXTRA
                            _ => 0,
                        };
                        if evdev != 0 {
                            state.kwin_send(KwinCmd::Input(InputEvent::MouseButton {
                                code: evdev,
                                down,
                            }));
                        }
                    }
                }
                "wheel" => {
                    let dx = msg.get("dx").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let dy = msg.get("dy").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    if dy != 0.0 {
                        state.kwin_send(KwinCmd::Input(InputEvent::Axis {
                            axis: 0,
                            value: dy * 10.0,
                        }));
                    }
                    if dx != 0.0 {
                        state.kwin_send(KwinCmd::Input(InputEvent::Axis {
                            axis: 1,
                            value: dx * 10.0,
                        }));
                    }
                }
                _ => {}
            }
        }
        "input_reset" => state.kwin_send(KwinCmd::Input(InputEvent::Reset)),
        "clipboard" => {
            if !state.config.clipboard || !state.clipboard_enabled.load(Ordering::SeqCst) {
                return;
            }
            if let Some(text) = msg.get("text").and_then(|v| v.as_str()) {
                if !text.is_empty() && text.len() <= MAX_CLIP_BYTES {
                    let _ = state
                        .clipboard_tx
                        .send(ClipboardCmd::SetRemote(text.to_string()));
                }
            }
        }
        "clipboard_enabled" => {
            let enabled = msg.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            state.clipboard_enabled.store(enabled, Ordering::SeqCst);
        }
        _ => {}
    }
}

#[tokio::main]
async fn main() {
    let config = parse_args();
    let effective_kind = if config.force_virtual {
        "virtual".to_string()
    } else {
        config.kind.clone()
    };
    let bitrate = quality_bitrate(config.quality);
    log(
        "APP",
        &format!(
            "gremote-streamd — bureau distant (session {}, {}x{}@{}x, qualité {} → {} kbit/s)",
            effective_kind, config.width, config.height, config.scale, config.quality, bitrate / 1000
        ),
    );

    let (ev_tx, ev_rx) = mpsc::channel::<KwinEvent>();
    let mode = if config.force_virtual {
        KwinMode::ForceVirtual
    } else if config.kind == "virtual" {
        KwinMode::Virtual
    } else {
        KwinMode::Physical
    };
    let kwin_cfg = KwinConfig {
        mode,
        width: config.width,
        height: config.height,
        scale: config.scale,
    };
    let bridge = match KwinBridge::spawn(kwin_cfg, ev_tx) {
        Ok(b) => b,
        Err(e) => die(&e),
    };
    let first_event = match ev_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(ev) => ev,
        Err(_) => die("KWin n'a pas fourni de flux screencast (délai dépassé)"),
    };
    let (node_id, serial, output_name, virtual_output) = match first_event {
        KwinEvent::SourceReady {
            node_id,
            serial,
            output_name,
            virtual_output,
        } => (node_id, serial, output_name, virtual_output),
        KwinEvent::Error { message } => die(&message),
        KwinEvent::SourceClosed { reason } => die(&format!("flux fermé d'emblée : {}", reason)),
    };
    log(
        "KWIN",
        &format!(
            "screencast prêt : nœud {} (serial {}) sur {} ({})",
            node_id,
            serial,
            output_name,
            if virtual_output { "virtuelle" } else { "physique" }
        ),
    );

    // Session virtuelle : applique d'emblée la taille annoncée (16:9) pour que
    // le bureau et le flux aient le format attendu, avant même le client.
    if virtual_output && !config.force_virtual {
        if let Err(e) = output::resize_virtual(&output_name, config.width, config.height) {
            log("RESIZE", &format!("taille initiale non appliquée : {}", e));
        }
    }

    let audio_enabled = if config.audio {
        let sink = default_sink();
        if sink.is_empty() {
            log("AUDIO", "aucun puits audio par défaut — son désactivé");
            false
        } else {
            log("AUDIO", &format!("capture du moniteur de {}", sink));
            true
        }
    } else {
        false
    };
    let audio_sink = if audio_enabled { default_sink() } else { String::new() };

    let live = Arc::new(LiveSource::new(audio_enabled));
    let source = match start_capture(&live, 0, node_id, &serial, &audio_sink, audio_enabled) {
        Ok(s) => s,
        Err(e) => die(&e),
    };

    let (clipboard_broadcast, _) = tokio::sync::broadcast::channel::<String>(16);
    let broadcast_tx = clipboard_broadcast.clone();
    let clipboard = if config.clipboard {
        Some(ClipboardHandle::spawn(
            true,
            Arc::new(move |text: String| {
                let _ = broadcast_tx.send(text);
            }),
        ))
    } else {
        None
    };
    let clipboard_enabled = clipboard
        .as_ref()
        .map(|c| c.enabled.clone())
        .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
    let clipboard_tx = clipboard
        .as_ref()
        .map(|c| c.tx.clone())
        .unwrap_or_else(|| mpsc::channel::<ClipboardCmd>().0);

    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", config.port)).await {
        Ok(l) => l,
        Err(e) => die(&format!("écoute 127.0.0.1:{} impossible : {}", config.port, e)),
    };
    let addr: SocketAddr = listener.local_addr().unwrap_or_else(|_| {
        SocketAddr::from(([127, 0, 0, 1], config.port))
    });
    let init_w = config.width;
    let init_h = config.height;
    let state = Arc::new(ServerState {
        config,
        live: live.clone(),
        kwin: Mutex::new(Some(bridge)),
        current_source: Mutex::new(Some(source)),
        audio_sink,
        audio_enabled,
        bitrate,
        output_name: Mutex::new(output_name),
        is_virtual: AtomicBool::new(virtual_output),
        capture_size: Mutex::new((init_w, init_h)),
        clipboard_tx,
        clipboard_enabled,
        clipboard_broadcast,
        kind_broadcast: {
            let (tx, _) = tokio::sync::broadcast::channel::<String>(16);
            tx
        },
        ever_connected: AtomicBool::new(false),
        shutdown: Notify::new(),
        next_source_id: AtomicU64::new(1),
    });
    let _ = spawn_kwin_events_thread(state.clone(), ev_rx);

    {
        let mut out = std::io::stdout();
        let _ = writeln!(
            out,
            "GREMOTE-STREAM-READY {} {} {}x{}",
            addr.port(), effective_kind, state.config.width, state.config.height
        );
        let _ = out.flush();
    }

    let app = Router::new()
        .route("/ws", get(ws_handler))
        .with_state(state.clone());
    let serve = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("signal SIGTERM");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {},
        _ = sigterm.recv() => {},
        _ = state.shutdown.notified() => {},
    }
    log("CLEANUP", "arrêt en cours…");
    live.shutdown();
    if let Some(src) = state.current_source.lock().unwrap().take() {
        src.stop();
    }
    if let Some(bridge) = state.kwin.lock().unwrap().take() {
        drop(bridge);
    }
    drop(clipboard);
    serve.abort();
    log("CLEANUP", "terminé");
}
