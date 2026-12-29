//! Transfert de fichiers côté client natif (TK-19) : envoi par glisser-déposer
//! ou téléchargement inverse depuis un chemin/`file://` copié dans le
//! presse-papiers distant (raccourci Ctrl+Maj+D). Le canal HTTP est séparé du
//! WebSocket vidéo/entrée pour ne jamais geler le streaming ; progression dans
//! la fenêtre, annulation par Échap, confirmation avant écrasement.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use winit::event_loop::EventLoopProxy;

use gremote_stream::transfer::{
    check_limits, local_download_dir, parse_clipboard_paths, sanitize_component,
    sanitize_rel_path, MAX_FILE_BYTES,
};

use crate::UserEvent;

/// État partagé avec la boucle graphique pour la barre de progression.
#[derive(Clone, Debug, Default)]
pub struct TransferUi {
    pub active: bool,
    pub label: String,
    pub done: u64,
    pub total: u64,
    pub finished_at: Option<Instant>,
    pub message: String,
}

impl TransferUi {
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            ((self.done as f64) / (self.total as f64)).clamp(0.0, 1.0) as f32
        }
    }
    pub fn percent(&self) -> u32 {
        (self.fraction() * 100.0).round() as u32
    }
}

pub struct TransferContext {
    pub http_base: String,
    pub xfer: String,
    pub ui: Arc<Mutex<TransferUi>>,
    pub cancel: Arc<AtomicBool>,
    pub proxy: EventLoopProxy<UserEvent>,
    pub download_dir: Option<PathBuf>,
}

/// Convertit `ws://127.0.0.1:PORT/ws?...` en base HTTP locale.
pub fn http_base_from_ws(url: &str) -> Option<String> {
    let (scheme, rest) = if let Some(rest) = url.strip_prefix("ws://") {
        ("http", rest)
    } else if let Some(rest) = url.strip_prefix("wss://") {
        ("https", rest)
    } else {
        return None;
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() {
        return None;
    }
    Some(format!("{}://{}", scheme, authority))
}

fn url_encode_component(raw: &str) -> String {
    let mut out = String::new();
    for b in raw.as_bytes() {
        let safe = matches!(
            b,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~'
        );
        if safe {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn split_http_url(url: &str) -> Result<(String, u16), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("URL HTTP non prise en charge : {}", url))?;
    let authority = rest.split('/').next().unwrap_or("");
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(80)),
        None => (authority.to_string(), 80),
    };
    if host.is_empty() {
        return Err("hôte vide".to_string());
    }
    Ok((host, port))
}

fn header_value(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.clone())
}

fn read_headers(stream: &mut TcpStream) -> Result<(u16, Vec<(String, String)>, Vec<u8>), String> {
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let header_end;
    loop {
        match stream.read(&mut buf) {
            Ok(0) => return Err("connexion fermée avant la réponse".to_string()),
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = pos + 4;
                    break;
                }
                if raw.len() > 64 * 1024 {
                    return Err("en-têtes HTTP trop grands".to_string());
                }
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                continue
            }
            Err(e) => return Err(format!("lecture réponse : {}", e)),
        }
    }
    let head = String::from_utf8_lossy(&raw[..header_end]).into_owned();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("réponse HTTP invalide : {}", status_line))?;
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    Ok((status, headers, raw[header_end..].to_vec()))
}

fn read_exact_body(
    stream: &mut TcpStream,
    initial: Vec<u8>,
    len: usize,
) -> Result<Vec<u8>, String> {
    let mut body = initial;
    if body.len() > len {
        body.truncate(len);
    }
    let mut remaining = len.saturating_sub(body.len());
    let mut buf = [0u8; 64 * 1024];
    while remaining > 0 {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let take = n.min(remaining);
                body.extend_from_slice(&buf[..take]);
                remaining -= take;
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                continue
            }
            Err(e) => return Err(format!("lecture corps : {}", e)),
        }
    }
    Ok(body)
}

fn simple_request(
    base: &str,
    method: &str,
    path: &str,
    xfer: &str,
    body: Option<&[u8]>,
    content_type: Option<&str>,
    timeout: Duration,
) -> Result<(u16, Vec<(String, String)>, Vec<u8>), String> {
    let (host, port) = split_http_url(base)?;
    let addr = format!("{}:{}", host, port);
    let mut stream = TcpStream::connect(&addr).map_err(|e| format!("connexion {} : {}", addr, e))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let body_bytes = body.unwrap_or(&[]);
    let mut req = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nX-Gremote-Xfer: {}\r\nConnection: close\r\nContent-Length: {}\r\n",
        method,
        path,
        addr,
        xfer,
        body_bytes.len()
    );
    if let Some(ct) = content_type {
        req.push_str(&format!("Content-Type: {}\r\n", ct));
    }
    req.push_str("\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("envoi requête : {}", e))?;
    if !body_bytes.is_empty() {
        stream
            .write_all(body_bytes)
            .map_err(|e| format!("envoi corps : {}", e))?;
    }
    let (status, headers, rest) = read_headers(&mut stream)?;
    let body = if let Some(len) = header_value(&headers, "content-length")
        .and_then(|v| v.parse::<usize>().ok())
    {
        read_exact_body(&mut stream, rest, len)?
    } else {
        let mut body = rest;
        let _ = stream.read_to_end(&mut body);
        body
    };
    Ok((status, headers, body))
}

fn json_error(body: &[u8]) -> String {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| {
            v.get("error")
                .and_then(|e| e.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| String::from_utf8_lossy(body).trim().to_string())
}

fn notify(summary: &str) {
    let _ = Command::new("notify-send")
        .args([
            "--app-name=gremote",
            "--icon=computer",
            "Transfert de fichiers",
            summary,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn confirm_overwrite(name: &str, where_: &str) -> bool {
    let message = format!("« {} » existe déjà dans {}. Remplacer ?", name, where_);
    if let Ok(status) = Command::new("kdialog")
        .args(["--title", "gremote — transfert", "--yesno", &message])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        return status.success();
    }
    if let Ok(status) = Command::new("zenity")
        .args([
            "--question",
            "--title",
            "gremote — transfert",
            "--text",
            &message,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        return status.success();
    }
    false
}

fn read_local_clipboard_text() -> String {
    for mime in [Some("text/uri-list"), Some("text/plain;charset=utf-8"), Some("text/plain"), None]
    {
        let mut cmd = Command::new("wl-paste");
        cmd.arg("--no-newline");
        if let Some(m) = mime {
            cmd.args(["--type", m]);
        }
        if let Ok(out) = cmd
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            if out.status.success() && !out.stdout.is_empty() {
                if let Ok(text) = String::from_utf8(out.stdout) {
                    if !text.is_empty() {
                        return text;
                    }
                }
            }
        }
    }
    String::new()
}

struct UploadTask {
    local: PathBuf,
    rel: String,
    size: u64,
}

fn collect_tasks(inputs: &[PathBuf]) -> Result<Vec<UploadTask>, String> {
    let mut tasks = Vec::new();
    for input in inputs {
        let meta = fs::symlink_metadata(input)
            .map_err(|e| format!("{} introuvable : {}", input.display(), e))?;
        if meta.file_type().is_symlink() {
            eprintln!("[XFER] lien symbolique ignoré : {}", input.display());
            continue;
        }
        if meta.is_file() {
            let name = input
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| format!("nom invalide : {}", input.display()))?;
            let clean = sanitize_component(name)?;
            tasks.push(UploadTask {
                local: input.clone(),
                rel: clean,
                size: meta.len(),
            });
        } else if meta.is_dir() {
            let root_name = input
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| format!("nom de dossier invalide : {}", input.display()))?;
            let root_clean = sanitize_component(root_name)?;
            let mut stack = vec![(input.clone(), root_clean)];
            while let Some((dir, prefix)) = stack.pop() {
                let entries = fs::read_dir(&dir)
                    .map_err(|e| format!("lecture de {} : {}", dir.display(), e))?;
                let mut names: Vec<_> = entries.filter_map(|e| e.ok()).collect();
                names.sort_by_key(|e| e.file_name());
                for entry in names {
                    let path = entry.path();
                    let meta = match fs::symlink_metadata(&path) {
                        Ok(m) => m,
                        Err(_) => continue,
                    };
                    if meta.file_type().is_symlink() {
                        continue;
                    }
                    let Some(name) = entry.file_name().to_str().map(|s| s.to_string()) else {
                        continue;
                    };
                    let clean = match sanitize_component(&name) {
                        Ok(c) => c,
                        Err(e) => {
                            eprintln!("[XFER] {} ignoré : {}", path.display(), e);
                            continue;
                        }
                    };
                    let rel = format!("{}/{}", prefix, clean);
                    if meta.is_dir() {
                        stack.push((path, rel));
                    } else if meta.is_file() {
                        tasks.push(UploadTask {
                            local: path,
                            rel,
                            size: meta.len(),
                        });
                    }
                }
            }
        } else {
            eprintln!("[XFER] type non transférable ignoré : {}", input.display());
        }
    }
    if tasks.is_empty() {
        return Err("aucun fichier à envoyer".to_string());
    }
    let sizes: Vec<u64> = tasks.iter().map(|t| t.size).collect();
    check_limits(&sizes)?;
    for task in &tasks {
        sanitize_rel_path(&task.rel)?;
    }
    Ok(tasks)
}

fn set_ui(
    ctx: &TransferContext,
    active: bool,
    label: String,
    done: u64,
    total: u64,
    message: String,
) {
    if let Ok(mut ui) = ctx.ui.lock() {
        ui.active = active;
        ui.label = label;
        ui.done = done;
        ui.total = total;
        ui.message = message;
        ui.finished_at = if active { None } else { Some(Instant::now()) };
    }
    let _ = ctx.proxy.send_event(UserEvent::Transfer);
}

fn check_cancel(ctx: &TransferContext) -> bool {
    ctx.cancel.load(Ordering::SeqCst)
}

fn finish(ctx: &TransferContext, result: Result<String, String>) {
    let (ok, message) = match result {
        Ok(msg) => (true, msg),
        Err(msg) => (false, msg),
    };
    eprintln!("[XFER] {}", message);
    notify(&message);
    set_ui(
        ctx,
        false,
        String::new(),
        if ok { 1 } else { 0 },
        1,
        message,
    );
}

/// Envoie une liste de fichiers/dossiers (glisser-déposer) vers le poste distant.
pub fn spawn_upload(ctx: TransferContext, inputs: Vec<PathBuf>) {
    thread::Builder::new()
        .name("gremote-xfer-up".to_string())
        .spawn(move || {
            ctx.cancel.store(false, Ordering::SeqCst);
            set_ui(
                &ctx,
                true,
                "Préparation de l'envoi…".to_string(),
                0,
                0,
                String::new(),
            );
            let result = upload_worker(&ctx, &inputs);
            finish(&ctx, result);
        })
        .ok();
}

fn upload_worker(ctx: &TransferContext, inputs: &[PathBuf]) -> Result<String, String> {
    let tasks = collect_tasks(inputs)?;
    let total: u64 = tasks.iter().map(|t| t.size).sum();
    let mut done: u64 = 0;
    let mut remote_paths: Vec<String> = Vec::new();
    let mut label = String::from("dossier temporaire");
    for (index, task) in tasks.iter().enumerate() {
        if check_cancel(ctx) {
            return Err("Envoi annulé.".to_string());
        }
        let name = task.rel.rsplit('/').next().unwrap_or(&task.rel).to_string();
        set_ui(
            ctx,
            true,
            format!("Envoi {}/{} — {}", index + 1, tasks.len(), name),
            done,
            total,
            String::new(),
        );
        let encoded = url_encode_component(&task.rel);
        let (status, _headers, body) = simple_request(
            &ctx.http_base,
            "GET",
            &format!("/api/files/check?path={}", encoded),
            &ctx.xfer,
            None,
            None,
            Duration::from_secs(5),
        )?;
        if status != 200 {
            return Err(json_error(&body));
        }
        let info: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        if let Some(l) = info.get("label").and_then(|v| v.as_str()) {
            label = l.to_string();
        }
        let exists = info.get("exists").and_then(|v| v.as_bool()).unwrap_or(false);
        let symlink = info.get("symlink").and_then(|v| v.as_bool()).unwrap_or(false);
        if symlink {
            return Err(format!(
                "« {} » est un lien symbolique distant : remplacement refusé.",
                task.rel
            ));
        }
        let mut overwrite = false;
        if exists {
            if check_cancel(ctx) {
                return Err("Envoi annulé.".to_string());
            }
            if !confirm_overwrite(&name, &label) {
                return Err(format!("Envoi annulé : « {} » existe déjà.", name));
            }
            overwrite = true;
        }
        let remote = upload_one(ctx, task, overwrite, done, total, index, tasks.len())?;
        done = done.saturating_add(task.size);
        remote_paths.push(remote);
    }
    if check_cancel(ctx) {
        return Err("Envoi annulé.".to_string());
    }
    set_ui(
        ctx,
        true,
        "Copie des chemins dans le presse-papiers distant…".to_string(),
        total,
        total,
        String::new(),
    );
    let payload = json!({"paths": remote_paths}).to_string();
    let (status, _headers, body) = simple_request(
        &ctx.http_base,
        "POST",
        "/api/files/clipboard",
        &ctx.xfer,
        Some(payload.as_bytes()),
        Some("application/json"),
        Duration::from_secs(10),
    )?;
    if status != 200 {
        return Err(format!(
            "{} fichier(s) envoyé(s), mais copie du presse-papiers distant impossible : {}",
            remote_paths.len(),
            json_error(&body)
        ));
    }
    let n = remote_paths.len();
    Ok(if n == 1 {
        format!("1 fichier envoyé dans {}", label)
    } else {
        format!("{} fichiers envoyés dans {}", n, label)
    })
}

fn upload_one(
    ctx: &TransferContext,
    task: &UploadTask,
    overwrite: bool,
    done_before: u64,
    total: u64,
    index: usize,
    count: usize,
) -> Result<String, String> {
    let (host, port) = split_http_url(&ctx.http_base)?;
    let addr = format!("{}:{}", host, port);
    let mut stream = TcpStream::connect(&addr).map_err(|e| format!("connexion {} : {}", addr, e))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let query = format!(
        "/api/files/upload?path={}&overwrite={}",
        url_encode_component(&task.rel),
        if overwrite { "1" } else { "0" }
    );
    let req = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nX-Gremote-Xfer: {}\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n",
        query, addr, ctx.xfer, task.size
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("envoi requête : {}", e))?;
    let mut file = fs::File::open(&task.local)
        .map_err(|e| format!("ouverture {} : {}", task.local.display(), e))?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut sent: u64 = 0;
    loop {
        if check_cancel(ctx) {
            return Err("Envoi annulé.".to_string());
        }
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("lecture {} : {}", task.local.display(), e))?;
        if n == 0 {
            break;
        }
        stream
            .write_all(&buf[..n])
            .map_err(|e| format!("envoi interrompu : {}", e))?;
        sent += n as u64;
        let name = task.rel.rsplit('/').next().unwrap_or(&task.rel).to_string();
        set_ui(
            ctx,
            true,
            format!("Envoi {}/{} — {}", index + 1, count, name),
            done_before + sent,
            total,
            String::new(),
        );
        thread::sleep(Duration::from_millis(1));
    }
    let (status, headers, rest) = read_headers(&mut stream)?;
    let body = if let Some(len) = header_value(&headers, "content-length")
        .and_then(|v| v.parse::<usize>().ok())
    {
        read_exact_body(&mut stream, rest, len)?
    } else {
        let mut body = rest;
        let _ = stream.read_to_end(&mut body);
        body
    };
    if status != 200 {
        return Err(json_error(&body));
    }
    let value: Value = serde_json::from_slice(&body).map_err(|e| format!("réponse invalide : {}", e))?;
    value
        .get("path")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "chemin distant absent de la réponse".to_string())
}

struct PartGuard {
    path: PathBuf,
    armed: bool,
}

impl Drop for PartGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Télécharge les fichiers désignés par un texte de presse-papiers (`file://`
/// ou chemins absolus) dans `download_dir` (défaut `~/Téléchargements`).
pub fn spawn_download_text(ctx: TransferContext, text: String) {
    thread::Builder::new()
        .name("gremote-xfer-down".to_string())
        .spawn(move || {
            ctx.cancel.store(false, Ordering::SeqCst);
            set_ui(
                &ctx,
                true,
                "Préparation du téléchargement…".to_string(),
                0,
                0,
                String::new(),
            );
            let result = download_worker(&ctx, &text);
            finish(&ctx, result);
        })
        .ok();
}

/// Lit le presse-papiers local (synchronisé depuis le distant) et télécharge.
pub fn spawn_download_clipboard(ctx: TransferContext) {
    thread::Builder::new()
        .name("gremote-xfer-clip".to_string())
        .spawn(move || {
            ctx.cancel.store(false, Ordering::SeqCst);
            let text = read_local_clipboard_text();
            if parse_clipboard_paths(&text).is_empty() {
                finish(
                    &ctx,
                    Err(
                        "Copiez d'abord un fichier ou un chemin distant (Dolphin), puis Ctrl+Maj+D."
                            .to_string(),
                    ),
                );
                return;
            }
            set_ui(
                &ctx,
                true,
                "Préparation du téléchargement…".to_string(),
                0,
                0,
                String::new(),
            );
            let result = download_worker(&ctx, &text);
            finish(&ctx, result);
        })
        .ok();
}

fn download_worker(ctx: &TransferContext, text: &str) -> Result<String, String> {
    let paths = parse_clipboard_paths(text);
    if paths.is_empty() {
        return Err(
            "Aucun fichier distant reconnu dans le presse-papiers (attendu : file:///… ou /chemin)."
                .to_string(),
        );
    }
    let (local_dir, label) = if let Some(dir) = ctx.download_dir.clone() {
        (dir, "Téléchargements".to_string())
    } else {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let (dir, label) = local_download_dir(&home);
        (dir, label.to_string())
    };
    fs::create_dir_all(&local_dir)
        .map_err(|e| format!("dossier local {} impossible : {}", local_dir.display(), e))?;
    let mut saved = Vec::new();
    let mut total_done = 0u64;
    for (index, remote) in paths.iter().enumerate() {
        if check_cancel(ctx) {
            return Err("Téléchargement annulé.".to_string());
        }
        let name = remote
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| sanitize_component(s))
            .transpose()?
            .ok_or_else(|| format!("nom de fichier distant invalide : {}", remote.display()))?;
        let dest = local_dir.join(&name);
        set_ui(
            ctx,
            true,
            format!("Téléchargement {}/{} — {}", index + 1, paths.len(), name),
            total_done,
            total_done,
            String::new(),
        );
        // Existence locale : confirmation avant écrasement (jamais silencieux).
        if let Ok(meta) = fs::symlink_metadata(&dest) {
            if meta.file_type().is_symlink() {
                return Err(format!("« {} » local est un lien symbolique : refusé.", name));
            }
            if !confirm_overwrite(&name, &label) {
                return Err(format!("Téléchargement annulé : « {} » existe déjà.", name));
            }
        }
        let (host, port) = split_http_url(&ctx.http_base)?;
        let addr = format!("{}:{}", host, port);
        let mut stream =
            TcpStream::connect(&addr).map_err(|e| format!("connexion {} : {}", addr, e))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
        let raw_path = remote.to_string_lossy();
        let query = url_encode_component(&raw_path);
        let req = format!(
            "GET /api/files/download?path={} HTTP/1.1\r\nHost: {}\r\nX-Gremote-Xfer: {}\r\nConnection: close\r\n\r\n",
            query, addr, ctx.xfer
        );
        stream
            .write_all(req.as_bytes())
            .map_err(|e| format!("envoi requête : {}", e))?;
        let (status, headers, rest) = read_headers(&mut stream)?;
        if status != 200 {
            let len = header_value(&headers, "content-length")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            let body = if len > 0 {
                read_exact_body(&mut stream, rest, len).unwrap_or_default()
            } else {
                let mut b = rest;
                let _ = stream.read_to_end(&mut b);
                b
            };
            return Err(json_error(&body));
        }
        let size = header_value(&headers, "content-length")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        if size > MAX_FILE_BYTES {
            return Err("fichier distant trop gros (plafond 2 Gio)".to_string());
        }
        let part = local_dir.join(format!(".gremote-part-{}", std::process::id()));
        let mut guard = PartGuard {
            path: part.clone(),
            armed: true,
        };
        let mut out = fs::File::create(&part)
            .map_err(|e| format!("création de {} : {}", part.display(), e))?;
        let mut written = 0u64;
        let mut buf = [0u8; 64 * 1024];
        let mut first = rest;
        loop {
            if check_cancel(ctx) {
                return Err("Téléchargement annulé.".to_string());
            }
            if first.is_empty() {
                match stream.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => first.extend_from_slice(&buf[..n]),
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            || e.kind() == std::io::ErrorKind::TimedOut =>
                    {
                        continue
                    }
                    Err(e) => return Err(format!("réception interrompue : {}", e)),
                }
            }
            let chunk = std::mem::take(&mut first);
            out.write_all(&chunk)
                .map_err(|e| format!("écriture locale : {}", e))?;
            written += chunk.len() as u64;
            if size > 0 && written > size {
                return Err("réponse du serveur incohérente".to_string());
            }
            set_ui(
                ctx,
                true,
                format!("Téléchargement {}/{} — {}", index + 1, paths.len(), name),
                total_done + written,
                total_done + size.max(written),
                String::new(),
            );
        }
        if size > 0 && written != size {
            return Err(format!(
                "téléchargement incomplet ({}/{} octets)",
                written, size
            ));
        }
        out.flush()
            .map_err(|e| format!("écriture locale : {}", e))?;
        drop(out);
        if let Err(e) = fs::rename(&part, &dest) {
            return Err(format!("dépôt local impossible : {}", e));
        }
        guard.armed = false;
        total_done += written;
        saved.push(dest);
    }
    let n = saved.len();
    Ok(if n == 1 {
        format!("1 fichier téléchargé dans {}", label)
    } else {
        format!("{} fichiers téléchargés dans {}", n, label)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_http_depuis_ws() {
        assert_eq!(
            http_base_from_ws("ws://127.0.0.1:3421/ws?token=abc").as_deref(),
            Some("http://127.0.0.1:3421")
        );
        assert_eq!(
            http_base_from_ws("wss://hote.example/ws").as_deref(),
            Some("https://hote.example")
        );
        assert_eq!(http_base_from_ws("http://x"), None);
    }
}
