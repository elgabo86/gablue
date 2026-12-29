//! Utilitaires minimaux du cœur partagé (journal, temps, jetons, encodage).

use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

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
    // Écriture tolérante : stdout peut être un tunnel SSH refermé (gremote) ou
    // une sortie de service fermée ; un println! en panique tuerait le serveur.
    let mut out = std::io::stdout();
    let _ = writeln!(out, "[{}] {}: {}", hms_now(), tag, msg);
    let _ = out.flush();
}

pub fn random_bytes(n: usize) -> Vec<u8> {
    use std::fs;
    use std::io::Read;
    let mut out = vec![0u8; n];
    if let Ok(mut f) = fs::File::open("/dev/urandom") {
        if f.read_exact(&mut out).is_ok() {
            return out;
        }
    }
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
