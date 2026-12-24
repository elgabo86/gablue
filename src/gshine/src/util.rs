use std::env;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;

pub fn now_epoch() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub fn now_ms() -> f64 {
    now_epoch() * 1000.0
}

fn hms_now() -> String {
    unsafe {
        let mut t: libc::time_t = 0;
        libc::time(&mut t);
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
}

pub fn log(tag: &str, msg: &str) {
    println!("[{}] {}: {}", hms_now(), tag, msg);
    let _ = std::io::stdout().flush();
}

pub fn env_truthy(name: &str, default: bool) -> bool {
    match env::var(name) {
        Ok(v) => {
            let s = v.trim().to_lowercase();
            if s.is_empty() {
                default
            } else {
                matches!(s.as_str(), "1" | "true" | "yes" | "on" | "oui")
            }
        }
        Err(_) => default,
    }
}

pub fn random_bytes(n: usize) -> Vec<u8> {
    let mut out = vec![0u8; n];
    if let Ok(mut f) = fs::File::open("/dev/urandom") {
        if f.read_exact(&mut out).is_ok() {
            return out;
        }
    }
    // Repli très improbable : mélange horloge/pid.
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
        ^ ((std::process::id() as u128) << 32);
    let mut x = seed as u64;
    for b in out.iter_mut() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = (x & 0xff) as u8;
    }
    out
}

pub fn token_urlsafe(n: usize) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes(n))
}

pub fn hex_encode(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len() * 2);
    for b in data {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

pub fn cache_dir() -> PathBuf {
    let base = env::var("XDG_CACHE_HOME")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var("HOME").unwrap_or_default()).join(".cache"));
    base.join("opencode").join("gshine")
}

pub fn expand_tilde(raw: &str) -> PathBuf {
    if raw == "~" {
        return PathBuf::from(env::var("HOME").unwrap_or_default());
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return PathBuf::from(env::var("HOME").unwrap_or_default()).join(rest);
    }
    PathBuf::from(raw)
}

pub fn hostname() -> String {
    let mut buf = [0u8; 256];
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
    if rc == 0 {
        let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
        if let Ok(s) = std::str::from_utf8(&buf[..end]) {
            if !s.is_empty() {
                return s.to_string();
            }
        }
    }
    "gshine".to_string()
}

pub fn station_identity(cache: &Path) -> serde_json::Value {
    static INFO: OnceLock<serde_json::Value> = OnceLock::new();
    INFO.get_or_init(|| {
        let raw_host = hostname();
        let default_name: String = raw_host
            .split('.')
            .next()
            .unwrap_or(&raw_host)
            .trim()
            .chars()
            .take(32)
            .collect();
        let default_name = if default_name.is_empty() {
            raw_host.clone()
        } else {
            default_name
        };
        let file = cache.join("station.json");
        let file_data: serde_json::Value = fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(serde_json::Value::Null);
        let mut sid = env::var("GSHINE_STATION_ID").unwrap_or_default().trim().to_string();
        let valid_sid = |s: &str| {
            (4..=64).contains(&s.len())
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        };
        if sid.is_empty() {
            let existing = file_data.get("id").and_then(|v| v.as_str()).unwrap_or("");
            if valid_sid(existing) {
                sid = existing.to_string();
            } else {
                sid = format!("pc-{}", hex_encode(&random_bytes(6)));
            }
        }
        let info = serde_json::json!({
            "id": sid,
            "hostname": raw_host,
            "default_name": default_name,
        });
        if file_data.get("id") != Some(&serde_json::Value::String(sid.clone()))
            || file_data.get("hostname") != Some(&serde_json::Value::String(raw_host.clone()))
            || file_data.get("default_name")
                != Some(&serde_json::Value::String(default_name.clone()))
        {
            let _ = fs::create_dir_all(cache);
            let tmp = cache.join("station.json.tmp");
            if let Ok(mut f) = fs::File::create(&tmp) {
                let _ = writeln!(
                    f,
                    "{}",
                    serde_json::to_string(&info).unwrap_or_else(|_| "{}".to_string())
                );
                let _ = fs::rename(&tmp, &file);
            }
        }
        info
    })
    .clone()
}

pub fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let low = text.to_lowercase();
    let (a, b) = low
        .split_once('x')
        .ok_or_else(|| "taille invalide".to_string())?;
    let w: u32 = a.parse().map_err(|_| "taille invalide".to_string())?;
    let h: u32 = b.parse().map_err(|_| "taille invalide".to_string())?;
    if w == 0 || h == 0 {
        return Err("taille invalide".to_string());
    }
    Ok((w, h))
}

pub fn cap_output_size(width: u32, height: u32, max_size: Option<&str>) -> (u32, u32) {
    match max_size {
        Some(m) if !m.is_empty() => match parse_size(m) {
            Ok((mw, mh)) => (width.min(mw), height.min(mh)),
            Err(_) => (width, height),
        },
        _ => (width, height),
    }
}

pub fn find_in_path(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = expand_tilde(name);
        if p.is_file() {
            return Some(p);
        }
        return None;
    }
    let path = env::var("PATH").unwrap_or_default();
    for dir in path.split(':') {
        if dir.is_empty() {
            continue;
        }
        let p = Path::new(dir).join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Notification desktop brève (KDE/GNOME) ; `GSHINE_NO_NOTIFY=1` la coupe.
pub fn notify_desktop(title: &str, body: &str, timeout_ms: u64) -> bool {
    if env_truthy("GSHINE_NO_NOTIFY", false) {
        return false;
    }
    if let Some(p) = find_in_path("notify-send") {
        let mut cmd = Command::new(p);
        cmd.arg("-a").arg("Gshine")
            .arg("-i").arg("gshine")
            .arg("-u").arg("normal")
            .arg("-t").arg(timeout_ms.to_string())
            .arg(title)
            .arg(body)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if cmd.status().map(|s| s.success()).unwrap_or(false) {
            return true;
        }
    }
    if let Some(p) = find_in_path("kdialog") {
        let secs = ((timeout_ms + 999) / 1000).max(1).to_string();
        return Command::new(p)
            .args(["--title", title, "--passivepopup", body, &secs])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    }
    false
}

pub fn open_in_browser(url: &str) -> (bool, Option<String>) {
    if env_truthy("GSHINE_NO_BROWSER", false) {
        return (false, None);
    }
    let mut candidates: Vec<(String, Vec<String>, &str)> = Vec::new();
    if let Some(p) = find_in_path("xdg-open") {
        candidates.push((
            p.to_string_lossy().to_string(),
            vec![url.to_string()],
            "xdg-open",
        ));
    }
    if let Some(p) = find_in_path("gio") {
        candidates.push((
            p.to_string_lossy().to_string(),
            vec!["open".to_string(), url.to_string()],
            "gio",
        ));
    }
    for (bin, args, name) in candidates {
        match Command::new(&bin)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(_) => return (true, Some(name.to_string())),
            Err(_) => continue,
        }
    }
    (false, None)
}

pub fn copy_to_clipboard(text: &str) -> (bool, Option<String>) {
    if env_truthy("GSHINE_NO_CLIPBOARD", false) {
        return (false, None);
    }
    let mut candidates: Vec<(Vec<String>, &str)> = Vec::new();
    if env::var("WAYLAND_DISPLAY").map(|v| !v.is_empty()).unwrap_or(false) {
        if let Some(p) = find_in_path("wl-copy") {
            candidates.push((vec![p.to_string_lossy().to_string()], "wl-copy"));
        }
    }
    if env::var("DISPLAY").map(|v| !v.is_empty()).unwrap_or(false) {
        if let Some(p) = find_in_path("xclip") {
            candidates.push((
                vec![
                    p.to_string_lossy().to_string(),
                    "-selection".to_string(),
                    "clipboard".to_string(),
                ],
                "xclip",
            ));
        }
        if let Some(p) = find_in_path("xsel") {
            candidates.push((
                vec![
                    p.to_string_lossy().to_string(),
                    "--clipboard".to_string(),
                    "--input".to_string(),
                ],
                "xsel",
            ));
        }
    }
    for (cmd, name) in candidates {
        let mut child = match Command::new(&cmd[0])
            .args(&cmd[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(_) => continue,
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut ok = false;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    ok = status.success();
                    break;
                }
                Ok(None) => {
                    if std::time::Instant::now() >= deadline {
                        let _ = child.kill();
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
        if ok {
            return (true, Some(name.to_string()));
        }
    }
    (false, None)
}

pub fn parse_tunnel_url(text: &str) -> Option<String> {
    let needle = "https://";
    let mut idx = 0usize;
    while let Some(pos) = text[idx..].find(needle) {
        let start = idx + pos;
        let rest = &text[start + needle.len()..];
        let mut host = String::new();
        for ch in rest.chars() {
            if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '.' {
                host.push(ch);
            } else {
                break;
            }
        }
        let host = host
            .trim_end_matches('.')
            .trim_end_matches("/")
            .to_string();
        if host.ends_with(".trycloudflare.com")
            && host.len() > ".trycloudflare.com".len()
            && !host.starts_with('.')
        {
            return Some(format!("https://{}", host));
        }
        idx = start + needle.len();
    }
    None
}

pub fn find_cloudflared_bin(explicit: Option<&str>) -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(e) = explicit {
        candidates.push(e.to_string());
    }
    for name in ["GSHINE_CLOUDFLARED_BIN", "CLOUDFLARED_BIN"] {
        if let Ok(v) = env::var(name) {
            if !v.is_empty() {
                candidates.push(v);
            }
        }
    }
    let home = env::var("HOME").unwrap_or_default();
    candidates.push(format!("{}/.cache/opencode/cloudflared-linux-amd64", home));
    candidates.push(format!("{}/.local/bin/cloudflared", home));
    candidates.push("cloudflared".to_string());
    let mut seen = std::collections::HashSet::new();
    for raw in candidates {
        if !seen.insert(raw.clone()) {
            continue;
        }
        if raw.contains('/') {
            let p = expand_tilde(&raw);
            if p.is_file() {
                // vérifie exécutable
                use std::os::unix::fs::PermissionsExt;
                if let Ok(meta) = fs::metadata(&p) {
                    if meta.permissions().mode() & 0o111 != 0 {
                        return Some(p.to_string_lossy().to_string());
                    }
                }
            }
        } else if let Some(p) = find_in_path(&raw) {
            return Some(p.to_string_lossy().to_string());
        }
    }
    None
}

pub fn local_ip() -> Option<String> {
    // Route par défaut : source de la route vers Internet.
    if let Ok(out) = Command::new("ip")
        .args(["-4", "route", "get", "1.1.1.1"])
        .output()
    {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            let parts: Vec<&str> = txt.split_whitespace().collect();
            for i in 0..parts.len().saturating_sub(1) {
                if parts[i] == "src" {
                    let ip = parts[i + 1];
                    if !ip.starts_with("127.") && !ip.starts_with("100.") {
                        return Some(ip.to_string());
                    }
                }
            }
        }
    }
    if let Ok(out) = Command::new("ip").args(["-4", "-o", "addr", "show", "scope", "global"]).output() {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            for line in txt.lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                for i in 0..parts.len().saturating_sub(1) {
                    if parts[i] == "inet" {
                        let ip = parts[i + 1].split('/').next().unwrap_or("");
                        if !ip.starts_with("127.") && !ip.starts_with("100.") {
                            return Some(ip.to_string());
                        }
                    }
                }
            }
        }
    }
    None
}

pub fn tailscale_ip() -> Option<String> {
    if let Ok(out) = Command::new("tailscale").args(["ip", "-4"]).output() {
        if out.status.success() {
            let ip = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !ip.is_empty() {
                if let Some(first) = ip.lines().next() {
                    if !first.trim().is_empty() {
                        return Some(first.trim().to_string());
                    }
                }
            }
        }
    }
    if let Ok(out) = Command::new("ip")
        .args(["-4", "-o", "addr", "show", "dev", "tailscale0"])
        .output()
    {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            for line in txt.lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                for i in 0..parts.len().saturating_sub(1) {
                    if parts[i] == "inet" {
                        let ip = parts[i + 1].split('/').next().unwrap_or("");
                        if !ip.is_empty() {
                            return Some(ip.to_string());
                        }
                    }
                }
            }
        }
    }
    None
}

const URL_COMPONENT: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub fn url_encode_component(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, URL_COMPONENT).to_string()
}

#[cfg(test)]
pub static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn temp_dir(tag: &str) -> PathBuf {
        let p = env::temp_dir().join(format!("gshine-test-{}-{}-{}", tag, std::process::id(), now_epoch() as u64));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn parse_size_et_plafond() {
        assert_eq!(parse_size("1920x1080").unwrap(), (1920, 1080));
        assert_eq!(parse_size("854X480").unwrap(), (854, 480));
        assert!(parse_size("abc").is_err());
        assert!(parse_size("0x720").is_err());
        assert_eq!(cap_output_size(1920, 1080, Some("1280x720")), (1280, 720));
        assert_eq!(cap_output_size(1920, 1080, Some("854x480")), (854, 480));
        assert_eq!(cap_output_size(1280, 720, Some("1920x1080")), (1280, 720));
        assert_eq!(cap_output_size(854, 480, Some("3840x2160")), (854, 480));
        assert_eq!(cap_output_size(1280, 720, None), (1280, 720));
        assert_eq!(cap_output_size(1920, 1080, Some("1024x768")), (1024, 768));
        assert_eq!(cap_output_size(1366, 768, Some("1280x720")), (1280, 720));
    }

    #[test]
    fn test_parse_tunnel_url() {
        assert_eq!(
            parse_tunnel_url("INF |  https://joli-test-abcd.trycloudflare.com  |"),
            Some("https://joli-test-abcd.trycloudflare.com".to_string())
        );
        assert_eq!(parse_tunnel_url("rien"), None);
        assert_eq!(parse_tunnel_url("https://example.com"), None);
        assert_eq!(
            parse_tunnel_url("x https://a.trycloudflare.com/ y"),
            Some("https://a.trycloudflare.com".to_string())
        );
    }

    #[test]
    fn copie_presse_papiers_wl_copy_simule() {
        let _lock = TEST_ENV_LOCK.lock().unwrap();
        let root = temp_dir("clip");
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let clip = root.join("clipboard.txt");
        let wl = bin.join("wl-copy");
        fs::write(&wl, b"#!/usr/bin/bash\ncat > \"$FAKE_CLIP_FILE\"\n").unwrap();
        fs::set_permissions(&wl, fs::Permissions::from_mode(0o755)).unwrap();
        let old_path = env::var("PATH").ok();
        let old_wayland = env::var("WAYLAND_DISPLAY").ok();
        let old_home = env::var("HOME").ok();
        env::set_var("PATH", format!("{}:{}", bin.display(), old_path.clone().unwrap_or_default()));
        env::set_var("WAYLAND_DISPLAY", "wayland-test");
        env::set_var("FAKE_CLIP_FILE", &clip);
        env::set_var("HOME", &root);
        env::remove_var("GSHINE_NO_CLIPBOARD");
        let (ok, tool) = copy_to_clipboard("https://lien-test.trycloudflare.com/");
        assert!(ok);
        assert_eq!(tool.as_deref(), Some("wl-copy"));
        assert_eq!(fs::read_to_string(&clip).unwrap(), "https://lien-test.trycloudflare.com/");
        env::set_var("GSHINE_NO_CLIPBOARD", "1");
        let (ok2, tool2) = copy_to_clipboard("x");
        assert!(!ok2);
        assert!(tool2.is_none());
        env::remove_var("GSHINE_NO_CLIPBOARD");
        match old_path { Some(v) => env::set_var("PATH", v), None => env::remove_var("PATH") }
        match old_wayland { Some(v) => env::set_var("WAYLAND_DISPLAY", v), None => env::remove_var("WAYLAND_DISPLAY") }
        match old_home { Some(v) => env::set_var("HOME", v), None => env::remove_var("HOME") }
        env::remove_var("FAKE_CLIP_FILE");
        let _ = fs::remove_dir_all(&root);
    }
}
