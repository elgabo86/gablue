//! Boucle réseau du client natif : WebSocket unique (comme Gshine), envoi
//! des entrées/messages de contrôle, réception des messages JSON et des
//! paquets binaires (vidéo H.264/AVCC et audio Opus). Le flux vidéo est
//! acquitté (`ws_ack`) pour la fenêtre en vol du serveur ; `ws_ping` mesure
//! le RTT.

use std::io::ErrorKind;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error as WsError, Message};

use gshine_core::util::now_ms;
use winit::event_loop::EventLoopProxy;

use super::audio::AudioCmd;
use super::decoder::{DecodeCmd, FrameSink};
use crate::UserEvent;

pub struct NetConfig {
    pub url: String,
    pub audio_enabled: bool,
    pub clipboard_enabled: bool,
    pub exit_after: Option<f64>,
    pub stats: bool,
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    let val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    for pair in bytes.chunks_exact(2) {
        out.push((val(pair[0])? << 4) | val(pair[1])?);
    }
    Some(out)
}

/// AVCC (NAL à longueur 4 octets) → Annex B ; sur une image clé, SPS/PPS de
/// `video_init` sont préfixés (le serveur les retire du payload AVCC).
fn avcc_to_annexb(payload: &[u8], key: bool, sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + sps.len() + pps.len() + 40);
    // Délimiteur d'access unit (AUD) : h264parse n'émet une image qu'à la
    // tête de l'AU suivante ; le préfixe AUD fixe la frontière sans attendre
    // la slice suivante (une seule image de retard au lieu de plusieurs).
    out.extend_from_slice(&[0, 0, 0, 1, 0x09, 0xf0]);
    if key {
        if !sps.is_empty() {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(sps);
        }
        if !pps.is_empty() {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(pps);
        }
    }
    let mut i = 0usize;
    while i + 4 <= payload.len() {
        let n = u32::from_be_bytes([payload[i], payload[i + 1], payload[i + 2], payload[i + 3]])
            as usize;
        i += 4;
        if n == 0 || i + n > payload.len() {
            break;
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(&payload[i..i + n]);
        i += n;
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_net(
    cfg: NetConfig,
    proxy: EventLoopProxy<UserEvent>,
    outbox: Receiver<String>,
    decoder_tx: Sender<DecodeCmd>,
    audio_tx: Option<std::sync::mpsc::SyncSender<AudioCmd>>,
    sink: Arc<FrameSink>,
    clock_offset: Arc<AtomicU64>,
) {
    thread::Builder::new()
        .name("gremote-net".to_string())
        .spawn(move || {
            match net_loop(
                cfg, proxy.clone(), outbox, decoder_tx, audio_tx, sink, clock_offset,
            ) {
                Ok(reason) => {
                    if reason != "durée de test écoulée" {
                        eprintln!("[CLIENT] fermeture : {}", reason);
                    }
                    let _ = proxy.send_event(UserEvent::Closed(reason));
                }
                Err(e) => {
                    eprintln!("[CLIENT] erreur réseau : {}", e);
                    let _ = proxy.send_event(UserEvent::Closed(e));
                }
            }
        })
        .ok();
}

/// Renvoie `Ok(motif)` quand la session se termine proprement (fermeture
/// serveur ou durée de banc écoulée) et `Err(...)` sur incident réseau.
fn net_loop(
    cfg: NetConfig,
    proxy: EventLoopProxy<UserEvent>,
    outbox: Receiver<String>,
    decoder_tx: Sender<DecodeCmd>,
    audio_tx: Option<std::sync::mpsc::SyncSender<AudioCmd>>,
    sink: Arc<FrameSink>,
    clock_offset: Arc<AtomicU64>,
) -> Result<String, String> {
    let (mut ws, _resp) =
        tungstenite::connect(cfg.url.as_str()).map_err(|e| format!("connexion {} : {}", cfg.url, e))?;
    if let MaybeTlsStream::Plain(stream) = ws.get_mut() {
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_millis(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    }
    eprintln!("[CLIENT] connecté à {}", cfg.url);

    let mut rx_video_bytes: u64 = 0;
    let mut last_ack_bytes: u64 = 0;
    let mut last_ack_at = Instant::now();
    let mut last_rtt: Option<f64> = None;
    let mut last_ping_at = Instant::now() - Duration::from_secs(5);
    let mut ping_t0: Option<f64> = None;
    let mut sps: Vec<u8> = Vec::new();
    let mut pps: Vec<u8> = Vec::new();
    let mut video_w: u32 = 0;
    let mut video_h: u32 = 0;
    let mut video_init_at: Option<Instant> = None;
    let mut last_first_key_req = Instant::now() - Duration::from_secs(5);
    let mut started = Instant::now();
    let mut last_stats_at = Instant::now();
    let mut stat_bytes: u64 = 0;
    let mut stat_frames: u64 = 0;
    let mut last_stat_frames: u64 = 0;

    let send_text = |ws: &mut tungstenite::WebSocket<MaybeTlsStream<std::net::TcpStream>>,
                         text: &str|
     -> Result<(), String> {
        ws.send(Message::Text(text.to_string().into()))
            .map_err(|e| format!("envoi WS : {}", e))
    };

    loop {
        // 1. Envoyer tout ce qui est en attente (entrées, resize, presse-papiers).
        while let Ok(text) = outbox.try_recv() {
            send_text(&mut ws, &text)?;
        }

        // 2. Lire un message (timeout court pour réagir aux entrées).
        match ws.read() {
            Ok(Message::Text(text)) => {
                let Ok(msg) = serde_json::from_str::<Value>(text.as_str()) else {
                    continue;
                };
                let typ = msg
                    .get("t")
                    .and_then(|v| v.as_str())
                    .or_else(|| msg.get("type").and_then(|v| v.as_str()))
                    .unwrap_or("");
                match typ {
                    "hello" => {
                        let kind = msg
                            .get("kind")
                            .and_then(|v| v.as_str())
                            .unwrap_or("physical")
                            .to_string();
                        let width = msg.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let height = msg.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let audio = msg.get("audio").and_then(|v| v.as_bool()).unwrap_or(false);
                        let clipboard = msg
                            .get("clipboard")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let xfer = msg
                            .get("xfer")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        send_text(
                            &mut ws,
                            &json!({"t": "audio", "enabled": cfg.audio_enabled}).to_string(),
                        )?;
                        send_text(
                            &mut ws,
                            &json!({
                                "t": "clipboard_enabled",
                                "enabled": cfg.clipboard_enabled && clipboard
                            })
                            .to_string(),
                        )?;
                        let _ = proxy.send_event(UserEvent::Hello {
                            kind,
                            width,
                            height,
                            audio,
                            clipboard,
                            xfer,
                        });
                    }
                    "video_init" => {
                        let width = msg.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let height = msg.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        sps = msg
                            .get("sps")
                            .and_then(|v| v.as_str())
                            .and_then(hex_decode)
                            .unwrap_or_default();
                        pps = msg
                            .get("pps")
                            .and_then(|v| v.as_str())
                            .and_then(hex_decode)
                            .unwrap_or_default();
                        if std::env::var("GREMOTE_CLIENT_DEBUG").ok().as_deref() == Some("1") {
                            eprintln!("[NET] video_init {}×{} sps={} pps={}", width, height, sps.len(), pps.len());
                        }
                        if width > 0 && height > 0 {
                            video_w = width;
                            video_h = height;
                            let _ = decoder_tx.send(DecodeCmd::Init { width, height });
                            let _ = proxy.send_event(UserEvent::VideoInit { width, height });
                            video_init_at = Some(Instant::now());
                        }
                    }
                    "audio_init" => {
                        let _ = proxy.send_event(UserEvent::AudioInit);
                    }
                    "ws_pong" => {
                        let recv = now_ms();
                        if let Some(t0) = msg.get("t0").and_then(|v| v.as_f64()) {
                            let rtt = (recv - t0).max(0.0);
                            if rtt < 5000.0 {
                                last_rtt = Some(rtt);
                                if let Some(ts) = msg.get("ts").and_then(|v| v.as_f64()) {
                                    let off = ts - (t0 + recv) / 2.0;
                                    clock_offset.store(off.to_bits(), Ordering::SeqCst);
                                }
                            }
                            if ping_t0 == Some(t0) {
                                ping_t0 = None;
                            }
                        }
                        // Le pong acquitte aussi la vidéo si le serveur a lu `v`.
                    }
                    "clipboard" => {
                        if let Some(text) = msg.get("text").and_then(|v| v.as_str()) {
                            if cfg.clipboard_enabled {
                                let _ = proxy.send_event(UserEvent::Clipboard(text.to_string()));
                            }
                        }
                    }
                    "resize_ack" => {
                        let width = msg.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let height = msg.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let applied =
                            msg.get("applied").and_then(|v| v.as_bool()).unwrap_or(false);
                        let _ = proxy.send_event(UserEvent::ResizeAck {
                            width,
                            height,
                            applied,
                        });
                    }
                    "kind" => {
                        let kind = msg
                            .get("kind")
                            .and_then(|v| v.as_str())
                            .unwrap_or("physical")
                            .to_string();
                        let width = msg.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let height = msg.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let _ = proxy.send_event(UserEvent::Kind {
                            kind,
                            width,
                            height,
                        });
                    }
                    "cursor" => {
                        if let Some(shape) = gremote_stream::cursor::parse_ws_message(&msg) {
                            let _ = proxy.send_event(UserEvent::Cursor(shape));
                        }
                    }
                    "video_drop" => {}
                    _ => {}
                }
            }
            Ok(Message::Binary(data)) => {
                if data.len() < 14 {
                    continue;
                }
                let kind = data[0];
                let seq = u32::from_le_bytes([data[1], data[2], data[3], data[4]]);
                let sent_ms = f64::from_le_bytes([
                    data[5], data[6], data[7], data[8], data[9], data[10], data[11], data[12],
                ]);
                let flags = data[13];
                let payload = &data[14..];
                if kind == 1 {
                    rx_video_bytes += data.len() as u64;
                    stat_bytes += data.len() as u64;
                    stat_frames += 1;
                    let key = (flags & 1) == 1;
                    let avcc = (flags & 2) == 2;
                    let annexb = if avcc {
                        avcc_to_annexb(payload, key, &sps, &pps)
                    } else {
                        let mut buf = Vec::with_capacity(payload.len() + 6);
                        buf.extend_from_slice(&[0, 0, 0, 1, 0x09, 0xf0]);
                        buf.extend_from_slice(payload);
                        buf
                    };
                    if !annexb.is_empty() && video_w > 0 && video_h > 0 {
                        let _ = decoder_tx.send(DecodeCmd::Feed {
                            data: annexb,
                            key,
                            sent_ms,
                        });
                    }
                    let ack_due = rx_video_bytes - last_ack_bytes >= 8192
                        || last_ack_at.elapsed() >= Duration::from_millis(10);
                    if ack_due {
                        let rtt = last_rtt.unwrap_or(20.0).round() as u64;
                        send_text(
                            &mut ws,
                            &json!({"t": "ws_ack", "v": rx_video_bytes, "rtt": rtt}).to_string(),
                        )?;
                        last_ack_bytes = rx_video_bytes;
                        last_ack_at = Instant::now();
                    }
                    let _ = seq;
                } else if kind == 2 {
                    if let Some(tx) = audio_tx.as_ref() {
                        let _ = tx.try_send(AudioCmd::Packet(payload.to_vec()));
                    }
                }
            }
            Ok(Message::Close(_)) => return Ok("connexion fermée par le serveur".to_string()),
            Ok(_) => {}
            Err(WsError::Io(e))
                if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {}
            Err(WsError::ConnectionClosed) => return Ok("connexion fermée".to_string()),
            Err(e) => return Err(format!("lecture WS : {}", e)),
        }

        // 3. Ping périodique (RTT + acquittement de la vidéo).
        if last_ping_at.elapsed() >= Duration::from_millis(500) && ping_t0.is_none() {
            let t0 = now_ms();
            ping_t0 = Some(t0);
            last_ping_at = Instant::now();
            send_text(
                &mut ws,
                &json!({"t": "ws_ping", "v": rx_video_bytes, "t0": t0}).to_string(),
            )?;
            last_ack_bytes = rx_video_bytes;
            last_ack_at = Instant::now();
        }

        // 3b. Première image : si une seule image clé est arrivée sans suite
        // (bureau statique), le décodeur attend l'AU suivante ; on redemande
        // une image clé jusqu'à la première image décodée.
        if let Some(t0) = video_init_at {
            if sink.frames.load(Ordering::SeqCst) == 0
                && t0.elapsed() >= Duration::from_millis(400)
                && last_first_key_req.elapsed() >= Duration::from_millis(500)
            {
                last_first_key_req = Instant::now();
                send_text(&mut ws, "{\"t\":\"keyframe\"}")?;
            }
            if sink.frames.load(Ordering::SeqCst) > 0 {
                video_init_at = None;
            }
        }

        // 4. Statistiques et durée de banc.
        if cfg.stats && last_stats_at.elapsed() >= Duration::from_secs(2) {
            let secs = last_stats_at.elapsed().as_secs_f64();
            let kbit = stat_bytes as f64 * 8.0 / secs / 1000.0;
            let dec_frames = sink.frames.load(Ordering::SeqCst);
            let fps = (dec_frames.saturating_sub(last_stat_frames)) as f64 / secs;
            eprintln!(
                "[CLIENT] débit={:.0} kbit/s trames={} décodées={:.1} img/s RTT={:.1} ms",
                kbit,
                stat_frames,
                fps,
                last_rtt.unwrap_or(0.0)
            );
            last_stats_at = Instant::now();
            stat_bytes = 0;
            stat_frames = 0;
            last_stat_frames = dec_frames;
        }
        if let Some(limit) = cfg.exit_after {
            if started.elapsed().as_secs_f64() >= limit {
                return Ok("durée de test écoulée".to_string());
            }
        }
        let _ = &mut started;
    }
}
