//! Cœur de streaming partagé Gshine / gremote : file vidéo bornée, fenêtre
//! d'octets en vol, qualité (fixe ou adaptative), session d'encodage H.264
//! VAAPI par spectateur et encodage audio Opus vers le WebSocket.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::sync::{mpsc, Notify};

use crate::media::{
    out_dims_for_scale, sps_dimensions, ws_packet, CaptureSource, EncoderConfig, H264AuParser,
    LiveSource, MultipartAuFramer, OpusEncoder,
};
use crate::settings::{
    auto_quality_for_bitrate, quality_bitrate, quality_scale, AUTO_FLOOR_BITRATE,
    AUTO_MAX_BITRATE, AUTO_START_BITRATE, DEFAULT_QUALITY,
};
use crate::util::{cap_output_size, hex_encode, log, now_ms, parse_size};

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
pub const VIDEO_BACKLOG_MAX_FRAMES: usize = 30;
pub const VIDEO_BACKLOG_MAX_AGE_MS: u64 = 300;
/// Période de surveillance de l'encodeur par session : applique les réglages
/// (qualité, image clé, cadence) en ≤ 2 ms au lieu de 10 ms sans coût notable.
pub const ENCODER_POLL_INTERVAL: Duration = Duration::from_millis(2);
/// Au-delà de ce retard, un paquet audio encore en file est abandonné par le
/// writer : après un gel réseau/tunnel, cela évite d'envoyer des dizaines de
/// trames Opus périmées avant la reprise de la vidéo (le client en abandonne
/// déjà au-delà de 150 ms de planification).
pub const WS_AUDIO_MAX_AGE_MS: f64 = 250.0;

pub fn stale_audio_packet(packet: &[u8], now: f64) -> bool {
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
pub const VIDEO_INFLIGHT_MARGIN_MS: u64 = 80;
pub const VIDEO_INFLIGHT_DEFAULT_RTT_MS: u64 = 60;
pub const VIDEO_INFLIGHT_MIN_BYTES: u64 = 16 * 1024;
pub const VIDEO_INFLIGHT_MAX_BYTES: u64 = 384 * 1024;

pub fn video_inflight_window(bitrate: u32, rtt_ms: Option<u64>) -> u64 {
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
pub fn video_can_send(ack_seen: bool, inflight: u64, window: u64) -> bool {
    !ack_seen || inflight < window
}

pub struct VideoItem {
    pub init: Option<String>,
    pub packet: Vec<u8>,
    pub created: Instant,
    pub key: bool,
}

/// File vidéo bornée par session : une image clé remplace tout ce qui
/// attendait ; si le socket ralentit (Wi-Fi, décodage), les deltas en file
/// sont abandonnés et une image clé est demandée plutôt que d'empiler une
/// image de plus en plus ancienne. L'audio et le texte restent prioritaires.
pub struct VideoBacklog {
    pub items: VecDeque<VideoItem>,
    pub pending_init: Option<String>,
    pub dropping: bool,
    pub dropped_frames: u64,
    pub key_requests: u64,
}

impl VideoBacklog {
    pub fn new() -> Self {
        Self {
            items: VecDeque::new(),
            pending_init: None,
            dropping: false,
            dropped_frames: 0,
            key_requests: 0,
        }
    }

    pub fn push_init(&mut self, text: String) {
        self.pending_init = Some(text);
    }

    pub fn push_frame(&mut self, packet: Vec<u8>, key: bool, ctl: &VideoCtl) -> bool {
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
    /// Recréer le pipeline d'encodage au changement de résolution au lieu de
    /// changer les caps de `scalecaps` à chaud : sur `pipewiresrc` de KWin
    /// (gremote), changer les caps aval fige le flux après quelques images
    /// (mesuré 29/12/2026 : 0 image/s après `scale`, 60 i/s en recréant) ;
    /// Gshine garde le changement à chaud car gamescope 3.17.2 crashe sur une
    /// reconnexion PipeWire pendant la peinture.
    pub restart_on_scale: bool,
    /// Plafond de cadence en images/s pour les sources dont la cadence réelle
    /// est inconnue (screencast KWin : 60 à 144 Hz selon l'écran) : sonde
    /// temporelle dans le helper GStreamer. None = pas de plafond (Gshine
    /// décime déjà par ratio via `stream_fps`).
    pub fps_cap: Option<u32>,
    /// Plafond de quantizer gremote (`max-qp=30`) ; None = CBR par défaut
    /// de Gshine/qualité adaptative.
    pub encoder_max_qp: Option<u32>,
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
            restart_on_scale: false,
            fps_cap: None,
            encoder_max_qp: None,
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
pub fn video_session_thread(
    live: Arc<LiveSource>,
    video: Arc<Mutex<VideoBacklog>>,
    notify: Arc<Notify>,
    ctl: Arc<VideoCtl>,
    quality: Arc<Mutex<SessionQuality>>,
    cursor_sink: Option<Arc<dyn Fn(String) + Send + Sync>>,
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
        run_encoder_for_source(
            &src,
            gen,
            &live,
            &video,
            &notify,
            &ctl,
            &quality,
            cursor_sink.clone(),
        );
    }
}

pub fn run_encoder_for_source(
    src: &Arc<CaptureSource>,
    gen: u64,
    live: &Arc<LiveSource>,
    video: &Arc<Mutex<VideoBacklog>>,
    notify: &Arc<Notify>,
    ctl: &Arc<VideoCtl>,
    quality: &Arc<Mutex<SessionQuality>>,
    cursor_sink: Option<Arc<dyn Fn(String) + Send + Sync>>,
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
        let (scale, bitrate, stream_cap, stream_fps, restart_on_scale, fps_cap, encoder_max_qp) = {
            let q = quality.lock().unwrap();
            (
                q.scale,
                q.bitrate,
                q.stream_cap.clone(),
                q.stream_fps,
                q.restart_on_scale,
                q.fps_cap,
                q.encoder_max_qp,
            )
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
                max_qp: encoder_max_qp,
            };
            match crate::media::spawn_video_encoder_direct(
                &cfg,
                src.node_id,
                src.fps,
                fps_cap,
                cursor_sink.clone(),
            ) {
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
        if (out_w != cur_w || out_h != cur_h) && restart_on_scale {
            // Backend KWin : on recrée le pipeline à la nouvelle taille (même
            // nœud PipeWire du screencast, qui survit) au lieu de toucher les
            // caps aval — voir `restart_on_scale`.
            cleanup(&mut child, &mut reader);
            std::thread::sleep(Duration::from_millis(30));
            continue;
        }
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

pub fn send_encoder_command(child: &mut Option<std::process::Child>, cmd: &str) -> bool {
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
pub const BITRATE_UP_MIN_RATIO: f64 = 0.10;
pub const BITRATE_UP_MIN_INTERVAL: Duration = Duration::from_secs(3);

pub fn bitrate_command_due(current: u32, next: u32, since_last_cmd: Option<Duration>) -> bool {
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

pub fn effective_stream_fps(source_fps: u32, cap: Option<u32>) -> u32 {
    match cap {
        Some(f) if f > 0 && f < source_fps => f,
        _ => source_fps,
    }
}

pub fn encoder_reader(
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

pub async fn audio_session_task(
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
