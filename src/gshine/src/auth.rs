use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::util::token_urlsafe;

pub const COOKIE_NAME: &str = "gshine_session";

pub struct AuthManager {
    password: RwLock<Option<String>>,
    enabled: AtomicBool,
    pub ttl: i64,
    pub secure: bool,
    sessions: Mutex<HashMap<String, f64>>,
    sessions_file: Option<PathBuf>,
    pub link_token: Option<String>,
}

pub fn auth_config_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join("auth-config.json")
}

/// Surcharge persistée depuis le tray : Some(None) = mot de passe retiré,
/// Some(Some(pw)) = mot de passe défini, None = aucune surcharge (utiliser CLI/env).
pub fn load_password_override(cache_dir: &Path) -> Option<Option<String>> {
    let text = fs::read_to_string(auth_config_path(cache_dir)).ok()?;
    let val: serde_json::Value = serde_json::from_str(&text).ok()?;
    let enabled = val.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
    if !enabled {
        return Some(None);
    }
    let pw = val
        .get("password")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Some(pw)
}

pub fn save_password_override(cache_dir: &Path, password: Option<&str>) -> Result<(), String> {
    let clean = password.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let val = match &clean {
        Some(pw) => serde_json::json!({"enabled": true, "password": pw}),
        None => serde_json::json!({"enabled": false}),
    };
    let path = auth_config_path(cache_dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = PathBuf::from(format!("{}.tmp", path.to_string_lossy()));
    fs::write(&tmp, serde_json::to_string(&val).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    Ok(())
}

fn now_epoch() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

impl AuthManager {
    pub fn new(
        password: Option<String>,
        ttl: i64,
        secure: bool,
        sessions_file: Option<PathBuf>,
        link_token_file: Option<PathBuf>,
    ) -> Self {
        let password = password.filter(|p| !p.trim().is_empty());
        let enabled = password.is_some();
        let mut auth = AuthManager {
            password: RwLock::new(password),
            enabled: AtomicBool::new(enabled),
            ttl,
            secure,
            sessions: Mutex::new(HashMap::new()),
            sessions_file,
            link_token: None,
        };
        if enabled {
            if let Some(path) = link_token_file {
                auth.link_token = Some(Self::load_or_create_link_token(&path));
            }
            auth.load_sessions();
        }
        auth
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    /// Change ou retire le mot de passe à chaud ; toutes les sessions sont
    /// invalidées (il faut se reconnecter avec le nouveau mot de passe).
    pub fn set_password(&self, password: Option<String>) {
        let clean = password
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty());
        let enabled = clean.is_some();
        *self.password.write().unwrap() = clean;
        self.enabled.store(enabled, Ordering::SeqCst);
        let mut sessions = self.sessions.lock().unwrap();
        sessions.clear();
        drop(sessions);
        if enabled {
            self.save_sessions();
        } else if let Some(path) = &self.sessions_file {
            let _ = fs::remove_file(path);
        }
    }

    fn load_or_create_link_token(path: &Path) -> String {
        if let Ok(text) = fs::read_to_string(path) {
            let t = text.trim();
            if t.len() >= 24 {
                return t.to_string();
            }
        }
        let token = token_urlsafe(24);
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if fs::write(path, format!("{}\n", token)).is_ok() {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
        token
    }

    fn load_sessions(&self) {
        let Some(path) = &self.sessions_file else {
            return;
        };
        let Ok(text) = fs::read_to_string(path) else {
            return;
        };
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) else {
            return;
        };
        let Some(obj) = val.as_object() else {
            return;
        };
        let now = now_epoch();
        let mut sessions = self.sessions.lock().unwrap();
        sessions.clear();
        for (k, v) in obj {
            if let Some(exp) = v.as_f64() {
                if exp > now {
                    sessions.insert(k.clone(), exp);
                }
            }
        }
    }

    fn save_sessions(&self) {
        let Some(path) = &self.sessions_file else {
            return;
        };
        if !self.enabled() {
            return;
        }
        let sessions = self.sessions.lock().unwrap();
        let val = serde_json::to_string(&*sessions).unwrap_or_else(|_| "{}".to_string());
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let tmp = PathBuf::from(format!(
            "{}.tmp",
            path.to_string_lossy()
        ));
        if fs::write(&tmp, val).is_ok() {
            let _ = fs::rename(&tmp, path);
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
    }

    pub fn check_password(&self, candidate: Option<&str>) -> bool {
        if !self.enabled() {
            return true;
        }
        let password = self.password.read().unwrap();
        let Some(pw) = password.as_ref() else {
            return true;
        };
        constant_eq(pw.as_bytes(), candidate.unwrap_or("").as_bytes())
    }

    pub fn check_link_token(&self, candidate: Option<&str>) -> bool {
        if !self.enabled() {
            return false;
        }
        let Some(tok) = &self.link_token else {
            return false;
        };
        match candidate {
            Some(c) => constant_eq(tok.as_bytes(), c.as_bytes()),
            None => false,
        }
    }

    pub fn create_session(&self) -> String {
        let token = token_urlsafe(32);
        let exp = now_epoch() + self.ttl as f64;
        self.sessions.lock().unwrap().insert(token.clone(), exp);
        self.save_sessions();
        token
    }

    pub fn valid_session(&self, token: Option<&str>) -> bool {
        if !self.enabled() {
            return true;
        }
        let Some(tok) = token else { return false };
        let mut sessions = self.sessions.lock().unwrap();
        let Some(exp) = sessions.get(tok).copied() else {
            return false;
        };
        if exp < now_epoch() {
            sessions.remove(tok);
            drop(sessions);
            self.save_sessions();
            return false;
        }
        true
    }

    pub fn revoke(&self, token: Option<&str>) {
        let Some(tok) = token else { return };
        let mut sessions = self.sessions.lock().unwrap();
        if sessions.remove(tok).is_some() {
            drop(sessions);
            self.save_sessions();
        }
    }

    pub fn cookie_header(&self, token: &str) -> String {
        let mut parts = vec![
            format!("{}={}", COOKIE_NAME, token),
            "Path=/".to_string(),
            "HttpOnly".to_string(),
            "SameSite=Lax".to_string(),
            format!("Max-Age={}", self.ttl),
        ];
        if self.secure {
            parts.push("Secure".to_string());
        }
        parts.join("; ")
    }

    pub fn clear_cookie_header(&self) -> String {
        let mut parts = vec![
            format!("{}=;", COOKIE_NAME),
            "Path=/".to_string(),
            "HttpOnly".to_string(),
            "SameSite=Lax".to_string(),
            "Max-Age=0".to_string(),
        ];
        if self.secure {
            parts.push("Secure".to_string());
        }
        parts.join("; ")
    }
}

pub fn auth_cookie_token(headers: &axum::http::HeaderMap) -> Option<String> {
    let raw = headers.get("cookie")?.to_str().ok()?;
    for part in raw.split(';') {
        let part = part.trim();
        if let Some((k, v)) = part.split_once('=') {
            if k == COOKIE_NAME {
                return Some(v.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn temp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "gshine-auth-{}-{}-{}",
            tag,
            std::process::id(),
            now_epoch() as u64
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn sans_mot_de_passe_acces_libre() {
        let auth = AuthManager::new(None, 10, false, None, None);
        assert!(!auth.enabled());
        assert!(auth.check_password(Some("n'importe quoi")));
        assert!(auth.valid_session(None));
        assert!(auth.valid_session(Some("token-inconnu")));
    }

    #[test]
    fn mot_de_passe_et_sessions() {
        let auth = AuthManager::new(Some("secret".to_string()), 43200, false, None, None);
        assert!(auth.enabled());
        assert!(auth.check_password(Some("secret")));
        assert!(!auth.check_password(Some("mauvais")));
        assert!(!auth.check_password(None));
        assert!(!auth.check_password(Some("")));
        let token = auth.create_session();
        assert!(token.len() >= 32);
        assert!(auth.valid_session(Some(&token)));
        assert!(!auth.valid_session(Some("autre")));
        assert!(!auth.valid_session(None));
        let cookie = auth.cookie_header(&token);
        for part in [
            format!("gshine_session={}", token),
            "HttpOnly".to_string(),
            "SameSite=Lax".to_string(),
            "Path=/".to_string(),
            "Max-Age=".to_string(),
        ] {
            assert!(cookie.contains(&part), "{}", cookie);
        }
        assert!(!cookie.contains("Secure"));
        let mut secure = AuthManager::new(Some("secret".to_string()), 43200, true, None, None);
        let tok2 = secure.create_session();
        assert!(secure.cookie_header(&tok2).contains("Secure"));
        assert!(secure.clear_cookie_header().contains("Secure"));
        let mut auth = auth;
        auth.secure = true;
        assert!(auth.cookie_header(&token).contains("Secure"));
        assert!(auth.clear_cookie_header().contains("Max-Age=0"));
        auth.revoke(Some(&token));
        assert!(!auth.valid_session(Some(&token)));
        secure.revoke(Some(&tok2));
    }

    #[test]
    fn session_expiree_refusee() {
        let auth = AuthManager::new(Some("secret".to_string()), 10, false, None, None);
        let token = auth.create_session();
        auth.sessions.lock().unwrap().insert(token.clone(), now_epoch() - 1.0);
        assert!(!auth.valid_session(Some(&token)));
        assert!(!auth.sessions.lock().unwrap().contains_key(&token));
    }

    #[test]
    fn lien_tunnel_et_sessions_persistants() {
        let root = temp_dir("persist");
        let tok_file = root.join("auth-link-token");
        let sess_file = root.join("auth-sessions.json");
        let auth = AuthManager::new(
            Some("secret".to_string()),
            43200,
            false,
            Some(sess_file.clone()),
            Some(tok_file.clone()),
        );
        let link = auth.link_token.clone().unwrap();
        assert!(link.len() >= 24);
        assert!(auth.check_link_token(Some(&link)));
        assert!(!auth.check_link_token(Some("mauvais")));
        assert!(!auth.check_password(Some(&link)));
        let tok = auth.create_session();
        assert!(sess_file.is_file());
        let auth2 = AuthManager::new(
            Some("secret".to_string()),
            43200,
            false,
            Some(sess_file.clone()),
            Some(tok_file.clone()),
        );
        assert_eq!(auth2.link_token.as_deref(), Some(link.as_str()));
        assert!(auth2.valid_session(Some(&tok)));
        auth2.revoke(Some(&tok));
        let auth3 = AuthManager::new(
            Some("secret".to_string()),
            43200,
            false,
            Some(sess_file),
            Some(tok_file),
        );
        assert!(!auth3.valid_session(Some(&tok)));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn extraction_cookie() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::COOKIE,
            HeaderValue::from_static("autre=1; gshine_session=abc123; x=y"),
        );
        assert_eq!(auth_cookie_token(&headers).as_deref(), Some("abc123"));
        let empty = axum::http::HeaderMap::new();
        assert!(auth_cookie_token(&empty).is_none());
    }
}
