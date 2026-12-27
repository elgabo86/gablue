use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Query, State};
use std::net::{IpAddr, SocketAddr};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::{mpsc, watch, Notify};

use crate::auth::{auth_cookie_token, AuthManager};
use crate::gamelist;
use crate::manager::Manager;
use crate::media::{
    out_dims_for_scale, sps_dimensions, ws_packet, CaptureSource, EncoderConfig, H264AuParser,
    LiveSource, MultipartAuFramer, OpusEncoder, AUDIO_CHANNELS, AUDIO_RATE,
};
use crate::settings::{
    auto_quality_for_bitrate, quality_bitrate, quality_scale, Settings, AUTO_FLOOR_BITRATE,
    AUTO_MAX_BITRATE, AUTO_START_BITRATE, DEFAULT_QUALITY,
};
use crate::util::{cap_output_size, hex_encode, log, now_ms, parse_size, token_urlsafe};

pub struct Args {
    pub game: Option<String>,
    pub cmd: Option<String>,
    pub size: String,
    pub max_size: String,
    pub fps: u32,
    pub quality: String,
    pub mangohud: bool,
    pub port: u16,
    pub bind: String,
    pub timeout: f64,
    pub idle_stop: Option<f64>,
    pub no_audio: bool,
    pub tls: bool,
    pub tls_cert: Option<String>,
    pub tls_key: Option<String>,
    pub no_tunnel: bool,
    pub tunnel_bin: Option<String>,
    pub password: Option<String>,
    pub password_file: Option<String>,
    pub web_dir: PathBuf,
}

pub enum OutMsg {
    Text(String),
    Binary(Vec<u8>),
    Close,
}

/// File vidéo par spectateur : on jette les deltas et on demande une image
/// clé quand la plus ancienne trame en attente a plus de 300 ms (borne de
/// latence) ou que la file atteint 30 images (garde-fou mémoire). Une image
/// clé (souvent 100–250 Ko à 1080p) met plus de 100 ms à être acquittée : un
/// seuil de 6 images provoquait des purges périodiques et des baisses Auto
/// injustifiées à chaque keyframe.
const VIDEO_BACKLOG_MAX_FRAMES: usize = 30;
const VIDEO_BACKLOG_MAX_AGE_MS: u64 = 300;
/// Période de surveillance de l'encodeur par session : applique les réglages
/// (qualité, image clé, cadence) en ≤ 2 ms au lieu de 10 ms sans coût notable.
const ENCODER_POLL_INTERVAL: Duration = Duration::from_millis(2);
/// Au-delà de ce retard, un paquet audio encore en file est abandonné par le
/// writer : après un gel réseau/tunnel, cela évite d'envoyer des dizaines de
/// trames Opus périmées avant la reprise de la vidéo (le client en abandonne
/// déjà au-delà de 150 ms de planification).
const WS_AUDIO_MAX_AGE_MS: f64 = 250.0;

fn stale_audio_packet(packet: &[u8], now: f64) -> bool {
    if packet.len() < 14 || packet[0] != 2 {
        return false;
    }
    let sent = f64::from_le_bytes(packet[5..13].try_into().unwrap_or([0u8; 8]));
    sent > 0.0 && now - sent > WS_AUDIO_MAX_AGE_MS
}

/// Fenêtre d'octets vidéo en vol (envoyés non acquittés par la page) :
/// débit cible × (RTT mesuré par la page + 80 ms pour l'acquittement, une
/// trame et la gigue tunnel), bornée [16 Ko, 384 Ko]. Empêche une rafale
/// vidéo (image clé, saturation du lien) de remplir le socket TCP et de
/// bloquer l'audio qui partage la même WebSocket : la page acquitte la
/// réception (`ws_ack`, toutes les 10 ms / 8 Ko) et l'audio, toujours
/// prioritaire, n'attend plus des secondes derrière la vidéo. La marge et le
/// plafond élargis (35 ms/128 Ko avant) évitent que le tunnel (RTT Cloudflare
/// 40–120 ms) ne fasse des arrêts-relances : fenêtre pleine, attente des
/// acquittements, rafale puis trou de 100–200 ms à 16 Mbit/s (constaté 26/12
/// avec `pression_ms` 50–116 et STUTTERs répétés à 16 Mbit/s).
const VIDEO_INFLIGHT_MARGIN_MS: u64 = 80;
const VIDEO_INFLIGHT_DEFAULT_RTT_MS: u64 = 60;
const VIDEO_INFLIGHT_MIN_BYTES: u64 = 16 * 1024;
const VIDEO_INFLIGHT_MAX_BYTES: u64 = 384 * 1024;

fn video_inflight_window(bitrate: u32, rtt_ms: Option<u64>) -> u64 {
    let target = bitrate.max(1) as u64;
    let rtt = rtt_ms
        .unwrap_or(VIDEO_INFLIGHT_DEFAULT_RTT_MS)
        .min(400);
    let time_ms = rtt + VIDEO_INFLIGHT_MARGIN_MS;
    let by_time = target * time_ms / 8000;
    by_time.clamp(VIDEO_INFLIGHT_MIN_BYTES, VIDEO_INFLIGHT_MAX_BYTES)
}

/// Une image clé respecte la même fenêtre que les deltas : l'envoyer sans
/// attendre alors que la fenêtre est déjà pleine empilait clé (100–265 Ko) et
/// deltas en vol (jusqu'à 649 Ko, ~325 ms à 16 Mbit/s sur tunnel) et créait
/// un trou client de 170–215 ms à chaque clé en mouvement. Elle attend que la
/// fenêtre se libère (acquittements `ws_ack` continus, quelques ms), puis
/// dépasse la fenêtre de sa seule taille ; les deltas suivants attendent
/// qu'elle soit acquittée.
fn video_can_send(ack_seen: bool, inflight: u64, window: u64) -> bool {
    !ack_seen || inflight < window
}

struct VideoItem {
    init: Option<String>,
    packet: Vec<u8>,
    created: Instant,
    key: bool,
}

/// File vidéo bornée par session : une image clé remplace tout ce qui
/// attendait ; si le socket ralentit (Wi-Fi, décodage), les deltas en file
/// sont abandonnés et une image clé est demandée plutôt que d'empiler une
/// image de plus en plus ancienne. L'audio et le texte restent prioritaires.
struct VideoBacklog {
    items: VecDeque<VideoItem>,
    pending_init: Option<String>,
    dropping: bool,
    dropped_frames: u64,
    key_requests: u64,
}

impl VideoBacklog {
    fn new() -> Self {
        Self {
            items: VecDeque::new(),
            pending_init: None,
            dropping: false,
            dropped_frames: 0,
            key_requests: 0,
        }
    }

    fn push_init(&mut self, text: String) {
        self.pending_init = Some(text);
    }

    fn push_frame(&mut self, packet: Vec<u8>, key: bool, ctl: &VideoCtl) -> bool {
        if key {
            // Une image clé rend caducs les deltas encore en file. Si un
            // `video_init` n'a jamais été envoyé (attaché à une trame jetée),
            // on le conserve pour la prochaine clé.
            if self.pending_init.is_none() {
                if let Some(init) = self.items.iter().find_map(|it| it.init.clone()) {
                    self.pending_init = Some(init);
                }
            }
            self.items.clear();
            self.dropping = false;
            self.items.push_back(VideoItem {
                init: self.pending_init.take(),
                packet,
                created: Instant::now(),
                key: true,
            });
            return true;
        }
        if self.dropping {
            self.dropped_frames += 1;
            return false;
        }
        let too_old = self
            .items
            .front()
            .map(|it| it.created.elapsed() >= Duration::from_millis(VIDEO_BACKLOG_MAX_AGE_MS))
            .unwrap_or(false);
        if self.items.len() >= VIDEO_BACKLOG_MAX_FRAMES || too_old {
            let skipped = self.items.len() as u64 + 1;
            // Conserver l'éventuel `video_init` non encore parti : sinon un
            // changement de résolution purgé ici ne serait jamais annoncé.
            if let Some(init) = self.items.iter().find_map(|it| it.init.clone()) {
                self.pending_init = Some(init);
            }
            self.items.clear();
            self.dropping = true;
            self.dropped_frames += skipped;
            self.key_requests += 1;
            ctl.force_key.store(true, Ordering::SeqCst);
            log(
                "WS",
                &format!(
                    "vidéo: spectateur en retard ({} trames ignorées), image clé demandée",
                    skipped
                ),
            );
            return false;
        }
        self.items.push_back(VideoItem {
            init: self.pending_init.take(),
            packet,
            created: Instant::now(),
            key: false,
        });
        true
    }
}

pub struct SessionQuality {
    pub mode: String,
    pub effective: String,
    pub bitrate: u32,
    pub scale: f64,
    /// Plafond de résolution du flux de CE spectateur (WxH, ex. "1280x720"),
    /// appliqué avant l'échelle de qualité ; None = pas de plafond propre.
    pub stream_cap: Option<String>,
    /// Plafond de cadence du flux de CE spectateur (None = cadence du jeu).
    pub stream_fps: Option<u32>,
}

impl SessionQuality {
    pub fn from_mode(mode: &str) -> Self {
        let m = if matches!(mode, "low" | "medium" | "high" | "veryhigh" | "auto") {
            mode
        } else {
            DEFAULT_QUALITY
        };
        let mut q = SessionQuality {
            mode: String::new(),
            effective: "medium".to_string(),
            bitrate: 0,
            scale: quality_scale("medium"),
            stream_cap: None,
            stream_fps: None,
        };
        q.configure(m);
        q
    }

    pub fn configure(&mut self, mode: &str) {
        let m = if matches!(mode, "low" | "medium" | "high" | "veryhigh" | "auto") {
            mode
        } else {
            DEFAULT_QUALITY
        };
        let was_auto = self.mode == "auto";
        self.mode = m.to_string();
        if m == "auto" {
            // Un changement de réglage sans rapport (mangohud, fps, taille…)
            // rappelle configure("auto") : ne pas réinitialiser le débit Auto
            // au plancher, sinon l'encodeur tombe à 2,5 Mbit/s alors que la
            // page affiche encore « Auto Très haute » (constat 26/12 17:54).
            if !was_auto || self.bitrate == 0 {
                self.bitrate = AUTO_START_BITRATE;
            }
        } else {
            self.bitrate = quality_bitrate(m);
        }
        self.recompute();
    }

    pub fn recompute(&mut self) {
        if self.mode == "auto" {
            let q = auto_quality_for_bitrate(self.bitrate as f64);
            self.effective = q.to_string();
            self.scale = quality_scale(q);
        } else {
            self.effective = self.mode.clone();
            self.scale = quality_scale(&self.mode);
        }
    }

    /// Change le plafond de résolution du flux de ce spectateur uniquement
    /// (sans toucher à la résolution du jeu ni aux autres spectateurs).
    pub fn set_stream_cap(&mut self, raw: Option<&str>) -> Result<(), String> {
        let s = raw.unwrap_or("").trim();
        if s.is_empty() || s.eq_ignore_ascii_case("auto") || s.eq_ignore_ascii_case("source") {
            self.stream_cap = None;
            return Ok(());
        }
        let (w, h) = parse_size(s)?;
        if w < 16 || h < 16 || w > 7680 || h > 4320 {
            return Err("résolution de flux invalide (16..7680 x 16..4320)".to_string());
        }
        self.stream_cap = Some(format!("{}x{}", w, h));
        Ok(())
    }

    /// Change la cadence maximale du flux de ce spectateur uniquement
    /// (le jeu et les autres spectateurs gardent leur FPS).
    pub fn set_stream_fps(&mut self, raw: Option<&Value>) -> Result<(), String> {
        let val = match raw {
            None | Some(Value::Null) => {
                self.stream_fps = None;
                return Ok(());
            }
            Some(Value::String(s)) => {
                let t = s.trim();
                if t.is_empty() || t.eq_ignore_ascii_case("auto") {
                    self.stream_fps = None;
                    return Ok(());
                }
                t.parse::<u32>()
                    .map_err(|_| "fps de flux invalide (auto ou entier 1..144 attendu)".to_string())?
            }
            Some(Value::Number(n)) => n
                .as_u64()
                .ok_or_else(|| "fps de flux invalide (auto ou entier 1..144 attendu)".to_string())?
                as u32,
            _ => return Err("fps de flux invalide (auto ou entier 1..144 attendu)".to_string()),
        };
        if !(1..=144).contains(&val) {
            return Err("fps de flux invalide (1..144 attendu)".to_string());
        }
        self.stream_fps = Some(val);
        Ok(())
    }

    pub fn apply_adaptive(&mut self, raw: Option<f64>, reasons: &str) -> Option<bool> {
        if self.mode != "auto" {
            return None;
        }
        let value = raw?;
        if !value.is_finite() {
            return None;
        }
        let bitrate = (value.round() as i64).clamp(AUTO_FLOOR_BITRATE as i64, AUTO_MAX_BITRATE as i64) as u32;
        let changed = bitrate != self.bitrate;
        self.bitrate = bitrate;
        self.recompute();
        if changed {
            log(
                "QUALITE",
                &format!(
                    "auto débit={} échelle={} cran={}{}",
                    self.bitrate,
                    self.scale,
                    self.effective,
                    if reasons.is_empty() { String::new() } else { format!(" ({})", reasons) }
                ),
            );
        }
        Some(true)
    }

    pub fn to_json(&self) -> Value {
        json!({
            "t": "quality",
            "mode": self.mode,
            "effective": self.effective,
            "bitrate": self.bitrate,
            "scale": self.scale,
        })
    }
}

pub struct VideoCtl {
    pub force_key: AtomicBool,
    pub closed: AtomicBool,
    /// Le spectateur a coupé le son : ne plus encoder ni envoyer d'audio Opus.
    pub audio_enabled: AtomicBool,
    pub bitrate: AtomicU32,
    pub scale_bits: AtomicU64,
    pub video_seq: AtomicU32,
    pub audio_seq: AtomicU32,
    pub frames_sent: AtomicU64,
    pub audio_packets: AtomicU64,
    /// Octets de paquets vidéo remis au socket (fin de file d'envoi).
    pub video_bytes_sent: AtomicU64,
    /// Octets de paquets vidéo effectivement reçus par la page (ws_ack).
    pub video_bytes_acked: AtomicU64,
    /// Vrai dès que la page a envoyé un premier acquittement de flux.
    pub ack_seen: AtomicBool,
    /// RTT mesuré par la page et transmis avec ses acquittements (ms, 0 = inconnu).
    pub client_rtt_ms: AtomicU64,
    /// L'overlay « stats du flux » de ce spectateur est affiché : seules les
    /// télémétries coûteuses (tailles de trames, log STUTTER) sont actives.
    pub stream_stats: AtomicBool,
}

impl VideoCtl {
    pub fn new(q: &SessionQuality) -> Self {
        Self {
            force_key: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            audio_enabled: AtomicBool::new(true),
            bitrate: AtomicU32::new(q.bitrate),
            scale_bits: AtomicU64::new(q.scale.to_bits()),
            video_seq: AtomicU32::new(0),
            audio_seq: AtomicU32::new(0),
            frames_sent: AtomicU64::new(0),
            audio_packets: AtomicU64::new(0),
            video_bytes_sent: AtomicU64::new(0),
            video_bytes_acked: AtomicU64::new(0),
            ack_seen: AtomicBool::new(false),
            client_rtt_ms: AtomicU64::new(0),
            stream_stats: AtomicBool::new(false),
        }
    }
    pub fn set_stream_stats(&self, enabled: bool) {
        self.stream_stats.store(enabled, Ordering::Relaxed);
    }
    pub fn stream_stats_enabled(&self) -> bool {
        self.stream_stats.load(Ordering::Relaxed)
    }
    pub fn ack_video_bytes(&self, bytes: u64) {
        self.video_bytes_acked.fetch_max(bytes, Ordering::SeqCst);
        self.ack_seen.store(true, Ordering::SeqCst);
    }
    pub fn set_client_rtt_ms(&self, rtt_ms: u64) {
        self.client_rtt_ms
            .store(rtt_ms.min(400), Ordering::SeqCst);
    }
    pub fn inflight_video_bytes(&self) -> u64 {
        self.video_bytes_sent
            .load(Ordering::SeqCst)
            .saturating_sub(self.video_bytes_acked.load(Ordering::SeqCst))
    }
    pub fn sync_quality(&self, q: &SessionQuality) {
        self.bitrate.store(q.bitrate, Ordering::SeqCst);
        self.scale_bits.store(q.scale.to_bits(), Ordering::SeqCst);
    }
    #[allow(dead_code)]
    pub fn bitrate(&self) -> u32 {
        self.bitrate.load(Ordering::SeqCst)
    }
    #[allow(dead_code)]
    pub fn scale(&self) -> f64 {
        f64::from_bits(self.scale_bits.load(Ordering::SeqCst))
    }
}

pub struct SessionEntry {
    pub tx: mpsc::UnboundedSender<OutMsg>,
    pub close_tx: watch::Sender<bool>,
    pub quality: Arc<Mutex<SessionQuality>>,
    pub ctl: Arc<VideoCtl>,
    pub station_id: Option<String>,
    pub pc_name: Option<String>,
    pub chat_user: String,
    /// WebSocket audio dédiée (`/ws?audio=1`) : ne compte pas comme spectateur
    /// et ne reçoit pas chat/roster/qualité.
    pub audio_only: bool,
    /// Sid de la session principale à laquelle ce canal audio est rattaché.
    pub pair_sid: Option<String>,
}

pub struct SessionHub {
    sessions: Mutex<HashMap<u64, SessionEntry>>,
    next_id: AtomicU64,
}

impl SessionHub {
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }
    pub fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::SeqCst)
    }
    pub fn register(&self, id: u64, entry: SessionEntry) {
        self.sessions.lock().unwrap().insert(id, entry);
    }
    pub fn unregister(&self, id: u64) -> Option<SessionEntry> {
        self.sessions.lock().unwrap().remove(&id)
    }
    pub fn count(&self) -> usize {
        self.sessions
            .lock()
            .unwrap()
            .values()
            .filter(|e| !e.audio_only)
            .count()
    }
    pub fn update_session(&self, id: u64, f: impl FnOnce(&mut SessionEntry)) {
        if let Some(e) = self.sessions.lock().unwrap().get_mut(&id) {
            f(e);
        }
    }
    pub fn broadcast_json(&self, value: &Value) {
        let text = serde_json::to_string(value).unwrap_or_default();
        let sessions = self.sessions.lock().unwrap();
        for e in sessions.values() {
            if e.audio_only {
                continue;
            }
            let _ = e.tx.send(OutMsg::Text(text.clone()));
        }
    }
    pub fn broadcast_quality_states(&self) {
        let entries: Vec<(mpsc::UnboundedSender<OutMsg>, Arc<Mutex<SessionQuality>>)> = {
            let sessions = self.sessions.lock().unwrap();
            sessions
                .values()
                .filter(|e| !e.audio_only)
                .map(|e| (e.tx.clone(), e.quality.clone()))
                .collect()
        };
        for (tx, q) in entries {
            let val = q.lock().unwrap().to_json();
            if let Ok(text) = serde_json::to_string(&val) {
                let _ = tx.send(OutMsg::Text(text));
            }
        }
    }
    pub fn apply_run_quality(&self, mode: &str) {
        let entries: Vec<(Arc<Mutex<SessionQuality>>, Arc<VideoCtl>)> = {
            let sessions = self.sessions.lock().unwrap();
            sessions
                .values()
                .filter(|e| !e.audio_only)
                .map(|e| (e.quality.clone(), e.ctl.clone()))
                .collect()
        };
        for (q, ctl) in entries {
            let mut guard = q.lock().unwrap();
            guard.configure(mode);
            ctl.sync_quality(&guard);
        }
    }
    pub fn close_sessions(&self) {
        let sessions = self.sessions.lock().unwrap();
        for e in sessions.values() {
            let _ = e.tx.send(OutMsg::Close);
            let _ = e.close_tx.send(true);
        }
    }
    /// Envoie un message texte sur le canal audio dédié rattaché à `sid`
    /// (chemin non saturé par la vidéo pour les alertes de pression/pertes).
    pub fn send_audio_for(&self, sid: &str, text: String) -> bool {
        let sessions = self.sessions.lock().unwrap();
        for e in sessions.values() {
            if e.audio_only && e.pair_sid.as_deref() == Some(sid) {
                if e.tx.send(OutMsg::Text(text.clone())).is_ok() {
                    return true;
                }
            }
        }
        false
    }
    /// Ferme les canaux audio rattachés à la session principale `sid`.
    pub fn close_audio_for(&self, sid: &str) {
        let sessions = self.sessions.lock().unwrap();
        for e in sessions.values() {
            if e.audio_only && e.pair_sid.as_deref() == Some(sid) {
                let _ = e.tx.send(OutMsg::Close);
                let _ = e.close_tx.send(true);
            }
        }
    }
    pub fn has_station(&self, station_id: &str, except_id: u64) -> bool {
        self.sessions
            .lock()
            .unwrap()
            .iter()
            .any(|(id, e)| {
                !e.audio_only && *id != except_id && e.station_id.as_deref() == Some(station_id)
            })
    }
}

pub fn idle_stop_needed(has_game: bool, viewers: usize, delay: f64) -> Option<f64> {
    if viewers > 0 || !has_game || delay <= 0.0 {
        None
    } else {
        Some(delay)
    }
}

pub struct AppState {
    pub cache_dir: PathBuf,
    pub web_dir: PathBuf,
    pub auth: Arc<AuthManager>,
    pub station: Value,
    pub live: Arc<LiveSource>,
    pub manager: OnceLock<Arc<Manager>>,
    pub gamepad: Mutex<crate::gamepad::GamepadSet>,
    pub hub: Arc<SessionHub>,
    pub chat_history: Mutex<VecDeque<Value>>,
    pub chat_seq: AtomicU64,
    pub player_counter: AtomicU64,
    pub idle_stop_seconds: f64,
    pub idle_abort: Mutex<Option<tokio::task::AbortHandle>>,
    pub tunnel_url: Arc<std::sync::RwLock<Option<String>>>,
    pub tunnel: OnceLock<Arc<crate::tunnel::TunnelManager>>,
    pub port: u16,
    pub bind: String,
    pub tls: bool,
    pub shutdown: tokio::sync::Notify,
}

impl AppState {
    pub fn is_authenticated(&self, headers: &HeaderMap) -> bool {
        if !self.auth.enabled() {
            return true;
        }
        let tok = auth_cookie_token(headers);
        self.auth.valid_session(tok.as_deref())
    }

    pub fn next_player_name(&self) -> String {
        let n = self.player_counter.fetch_add(1, Ordering::SeqCst) + 1;
        format!("Joueur {}", n)
    }

    pub fn add_chat_message(
        &self,
        user: &str,
        text: Option<&Value>,
        sender: Option<&str>,
        system: bool,
    ) -> Option<Value> {
        let clean_text: String = text
            .and_then(|v| v.as_str())
            .map(|s| s.trim().chars().take(500).collect())
            .unwrap_or_default();
        if clean_text.is_empty() {
            return None;
        }
        let mut clean_user: String = user.trim().chars().take(32).collect();
        if clean_user.is_empty() {
            clean_user = "Anonyme".to_string();
        }
        let id = self.chat_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let ts = (crate::util::now_epoch() * 1000.0).round() / 1000.0;
        let mut msg = serde_json::Map::new();
        msg.insert("id".to_string(), json!(id));
        msg.insert("user".to_string(), json!(clean_user));
        msg.insert("text".to_string(), json!(clean_text));
        msg.insert("ts".to_string(), json!(ts));
        if let Some(s) = sender {
            msg.insert("sender".to_string(), json!(s));
        }
        if system {
            msg.insert("system".to_string(), json!(true));
        } else {
            let val = Value::Object(msg.clone());
            let mut hist = self.chat_history.lock().unwrap();
            hist.push_back(val);
            while hist.len() > 50 {
                hist.pop_front();
            }
        }
        Some(Value::Object(msg))
    }

    pub fn history(&self) -> Vec<Value> {
        self.chat_history.lock().unwrap().iter().cloned().collect()
    }

    pub fn cancel_idle_stop(&self) {
        if let Some(ab) = self.idle_abort.lock().unwrap().take() {
            ab.abort();
        }
    }

    pub fn refresh_idle_stop(self: &Arc<Self>) {
        let has_game = self
            .manager
            .get()
            .map(|m| m.running())
            .unwrap_or(false);
        let Some(delay) = idle_stop_needed(has_game, self.hub.count(), self.idle_stop_seconds) else {
            self.cancel_idle_stop();
            return;
        };
        {
            let mut guard = self.idle_abort.lock().unwrap();
            if let Some(ab) = guard.as_ref() {
                if !ab.is_finished() {
                    return;
                }
            }
            let weak = Arc::downgrade(self);
            let handle = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs_f64(delay)).await;
                let Some(state) = weak.upgrade() else { return };
                if state.hub.count() > 0 {
                    return;
                }
                let Some(mgr) = state.manager.get() else { return };
                if !mgr.running() {
                    return;
                }
                log(
                    "GAME",
                    &format!("aucun navigateur connecté depuis {} s — arrêt du jeu", delay),
                );
                mgr.stop().await;
                state.gamepad.lock().unwrap().reset(None);
                state.idle_abort.lock().unwrap().take();
            });
            *guard = Some(handle.abort_handle());
        }
    }

    pub async fn handle_natural_stop(self: &Arc<Self>, code: i32) {
        log(
            "GAME",
            &format!("fin de jeu naturelle (process_exit, code {}) — notification des spectateurs", code),
        );
        self.cancel_idle_stop();
        self.gamepad.lock().unwrap().reset(None);
        if let Some(mgr) = self.manager.get() {
            mgr.stop().await;
        }
        self.hub.broadcast_json(&json!({
            "t": "game",
            "state": "stopped",
            "reason": "process_exit",
            "returncode": code,
        }));
        self.hub.close_sessions();
    }

    pub fn tunnel_json(&self, control_allowed: bool) -> Option<Value> {
        let tunnel = self.tunnel.get()?;
        let mut value = tunnel.status_json();
        if let Some(obj) = value.as_object_mut() {
            obj.insert("control_allowed".into(), json!(control_allowed));
        }
        Some(value)
    }

    pub fn status_json(&self, tunnel_control_allowed: bool) -> Value {
        let mut status = serde_json::Map::new();
        status.insert("running".into(), json!(false));
        status.insert("game".into(), Value::Null);
        status.insert("pid".into(), Value::Null);
        status.insert("viewers".into(), json!(self.hub.count()));
        status.insert("auth".into(), json!(self.auth.enabled()));
        if let Some(mgr) = self.manager.get() {
            if let Some(obj) = mgr.status().as_object() {
                for (k, v) in obj {
                    status.insert(k.clone(), v.clone());
                }
            }
        }
        if let Ok(gp) = self.gamepad.lock() {
            status.insert("pads".into(), Value::Object(gp.slots()));
            status.insert("pad_roster".into(), json!(gp.roster()));
            status.insert("station".into(), self.station.clone());
        }
        if let Some(tunnel) = self.tunnel_json(tunnel_control_allowed) {
            status.insert("tunnel".into(), tunnel);
        }
        Value::Object(status)
    }
}

pub fn json_response(status: StatusCode, payload: &Value, extra: &[(String, String)]) -> Response {
    let body = serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string());
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    for (k, v) in extra {
        if let (Ok(name), Ok(val)) = (
            header::HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            headers.insert(name, val);
        }
    }
    (status, headers, body).into_response()
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if !state.is_authenticated(&headers) {
        return json_response(
            StatusCode::UNAUTHORIZED,
            &json!({"error": "authentification requise"}),
            &[],
        );
    }
    let audio_role = params
        .get("audio")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let split_audio = !audio_role
        && params
            .get("audio")
            .map(|v| v == "split")
            .unwrap_or(false);
    let sid = params.get("sid").cloned();
    ws.on_upgrade(move |socket| async move {
        if audio_role {
            handle_ws_audio(socket, state, sid).await;
        } else {
            handle_ws(socket, state, split_audio).await;
        }
    })
}

fn is_local_or_tailscale_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            if v4.is_loopback() || v4.is_private() || v4.is_link_local() {
                return true;
            }
            // Plage Tailscale (CGNAT 100.64.0.0/10).
            let o = v4.octets();
            o[0] == 100 && (64..=127).contains(&o[1])
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local_or_tailscale_ip(IpAddr::V4(v4));
            }
            v6.is_loopback()
                || v6.is_unique_local() // fc00::/7 (dont Tailscale fd7a:115c:a1e0::/48)
                || v6.is_unicast_link_local()
        }
    }
}

fn host_is_public_tunnel(host: &str) -> bool {
    let raw = host.trim().to_lowercase();
    let without_bracket = raw.trim_start_matches('[');
    let name = if raw.starts_with('[') {
        without_bracket
            .split(']')
            .next()
            .unwrap_or("")
            .to_string()
    } else {
        raw.split(':').next().unwrap_or("").to_string()
    };
    let name = name.trim_end_matches('.');
    [
        ".trycloudflare.com",
        ".tunnl.gg",
        ".pinggy.link",
        ".pinggy-free.link",
        ".pinggy.net",
        ".pinggy.online",
        ".pinggy.io",
    ]
    .iter()
    .any(|suffix| name.ends_with(suffix))
}

/// Autorise la création/relance d'un tunnel depuis une page locale/LAN/Tailscale,
/// jamais depuis le tunnel public lui-même. Un accès direct LAN/Tailscale se
/// reconnaît à l'IP source ; le relais tunnel arrive de la boucle locale et est
/// repéré par ses en-têtes de proxy (Cloudflare) ou l'hôte public (Pinggy/tunnl).
fn tunnel_control_allowed(peer: IpAddr, headers: &HeaderMap) -> bool {
    if !is_local_or_tailscale_ip(peer) {
        return false;
    }
    if !peer.is_loopback() {
        return true;
    }
    for name in [
        "cf-connecting-ip",
        "cf-ray",
        "x-forwarded-for",
        "forwarded",
        "x-real-ip",
        "true-client-ip",
        "cdn-loop",
    ] {
        if headers.contains_key(name) {
            return false;
        }
    }
    if let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) {
        if host_is_public_tunnel(host) {
            return false;
        }
    }
    true
}

async fn http_handler(
    State(state): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    method: Method,
    uri: axum::http::Uri,
    headers: HeaderMap,
) -> Response {
    let _ = method;
    let path = uri.path().to_string();
    let query: HashMap<String, String> = uri
        .query()
        .map(|q| {
            serde_urlencoded::from_str::<HashMap<String, String>>(q).unwrap_or_default()
        })
        .unwrap_or_default();
    if path == "/auth" {
        if !state.auth.enabled() {
            return json_response(StatusCode::OK, &json!({"ok": true, "auth": false}), &[]);
        }
        let pass = headers.get("x-password").and_then(|v| v.to_str().ok());
        let tok = headers.get("x-token").and_then(|v| v.to_str().ok());
        if !(state.auth.check_password(pass) || state.auth.check_link_token(tok)) {
            log("AUTH", "tentative de connexion refusée");
            return json_response(
                StatusCode::UNAUTHORIZED,
                &json!({"error": "mot de passe incorrect"}),
                &[],
            );
        }
        let token = state.auth.create_session();
        log("AUTH", "connexion réussie");
        let cookie = state.auth.cookie_header(&token);
        return json_response(
            StatusCode::OK,
            &json!({"ok": true, "auth": true}),
            &[("Set-Cookie".to_string(), cookie)],
        );
    }
    if path == "/logout" {
        let tok = auth_cookie_token(&headers);
        state.auth.revoke(tok.as_deref());
        return json_response(
            StatusCode::OK,
            &json!({"ok": true}),
            &[("Set-Cookie".to_string(), state.auth.clear_cookie_header())],
        );
    }
    if !state.is_authenticated(&headers) {
        if path == "/" || path == "/login" || path == "/login.html" {
            return serve_static(&state.web_dir, "/login.html");
        }
        if path == "/ws" {
            return json_response(
                StatusCode::UNAUTHORIZED,
                &json!({"error": "authentification requise"}),
                &[],
            );
        }
        if path.starts_with("/api/") {
            return json_response(
                StatusCode::UNAUTHORIZED,
                &json!({"error": "authentification requise"}),
                &[],
            );
        }
        return (StatusCode::UNAUTHORIZED, "authentication required").into_response();
    }
    if path == "/api/client-profile" {
        let key = query.get("key").map(|s| s.trim().to_string()).unwrap_or_default();
        let valid_key = (8..=80).contains(&key.len())
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !valid_key {
            return json_response(
                StatusCode::BAD_REQUEST,
                &json!({"error": "clé client invalide"}),
                &[],
            );
        }
        let prof_file = state.cache_dir.join("client-profiles.json");
        let mut updated_profile: Option<Value> = None;
        if query.contains_key("pc_name") || query.contains_key("station_id") {
            let raw_pc = query.get("pc_name").cloned().unwrap_or_default();
            let raw_sid = query.get("station_id").cloned().unwrap_or_default();
            let pc: String = raw_pc
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .trim()
                .chars()
                .take(32)
                .collect();
            let sid = raw_sid.trim().to_string();
            let valid_sid = (4..=64).contains(&sid.len())
                && sid
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            if pc.is_empty() || !valid_sid {
                return json_response(
                    StatusCode::BAD_REQUEST,
                    &json!({"error": "profil client invalide"}),
                    &[],
                );
            }
            updated_profile = Some(client_profile_save(&prof_file, &key, &pc, &sid));
        }
        if let Some(raw_stats) = query.get("stream_stats") {
            let val = match raw_stats.trim() {
                "1" | "true" => true,
                "0" | "false" => false,
                _ => {
                    return json_response(
                        StatusCode::BAD_REQUEST,
                        &json!({"error": "stream_stats invalide (0 ou 1 attendu)"}),
                        &[],
                    )
                }
            };
            updated_profile = Some(client_profile_set_stream_stats(&prof_file, &key, val));
        }
        if let Some(profile) = updated_profile {
            return json_response(
                StatusCode::OK,
                &json!({"ok": true, "profile": profile}),
                &[],
            );
        }
        let profile = client_profile_get(&prof_file, &key);
        return json_response(StatusCode::OK, &json!({"profile": profile}), &[]);
    }
    if path == "/api/games" {
        match tokio::task::spawn_blocking(gamelist::list_games_value).await {
            Ok(payload) => return json_response(StatusCode::OK, &payload, &[]),
            Err(e) => {
                log("GAMES", &format!("erreur liste des jeux: {}", e));
                return json_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &json!({"error": e.to_string()}),
                    &[],
                );
            }
        }
    }
    if path == "/api/game-icon" {
        let raw_path = query.get("path").cloned().unwrap_or_default();
        let data = tokio::task::spawn_blocking(move || gamelist::game_icon(&raw_path))
            .await
            .ok()
            .flatten();
        if let Some(png) = data {
            let mut headers = HeaderMap::new();
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
            headers.insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=3600"),
            );
            return (StatusCode::OK, headers, Body::from(png)).into_response();
        }
        return (StatusCode::NOT_FOUND, "no icon").into_response();
    }
    let can_control_tunnel = tunnel_control_allowed(peer.ip(), &headers);
    if path == "/api/status" {
        return json_response(StatusCode::OK, &state.status_json(can_control_tunnel), &[]);
    }
    if path == "/api/tunnel/restart" {
        if !can_control_tunnel {
            log(
                "TUNNEL",
                &format!(
                    "relance tunnel refusée depuis {} : réservée aux clients locaux/Tailscale",
                    peer.ip()
                ),
            );
            return json_response(
                StatusCode::FORBIDDEN,
                &json!({
                    "error": "changement de tunnel réservé aux clients locaux/Tailscale"
                }),
                &[],
            );
        }
        if method != Method::POST {
            return json_response(
                StatusCode::METHOD_NOT_ALLOWED,
                &json!({"error": "POST requis"}),
                &[],
            );
        }
        let confirm_raw = query
            .get("confirm")
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default();
        let confirmed = matches!(confirm_raw.as_str(), "1" | "true" | "yes" | "oui");
        if !confirmed {
            log(
                "TUNNEL",
                "relance tunnel refusée : confirmation explicite requise",
            );
            return json_response(
                StatusCode::BAD_REQUEST,
                &json!({
                    "error": "confirmation explicite requise (confirm=1)",
                    "requires_confirmation": true
                }),
                &[],
            );
        }
        let Some(tunnel) = state.tunnel.get() else {
            return json_response(
                StatusCode::SERVICE_UNAVAILABLE,
                &json!({"error": "gestionnaire de tunnel indisponible"}),
                &[],
            );
        };
        match tunnel.restart_current(true) {
            Ok(()) => {
                return json_response(
                    StatusCode::OK,
                    &json!({"ok": true, "tunnel": state.tunnel_json(can_control_tunnel)}),
                    &[],
                );
            }
            Err(e) => {
                log("TUNNEL", &format!("relance tunnel refusée : {}", e));
                return json_response(
                    StatusCode::BAD_REQUEST,
                    &json!({"error": e}),
                    &[],
                );
            }
        }
    }
    if path == "/api/tunnel/autostart" {
        if !can_control_tunnel {
            log(
                "TUNNEL",
                &format!(
                    "réglage tunnel au démarrage refusé depuis {} : réservé aux clients locaux/Tailscale",
                    peer.ip()
                ),
            );
            return json_response(
                StatusCode::FORBIDDEN,
                &json!({
                    "error": "réglage du tunnel réservé aux clients locaux/Tailscale"
                }),
                &[],
            );
        }
        if method != Method::POST {
            return json_response(
                StatusCode::METHOD_NOT_ALLOWED,
                &json!({"error": "POST requis"}),
                &[],
            );
        }
        let enabled = match query
            .get("enabled")
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default()
            .as_str()
        {
            "1" | "true" | "yes" | "on" | "oui" => true,
            "0" | "false" | "no" | "off" | "non" => false,
            _ => {
                return json_response(
                    StatusCode::BAD_REQUEST,
                    &json!({"error": "enabled=1 ou enabled=0 requis"}),
                    &[],
                )
            }
        };
        let confirm_raw = query
            .get("confirm")
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default();
        let confirmed = matches!(confirm_raw.as_str(), "1" | "true" | "yes" | "oui");
        if !confirmed {
            log(
                "TUNNEL",
                "réglage tunnel au démarrage refusé : confirmation explicite requise",
            );
            return json_response(
                StatusCode::BAD_REQUEST,
                &json!({
                    "error": "confirmation explicite requise (confirm=1)",
                    "requires_confirmation": true
                }),
                &[],
            );
        }
        let Some(tunnel) = state.tunnel.get() else {
            return json_response(
                StatusCode::SERVICE_UNAVAILABLE,
                &json!({"error": "gestionnaire de tunnel indisponible"}),
                &[],
            );
        };
        match tunnel.set_autostart(enabled, true) {
            Ok(()) => {
                return json_response(
                    StatusCode::OK,
                    &json!({"ok": true, "tunnel": state.tunnel_json(can_control_tunnel)}),
                    &[],
                );
            }
            Err(e) => {
                log(
                    "TUNNEL",
                    &format!("réglage tunnel au démarrage refusé : {}", e),
                );
                return json_response(StatusCode::BAD_REQUEST, &json!({"error": e}), &[]);
            }
        }
    }
    if path == "/api/tunnel/provider" {
        if !can_control_tunnel {
            log(
                "TUNNEL",
                &format!(
                    "commande tunnel refusée depuis {} : réservée aux clients locaux/Tailscale",
                    peer.ip()
                ),
            );
            return json_response(
                StatusCode::FORBIDDEN,
                &json!({
                    "error": "changement de tunnel réservé aux clients locaux/Tailscale"
                }),
                &[],
            );
        }
        if method != Method::POST {
            return json_response(
                StatusCode::METHOD_NOT_ALLOWED,
                &json!({"error": "POST requis"}),
                &[],
            );
        }
        let provider = query
            .get("provider")
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default();
        let confirm_raw = query
            .get("confirm")
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default();
        let confirmed = matches!(confirm_raw.as_str(), "1" | "true" | "yes" | "oui");
        if !confirmed {
            log(
                "TUNNEL",
                &format!(
                    "bascule vers '{}' refusée : confirmation explicite requise",
                    provider
                ),
            );
            return json_response(
                StatusCode::BAD_REQUEST,
                &json!({
                    "error": "confirmation explicite requise (confirm=1)",
                    "requires_confirmation": true
                }),
                &[],
            );
        }
        let Some(tunnel) = state.tunnel.get() else {
            return json_response(
                StatusCode::SERVICE_UNAVAILABLE,
                &json!({"error": "gestionnaire de tunnel indisponible"}),
                &[],
            );
        };
        match tunnel.request_provider(&provider, true) {
            Ok(()) => {
                return json_response(
                    StatusCode::OK,
                    &json!({"ok": true, "tunnel": state.tunnel_json(can_control_tunnel)}),
                    &[],
                );
            }
            Err(e) => {
                log("TUNNEL", &format!("bascule vers '{}' refusée : {}", provider, e));
                return json_response(
                    StatusCode::BAD_REQUEST,
                    &json!({"error": e}),
                    &[],
                );
            }
        }
    }
    if path == "/api/transport" {
        return json_response(
            StatusCode::OK,
            &json!({"transport": "ws", "transports": ["ws"]}),
            &[],
        );
    }
    if path == "/login" || path == "/login.html" {
        return serve_static(&state.web_dir, "/login.html");
    }
    if path == "/" {
        return serve_static(&state.web_dir, "/index.html");
    }
    serve_static(&state.web_dir, &path)
}

fn serve_static(web_dir: &Path, path: &str) -> Response {
    let rel = path.trim_start_matches('/');
    if rel.contains("..") {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    let target = web_dir.join(rel);
    let Ok(data) = fs::read(&target) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    let mime = match target.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    };
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    (StatusCode::OK, headers, Body::from(data)).into_response()
}

fn client_profiles_load(path: &Path) -> serde_json::Map<String, Value> {
    fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn client_profile_get(path: &Path, key: &str) -> Option<Value> {
    let data = client_profiles_load(path);
    let entry = data.get(key)?;
    let mut out = serde_json::Map::new();
    if let Some(pc) = entry.get("pc_name").and_then(|v| v.as_str()) {
        out.insert("pc_name".to_string(), json!(pc));
    }
    if let Some(sid) = entry.get("station_id").and_then(|v| v.as_str()) {
        out.insert("station_id".to_string(), json!(sid));
    }
    if let Some(stats) = entry.get("stream_stats").and_then(|v| v.as_bool()) {
        out.insert("stream_stats".to_string(), json!(stats));
    }
    if out.is_empty() {
        None
    } else {
        Some(Value::Object(out))
    }
}

fn client_profiles_store(path: &Path, mut data: serde_json::Map<String, Value>) {
    if data.len() > 200 {
        let mut entries: Vec<(String, f64)> = data
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    v.get("updated").and_then(|x| x.as_f64()).unwrap_or(0.0),
                )
            })
            .collect();
        entries.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        let remove = data.len() - 200;
        for (k, _) in entries.into_iter().take(remove) {
            data.remove(&k);
        }
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = PathBuf::from(format!("{}.tmp", path.to_string_lossy()));
    if let Ok(text) = serde_json::to_string(&Value::Object(data)) {
        if fs::write(&tmp, text).is_ok() {
            let _ = fs::rename(&tmp, path);
        }
    }
}

fn client_profile_save(path: &Path, key: &str, pc: &str, sid: &str) -> Value {
    let mut data = client_profiles_load(path);
    let mut entry = data
        .get(key)
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    entry.insert("pc_name".to_string(), json!(pc));
    entry.insert("station_id".to_string(), json!(sid));
    entry.insert("updated".to_string(), json!(crate::util::now_epoch()));
    data.insert(key.to_string(), Value::Object(entry));
    client_profiles_store(path, data);
    client_profile_get(path, key).unwrap_or_else(|| json!({"pc_name": pc, "station_id": sid}))
}

fn client_profile_set_stream_stats(path: &Path, key: &str, enabled: bool) -> Value {
    let mut data = client_profiles_load(path);
    let mut entry = data
        .get(key)
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    entry.insert("stream_stats".to_string(), json!(enabled));
    entry.insert("updated".to_string(), json!(crate::util::now_epoch()));
    data.insert(key.to_string(), Value::Object(entry));
    client_profiles_store(path, data);
    client_profile_get(path, key).unwrap_or_else(|| json!({"stream_stats": enabled}))
}

// ---------- WebSocket session ----------

struct SessionLocal {
    id: u64,
    sid: String,
    chat_user: String,
    pc_name: Option<String>,
    station_id: Option<String>,
    quality: Arc<Mutex<SessionQuality>>,
    ctl: Arc<VideoCtl>,
    flow_notify: Arc<Notify>,
}

fn text_msg(s: String) -> Message {
    Message::Text(s.into())
}

async fn handle_ws(socket: WebSocket, state: Arc<AppState>, split_audio: bool) {
    let (mut sink, mut stream) = socket.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<OutMsg>();
    let video_backlog = Arc::new(Mutex::new(VideoBacklog::new()));
    let video_notify = Arc::new(Notify::new());
    let (close_tx, mut close_rx) = watch::channel(false);
    let id = state.hub.next_id();
    let sid = token_urlsafe(8);
    let default_user = state.next_player_name();
    let initial_mode = state
        .manager
        .get()
        .map(|m| m.current_settings().quality)
        .unwrap_or_else(|| DEFAULT_QUALITY.to_string());
    let quality = Arc::new(Mutex::new(SessionQuality::from_mode(&initial_mode)));
    let ctl = Arc::new(VideoCtl::new(&quality.lock().unwrap()));
    let entry = SessionEntry {
        tx: out_tx.clone(),
        close_tx: close_tx.clone(),
        quality: quality.clone(),
        ctl: ctl.clone(),
        station_id: None,
        pc_name: None,
        chat_user: default_user.clone(),
        audio_only: false,
        pair_sid: None,
    };
    state.hub.register(id, entry);
    state.cancel_idle_stop();
    log(
        "WS",
        &format!("navigateur connecté (total {})", state.hub.count()),
    );

    let video_writer = video_backlog.clone();
    let notify_writer = video_notify.clone();
    let ctl_writer = ctl.clone();
    let hub_writer = state.hub.clone();
    let sid_writer = sid.clone();
    let writer = tokio::spawn(async move {
        let mut drops_sent: u64 = 0;
        let mut last_drop_notice = Instant::now() - Duration::from_secs(1);
        // Âge à partir duquel une trame en attente est signalée comme pression
        // de file (dès 50 ms) pour geler la montée Auto sans attendre la
        // saturation. La page ne baisse le débit (et n'émet donc l'image clé
        // IDR transitoire de l'encodeur) qu'au-delà de 100 ms (`pressure_ms`),
        // ce qui évite les baisses sur la simple gigue TCP/QUIC du tunnel.
        const PRESSURE_MIN_AGE_MS: u64 = 50;
        // Octets envoyés jusqu'à l'image clé : tant qu'elle n'est pas
        // acquittée, la fenêtre pleine est transitoire (clé plus grosse que
        // la fenêtre) et ne doit pas être signalée comme saturation du lien.
        let mut key_guard_bytes: Option<u64> = None;
        loop {
            let mut stop = false;
            // Priorité aux messages déjà prêts (audio, contrôle, chat, manette).
            loop {
                match out_rx.try_recv() {
                    Ok(OutMsg::Text(s)) => {
                        if sink.send(text_msg(s)).await.is_err() {
                            stop = true;
                            break;
                        }
                    }
                    Ok(OutMsg::Binary(b)) => {
                        if stale_audio_packet(&b, now_ms()) {
                            continue;
                        }
                        if sink.send(Message::Binary(b.into())).await.is_err() {
                            stop = true;
                            break;
                        }
                    }
                    Ok(OutMsg::Close) => {
                        let _ = sink.send(Message::Close(None)).await;
                        stop = true;
                        break;
                    }
                    Err(mpsc::error::TryRecvError::Empty) => break,
                    Err(mpsc::error::TryRecvError::Disconnected) => {
                        stop = true;
                        break;
                    }
                }
            }
            if stop {
                break;
            }
            let now_i = Instant::now();
            let rtt_ms = ctl_writer.client_rtt_ms.load(Ordering::SeqCst);
            let window = video_inflight_window(
                ctl_writer.bitrate.load(Ordering::SeqCst),
                if rtt_ms > 0 { Some(rtt_ms) } else { None },
            );
            let inflight = ctl_writer.inflight_video_bytes();
            let ack_seen = ctl_writer.ack_seen.load(Ordering::SeqCst);
            let (drop_total, queued, oldest_age_ms) = {
                let b = video_writer.lock().unwrap();
                (
                    b.dropped_frames,
                    b.items.len(),
                    b.items
                        .front()
                        .map(|it| it.created.elapsed().as_millis() as u64)
                        .unwrap_or(0),
                )
            };
            let drop_delta = drop_total.saturating_sub(drops_sent);
            if let Some(guard) = key_guard_bytes {
                if ctl_writer.video_bytes_acked.load(Ordering::SeqCst) >= guard {
                    key_guard_bytes = None;
                }
            }
            // Pression = une trame attend depuis >= 100 ms (la file vieillit,
            // la latence s'accumule) ; un simple passage d'une trame ou une
            // image clé en vol (key_guard) ne déclenche rien.
            let pressure_now =
                ack_seen && queued > 0 && oldest_age_ms >= PRESSURE_MIN_AGE_MS && key_guard_bytes.is_none();
            let pressure_ms = if pressure_now { oldest_age_ms } else { 0 };
            // Informe la page des pertes/ralentissements (auto) au plus toutes
            // les 50 ms : la page baisse alors le débit avant l'engorgement.
            // `pressure_ms` = âge de la plus ancienne trame en attente : la page
            // distingue une vraie saturation (tunnel/4G) d'une image clé en vol.
            // Le message part sur le canal audio dédié quand il existe : sur la
            // WS vidéo saturée il attendrait derrière les octets vidéo (HOL TCP)
            // et arriverait trop tard pour éviter la purge de la file.
            if (drop_delta > 0 || pressure_now)
                && now_i.duration_since(last_drop_notice) >= Duration::from_millis(50)
            {
                last_drop_notice = now_i;
                let msg = json!({
                    "t": "video_drop",
                    "count": drop_delta,
                    "pressure": pressure_now,
                    "pressure_ms": pressure_ms,
                });
                let text = msg.to_string();
                if !hub_writer.send_audio_for(&sid_writer, text.clone())
                    && sink.send(text_msg(text)).await.is_err()
                {
                    break;
                }
                if drop_delta > 0 {
                    drops_sent = drop_total;
                }
            }
            let can_send_video = video_can_send(ack_seen, inflight, window);
            if can_send_video {
                let next_video = video_writer.lock().unwrap().items.pop_front();
                if let Some(item) = next_video {
                    // Compter la trame dès sa prise en charge : l'audio qui
                    // suit ne doit jamais attendre plus que cette fenêtre.
                    ctl_writer
                        .video_bytes_sent
                        .fetch_add(item.packet.len() as u64, Ordering::SeqCst);
                    if item.key {
                        key_guard_bytes = Some(ctl_writer.video_bytes_sent.load(Ordering::SeqCst));
                    }
                    if let Some(init) = item.init {
                        if sink.send(text_msg(init)).await.is_err() {
                            stop = true;
                        }
                    }
                    if !stop
                        && sink.send(Message::Binary(item.packet.into())).await.is_err()
                    {
                        stop = true;
                    }
                    if stop {
                        break;
                    }
                    continue;
                }
            }
            tokio::select! {
                msg = out_rx.recv() => {
                    match msg {
                        Some(OutMsg::Text(s)) => {
                            if sink.send(text_msg(s)).await.is_err() { break; }
                        }
                        Some(OutMsg::Binary(b)) => {
                            if stale_audio_packet(&b, now_ms()) {
                                continue;
                            }
                            if sink.send(Message::Binary(b.into())).await.is_err() { break; }
                        }
                        Some(OutMsg::Close) | None => {
                            let _ = sink.send(Message::Close(None)).await;
                            break;
                        }
                    }
                }
                _ = notify_writer.notified() => {}
            }
        }
    });

    // métadonnées initiales
    if let Some(mgr) = state.manager.get() {
        let mut status = mgr.status();
        if let Some(obj) = status.as_object_mut() {
            obj.insert("t".to_string(), json!("game"));
            if let Ok(text) = serde_json::to_string(&status) {
                let _ = out_tx.send(OutMsg::Text(text));
            }
        }
    }
    if quality.lock().unwrap().mode == "auto" {
        let val = quality.lock().unwrap().to_json();
        let _ = out_tx.send(OutMsg::Text(serde_json::to_string(&val).unwrap_or_default()));
    }
    let welcome = json!({
        "t": "chat",
        "kind": "welcome",
        "id": sid,
        "you": default_user,
        "history": state.history(),
        "audio": if split_audio { "split" } else { "inline" },
    });
    let _ = out_tx.send(OutMsg::Text(serde_json::to_string(&welcome).unwrap_or_default()));
    let roster = state.gamepad.lock().unwrap().roster();
    let _ = out_tx.send(OutMsg::Text(
        serde_json::to_string(&json!({"t": "roster", "pads": roster})).unwrap_or_default(),
    ));
    if !split_audio && state.live.audio_enabled.load(Ordering::SeqCst) {
        let audio_init = json!({
            "t": "audio_init",
            "codec": "opus",
            "sampleRate": AUDIO_RATE,
            "channels": AUDIO_CHANNELS,
            "frameMs": 10,
        });
        let _ = out_tx.send(OutMsg::Text(
            serde_json::to_string(&audio_init).unwrap_or_default(),
        ));
    }

    // tâche vidéo (thread dédié, encodeur GStreamer par session)
    {
        let live = state.live.clone();
        let video_v = video_backlog.clone();
        let notify_v = video_notify.clone();
        let ctl_v = ctl.clone();
        let q_v = quality.clone();
        std::thread::spawn(move || {
            video_session_thread(live, video_v, notify_v, ctl_v, q_v);
        });
    }
    // tâche audio (sauf si la page utilise un canal audio WebSocket dédié :
    // l'audio ne partage plus le socket TCP de la vidéo, donc une saturation
    // vidéo (file TCP, tunnel) ne retarde ni ne coupe jamais le son)
    let audio_abort = if split_audio {
        None
    } else {
        let live = state.live.clone();
        let out_a = out_tx.clone();
        let ctl_a = ctl.clone();
        let handle = tokio::spawn(async move {
            audio_session_task(live, out_a, ctl_a).await;
        });
        Some(handle.abort_handle())
    };

    let mut sess = SessionLocal {
        id,
        sid: sid.clone(),
        chat_user: default_user.clone(),
        pc_name: None,
        station_id: None,
        quality: quality.clone(),
        ctl: ctl.clone(),
        flow_notify: video_notify.clone(),
    };

    loop {
        tokio::select! {
            biased;
            changed = close_rx.changed() => {
                if changed.is_err() || *close_rx.borrow() {
                    break;
                }
            }
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let txt = text.to_string();
                        let stop = handle_ws_text(&state, &mut sess, &out_tx, &txt).await;
                        if stop { break; }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }

    ctl.closed.store(true, Ordering::SeqCst);
    if let Some(ab) = audio_abort {
        ab.abort();
    }
    state.hub.unregister(id);
    state.hub.close_audio_for(&sid);
    // retire le poste s'il n'a plus de session
    let station_for_cleanup = sess.station_id.clone();
    if let Some(st) = station_for_cleanup {
        if !state.hub.has_station(&st, id) {
            let roster = state.gamepad.lock().unwrap().remove_station(&st);
            state.hub.broadcast_json(&json!({"t": "roster", "pads": roster}));
        }
    }
    state.refresh_idle_stop();
    if let Some(mgr) = state.manager.get() {
        mgr.release_input();
    }
    if state.hub.count() > 0 {
        if let Some(msg) = state.add_chat_message(
            "Système",
            Some(&json!(format!("{} a quitté le chat", sess.chat_user))),
            None,
            true,
        ) {
            let mut v = msg;
            if let Some(obj) = v.as_object_mut() {
                obj.insert("t".into(), json!("chat"));
                obj.insert("kind".into(), json!("message"));
            }
            state.hub.broadcast_json(&v);
        }
    } else {
        state.gamepad.lock().unwrap().reset(None);
    }
    let _ = out_tx.send(OutMsg::Close);
    let _ = tokio::time::timeout(Duration::from_secs(1), writer).await;
    log("WS", "navigateur déconnecté");
}

/// WebSocket audio dédiée (`/ws?audio=1&sid=...`) : n'envoie que
/// `audio_init` et les paquets Opus de CE spectateur, sur son propre socket
/// TCP. Découple totalement l'audio de la file vidéo (head-of-line blocking) :
/// même quand le lien sature et que la vidéo est retenue, le son continue.
async fn handle_ws_audio(socket: WebSocket, state: Arc<AppState>, sid: Option<String>) {
    let (mut sink, mut stream) = socket.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<OutMsg>();
    let (close_tx, mut close_rx) = watch::channel(false);
    let id = state.hub.next_id();
    let quality = SessionQuality::from_mode(DEFAULT_QUALITY);
    let ctl = Arc::new(VideoCtl::new(&quality));
    state.hub.register(
        id,
        SessionEntry {
            tx: out_tx.clone(),
            close_tx: close_tx.clone(),
            quality: Arc::new(Mutex::new(quality)),
            ctl: ctl.clone(),
            station_id: None,
            pc_name: None,
            chat_user: String::new(),
            audio_only: true,
            pair_sid: sid,
        },
    );
    let writer = tokio::spawn(async move {
        loop {
            match out_rx.recv().await {
                Some(OutMsg::Binary(b)) => {
                    if sink.send(Message::Binary(b.into())).await.is_err() {
                        break;
                    }
                }
                Some(OutMsg::Text(s)) => {
                    if sink.send(text_msg(s)).await.is_err() {
                        break;
                    }
                }
                Some(OutMsg::Close) | None => {
                    let _ = sink.send(Message::Close(None)).await;
                    break;
                }
            }
        }
    });
    if state.live.audio_enabled.load(Ordering::SeqCst) {
        let audio_init = json!({
            "t": "audio_init",
            "codec": "opus",
            "sampleRate": AUDIO_RATE,
            "channels": AUDIO_CHANNELS,
            "frameMs": 10,
        });
        let _ = out_tx.send(OutMsg::Text(
            serde_json::to_string(&audio_init).unwrap_or_default(),
        ));
    }
    let audio_handle = {
        let live = state.live.clone();
        let out_a = out_tx.clone();
        let ctl_a = ctl.clone();
        tokio::spawn(async move {
            audio_session_task(live, out_a, ctl_a).await;
        })
    };
    loop {
        tokio::select! {
            biased;
            changed = close_rx.changed() => {
                if changed.is_err() || *close_rx.borrow() {
                    break;
                }
            }
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let Ok(msg) = serde_json::from_str::<Value>(&text) else { continue; };
                        let typ = msg
                            .get("type")
                            .and_then(|v| v.as_str())
                            .or_else(|| msg.get("t").and_then(|v| v.as_str()))
                            .unwrap_or("");
                        match typ {
                            "audio" => {
                                let enabled = msg
                                    .get("enabled")
                                    .and_then(|v| v.as_bool())
                                    .unwrap_or(true);
                                let was = ctl.audio_enabled.swap(enabled, Ordering::SeqCst);
                                if was != enabled {
                                    log(
                                        "WS",
                                        &format!(
                                            "audio {} (canal audio)",
                                            if enabled {
                                                "réactivé — envoi Opus repris"
                                            } else {
                                                "coupé — plus d'encodage ni d'envoi Opus"
                                            }
                                        ),
                                    );
                                }
                            }
                            "ws_ping" => {
                                let t0 = msg.get("t0").cloned().unwrap_or(Value::Null);
                                send_json(
                                    &out_tx,
                                    &json!({"t": "ws_pong", "t0": t0, "ts": now_ms()}),
                                );
                            }
                            _ => {}
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
    ctl.closed.store(true, Ordering::SeqCst);
    audio_handle.abort();
    state.hub.unregister(id);
    let _ = out_tx.send(OutMsg::Close);
    let _ = tokio::time::timeout(Duration::from_secs(1), writer).await;
}

fn video_session_thread(
    live: Arc<LiveSource>,
    video: Arc<Mutex<VideoBacklog>>,
    notify: Arc<Notify>,
    ctl: Arc<VideoCtl>,
    quality: Arc<Mutex<SessionQuality>>,
) {
    let mut seen_gen = 0u64;
    loop {
        if ctl.closed.load(Ordering::SeqCst) {
            break;
        }
        let Some((gen, current)) = live.wait_change(seen_gen, &ctl.closed) else {
            break;
        };
        seen_gen = gen;
        let Some(src) = current else { continue };
        run_encoder_for_source(&src, gen, &live, &video, &notify, &ctl, &quality);
    }
}

fn run_encoder_for_source(
    src: &Arc<CaptureSource>,
    gen: u64,
    live: &Arc<LiveSource>,
    video: &Arc<Mutex<VideoBacklog>>,
    notify: &Arc<Notify>,
    ctl: &Arc<VideoCtl>,
    quality: &Arc<Mutex<SessionQuality>>,
) {
    let mut child: Option<std::process::Child> = None;
    let mut reader: Option<std::thread::JoinHandle<()>> = None;
    let mut cur_w = 0u32;
    let mut cur_h = 0u32;
    let mut cur_fps = 0u32;
    let mut cur_bitrate = 0u32;
    let mut last_bitrate_cmd: Option<Instant> = None;

    let cleanup = |child: &mut Option<std::process::Child>,
                   reader: &mut Option<std::thread::JoinHandle<()>>| {
        if let Some(mut ch) = child.take() {
            crate::media::kill_encoder(&mut ch);
        }
        if let Some(t) = reader.take() {
            let _ = t.join();
        }
    };

    loop {
        if ctl.closed.load(Ordering::SeqCst) || src.is_stopped() || live.current_gen() != gen {
            break;
        }
        let (scale, bitrate, stream_cap, stream_fps) = {
            let q = quality.lock().unwrap();
            (q.scale, q.bitrate, q.stream_cap.clone(), q.stream_fps)
        };
        let (base_w, base_h) = cap_output_size(src.width, src.height, stream_cap.as_deref());
        let (out_w, out_h) = out_dims_for_scale(base_w, base_h, scale);
        let eff_fps = effective_stream_fps(src.fps, stream_fps);
        let force_key = ctl.force_key.swap(false, Ordering::SeqCst);
        // L'encodeur n'est créé qu'une fois par source (jeu) : changer de
        // résolution, de cadence ou de débit passe par des commandes au helper
        // GStreamer, jamais par un redémarrage de pipewiresrc (gamescope 3.17
        // crashe dans paint_pipewire sur déconnexion PipeWire à chaud).
        if child.is_none() {
            let cfg = EncoderConfig {
                width: src.width,
                height: src.height,
                fps: eff_fps,
                out_w,
                out_h,
                bitrate,
            };
            match crate::media::spawn_video_encoder_direct(&cfg, src.node_id, src.fps) {
                Ok(mut ch) => {
                    let stdout = ch.stdout.take();
                    if let Some(stdout) = stdout {
                        let video_r = video.clone();
                        let notify_r = notify.clone();
                        let ctl_r = ctl.clone();
                        reader = Some(std::thread::spawn(move || {
                            encoder_reader(stdout, video_r, notify_r, ctl_r);
                        }));
                        child = Some(ch);
                        cur_w = out_w;
                        cur_h = out_h;
                        cur_fps = eff_fps;
                        cur_bitrate = bitrate;
                    } else {
                        crate::media::kill_encoder(&mut ch);
                        std::thread::sleep(Duration::from_millis(200));
                        continue;
                    }
                }
                Err(e) => {
                    log("WS", &format!("flux vidéo interrompu: {}", e));
                    std::thread::sleep(Duration::from_millis(200));
                    continue;
                }
            }
        }
        // Encodeur mort : on recrée le pipeline (cas fatal rare). Sinon on
        // pilote les réglages à chaud par commandes stdin du helper.
        if let Some(ch) = child.as_mut() {
            if let Ok(Some(_)) = ch.try_wait() {
                cleanup(&mut child, &mut reader);
                std::thread::sleep(Duration::from_millis(30));
                continue;
            }
        }
        let mut cmd_failed = false;
        if out_w != cur_w || out_h != cur_h {
            let cmd = format!("scale {} {}\n", out_w, out_h);
            if send_encoder_command(&mut child, &cmd) {
                cur_w = out_w;
                cur_h = out_h;
            } else {
                cmd_failed = true;
            }
        }
        if !cmd_failed && eff_fps != cur_fps {
            let cmd = format!("fps {}\n", eff_fps);
            if send_encoder_command(&mut child, &cmd) {
                cur_fps = eff_fps;
            } else {
                cmd_failed = true;
            }
        }
        if !cmd_failed
            && bitrate_command_due(
                cur_bitrate,
                bitrate,
                last_bitrate_cmd.map(|t| t.elapsed()),
            )
        {
            let kbps = (bitrate / 1000).max(1);
            let cmd = format!("bitrate {}\n", kbps);
            let decreasing = bitrate < cur_bitrate;
            if send_encoder_command(&mut child, &cmd) {
                cur_bitrate = bitrate;
                last_bitrate_cmd = Some(Instant::now());
                // Ne pas purger la file avant l'IDR : le changement de débit
                // fait émettre à vah264enc une image clé au plus vite, qui
                // remplacera d'elle-même les deltas encore en file
                // (`push_frame(key)` vide la file) ; vider avant créait un
                // trou de 5 trames (~80 ms) qui s'ajoutait au transfert de la
                // clé (214 ms mesurés au 17:04:03 le 26/12).
                if decreasing {
                    log(
                        "QUALITE",
                        &format!("encodeur débit={} kbit/s (baisse)", kbps),
                    );
                } else {
                    log("QUALITE", &format!("encodeur débit={} kbit/s", kbps));
                }
            } else {
                cmd_failed = true;
            }
        }
        // Demande d'image clé : commande au helper GStreamer persistant
        // (force-key-unit) au lieu de redémarrer l'encodeur/PipeWire.
        if !cmd_failed && force_key {
            if !send_encoder_command(&mut child, "key\n") {
                cmd_failed = true;
            }
        }
        if cmd_failed && child.is_some() {
            cleanup(&mut child, &mut reader);
            std::thread::sleep(Duration::from_millis(30));
            continue;
        }
        std::thread::sleep(ENCODER_POLL_INTERVAL);
    }
    cleanup(&mut child, &mut reader);
}

fn send_encoder_command(child: &mut Option<std::process::Child>, cmd: &str) -> bool {
    use std::io::Write;
    match child.as_mut().and_then(|ch| ch.stdin.as_mut()) {
        Some(stdin) => stdin
            .write_all(cmd.as_bytes())
            .and_then(|_| stdin.flush())
            .is_ok(),
        None => false,
    }
}

/// Espacement et seuil des changements de débit à chaud : chaque commande
/// `bitrate` à vah264enc fait émettre une grosse trame transitoire (~6–8
/// trames de débit, mesuré 39–42 Ko au lieu de 5–8 Ko à 640×360, et un IDR
/// client à 1080p) ; sur tunnel cette rafale ajoute ~0,2 s de file et se voit
/// comme un micro-ralentissement. Les baisses (sécurité/congestion) restent
/// immédiates ; les hausses < 10 % sont ignorées tant qu'elles ne cumulent
/// pas 10 %, et les hausses sont espacées d'au moins 3 s (montée Auto en
/// ~4 IDR au lieu de ~10, moins de rafales en mouvement).
const BITRATE_UP_MIN_RATIO: f64 = 0.10;
const BITRATE_UP_MIN_INTERVAL: Duration = Duration::from_secs(3);

fn bitrate_command_due(current: u32, next: u32, since_last_cmd: Option<Duration>) -> bool {
    if next == current {
        return false;
    }
    if next < current {
        return true;
    }
    let ratio = (next - current) as f64 / current.max(1) as f64;
    if ratio < BITRATE_UP_MIN_RATIO {
        return false;
    }
    since_last_cmd
        .map(|d| d >= BITRATE_UP_MIN_INTERVAL)
        .unwrap_or(true)
}

fn effective_stream_fps(source_fps: u32, cap: Option<u32>) -> u32 {
    match cap {
        Some(f) if f > 0 && f < source_fps => f,
        _ => source_fps,
    }
}

fn encoder_reader(
    stdout: std::process::ChildStdout,
    video: Arc<Mutex<VideoBacklog>>,
    notify: Arc<Notify>,
    ctl: Arc<VideoCtl>,
) {
    use std::io::Read;
    let mut reader = stdout;
    let mut au_parser = H264AuParser::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut buf = [0u8; 16384];
    let mut init_key: Option<(String, u32, u32)> = None;
    // Télémétrie de taille des trames (pic de trame P = saccade sur lien
    // tunnel sans tampon de gigue) : résumé toutes les 5 s + trame non clé
    // volumineuse loguée (au plus 1/s) pour corréler avec STUTTER.
    let mut stat_since = Instant::now();
    let mut stat_frames = 0u32;
    let mut stat_bytes = 0u64;
    let mut stat_max = 0usize;
    let mut last_big_log = Instant::now() - Duration::from_secs(2);
    let mut stats_enabled = false;
    loop {
        if ctl.closed.load(Ordering::SeqCst) {
            break;
        }
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        pending.extend_from_slice(&buf[..n]);
        while let Some(part) = MultipartAuFramer::next_part(&mut pending) {
            let au = au_parser.parse(part);
            if au.key {
                if let (Some(sps), Some(pps)) = (&au.sps, &au.pps) {
                    if sps.len() >= 4 {
                        // Dimensions réelles de la SPS : suit un changement de
                        // résolution à chaud (scale) sans redémarrer l'encodeur.
                        let dims = sps_dimensions(sps);
                        if let Some((out_w, out_h)) = dims {
                            let codec =
                                format!("avc1.{:02X}{:02X}{:02X}", sps[1], sps[2], sps[3]);
                            let ikey = (codec.clone(), out_w, out_h);
                            if init_key.as_ref() != Some(&ikey) {
                                let init = json!({
                                    "t": "video_init",
                                    "codec": codec,
                                    "width": out_w,
                                    "height": out_h,
                                    "sps": hex_encode(sps),
                                    "pps": hex_encode(pps),
                                });
                                if let Ok(text) = serde_json::to_string(&init) {
                                    video.lock().unwrap().push_init(text);
                                }
                                init_key = Some(ikey);
                            }
                        }
                    }
                }
            }
            if init_key.is_none() {
                continue;
            }
            let seq = ctl.video_seq.fetch_add(1, Ordering::SeqCst);
            let (payload, flags) =
                if let Some(avcc) = crate::media::annexb_to_avcc(&au.data) {
                    (
                        avcc,
                        (if au.key { crate::media::WS_FLAG_KEY } else { 0 })
                            | crate::media::WS_FLAG_AVCC,
                    )
                } else {
                    (
                        au.data,
                        if au.key { crate::media::WS_FLAG_KEY } else { 0 },
                    )
                };
            if au.key {
                log("VIDEO", &format!("image clé seq={} {} octets", seq, payload.len()));
            }
            let stats_on = ctl.stream_stats_enabled();
            if stats_on != stats_enabled {
                stats_enabled = stats_on;
                stat_since = Instant::now();
                stat_frames = 0;
                stat_bytes = 0;
                stat_max = 0;
                last_big_log = Instant::now() - Duration::from_secs(2);
            }
            if stats_enabled {
                if !au.key
                    && payload.len() >= 48 * 1024
                    && last_big_log.elapsed() >= Duration::from_secs(1)
                {
                    last_big_log = Instant::now();
                    log(
                        "VIDEO",
                        &format!("trame non clé volumineuse seq={} {} octets", seq, payload.len()),
                    );
                }
                stat_frames += 1;
                stat_bytes += payload.len() as u64;
                stat_max = stat_max.max(payload.len());
                if stat_since.elapsed() >= Duration::from_secs(5) {
                    log(
                        "VIDEO",
                        &format!(
                            "tailles 5s : {} trames, moy {} octets, max {} octets ({} kbit/s)",
                            stat_frames,
                            stat_bytes / stat_frames.max(1) as u64,
                            stat_max,
                            stat_bytes * 8 / stat_since.elapsed().as_millis().max(1) as u64
                        ),
                    );
                    stat_since = Instant::now();
                    stat_frames = 0;
                    stat_bytes = 0;
                    stat_max = 0;
                }
            }
            let packet = ws_packet(1, seq, now_ms(), flags, &payload);
            let accepted = video.lock().unwrap().push_frame(packet, au.key, &ctl);
            if accepted {
                notify.notify_one();
                ctl.frames_sent.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
}

async fn audio_session_task(
    live: Arc<LiveSource>,
    out_tx: mpsc::UnboundedSender<OutMsg>,
    ctl: Arc<VideoCtl>,
) {
    let enc = match OpusEncoder::new(96000) {
        Ok(e) => e,
        Err(e) => {
            log("WS", &format!("encodeur opus indisponible: {}", e));
            return;
        }
    };
    let mut watch_rx = live.subscribe();
    loop {
        if ctl.closed.load(Ordering::SeqCst) {
            break;
        }
        let cur = watch_rx.borrow().clone();
        let Some(src) = cur else {
            if watch_rx.changed().await.is_err() {
                break;
            }
            continue;
        };
        if src.is_stopped() {
            if watch_rx.changed().await.is_err() {
                break;
            }
            continue;
        }
        let Some(tx) = src.audio_tx.as_ref() else {
            if watch_rx.changed().await.is_err() {
                break;
            }
            continue;
        };
        let mut sub = tx.subscribe();
        let mut last_seq = 0u64;
        let mut first_chunk_logged = false;
        let mut next_time = tokio::time::Instant::now();
        loop {
            if ctl.closed.load(Ordering::SeqCst) {
                return;
            }
            if live.current().map(|s| s.id) != Some(src.id) || src.is_stopped() {
                break;
            }
            tokio::select! {
                res = sub.recv() => {
                    match res {
                        Ok((seq, chunk)) => {
                            if seq <= last_seq { continue; }
                            last_seq = seq;
                            if !ctl.audio_enabled.load(Ordering::SeqCst) {
                                // Son coupé par ce spectateur : on draine les
                                // morceaux sans encoder ni envoyer d'Opus.
                                next_time = tokio::time::Instant::now();
                                continue;
                            }
                            if !first_chunk_logged {
                                first_chunk_logged = true;
                                log("WS", &format!("premier chunk audio reçu (seq {})", seq));
                            }
                            let now = tokio::time::Instant::now();
                            if next_time > now {
                                tokio::time::sleep(next_time - now).await;
                            } else if now.duration_since(next_time) > Duration::from_millis(20) {
                                // Retard de plus d'une trame : repartir de now
                                // au lieu de rattraper en rafale (plusieurs
                                // paquets 10 ms collés remplissaient la file
                                // WebAudio du client jusqu'à la coupure).
                                next_time = now;
                            }
                            if ctl.closed.load(Ordering::SeqCst) { return; }
                            next_time += Duration::from_millis(10);
                            if let Some(pkt) = enc.encode(&chunk) {
                                let seqnum = ctl.audio_seq.fetch_add(1, Ordering::SeqCst);
                                let packet = ws_packet(2, seqnum, now_ms(), 0, &pkt);
                                if out_tx.send(OutMsg::Binary(packet)).is_err() { return; }
                                ctl.audio_packets.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            next_time = tokio::time::Instant::now();
                            continue;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
                _ = tokio::time::sleep(Duration::from_millis(100)) => {
                    if live.current().map(|s| s.id) != Some(src.id) || src.is_stopped() {
                        break;
                    }
                }
            }
        }
        if watch_rx.has_changed().unwrap_or(false) {
            let _ = watch_rx.borrow_and_update();
        } else if live.current().map(|s| s.id) == Some(src.id) {
            if watch_rx.changed().await.is_err() { break; }
        }
    }
}

fn send_json(tx: &mpsc::UnboundedSender<OutMsg>, value: &Value) {
    if let Ok(text) = serde_json::to_string(value) {
        let _ = tx.send(OutMsg::Text(text));
    }
}

/// Répond à une sonde d'entrée (une par seconde max quand les stats du flux
/// sont affichées) : heure de réception serveur + durée d'application.
fn send_input_probe_ack(
    tx: &mpsc::UnboundedSender<OutMsg>,
    probe: Option<(u64, Instant, f64)>,
) {
    if let Some((id, started, ts)) = probe {
        let apply_ms = started.elapsed().as_secs_f64() * 1000.0;
        send_json(
            tx,
            &json!({"t": "input_ack", "p": id, "ts": ts, "apply_ms": apply_ms}),
        );
    }
}

fn quality_json_info(q: &SessionQuality) -> Value {
    json!({
        "t": "quality",
        "mode": q.mode,
        "effective": q.effective,
        "bitrate": q.bitrate,
        "scale": q.scale,
        "stream_size": q.stream_cap.clone().unwrap_or_else(|| "auto".to_string()),
        "stream_fps": match q.stream_fps {
            Some(f) => json!(f),
            None => json!("auto"),
        },
    })
}

async fn handle_ws_text(
    state: &Arc<AppState>,
    sess: &mut SessionLocal,
    out_tx: &mpsc::UnboundedSender<OutMsg>,
    raw: &str,
) -> bool {
    let Ok(msg) = serde_json::from_str::<Value>(raw) else {
        return false;
    };
    let typ = msg
        .get("type")
        .and_then(|v| v.as_str())
        .or_else(|| msg.get("t").and_then(|v| v.as_str()))
        .unwrap_or("");
    let input_probe = msg
        .get("_p")
        .and_then(|v| v.as_u64())
        .map(|id| (id, Instant::now(), now_ms()));
    match typ {
        "stream_stats" => {
            let enabled = msg.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
            sess.ctl.set_stream_stats(enabled);
        }
        "keyframe" | "ws_keyframe" => {
            sess.ctl.force_key.store(true, Ordering::SeqCst);
        }
        "stutter" => {
            if sess.ctl.stream_stats_enabled() {
                let num = |k: &str| msg.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
                log(
                    "STUTTER",
                    &format!(
                        "trou client {} ms (transport={} ms, age={} ms, file={}, event_lag={} ms, loop_lag={} ms, rtt={} ms, pression={}, pression_ms={}, débit={}, livré={} kbit/s, resyncs={})",
                        num("gap"),
                        num("transport_ms"),
                        num("age_ms"),
                        num("queue"),
                        num("event_lag_ms"),
                        num("loop_lag_ms"),
                        num("rtt_ms"),
                        num("pressure"),
                        num("pressure_ms"),
                        num("bitrate"),
                        num("throughput_bps") / 1000,
                        num("resyncs")
                    ),
                );
            }
        }
        "audio" => {
            let enabled = msg.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            let was = sess.ctl.audio_enabled.swap(enabled, Ordering::SeqCst);
            if was != enabled {
                log(
                    "WS",
                    &format!(
                        "audio {} (spectateur {})",
                        if enabled {
                            "réactivé — envoi Opus repris"
                        } else {
                            "coupé — plus d'encodage ni d'envoi Opus"
                        },
                        sess.id
                    ),
                );
            }
        }
        "ws_ack" => {
            if let Some(v) = msg.get("v").and_then(|v| v.as_u64()) {
                sess.ctl.ack_video_bytes(v);
                if let Some(rtt) = msg.get("rtt").and_then(|r| r.as_u64()) {
                    sess.ctl.set_client_rtt_ms(rtt);
                }
                sess.flow_notify.notify_one();
            }
        }
        "ws_ping" => {
            if let Some(v) = msg.get("v").and_then(|v| v.as_u64()) {
                sess.ctl.ack_video_bytes(v);
                sess.flow_notify.notify_one();
            }
            let t0 = msg.get("t0").cloned().unwrap_or(Value::Null);
            send_json(
                out_tx,
                &json!({"t": "ws_pong", "t0": t0, "ts": now_ms()}),
            );
        }
        "stream_size" | "stream_resolution" => {
            let raw = msg
                .get("size")
                .or_else(|| msg.get("stream_size"))
                .or_else(|| msg.get("max_size"))
                .and_then(|v| v.as_str());
            let res = sess.quality.lock().unwrap().set_stream_cap(raw);
            match res {
                Ok(()) => {
                    let q = sess.quality.lock().unwrap();
                    let val = quality_json_info(&q);
                    log(
                        "WS",
                        &format!(
                            "résolution du flux: {} (spectateur {})",
                            val.get("stream_size")
                                .and_then(|v| v.as_str())
                                .unwrap_or("auto"),
                            sess.id
                        ),
                    );
                    send_json(out_tx, &val);
                }
                Err(e) => send_json(out_tx, &json!({"t": "stream_size", "error": e})),
            }
        }
        "stream_fps" => {
            let raw = msg.get("fps").or_else(|| msg.get("stream_fps"));
            let res = sess.quality.lock().unwrap().set_stream_fps(raw);
            match res {
                Ok(()) => {
                    let q = sess.quality.lock().unwrap();
                    let val = quality_json_info(&q);
                    log(
                        "WS",
                        &format!(
                            "fps du flux: {} (spectateur {})",
                            val.get("stream_fps")
                                .map(|v| v.to_string())
                                .unwrap_or_else(|| "auto".to_string()),
                            sess.id
                        ),
                    );
                    send_json(out_tx, &val);
                }
                Err(e) => send_json(out_tx, &json!({"t": "stream_fps", "error": e})),
            }
        }
        "hello" | "pads" => {
            let raw_sid = msg.get("station_id").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if raw_sid.is_empty() {
                return false;
            }
            sess.station_id = Some(raw_sid.clone());
            if let Some(pc) = msg.get("pc_name").and_then(|v| v.as_str()) {
                let clean: String = pc.chars().filter(|c| !c.is_control()).collect();
                let clean = clean.trim().chars().take(32).collect::<String>();
                if !clean.is_empty() {
                    sess.pc_name = Some(clean.clone());
                    sess.chat_user = clean.clone();
                }
            }
            let sid_clone = raw_sid.clone();
            let pc_clone = sess.pc_name.clone();
            let chat_clone = sess.chat_user.clone();
            state.hub.update_session(sess.id, |e| {
                e.station_id = Some(sid_clone.clone());
                e.pc_name = pc_clone.clone();
                e.chat_user = chat_clone.clone();
            });
            if typ == "pads" {
                let roster = state.gamepad.lock().unwrap().update_roster(
                    Some(&json!(raw_sid)),
                    Some(&json!(sess.pc_name.clone().unwrap_or_else(|| "PC".to_string()))),
                    msg.get("pads"),
                );
                state
                    .hub
                    .broadcast_json(&json!({"t": "roster", "pads": roster}));
            }
        }
        "pad" => {
            let raw_station = msg
                .get("station_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let pad_key = msg
                .get("key")
                .or_else(|| msg.get("pad_key"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if !raw_station.is_empty() {
                if !pad_key.is_empty() {
                    let (changed, _slot) = state.gamepad.lock().unwrap().apply_station_pad(
                        msg.get("station_id"),
                        msg.get("key").or_else(|| msg.get("pad_key")),
                        &msg,
                    );
                    if changed {
                        let roster = state.gamepad.lock().unwrap().roster();
                        state
                            .hub
                            .broadcast_json(&json!({"t": "roster", "pads": roster}));
                    }
                }
            } else {
                state.gamepad.lock().unwrap().apply_pad(&msg);
            }
            send_input_probe_ack(out_tx, input_probe);
        }
        "pad_reorder" => {
            let (changed, roster) = state
                .gamepad
                .lock()
                .unwrap()
                .reorder_roster(msg.get("order"));
            if changed {
                log(
                    "PAD",
                    &format!("ordre des manettes réordonné ({} entrées)", roster.len()),
                );
                state
                    .hub
                    .broadcast_json(&json!({"t": "roster", "pads": roster}));
            }
        }
        "pad_remove" => {
            let target_station = msg
                .get("station_id")
                .or_else(|| msg.get("target_station_id"));
            let target_key = msg.get("key").or_else(|| msg.get("pad_key"));
            let sid_str = target_station.and_then(|v| v.as_str()).unwrap_or("").to_string();
            let key_str = target_key.and_then(|v| v.as_str()).unwrap_or("").to_string();
            let (removed, slot) = state
                .gamepad
                .lock()
                .unwrap()
                .remove_pad(target_station, target_key);
            if removed {
                log(
                    "PAD",
                    &format!(
                        "manette retirée: poste {} clé {} (slot {:?} libéré)",
                        sid_str, key_str, slot
                    ),
                );
                let roster = state.gamepad.lock().unwrap().roster();
                state
                    .hub
                    .broadcast_json(&json!({"t": "roster", "pads": roster}));
                state.hub.broadcast_json(&json!({
                    "t": "pad_removed",
                    "station_id": sid_str,
                    "key": key_str,
                    "slot": slot,
                }));
            }
        }
        "pad_reset" => {
            let raw_station = msg.get("station_id").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let raw_key = msg.get("key").or_else(|| msg.get("pad_key"));
            if !raw_station.is_empty() {
                state.gamepad.lock().unwrap().reset_station(
                    msg.get("station_id"),
                    if raw_key.map(|v| v.is_string()).unwrap_or(false) {
                        raw_key
                    } else {
                        None
                    },
                );
            } else {
                let slot = msg.get("slot").and_then(|v| {
                    if v.is_boolean() {
                        None
                    } else {
                        v.as_i64().map(|n| n as u8)
                    }
                });
                state.gamepad.lock().unwrap().reset(slot);
            }
        }
        "adaptive" => {
            let mut accepted = false;
            let bitrate_in = msg.get("bitrate").and_then(|v| v.as_f64());
            let reasons = msg
                .get("reasons")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str())
                        .take(6)
                        .map(|s| s.chars().take(24).collect::<String>())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            if let Some(acc) = sess
                .quality
                .lock()
                .unwrap()
                .apply_adaptive(bitrate_in, &reasons)
            {
                accepted = acc;
            }
            if accepted {
                let q = sess.quality.lock().unwrap();
                sess.ctl.sync_quality(&q);
                send_json(out_tx, &quality_json_info(&q));
            }
        }
        "key" => {
            if let Some(mgr) = state.manager.get() {
                mgr.apply_key(&msg);
            }
            send_input_probe_ack(out_tx, input_probe);
        }
        "mouse" => {
            if let Some(mgr) = state.manager.get() {
                mgr.apply_mouse(&msg);
            }
            send_input_probe_ack(out_tx, input_probe);
        }
        "input_reset" => {
            if let Some(mgr) = state.manager.get() {
                mgr.release_input();
            }
        }
        "test_rumble" => {
            let enabled = std::env::var("GSHINE_TEST_HOOKS").map(|v| v == "1").unwrap_or(false)
                || std::env::var("LGPWEB_TEST_HOOKS").map(|v| v == "1").unwrap_or(false);
            if enabled {
                let slot = msg.get("slot").and_then(|v| v.as_i64()).unwrap_or(1);
                if (1..=4).contains(&slot) {
                    let strong = msg
                        .get("strong")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0);
                    let weak = msg
                        .get("weak")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0);
                    let duration = msg
                        .get("duration")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0)
                        .max(0);
                    let strong = (strong * 1000.0).round() / 1000.0;
                    let weak = (weak * 1000.0).round() / 1000.0;
                    state.hub.broadcast_json(&json!({
                        "t": "rumble",
                        "slot": slot,
                        "strong": strong,
                        "weak": weak,
                        "duration": duration,
                    }));
                }
            }
        }
        "chat" => {
            let raw_user = msg.get("user").and_then(|v| v.as_str()).unwrap_or("");
            let user = if let Some(pc) = &sess.pc_name {
                pc.clone()
            } else if !raw_user.trim().is_empty() {
                raw_user.trim().to_string()
            } else {
                sess.chat_user.clone()
            };
            if let Some(mut message) =
                state.add_chat_message(&user, msg.get("text"), Some(&sess.sid), false)
            {
                if let Some(obj) = message.as_object_mut() {
                    let u = obj.get("user").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    sess.chat_user = u.clone();
                    state.hub.update_session(sess.id, |e| e.chat_user = u);
                    obj.insert("t".into(), json!("chat"));
                    obj.insert("kind".into(), json!("message"));
                }
                state.hub.broadcast_json(&message);
            }
        }
        "settings" => {
            let Some(mgr) = state.manager.get() else {
                send_json(
                    out_tx,
                    &json!({"t": "settings", "changed": false, "error": "serveur sans gestionnaire de jeu"}),
                );
                return false;
            };
            let current = mgr.current_settings();
            let patch = Settings::patch_keys(&msg);
            let proposed = match current.normalize(&patch) {
                Ok(p) => p,
                Err(e) => {
                    send_json(
                        out_tx,
                        &json!({
                            "t": "settings",
                            "changed": false,
                            "error": e,
                            "settings": current,
                        }),
                    );
                    return false;
                }
            };
            if proposed == current {
                let status = mgr.status();
                send_json(
                    out_tx,
                    &json!({
                        "t": "settings",
                        "changed": false,
                        "pending": status.get("pending_restart").and_then(|v| v.as_bool()).unwrap_or(false),
                        "settings": current,
                    }),
                );
                return false;
            }
            match mgr.apply_settings(&msg).await {
                Err(e) => {
                    log("GAME", &format!("changement de réglages échoué: {}", e));
                    state
                        .hub
                        .broadcast_json(&json!({"t": "game", "state": "error", "error": e}));
                }
                Ok(result) => {
                    if !result.get("changed").and_then(|v| v.as_bool()).unwrap_or(false) {
                        send_json(
                            out_tx,
                            &json!({
                                "t": "settings",
                                "changed": false,
                                "pending": result.get("pending").and_then(|v| v.as_bool()).unwrap_or(false),
                                "settings": result.get("settings").cloned().unwrap_or_else(|| current.to_value()),
                            }),
                        );
                        return false;
                    }
                    let settings_val = result.get("settings").cloned().unwrap_or_else(|| current.to_value());
                    let quality_mode = settings_val
                        .get("quality")
                        .and_then(|v| v.as_str())
                        .unwrap_or(DEFAULT_QUALITY);
                    state.hub.apply_run_quality(quality_mode);
                    state.hub.broadcast_json(&json!({
                        "t": "settings",
                        "changed": true,
                        "pending": result.get("pending").and_then(|v| v.as_bool()).unwrap_or(false),
                        "restart": false,
                        "patch": patch,
                        "settings": settings_val,
                        "active_settings": result.get("active_settings").cloned().unwrap_or_else(|| current.to_value()),
                    }));
                    state.hub.broadcast_quality_states();
                    log(
                        "QUALITE",
                        &format!(
                            "réglages: {} (pending={})",
                            settings_val,
                            result.get("pending").and_then(|v| v.as_bool()).unwrap_or(false)
                        ),
                    );
                }
            }
        }
        "restart" => {
            let Some(mgr) = state.manager.get() else {
                send_json(
                    out_tx,
                    &json!({"t": "settings", "changed": false, "error": "serveur sans gestionnaire de jeu"}),
                );
                return false;
            };
            if mgr.launching.load(Ordering::SeqCst) {
                send_json(
                    out_tx,
                    &json!({
                        "t": "game",
                        "state": "error",
                        "error": "un lancement est déjà en cours — patienter avant d'en lancer un autre",
                    }),
                );
                return false;
            }
            let status = mgr.status();
            let pending = status
                .get("pending_restart")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !pending {
                send_json(
                    out_tx,
                    &json!({
                        "t": "settings",
                        "changed": false,
                        "pending": false,
                        "settings": mgr.current_settings().to_value(),
                    }),
                );
                return false;
            }
            let proposed = status
                .get("settings")
                .cloned()
                .unwrap_or_else(|| mgr.current_settings().to_value());
            state.hub.broadcast_json(&json!({
                "t": "game",
                "state": "starting",
                "restart": true,
                "game": status.get("game").cloned().unwrap_or(Value::Null),
                "settings": proposed,
                "pid": status.get("pid").cloned().unwrap_or(Value::Null),
                "started_at": status.get("started_at").cloned().unwrap_or(Value::Null),
            }));
            match mgr.restart_pending().await {
                Err(e) => {
                    log("GAME", &format!("relance réglages en attente échouée: {}", e));
                    state
                        .hub
                        .broadcast_json(&json!({"t": "game", "state": "error", "error": e}));
                }
                Ok(result) => {
                    if !result.get("changed").and_then(|v| v.as_bool()).unwrap_or(false) {
                        send_json(
                            out_tx,
                            &json!({
                                "t": "settings",
                                "changed": false,
                                "pending": result.get("pending").and_then(|v| v.as_bool()).unwrap_or(false),
                                "settings": result.get("settings").cloned().unwrap_or(proposed),
                            }),
                        );
                        return false;
                    }
                    let settings_val = result.get("settings").cloned().unwrap_or(proposed.clone());
                    let quality_mode = settings_val
                        .get("quality")
                        .and_then(|v| v.as_str())
                        .unwrap_or(DEFAULT_QUALITY);
                    state.hub.apply_run_quality(quality_mode);
                    state.hub.broadcast_json(&json!({
                        "t": "settings",
                        "changed": true,
                        "pending": false,
                        "restart": true,
                        "settings": settings_val,
                        "active_settings": settings_val,
                    }));
                    state.hub.broadcast_quality_states();
                    state.gamepad.lock().unwrap().reset(None);
                    let info = result
                        .get("game")
                        .cloned()
                        .unwrap_or_else(|| mgr.status().get("game").cloned().unwrap_or(json!({})));
                    state.hub.broadcast_json(&json!({
                        "t": "game",
                        "state": "running",
                        "restart": true,
                        "game": info,
                        "pid": mgr.pid(),
                        "started_at": mgr.started_at(),
                        "settings": settings_val,
                    }));
                    log("QUALITE", &format!("réglages en attente appliqués par relance: {}", settings_val));
                }
            }
        }
        "launch" => {
            let path = msg.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let Some(mgr) = state.manager.get().cloned() else {
                send_json(out_tx, &json!({"t": "game", "state": "error", "error": "serveur sans gestionnaire de jeu"}));
                return false;
            };
            if mgr.launching.load(Ordering::SeqCst) {
                send_json(
                    out_tx,
                    &json!({
                        "t": "game",
                        "state": "error",
                        "error": "un lancement est déjà en cours — patienter avant d'en lancer un autre",
                    }),
                );
                return false;
            }
            let was_running = mgr.running();
            let mut starting = serde_json::Map::new();
            starting.insert("t".into(), json!("game"));
            starting.insert("state".into(), json!("starting"));
            if was_running {
                starting.insert("replace".into(), json!(true));
                let name = Path::new(&path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| path.clone());
                starting.insert("game".into(), json!({"name": name, "path": path}));
            }
            state.hub.broadcast_json(&Value::Object(starting));
            // VacuumTube ne garde QUE le gamepad Steam Input (28de:11ff) s'il
            // le voit : on expose la manette virtuelle Gshine avec cette
            // identité pour cette appli et il ignore la manette physique du
            // PC (sinon chaque appui arrive deux fois : physique + virtuelle).
            state
                .gamepad
                .lock()
                .unwrap()
                .set_steam_profile(path == "app:youtube");
            let raw_settings = Settings::patch_keys(&msg);
            match mgr.launch(&path, raw_settings).await {
                Ok(info) => {
                    let cur = mgr.current_settings();
                    log(
                        "GAME",
                        &format!("lancement navigateur OK : {} {:?}", info.get("name").and_then(|v| v.as_str()).unwrap_or(""), cur),
                    );
                    if was_running {
                        state.gamepad.lock().unwrap().reset(None);
                    }
                    state.hub.apply_run_quality(&cur.quality);
                    state.hub.broadcast_quality_states();
                    let mut running = json!({
                        "t": "game",
                        "state": "running",
                        "game": info,
                        "pid": mgr.pid(),
                        "started_at": mgr.started_at(),
                        "settings": cur.to_value(),
                    });
                    if was_running {
                        if let Some(obj) = running.as_object_mut() {
                            obj.insert("replace".into(), json!(true));
                        }
                    }
                    state.hub.broadcast_json(&running);
                }
                Err(e) => {
                    log("GAME", &format!("lancement navigateur échoué: {}", e));
                    let still_youtube = mgr
                        .status()
                        .get("game")
                        .and_then(|g| g.get("path"))
                        .and_then(|v| v.as_str())
                        == Some("app:youtube");
                    state
                        .gamepad
                        .lock()
                        .unwrap()
                        .set_steam_profile(still_youtube);
                    let mut err = json!({"t": "game", "state": "error", "error": e});
                    if was_running {
                        if !mgr.running() {
                            if let Some(obj) = err.as_object_mut() {
                                obj.insert("replace".into(), json!(true));
                            }
                        }
                        state.hub.broadcast_json(&err);
                    } else {
                        send_json(out_tx, &err);
                    }
                }
            }
        }
        "stop" => {
            let Some(mgr) = state.manager.get().cloned() else {
                return false;
            };
            mgr.stop().await;
            state.cancel_idle_stop();
            state.gamepad.lock().unwrap().reset(None);
            log("GAME", "jeu arrêté depuis le navigateur");
            state
                .hub
                .broadcast_json(&json!({"t": "game", "state": "stopped", "reason": "stopped"}));
            state.hub.close_sessions();
            return true;
        }
        _ => {}
    }
    false
}

pub fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/ws", get(ws_handler))
        .fallback(http_handler)
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commande_tunnel_locale_ou_tailscale() {
        let empty = HeaderMap::new();
        assert!(tunnel_control_allowed("127.0.0.1".parse().unwrap(), &empty));
        assert!(tunnel_control_allowed("::1".parse().unwrap(), &empty));
        assert!(tunnel_control_allowed("::ffff:127.0.0.1".parse().unwrap(), &empty));
        assert!(tunnel_control_allowed("192.168.1.20".parse().unwrap(), &empty));
        assert!(tunnel_control_allowed("10.0.0.5".parse().unwrap(), &empty));
        assert!(tunnel_control_allowed("172.20.1.4".parse().unwrap(), &empty));
        assert!(tunnel_control_allowed("100.64.0.29".parse().unwrap(), &empty));
        assert!(tunnel_control_allowed("100.127.255.254".parse().unwrap(), &empty));
        assert!(tunnel_control_allowed("fd7a:115c:a1e0::1".parse().unwrap(), &empty));
        assert!(!tunnel_control_allowed("100.128.0.1".parse().unwrap(), &empty));
        assert!(!tunnel_control_allowed("172.32.0.1".parse().unwrap(), &empty));
        assert!(!tunnel_control_allowed("8.8.8.8".parse().unwrap(), &empty));

        // Relais tunnel sur la boucle locale : en-têtes Cloudflare ou hôte public.
        let mut cf = HeaderMap::new();
        cf.insert("cf-connecting-ip", HeaderValue::from_static("203.0.113.9"));
        assert!(!tunnel_control_allowed("127.0.0.1".parse().unwrap(), &cf));
        let mut host = HeaderMap::new();
        host.insert(header::HOST, HeaderValue::from_static("x.trycloudflare.com"));
        assert!(!tunnel_control_allowed("127.0.0.1".parse().unwrap(), &host));
        let mut host_pinggy = HeaderMap::new();
        host_pinggy.insert(header::HOST, HeaderValue::from_static("abc.a.pinggy.link"));
        assert!(!tunnel_control_allowed("127.0.0.1".parse().unwrap(), &host_pinggy));
        let mut host_local = HeaderMap::new();
        host_local.insert(header::HOST, HeaderValue::from_static("127.0.0.1:8090"));
        assert!(tunnel_control_allowed("127.0.0.1".parse().unwrap(), &host_local));
    }

    #[test]
    fn session_fixe_et_adaptative() {
        let mut sess = SessionQuality::from_mode("low");
        assert_eq!(sess.mode, "low");
        assert_eq!(sess.bitrate, quality_bitrate("low"));
        assert_eq!(sess.scale, quality_scale("low"));
        assert_eq!(sess.effective, "low");
        assert_eq!(sess.apply_adaptive(Some(2_500_000.0), ""), None);
        assert_eq!(sess.bitrate, quality_bitrate("low"));

        sess.configure("auto");
        assert_eq!(sess.bitrate, AUTO_START_BITRATE);
        assert_eq!(sess.effective, "medium");
        assert_eq!(sess.scale, 0.75);
        assert_eq!(sess.apply_adaptive(Some(1_750_000.0), ""), Some(true));
        assert_eq!(sess.bitrate, 1_750_000);
        assert_eq!(sess.effective, "medium");
        assert_eq!(sess.scale, 0.75);
        assert_eq!(sess.apply_adaptive(Some(1_225_000.0), "decodeur"), Some(true));
        assert_eq!(sess.effective, "low");
        assert_eq!(sess.scale, 0.5);
        assert_eq!(sess.apply_adaptive(Some(99_000_000.0), ""), Some(true));
        assert_eq!(sess.bitrate, AUTO_MAX_BITRATE);
        assert_eq!(sess.effective, "veryhigh");
        assert_eq!(sess.scale, 1.0);
        assert_eq!(sess.apply_adaptive(Some(1.0), ""), Some(true));
        assert_eq!(sess.bitrate, AUTO_FLOOR_BITRATE);
        assert_eq!(sess.apply_adaptive(None, ""), None);
        assert_eq!(sess.apply_adaptive(Some(f64::NAN), ""), None);
        assert_eq!(sess.bitrate, AUTO_FLOOR_BITRATE);
        let ack = sess.to_json();
        assert_eq!(ack["t"], "quality");
        assert_eq!(ack["mode"], "auto");
        assert_eq!(ack["effective"], "low");
        assert_eq!(ack["bitrate"], AUTO_FLOOR_BITRATE);
        assert_eq!(ack["scale"], 0.5);
        // configure("auto") répété (réglage sans rapport : mangohud, fps…)
        // conserve le débit Auto courant au lieu de retomber à 2,5 Mbit/s.
        sess.configure("auto");
        assert_eq!(sess.bitrate, AUTO_FLOOR_BITRATE);
        sess.configure("high");
        assert_eq!(sess.bitrate, quality_bitrate("high"));
        sess.configure("auto");
        assert_eq!(sess.bitrate, AUTO_START_BITRATE);
        assert_eq!(SessionQuality::from_mode("auto").bitrate, AUTO_START_BITRATE);
        let vh = SessionQuality::from_mode("veryhigh");
        assert_eq!(vh.bitrate, quality_bitrate("veryhigh"));
        assert_eq!(vh.scale, 1.0);
        assert_eq!(vh.effective, "veryhigh");
    }

    #[test]
    fn plafond_resolution_par_spectateur() {
        let mut q = SessionQuality::from_mode("medium");
        assert!(q.stream_cap.is_none());
        assert!(q.set_stream_cap(Some("1280x720")).is_ok());
        assert_eq!(q.stream_cap.as_deref(), Some("1280x720"));
        // Source 1080p plafonnée à 720p puis échelle qualité (0.75 → 960x540,
        // 1.0 → 1280x720, 0.5 → 640x360) : le jeu reste en 1080p.
        let (bw, bh) = cap_output_size(1920, 1080, q.stream_cap.as_deref());
        assert_eq!(out_dims_for_scale(bw, bh, q.scale), (960, 540));
        assert_eq!(out_dims_for_scale(bw, bh, 1.0), (1280, 720));
        assert_eq!(out_dims_for_scale(bw, bh, 0.5), (640, 360));
        // Un changement de réglage global garde le plafond de ce spectateur.
        q.configure("high");
        assert_eq!(q.stream_cap.as_deref(), Some("1280x720"));
        assert_eq!(quality_json_info(&q)["stream_size"], "1280x720");
        assert!(q.set_stream_cap(Some("auto")).is_ok());
        assert!(q.stream_cap.is_none());
        assert_eq!(quality_json_info(&q)["stream_size"], "auto");
        assert!(q.set_stream_cap(Some("abc")).is_err());
        assert!(q.set_stream_cap(Some("0x720")).is_err());
        assert!(q.set_stream_cap(None).is_ok());
    }

    #[test]
    fn fps_flux_par_spectateur() {
        let mut q = SessionQuality::from_mode("auto");
        assert!(q.stream_fps.is_none());
        assert_eq!(effective_stream_fps(60, None), 60);
        assert_eq!(effective_stream_fps(60, Some(30)), 30);
        assert_eq!(effective_stream_fps(30, Some(60)), 30);
        assert_eq!(quality_json_info(&q)["stream_fps"], "auto");
        assert!(q.set_stream_fps(Some(&json!("30"))).is_ok());
        assert_eq!(q.stream_fps, Some(30));
        assert_eq!(quality_json_info(&q)["stream_fps"], 30);
        assert_eq!(effective_stream_fps(60, q.stream_fps), 30);
        // Un changement de réglage global garde la cadence du spectateur.
        q.configure("high");
        assert_eq!(q.stream_fps, Some(30));
        assert!(q.set_stream_fps(Some(&json!(60))).is_ok());
        assert_eq!(q.stream_fps, Some(60));
        assert!(q.set_stream_fps(Some(&json!("auto"))).is_ok());
        assert!(q.stream_fps.is_none());
        assert!(q.set_stream_fps(Some(&json!(999))).is_err());
        assert!(q.set_stream_fps(Some(&json!("x"))).is_err());
    }

    #[test]
    fn arret_auto_decision_et_notations() {
        assert_eq!(idle_stop_needed(true, 0, 0.05), Some(0.05));
        assert_eq!(idle_stop_needed(true, 1, 0.05), None);
        assert_eq!(idle_stop_needed(false, 0, 0.05), None);
        assert_eq!(idle_stop_needed(true, 0, 0.0), None);
    }

    #[tokio::test]
    async fn audio_coupee_arret_envoi_opus() {
        let (tx, _) = tokio::sync::broadcast::channel::<(u64, Vec<u8>)>(16);
        let src = crate::media::tests::test_source(Some(tx.clone()));
        let live = Arc::new(LiveSource::new(true));
        live.attach(src.clone());
        let q = SessionQuality::from_mode("medium");
        let ctl = Arc::new(VideoCtl::new(&q));
        ctl.audio_enabled.store(false, Ordering::SeqCst);
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<OutMsg>();
        let handle = tokio::spawn(audio_session_task(live.clone(), out_tx, ctl.clone()));
        tokio::time::sleep(Duration::from_millis(30)).await;
        let _ = tx.send((1, vec![0u8; crate::media::AUDIO_CHUNK_BYTES]));
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(
            ctl.audio_packets.load(Ordering::SeqCst),
            0,
            "son coupé : aucun paquet audio encodé/envoyé"
        );
        assert!(matches!(
            out_rx.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
        ctl.audio_enabled.store(true, Ordering::SeqCst);
        let _ = tx.send((2, vec![0u8; crate::media::AUDIO_CHUNK_BYTES]));
        let mut got = false;
        for _ in 0..60 {
            if let Ok(OutMsg::Binary(pkt)) = out_rx.try_recv() {
                assert_eq!(pkt[0], 2);
                got = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(got, "son réactivé : les paquets audio reprennent");
        assert!(ctl.audio_packets.load(Ordering::SeqCst) >= 1);
        handle.abort();
        src.stop();
    }

    #[test]
    fn audio_perime_abandonne() {
        let audio = |sent: f64| ws_packet(2, 1, sent, 0, &[0u8; 4]);
        assert!(stale_audio_packet(&audio(1000.0), 1300.0));
        assert!(!stale_audio_packet(&audio(1000.0), 1200.0));
        assert!(!stale_audio_packet(&ws_packet(1, 1, 1000.0, 0, &[0u8; 4]), 5000.0));
        assert!(!stale_audio_packet(&[0u8; 3], 5000.0));
    }

    #[test]
    fn session_mode_inconnu_retombe_sur_auto() {
        let q = SessionQuality::from_mode("inconnu");
        assert_eq!(q.mode, DEFAULT_QUALITY);
        let mut q = SessionQuality::from_mode("auto");
        assert_eq!(q.apply_adaptive(Some(1_225_000.0), "pertes"), Some(true));
        let info = quality_json_info(&q);
        assert_eq!(info["t"], "quality");
        assert_eq!(info["effective"], "low");
        assert_eq!(info["scale"], 0.5);
    }

    #[test]
    fn fenetre_en_vol_video_bornee_au_debit() {
        // RTT inconnu → repli 60 ms + 80 ms de marge = 140 ms du débit cible.
        assert_eq!(video_inflight_window(10_000_000, None), 175_000);
        assert_eq!(video_inflight_window(2_500_000, None), 43_750);
        assert_eq!(video_inflight_window(1_000_000, None), 17_500);
        assert_eq!(video_inflight_window(400_000, None), VIDEO_INFLIGHT_MIN_BYTES);
        assert_eq!(video_inflight_window(u32::MAX, None), VIDEO_INFLIGHT_MAX_BYTES);
        // Un RTT local court réduit la fenêtre (latence et file audio minimales).
        assert_eq!(video_inflight_window(10_000_000, Some(2)), 102_500);
        assert_eq!(video_inflight_window(2_500_000, Some(2)), 25_625);
        assert_eq!(video_inflight_window(400_000, Some(2)), VIDEO_INFLIGHT_MIN_BYTES);
        // Un RTT élevé (tunnel/4G) laisse une fenêtre suffisante, bornée.
        assert_eq!(video_inflight_window(10_000_000, Some(60)), 175_000);
        assert_eq!(video_inflight_window(10_000_000, Some(400)), VIDEO_INFLIGHT_MAX_BYTES);
        // Image clé comme delta : la fenêtre pleine bloque un nouvel envoi
        // (pas d'empilement clé + deltas en vol), un octet libéré suffit.
        assert!(!video_can_send(true, 137_500, 137_500));
        assert!(!video_can_send(true, 300_000, 137_500));
        assert!(video_can_send(true, 137_499, 137_500));
        assert!(video_can_send(false, 999_999, 137_500));
        let q = SessionQuality::from_mode("medium");
        let ctl = VideoCtl::new(&q);
        assert!(!ctl.ack_seen.load(Ordering::SeqCst));
        assert_eq!(ctl.client_rtt_ms.load(Ordering::SeqCst), 0);
        ctl.set_client_rtt_ms(120);
        assert_eq!(ctl.client_rtt_ms.load(Ordering::SeqCst), 120);
        ctl.set_client_rtt_ms(9000);
        assert_eq!(ctl.client_rtt_ms.load(Ordering::SeqCst), 400);
        ctl.video_bytes_sent.fetch_add(50_000, Ordering::SeqCst);
        assert_eq!(ctl.inflight_video_bytes(), 50_000);
        ctl.ack_video_bytes(20_000);
        assert_eq!(ctl.inflight_video_bytes(), 30_000);
        assert!(ctl.ack_seen.load(Ordering::SeqCst));
        // Un acquittement plus ancien (rejeu/désordre) ne fait pas régresser.
        ctl.ack_video_bytes(10_000);
        assert_eq!(ctl.video_bytes_acked.load(Ordering::SeqCst), 20_000);
        ctl.ack_video_bytes(99_000);
        assert_eq!(ctl.inflight_video_bytes(), 0);
    }

    #[test]
    fn canal_audio_dedie_hors_spectateurs_et_ferme_avec_session() {
        let hub = SessionHub::new();
        let make_entry = |audio_only: bool, pair: Option<&str>| {
            let q = SessionQuality::from_mode("low");
            let (tx, rx) = mpsc::unbounded_channel::<OutMsg>();
            let (close_tx, close_rx) = watch::channel(false);
            let entry = SessionEntry {
                tx,
                close_tx,
                quality: Arc::new(Mutex::new(q)),
                ctl: Arc::new(VideoCtl::new(&SessionQuality::from_mode("low"))),
                station_id: None,
                pc_name: None,
                chat_user: "PC".to_string(),
                audio_only,
                pair_sid: pair.map(|s| s.to_string()),
            };
            (entry, rx, close_rx)
        };
        let (main_entry, _main_rx, _main_crx) = make_entry(false, None);
        hub.register(1, main_entry);
        let (audio_entry, mut audio_rx, mut audio_crx) = make_entry(true, Some("sid-1"));
        hub.register(2, audio_entry);
        assert_eq!(hub.count(), 1, "le canal audio ne compte pas comme spectateur");
        hub.close_audio_for("sid-1");
        assert!(audio_crx.has_changed().unwrap_or(false));
        assert!(*audio_crx.borrow());
        assert!(matches!(audio_rx.try_recv(), Ok(OutMsg::Close)));
    }

    #[test]
    fn backlog_conserve_init_et_borne_les_deltas() {
        let q = SessionQuality::from_mode("low");
        let ctl = VideoCtl::new(&q);
        let mut b = VideoBacklog::new();
        let p = ws_packet(1, 1, 0.0, 0, &[0u8; 4]);
        b.push_init("init-resolution".to_string());
        assert!(b.push_frame(p.clone(), false, &ctl));
        assert_eq!(b.items[0].init.as_deref(), Some("init-resolution"));
        for _ in 0..(VIDEO_BACKLOG_MAX_FRAMES - 1) {
            assert!(b.push_frame(p.clone(), false, &ctl));
        }
        assert_eq!(b.items.len(), VIDEO_BACKLOG_MAX_FRAMES);
        // Le delta suivant purge la file, abandonne les trames et demande une clé.
        assert!(!b.push_frame(p.clone(), false, &ctl));
        assert!(b.items.is_empty());
        assert!(b.dropping);
        assert_eq!(b.dropped_frames, VIDEO_BACKLOG_MAX_FRAMES as u64 + 1);
        assert!(ctl.force_key.load(Ordering::SeqCst));
        // L'init non encore envoyé n'est pas perdu : la clé suivante l'emporte.
        assert_eq!(b.pending_init.as_deref(), Some("init-resolution"));
        assert!(b.push_frame(
            ws_packet(1, 2, 0.0, crate::media::WS_FLAG_KEY, &[0u8; 4]),
            true,
            &ctl
        ));
        assert!(!b.dropping);
        assert_eq!(b.items.len(), 1);
        assert_eq!(b.items[0].init.as_deref(), Some("init-resolution"));
        // Une clé remplace les deltas en file.
        assert!(b.push_frame(p.clone(), false, &ctl));
        assert!(b.push_frame(
            ws_packet(1, 3, 0.0, crate::media::WS_FLAG_KEY, &[0u8; 4]),
            true,
            &ctl
        ));
        assert_eq!(b.items.len(), 1);
    }

    #[test]
    fn cle_remplace_les_deltas_en_file_sans_compter_de_perte() {
        let q = SessionQuality::from_mode("auto");
        let ctl = VideoCtl::new(&q);
        let mut b = VideoBacklog::new();
        let p = ws_packet(1, 1, 0.0, 0, &[0u8; 4]);
        b.push_init("init-1080p".to_string());
        assert!(b.push_frame(p.clone(), false, &ctl));
        assert!(b.push_frame(p.clone(), false, &ctl));
        assert!(b.push_frame(
            ws_packet(1, 2, 0.0, crate::media::WS_FLAG_KEY, &[0u8; 4]),
            true,
            &ctl
        ));
        assert_eq!(b.items.len(), 1);
        assert_eq!(b.items[0].init.as_deref(), Some("init-1080p"));
        assert_eq!(
            b.dropped_frames, 0,
            "l'IDR d'une baisse de débit remplace les deltas sans perte signalée"
        );
    }

    #[test]
    fn commandes_bitrate_espacees_et_seuil() {
        use std::time::Duration;
        // Baisse immédiate même juste après une commande.
        assert!(bitrate_command_due(16_000_000, 6_800_000, Some(Duration::from_millis(10))));
        // Hausse significative autorisée seulement si >= 3 s depuis la dernière
        // (chaque commande bitrate force un IDR transitoire chez vah264enc).
        assert!(!bitrate_command_due(2_500_000, 5_000_000, Some(Duration::from_secs(2))));
        assert!(bitrate_command_due(2_500_000, 5_000_000, Some(Duration::from_secs(3))));
        assert!(bitrate_command_due(2_500_000, 5_000_000, None));
        // Micro-hausses (< 10 %) ignorées tant qu'elles ne cumulent pas 10 %.
        assert!(!bitrate_command_due(10_000_000, 10_900_000, Some(Duration::from_secs(999))));
        // Cumul : >= 10 % → transmis.
        assert!(bitrate_command_due(10_000_000, 11_000_000, Some(Duration::from_secs(999))));
        // Identique : rien.
        assert!(!bitrate_command_due(10_000_000, 10_000_000, None));
    }
}
