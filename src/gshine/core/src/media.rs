use std::io::{BufReader, Read};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use libloading::Library;

use crate::settings::scaled_dims;
use crate::util::log;

pub const AUDIO_RATE: u32 = 48000;
pub const AUDIO_CHANNELS: u32 = 2;
pub const AUDIO_CHUNK_SAMPLES: usize = 480;
pub const AUDIO_CHUNK_BYTES: usize = AUDIO_CHUNK_SAMPLES * 2 * 2;
pub const AUDIO_QUEUE_CHUNKS: usize = 16;

#[allow(dead_code)]
#[derive(Clone)]
pub struct VideoFrame {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub seq: u64,
    pub cap_ts: f64,
}

#[allow(dead_code)]
pub struct CaptureSource {
    pub id: u64,
    pub node_id: i32,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    frame: Mutex<Option<Arc<VideoFrame>>>,
    frame_cv: Condvar,
    stop: AtomicBool,
    video_child: Mutex<Option<Child>>,
    audio_child: Mutex<Option<Child>>,
    video_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    audio_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    pub audio_tx: Option<tokio::sync::broadcast::Sender<(u64, Vec<u8>)>>,
    pub audio_seq: AtomicU64,
}

fn padded_i420_size(width: usize, height: usize) -> usize {
    let y_stride = (width + 3) / 4 * 4;
    let uv_w = width / 2;
    let uv_stride = (uv_w + 3) / 4 * 4;
    y_stride * height + 2 * uv_stride * (height / 2)
}

pub fn pack_i420(data: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
        return None;
    }
    let uv_w = width / 2;
    let uv_h = height / 2;
    let expected = width * height + 2 * uv_w * uv_h;
    if data.len() == expected {
        return Some(data.to_vec());
    }
    let y_stride = (width + 3) / 4 * 4;
    let uv_stride = (uv_w + 3) / 4 * 4;
    let padded = y_stride * height + 2 * uv_stride * uv_h;
    if data.len() != padded {
        return None;
    }
    let mut out = Vec::with_capacity(expected);
    let mut offset = 0usize;
    for (rows, stride, row_bytes) in [
        (height, y_stride, width),
        (uv_h, uv_stride, uv_w),
        (uv_h, uv_stride, uv_w),
    ] {
        for row in 0..rows {
            let start = offset + row * stride;
            out.extend_from_slice(&data[start..start + row_bytes]);
        }
        offset += stride * rows;
    }
    Some(out)
}

impl CaptureSource {
    pub fn start(
        id: u64,
        node_id: i32,
        sink_name: &str,
        width: u32,
        height: u32,
        fps: u32,
        audio_enabled: bool,
        capture_video: bool,
    ) -> Result<Arc<Self>, String> {
        use std::os::unix::process::CommandExt;
        let mut vchild_opt: Option<Child> = None;
        let mut vstdout_opt: Option<ChildStdout> = None;
        if capture_video {
            let desc = format!(
                "pipewiresrc target-object={} ! queue leaky=downstream max-size-buffers=1 ! \
                 videoconvert n-threads=4 ! videoscale ! \
                 video/x-raw,format=I420,width={},height={} ! fdsink fd=1",
                node_id, width, height
            );
            let mut vcmd = Command::new("gst-launch-1.0");
            vcmd.arg("-q")
                .args(desc.split_whitespace())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            vcmd.process_group(0);
            let mut vchild = vcmd
                .spawn()
                .map_err(|e| format!("impossible de démarrer la capture vidéo GStreamer: {}", e))?;
            let vstdout = vchild.stdout.take().ok_or_else(|| "stdout vidéo absent".to_string())?;
            if let Some(verr) = vchild.stderr.take() {
                std::thread::spawn(move || {
                    use std::io::BufRead;
                    for line in BufReader::new(verr).lines().map_while(Result::ok) {
                        if !line.trim().is_empty() {
                            log("GST", &format!("video erreur: {}", line));
                        }
                    }
                });
            }
            vstdout_opt = Some(vstdout);
            vchild_opt = Some(vchild);
        } else {
            log(
                "VIDEO",
                &format!(
                    "capture PipeWire node {} → encodage direct par session ({}x{}@{})",
                    node_id, width, height, fps
                ),
            );
        }

        let (audio_tx, achild, _athread) = if audio_enabled {
            let adesc = format!(
                "pulsesrc device={}.monitor buffer-time=10000 latency-time=5000 ! \
                 queue leaky=downstream max-size-buffers=16 ! \
                 audioconvert ! audioresample ! audio/x-raw,format=S16LE,rate={},channels={} ! fdsink fd=1",
                sink_name, AUDIO_RATE, AUDIO_CHANNELS
            );
            let mut acmd = Command::new("gst-launch-1.0");
            acmd.arg("-q")
                .args(adesc.split_whitespace())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            acmd.process_group(0);
            match acmd.spawn() {
                Ok(mut ach) => {
                    let aout = ach.stdout.take();
                    if let Some(aerr) = ach.stderr.take() {
                        std::thread::spawn(move || {
                            use std::io::BufRead;
                            for line in BufReader::new(aerr).lines().map_while(Result::ok) {
                                if !line.trim().is_empty() {
                                    log("GST", &format!("audio erreur: {}", line));
                                }
                            }
                        });
                    }
                    let (tx, _rx) = tokio::sync::broadcast::channel::<(u64, Vec<u8>)>(AUDIO_QUEUE_CHUNKS);
                    (Some((tx, aout)), Some(ach), true)
                }
                Err(exc) => {
                    log("AUDIO", &format!("capture audio indisponible ({}) — stream vidéo seul", exc));
                    (None, None, false)
                }
            }
        } else {
            (None, None, false)
        };

        let (audio_tx_opt, aout) = match audio_tx {
            Some((tx, out)) => (Some(tx), out),
            None => (None, None),
        };

        let source = Arc::new(CaptureSource {
            id,
            node_id,
            width,
            height,
            fps,
            frame: Mutex::new(None),
            frame_cv: Condvar::new(),
            stop: AtomicBool::new(false),
            video_child: Mutex::new(vchild_opt),
            audio_child: Mutex::new(achild),
            video_thread: Mutex::new(None),
            audio_thread: Mutex::new(None),
            audio_tx: audio_tx_opt.clone(),
            audio_seq: AtomicU64::new(0),
        });

        // thread vidéo (uniquement en mode capture centrale classique)
        let src_v = source.clone();
        if let Some(vstdout) = vstdout_opt {
        let vthread = std::thread::spawn(move || {
            let mut reader = BufReader::new(vstdout);
            let w = width as usize;
            let h = height as usize;
            let ps = padded_i420_size(w, h);
            let mut buf = vec![0u8; ps];
            let mut seq = 0u64;
            let mut bad_logged = false;
            loop {
                if src_v.stop.load(Ordering::SeqCst) {
                    break;
                }
                match reader.read_exact(&mut buf) {
                    Ok(_) => {}
                    Err(e) => {
                        if !src_v.stop.load(Ordering::SeqCst) {
                            log("VIDEO", &format!("capture vidéo terminée: {}", e));
                        }
                        break;
                    }
                }
                let tight = match pack_i420(&buf, w, h) {
                    Some(d) => d,
                    None => {
                        if !bad_logged {
                            bad_logged = true;
                            log(
                                "VIDEO",
                                &format!("tampon de taille inattendue {} (attendu {})", buf.len(), w * h * 3 / 2),
                            );
                        }
                        continue;
                    }
                };
                seq += 1;
                let cap_ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs_f64())
                    .unwrap_or(0.0);
                if seq <= 2 || seq % 300 == 1 {
                    let y_plane = &tight[..w * h];
                    let step = (y_plane.len() / 4096).max(1);
                    let mut sum = 0u64;
                    let mut count = 0u64;
                    let mut i = 0;
                    while i < y_plane.len() {
                        sum += y_plane[i] as u64;
                        count += 1;
                        i += step;
                    }
                    let mean = if count > 0 { sum as f64 / count as f64 } else { 0.0 };
                    log(
                        "VIDEO",
                        &format!(
                            "image {} capturée ({} octets, luminance moyenne ~{:.1})",
                            seq,
                            tight.len(),
                            mean
                        ),
                    );
                }
                {
                    let mut f = src_v.frame.lock().unwrap();
                    *f = Some(Arc::new(VideoFrame {
                        data: tight,
                        width,
                        height,
                        seq,
                        cap_ts,
                    }));
                    src_v.frame_cv.notify_all();
                }
            }
        });
        *source.video_thread.lock().unwrap() = Some(vthread);
        }

        if let (Some(tx), Some(aout)) = (audio_tx_opt, aout) {
            let src_a = source.clone();
            let athread = std::thread::spawn(move || {
                let mut reader = BufReader::new(aout);
                let mut buf = vec![0u8; AUDIO_CHUNK_BYTES];
                let mut first_log = true;
                loop {
                    if src_a.stop.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Err(e) = reader.read_exact(&mut buf) {
                        if !src_a.stop.load(Ordering::SeqCst) {
                            log("AUDIO", &format!("capture audio terminée: {}", e));
                        }
                        break;
                    }
                    if src_a.audio_seq.load(Ordering::SeqCst) == 0 {
                        log("AUDIO", "premier bloc PCM capturé sur le moniteur du sink");
                    }
                    if first_log {
                        let has_sound = buf
                            .chunks_exact(2)
                            .any(|c| i16::from_le_bytes([c[0], c[1]]) != 0);
                        if has_sound {
                            first_log = false;
                            log("AUDIO", "premier son capturé sur le moniteur du sink");
                        }
                    }
                    let seq = src_a.audio_seq.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ = tx.send((seq, buf.clone()));
                }
            });
            *source.audio_thread.lock().unwrap() = Some(athread);
        }

        log(
            "VIDEO",
            &format!(
                "capture PipeWire node {} → {}x{}@{} I420",
                node_id, width, height, fps
            ),
        );
        if source.audio_tx.is_some() {
            log(
                "AUDIO",
                &format!(
                    "capture du moniteur PulseAudio {}.monitor ({} Hz stéréo)",
                    sink_name, AUDIO_RATE
                ),
            );
        }
        Ok(source)
    }

    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    #[allow(dead_code)]
    pub fn wait_frame(&self, after_seq: u64, timeout: Duration) -> Option<Arc<VideoFrame>> {
        let mut guard = self.frame.lock().unwrap();
        let deadline = Instant::now() + timeout;
        loop {
            if self.stop.load(Ordering::SeqCst) {
                return None;
            }
            if let Some(frame) = guard.as_ref() {
                if frame.seq != after_seq {
                    return Some(frame.clone());
                }
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            let (g, _) = self
                .frame_cv
                .wait_timeout(guard, deadline.saturating_duration_since(now))
                .unwrap();
            guard = g;
        }
    }

    pub fn stop(&self) {
        if self.stop.swap(true, Ordering::SeqCst) {
            return;
        }
        self.frame_cv.notify_all();
        for slot in [&self.video_child, &self.audio_child] {
            if let Some(mut child) = slot.lock().unwrap().take() {
                let pid = child.id() as i32;
                unsafe {
                    libc::killpg(pid, libc::SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        if let Some(t) = self.video_thread.lock().unwrap().take() {
            let _ = t.join();
        }
        if let Some(t) = self.audio_thread.lock().unwrap().take() {
            let _ = t.join();
        }
        log("GST", "pipelines de capture arrêtés");
    }
}

pub struct LiveInner {
    pub current: Option<Arc<CaptureSource>>,
    pub gen: u64,
}

pub struct LiveSource {
    pub inner: Mutex<LiveInner>,
    pub cv: Condvar,
    watch_tx: tokio::sync::watch::Sender<Option<Arc<CaptureSource>>>,
    pub audio_enabled: AtomicBool,
    pub shutdown: AtomicBool,
}

impl LiveSource {
    pub fn new(audio_enabled: bool) -> Self {
        let (watch_tx, _rx) = tokio::sync::watch::channel(None);
        Self {
            inner: Mutex::new(LiveInner {
                current: None,
                gen: 0,
            }),
            cv: Condvar::new(),
            watch_tx,
            audio_enabled: AtomicBool::new(audio_enabled),
            shutdown: AtomicBool::new(false),
        }
    }

    pub fn attach(&self, source: Arc<CaptureSource>) {
        {
            let mut inner = self.inner.lock().unwrap();
            inner.current = Some(source.clone());
            inner.gen += 1;
        }
        self.cv.notify_all();
        self.watch_tx.send_replace(Some(source));
    }

    pub fn detach(&self) {
        {
            let mut inner = self.inner.lock().unwrap();
            inner.current = None;
            inner.gen += 1;
        }
        self.cv.notify_all();
        self.watch_tx.send_replace(None);
    }

    pub fn current_gen(&self) -> u64 {
        self.inner.lock().unwrap().gen
    }

    pub fn current(&self) -> Option<Arc<CaptureSource>> {
        self.inner.lock().unwrap().current.clone()
    }

    pub fn wait_change(
        &self,
        seen_gen: u64,
        stop: &AtomicBool,
    ) -> Option<(u64, Option<Arc<CaptureSource>>)> {
        let mut inner = self.inner.lock().unwrap();
        loop {
            if stop.load(Ordering::SeqCst) || self.shutdown.load(Ordering::SeqCst) {
                return None;
            }
            if inner.gen != seen_gen {
                return Some((inner.gen, inner.current.clone()));
            }
            inner = self.cv.wait(inner).unwrap();
        }
    }

    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<Option<Arc<CaptureSource>>> {
        self.watch_tx.subscribe()
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.cv.notify_all();
    }
}

pub struct EncoderConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub out_w: u32,
    pub out_h: u32,
    pub bitrate: u32,
    /// Plafond de quantizer (`vah264enc max-qp`) : `None` = défaut
    /// GStreamer (Gshine/qualité adaptative inchangés) ; gremote plafonne à
    /// 30 pour éviter les premières images très floues du CBR sans changer
    /// le CBR ni le débit cible (TK-25, VBR écarté après mesure réelle).
    pub max_qp: Option<u32>,
}

/// Intervalle maximal entre deux images clés périodiques (60 fps → ~17 s,
/// max 1024 de vah264enc). Une image clé 1080p fait 50–70 Ko d'un coup et
/// provoque une micro-saccade à chaque envoi sur un lien tunnel ; le transport
/// WS/TCP ne perd pas de paquets et la page demande une image clé à la volée
/// (resync/erreur décodeur) via `force_key`, donc les clés périodiques sont
/// seulement un garde-fou.
pub const H264_KEY_INT_MAX: u32 = 1024;

/// Encodeur H.264 direct : consomme le flux PipeWire de gamescope dans le
/// processus d'encodage de la session, sans relais raw par stdin/stdout.
pub fn spawn_video_encoder_direct(
    cfg: &EncoderConfig,
    node_id: i32,
    source_fps: u32,
    max_fps: Option<u32>,
    cursor_sink: Option<Arc<dyn Fn(String) + Send + Sync>>,
) -> Result<Child, String> {
    let kbps = (cfg.bitrate / 1000).max(1);
    let eff_fps = cfg.fps.max(1);
    let source_fps = source_fps.max(1);
    // Le flux gamescope arrive avec des timestamps à 0 : do-timestamp=true
    // donne des PTS valides à la source.
    // videoscale/capsfilter restent en place pendant toute la vie de la
    // session : le helper modifie leurs propriétés à chaud (scale/bitrate/
    // key) et décime la cadence par sonde de pad (fps), sans jamais recréer
    // pipewiresrc. Sur gamescope 3.17 une reconnexion PipeWire pendant
    // paint_pipewire déclenche un SIGSEGV (destroy_buffer/vulkan_screenshot).
    let parts: Vec<String> = vec![
        format!("pipewiresrc target-object={} do-timestamp=true", node_id),
        "queue leaky=downstream max-size-buffers=1".to_string(),
        "videoconvert n-threads=4".to_string(),
        "videoscale n-threads=4".to_string(),
        // videoscale sort directement en NV12 : un seul passage de conversion.
        // Sans framerate dans les caps, vah264enc CBR suppose 30 i/s : le
        // helper compense la propriété bitrate selon la cadence réelle
        // (fps_state["target"]) pour un débit effectif exact à 60 i/s.
        format!(
            "capsfilter name=scalecaps caps=video/x-raw,format=NV12,width={},height={}",
            cfg.out_w, cfg.out_h
        ),
        h264_encoder_params(kbps, cfg.max_qp, H264_KEY_INT_MAX),
        "video/x-h264,profile=constrained-baseline".to_string(),
        // h264parse nommé "parse" reçoit les événements force-key-unit du
        // helper persistant (IDR immédiat sans redémarrer l'encodeur).
        "h264parse config-interval=-1 name=parse".to_string(),
        "video/x-h264,stream-format=byte-stream,alignment=au".to_string(),
        "multipartmux boundary=GSTFRAME".to_string(),
        "fdsink fd=1".to_string(),
    ];
    let desc = parts.join(" ! ");
    let python = std::env::var("GSHINE_GST_PYTHON")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "/usr/bin/python3".to_string());
    let mut cmd = Command::new(python);
    cmd.arg("-c")
        .arg(include_str!("gst_helper.py"))
        .arg(&desc)
        .arg(source_fps.to_string())
        .arg(eff_fps.to_string())
        .arg(cfg.out_w.to_string())
        .arg(cfg.out_h.to_string())
        // Plafond de cadence (0 = aucun) : sondes temporelle de gst_helper.py.
        .arg(max_fps.unwrap_or(0).to_string())
        // Détection de changement sec + image clé immédiate : gremote seulement
        // (fps_cap fourni), Gshine/gamescope garde son comportement.
        .arg(if max_fps.is_some() { "1" } else { "0" })
        .env("PYTHONUNBUFFERED", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Curseur distant (gremote) : le crochet LD_PRELOAD lit SPA_META_Cursor
    // sur les buffers du seul `pipewiresrc` du pipeline et écrit les
    // changements sur un tube dédié (KWin n'accepte pas un second
    // consommateur de son nœud : il affame la vidéo).
    let mut cursor_pipe: Option<(
        std::os::unix::net::UnixStream,
        std::os::unix::net::UnixStream,
        Arc<dyn Fn(String) + Send + Sync>,
    )> = None;
    if let Some(sink) = cursor_sink {
        match std::os::unix::net::UnixStream::pair() {
            Ok((rd, wr)) => {
                use std::os::fd::AsRawFd;
                let fd = wr.as_raw_fd();
                // Le descripteur doit survivre à l'exec du helper Python.
                unsafe {
                    let flags = libc::fcntl(fd, libc::F_GETFD);
                    if flags >= 0 {
                        libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC);
                    }
                }
                cmd.env("GREMOTE_CURSOR_FD", fd.to_string());
                let hook = std::env::var("GREMOTE_CURSOR_HOOK")
                    .ok()
                    .filter(|v| !v.trim().is_empty())
                    .unwrap_or_else(|| "/usr/lib64/gremote-cursor-hook.so".to_string());
                cmd.env("LD_PRELOAD", hook);
                cursor_pipe = Some((rd, wr, sink));
            }
            Err(e) => log("CURSEUR", &format!("tube curseur indisponible : {}", e)),
        }
    }
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("pipeline d'encodage VAAPI H264 direct indisponible: {}", e))?;
    if let Some((rd, wr, sink)) = cursor_pipe {
        drop(wr);
        let _ = std::thread::Builder::new()
            .name("gremote-cursor-hook".to_string())
            .spawn(move || {
                use std::io::BufRead;
                for line in BufReader::new(rd).lines().map_while(Result::ok) {
                    let line = line.trim();
                    if !line.is_empty() {
                        sink(line.to_string());
                    }
                }
            });
    }
    if let Some(gerr) = child.stderr.take() {
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in BufReader::new(gerr).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    log("GST", &format!("encodeur direct: {}", line));
                }
            }
        });
    }
    Ok(child)
}

/// Paramètres `vah264enc` du pipeline direct : CBR historique de Gshine et
/// gremote ; `max_qp` plafonne le quantizer (gremote : 30) pour que les
/// premières images / images clés ne partent pas trop floues. Le VBR a été
/// testé puis écarté : sur bureau réel gen1 il sous-alimente (797 kbit/s
/// contre 1225 en CBR) et la qualité perçue baisse.
pub fn h264_encoder_params(kbps: u32, max_qp: Option<u32>, key_int_max: u32) -> String {
    let qp = max_qp
        .map(|q| format!(" max-qp={}", q.clamp(1, 51)))
        .unwrap_or_default();
    format!(
        "vah264enc name=enc bitrate={} rate-control=cbr{} key-int-max={} b-frames=0 ref-frames=1 target-usage=1",
        kbps, qp, key_int_max
    )
}

#[allow(dead_code)]
pub fn spawn_video_encoder(cfg: &EncoderConfig) -> Result<Child, String> {
    let in_bytes = (cfg.width as usize) * (cfg.height as usize) * 3 / 2;
    let kbps = (cfg.bitrate / 1000).max(1);
    let scale_part = if cfg.out_w != cfg.width || cfg.out_h != cfg.height {
        format!(
            "videoscale n-threads=4 ! video/x-raw,format=I420,width={},height={} ! ",
            cfg.out_w, cfg.out_h
        )
    } else {
        String::new()
    };
    let desc = format!(
        "fdsrc fd=0 blocksize={} ! rawvideoparse format=i420 width={} height={} framerate={}/1 ! \
         videoconvert n-threads=4 ! {}videoconvert n-threads=4 ! \
         video/x-raw,format=NV12,width={},height={} ! \
         vah264enc name=enc bitrate={} rate-control=cbr key-int-max={} b-frames=0 ref-frames=1 target-usage=1 ! \
         video/x-h264,profile=constrained-baseline ! h264parse config-interval=-1 ! \
         video/x-h264,stream-format=byte-stream ! fdsink fd=1",
        in_bytes, cfg.width, cfg.height, cfg.fps, scale_part, cfg.out_w, cfg.out_h, kbps,
        H264_KEY_INT_MAX
    );
    let mut cmd = Command::new("gst-launch-1.0");
    cmd.arg("-q")
        .args(desc.split_whitespace())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
    cmd.spawn()
        .map_err(|e| format!("pipeline d'encodage VAAPI H264 indisponible: {}", e))
}

/// Indicateurs de l'en-tête binaire WS (octet 13, avant le payload).
pub const WS_FLAG_KEY: u8 = 1;
/// Le payload H.264 est déjà en AVCC (NAL préfixés de leur longueur 4 octets,
/// SPS/PPS/AUD retirés car portés par `video_init`).
pub const WS_FLAG_AVCC: u8 = 2;

/// Convertit un access unit H.264 Annex B en AVCC. Le client WebCodecs reçoit
/// directement des NAL à longueur préfixée : plus de parcours/allocation JS
/// par image sur son thread principal (fluidité et latence).
pub fn annexb_to_avcc(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len());
    let mut found = false;
    let mut i = 0usize;
    while let Some((_s, start)) = find_start(data, i) {
        let next = find_start(data, start)
            .map(|(ns, _)| ns)
            .unwrap_or(data.len());
        if start < next {
            let nal = &data[start..next];
            let typ = nal[0] & 0x1f;
            if typ != 7 && typ != 8 && typ != 9 {
                out.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                out.extend_from_slice(nal);
                found = true;
            }
        }
        i = next;
    }
    if found {
        Some(out)
    } else {
        None
    }
}

pub fn kill_encoder(child: &mut Child) {
    let pid = child.id() as i32;
    unsafe {
        libc::killpg(pid, libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub struct AccessUnit {
    pub data: Vec<u8>,
    pub key: bool,
    pub sps: Option<Vec<u8>>,
    pub pps: Option<Vec<u8>>,
}

/// Trame multipart produite par `multipartmux` après l'encodeur : chaque
/// access unit H.264 est précédée d'un en-tête `Content-Length`, ce qui permet
/// de l'émettre dès la dernière byte reçue au lieu d'attendre le début de
/// l'image suivante (une image de latence en moins).
pub struct MultipartAuFramer;

impl MultipartAuFramer {
    pub fn next_part(pending: &mut Vec<u8>) -> Option<Vec<u8>> {
        loop {
            let hdr_end = pending
                .windows(4)
                .position(|w| w == b"\r\n\r\n")?;
            let mut content_len: Option<usize> = None;
            if let Ok(text) = std::str::from_utf8(&pending[..hdr_end]) {
                for line in text.split("\r\n") {
                    if let Some(v) = line.strip_prefix("Content-Length:") {
                        if let Ok(n) = v.trim().parse::<usize>() {
                            content_len = Some(n);
                        }
                    }
                }
            }
            let data_start = hdr_end + 4;
            let Some(len) = content_len else {
                pending.drain(..data_start);
                continue;
            };
            if pending.len() < data_start + len {
                return None;
            }
            let part = pending[data_start..data_start + len].to_vec();
            pending.drain(..data_start + len);
            return Some(part);
        }
    }
}

/// Extrait clé/SPS/PPS d'un access unit H.264 Annex B complet (déjà délimité
/// par `MultipartAuFramer`).
pub struct H264AuParser {
    last_sps: Option<Vec<u8>>,
    last_pps: Option<Vec<u8>>,
}

impl H264AuParser {
    pub fn new() -> Self {
        Self {
            last_sps: None,
            last_pps: None,
        }
    }

    pub fn parse(&mut self, data: Vec<u8>) -> AccessUnit {
        let mut key = false;
        let mut i = 0usize;
        while let Some((_s, start)) = find_start(&data, i) {
            let next = find_start(&data, start)
                .map(|(ns, _)| ns)
                .unwrap_or(data.len());
            if start < next {
                let nal = &data[start..next];
                match nal[0] & 0x1f {
                    5 => key = true,
                    7 => self.last_sps = Some(nal.to_vec()),
                    8 => self.last_pps = Some(nal.to_vec()),
                    _ => {}
                }
            }
            i = next;
        }
        AccessUnit {
            data,
            key,
            sps: self.last_sps.clone(),
            pps: self.last_pps.clone(),
        }
    }
}

struct SpsBits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> SpsBits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn bit(&mut self) -> Option<u32> {
        if self.pos / 8 >= self.data.len() {
            return None;
        }
        let b = (self.data[self.pos / 8] >> (7 - (self.pos % 8))) & 1;
        self.pos += 1;
        Some(b as u32)
    }
    fn bits(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Some(v)
    }
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0u32;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        let suffix = if zeros > 0 { self.bits(zeros)? } else { 0 };
        Some(((1u32 << zeros) - 1) + suffix)
    }
    fn se(&mut self) -> Option<i32> {
        let v = self.ue()? as i64;
        let out = if v % 2 == 0 { -(v / 2) } else { (v + 1) / 2 };
        i32::try_from(out).ok()
    }
}

/// Dimensions réelles (cropped) lues dans une SPS H.264 (NAL type 7, en-tête
/// NAL inclus). Permet d'émettre un `video_init` exact après un changement de
/// résolution à chaud de l'encodeur.
pub fn sps_dimensions(sps: &[u8]) -> Option<(u32, u32)> {
    if sps.len() < 4 || (sps[0] & 0x1f) != 7 {
        return None;
    }
    // Retire les octets anti-émulation (00 00 03 -> 00 00).
    let mut rbsp = Vec::with_capacity(sps.len());
    let mut zeros = 0usize;
    for &b in &sps[1..] {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        rbsp.push(b);
        if b == 0 {
            zeros += 1;
        } else {
            zeros = 0;
        }
    }
    let mut r = SpsBits::new(&rbsp);
    let profile = r.bits(8)?;
    let _constraints = r.bits(8)?;
    let _level = r.bits(8)?;
    r.ue()?; // seq_parameter_set_id
    let mut chroma_format_idc = 1u32;
    if matches!(
        profile,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        chroma_format_idc = r.ue()?;
        if chroma_format_idc == 3 {
            r.bit()?; // separate_colour_plane_flag
        }
        r.ue()?; // bit_depth_luma_minus8
        r.ue()?; // bit_depth_chroma_minus8
        r.bit()?; // qpprime_y_zero_transform_bypass_flag
        if r.bit()? == 1 {
            let count = if chroma_format_idc != 3 { 8 } else { 12 };
            for i in 0..count {
                if r.bit()? == 1 {
                    let size = if i < 6 { 16 } else { 64 };
                    let mut last = 8i32;
                    let mut next = 8i32;
                    for _ in 0..size {
                        if next != 0 {
                            next = (last + r.se()? + 256) % 256;
                        }
                        last = if next != 0 { next } else { last };
                    }
                }
            }
        }
    }
    r.ue()?; // log2_max_frame_num_minus4
    let poc_type = r.ue()?;
    if poc_type == 0 {
        r.ue()?; // log2_max_pic_order_cnt_lsb_minus4
    } else if poc_type == 1 {
        r.bit()?; // delta_pic_order_always_zero_flag
        r.se()?;
        r.se()?;
        let n = r.ue()?;
        if n > 256 {
            return None;
        }
        for _ in 0..n {
            r.se()?;
        }
    }
    r.ue()?; // max_num_ref_frames
    r.bit()?; // gaps_in_frame_num_value_allowed_flag
    let w_mbs = r.ue()?.checked_add(1)?;
    let h_map = r.ue()?.checked_add(1)?;
    let frame_mbs_only = r.bit()?;
    if frame_mbs_only == 0 {
        r.bit()?; // mb_adaptive_frame_field_flag
    }
    r.bit()?; // direct_8x8_inference_flag
    let (mut crop_l, mut crop_r, mut crop_t, mut crop_b) = (0u32, 0u32, 0u32, 0u32);
    if r.bit()? == 1 {
        crop_l = r.ue()?;
        crop_r = r.ue()?;
        crop_t = r.ue()?;
        crop_b = r.ue()?;
    }
    let mut width = w_mbs.checked_mul(16)?;
    let mut height = (2u32.saturating_sub(frame_mbs_only))
        .checked_mul(h_map)?
        .checked_mul(16)?;
    let (sub_w, sub_h) = match chroma_format_idc {
        0 => (1u32, 2u32.saturating_sub(frame_mbs_only)),
        2 => (2u32, 2u32.saturating_sub(frame_mbs_only)),
        3 => (1u32, 2u32.saturating_sub(frame_mbs_only)),
        _ => (2u32, 2u32.saturating_sub(frame_mbs_only) * 2),
    };
    width = width.saturating_sub(crop_l.saturating_add(crop_r).saturating_mul(sub_w));
    height = height.saturating_sub(crop_t.saturating_add(crop_b).saturating_mul(sub_h));
    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return None;
    }
    Some((width, height))
}

pub struct H264Splitter {
    buf: Vec<u8>,
    pending: Vec<u8>,
    has_vcl: bool,
    has_key: bool,
    cur_has_sps: bool,
    cur_has_pps: bool,
    last_sps: Option<Vec<u8>>,
    last_pps: Option<Vec<u8>>,
}

fn find_start(buf: &[u8], from: usize) -> Option<(usize, usize)> {
    let n = buf.len();
    let mut i = from;
    while i + 2 < n {
        if buf[i] == 0 && buf[i + 1] == 0 {
            if buf[i + 2] == 1 {
                return Some((i, i + 3));
            }
            if buf[i + 2] == 0 && i + 3 < n && buf[i + 3] == 1 {
                return Some((i, i + 4));
            }
        }
        i += 1;
    }
    None
}

fn first_mb_in_slice(nal: &[u8]) -> u32 {
    if nal.len() < 2 {
        return 0;
    }
    // dé-échappement RBSP minimal des premiers octets
    let mut rbsp: Vec<u8> = Vec::new();
    let mut zeros = 0;
    for &b in &nal[1..] {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        rbsp.push(b);
        if b == 0 {
            zeros += 1;
        } else {
            zeros = 0;
        }
        if rbsp.len() > 8 {
            break;
        }
    }
    let mut bitpos = 0usize;
    let mut zeros_found = 0u32;
    let mut reading_zeros = true;
    for _ in 0..64 {
        if bitpos / 8 >= rbsp.len() {
            return 0;
        }
        let bit = (rbsp[bitpos / 8] >> (7 - (bitpos % 8))) & 1;
        bitpos += 1;
        if reading_zeros {
            if bit == 0 {
                zeros_found += 1;
            } else {
                reading_zeros = false;
                if zeros_found == 0 {
                    return 0;
                }
            }
        } else {
            // lit zeros_found bits de suffixe
            let mut val = 0u32;
            for _ in 0..zeros_found {
                if bitpos / 8 >= rbsp.len() {
                    return val;
                }
                let b = (rbsp[bitpos / 8] >> (7 - (bitpos % 8))) & 1;
                bitpos += 1;
                val = (val << 1) | b as u32;
            }
            return (1u32 << zeros_found) - 1 + val;
        }
    }
    0
}

impl H264Splitter {
    pub fn new() -> Self {
        Self {
            buf: Vec::new(),
            pending: Vec::new(),
            has_vcl: false,
            has_key: false,
            cur_has_sps: false,
            cur_has_pps: false,
            last_sps: None,
            last_pps: None,
        }
    }

    fn emit(&mut self, out: &mut Vec<AccessUnit>) {
        if !self.has_vcl || self.pending.is_empty() {
            self.pending.clear();
            self.has_vcl = false;
            self.has_key = false;
            self.cur_has_sps = false;
            self.cur_has_pps = false;
            return;
        }
        let mut data = std::mem::take(&mut self.pending);
        if self.has_key {
            if !self.cur_has_sps {
                if let Some(sps) = &self.last_sps {
                    let mut pref = Vec::with_capacity(4 + sps.len());
                    pref.extend_from_slice(&[0, 0, 0, 1]);
                    pref.extend_from_slice(sps);
                    pref.extend_from_slice(&data);
                    data = pref;
                }
            }
            if !self.cur_has_pps {
                if let Some(pps) = &self.last_pps {
                    let mut pref = Vec::with_capacity(4 + pps.len());
                    pref.extend_from_slice(&[0, 0, 0, 1]);
                    pref.extend_from_slice(pps);
                    pref.extend_from_slice(&data);
                    data = pref;
                }
            }
        }
        out.push(AccessUnit {
            data,
            key: self.has_key,
            sps: self.last_sps.clone(),
            pps: self.last_pps.clone(),
        });
        self.has_vcl = false;
        self.has_key = false;
        self.cur_has_sps = false;
        self.cur_has_pps = false;
    }

    fn handle_nal(&mut self, nal: Vec<u8>, out: &mut Vec<AccessUnit>) {
        if nal.is_empty() {
            return;
        }
        let typ = nal[0] & 0x1f;
        if typ == 9 {
            self.emit(out);
            return;
        }
        if typ == 7 {
            self.last_sps = Some(nal.clone());
        } else if typ == 8 {
            self.last_pps = Some(nal.clone());
        }
        let is_vcl = (1..=5).contains(&typ);
        if is_vcl {
            if self.has_vcl && first_mb_in_slice(&nal) == 0 {
                self.emit(out);
            }
            self.pending.extend_from_slice(&[0, 0, 0, 1]);
            self.pending.extend_from_slice(&nal);
            self.has_vcl = true;
            if typ == 5 {
                self.has_key = true;
            }
        } else {
            if (typ == 6 || typ == 7 || typ == 8) && self.has_vcl {
                self.emit(out);
            }
            self.pending.extend_from_slice(&[0, 0, 0, 1]);
            self.pending.extend_from_slice(&nal);
            if typ == 7 {
                self.cur_has_sps = true;
            } else if typ == 8 {
                self.cur_has_pps = true;
            }
        }
    }

    pub fn feed(&mut self, data: &[u8], out: &mut Vec<AccessUnit>) {
        self.buf.extend_from_slice(data);
        loop {
            let Some((s, body)) = find_start(&self.buf, 0) else {
                if self.buf.len() > 3 {
                    let keep = self.buf.len() - 3;
                    self.buf.drain(..keep);
                }
                break;
            };
            if s > 0 {
                self.buf.drain(..s);
                continue;
            }
            let Some((next_s, _)) = find_start(&self.buf, body) else {
                break;
            };
            let nal = self.buf[body..next_s].to_vec();
            self.handle_nal(nal, out);
            self.buf.drain(..next_s);
        }
    }

    pub fn finish(&mut self, out: &mut Vec<AccessUnit>) {
        if let Some((_s, body)) = find_start(&self.buf, 0) {
            let nal = self.buf[body..].to_vec();
            self.handle_nal(nal, out);
        }
        self.buf.clear();
        self.emit(out);
    }
}

pub fn out_dims_for_scale(width: u32, height: u32, scale: f64) -> (u32, u32) {
    scaled_dims(width, height, scale)
}

type OpusEncoderCreateFn =
    unsafe extern "C" fn(i32, i32, i32, *mut i32) -> *mut libc::c_void;
type OpusEncodeFn =
    unsafe extern "C" fn(*mut libc::c_void, *const i16, i32, *mut u8, i32) -> i32;
type OpusCtlFn = unsafe extern "C" fn(*mut libc::c_void, i32, ...) -> i32;
type OpusDestroyFn = unsafe extern "C" fn(*mut libc::c_void);

pub struct OpusEncoder {
    _lib: Library,
    enc: *mut libc::c_void,
    encode_fn: OpusEncodeFn,
    destroy_fn: OpusDestroyFn,
}

unsafe impl Send for OpusEncoder {}

impl OpusEncoder {
    pub fn new(bitrate: i32) -> Result<Self, String> {
        unsafe {
            let lib = Library::new("libopus.so.0").map_err(|e| format!("libopus.so.0 : {}", e))?;
            let (enc, encode_fn, destroy_fn): (*mut libc::c_void, OpusEncodeFn, OpusDestroyFn) = {
                let create: libloading::Symbol<OpusEncoderCreateFn> = lib
                    .get(b"opus_encoder_create\0")
                    .map_err(|e| format!("opus_encoder_create : {}", e))?;
                let encode: libloading::Symbol<OpusEncodeFn> = lib
                    .get(b"opus_encode\0")
                    .map_err(|e| format!("opus_encode : {}", e))?;
                let ctl: libloading::Symbol<OpusCtlFn> = lib
                    .get(b"opus_encoder_ctl\0")
                    .map_err(|e| format!("opus_encoder_ctl : {}", e))?;
                let destroy: libloading::Symbol<OpusDestroyFn> = lib
                    .get(b"opus_encoder_destroy\0")
                    .map_err(|e| format!("opus_encoder_destroy : {}", e))?;
                let mut err: i32 = 0;
                // OPUS_APPLICATION_VOIP = 2048
                let enc = create(AUDIO_RATE as i32, AUDIO_CHANNELS as i32, 2048, &mut err);
                if enc.is_null() || err != 0 {
                    return Err(format!("opus_encoder_create a échoué (code {})", err));
                }
                // OPUS_SET_BITRATE_REQUEST = 4002
                let _ = ctl(enc, 4002, bitrate);
                (enc, *encode, *destroy)
            };
            Ok(Self {
                _lib: lib,
                enc,
                encode_fn,
                destroy_fn,
            })
        }
    }

    pub fn encode(&self, pcm: &[u8]) -> Option<Vec<u8>> {
        if pcm.len() < AUDIO_CHUNK_BYTES {
            return None;
        }
        let samples: &[i16] = unsafe {
            std::slice::from_raw_parts(pcm.as_ptr() as *const i16, AUDIO_CHUNK_SAMPLES * 2)
        };
        let mut out = vec![0u8; 4000];
        let n = unsafe {
            (self.encode_fn)(
                self.enc,
                samples.as_ptr(),
                AUDIO_CHUNK_SAMPLES as i32,
                out.as_mut_ptr(),
                out.len() as i32,
            )
        };
        if n <= 0 {
            return None;
        }
        out.truncate(n as usize);
        Some(out)
    }
}

impl Drop for OpusEncoder {
    fn drop(&mut self) {
        unsafe {
            (self.destroy_fn)(self.enc);
        }
    }
}

type OpusDecoderCreateFn = unsafe extern "C" fn(i32, i32, *mut i32) -> *mut libc::c_void;
type OpusDecodeFn =
    unsafe extern "C" fn(*mut libc::c_void, *const u8, i32, *mut i16, i32, i32) -> i32;
type OpusDecoderDestroyFn = unsafe extern "C" fn(*mut libc::c_void);

/// Décodeur Opus (client natif gremote) — même bibliothèque `libopus.so.0` que
/// l'encodeur Gshine.
pub struct OpusDecoder {
    _lib: Library,
    dec: *mut libc::c_void,
    decode_fn: OpusDecodeFn,
    destroy_fn: OpusDecoderDestroyFn,
}

unsafe impl Send for OpusDecoder {}

impl OpusDecoder {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let lib = Library::new("libopus.so.0").map_err(|e| format!("libopus.so.0 : {}", e))?;
            let (dec, decode_fn, destroy_fn): (*mut libc::c_void, OpusDecodeFn, OpusDecoderDestroyFn) = {
                let create: libloading::Symbol<OpusDecoderCreateFn> = lib
                    .get(b"opus_decoder_create\0")
                    .map_err(|e| format!("opus_decoder_create : {}", e))?;
                let decode: libloading::Symbol<OpusDecodeFn> = lib
                    .get(b"opus_decode\0")
                    .map_err(|e| format!("opus_decode : {}", e))?;
                let destroy: libloading::Symbol<OpusDecoderDestroyFn> = lib
                    .get(b"opus_decoder_destroy\0")
                    .map_err(|e| format!("opus_decoder_destroy : {}", e))?;
                let mut err: i32 = 0;
                let dec = create(AUDIO_RATE as i32, AUDIO_CHANNELS as i32, &mut err);
                if dec.is_null() || err != 0 {
                    return Err(format!("opus_decoder_create a échoué (code {})", err));
                }
                (dec, *decode, *destroy)
            };
            Ok(Self {
                _lib: lib,
                dec,
                decode_fn,
                destroy_fn,
            })
        }
    }

    /// Décode un paquet Opus en échantillons entrelacés (i16, 48 kHz stéréo).
    pub fn decode(&self, packet: &[u8], max_samples: usize) -> Option<Vec<i16>> {
        let frame_size = max_samples.max(1) as i32;
        let mut pcm = vec![0i16; max_samples * AUDIO_CHANNELS as usize];
        let n = unsafe {
            (self.decode_fn)(
                self.dec,
                packet.as_ptr(),
                packet.len() as i32,
                pcm.as_mut_ptr(),
                frame_size,
                0,
            )
        };
        if n <= 0 {
            return None;
        }
        pcm.truncate(n as usize * AUDIO_CHANNELS as usize);
        Some(pcm)
    }
}

impl Drop for OpusDecoder {
    fn drop(&mut self) {
        unsafe {
            (self.destroy_fn)(self.dec);
        }
    }
}

pub fn ws_packet(kind: u8, seq: u32, sent_ms: f64, flags: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(14 + payload.len());
    out.push(kind);
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&sent_ms.to_le_bytes());
    out.push(flags);
    out.extend_from_slice(payload);
    out
}

/// Source factice pour les tests (aucun enfant, aucun thread).
pub fn test_source(audio_tx: Option<tokio::sync::broadcast::Sender<(u64, Vec<u8>)>>) -> Arc<CaptureSource> {
    Arc::new(CaptureSource {
        id: 0,
        node_id: 0,
        width: 4,
        height: 4,
        fps: 30,
        frame: Mutex::new(None),
        frame_cv: Condvar::new(),
        stop: AtomicBool::new(false),
        video_child: Mutex::new(None),
        audio_child: Mutex::new(None),
        video_thread: Mutex::new(None),
        audio_thread: Mutex::new(None),
        audio_tx,
        audio_seq: AtomicU64::new(0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sps_dimensions_vaapi() {
        let sps_640x360 = hex_bytes_sps("2742c01f9a7405017fcbff8000800088000003000800000303c4f8442370");
        assert_eq!(sps_dimensions(&sps_640x360), Some((640, 360)));
        let sps_320x180 = hex_bytes_sps("2742c0159a740a0cfcfff80008000880000003008000003c4f844237");
        assert_eq!(sps_dimensions(&sps_320x180), Some((320, 180)));
        assert_eq!(sps_dimensions(&[0x65, 0, 1]), None);
    }

    fn hex_bytes_sps(h: &str) -> Vec<u8> {
        (0..h.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn pack_i420_padding_lignes() {
        assert_eq!(pack_i420(b"abcdef", 2, 2).as_deref(), Some(b"abcdef".as_slice()));
        let padded = b"abXXcdXXeXXXfXXX";
        assert_eq!(pack_i420(padded, 2, 2).as_deref(), Some(b"abcdef".as_slice()));
        assert!(pack_i420(b"abc", 2, 2).is_none());
        assert!(pack_i420(b"abcdef", 1, 2).is_none());
        let (w, h) = (854usize, 480usize);
        let y = vec![0u8; ((w + 3) / 4 * 4) * h];
        let uv = vec![0u8; ((w / 2 + 3) / 4 * 4) * (h / 2)];
        let data = [y.clone(), uv.clone(), uv].concat();
        assert_eq!(data.len(), 616320);
        let packed = pack_i420(&data, w, h).unwrap();
        assert_eq!(packed.len(), w * h * 3 / 2);
    }

    #[test]
    fn ws_packet_entete() {
        let pkt = ws_packet(1, 42, 1234.5, 1, b"abc");
        assert_eq!(pkt.len(), 14 + 3);
        assert_eq!(pkt[0], 1);
        assert_eq!(u32::from_le_bytes(pkt[1..5].try_into().unwrap()), 42);
        assert_eq!(f64::from_le_bytes(pkt[5..13].try_into().unwrap()), 1234.5);
        assert_eq!(pkt[13], 1);
        assert_eq!(&pkt[14..], b"abc");
    }

    #[test]
    fn annexb_vers_avcc_filtre_sps_pps_aud() {
        // SPS (7), PPS (8), AUD (9) retirés ; IDR (5) préfixé de sa longueur.
        let data = [
            0, 0, 0, 1, 0x67, 0x42, 0x01, 0x02, // SPS
            0, 0, 1, 0x68, 0xCE, // PPS
            0, 0, 1, 0x09, 0xF0, // AUD
            0, 0, 0, 1, 0x65, 0xAA, 0xBB, // IDR (3 octets)
        ];
        let avcc = annexb_to_avcc(&data).unwrap();
        assert_eq!(avcc, vec![0, 0, 0, 3, 0x65, 0xAA, 0xBB]);
        // Plusieurs NAL de slice dans la même trame : chacun préfixé.
        let multi = [0, 0, 0, 1, 0x41, 0x01, 0, 0, 1, 0x41, 0x02, 0x03];
        let out = annexb_to_avcc(&multi).unwrap();
        assert_eq!(out, vec![0, 0, 0, 2, 0x41, 0x01, 0, 0, 0, 3, 0x41, 0x02, 0x03]);
        assert!(annexb_to_avcc(&[1, 2, 3]).is_none());
        assert!(annexb_to_avcc(&[0, 0, 0, 1, 0x67, 0x42, 0x01, 0x02]).is_none());
        assert_eq!(WS_FLAG_KEY | WS_FLAG_AVCC, 3);
    }

    #[test]
    fn multipart_et_parser_au() {
        let mut pending = b"--GSTFRAME\r\nContent-Length: 4\r\n\r\nab".to_vec();
        assert!(MultipartAuFramer::next_part(&mut pending).is_none());
        pending.extend_from_slice(b"cd\r\n--GSTFRAME\r\nContent-Length: 2\r\n\r\nxy");
        assert_eq!(MultipartAuFramer::next_part(&mut pending).as_deref(), Some(b"abcd".as_slice()));
        assert_eq!(MultipartAuFramer::next_part(&mut pending).as_deref(), Some(b"xy".as_slice()));
        assert!(MultipartAuFramer::next_part(&mut pending).is_none());

        let mut parser = H264AuParser::new();
        let key_data = b"\x00\x00\x00\x01\x67\x42\xc0\x1e\x00\x00\x00\x01\x68\xce\x3c\x80\x00\x00\x00\x01\x65\xaa\xbb".to_vec();
        let au = parser.parse(key_data);
        assert!(au.key);
        assert_eq!(au.sps.as_deref(), Some(b"\x67\x42\xc0\x1e".as_slice()));
        assert_eq!(au.pps.as_deref(), Some(b"\x68\xce\x3c\x80".as_slice()));
        let delta = parser.parse(b"\x00\x00\x00\x01\x41\x9a".to_vec());
        assert!(!delta.key);
        assert_eq!(delta.sps.as_deref(), Some(b"\x67\x42\xc0\x1e".as_slice()));
    }

    #[test]
    fn splitter_h264_annexb_et_cle() {
        let mut sp = H264Splitter::new();
        let mut out = Vec::new();
        let raw = b"\x00\x00\x00\x01\x67\x42\xc0\x1e\x00\x00\x01\x68\xce\x3c\x80\x00\x00\x00\x01\x65\xaa\xbb";
        sp.feed(raw, &mut out);
        sp.finish(&mut out);
        assert_eq!(out.len(), 1);
        assert!(out[0].key);
        assert_eq!(out[0].sps.as_deref(), Some(b"\x67\x42\xc0\x1e".as_slice()));
        assert_eq!(out[0].pps.as_deref(), Some(b"\x68\xce\x3c\x80".as_slice()));
        assert!(out[0].data.windows(3).any(|w| w == b"\x65\xaa\xbb"));
        let mut sp2 = H264Splitter::new();
        let mut out2 = Vec::new();
        sp2.feed(b"\x00\x00\x01\x41\x9a\x00\x00\x01\x41\x9b", &mut out2);
        sp2.finish(&mut out2);
        assert!(!out2.is_empty());
        assert!(out2.iter().all(|au| !au.key));
    }

    #[test]
    fn parametres_encodeur_cbr_et_max_qp() {
        let cbr = super::h264_encoder_params(12000, None, super::H264_KEY_INT_MAX);
        assert_eq!(
            cbr,
            "vah264enc name=enc bitrate=12000 rate-control=cbr key-int-max=1024 b-frames=0 ref-frames=1 target-usage=1"
        );
        let qp = super::h264_encoder_params(6000, Some(30), super::H264_KEY_INT_MAX);
        assert_eq!(
            qp,
            "vah264enc name=enc bitrate=6000 rate-control=cbr max-qp=30 key-int-max=1024 b-frames=0 ref-frames=1 target-usage=1"
        );
        assert!(super::h264_encoder_params(6000, Some(99), 1024).contains("max-qp=51"));
    }

    #[test]
    fn dimensions_et_constantes_audio() {
        assert_eq!(out_dims_for_scale(1280, 720, 1.0), (1280, 720));
        assert_eq!(out_dims_for_scale(1280, 720, 0.75), (960, 540));
        assert_eq!(out_dims_for_scale(1280, 720, 0.5), (640, 360));
        assert_eq!(out_dims_for_scale(854, 480, 0.75), (640, 360));
        assert_eq!(AUDIO_CHUNK_SAMPLES, 480);
        assert_eq!(AUDIO_CHUNK_BYTES, 1920);
        assert_eq!(AUDIO_QUEUE_CHUNKS, 16);
        assert_eq!(AUDIO_RATE, 48000);
        assert_eq!(AUDIO_CHANNELS, 2);
    }

    #[test]
    fn capture_wait_frame_et_arret() {
        let src = test_source(None);
        assert!(src.wait_frame(0, Duration::from_millis(20)).is_none());
        {
            let mut f = src.frame.lock().unwrap();
            *f = Some(Arc::new(VideoFrame { data: vec![1; 6], width: 2, height: 2, seq: 1, cap_ts: 0.0 }));
            src.frame_cv.notify_all();
        }
        assert_eq!(src.wait_frame(0, Duration::from_millis(50)).unwrap().seq, 1);
        let s2 = src.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            let mut f = s2.frame.lock().unwrap();
            *f = Some(Arc::new(VideoFrame { data: vec![2; 6], width: 2, height: 2, seq: 2, cap_ts: 0.0 }));
            s2.frame_cv.notify_all();
        });
        assert_eq!(src.wait_frame(1, Duration::from_millis(500)).unwrap().seq, 2);
        t.join().unwrap();
        let s3 = src.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            s3.stop.store(true, Ordering::SeqCst);
            s3.frame_cv.notify_all();
        });
        assert!(src.wait_frame(2, Duration::from_millis(500)).is_none());
        t.join().unwrap();
        assert!(src.is_stopped());
    }

    #[tokio::test]
    async fn audio_fanout_multi_spectateurs() {
        let (tx, mut a) = tokio::sync::broadcast::channel::<(u64, Vec<u8>)>(AUDIO_QUEUE_CHUNKS);
        let mut b = tx.subscribe();
        let src = test_source(Some(tx.clone()));
        let mut max_lag = 0u64;
        for i in 1..=20u64 {
            let seq = src.audio_seq.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = tx.send((seq, vec![i as u8; AUDIO_CHUNK_BYTES]));
            if i == 3 {
                let ra = a.recv().await.unwrap();
                let rb = b.recv().await.unwrap();
                assert_eq!(ra, rb);
                assert_eq!(ra.0, 1);
                let ra2 = a.recv().await.unwrap();
                let rb2 = b.recv().await.unwrap();
                assert_eq!(ra2, rb2);
                assert_eq!(ra2.0, 2);
            }
        }
        match b.try_recv() {
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(n)) => max_lag = max_lag.max(n),
            other => panic!("attendu Lagged, obtenu {:?}", other.map(|v| v.0)),
        }
        assert!(max_lag > 0, "file bornée : les vieux morceaux sont abandonnés");
        let mut last_seq = 0u64;
        while let Ok((seq, _)) = b.try_recv() {
            last_seq = seq;
        }
        assert_eq!(last_seq, 20, "le lecteur en retard repart sur les morceaux les plus récents");
        // les deux lecteurs reçoivent les mêmes contenus quand ils suivent
        let mut a2 = tx.subscribe();
        let mut b2 = tx.subscribe();
        let _ = tx.send((99, vec![7u8; AUDIO_CHUNK_BYTES]));
        assert_eq!(a2.recv().await.unwrap(), b2.recv().await.unwrap());
        src.stop();
    }
}
