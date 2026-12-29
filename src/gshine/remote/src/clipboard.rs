//! Presse-papiers texte de la session distante : lecture périodique de la
//! sélection Wayland (`wl-paste`) et écriture (`wl-copy`) uniquement pendant
//! la session, texte UTF-8 plafonné. Aucune synchro hors session : le thread
//! vit et meurt avec le serveur ; un interrupteur `enabled` coupe tout.

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// Plafond du texte synchronisé (octets UTF-8).
pub const MAX_CLIP_BYTES: usize = 256 * 1024;

pub enum ClipboardCmd {
    SetRemote(String),
    /// Écrit un contenu typé dans le presse-papiers distant sans passer par
    /// l'interrupteur de synchronisation (ex. `text/uri-list` après transfert).
    SetRemoteMime { mime: String, text: String },
    Shutdown,
}

pub struct ClipboardHandle {
    pub tx: Sender<ClipboardCmd>,
    pub enabled: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}

impl ClipboardHandle {
    pub fn spawn(
        initial_enabled: bool,
        on_remote: Arc<dyn Fn(String) + Send + Sync>,
    ) -> Self {
        let enabled = Arc::new(AtomicBool::new(initial_enabled));
        let (tx, rx) = mpsc::channel::<ClipboardCmd>();
        let enabled_thread = enabled.clone();
        let join = thread::Builder::new()
            .name("gremote-clipboard".to_string())
            .spawn(move || clipboard_loop(initial_enabled, enabled_thread, on_remote, rx))
            .ok();
        Self {
            tx,
            enabled,
            join,
        }
    }
}

impl Drop for ClipboardHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(ClipboardCmd::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn wl_paste_type(mime: Option<&str>) -> Option<String> {
    let mut cmd = Command::new("wl-paste");
    cmd.arg("--no-newline");
    if let Some(mime) = mime {
        cmd.args(["--type", mime]);
    }
    let out = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() || out.stdout.len() > MAX_CLIP_BYTES {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Lit la sélection : d'abord `text/uri-list` (fichiers copiés dans Dolphin),
/// sinon texte brut (UTF-8 puis défaut).
fn wl_paste() -> Option<String> {
    wl_paste_type(Some("text/uri-list"))
        .or_else(|| wl_paste_type(Some("text/plain;charset=utf-8")))
        .or_else(|| wl_paste_type(Some("text/plain")))
        .or_else(|| wl_paste_type(None))
}

fn wl_copy(text: &str, mime: Option<&str>) {
    if text.len() > MAX_CLIP_BYTES {
        return;
    }
    let mut cmd = Command::new("wl-copy");
    if let Some(mime) = mime {
        cmd.args(["--type", mime]);
    }
    if let Ok(mut child) = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        // wl-copy se détache pour servir la sélection ; ne jamais bloquer le
        // thread de synchronisation indéfiniment.
        thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

fn clipboard_loop(
    initial_enabled: bool,
    enabled: Arc<AtomicBool>,
    on_remote: Arc<dyn Fn(String) + Send + Sync>,
    rx: Receiver<ClipboardCmd>,
) {
    let _ = initial_enabled;
    let mut last_seen: Option<String> = None;
    let mut from_client: Option<String> = None;
    loop {
        match rx.recv_timeout(Duration::from_millis(350)) {
            Ok(ClipboardCmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(ClipboardCmd::SetRemote(text)) => {
                if !enabled.load(Ordering::SeqCst) {
                    continue;
                }
                if text.len() > MAX_CLIP_BYTES || text.is_empty() {
                    continue;
                }
                if last_seen.as_deref() == Some(text.as_str()) {
                    continue;
                }
                wl_copy(&text, None);
                last_seen = Some(text.clone());
                from_client = Some(text);
            }
            Ok(ClipboardCmd::SetRemoteMime { mime, text }) => {
                // Écriture explicite (ex. chemins déposés en `text/uri-list`) :
                // autorisée même si la synchronisation automatique est coupée.
                if text.len() > MAX_CLIP_BYTES || text.is_empty() {
                    continue;
                }
                if last_seen.as_deref() != Some(text.as_str()) {
                    wl_copy(&text, Some(&mime));
                    last_seen = Some(text.clone());
                    from_client = Some(text);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if !enabled.load(Ordering::SeqCst) {
            continue;
        }
        if let Some(text) = wl_paste() {
            if last_seen.as_deref() != Some(text.as_str()) {
                last_seen = Some(text.clone());
                if from_client.as_deref() == Some(text.as_str()) {
                    from_client = None;
                } else {
                    on_remote(text);
                }
            }
        }
    }
}
