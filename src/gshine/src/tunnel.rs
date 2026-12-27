use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::util::{
    copy_to_clipboard, env_truthy, expand_tilde, find_cloudflared_bin, find_in_path, log,
    parse_tunnel_url, url_encode_component,
};

pub struct AutoTunnel {
    port: u16,
    tls: bool,
    auth_token: Option<String>,
    pub url: Arc<RwLock<Option<String>>>,
    stopped: Arc<AtomicBool>,
    pid: Arc<Mutex<Option<i32>>>,
    observer: Option<TunnelObserver>,
    // Option « tunnel Cloudflare au démarrage » : partagée avec le
    // gestionnaire pour que les échecs de création soient retentés avec
    // backoff tant que l'option est active (sinon un échec s'arrête net).
    autostart: Option<Arc<AtomicBool>>,
}

/// Fichier de persistance de l'option « tunnel Cloudflare au démarrage »,
/// dans le cache utilisateur : survit aux redémarrages du serveur.
pub fn autostart_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join("tunnel-autostart")
}

pub fn load_autostart(cache_dir: &Path) -> bool {
    std::fs::read_to_string(autostart_path(cache_dir))
        .map(|s| matches!(s.trim(), "1" | "true" | "yes" | "on"))
        .unwrap_or(false)
}

pub fn save_autostart(cache_dir: &Path, enabled: bool) -> Result<(), String> {
    std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    let path = autostart_path(cache_dir);
    let tmp = cache_dir.join("tunnel-autostart.tmp");
    std::fs::write(&tmp, if enabled { "1\n" } else { "0\n" }).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// Délai de base (secondes) entre deux tentatives automatiques quand
/// l'option de démarrage automatique est active. Surchargeable pour les tests.
pub fn tunnel_retry_base_secs() -> u64 {
    std::env::var("GSHINE_TUNNEL_RETRY_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(5)
}

pub fn auto_tunnel_disabled(no_tunnel: bool) -> bool {
    if no_tunnel {
        return true;
    }
    if env_truthy("GSHINE_NO_TUNNEL", false) || env_truthy("LGPWEB_NO_TUNNEL", false) {
        return true;
    }
    if !env_truthy("GSHINE_TUNNEL", true) {
        return true;
    }
    false
}

fn tunnel_script() -> String {
    // binaire installé à côté de l'exécutable ou dans le dépôt courant
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("tunnel.sh");
            if p.is_file() {
                return p.to_string_lossy().to_string();
            }
            if let Some(parent) = dir.parent() {
                for cand in [parent.join("tunnel.sh"), parent.join("share/gshine/tunnel.sh")] {
                    if cand.is_file() {
                        return cand.to_string_lossy().to_string();
                    }
                }
            }
        }
    }
    // Développement depuis le dépôt : courant puis manifeste AVANT
    // l'installation /usr/share/gshine/tunnel.sh, sinon une modification
    // locale de tunnel.sh (ex. --protocol http2) était ignorée au profit de
    // la copie de l'image (même piège que find_web_dir()).
    if let Ok(cwd) = std::env::current_dir() {
        let p = cwd.join("tunnel.sh");
        if p.is_file() {
            return p.to_string_lossy().to_string();
        }
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("tunnel.sh");
    if manifest.is_file() {
        return manifest.to_string_lossy().to_string();
    }
    // Installation Gablue : script posé dans /usr/share/gshine/tunnel.sh.
    let installed = Path::new("/usr/share/gshine/tunnel.sh");
    if installed.is_file() {
        return installed.to_string_lossy().to_string();
    }
    "tunnel.sh".to_string()
}

pub fn tunnel_check_secs() -> u64 {
    std::env::var("GSHINE_TUNNEL_CHECK_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(60)
}

const TUNNEL_CHECK_FAILURES: u32 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TunnelOutcome {
    Success,
    Failed,
    RateLimited,
    Unpublished,
}



#[derive(Clone, Debug)]
pub enum TunnelEvent {
    Starting,
    Active { url: String },
    Failed { detail: String, rate_limited: bool },
}

pub type TunnelObserver = Arc<dyn Fn(TunnelEvent) + Send + Sync>;

#[derive(Clone, Debug)]
pub struct TunnelStatus {
    pub provider: String,
    pub state: String,
    pub url: Option<String>,
    pub detail: Option<String>,
    pub fallback_active: bool,
}

impl Default for TunnelStatus {
    fn default() -> Self {
        Self {
            provider: "none".to_string(),
            state: "disabled".to_string(),
            url: None,
            detail: None,
            fallback_active: false,
        }
    }
}

pub fn provider_label(provider: &str) -> &'static str {
    match provider {
        "pinggy" => "Pinggy",
        "tunnl" => "tunnl.gg",
        "cloudflare" => "Cloudflare",
        _ => "relais",
    }
}

pub fn is_known_provider(provider: &str) -> bool {
    matches!(provider, "cloudflare" | "pinggy" | "tunnl")
}

fn scan_https_host(text: &str, suffixes: &[&str]) -> Option<String> {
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
        let host = host.trim_end_matches('.').to_string();
        if suffixes
            .iter()
            .any(|s| host.ends_with(s) && host.len() > s.len() && !host.starts_with('.'))
        {
            return Some(format!("https://{}", host));
        }
        idx = start + needle.len();
    }
    None
}

pub fn parse_provider_url(provider: &str, line: &str) -> Option<String> {
    match provider {
        "pinggy" => scan_https_host(
            line,
            &[
                ".pinggy.link",
                ".pinggy-free.link",
                ".pinggy.net",
                ".pinggy.online",
            ],
        ),
        "tunnl" => {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                if v.get("event").and_then(|e| e.as_str()) == Some("tunnel") {
                    if let Some(u) = v.get("url").and_then(|u| u.as_str()) {
                        if let Some(parsed) = scan_https_host(u, &[".tunnl.gg"]) {
                            return Some(parsed);
                        }
                    }
                }
            }
            scan_https_host(line, &[".tunnl.gg"])
        }
        _ => None,
    }
}

async fn probe_tunnel_url(base_url: &str) -> Option<bool> {
    let mut cmd = Command::new("curl");
    cmd.args([
        "-fsS",
        "--max-time",
        "8",
        "--connect-timeout",
        "5",
        "-o",
        "/dev/null",
        base_url,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .kill_on_drop(true);
    match tokio::time::timeout(Duration::from_secs(10), cmd.status()).await {
        Ok(Ok(status)) => Some(status.success()),
        Ok(Err(_)) => None,
        Err(_) => Some(false),
    }
}

pub fn tunnel_dns_wait_secs() -> u64 {
    std::env::var("GSHINE_TUNNEL_DNS_WAIT_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        // Cloudflare publie les noms de quick tunnel avec un retard variable
        // (incident #1835 : 5–15 min, voire plus) : attendre 10 min par défaut
        // plutôt que de tuer le tunnel à 90 s et repartir sur un nouveau nom.
        .unwrap_or(600)
}

fn host_from_base_url(base_url: &str) -> Option<String> {
    let rest = base_url.trim();
    let rest = rest
        .strip_prefix("https://")
        .or_else(|| rest.strip_prefix("http://"))?;
    let host = rest.split('/').next()?.split(':').next()?.trim();
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

fn dns_json_has_a(body: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return false;
    };
    v.get("Answer")
        .and_then(|a| a.as_array())
        .map(|answers| {
            answers.iter().any(|ans| {
                ans.get("type").and_then(|t| t.as_u64()) == Some(1)
                    && ans
                        .get("data")
                        .and_then(|d| d.as_str())
                        .map(|s| !s.is_empty())
                        .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

enum DnsQuery {
    Resolved,
    NotFound,
    Unavailable,
}

/// Interroge Cloudflare DoH (1.1.1.1) sans passer par le résolveur local :
/// ainsi le cache local n'emmagasine pas un NXDOMAIN pendant la propagation
/// du quick tunnel.
async fn doh_lookup_a(host: &str) -> DnsQuery {
    let url = format!(
        "https://cloudflare-dns.com/dns-query?name={}&type=A",
        host
    );
    let mut cmd = Command::new("curl");
    cmd.args([
        "-sS",
        "--max-time",
        "5",
        "--connect-timeout",
        "3",
        "-H",
        "accept: application/dns-json",
        &url,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .kill_on_drop(true);
    match tokio::time::timeout(Duration::from_secs(7), cmd.output()).await {
        Ok(Ok(out)) => {
            let body = String::from_utf8_lossy(&out.stdout);
            if dns_json_has_a(&body) {
                DnsQuery::Resolved
            } else if body.contains("\"Status\"") {
                DnsQuery::NotFound
            } else {
                DnsQuery::Unavailable
            }
        }
        Ok(Err(_)) | Err(_) => DnsQuery::Unavailable,
    }
}

static DNS_QUERY_ID: AtomicU16 = AtomicU16::new(0x1000);

fn next_dns_id() -> u16 {
    DNS_QUERY_ID.fetch_add(1, Ordering::Relaxed)
}

fn build_dns_a_query(id: u16, host: &str) -> Option<Vec<u8>> {
    let mut p = Vec::with_capacity(64);
    p.extend_from_slice(&id.to_be_bytes());
    // flags RD, QDCOUNT=1
    p.extend_from_slice(&[0x01, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
    let host = host.trim_end_matches('.');
    if host.is_empty() || host.len() > 253 {
        return None;
    }
    for label in host.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        p.push(label.len() as u8);
        p.extend_from_slice(label.as_bytes());
    }
    p.push(0);
    p.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]); // A, IN
    Some(p)
}

fn skip_dns_name(p: &[u8], mut i: usize) -> Option<usize> {
    loop {
        let len = *p.get(i)?;
        if len == 0 {
            return Some(i + 1);
        }
        if len & 0xC0 == 0xC0 {
            return Some(i + 2);
        }
        if len & 0xC0 != 0 {
            return None;
        }
        i += 1 + len as usize;
        if i > p.len() {
            return None;
        }
    }
}

/// Retourne Some(true) si la réponse contient un enregistrement A,
/// Some(false) si c'est une réponse valide sans A (NXDOMAIN/NODATA),
/// None si le paquet est inexploitable.
fn dns_response_has_a(p: &[u8], id: u16) -> Option<bool> {
    if p.len() < 12 {
        return None;
    }
    if u16::from_be_bytes([p[0], p[1]]) != id {
        return None;
    }
    let flags = u16::from_be_bytes([p[2], p[3]]);
    if flags & 0x8000 == 0 {
        return None;
    }
    let qd = u16::from_be_bytes([p[4], p[5]]) as usize;
    let an = u16::from_be_bytes([p[6], p[7]]) as usize;
    let mut i = 12;
    for _ in 0..qd {
        i = skip_dns_name(p, i)?;
        if i + 4 > p.len() {
            return None;
        }
        i += 4;
    }
    for _ in 0..an {
        i = skip_dns_name(p, i)?;
        if i + 10 > p.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([p[i], p[i + 1]]);
        let rclass = u16::from_be_bytes([p[i + 2], p[i + 3]]);
        let rdlen = u16::from_be_bytes([p[i + 8], p[i + 9]]) as usize;
        i += 10;
        if i + rdlen > p.len() {
            return None;
        }
        if rtype == 1 && rclass == 1 && rdlen == 4 {
            return Some(true);
        }
        i += rdlen;
    }
    Some(false)
}

async fn cloudflare_ns_addrs() -> Vec<SocketAddr> {
    let mut out: Vec<SocketAddr> = Vec::new();
    for ns in ["kevin.ns.cloudflare.com", "marjory.ns.cloudflare.com"] {
        if let Ok(addrs) = tokio::net::lookup_host((ns, 53)).await {
            for addr in addrs {
                if !out.contains(&addr) {
                    out.push(addr);
                }
            }
        }
    }
    out
}

async fn query_authoritative_a(host: &str, addr: SocketAddr) -> Option<bool> {
    let bind = if addr.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
    let socket = tokio::net::UdpSocket::bind(bind).await.ok()?;
    socket.connect(addr).await.ok()?;
    let id = next_dns_id();
    let packet = build_dns_a_query(id, host)?;
    socket.send(&packet).await.ok()?;
    let mut buf = [0u8; 2048];
    match tokio::time::timeout(Duration::from_millis(500), socket.recv(&mut buf)).await {
        Ok(Ok(n)) => dns_response_has_a(&buf[..n], id),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DnsWait {
    Resolved,
    TimedOut,
    Unavailable,
    Stopped,
}

fn record_recent_line(last_lines: &mut Vec<String>, line: String) {
    last_lines.push(line);
    if last_lines.len() > 12 {
        last_lines.remove(0);
    }
}

fn failure_detail_from_lines(last_lines: &[String]) -> (String, bool) {
    let detail = last_lines
        .iter()
        .filter(|l| {
            let low = l.to_lowercase();
            let looks_error = low.contains("err")
                || low.contains("status")
                || low.contains("fail")
                || low.contains("429")
                || low.contains("1015");
            !l.trim().is_empty() && (!low.contains("https://") || looks_error)
        })
        .rev()
        .take(3)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .cloned()
        .collect::<Vec<_>>()
        .join(" | ");
    let low = detail.to_lowercase();
    let rate_limited = low.contains("status 429")
        || low.contains("error code: 1015")
        || low.contains("too many requests");
    (detail, rate_limited)
}

async fn wait_for_public_dns(base_url: &str, stopped: &AtomicBool) -> DnsWait {
    let secs = tunnel_dns_wait_secs();
    if secs == 0 {
        return DnsWait::Resolved;
    }
    let Some(host) = host_from_base_url(base_url) else {
        return DnsWait::Resolved;
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    let mut waiting_logged = false;
    // Pour les quick tunnels, interroger directement les NS autoritaires
    // évite le cache négatif (SOA min 60 s) des résolveurs récursifs DoH.
    let mut ns_servers = if host.ends_with(".trycloudflare.com") {
        cloudflare_ns_addrs().await
    } else {
        Vec::new()
    };
    let mut working_ns: Option<SocketAddr> = None;
    loop {
        if stopped.load(Ordering::SeqCst) {
            return DnsWait::Stopped;
        }
        let mut resolved: Option<bool> = None;
        if let Some(addr) = working_ns {
            match query_authoritative_a(&host, addr).await {
                Some(v) => resolved = Some(v),
                None => working_ns = None,
            }
        }
        if resolved.is_none() {
            for addr in &ns_servers {
                if let Some(v) = query_authoritative_a(&host, *addr).await {
                    working_ns = Some(*addr);
                    resolved = Some(v);
                    break;
                }
            }
        }
        if resolved.is_none() && !ns_servers.is_empty() {
            // UDP/53 bloqué : repli sur DoH.
            ns_servers.clear();
        }
        let outcome = match resolved {
            Some(true) => DnsQuery::Resolved,
            Some(false) => DnsQuery::NotFound,
            None => doh_lookup_a(&host).await,
        };
        match outcome {
            DnsQuery::Resolved => {
                if waiting_logged {
                    log("TUNNEL", &format!("DNS public résolu pour {}", host));
                }
                return DnsWait::Resolved;
            }
            DnsQuery::Unavailable => {
                log(
                    "TUNNEL",
                    "vérification DNS publique impossible (DoH/curl) — vérification HTTP directe",
                );
                return DnsWait::Unavailable;
            }
            DnsQuery::NotFound => {}
        }
        if !waiting_logged {
            log(
                "TUNNEL",
                &format!(
                    "attente de la publication DNS de {} (max {} s)…",
                    host, secs
                ),
            );
            waiting_logged = true;
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            log(
                "TUNNEL",
                &format!(
                    "DNS public de {} non résolu après {} s — tunnel non publié, lien refusé",
                    host, secs
                ),
            );
            return DnsWait::TimedOut;
        }
        tokio::time::sleep(Duration::from_millis(250).min(deadline - now)).await;
    }
}

pub fn public_tunnel_url(base_url: &str, auth_token: Option<&str>) -> String {
    let mut url = format!("{}/", base_url.trim_end_matches('/'));
    if let Some(tok) = auth_token {
        if !tok.is_empty() {
            url.push_str("#token=");
            url.push_str(&url_encode_component(tok));
        }
    }
    url
}

async fn copy_url_to_clipboard(url: &str) {
    if env_truthy("GSHINE_NO_CLIPBOARD", false) {
        log("TUNNEL", "copie presse-papiers désactivée (GSHINE_NO_CLIPBOARD)");
        return;
    }
    let url_clone = url.to_string();
    match tokio::task::spawn_blocking(move || copy_to_clipboard(&url_clone)).await {
        Ok((true, Some(tool))) => {
            log("TUNNEL", &format!("lien copié dans le presse-papiers ({})", tool));
        }
        _ => log(
            "TUNNEL",
            "copie presse-papiers impossible (wl-copy/xclip/xsel absents ou sans session graphique)",
        ),
    }
}

pub fn find_ssh_bin() -> Option<String> {
    if let Ok(v) = std::env::var("GSHINE_SSH_BIN") {
        let v = v.trim();
        if !v.is_empty() {
            return Some(expand_tilde(v).to_string_lossy().to_string());
        }
    }
    find_in_path("ssh").map(|p| p.to_string_lossy().to_string())
}

fn make_observer(
    status: Arc<RwLock<TunnelStatus>>,
    generation: Arc<AtomicU64>,
    my_gen: u64,
    provider: String,
    fallback_active: bool,
) -> TunnelObserver {
    Arc::new(move |ev: TunnelEvent| {
        if generation.load(Ordering::SeqCst) != my_gen {
            return;
        }
        let mut st = status.write().unwrap();
        match ev {
            TunnelEvent::Starting => {
                st.provider = provider.clone();
                st.state = "starting".to_string();
                st.url = None;
                st.detail = None;
                st.fallback_active = fallback_active;
            }
            TunnelEvent::Active { url } => {
                st.provider = provider.clone();
                st.state = "active".to_string();
                st.url = Some(url);
                st.detail = None;
                st.fallback_active = fallback_active;
            }
            TunnelEvent::Failed {
                detail,
                rate_limited,
            } => {
                st.provider = provider.clone();
                st.state = if rate_limited {
                    "rate_limited".to_string()
                } else {
                    "failed".to_string()
                };
                st.url = None;
                st.detail = if detail.trim().is_empty() {
                    None
                } else {
                    Some(detail)
                };
                st.fallback_active = fallback_active;
            }
        }
    })
}

pub struct TunnelManager {
    port: u16,
    tls: bool,
    auth_token: Option<String>,
    tunnel_bin: Option<String>,
    disabled: bool,
    url: Arc<RwLock<Option<String>>>,
    status: Arc<RwLock<TunnelStatus>>,
    generation: Arc<AtomicU64>,
    cloudflare: Mutex<Option<(Arc<AutoTunnel>, tokio::task::JoinHandle<()>)>>,
    fallback: Mutex<Option<(Arc<FallbackTunnel>, tokio::task::JoinHandle<()>)>>,
    switching: tokio::sync::Mutex<()>,
    rt: tokio::runtime::Handle,
    cache_dir: Option<PathBuf>,
    autostart: Arc<AtomicBool>,
}

impl TunnelManager {
    pub fn new(
        port: u16,
        tls: bool,
        auth_token: Option<String>,
        tunnel_bin: Option<String>,
        url: Arc<RwLock<Option<String>>>,
        disabled: bool,
        cache_dir: Option<PathBuf>,
    ) -> Self {
        let autostart = cache_dir
            .as_deref()
            .map(load_autostart)
            .unwrap_or(false);
        Self {
            port,
            tls,
            auth_token,
            tunnel_bin,
            disabled,
            url,
            status: Arc::new(RwLock::new(TunnelStatus::default())),
            generation: Arc::new(AtomicU64::new(0)),
            cloudflare: Mutex::new(None),
            fallback: Mutex::new(None),
            switching: tokio::sync::Mutex::new(()),
            rt: tokio::runtime::Handle::current(),
            cache_dir,
            autostart: Arc::new(AtomicBool::new(autostart)),
        }
    }

    fn set_status(&self, provider: &str, state: &str, detail: Option<String>) {
        let mut st = self.status.write().unwrap();
        st.provider = provider.to_string();
        st.state = state.to_string();
        st.detail = detail;
        st.fallback_active = provider == "pinggy" || provider == "tunnl";
        if state != "active" {
            st.url = None;
        }
    }

    pub fn status_snapshot(&self) -> TunnelStatus {
        let mut st = self.status.read().unwrap().clone();
        let url = self.url.read().unwrap().clone();
        st.url = if st.state == "active" { url } else { None };
        st
    }

    pub fn status_json(&self) -> serde_json::Value {
        let st = self.status_snapshot();
        let fallback_suggested = st.provider == "cloudflare"
            && matches!(st.state.as_str(), "starting" | "rate_limited" | "failed");
        serde_json::json!({
            "provider": st.provider,
            "state": st.state,
            "url": st.url,
            "detail": st.detail,
            "fallback_active": st.fallback_active,
            "fallback_suggested": fallback_suggested,
            "autostart": self.autostart.load(Ordering::SeqCst),
            "needs_confirmation": true,
            "providers": [
                {
                    "id": "pinggy",
                    "label": "Pinggy",
                    "note": "gratuit, tunnel ~60 min, HTTPS/WSS"
                },
                {
                    "id": "tunnl",
                    "label": "tunnl.gg",
                    "note": "gratuit, 5 Go/jour, 24 h max, page d'avertissement 1×/jour"
                }
            ]
        })
    }

    /// Prépare le gestionnaire au démarrage SANS aucune requête réseau :
    /// le tunnel public n'est créé que sur demande explicite de l'utilisateur
    /// (tray, page ou POST /api/tunnel/provider?confirm=1).
    pub fn init(self: &Arc<Self>) {
        if self.disabled {
            self.set_status("none", "disabled", None);
            return;
        }
        if self.autostart.load(Ordering::SeqCst) {
            log(
                "TUNNEL",
                "tunnel Cloudflare au démarrage activé — demande automatique",
            );
            if let Err(e) = self.request_provider("cloudflare", true) {
                log(
                    "TUNNEL",
                    &format!("demande automatique au démarrage impossible : {}", e),
                );
            }
            return;
        }
        self.set_status("cloudflare", "idle", None);
        log(
            "TUNNEL",
            "tunnel public inactif au démarrage — aucune demande automatique (activer « Tunnel Cloudflare au démarrage » dans la page ou demander depuis le tray)",
        );
    }

    /// Active/désactive l'option persistante « Tunnel Cloudflare au
    /// démarrage ». Activée : le tunnel est demandé au démarrage du serveur
    /// (et tout de suite s'il ne tourne pas) et recréé avec backoff en cas
    /// d'échec ou de perte ; désactivée : le tunnel en cours est arrêté et ne
    /// sera plus demandé au démarrage.
    pub fn set_autostart(self: &Arc<Self>, enabled: bool, confirm: bool) -> Result<(), String> {
        if !confirm {
            return Err(
                "confirmation explicite requise pour modifier le tunnel au démarrage (confirm=1)"
                    .to_string(),
            );
        }
        if self.disabled {
            if enabled {
                return Err("tunnel public désactivé (--no-tunnel)".to_string());
            }
            self.autostart.store(false, Ordering::SeqCst);
            if let Some(dir) = self.cache_dir.as_deref() {
                save_autostart(dir, false)?;
            }
            return Ok(());
        }
        if let Some(dir) = self.cache_dir.as_deref() {
            save_autostart(dir, enabled)?;
        }
        self.autostart.store(enabled, Ordering::SeqCst);
        if enabled {
            log(
                "TUNNEL",
                "tunnel Cloudflare au démarrage activé (reconnexion automatique) — demande immédiate",
            );
            self.request_provider("cloudflare", true)?;
        } else {
            log(
                "TUNNEL",
                "tunnel Cloudflare au démarrage désactivé — arrêt du tunnel",
            );
            let me = self.clone();
            self.rt.spawn(async move {
                me.stop().await;
            });
        }
        Ok(())
    }

    /// Change de relais public. `confirm` doit être explicitement vrai :
    /// aucun relais de secours n'est activé automatiquement.
    pub fn request_provider(self: &Arc<Self>, provider: &str, confirm: bool) -> Result<(), String> {
        let p = provider.trim().to_lowercase();
        if !is_known_provider(&p) {
            return Err(format!(
                "relais inconnu : {} (attendu cloudflare, pinggy ou tunnl)",
                provider
            ));
        }
        if !confirm {
            return Err(
                "confirmation explicite requise pour changer de relais (confirm=1)".to_string(),
            );
        }
        if self.disabled {
            return Err("tunnel public désactivé (--no-tunnel)".to_string());
        }
        let current = self.status_snapshot();
        if current.provider == p && current.state == "active" && current.url.is_some() {
            log(
                "TUNNEL",
                &format!("relais {} déjà actif", provider_label(&p)),
            );
            return Ok(());
        }
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        *self.url.write().unwrap() = None;
        self.set_status(&p, "starting", None);
        log(
            "TUNNEL",
            &format!(
                "bascule vers le relais {} demandée (confirmation explicite)",
                provider_label(&p)
            ),
        );
        let me = self.clone();
        let provider_owned = p.clone();
        self.rt.spawn(async move {
            me.switch_to(provider_owned, gen).await;
        });
        Ok(())
    }

    /// Relance le relais courant (Cloudflare ou relais de secours actif)
    /// pour obtenir une nouvelle URL. Confirmation explicite requise.
    pub fn restart_current(self: &Arc<Self>, confirm: bool) -> Result<(), String> {
        if !confirm {
            return Err(
                "confirmation explicite requise pour relancer un tunnel (confirm=1)".to_string(),
            );
        }
        if self.disabled {
            return Err("tunnel public désactivé (--no-tunnel)".to_string());
        }
        let current = self.status_snapshot();
        let provider = if is_known_provider(&current.provider) {
            current.provider.clone()
        } else {
            "cloudflare".to_string()
        };
        if current.state == "starting" {
            return Err("un tunnel est déjà en cours de démarrage".to_string());
        }
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        *self.url.write().unwrap() = None;
        self.set_status(&provider, "starting", None);
        log(
            "TUNNEL",
            &format!(
                "relance d'un nouveau tunnel {} demandée (confirmation explicite)",
                provider_label(&provider)
            ),
        );
        let me = self.clone();
        self.rt.spawn(async move {
            me.switch_to(provider, gen).await;
        });
        Ok(())
    }

    async fn switch_to(self: Arc<Self>, provider: String, gen: u64) {
        let _guard = self.switching.lock().await;
        if self.generation.load(Ordering::SeqCst) != gen {
            return;
        }
        let old_cf = self.cloudflare.lock().unwrap().take();
        if let Some((tun, handle)) = old_cf {
            tun.stop().await;
            handle.abort();
        }
        let old_fb = self.fallback.lock().unwrap().take();
        if let Some((tun, handle)) = old_fb {
            tun.stop().await;
            handle.abort();
        }
        if self.generation.load(Ordering::SeqCst) != gen {
            return;
        }
        *self.url.write().unwrap() = None;
        self.set_status(&provider, "starting", None);
        let observer = make_observer(
            self.status.clone(),
            self.generation.clone(),
            gen,
            provider.clone(),
            provider != "cloudflare",
        );
        if provider == "cloudflare" {
            let tun = Arc::new(
                AutoTunnel::new(
                    self.port,
                    self.tls,
                    self.auth_token.clone(),
                    self.url.clone(),
                )
                .with_observer(observer)
                .with_autostart(self.autostart.clone()),
            );
            let handle = tun.clone().start(self.tunnel_bin.clone());
            *self.cloudflare.lock().unwrap() = Some((tun, handle));
        } else {
            let Some(ssh) = find_ssh_bin() else {
                let detail =
                    "ssh introuvable (installer openssh-client ou définir GSHINE_SSH_BIN)".to_string();
                log(
                    "TUNNEL",
                    &format!(
                        "relais {} indisponible : {}",
                        provider_label(&provider),
                        detail
                    ),
                );
                let mut st = self.status.write().unwrap();
                st.state = "failed".to_string();
                st.url = None;
                st.detail = Some(detail);
                return;
            };
            let tun = Arc::new(
                FallbackTunnel::new(
                    &provider,
                    self.port,
                    self.tls,
                    self.auth_token.clone(),
                    self.url.clone(),
                    ssh,
                )
                .with_observer(observer),
            );
            let handle = tun.clone().start();
            *self.fallback.lock().unwrap() = Some((tun, handle));
        }
    }

    pub async fn stop(&self) {
        let _guard = self.switching.lock().await;
        self.generation.fetch_add(1, Ordering::SeqCst);
        let old_cf = self.cloudflare.lock().unwrap().take();
        let old_fb = self.fallback.lock().unwrap().take();
        *self.url.write().unwrap() = None;
        {
            let mut st = self.status.write().unwrap();
            if st.state != "disabled" {
                st.state = "stopped".to_string();
                st.url = None;
                st.detail = None;
            }
        }
        if let Some((tun, handle)) = old_cf {
            tun.stop().await;
            handle.abort();
        }
        if let Some((tun, handle)) = old_fb {
            tun.stop().await;
            handle.abort();
        }
    }
}

impl AutoTunnel {
    pub fn new(
        port: u16,
        tls: bool,
        auth_token: Option<String>,
        url: Arc<RwLock<Option<String>>>,
    ) -> Self {
        Self {
            port,
            tls,
            auth_token,
            url,
            stopped: Arc::new(AtomicBool::new(false)),
            pid: Arc::new(Mutex::new(None)),
            observer: None,
            autostart: None,
        }
    }

    pub fn with_observer(mut self, observer: TunnelObserver) -> Self {
        self.observer = Some(observer);
        self
    }

    pub fn with_autostart(mut self, autostart: Arc<AtomicBool>) -> Self {
        self.autostart = Some(autostart);
        self
    }

    fn retry_enabled(&self) -> bool {
        self.autostart
            .as_ref()
            .map(|flag| flag.load(Ordering::SeqCst))
            .unwrap_or(false)
    }

    fn emit(&self, event: TunnelEvent) {
        if let Some(observer) = &self.observer {
            observer(event);
        }
    }

    pub fn start(
        self: Arc<Self>,
        tunnel_bin: Option<String>,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let binary = find_cloudflared_bin(tunnel_bin.as_deref());
            let Some(binary) = binary else {
                let detail = "cloudflared introuvable (installer cloudflared ou passer --tunnel-bin / CLOUDFLARED_BIN)".to_string();
                log(
                    "TUNNEL",
                    "cloudflared introuvable — tunnel Cloudflare automatique désactivé (installer cloudflared ou passer --tunnel-bin / CLOUDFLARED_BIN)",
                );
                self.emit(TunnelEvent::Failed {
                    detail,
                    rate_limited: false,
                });
                return;
            };
            let mut first = true;
            let mut next_delay: u64 = 2;
            let mut failure_streak: u32 = 0;
            while !self.stopped.load(Ordering::SeqCst) {
                if !first {
                    tokio::time::sleep(Duration::from_secs(next_delay)).await;
                    if self.stopped.load(Ordering::SeqCst) {
                        break;
                    }
                }
                first = false;
                match self.run_once(&binary).await {
                    // Recréation d'un tunnel qui était actif (mort ou lien
                    // invalide) : toujours automatique. Un échec de création
                    // (429, DNS non publié, erreur cloudflared) s'arrête là
                    // sans l'option de démarrage automatique ; avec l'option
                    // active, il est retenté avec un backoff croissant.
                    TunnelOutcome::Success => {
                        next_delay = 2;
                        failure_streak = 0;
                    }
                    TunnelOutcome::Failed => {
                        if !self.retry_enabled() {
                            log(
                                "TUNNEL",
                                "échec du tunnel Cloudflare — pas de relance automatique (redemander depuis le tray)",
                            );
                            break;
                        }
                        failure_streak = failure_streak.saturating_add(1);
                        let base = tunnel_retry_base_secs();
                        next_delay = (base << (failure_streak - 1).min(6)).min(300);
                        log(
                            "TUNNEL",
                            &format!(
                                "échec du tunnel Cloudflare — nouvelle tentative automatique dans {} s",
                                next_delay
                            ),
                        );
                    }
                    TunnelOutcome::RateLimited => {
                        if !self.retry_enabled() {
                            log(
                                "TUNNEL",
                                "limite de création Cloudflare (429/1015) — pas de relance automatique (redemander depuis le tray)",
                            );
                            break;
                        }
                        failure_streak = failure_streak.saturating_add(1);
                        let base = (tunnel_retry_base_secs() * 12).max(60);
                        next_delay = (base << (failure_streak - 1).min(3)).min(900);
                        log(
                            "TUNNEL",
                            &format!(
                                "limite de création Cloudflare (429/1015) — nouvelle tentative automatique dans {} s",
                                next_delay
                            ),
                        );
                    }
                    TunnelOutcome::Unpublished => {
                        if !self.retry_enabled() {
                            log(
                                "TUNNEL",
                                "tunnel Cloudflare non publié (DNS) — pas de relance automatique (redemander depuis le tray)",
                            );
                            break;
                        }
                        failure_streak = failure_streak.saturating_add(1);
                        let base = tunnel_retry_base_secs() * 3;
                        next_delay = (base << (failure_streak - 1).min(5)).min(300);
                        log(
                            "TUNNEL",
                            &format!(
                                "tunnel Cloudflare non publié (DNS) — nouvelle tentative automatique dans {} s",
                                next_delay
                            ),
                        );
                    }
                }
            }
        })
    }

    async fn run_once(&self, binary: &str) -> TunnelOutcome {
        let script = tunnel_script();
        let mut cmd = Command::new(&script);
        cmd.arg("--port")
            .arg(self.port.to_string())
            .arg("--bin")
            .arg(binary);
        if self.tls {
            cmd.arg("--https");
        }
        log("TUNNEL", "démarrage du tunnel Cloudflare automatique…");
        self.emit(TunnelEvent::Starting);
        // cloudflared écrit ses logs (dont l'URL du quick tunnel) sur stderr,
        // les binaires simulés/tests sur stdout : lire les deux flux fusionnés.
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(exc) => {
                log("TUNNEL", &format!("lancement du tunnel Cloudflare impossible : {}", exc));
                self.emit(TunnelEvent::Failed {
                    detail: exc.to_string(),
                    rate_limited: false,
                });
                return TunnelOutcome::Failed;
            }
        };
        if let Some(pid) = child.id() {
            *self.pid.lock().unwrap() = Some(pid as i32);
        }
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (line_tx, mut line_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let tx_out = line_tx.clone();
        let out_task = tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if tx_out.send(line).is_err() {
                    break;
                }
            }
        });
        let tx_err = line_tx.clone();
        let err_task = tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if tx_err.send(line).is_err() {
                    break;
                }
            }
        });
        // ne garde pas de clone du canal : line_rx doit se terminer dès que
        // stdout/stderr sont fermés (échec rapide de cloudflared, ex. 429).
        drop(line_tx);
        let mut found: Option<String> = None;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
        let mut last_lines: Vec<String> = Vec::new();
        while !self.stopped.load(Ordering::SeqCst) {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            match tokio::time::timeout(remaining, line_rx.recv()).await {
                Ok(Some(line)) => {
                    record_recent_line(&mut last_lines, line.clone());
                    if let Some(url) = parse_tunnel_url(&line) {
                        found = Some(url);
                        break;
                    }
                }
                Ok(None) => break,
                Err(_) => break,
            }
        }
        let _ = (out_task, err_task);
        let Some(base_url) = found else {
            let detail = last_lines
                .iter()
                .filter(|l| !l.trim().is_empty())
                .rev()
                .take(3)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .cloned()
                .collect::<Vec<_>>()
                .join(" | ");
            if !self.stopped.load(Ordering::SeqCst) {
                log(
                    "TUNNEL",
                    &format!(
                        "échec du tunnel Cloudflare automatique{}",
                        if detail.is_empty() {
                            " (délai dépassé)".to_string()
                        } else {
                            format!(" : {}", detail)
                        }
                    ),
                );
            }
            let low_detail = detail.to_lowercase();
            let rate_limited = low_detail.contains("status 429")
                || low_detail.contains("error code: 1015")
                || low_detail.contains("too many requests");
            let failure_detail = if detail.is_empty() {
                "délai dépassé".to_string()
            } else {
                detail.clone()
            };
            self.emit(TunnelEvent::Failed {
                detail: failure_detail,
                rate_limited,
            });
            self.stop_child().await;
            let _ = child.wait().await;
            return if rate_limited {
                TunnelOutcome::RateLimited
            } else {
                TunnelOutcome::Failed
            };
        };
        match wait_for_public_dns(&base_url, &self.stopped).await {
            DnsWait::Resolved => {}
            DnsWait::Stopped => {
                self.stop_child().await;
                let _ = child.wait().await;
                *self.pid.lock().unwrap() = None;
                return TunnelOutcome::Success;
            }
            DnsWait::Unavailable => {
                if !matches!(probe_tunnel_url(&base_url).await, Some(true)) {
                    while let Ok(line) = line_rx.try_recv() {
                        record_recent_line(&mut last_lines, line);
                    }
                    return self
                        .fail_unpublished(
                            &mut child,
                            last_lines,
                            "vérification HTTP de l'URL impossible",
                        )
                        .await;
                }
            }
            DnsWait::TimedOut => {
                while let Ok(line) = line_rx.try_recv() {
                    record_recent_line(&mut last_lines, line);
                }
                let reason = format!("DNS public non publié après {} s", tunnel_dns_wait_secs());
                return self
                    .fail_unpublished(&mut child, last_lines, &reason)
                    .await;
            }
        }
        let url = public_tunnel_url(&base_url, self.auth_token.as_deref());
        *self.url.write().unwrap() = Some(url.clone());
        log("TUNNEL", &format!("lien Cloudflare : {}", url));
        self.emit(TunnelEvent::Active { url: url.clone() });
        copy_url_to_clipboard(&url).await;
        // Drain de la sortie pendant que le tunnel vit ; s'arrête à la mort du processus.
        // Vérifie aussi périodiquement que le lien public répond encore ; sinon le
        // tunnel est recréé automatiquement avec une nouvelle URL.
        let check_interval = Duration::from_secs(tunnel_check_secs());
        let mut last_check = tokio::time::Instant::now();
        let mut check_failures: u32 = 0;
        let mut curl_missing_logged = false;
        while !self.stopped.load(Ordering::SeqCst) {
            match tokio::time::timeout(Duration::from_millis(500), line_rx.recv()).await {
                Ok(Some(line)) => {
                    let low = line.to_lowercase();
                    if low.contains(" err ") || low.contains("fatal") || low.contains("failed to") {
                        let trimmed: String = line.chars().rev().take(240).collect::<String>().chars().rev().collect();
                        log("TUNNEL", &trimmed);
                    }
                }
                Ok(None) => {
                    if !self.stopped.load(Ordering::SeqCst) {
                        log("TUNNEL", "cloudflared arrêté de façon inattendue");
                    }
                    break;
                }
                Err(_) => {
                    // vérifie si le processus est encore vivant
                    if let Ok(Some(status)) = child.try_wait() {
                        if !self.stopped.load(Ordering::SeqCst) {
                            log(
                                "TUNNEL",
                                &format!("cloudflared arrêté de façon inattendue (code {})", status),
                            );
                        }
                        break;
                    }
                }
            }
            if self.stopped.load(Ordering::SeqCst) {
                break;
            }
            if last_check.elapsed() >= check_interval {
                last_check = tokio::time::Instant::now();
                match probe_tunnel_url(&base_url).await {
                    Some(true) => {
                        if check_failures > 0 {
                            log("TUNNEL", "lien Cloudflare de nouveau accessible");
                        }
                        check_failures = 0;
                    }
                    Some(false) => {
                        check_failures += 1;
                        log(
                            "TUNNEL",
                            &format!(
                                "lien Cloudflare injoignable ({}/{})",
                                check_failures, TUNNEL_CHECK_FAILURES
                            ),
                        );
                        if check_failures >= TUNNEL_CHECK_FAILURES {
                            log(
                                "TUNNEL",
                                "lien Cloudflare invalide — recréation automatique du tunnel",
                            );
                            break;
                        }
                    }
                    None => {
                        if !curl_missing_logged {
                            log(
                                "TUNNEL",
                                "vérification du lien Cloudflare impossible (curl introuvable)",
                            );
                            curl_missing_logged = true;
                        }
                        check_failures = 0;
                    }
                }
            }
        }
        self.stop_child().await;
        let _ = child.wait().await;
        *self.pid.lock().unwrap() = None;
        if !self.stopped.load(Ordering::SeqCst) {
            // invalide le lien mort : sera remplacé au redémarrage automatique
            *self.url.write().unwrap() = None;
            self.emit(TunnelEvent::Starting);
        }
        TunnelOutcome::Success
    }

    async fn fail_unpublished(
        &self,
        child: &mut tokio::process::Child,
        last_lines: Vec<String>,
        reason: &str,
    ) -> TunnelOutcome {
        self.stop_child().await;
        let _ = child.wait().await;
        *self.pid.lock().unwrap() = None;
        if self.stopped.load(Ordering::SeqCst) {
            return TunnelOutcome::Success;
        }
        let (line_detail, rate_limited) = failure_detail_from_lines(&last_lines);
        let detail = if line_detail.is_empty() {
            reason.to_string()
        } else {
            format!("{} — {}", reason, line_detail)
        };
        log("TUNNEL", &format!("tunnel Cloudflare non publié : {}", detail));
        *self.url.write().unwrap() = None;
        self.emit(TunnelEvent::Failed {
            detail,
            rate_limited,
        });
        if rate_limited {
            TunnelOutcome::RateLimited
        } else {
            TunnelOutcome::Unpublished
        }
    }

    async fn stop_child(&self) {
        let pid = self.pid.lock().unwrap().take();
        if let Some(pid) = pid {
            unsafe {
                libc::killpg(pid, libc::SIGTERM);
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            unsafe {
                libc::killpg(pid, libc::SIGKILL);
            }
        }
    }

    pub async fn stop(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        let pid = self.pid.lock().unwrap().take();
        if let Some(pid) = pid {
            unsafe {
                libc::killpg(pid, libc::SIGTERM);
            }
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            while tokio::time::Instant::now() < deadline {
                // vérifie si le groupe existe encore
                let alive = unsafe { libc::killpg(pid, 0) == 0 };
                if !alive {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            if unsafe { libc::killpg(pid, 0) == 0 } {
                unsafe {
                    libc::killpg(pid, libc::SIGKILL);
                }
            }
        }
        log("TUNNEL", "tunnel Cloudflare arrêté");
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FallbackOutcome {
    Success,
    Failed,
}

pub struct FallbackTunnel {
    provider: String,
    port: u16,
    tls: bool,
    auth_token: Option<String>,
    url: Arc<RwLock<Option<String>>>,
    ssh_bin: String,
    known_hosts: std::path::PathBuf,
    observer: Option<TunnelObserver>,
    stopped: Arc<AtomicBool>,
    pid: Arc<Mutex<Option<i32>>>,
}

impl FallbackTunnel {
    pub fn new(
        provider: &str,
        port: u16,
        tls: bool,
        auth_token: Option<String>,
        url: Arc<RwLock<Option<String>>>,
        ssh_bin: String,
    ) -> Self {
        Self {
            provider: provider.to_string(),
            port,
            tls,
            auth_token,
            url,
            ssh_bin,
            known_hosts: crate::util::cache_dir().join("ssh_known_hosts"),
            observer: None,
            stopped: Arc::new(AtomicBool::new(false)),
            pid: Arc::new(Mutex::new(None)),
        }
    }

    pub fn with_observer(mut self, observer: TunnelObserver) -> Self {
        self.observer = Some(observer);
        self
    }

    fn label(&self) -> &'static str {
        provider_label(&self.provider)
    }

    fn emit(&self, event: TunnelEvent) {
        if let Some(observer) = &self.observer {
            observer(event);
        }
    }

    pub fn start(self: Arc<Self>) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut first = true;
            let mut failures: u32 = 0;
            let mut next_delay: u64 = 2;
            while !self.stopped.load(Ordering::SeqCst) {
                if !first {
                    tokio::time::sleep(Duration::from_secs(next_delay)).await;
                    if self.stopped.load(Ordering::SeqCst) {
                        break;
                    }
                }
                first = false;
                match self.run_once().await {
                    FallbackOutcome::Success => {
                        failures = 0;
                        next_delay = 2;
                    }
                    FallbackOutcome::Failed => {
                        failures = failures.saturating_add(1);
                        next_delay = (30u64 << (failures.min(5) - 1)).min(600);
                    }
                }
            }
        })
    }

    fn ssh_args(&self) -> Vec<String> {
        let mut args: Vec<String> = Vec::new();
        if self.provider == "pinggy" {
            args.push("-p".to_string());
            args.push("443".to_string());
            args.push(format!("-R0:localhost:{}", self.port));
        } else {
            args.push("-n".to_string());
            args.push("-T".to_string());
            args.push("-R".to_string());
            args.push(format!("80:localhost:{}", self.port));
        }
        let known = format!("UserKnownHostsFile={}", self.known_hosts.display());
        for opt in [
            "StrictHostKeyChecking=accept-new".to_string(),
            known,
            "BatchMode=yes".to_string(),
            "ConnectTimeout=15".to_string(),
            "ServerAliveInterval=30".to_string(),
            "ServerAliveCountMax=3".to_string(),
            "ExitOnForwardFailure=yes".to_string(),
            "LogLevel=ERROR".to_string(),
        ] {
            args.push("-o".to_string());
            args.push(opt);
        }
        if self.provider == "pinggy" {
            args.push("free.pinggy.io".to_string());
            if self.tls {
                args.push("x:localServerTls".to_string());
            }
        } else {
            args.push("proxy.tunnl.gg".to_string());
            args.push("output=json".to_string());
        }
        args
    }

    async fn run_once(&self) -> FallbackOutcome {
        let label = self.label();
        if let Some(parent) = self.known_hosts.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let args = self.ssh_args();
        let mut cmd = Command::new(&self.ssh_bin);
        cmd.args(&args);
        log("TUNNEL", &format!("démarrage du relais {}…", label));
        self.emit(TunnelEvent::Starting);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(exc) => {
                log(
                    "TUNNEL",
                    &format!("lancement du relais {} impossible : {}", label, exc),
                );
                self.emit(TunnelEvent::Failed {
                    detail: exc.to_string(),
                    rate_limited: false,
                });
                return FallbackOutcome::Failed;
            }
        };
        if let Some(pid) = child.id() {
            *self.pid.lock().unwrap() = Some(pid as i32);
        }
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (line_tx, mut line_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let tx_out = line_tx.clone();
        let out_task = tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if tx_out.send(line).is_err() {
                    break;
                }
            }
        });
        let tx_err = line_tx.clone();
        let err_task = tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if tx_err.send(line).is_err() {
                    break;
                }
            }
        });
        drop(line_tx);
        let mut found: Option<String> = None;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
        let mut last_lines: Vec<String> = Vec::new();
        while !self.stopped.load(Ordering::SeqCst) {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            match tokio::time::timeout(remaining, line_rx.recv()).await {
                Ok(Some(line)) => {
                    last_lines.push(line.clone());
                    if last_lines.len() > 12 {
                        last_lines.remove(0);
                    }
                    if let Some(url) = parse_provider_url(&self.provider, &line) {
                        found = Some(url);
                        break;
                    }
                }
                Ok(None) => break,
                Err(_) => break,
            }
        }
        let _ = (out_task, err_task);
        let Some(base_url) = found else {
            let detail = last_lines
                .iter()
                .filter(|l| !l.trim().is_empty())
                .rev()
                .take(3)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .cloned()
                .collect::<Vec<_>>()
                .join(" | ");
            if !self.stopped.load(Ordering::SeqCst) {
                log(
                    "TUNNEL",
                    &format!(
                        "échec du relais {}{}",
                        label,
                        if detail.is_empty() {
                            " (délai dépassé)".to_string()
                        } else {
                            format!(" : {}", detail)
                        }
                    ),
                );
            }
            let failure_detail = if detail.is_empty() {
                "délai dépassé".to_string()
            } else {
                detail
            };
            self.emit(TunnelEvent::Failed {
                detail: failure_detail,
                rate_limited: false,
            });
            self.stop_child().await;
            let _ = child.wait().await;
            return FallbackOutcome::Failed;
        };
        match wait_for_public_dns(&base_url, &self.stopped).await {
            DnsWait::Resolved => {}
            DnsWait::Stopped => {
                self.stop_child().await;
                let _ = child.wait().await;
                *self.pid.lock().unwrap() = None;
                return FallbackOutcome::Success;
            }
            DnsWait::Unavailable => {
                if !matches!(probe_tunnel_url(&base_url).await, Some(true)) {
                    return self
                        .fail_unpublished(
                            &mut child,
                            "vérification HTTP de l'URL impossible",
                        )
                        .await;
                }
            }
            DnsWait::TimedOut => {
                let reason = format!("DNS public non publié après {} s", tunnel_dns_wait_secs());
                return self.fail_unpublished(&mut child, &reason).await;
            }
        }
        let url = public_tunnel_url(&base_url, self.auth_token.as_deref());
        *self.url.write().unwrap() = Some(url.clone());
        log("TUNNEL", &format!("lien {} : {}", label, url));
        self.emit(TunnelEvent::Active { url: url.clone() });
        copy_url_to_clipboard(&url).await;
        let check_interval = Duration::from_secs(tunnel_check_secs());
        let mut last_check = tokio::time::Instant::now();
        let mut check_failures: u32 = 0;
        let mut curl_missing_logged = false;
        while !self.stopped.load(Ordering::SeqCst) {
            match tokio::time::timeout(Duration::from_millis(500), line_rx.recv()).await {
                Ok(Some(line)) => {
                    let low = line.to_lowercase();
                    if self.provider == "tunnl" && low.contains("\"event\":\"notice\"") {
                        let trimmed: String = line.chars().take(240).collect();
                        log("TUNNEL", &format!("{}: {}", label, trimmed));
                    }
                }
                Ok(None) => {
                    if !self.stopped.load(Ordering::SeqCst) {
                        log(
                            "TUNNEL",
                            &format!("relais {} arrêté de façon inattendue", label),
                        );
                    }
                    break;
                }
                Err(_) => {
                    if let Ok(Some(status)) = child.try_wait() {
                        if !self.stopped.load(Ordering::SeqCst) {
                            log(
                                "TUNNEL",
                                &format!(
                                    "relais {} arrêté de façon inattendue (code {})",
                                    label, status
                                ),
                            );
                        }
                        break;
                    }
                }
            }
            if self.stopped.load(Ordering::SeqCst) {
                break;
            }
            if last_check.elapsed() >= check_interval {
                last_check = tokio::time::Instant::now();
                match probe_tunnel_url(&base_url).await {
                    Some(true) => {
                        if check_failures > 0 {
                            log(
                                "TUNNEL",
                                &format!("lien {} de nouveau accessible", label),
                            );
                        }
                        check_failures = 0;
                    }
                    Some(false) => {
                        check_failures += 1;
                        log(
                            "TUNNEL",
                            &format!(
                                "lien {} injoignable ({}/{})",
                                label, check_failures, TUNNEL_CHECK_FAILURES
                            ),
                        );
                        if check_failures >= TUNNEL_CHECK_FAILURES {
                            log(
                                "TUNNEL",
                                &format!(
                                    "lien {} invalide — recréation automatique du relais",
                                    label
                                ),
                            );
                            break;
                        }
                    }
                    None => {
                        if !curl_missing_logged {
                            log(
                                "TUNNEL",
                                &format!(
                                    "vérification du lien {} impossible (curl introuvable)",
                                    label
                                ),
                            );
                            curl_missing_logged = true;
                        }
                        check_failures = 0;
                    }
                }
            }
        }
        self.stop_child().await;
        let _ = child.wait().await;
        *self.pid.lock().unwrap() = None;
        if !self.stopped.load(Ordering::SeqCst) {
            *self.url.write().unwrap() = None;
            self.emit(TunnelEvent::Starting);
        }
        FallbackOutcome::Success
    }

    async fn fail_unpublished(
        &self,
        child: &mut tokio::process::Child,
        reason: &str,
    ) -> FallbackOutcome {
        self.stop_child().await;
        let _ = child.wait().await;
        *self.pid.lock().unwrap() = None;
        if self.stopped.load(Ordering::SeqCst) {
            return FallbackOutcome::Success;
        }
        let detail = reason.to_string();
        log(
            "TUNNEL",
            &format!("relais {} non publié : {}", self.label(), detail),
        );
        *self.url.write().unwrap() = None;
        self.emit(TunnelEvent::Failed {
            detail,
            rate_limited: false,
        });
        FallbackOutcome::Failed
    }

    async fn stop_child(&self) {
        let pid = self.pid.lock().unwrap().take();
        if let Some(pid) = pid {
            unsafe {
                libc::killpg(pid, libc::SIGTERM);
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            unsafe {
                libc::killpg(pid, libc::SIGKILL);
            }
        }
    }

    pub async fn stop(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        let pid = self.pid.lock().unwrap().take();
        if let Some(pid) = pid {
            unsafe {
                libc::killpg(pid, libc::SIGTERM);
            }
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            while tokio::time::Instant::now() < deadline {
                let alive = unsafe { libc::killpg(pid, 0) == 0 };
                if !alive {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            if unsafe { libc::killpg(pid, 0) == 0 } {
                unsafe {
                    libc::killpg(pid, libc::SIGKILL);
                }
            }
        }
        log(
            "TUNNEL",
            &format!("relais {} arrêté", self.label()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::TEST_ENV_LOCK;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!(
            "gshine-tunnel-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn helpers_url_cloudflare() {
        assert_eq!(
            public_tunnel_url("https://x.trycloudflare.com/", None),
            "https://x.trycloudflare.com/"
        );
        assert_eq!(
            public_tunnel_url("https://x.trycloudflare.com", None),
            "https://x.trycloudflare.com/"
        );
        assert_eq!(
            public_tunnel_url("https://x.trycloudflare.com", Some("jeton-lien")),
            "https://x.trycloudflare.com/#token=jeton-lien"
        );
        assert_eq!(
            public_tunnel_url("https://x.trycloudflare.com/", Some("a b")),
            "https://x.trycloudflare.com/#token=a%20b"
        );
        assert!(auto_tunnel_disabled(true));
    }

    #[test]
    fn helpers_dns_autoritaire() {
        let q = build_dns_a_query(0x1234, "foo.trycloudflare.com").unwrap();
        assert_eq!(&q[0..2], &[0x12, 0x34]);
        assert_eq!(&q[2..4], &[0x01, 0x00]);
        assert!(build_dns_a_query(1, "").is_none());
        // Réponse A synthétique (question foo.bar + réponse CNAME pointée + A).
        let mut r = vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0];
        r.extend_from_slice(b"\x03foo\x03bar\x00");
        r.extend_from_slice(&[0, 1, 0, 1]);
        r.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 104, 16, 1, 2]);
        assert_eq!(dns_response_has_a(&r, 0x1234), Some(true));
        assert_eq!(dns_response_has_a(&r, 0x9999), None);
        // NXDOMAIN sans réponse.
        let mut nx = vec![0x12, 0x34, 0x81, 0x83, 0, 1, 0, 0, 0, 0, 0, 0];
        nx.extend_from_slice(b"\x03foo\x03bar\x00");
        nx.extend_from_slice(&[0, 1, 0, 1]);
        assert_eq!(dns_response_has_a(&nx, 0x1234), Some(false));
        assert_eq!(dns_response_has_a(&[0; 5], 0x1234), None);
    }

    #[test]
    fn helpers_dns_doh() {
        assert_eq!(
            host_from_base_url("https://foo.trycloudflare.com/"),
            Some("foo.trycloudflare.com".to_string())
        );
        assert_eq!(
            host_from_base_url("https://foo.trycloudflare.com/#token=abc"),
            Some("foo.trycloudflare.com".to_string())
        );
        assert_eq!(host_from_base_url("pas-une-url"), None);
        assert!(dns_json_has_a(
            r#"{"Status":0,"Answer":[{"name":"x","type":1,"TTL":300,"data":"104.16.1.2"}]}"#
        ));
        assert!(!dns_json_has_a(r#"{"Status":3}"#));
        assert!(!dns_json_has_a(""));
        assert!(!dns_json_has_a(
            r#"{"Status":0,"Answer":[{"name":"x","type":16,"data":"v=spf1"}]}"#
        ));
    }

    #[test]
    fn helpers_urls_relais_secours() {
        assert_eq!(
            parse_provider_url(
                "pinggy",
                "You can access local server via following URL(s): https://fakqxzqrohxxx.a.pinggy.link"
            ),
            Some("https://fakqxzqrohxxx.a.pinggy.link".to_string())
        );
        assert_eq!(
            parse_provider_url("pinggy", "https://abc.free.pinggy.link/"),
            Some("https://abc.free.pinggy.link".to_string())
        );
        assert_eq!(
            parse_provider_url("pinggy", "https://crphl-92-107-118-12.run.pinggy-free.link"),
            Some("https://crphl-92-107-118-12.run.pinggy-free.link".to_string())
        );
        assert_eq!(
            parse_provider_url("pinggy", "https://mjtek-92-107-118-12.free.pinggy.net"),
            Some("https://mjtek-92-107-118-12.free.pinggy.net".to_string())
        );
        assert_eq!(
            parse_provider_url(
                "tunnl",
                r#"{"event":"tunnel","url":"https://brave-fox-7c41e09b.tunnl.gg","subdomain":"brave-fox-7c41e09b"}"#
            ),
            Some("https://brave-fox-7c41e09b.tunnl.gg".to_string())
        );
        assert_eq!(
            parse_provider_url("tunnl", "https://other.tunnl.gg"),
            Some("https://other.tunnl.gg".to_string())
        );
        assert_eq!(parse_provider_url("tunnl", "https://tunnl.gg"), None);
        assert_eq!(parse_provider_url("pinggy", "https://example.com"), None);
        assert_eq!(provider_label("cloudflare"), "Cloudflare");
        assert_eq!(provider_label("pinggy"), "Pinggy");
        assert_eq!(provider_label("tunnl"), "tunnl.gg");
        assert!(is_known_provider("pinggy"));
        assert!(is_known_provider("tunnl"));
        assert!(!is_known_provider("autre"));
    }

    #[test]
    fn auto_tunnel_desactivation_env() {
        let _lock = TEST_ENV_LOCK.lock().unwrap();
        let names = ["GSHINE_NO_TUNNEL", "LGPWEB_NO_TUNNEL", "GSHINE_TUNNEL"];
        let saved: Vec<_> = names.iter().map(|n| (*n, std::env::var(n).ok())).collect();
        for n in names { std::env::remove_var(n); }
        assert!(!auto_tunnel_disabled(false));
        std::env::set_var("GSHINE_NO_TUNNEL", "1");
        assert!(auto_tunnel_disabled(false));
        std::env::set_var("GSHINE_NO_TUNNEL", "");
        std::env::set_var("GSHINE_TUNNEL", "0");
        assert!(auto_tunnel_disabled(false));
        for (n, v) in saved {
            match v { Some(v) => std::env::set_var(n, v), None => std::env::remove_var(n) }
        }
    }

    #[tokio::test]
    async fn tunnel_non_publie_refuse_lien_et_classe_429() {
        let _lock = TEST_ENV_LOCK.lock().unwrap();
        let root = temp_dir("unpublished");
        let host = format!(
            "fake-unpublished-{}-{}.trycloudflare.com",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );
        let fake = root.join("cloudflared");
        fs::write(
            &fake,
            format!(
                "#!/usr/bin/bash\nprintf 'INF |  https://{}  |\\n'\nprintf 'ERR failed to request quick Tunnel: Post \"https://api.trycloudflare.com/tunnel\": status 429 Too Many Requests\\n'\nexec sleep 30\n",
                host
            ),
        )
        .unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
        let old_clip = std::env::var("GSHINE_NO_CLIPBOARD").ok();
        let old_dns = std::env::var("GSHINE_TUNNEL_DNS_WAIT_SECS").ok();
        std::env::set_var("GSHINE_NO_CLIPBOARD", "1");
        std::env::set_var("GSHINE_TUNNEL_DNS_WAIT_SECS", "1");
        let url: Arc<RwLock<Option<String>>> = Arc::new(RwLock::new(None));
        let events: Arc<Mutex<Vec<TunnelEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events_c = events.clone();
        let observer: TunnelObserver = Arc::new(move |ev| {
            events_c.lock().unwrap().push(ev);
        });
        let t = Arc::new(
            AutoTunnel::new(8123, false, None, url.clone()).with_observer(observer),
        );
        let handle = t.clone().start(Some(fake.to_string_lossy().to_string()));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        let mut failed = false;
        while tokio::time::Instant::now() < deadline {
            if events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, TunnelEvent::Failed { .. }))
            {
                failed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(failed, "tunnel non publié doit échouer au lieu d'être annoncé actif");
        let evs = events.lock().unwrap().clone();
        assert!(
            evs.iter().any(|e| matches!(
                e,
                TunnelEvent::Failed {
                    rate_limited: true,
                    ..
                }
            )),
            "statut 429 doit être classé rate_limited : {:?}",
            evs
        );
        assert!(
            !evs.iter().any(|e| matches!(e, TunnelEvent::Active { .. })),
            "aucun lien actif ne doit être annoncé : {:?}",
            evs
        );
        assert!(url.read().unwrap().is_none(), "aucune URL copiable ne doit rester");
        t.stop().await;
        handle.abort();
        match old_clip {
            Some(v) => std::env::set_var("GSHINE_NO_CLIPBOARD", v),
            None => std::env::remove_var("GSHINE_NO_CLIPBOARD"),
        }
        match old_dns {
            Some(v) => std::env::set_var("GSHINE_TUNNEL_DNS_WAIT_SECS", v),
            None => std::env::remove_var("GSHINE_TUNNEL_DNS_WAIT_SECS"),
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn cycle_de_vie_binaire_simule() {
        let _lock = TEST_ENV_LOCK.lock().unwrap();
        let root = temp_dir("life");
        let fake = root.join("cloudflared");
        fs::write(
            &fake,
            "#!/usr/bin/bash\nprintf 'INF |  https://fake-tunnel-tk38.trycloudflare.com  |\\n'\nexec sleep 30\n",
        )
        .unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
        let old = std::env::var("GSHINE_NO_CLIPBOARD").ok();
        let old_dns = std::env::var("GSHINE_TUNNEL_DNS_WAIT_SECS").ok();
        std::env::set_var("GSHINE_NO_CLIPBOARD", "1");
        std::env::set_var("GSHINE_TUNNEL_DNS_WAIT_SECS", "0");
        let url: Arc<RwLock<Option<String>>> = Arc::new(RwLock::new(None));
        let t = Arc::new(AutoTunnel::new(
            8123,
            false,
            Some("jeton-lien".to_string()),
            url.clone(),
        ));
        let handle = t.clone().start(Some(fake.to_string_lossy().to_string()));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        let mut found: Option<String> = None;
        while tokio::time::Instant::now() < deadline {
            if let Some(u) = url.read().unwrap().clone() {
                found = Some(u);
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(
            found.as_deref(),
            Some("https://fake-tunnel-tk38.trycloudflare.com/#token=jeton-lien")
        );
        let pid = *t.pid.lock().unwrap();
        assert!(pid.is_some());
        let pid = pid.unwrap();
        assert!(unsafe { libc::kill(pid, 0) } == 0);
        t.stop().await;
        handle.abort();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline && unsafe { libc::kill(pid, 0) } == 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(unsafe { libc::kill(pid, 0) } != 0, "cloudflared encore vivant");
        match old { Some(v) => std::env::set_var("GSHINE_NO_CLIPBOARD", v), None => std::env::remove_var("GSHINE_NO_CLIPBOARD") }
        match old_dns { Some(v) => std::env::set_var("GSHINE_TUNNEL_DNS_WAIT_SECS", v), None => std::env::remove_var("GSHINE_TUNNEL_DNS_WAIT_SECS") }
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn relance_nouveau_tunnel_simulee() {
        let _lock = TEST_ENV_LOCK.lock().unwrap();
        let root = temp_dir("restart");
        let counter = root.join("counter.txt");
        let pids = root.join("pids.txt");
        let fake = root.join("cloudflared");
        fs::write(
            &fake,
            format!(
                "#!/usr/bin/bash\n\
                 echo $$ >> \"{}\"\n\
                 n=$(cat \"{}\" 2>/dev/null || echo 0); n=$((n+1)); echo \"$n\" > \"{}\"\n\
                 printf 'INF |  https://fake-restart-%s.trycloudflare.com  |\\n' \"$n\"\n\
                 exec sleep 30\n",
                pids.display(),
                counter.display(),
                counter.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
        let old_clip = std::env::var("GSHINE_NO_CLIPBOARD").ok();
        let old_dns = std::env::var("GSHINE_TUNNEL_DNS_WAIT_SECS").ok();
        std::env::set_var("GSHINE_NO_CLIPBOARD", "1");
        std::env::set_var("GSHINE_TUNNEL_DNS_WAIT_SECS", "0");
        let url: Arc<RwLock<Option<String>>> = Arc::new(RwLock::new(None));
        let mgr = Arc::new(TunnelManager::new(
            8123,
            false,
            None,
            Some(fake.to_string_lossy().to_string()),
            url.clone(),
            false,
            None,
        ));
        mgr.init();
        assert_eq!(mgr.status_snapshot().state, "idle");
        assert!(url.read().unwrap().is_none(), "aucune demande au démarrage");
        mgr.request_provider("cloudflare", true).unwrap();
        let wait_url = |expected: &str| {
            let url = url.clone();
            let expected = expected.to_string();
            async move {
                let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
                while tokio::time::Instant::now() < deadline {
                    if url.read().unwrap().as_deref() == Some(expected.as_str()) {
                        return true;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                false
            }
        };
        assert!(wait_url("https://fake-restart-1.trycloudflare.com/").await);
        let first_pid: i32 = fs::read_to_string(&pids)
            .unwrap()
            .lines()
            .next()
            .and_then(|s| s.trim().parse::<i32>().ok())
            .unwrap();
        // Sans confirmation : refus, URL inchangée.
        assert!(mgr.restart_current(false).is_err());
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(
            url.read().unwrap().as_deref(),
            Some("https://fake-restart-1.trycloudflare.com/")
        );
        // Avec confirmation : nouveau processus et nouvelle URL.
        mgr.restart_current(true).unwrap();
        assert!(wait_url("https://fake-restart-2.trycloudflare.com/").await);
        assert_eq!(mgr.status_snapshot().provider, "cloudflare");
        assert_eq!(mgr.status_snapshot().state, "active");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while tokio::time::Instant::now() < deadline && unsafe { libc::kill(first_pid, 0) } == 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(unsafe { libc::kill(first_pid, 0) } != 0, "ancien cloudflared encore vivant");
        mgr.stop().await;
        match old_clip {
            Some(v) => std::env::set_var("GSHINE_NO_CLIPBOARD", v),
            None => std::env::remove_var("GSHINE_NO_CLIPBOARD"),
        }
        match old_dns {
            Some(v) => std::env::set_var("GSHINE_TUNNEL_DNS_WAIT_SECS", v),
            None => std::env::remove_var("GSHINE_TUNNEL_DNS_WAIT_SECS"),
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn autostart_persistance_fichier() {
        let root = temp_dir("autostart-file");
        assert!(!load_autostart(&root));
        save_autostart(&root, true).unwrap();
        assert_eq!(
            fs::read_to_string(autostart_path(&root)).unwrap().trim(),
            "1"
        );
        assert!(load_autostart(&root));
        save_autostart(&root, false).unwrap();
        assert!(!load_autostart(&root));
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn autostart_demarre_au_init_et_s_arrete() {
        let _lock = TEST_ENV_LOCK.lock().unwrap();
        let root = temp_dir("autostart");
        let fake = root.join("cloudflared");
        fs::write(
            &fake,
            "#!/usr/bin/bash\nprintf 'INF |  https://fake-autostart-rs.trycloudflare.com  |\\n'\nexec sleep 30\n",
        )
        .unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
        let old_clip = std::env::var("GSHINE_NO_CLIPBOARD").ok();
        let old_dns = std::env::var("GSHINE_TUNNEL_DNS_WAIT_SECS").ok();
        std::env::set_var("GSHINE_NO_CLIPBOARD", "1");
        std::env::set_var("GSHINE_TUNNEL_DNS_WAIT_SECS", "0");
        save_autostart(&root, true).unwrap();
        let url: Arc<RwLock<Option<String>>> = Arc::new(RwLock::new(None));
        let mgr = Arc::new(TunnelManager::new(
            8123,
            false,
            None,
            Some(fake.to_string_lossy().to_string()),
            url.clone(),
            false,
            Some(root.clone()),
        ));
        mgr.init();
        assert_eq!(mgr.status_json()["autostart"], true);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        let mut active = false;
        while tokio::time::Instant::now() < deadline {
            if url.read().unwrap().as_deref()
                == Some("https://fake-autostart-rs.trycloudflare.com/")
            {
                active = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(active, "le tunnel doit démarrer automatiquement à l'init");
        assert!(mgr.set_autostart(false, false).is_err());
        mgr.set_autostart(false, true).unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while tokio::time::Instant::now() < deadline
            && mgr.status_snapshot().state != "stopped"
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(mgr.status_snapshot().state, "stopped");
        assert!(url.read().unwrap().is_none());
        assert!(!load_autostart(&root));
        mgr.stop().await;
        match old_clip {
            Some(v) => std::env::set_var("GSHINE_NO_CLIPBOARD", v),
            None => std::env::remove_var("GSHINE_NO_CLIPBOARD"),
        }
        match old_dns {
            Some(v) => std::env::set_var("GSHINE_TUNNEL_DNS_WAIT_SECS", v),
            None => std::env::remove_var("GSHINE_TUNNEL_DNS_WAIT_SECS"),
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn cycle_de_vie_relais_simule() {
        let _lock = TEST_ENV_LOCK.lock().unwrap();
        let root = temp_dir("fallback");
        let fake = root.join("ssh");
        fs::write(
            &fake,
            "#!/usr/bin/bash\nprintf '{\"event\":\"tunnel\",\"url\":\"https://fake-tunnl-test.tunnl.gg\"}\\n'\nexec sleep 30\n",
        )
        .unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
        let old_clip = std::env::var("GSHINE_NO_CLIPBOARD").ok();
        let old_cache = std::env::var("XDG_CACHE_HOME").ok();
        let old_dns = std::env::var("GSHINE_TUNNEL_DNS_WAIT_SECS").ok();
        std::env::set_var("GSHINE_NO_CLIPBOARD", "1");
        std::env::set_var("XDG_CACHE_HOME", &root);
        std::env::set_var("GSHINE_TUNNEL_DNS_WAIT_SECS", "0");
        let url: Arc<RwLock<Option<String>>> = Arc::new(RwLock::new(None));
        let t = Arc::new(FallbackTunnel::new(
            "tunnl",
            8123,
            false,
            Some("jeton-lien".to_string()),
            url.clone(),
            fake.to_string_lossy().to_string(),
        ));
        let handle = t.clone().start();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        let mut found: Option<String> = None;
        while tokio::time::Instant::now() < deadline {
            if let Some(u) = url.read().unwrap().clone() {
                found = Some(u);
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(
            found.as_deref(),
            Some("https://fake-tunnl-test.tunnl.gg/#token=jeton-lien")
        );
        let pid = *t.pid.lock().unwrap();
        assert!(pid.is_some());
        let pid = pid.unwrap();
        assert!(unsafe { libc::kill(pid, 0) } == 0);
        t.stop().await;
        handle.abort();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline && unsafe { libc::kill(pid, 0) } == 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(unsafe { libc::kill(pid, 0) } != 0, "ssh encore vivant");
        match old_clip { Some(v) => std::env::set_var("GSHINE_NO_CLIPBOARD", v), None => std::env::remove_var("GSHINE_NO_CLIPBOARD") }
        match old_cache { Some(v) => std::env::set_var("XDG_CACHE_HOME", v), None => std::env::remove_var("XDG_CACHE_HOME") }
        match old_dns { Some(v) => std::env::set_var("GSHINE_TUNNEL_DNS_WAIT_SECS", v), None => std::env::remove_var("GSHINE_TUNNEL_DNS_WAIT_SECS") }
        let _ = fs::remove_dir_all(&root);
    }
}
