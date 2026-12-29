//! Décodeur H.264 du client natif : un sous-processus GStreamer persistant
//! (`fdsrc ! h264parse ! vah264dec ! videoconvert ! BGRx ! fdsink`) alimenté
//! en Annex B, et un lecteur qui publie la dernière image décodée. Le
//! processus est relancé quand la résolution/configuration change.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gshine_core::media::kill_encoder;

pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// BGRx, 4 octets par pixel, largeur*hauteur*4 octets.
    pub data: Vec<u8>,
    /// Horodatage serveur (ms) de l'image, pour la mesure d'âge affichée.
    pub sent_ms: f64,
}

/// Dernière image décodée, partagée entre le décodeur et la boucle graphique.
pub struct FrameSink {
    latest: Mutex<Option<Arc<Frame>>>,
    pending: AtomicBool,
    pub generation: AtomicU64,
    pub frames: AtomicU64,
    pub bytes: AtomicU64,
}

impl FrameSink {
    pub fn new() -> Self {
        Self {
            latest: Mutex::new(None),
            pending: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
        }
    }

    /// Dernière image si une nouvelle notification est en attente.
    pub fn take_pending(&self) -> Option<Arc<Frame>> {
        if !self.pending.swap(false, Ordering::SeqCst) {
            return None;
        }
        self.latest.lock().unwrap().clone()
    }

    /// Dernière image sans consommer la notification (redessin sur resize).
    pub fn current(&self) -> Option<Arc<Frame>> {
        self.latest.lock().unwrap().clone()
    }

    /// Publie une image ; renvoie le tampon de l'ancienne si plus personne ne
    /// la tient (réutilisé par le lecteur, évite une allocation de 8 Mo/image).
    fn publish(
        &self,
        generation: u64,
        frame: Frame,
        wake: &Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Vec<u8>> {
        if self.generation.load(Ordering::SeqCst) != generation {
            return None;
        }
        self.bytes
            .fetch_add(frame.data.len() as u64, Ordering::SeqCst);
        self.frames.fetch_add(1, Ordering::SeqCst);
        let mut recycled = None;
        {
            let mut slot = self.latest.lock().unwrap();
            let old = slot.replace(Arc::new(frame));
            if let Some(old) = old {
                if Arc::strong_count(&old) == 1 {
                    if let Ok(f) = Arc::try_unwrap(old) {
                        recycled = Some(f.data);
                    }
                }
            }
        }
        if !self.pending.swap(true, Ordering::SeqCst) {
            wake();
        }
        recycled
    }
}

pub enum DecodeCmd {
    Init {
        width: u32,
        height: u32,
    },
    Feed {
        data: Vec<u8>,
        key: bool,
        sent_ms: f64,
    },
    Shutdown,
}

struct FeedItem {
    data: Vec<u8>,
}

struct Gen {
    child: Child,
    /// Envoyeur du canal d'alimentation du décodeur. `Option` pour le fermer
    /// réellement à l'arrêt : `drop(clone)` laissait l'original vivant et le
    /// thread écrivain bloqué sur `recv()`, donc `stop()` (et toute
    /// reconfiguration sur changement de résolution) restait bloqué.
    feed: Option<SyncSender<FeedItem>>,
    pending_sent: Arc<Mutex<VecDeque<f64>>>,
    reader: Option<thread::JoinHandle<()>>,
    writer: Option<thread::JoinHandle<()>>,
}

impl Gen {
    fn stop(&mut self) {
        kill_encoder(&mut self.child);
        self.feed = None;
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
    }
}

fn decoder_element() -> String {
    // avdec_h264 en mono-thread slice a 1 image de retard (h264parse attend
    // la tête de l'AU suivante) ; vah264dec en ajoute 2 de plus (50 ms à
    // 60 i/s) mesurés sur banc. Surcharge : GREMOTE_H264_DECODER.
    std::env::var("GREMOTE_H264_DECODER")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "avdec_h264 max-threads=1 thread-type=slice".to_string())
}

fn start_gen(
    generation: u64,
    width: u32,
    height: u32,
    sink: Arc<FrameSink>,
    wake: Arc<dyn Fn() + Send + Sync>,
) -> Result<Gen, String> {
    let desc = format!(
        "fdsrc fd=0 ! h264parse config-interval=-1 ! {} ! videoconvert ! video/x-raw,format=BGRx ! fdsink fd=1 sync=false",
        decoder_element()
    );
    let mut cmd = Command::new("gst-launch-1.0");
    cmd.arg("-q");
    for part in desc.split_whitespace() {
        cmd.arg(part);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
    if std::env::var("GREMOTE_CLIENT_DEBUG").ok().as_deref() == Some("1") {
        eprintln!("[DEC] génération {} : pipeline {}×{} ({})", generation, width, height, desc);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("gst-launch-1.0 indisponible : {}", e))?;
    let mut stdin = child.stdin.take().ok_or("stdin gst manquant")?;
    let mut stdout = child.stdout.take().ok_or("stdout gst manquant")?;
    if let Some(stderr) = child.stderr.take() {
        thread::Builder::new()
            .name("gremote-dec-err".to_string())
            .spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        eprintln!("[DEC] {}", line);
                    }
                }
            })
            .ok();
    }
    let (feed_tx, feed_rx) = mpsc::sync_channel::<FeedItem>(24);
    let writer = thread::Builder::new()
        .name("gremote-dec-in".to_string())
        .spawn(move || {
            let dbg = std::env::var("GREMOTE_CLIENT_DEBUG").ok().as_deref() == Some("1");
            while let Ok(item) = feed_rx.recv() {
                if dbg {
                    eprintln!("[DEC] écrit {} octets sur stdin", item.data.len());
                }
                if let Err(e) = stdin.write_all(&item.data) {
                    eprintln!("[DEC] écriture stdin : {}", e);
                    break;
                }
            }
        })
        .map_err(|e| format!("thread décodeur (entrée) : {}", e))?;
    let pending_sent: Arc<Mutex<VecDeque<f64>>> = Arc::new(Mutex::new(VecDeque::new()));
    let reader_sent = pending_sent.clone();
    let reader_sink = sink.clone();
    let len = width as usize * height as usize * 4;
    let reader = thread::Builder::new()
        .name("gremote-dec-out".to_string())
        .spawn(move || {
            let mut spare: Option<Vec<u8>> = None;
            loop {
                let mut buf = match spare.take() {
                    Some(mut v) if v.len() == len => {
                        v.clear();
                        v.resize(len, 0);
                        v
                    }
                    _ => vec![0u8; len],
                };
                if let Err(e) = stdout.read_exact(&mut buf) {
                    if std::env::var("GREMOTE_CLIENT_DEBUG").ok().as_deref() == Some("1") {
                        eprintln!("[DEC] lecture stdout terminée : {}", e);
                    }
                    break;
                }
                if std::env::var("GREMOTE_CLIENT_DEBUG").ok().as_deref() == Some("1") {
                    eprintln!("[DEC] image {}×{} publiée (gén {})", width, height, generation);
                }
                let sent_ms = reader_sent
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or(0.0);
                let frame = Frame {
                    width,
                    height,
                    data: buf,
                    sent_ms,
                };
                spare = reader_sink.publish(generation, frame, &wake);
            }
        })
        .map_err(|e| format!("thread décodeur (sortie) : {}", e))?;
    Ok(Gen {
        child,
        feed: Some(feed_tx),
        pending_sent,
        reader: Some(reader),
        writer: Some(writer),
    })
}

/// Lance le contrôleur du décodeur. Le canal renvoyé est non borné : le
/// contrôleur ne bloque jamais et abandonne les images en retard dans la file
/// du processus GStreamer (en redemandant une image clé).
pub fn spawn_decoder(
    sink: Arc<FrameSink>,
    wake: Arc<dyn Fn() + Send + Sync>,
    outbox: Sender<String>,
) -> Sender<DecodeCmd> {
    let (tx, rx) = mpsc::channel::<DecodeCmd>();
    thread::Builder::new()
        .name("gremote-decoder".to_string())
        .spawn(move || decoder_loop(rx, sink, wake, outbox))
        .ok();
    tx
}

fn decoder_loop(
    rx: Receiver<DecodeCmd>,
    sink: Arc<FrameSink>,
    wake: Arc<dyn Fn() + Send + Sync>,
    outbox: Sender<String>,
) {
    let mut current: Option<Gen> = None;
    let mut last_key_req = Instant::now() - Duration::from_secs(5);
    let mut dropped_delta = false;
    while let Ok(cmd) = rx.recv() {
        match cmd {
            DecodeCmd::Init { width, height } => {
                if let Some(mut g) = current.take() {
                    g.stop();
                }
                let generation = sink.generation.fetch_add(1, Ordering::SeqCst) + 1;
                match start_gen(generation, width, height, sink.clone(), wake.clone()) {
                    Ok(g) => {
                        dropped_delta = false;
                        current = Some(g);
                    }
                    Err(e) => eprintln!("[DEC] démarrage impossible : {}", e),
                }
            }
            DecodeCmd::Feed { data, key, sent_ms } => {
                if std::env::var("GREMOTE_CLIENT_DEBUG").ok().as_deref() == Some("1") {
                    eprintln!("[DEC] feed reçu {} octets clé={}", data.len(), key);
                }
                let Some(g) = current.as_ref() else {
                    continue;
                };
                let Some(feed) = g.feed.as_ref() else {
                    continue;
                };
                match feed.try_send(FeedItem { data }) {
                    Ok(()) => {
                        g.pending_sent.lock().unwrap().push_back(sent_ms);
                    }
                    Err(TrySendError::Full(_)) => {
                        if !key {
                            dropped_delta = true;
                        }
                    }
                    Err(TrySendError::Disconnected(_)) => {}
                }
                if dropped_delta && last_key_req.elapsed() >= Duration::from_millis(250) {
                    last_key_req = Instant::now();
                    dropped_delta = false;
                    let _ = outbox.send("{\"t\":\"keyframe\"}".to_string());
                }
            }
            DecodeCmd::Shutdown => break,
        }
    }
    if let Some(mut g) = current.take() {
        g.stop();
    }
}
