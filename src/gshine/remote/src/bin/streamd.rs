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
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc as tokio_mpsc, Notify};

use gshine_core::auth::{constant_eq, token_from_query};
use gshine_core::media::{CaptureSource, LiveSource, AUDIO_CHANNELS, AUDIO_RATE};
use gshine_core::stream::{
    audio_session_task, stale_audio_packet, video_can_send, video_inflight_window,
    video_session_thread, OutMsg, SessionQuality, VideoBacklog, VideoCtl,
};
use gshine_core::util::{log, now_epoch, now_ms, token_urlsafe};
use gremote_stream::clipboard::{ClipboardCmd, ClipboardHandle, MAX_CLIP_BYTES};
use gremote_stream::cursor::{CursorShape, CursorShared};
use gremote_stream::keymap::evdev_for_code;
use gremote_stream::kwin::{
    InputEvent, KwinBridge, KwinCmd, KwinConfig, KwinEvent, KwinMode,
};
use gremote_stream::output;
use gremote_stream::transfer::{
    check_limits, safe_join, sanitize_rel_path, server_deposit_dir, uri_list, MAX_FILE_BYTES,
    MAX_TOTAL_BYTES, MAX_URI_PATHS,
};

const KEY_INT_MAX_FPS: u32 = 60;
/// Durée de vie d'un lien d'assistance (secondes) et délai d'acceptation.
const ASSISTANCE_TTL_SECS: f64 = 45.0 * 60.0;
const CONSENT_TIMEOUT_SECS: f64 = 45.0;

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
    /// Mode assistance à la demande : consentement local avant toute capture,
    /// page web servie sur `/`, jeton de lien à usage unique (TK-17).
    assistance: bool,
    admin_token: String,
    bind: String,
    /// TLS auto-signé (liens directs LAN/Tailscale : WebCodecs exige un
    /// contexte sécurisé, HTTPS ou localhost).
    tls: bool,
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
    /// État du consentement en mode assistance (ignoré en mode classique).
    consent: Mutex<Consent>,
    ever_connected: AtomicBool,
    shutdown: Notify,
    next_source_id: AtomicU64,
    /// Jeton de transfert remis uniquement dans `hello` (après auth WS) ;
    /// protège `POST /api/files/*` et `GET /api/files/*` hors WebSocket.
    xfer_token: String,
    xfer_uploaded: AtomicU64,
    /// Forme du curseur distant (SPA_META_Cursor) : forme courante + fan-out WS.
    cursor: Arc<CursorShared>,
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
    let mut assistance = false;
    let mut tls = false;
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
            "--assistance" => assistance = true,
            "--tls" => tls = true,
            "-h" | "--help" => {
                println!("gremote-streamd --port N --token-stdin --kind virtual|physical [--force-virtual]");
                println!("  [--width W] [--height H] [--scale S] [--quality 0-100] [--no-audio] [--no-clipboard] [--keep-alive]");
                println!("  [--assistance]  (admin : GREMOTE_ASSISTANCE_ADMIN, bind : GREMOTE_ASSISTANCE_BIND)");
                println!("  [--tls]  (ou GREMOTE_ASSISTANCE_TLS=1 : HTTPS auto-signé)");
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
    let admin_token = if assistance {
        let token = std::env::var("GREMOTE_ASSISTANCE_ADMIN").unwrap_or_default();
        if token.len() < 16 {
            die("--assistance : GREMOTE_ASSISTANCE_ADMIN manquant ou trop court");
        }
        token
    } else {
        String::new()
    };
    let bind = if assistance {
        let value = std::env::var("GREMOTE_ASSISTANCE_BIND").unwrap_or_else(|_| "127.0.0.1".into());
        if value.parse::<std::net::IpAddr>().is_err() {
            die("GREMOTE_ASSISTANCE_BIND invalide");
        }
        value
    } else {
        "127.0.0.1".into()
    };
    if !tls && assistance {
        tls = std::env::var("GREMOTE_ASSISTANCE_TLS")
            .map(|v| matches!(v.trim().to_lowercase().as_str(), "1" | "true" | "yes" | "on"))
            .unwrap_or(false);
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
        assistance,
        admin_token,
        bind,
        tls,
    }
}

fn tls_cert_paths(bind: &str) -> (PathBuf, PathBuf) {
    let base = std::env::var("XDG_CACHE_HOME")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var("HOME").unwrap_or_default())
                .join(".cache")
        });
    let slug = bind.replace([':', '.'], "_");
    let cache = base.join("opencode").join("gshine");
    (
        cache.join(format!("assist-cert-{}.pem", slug)),
        cache.join(format!("assist-key-{}.pem", slug)),
    )
}

fn ensure_assist_tls_cert(bind: &str) -> Result<(PathBuf, PathBuf), String> {
    let (cert_path, key_path) = tls_cert_paths(bind);
    if cert_path.exists() && key_path.exists() {
        return Ok((cert_path, key_path));
    }
    if let Some(parent) = cert_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("création cache: {}", e))?;
    }
    let san = if bind == "127.0.0.1" {
        "subjectAltName=DNS:localhost,IP:127.0.0.1".to_string()
    } else {
        format!("subjectAltName=DNS:localhost,IP:127.0.0.1,IP:{}", bind)
    };
    let out = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-keyout",
            key_path.to_string_lossy().as_ref(),
            "-out",
            cert_path.to_string_lossy().as_ref(),
            "-days",
            "365",
            "-subj",
            "/CN=Gablue Assistance",
            "-addext",
            &san,
        ])
        .output()
        .map_err(|e| format!("génération certificat TLS impossible: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "génération certificat TLS impossible: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600));
    log("TLS", &format!("certificat auto-signé généré {}", cert_path.display()));
    Ok((cert_path, key_path))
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

/// Démarre la capture KWin/PipeWire réelle (screencast + encodeur). En mode
/// assistance, appelée uniquement après acceptation locale.
fn start_kwin_session(state: &Arc<ServerState>) -> Result<(), String> {
    let config = &state.config;
    let mode = if config.force_virtual {
        KwinMode::ForceVirtual
    } else if config.kind == "virtual" {
        KwinMode::Virtual
    } else {
        KwinMode::Physical
    };
    let (ev_tx, ev_rx) = mpsc::channel::<KwinEvent>();
    let kwin_cfg = KwinConfig {
        mode,
        width: config.width,
        height: config.height,
        scale: config.scale,
    };
    let bridge = KwinBridge::spawn(kwin_cfg, ev_tx)?;
    let first_event = ev_rx
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| "KWin n'a pas fourni de flux screencast (délai dépassé)".to_string())?;
    let (node_id, serial, output_name, virtual_output) = match first_event {
        KwinEvent::SourceReady {
            node_id,
            serial,
            output_name,
            virtual_output,
        } => (node_id, serial, output_name, virtual_output),
        KwinEvent::Error { message } => return Err(message),
        KwinEvent::SourceClosed { reason } => return Err(format!("flux fermé d'emblée : {}", reason)),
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
    if virtual_output && !config.force_virtual {
        if let Err(e) = output::resize_virtual(&output_name, config.width, config.height) {
            log("RESIZE", &format!("taille initiale non appliquée : {}", e));
        }
    }
    if state.audio_enabled {
        log("AUDIO", &format!("capture du moniteur de {}", state.audio_sink));
    }
    let source = start_capture(
        &state.live,
        0,
        node_id,
        &serial,
        &state.audio_sink,
        state.audio_enabled,
    )?;
    *state.kwin.lock().unwrap() = Some(bridge);
    *state.current_source.lock().unwrap() = Some(source);
    *state.output_name.lock().unwrap() = output_name;
    state.is_virtual.store(virtual_output, Ordering::SeqCst);
    *state.capture_size.lock().unwrap() = (config.width, config.height);
    state.cursor.reset();
    spawn_kwin_events_thread(state.clone(), ev_rx);
    Ok(())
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
                        state.cursor.reset();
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

/// État du consentement d'une session d'assistance. Aucune capture n'est
/// ouverte tant qu'il n'est pas `accepted` ; le lien est à usage unique.
#[derive(Clone)]
struct Consent {
    /// waiting | pending | accepted | refused | expired | invalid | ended
    phase: String,
    started_at: f64,
    expires_at: f64,
    pending_until: f64,
    grant: Option<String>,
    grant_valid: bool,
    link_consumed: bool,
    ws_active: bool,
    session_started: bool,
}

fn env_secs(name: &str, default: f64) -> f64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| *v >= 0.5 && *v <= 86400.0)
        .unwrap_or(default)
}

impl Consent {
    fn new(now: f64) -> Self {
        Self {
            phase: "waiting".into(),
            started_at: now,
            expires_at: now + env_secs("GREMOTE_ASSISTANCE_TTL_SECS", ASSISTANCE_TTL_SECS),
            pending_until: 0.0,
            grant: None,
            grant_valid: false,
            link_consumed: false,
            ws_active: false,
            session_started: false,
        }
    }

    fn tick(&mut self, now: f64) -> bool {
        if matches!(self.phase.as_str(), "refused" | "expired" | "invalid" | "ended") {
            return false;
        }
        if self.phase == "waiting" || self.phase == "pending" {
            if now >= self.expires_at {
                self.phase = "expired".into();
                return true;
            }
            if self.phase == "pending" && now >= self.pending_until {
                self.phase = "expired".into();
                return true;
            }
            return false;
        }
        if self.phase == "accepted" && now >= self.expires_at {
            self.phase = "ended".into();
            self.grant_valid = false;
            return true;
        }
        false
    }
}

fn snippet(token: &str) -> String {
    let tail: String = token.chars().rev().take(4).collect::<String>().chars().rev().collect();
    format!("…{}", tail)
}

fn admin_ok(state: &ServerState, headers: &HeaderMap) -> bool {
    headers
        .get("x-assist-admin")
        .and_then(|v| v.to_str().ok())
        .map(|v| constant_eq(v.as_bytes(), state.config.admin_token.as_bytes()))
        .unwrap_or(false)
}

fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "le poste aidé".to_string())
}

async fn assistance_index(State(state): State<Arc<ServerState>>) -> Response {
    if !state.config.assistance {
        return ws_response(StatusCode::NOT_FOUND, "introuvable");
    }
    let mut response = Html(include_str!("../../../web/assistance.html")).into_response();
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}

async fn assistance_request(
    State(state): State<Arc<ServerState>>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if !state.config.assistance {
        return ws_response(StatusCode::NOT_FOUND, "introuvable");
    }
    let token = query.get("token").cloned().unwrap_or_default();
    if !constant_eq(token.as_bytes(), state.config.token.as_bytes()) {
        return assistance_json(StatusCode::UNAUTHORIZED, json!({"state": "invalid"}));
    }
    let now = now_epoch();
    let mut consent = state.consent.lock().unwrap();
    consent.tick(now);
    match consent.phase.as_str() {
        "waiting" => {
            let timeout = env_secs("GREMOTE_ASSISTANCE_CONSENT_SECS", CONSENT_TIMEOUT_SECS);
            consent.phase = "pending".into();
            consent.pending_until = now + timeout;
            log(
                "ASSISTANCE",
                &format!(
                    "demande reçue, acceptation attendue {} s",
                    timeout.ceil() as u64
                ),
            );
            assistance_json(
                StatusCode::OK,
                json!({"state": "pending", "expires_in": timeout}),
            )
        }
        "pending" => assistance_json(
            StatusCode::OK,
            json!({"state": "pending", "expires_in": (consent.pending_until - now).max(0.0)}),
        ),
        "accepted" => assistance_json(StatusCode::GONE, json!({"state": "invalid"})),
        other => assistance_json(StatusCode::GONE, json!({"state": other})),
    }
}

async fn assistance_status(
    State(state): State<Arc<ServerState>>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if !state.config.assistance {
        return ws_response(StatusCode::NOT_FOUND, "introuvable");
    }
    let token = query.get("token").cloned().unwrap_or_default();
    if !constant_eq(token.as_bytes(), state.config.token.as_bytes()) {
        return assistance_json(StatusCode::UNAUTHORIZED, json!({"state": "invalid"}));
    }
    let now = now_epoch();
    let mut consent = state.consent.lock().unwrap();
    consent.tick(now);
    match consent.phase.as_str() {
        "waiting" | "pending" => assistance_json(
            StatusCode::OK,
            json!({
                "state": consent.phase,
                "expires_in": (consent.pending_until - now).max(0.0),
            }),
        ),
        "accepted" if !consent.link_consumed => {
            let grant = consent.grant.clone().unwrap_or_default();
            consent.link_consumed = true;
            assistance_json(StatusCode::OK, json!({"state": "accepted", "grant": grant}))
        }
        "accepted" => assistance_json(StatusCode::GONE, json!({"state": "invalid"})),
        other => assistance_json(StatusCode::GONE, json!({"state": other})),
    }
}

async fn assistance_local_status(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
) -> Response {
    if !state.config.assistance {
        return ws_response(StatusCode::NOT_FOUND, "introuvable");
    }
    if !admin_ok(&state, &headers) {
        return ws_response(StatusCode::UNAUTHORIZED, "refusé");
    }
    let now = now_epoch();
    let mut consent = state.consent.lock().unwrap();
    consent.tick(now);
    assistance_json(
        StatusCode::OK,
        json!({
            "state": consent.phase,
            "since": consent.started_at,
            "pending_until": consent.pending_until,
            "snippet": snippet(&state.config.token),
            "link_consumed": consent.link_consumed,
            "ws_active": consent.ws_active,
            "session_started": consent.session_started,
            "now": now,
        }),
    )
}

async fn assistance_decision(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if !state.config.assistance {
        return ws_response(StatusCode::NOT_FOUND, "introuvable");
    }
    if !admin_ok(&state, &headers) {
        return ws_response(StatusCode::UNAUTHORIZED, "refusé");
    }
    let action = query.get("action").cloned().unwrap_or_default();
    let now = now_epoch();
    {
        let mut consent = state.consent.lock().unwrap();
        consent.tick(now);
        if consent.phase != "pending" {
            return assistance_json(
                StatusCode::CONFLICT,
                json!({"state": consent.phase.clone()}),
            );
        }
        if action == "refuse" {
            consent.phase = "refused".into();
            log("ASSISTANCE", "demande refusée par le poste aidé");
            return assistance_json(StatusCode::OK, json!({"state": "refused"}));
        }
        if action != "accept" {
            return ws_response(StatusCode::BAD_REQUEST, "action inconnue");
        }
    }
    // Acceptation : la capture KWin/PipeWire ne démarre qu'ici (jamais avant).
    let started = {
        let state_clone = state.clone();
        tokio::task::spawn_blocking(move || start_kwin_session(&state_clone)).await
    };
    match started {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            let mut consent = state.consent.lock().unwrap();
            consent.phase = "refused".into();
            log("ASSISTANCE", &format!("capture impossible après acceptation : {}", e));
            return assistance_json(StatusCode::INTERNAL_SERVER_ERROR, json!({"state": "refused"}));
        }
        Err(_) => {
            let mut consent = state.consent.lock().unwrap();
            consent.phase = "refused".into();
            return assistance_json(StatusCode::INTERNAL_SERVER_ERROR, json!({"state": "refused"}));
        }
    }
    let mut consent = state.consent.lock().unwrap();
    if consent.phase != "pending" && consent.phase != "accepted" {
        // Le délai a pu expirer pendant le démarrage : ne pas laisser un flux
        // actif sans consentement valide.
        log("ASSISTANCE", "délai expiré pendant le démarrage — arrêt");
        state.shutdown.notify_one();
        return assistance_json(StatusCode::GONE, json!({"state": "expired"}));
    }
    let grant = token_urlsafe(24);
    consent.phase = "accepted".into();
    consent.grant = Some(grant);
    consent.grant_valid = true;
    consent.link_consumed = false;
    consent.session_started = true;
    if state.config.clipboard {
        state.clipboard_enabled.store(true, Ordering::SeqCst);
    }
    log("ASSISTANCE", "connexion acceptée sur le poste aidé");
    assistance_json(StatusCode::OK, json!({"state": "accepted"}))
}

fn assistance_json(status: StatusCode, body: Value) -> Response {
    let mut response = (status, body.to_string()).into_response();
    response.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("application/json; charset=utf-8"),
    );
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}

fn ws_response(status: StatusCode, body: &str) -> Response {
    (status, body.to_string()).into_response()
}

// ---------------------------------------------------------------------------
// Transfert de fichiers (TK-19) : canal HTTP séparé du WebSocket vidéo/entrée
// pour ne jamais geler le flux pendant un envoi ou un téléchargement.
// ---------------------------------------------------------------------------

fn xfer_authorized(state: &ServerState, headers: &HeaderMap) -> bool {
    headers
        .get("x-gremote-xfer")
        .and_then(|v| v.to_str().ok())
        .map(|v| constant_eq(v.as_bytes(), state.xfer_token.as_bytes()))
        .unwrap_or(false)
}

fn file_json(status: StatusCode, body: Value) -> Response {
    let mut response = (status, body.to_string()).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    response
}

fn xfer_query_path(query: &HashMap<String, String>) -> Result<String, Response> {
    let raw = query
        .get("path")
        .cloned()
        .unwrap_or_default();
    sanitize_rel_path(&raw).map_err(|e| file_json(StatusCode::BAD_REQUEST, json!({"error": e})))
}

/// Vérifie si un fichier existe déjà dans le dossier de dépôt (avant envoi).
async fn files_check(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if !xfer_authorized(&state, &headers) {
        return file_json(StatusCode::UNAUTHORIZED, json!({"error": "jeton de transfert invalide"}));
    }
    let rel = match xfer_query_path(&query) {
        Ok(v) => v,
        Err(resp) => return resp,
    };
    let (dir, label) = server_deposit_dir();
    let dest = match safe_join(&dir, &rel) {
        Ok(p) => p,
        Err(e) => return file_json(StatusCode::BAD_REQUEST, json!({"error": e})),
    };
    let exists = tokio::fs::symlink_metadata(&dest).await.is_ok();
    let symlink = tokio::fs::symlink_metadata(&dest)
        .await
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    file_json(
        StatusCode::OK,
        json!({
            "exists": exists,
            "symlink": symlink,
            "path": dest.to_string_lossy(),
            "label": label,
            "dir": dir.to_string_lossy(),
        }),
    )
}

struct PartGuard {
    path: std::path::PathBuf,
    armed: bool,
}

impl Drop for PartGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Reçoit un fichier en flux (corps brut) vers le dossier de dépôt ; jamais de
/// traversée de chemin, plafonds fichier/session, fichier temporaire nettoyé
/// si annulation/erreur, remplacement seulement sur `overwrite=1`.
async fn files_upload(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    body: Body,
) -> Response {
    if !xfer_authorized(&state, &headers) {
        return file_json(StatusCode::UNAUTHORIZED, json!({"error": "jeton de transfert invalide"}));
    }
    let rel = match xfer_query_path(&query) {
        Ok(v) => v,
        Err(resp) => return resp,
    };
    let overwrite = matches!(
        query.get("overwrite").map(|v| v.as_str()),
        Some("1") | Some("true") | Some("yes")
    );
    let (dir, label) = server_deposit_dir();
    if let Err(e) = tokio::fs::create_dir_all(&dir).await {
        return file_json(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": format!("dossier de dépôt impossible : {}", e)}),
        );
    }
    let dest = match safe_join(&dir, &rel) {
        Ok(p) => p,
        Err(e) => return file_json(StatusCode::BAD_REQUEST, json!({"error": e})),
    };
    if let Ok(meta) = tokio::fs::symlink_metadata(&dest).await {
        if meta.file_type().is_symlink() {
            return file_json(
                StatusCode::CONFLICT,
                json!({"error": "dst symlink refusé", "exists": true, "symlink": true}),
            );
        }
        if meta.file_type().is_dir() {
            return file_json(
                StatusCode::CONFLICT,
                json!({"error": "un dossier porte déjà ce nom", "exists": true}),
            );
        }
        if !overwrite {
            return file_json(
                StatusCode::CONFLICT,
                json!({"error": "le fichier existe déjà", "exists": true, "path": dest.to_string_lossy()}),
            );
        }
    }
    let parent = dest
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| dir.clone());
    if let Err(e) = tokio::fs::create_dir_all(&parent).await {
        return file_json(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": format!("dossier parent impossible : {}", e)}),
        );
    }
    let temp = parent.join(format!(".gremote-part-{}", token_urlsafe(8)));
    let mut guard = PartGuard {
        path: temp.clone(),
        armed: true,
    };
    let mut file = match tokio::fs::File::create(&temp).await {
        Ok(f) => f,
        Err(e) => {
            return file_json(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error": format!("création du fichier impossible : {}", e)}),
            )
        }
    };
    let mut written: u64 = 0;
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = match chunk {
            Ok(b) => b,
            Err(e) => {
                return file_json(
                    StatusCode::BAD_REQUEST,
                    json!({"error": format!("envoi interrompu : {}", e)}),
                )
            }
        };
        if bytes.is_empty() {
            continue;
        }
        written = written.saturating_add(bytes.len() as u64);
        if written > MAX_FILE_BYTES {
            return file_json(
                StatusCode::PAYLOAD_TOO_LARGE,
                json!({"error": "fichier trop gros (plafond 2 Gio)"}),
            );
        }
        let already = state.xfer_uploaded.load(Ordering::SeqCst);
        if already.saturating_add(written) > MAX_TOTAL_BYTES {
            return file_json(
                StatusCode::PAYLOAD_TOO_LARGE,
                json!({"error": "plafond de session dépassé (4 Gio)"}),
            );
        }
        if let Err(e) = file.write_all(&bytes).await {
            return file_json(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error": format!("écriture impossible : {}", e)}),
            );
        }
    }
    if let Err(e) = file.flush().await {
        return file_json(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": format!("écriture impossible : {}", e)}),
        );
    }
    drop(file);
    // Re-vérification juste avant le remplacement (course possible).
    if let Ok(meta) = tokio::fs::symlink_metadata(&dest).await {
        if meta.file_type().is_symlink() || (!overwrite && meta.file_type().is_file()) {
            return file_json(
                StatusCode::CONFLICT,
                json!({"error": "le fichier existe déjà", "exists": true}),
            );
        }
        if meta.file_type().is_dir() {
            return file_json(
                StatusCode::CONFLICT,
                json!({"error": "un dossier porte déjà ce nom", "exists": true}),
            );
        }
    }
    if let Err(e) = tokio::fs::rename(&temp, &dest).await {
        return file_json(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": format!("dépôt impossible : {}", e)}),
        );
    }
    guard.armed = false;
    state.xfer_uploaded.fetch_add(written, Ordering::SeqCst);
    log(
        "FILES",
        &format!("reçu {} ({} octets) dans {}", rel, written, label),
    );
    file_json(
        StatusCode::OK,
        json!({
            "ok": true,
            "path": dest.to_string_lossy(),
            "name": rel,
            "label": label,
            "dir": dir.to_string_lossy(),
            "size": written,
        }),
    )
}

/// Envoie un fichier du poste distant vers le client (flux, lecture seule).
async fn files_download(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if !xfer_authorized(&state, &headers) {
        return file_json(StatusCode::UNAUTHORIZED, json!({"error": "jeton de transfert invalide"}));
    }
    let raw = query.get("path").cloned().unwrap_or_default();
    let path = std::path::PathBuf::from(&raw);
    if !path.is_absolute() {
        return file_json(
            StatusCode::BAD_REQUEST,
            json!({"error": "chemin absolu requis"}),
        );
    }
    let meta = match tokio::fs::metadata(&path).await {
        Ok(m) => m,
        Err(e) => {
            return file_json(
                StatusCode::NOT_FOUND,
                json!({"error": format!("fichier introuvable : {}", e)}),
            )
        }
    };
    if !meta.is_file() {
        return file_json(
            StatusCode::BAD_REQUEST,
            json!({"error": "seuls les fichiers réguliers sont téléchargeables"}),
        );
    }
    if meta.len() > MAX_FILE_BYTES {
        return file_json(
            StatusCode::PAYLOAD_TOO_LARGE,
            json!({"error": "fichier trop gros (plafond 2 Gio)"}),
        );
    }
    let file = match tokio::fs::File::open(&path).await {
        Ok(f) => f,
        Err(e) => {
            return file_json(
                StatusCode::FORBIDDEN,
                json!({"error": format!("lecture impossible : {}", e)}),
            )
        }
    };
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("fichier")
        .to_string();
    let encoded = gremote_stream::transfer::percent_encode_path(&name);
    let stream = futures_util::stream::unfold((file, false), |(mut file, done)| async move {
        if done {
            return None;
        }
        let mut buf = vec![0u8; 64 * 1024];
        match file.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<_, std::io::Error>(buf), (file, false)))
            }
            Err(e) => Some((Err(e), (file, true))),
        }
    });
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(meta.len()));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(value) = HeaderValue::from_str(&format!(
        "attachment; filename*=UTF-8''{}",
        encoded
    )) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    log(
        "FILES",
        &format!("envoi de {} ({} octets)", name, meta.len()),
    );
    response
}

/// Copie des chemins distants dans le presse-papiers distant en `text/uri-list`
/// (collage direct dans Dolphin), plafonné et réservé au jeton de transfert.
async fn files_clipboard(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if !xfer_authorized(&state, &headers) {
        return file_json(StatusCode::UNAUTHORIZED, json!({"error": "jeton de transfert invalide"}));
    }
    if !state.config.clipboard {
        return file_json(
            StatusCode::CONFLICT,
            json!({"error": "presse-papiers désactivé sur cette session"}),
        );
    }
    let bytes = match axum::body::to_bytes(body, 64 * 1024).await {
        Ok(b) => b,
        Err(_) => {
            return file_json(StatusCode::BAD_REQUEST, json!({"error": "corps invalide"}))
        }
    };
    let msg: Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => {
            return file_json(StatusCode::BAD_REQUEST, json!({"error": "JSON invalide"}))
        }
    };
    let Some(items) = msg.get("paths").and_then(|v| v.as_array()) else {
        return file_json(StatusCode::BAD_REQUEST, json!({"error": "champ paths manquant"}));
    };
    if items.is_empty() || items.len() > MAX_URI_PATHS {
        return file_json(
            StatusCode::BAD_REQUEST,
            json!({"error": format!("1 à {} chemins attendus", MAX_URI_PATHS)}),
        );
    }
    let mut paths = Vec::with_capacity(items.len());
    for item in items {
        let Some(raw) = item.as_str() else {
            return file_json(StatusCode::BAD_REQUEST, json!({"error": "chemin non texte"}));
        };
        let path = std::path::PathBuf::from(raw);
        if !path.is_absolute() {
            return file_json(StatusCode::BAD_REQUEST, json!({"error": "chemin absolu requis"}));
        }
        if tokio::fs::symlink_metadata(&path).await.is_err() {
            return file_json(
                StatusCode::NOT_FOUND,
                json!({"error": format!("chemin introuvable : {}", raw)}),
            );
        }
        paths.push(path);
    }
    let text = match uri_list(&paths) {
        Ok(t) => t,
        Err(e) => return file_json(StatusCode::BAD_REQUEST, json!({"error": e})),
    };
    let _ = state.clipboard_tx.send(ClipboardCmd::SetRemoteMime {
        mime: "text/uri-list".to_string(),
        text,
    });
    log(
        "FILES",
        &format!("{} chemin(s) copiés dans le presse-papiers distant (text/uri-list)", paths.len()),
    );
    file_json(StatusCode::OK, json!({"ok": true, "count": paths.len()}))
}

/// Variante conservée pour les tests de plafond (mêmes règles que le client).
#[allow(dead_code)]
fn upload_limits_ok(sizes: &[u64]) -> bool {
    check_limits(sizes).is_ok()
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
    if state.config.assistance {
        let grant = query
            .get("grant")
            .or_else(|| query.get("token"))
            .cloned()
            .unwrap_or_default();
        let mut consent = state.consent.lock().unwrap();
        consent.tick(now_epoch());
        let valid = consent.phase == "accepted"
            && consent.grant_valid
            && !consent.ws_active
            && consent
                .grant
                .as_deref()
                .map(|g| constant_eq(grant.as_bytes(), g.as_bytes()))
                .unwrap_or(false);
        if !valid {
            let status = if consent.ws_active {
                StatusCode::CONFLICT
            } else {
                StatusCode::UNAUTHORIZED
            };
            return ws_response(status, "jeton invalide ou déjà utilisé");
        }
        consent.grant_valid = false;
        consent.ws_active = true;
        drop(consent);
        return ws.on_upgrade(move |socket| handle_ws(socket, state));
    }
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
        // CBR par défaut (qualité/débit réels conservés) + plafond de
        // quantizer pour éviter les premières images trop floues (TK-25).
        encoder_max_qp: Some(30),
    }));
    let ctl = Arc::new(VideoCtl::new(&quality.lock().unwrap()));
    ctl.bitrate.store(state.bitrate, Ordering::SeqCst);
    ctl.scale_bits.store(1.0f64.to_bits(), Ordering::SeqCst);
    state.ever_connected.store(true, Ordering::SeqCst);

    let clip_rx = state.clipboard_broadcast.subscribe();
    let kind_rx = state.kind_broadcast.subscribe();
    let mut cursor_rx = state.cursor.tx.subscribe();
    let mut welcome = json!({
        "t": "hello",
        "kind": if state.is_virtual.load(Ordering::SeqCst) { "virtual" } else { "physical" },
        "width": w,
        "height": h,
        "audio": state.audio_enabled,
        "clipboard": state.config.clipboard,
        "xfer": state.xfer_token,
    });
    if state.config.assistance {
        if let Some(obj) = welcome.as_object_mut() {
            obj.insert("peer".into(), json!(hostname()));
        }
    }
    let _ = out_tx.send(OutMsg::Text(welcome.to_string()));
    if let Some(cur) = state.cursor.current_json.lock().unwrap().clone() {
        let _ = out_tx.send(OutMsg::Text(cur));
    }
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
        let cursor_sink: Option<Arc<dyn Fn(String) + Send + Sync>> = {
            let cursor = state.cursor.clone();
            Some(Arc::new(move |line: String| {
                if let Some(shape) = CursorShape::from_hook_json(&line) {
                    cursor.publish(shape);
                }
            }))
        };
        std::thread::spawn(move || {
            video_session_thread(live, backlog, notify, ctl_v, q_v, cursor_sink);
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
            cursor = cursor_rx.recv() => {
                if let Ok(text) = cursor {
                    let _ = out_tx.send(OutMsg::Text(text));
                }
            }
        }
    }

    ctl.closed.store(true, Ordering::SeqCst);
    if let Some(handle) = audio_handle {
        handle.abort();
    }
    if state.config.assistance {
        // La perte du dépanneur coupe immédiatement l'injection (relâche les
        // touches/boutons éventuellement enfoncés) puis termine la session.
        state.kwin_send(KwinCmd::Input(InputEvent::Reset));
        {
            let mut consent = state.consent.lock().unwrap();
            consent.phase = "ended".into();
            consent.ws_active = false;
            consent.grant_valid = false;
        }
        log("ASSISTANCE", "utilisateur distant déconnecté — fin de session");
    }
    let _ = out_tx.send(OutMsg::Close);
    let _ = tokio::time::timeout(Duration::from_secs(1), writer).await;
    log("WS", "client déconnecté");
    if !state.config.keep_alive || state.config.assistance {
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
            "gremote-streamd — {} (session {}, {}x{}@{}x, qualité {} → {} kbit/s)",
            if config.assistance {
                "assistance à distance"
            } else {
                "bureau distant"
            },
            effective_kind,
            config.width,
            config.height,
            config.scale,
            config.quality,
            bitrate / 1000
        ),
    );

    let audio_sink = if config.audio { default_sink() } else { String::new() };
    let audio_enabled = config.audio && !audio_sink.is_empty();
    if config.audio && audio_sink.is_empty() {
        log("AUDIO", "aucun puits audio par défaut — son désactivé");
    }
    let live = Arc::new(LiveSource::new(audio_enabled));

    let (clipboard_broadcast, _) = tokio::sync::broadcast::channel::<String>(16);
    let broadcast_tx = clipboard_broadcast.clone();
    let clipboard = if config.clipboard {
        // En assistance, le thread ne fait rien tant qu'il n'est pas activé
        // après acceptation (aucune lecture du presse-papiers avant).
        let initial = !config.assistance;
        Some(ClipboardHandle::spawn(
            initial,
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

    let bind_ip = config
        .bind
        .parse::<std::net::IpAddr>()
        .unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
    let listener = match tokio::net::TcpListener::bind(std::net::SocketAddr::new(bind_ip, config.port)).await {
        Ok(l) => l,
        Err(e) => die(&format!("écoute {}:{} impossible : {}", bind_ip, config.port, e)),
    };
    let addr: SocketAddr = listener.local_addr().unwrap_or_else(|_| {
        SocketAddr::new(bind_ip, config.port)
    });
    let init_w = config.width;
    let init_h = config.height;
    let initial_virtual = config.force_virtual || config.kind == "virtual";
    let tls_enabled = config.tls;
    let tls_bind = config.bind.clone();
    let state = Arc::new(ServerState {
        config,
        live: live.clone(),
        kwin: Mutex::new(None),
        current_source: Mutex::new(None),
        audio_sink,
        audio_enabled,
        bitrate,
        output_name: Mutex::new(String::new()),
        is_virtual: AtomicBool::new(initial_virtual),
        capture_size: Mutex::new((init_w, init_h)),
        clipboard_tx,
        clipboard_enabled,
        clipboard_broadcast,
        kind_broadcast: {
            let (tx, _) = tokio::sync::broadcast::channel::<String>(16);
            tx
        },
        consent: Mutex::new(Consent::new(now_epoch())),
        ever_connected: AtomicBool::new(false),
        shutdown: Notify::new(),
        next_source_id: AtomicU64::new(1),
        xfer_token: token_urlsafe(24),
        xfer_uploaded: AtomicU64::new(0),
        cursor: Arc::new(CursorShared::new()),
    });
    if !state.config.assistance {
        if let Err(e) = start_kwin_session(&state) {
            die(&e);
        }
    } else {
        // Mode assistance : aucune capture avant acceptation ; une tâche
        // surveille l'expiration du lien et de la demande en attente.
        let st = state.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                let now = now_epoch();
                let (changed, phase) = {
                    let mut consent = st.consent.lock().unwrap();
                    let before = consent.phase.clone();
                    consent.tick(now);
                    (consent.phase != before, consent.phase.clone())
                };
                if changed {
                    match phase.as_str() {
                        "expired" => {
                            log("ASSISTANCE", "demande ou lien expiré — invalidé");
                        }
                        "ended" => {
                            log("ASSISTANCE", "lien ou session expiré — arrêt");
                            st.shutdown.notify_one();
                            break;
                        }
                        _ => {}
                    }
                }
            }
        });
    }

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
        .route("/", get(assistance_index))
        .route("/ws", get(ws_handler))
        .route("/api/assistance/request", post(assistance_request))
        .route("/api/assistance/status", get(assistance_status))
        .route("/api/assistance/decision", post(assistance_decision))
        .route("/api/assistance/local-status", get(assistance_local_status))
        .route("/api/files/check", get(files_check))
        .route("/api/files/upload", post(files_upload))
        .route("/api/files/download", get(files_download))
        .route("/api/files/clipboard", post(files_clipboard))
        .with_state(state.clone());
    let serve = if tls_enabled {
        let (cert, key) = match ensure_assist_tls_cert(&tls_bind) {
            Ok(v) => v,
            Err(e) => die(&e),
        };
        match axum_server::tls_rustls::RustlsConfig::from_pem_file(&cert, &key).await {
            Ok(tls_cfg) => {
                let std_listener = match listener.into_std() {
                    Ok(l) => l,
                    Err(e) => die(&format!("listener TLS: {}", e)),
                };
                let _ = std_listener.set_nonblocking(true);
                let app = app.into_make_service_with_connect_info::<std::net::SocketAddr>();
                tokio::spawn(async move {
                    let acceptor = axum_server::tls_rustls::RustlsAcceptor::new(tls_cfg)
                        .acceptor(axum_server::accept::NoDelayAcceptor::new());
                    let server = axum_server::from_tcp(std_listener).acceptor(acceptor);
                    if let Err(e) = server.serve(app).await {
                        log("WEB", &format!("serveur TLS arrêté : {}", e));
                    }
                })
            }
            Err(e) => die(&format!("TLS indisponible : {}", e)),
        }
    } else {
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        })
    };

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


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debit_gremote() {
        assert_eq!(quality_bitrate(75), 12_000_000);
    }
}
