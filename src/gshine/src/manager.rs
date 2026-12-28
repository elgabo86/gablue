use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::gamelist;
use crate::input::XTestInput;
use crate::media::{CaptureSource, LiveSource};
use crate::settings::{
    Settings,
};
use crate::util::{
    cap_output_size, log, parse_size,
};

pub struct ManagerInner {
    pub proc: Option<tokio::process::Child>,
    pub pid: Option<i32>,
    pub source: Option<Arc<CaptureSource>>,
    pub pulse_module: Option<String>,
    pub sink_name: Option<String>,
    pub kind: Option<String>,
    pub info: Option<Value>,
    pub run_dir: Option<PathBuf>,
    pub gs_log: Option<PathBuf>,
    pub display: Option<String>,
    pub input: Option<XTestInput>,
    pub sockets_before: HashSet<String>,
    pub audio_abort: Option<tokio::task::AbortHandle>,
    pub repaint_pump: Option<crate::input::RepaintPump>,
    pub started_at: Option<f64>,
    pub settings: Option<Settings>,
    pub pending_settings: Option<Settings>,
    pub active_cmd: Option<Vec<String>>,
    pub active_path: Option<PathBuf>,
    pub active_info: Option<Value>,
    pub default_settings: Settings,
    pub settings_persisted: bool,
    pub last_exit_code: Option<i32>,
}

pub struct Manager {
    pub inner: Mutex<ManagerInner>,
    op: tokio::sync::Mutex<()>,
    pub launching: Arc<AtomicBool>,
    pub live: Arc<LiveSource>,
    cache_dir: PathBuf,
    timeout: f64,
    no_audio: bool,
    settings_file: PathBuf,
    counter: AtomicU64,
}

fn now_epoch() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub fn game_command_for_path(path: &Path) -> Result<Vec<String>, String> {
    let suffix = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if suffix == "lgp" {
        return Ok(vec!["lgplaunch".to_string(), path.to_string_lossy().to_string()]);
    }
    if suffix == "wgp" {
        return Ok(vec!["gwine".to_string(), path.to_string_lossy().to_string()]);
    }
    Err(format!("paquet .lgp/.wgp attendu: {}", path.display()))
}

const GWINE_NO_DS2XBOX_GUARD: &str =
    "    if [ \"${GSHINE_NO_DS2XBOX:-}\" = \"1\" ]; then return 0; fi\n";

/// Neutralise le marqueur `.xbox` d'un paquet WGP : Gshine expose déjà ses
/// propres manettes virtuelles (tactile et Gamepad API), et le miroir
/// ds2xbox de gwine ajoute une manette physique non réordonnable que le jeu
/// privilégie (ex. Marsupilami 2).
pub fn gwine_script_sans_ds2xbox(src: &str) -> Option<String> {
    let needle = "read_wgp_xbox_config() {\n";
    let pos = src.find(needle)?;
    let insert_at = pos + needle.len();
    if src[insert_at..].starts_with(GWINE_NO_DS2XBOX_GUARD) {
        return Some(src.to_string());
    }
    let mut out = String::with_capacity(src.len() + GWINE_NO_DS2XBOX_GUARD.len());
    out.push_str(&src[..insert_at]);
    out.push_str(GWINE_NO_DS2XBOX_GUARD);
    out.push_str(&src[insert_at..]);
    Some(out)
}

fn prepare_gwine_sans_ds2xbox() -> Option<String> {
    let src_path = ["/usr/bin/gwine", "/usr/local/bin/gwine"]
        .into_iter()
        .find(|p| Path::new(p).is_file())?;
    let src = fs::read_to_string(src_path).ok()?;
    let patched = gwine_script_sans_ds2xbox(&src)?;
    let dir = crate::util::cache_dir().join("gwine-sans-ds2xbox");
    fs::create_dir_all(&dir).ok()?;
    let path = dir.join("gwine");
    let same = fs::read_to_string(&path)
        .ok()
        .map(|cur| cur == patched)
        .unwrap_or(false);
    if !same {
        use std::os::unix::fs::PermissionsExt;
        let tmp = dir.join(format!(".gwine-{}.tmp", std::process::id()));
        fs::write(&tmp, patched.as_bytes()).ok()?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)).ok()?;
        fs::rename(&tmp, &path).ok()?;
    }
    Some(path.to_string_lossy().to_string())
}

/// Fréquence de rafraîchissement virtuelle visée pour le compositeur gamescope.
/// Les images ne sont capturées sur PipeWire qu'aux vblanks de sortie : un
/// rafraîchissement élevé réduit la phase d'attente d'une image entre deux
/// vblanks (jusqu'à ~15 ms à 480 Hz contre ~30 ms à 60 Hz). Le limiteur
/// `--framerate-limit` maintient la cadence de jeu demandée (diviseur entier
/// du rafraîchissement) sans augmenter le débit du flux.
pub const GAMESCOPE_VBLANK_TARGET_HZ: u32 = 480;

/// Rafraîchissement de sortie gamescope, multiple exact de la cadence de jeu
/// demandée pour que `--framerate-limit` tombe juste (ex. 60 → 480, 30 → 480,
/// 144 → 432) et ne dépasse pas la cible de vblank.
pub fn gamescope_refresh_for_fps(fps: u32) -> u32 {
    let fps = fps.max(1);
    let multiplier = (GAMESCOPE_VBLANK_TARGET_HZ / fps).max(1);
    fps * multiplier
}

/// `$XDG_CONFIG_HOME/MangoHud/MangoHud.conf` (ou `$HOME/.config/...`) s'il
/// existe : MangoHud 0.8.4 ne revient pas sur `$HOME/.config` dès que
/// `XDG_CONFIG_HOME` est posé, et un script de jeu peut le rediriger lui-même.
fn mangohud_configfile_path(xdg_config_home: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    let base = xdg_config_home
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            home.filter(|v| !v.trim().is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    let path = base.join("MangoHud").join("MangoHud.conf");
    if path.is_file() {
        Some(path)
    } else {
        None
    }
}

pub fn build_gamescope_command(
    width: u32,
    height: u32,
    fps: u32,
    cmd: &[String],
    _mangohud: bool,
    max_size: Option<&str>,
) -> Vec<String> {
    let (out_w, out_h) = cap_output_size(width, height, max_size);
    let refresh = gamescope_refresh_for_fps(fps);
    let mut full = vec![
        "gamescope".to_string(),
        "--backend".to_string(),
        "headless".to_string(),
        "-W".to_string(),
        out_w.to_string(),
        "-H".to_string(),
        out_h.to_string(),
        "-w".to_string(),
        width.to_string(),
        "-h".to_string(),
        height.to_string(),
        "-r".to_string(),
        refresh.to_string(),
        "-o".to_string(),
        refresh.to_string(),
        "--framerate-limit".to_string(),
        fps.to_string(),
    ];
    // MangoHud est injecté une seule fois par la couche du jeu via
    // MANGOHUD=1 : ne pas ajouter `--mangoapp` à gamescope, sinon gwine/Wine
    // en ajoute un second et l'overlay apparaît en double.
    full.push("--".to_string());
    full.extend(cmd.iter().cloned());
    full
}

// --- processus / arbre de run ---

fn proc_children() -> HashMap<i32, Vec<i32>> {
    let mut children: HashMap<i32, Vec<i32>> = HashMap::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return children;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(pid) = name.parse::<i32>() else { continue };
        let Ok(data) = fs::read_to_string(format!("/proc/{}/stat", pid)) else {
            continue;
        };
        let Some(pos) = data.rfind(')') else { continue };
        let rest: Vec<&str> = data[pos + 2..].split_whitespace().collect();
        if rest.len() > 1 {
            if let Ok(ppid) = rest[1].parse::<i32>() {
                children.entry(ppid).or_default().push(pid);
            }
        }
    }
    children
}

pub fn descendants(root_pid: i32) -> Vec<i32> {
    let children = proc_children();
    let mut out = Vec::new();
    let mut stack = vec![root_pid];
    while let Some(pid) = stack.pop() {
        if let Some(kids) = children.get(&pid) {
            for &child in kids {
                out.push(child);
                stack.push(child);
            }
        }
    }
    out
}

fn pid_alive(pid: i32) -> bool {
    unsafe {
        if libc::kill(pid, 0) != 0 {
            return false;
        }
    }
    match fs::read_to_string(format!("/proc/{}/stat", pid)) {
        Ok(stat) => {
            if let Some(pos) = stat.rfind(')') {
                let rest: Vec<&str> = stat[pos + 2..].split_whitespace().collect();
                return rest.first().map(|s| *s != "Z").unwrap_or(false);
            }
            true
        }
        Err(_) => false,
    }
}

fn cmdline_pid(pid: i32) -> String {
    fs::read(format!("/proc/{}/cmdline", pid))
        .map(|b| {
            String::from_utf8_lossy(&b)
                .replace('\0', " ")
                .trim()
                .to_string()
        })
        .unwrap_or_default()
}

fn pid_ppid(pid: i32) -> Option<i32> {
    let data = fs::read_to_string(format!("/proc/{}/stat", pid)).ok()?;
    let pos = data.rfind(')')?;
    let rest: Vec<&str> = data[pos + 2..].split_whitespace().collect();
    rest.get(1)?.parse::<i32>().ok()
}

fn argv0_is(pid: i32, name: &str) -> bool {
    let cmd = cmdline_pid(pid);
    let first = cmd.split_whitespace().next().unwrap_or("");
    Path::new(first)
        .file_name()
        .map(|f| f.to_string_lossy() == name)
        .unwrap_or(false)
}

fn winedbg_orphans() -> Vec<i32> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Ok(pid) = name.parse::<i32>() else { continue };
            if pid_alive(pid) && pid_ppid(pid) == Some(1) && argv0_is(pid, "winedbg") {
                out.push(pid);
            }
        }
    }
    out.sort();
    out
}

pub trait ProcOps {
    fn descendants(&self, pid: i32) -> Vec<i32>;
    fn cmdline(&self, pid: i32) -> String;
    fn pid_alive(&self, pid: i32) -> bool;
    fn kill(&self, pid: i32, sig: i32) -> bool;
    fn getpgid(&self, pid: i32) -> Option<i32>;
    fn killpg(&self, pgid: i32, sig: i32);
    fn kill_winedbg(&self) -> Vec<i32>;
}

pub struct RealProcOps;

impl ProcOps for RealProcOps {
    fn descendants(&self, pid: i32) -> Vec<i32> {
        descendants(pid)
    }
    fn cmdline(&self, pid: i32) -> String {
        cmdline_pid(pid)
    }
    fn pid_alive(&self, pid: i32) -> bool {
        pid_alive(pid)
    }
    fn kill(&self, pid: i32, sig: i32) -> bool {
        unsafe { libc::kill(pid, sig) == 0 }
    }
    fn getpgid(&self, pid: i32) -> Option<i32> {
        let g = unsafe { libc::getpgid(pid) };
        if g < 0 { None } else { Some(g) }
    }
    fn killpg(&self, pgid: i32, sig: i32) {
        unsafe {
            libc::killpg(pgid, sig);
        }
    }
    fn kill_winedbg(&self) -> Vec<i32> {
        let mut out = Vec::new();
        for pid in winedbg_orphans() {
            if unsafe { libc::kill(pid, libc::SIGKILL) == 0 } {
                log("GAME", &format!("winedbg orphelin {} tué", pid));
                out.push(pid);
            }
        }
        out
    }
}

fn kill_tree_ops(ops: &dyn ProcOps, root_pid: i32, wait_s: f64, immediate: bool) {
    let mut desc = ops.descendants(root_pid);
    desc.reverse();
    let mut ordered = desc;
    ordered.push(root_pid);
    let pgid = ops.getpgid(root_pid);
    let unique: HashSet<i32> = ordered.iter().copied().collect();
    let mut sorted: Vec<i32> = unique.into_iter().collect();
    sorted.sort();
    if immediate {
        log(
            "GAME",
            &format!("SIGKILL immédiat de l'arbre (pids {:?})", sorted),
        );
        for &pid in &ordered {
            if ops.pid_alive(pid) {
                ops.kill(pid, libc::SIGKILL);
            }
        }
        if let Some(g) = pgid {
            ops.killpg(g, libc::SIGKILL);
        }
        ops.killpg(root_pid, libc::SIGKILL);
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline && ordered.iter().any(|&p| ops.pid_alive(p)) {
            std::thread::sleep(Duration::from_millis(50));
        }
    } else {
        log(
            "GAME",
            &format!("arrêt du groupe gamescope (pids {:?})", sorted),
        );
        for &pid in &ordered {
            if ops.pid_alive(pid) {
                ops.kill(pid, libc::SIGTERM);
            }
        }
        if let Some(g) = pgid {
            ops.killpg(g, libc::SIGTERM);
        }
        let deadline = Instant::now() + Duration::from_secs_f64(wait_s);
        while Instant::now() < deadline && ordered.iter().any(|&p| ops.pid_alive(p)) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let remaining: Vec<i32> = ordered
            .iter()
            .copied()
            .filter(|&p| ops.pid_alive(p))
            .collect();
        if !remaining.is_empty() {
            for &pid in &remaining {
                if ops.pid_alive(pid) {
                    ops.kill(pid, libc::SIGKILL);
                }
            }
            if let Some(g) = pgid {
                ops.killpg(g, libc::SIGKILL);
            }
        }
    }
    let alive: Vec<i32> = ordered.iter().copied().filter(|&p| ops.pid_alive(p)).collect();
    if alive.is_empty() {
        log("GAME", "processus gamescope/jeu arrêtés, aucun PID restant");
    } else {
        log("GAME", &format!("ATTENTION: pids encore vivants {:?}", alive));
    }
}

pub fn stop_game_run_with(
    root: i32,
    kind: Option<&str>,
    launcher_wait: f64,
    tree_wait: f64,
    ops: &dyn ProcOps,
) {
    match kind {
        Some("wgp") => kill_tree_ops(ops, root, tree_wait, true),
        Some("lgp") => {
            let find_launcher = |name: &str| -> Option<i32> {
                for pid in ops.descendants(root) {
                    if ops.pid_alive(pid) && ops.cmdline(pid).split_whitespace().any(|w| w == name || w.ends_with(&format!("/{}", name))) {
                        return Some(pid);
                    }
                }
                let first = ops.cmdline(root);
                let first = first.split_whitespace().next().unwrap_or("");
                if Path::new(first).file_name().map(|f| f.to_string_lossy() == name).unwrap_or(false) {
                    return Some(root);
                }
                None
            };
            if let Some(launcher) = find_launcher("lgplaunch") {
                let mut kids = ops.descendants(launcher);
                kids.reverse();
                let mut killed = 0;
                for pid in kids {
                    if !ops.pid_alive(pid) {
                        continue;
                    }
                    if ops.cmdline(pid).contains("squashfuse") {
                        continue;
                    }
                    if ops.kill(pid, libc::SIGKILL) {
                        killed += 1;
                    }
                }
                log(
                    "GAME",
                    &format!(
                        "arrêt .lgp : {} descendant(s) SIGKILL (squashfuse épargné), attente de lgplaunch",
                        killed
                    ),
                );
                let deadline = Instant::now() + Duration::from_secs_f64(launcher_wait);
                while Instant::now() < deadline && ops.pid_alive(launcher) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                if ops.pid_alive(launcher) {
                    log(
                        "GAME",
                        &format!("lgplaunch pid {} ne sort pas → repli SIGKILL de l'arbre", launcher),
                    );
                }
                kill_tree_ops(ops, root, tree_wait, false);
            } else {
                kill_tree_ops(ops, root, tree_wait, false);
            }
        }
        _ => kill_tree_ops(ops, root, tree_wait, false),
    }
    let _ = ops.kill_winedbg();
}

pub fn stop_game_run(root: i32, kind: Option<&str>, launcher_wait: f64, tree_wait: f64) {
    stop_game_run_with(root, kind, launcher_wait, tree_wait, &RealProcOps);
}

fn runtime_dir() -> PathBuf {
    std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })))
}

fn gc_sockets() -> HashSet<String> {
    let d = runtime_dir();
    let mut out = HashSet::new();
    if let Ok(entries) = fs::read_dir(&d) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("gamescope") {
                out.insert(name);
            }
        }
    }
    out
}

fn cleanup_gamescope_sockets(before: &HashSet<String>, display: Option<&str>) -> Vec<String> {
    let mut removed = Vec::new();
    let d = runtime_dir();
    if let Ok(entries) = fs::read_dir(&d) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if before.contains(&name) {
                continue;
            }
            if name.starts_with("gamescope-0")
                || name.starts_with("gamescope-1")
                || name.starts_with("gamescope-2")
                || name.starts_with("gamescope-3")
                || name.starts_with("gamescope-limiter-")
            {
                if fs::remove_file(e.path()).is_ok() {
                    removed.push(name);
                }
            }
        }
    }
    if let Some(dpy) = display {
        if let Some(num) = dpy.strip_prefix(':') {
            if num.chars().all(|c| c.is_ascii_digit()) {
                let xfile = PathBuf::from("/tmp/.X11-unix").join(format!("X{}", num));
                if xfile.exists() {
                    let out = Command::new("ss").arg("-xl").output();
                    let txt = out
                        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                        .unwrap_or_default();
                    let needle = format!("@/tmp/.X11-unix/X{}", num);
                    if !txt.contains(&needle) {
                        if fs::remove_file(&xfile).is_ok() {
                            removed.push(format!("X{}", num));
                        }
                    }
                }
            }
        }
    }
    removed
}

// --- audio sink & routage ---

pub fn create_null_sink(name: &str) -> Result<String, String> {
    let out = Command::new("pactl")
        .args([
            "load-module",
            "module-null-sink",
            &format!("sink_name={}", name),
            "media.class=Audio/Sink",
        ])
        .output()
        .map_err(|e| format!("pactl load-module module-null-sink a échoué: {}", e))?;
    let module = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || module.is_empty() || !module.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!(
            "pactl load-module module-null-sink a échoué: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let _ = Command::new("pactl").args(["set-sink-mute", name, "0"]).output();
    let _ = Command::new("pactl").args(["set-sink-volume", name, "100%"]).output();
    let mon = format!("{}.monitor", name);
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Ok(o) = Command::new("pactl").args(["list", "short", "sources"]).output() {
            let txt = String::from_utf8_lossy(&o.stdout);
            if txt.lines().any(|l| l.contains(&mon)) {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(module)
}

pub fn unload_module(module: Option<&str>) {
    if let Some(m) = module {
        let _ = Command::new("pactl").args(["unload-module", m]).output();
    }
}

/// Correspondance par argument exact (ou basename d'argument) — jamais par
/// sous-chaîne : sinon un `bash -c '... jellyfin-desktop ...'` (outil, script,
/// éditeur) serait tué parce que son argv contient le nom de l'appli.
fn cmdline_matches_app(path: &str, cmdline: &str) -> bool {
    let patterns = gamelist::app_process_patterns(path);
    if patterns.is_empty() {
        return false;
    }
    cmdline
        .split('\0')
        .filter(|arg| !arg.is_empty())
        .any(|arg| {
            let base = arg.rsplit('/').next().unwrap_or(arg);
            patterns.iter().any(|pat| {
                let pbase = pat.rsplit('/').next().unwrap_or(pat);
                arg == *pat || base == pbase
            })
        })
}

/// Vrai pour le processus principal de l'appli (pas ses wrappers flatpak/
/// bwrap/bash, ni les sous-processus Chromium/QtWebEngine `--type=...`).
/// On l'arrête seul d'abord pour un arrêt propre : SIGTERM simultané aux
/// enfants QtWebEngine déclenchait un SIGTRAP (rapport de crash KDE).
fn app_is_main_process(path: &str, cmdline: &str) -> bool {
    let args: Vec<&str> = cmdline.split('\0').filter(|a| !a.is_empty()).collect();
    let Some(argv0) = args.first() else {
        return false;
    };
    let base0 = argv0.rsplit('/').next().unwrap_or(argv0);
    if base0.starts_with("gamescope")
        || matches!(base0, "bwrap" | "flatpak" | "bash" | "sh")
    {
        return false;
    }
    if args.iter().any(|a| a.starts_with("--type=")) {
        return false;
    }
    // Le lanceur tvqt est un script Python (/usr/bin/python3 /usr/bin/tvqt) :
    // l'argument script porte le motif.
    let patterns = gamelist::app_process_patterns(path);
    let script_is_app = args.iter().skip(1).any(|a| {
        let base = a.rsplit('/').next().unwrap_or(a);
        patterns.iter().any(|pat| {
            let pbase = pat.rsplit('/').next().unwrap_or(pat);
            *a == *pat || base == pbase
        })
    });
    script_is_app || base0 == "jellyfin-desktop" || base0 == "vacuumtube"
}

fn signal_pids(pids: &[i32], sig: i32, wait: Duration) {
    for &pid in pids {
        if pid_alive_non_zombie(pid) {
            unsafe {
                libc::kill(pid, sig);
            }
        }
    }
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline && pids.iter().any(|&pid| pid_alive_non_zombie(pid)) {
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn pid_alive_non_zombie(pid: i32) -> bool {
    let Ok(stat) = fs::read_to_string(format!("/proc/{}/stat", pid)) else {
        return false;
    };
    let state = stat
        .rsplit_once(')')
        .and_then(|(_, rest)| rest.trim_start().chars().next());
    !matches!(state, None | Some('Z') | Some('X'))
}

fn is_gamescope_cmdline(cmdline: &str) -> bool {
    cmdline
        .split('\0')
        .next()
        .map(|prog| {
            let base = prog.rsplit('/').next().unwrap_or(prog);
            base.starts_with("gamescope")
        })
        .unwrap_or(false)
}

/// Tue les instances d'une appli déjà lancées hors Gshine (ou les restes
/// orphelins d'un gamescope précédent) avant de l'ouvrir dans gamescope.
/// Avec `skip_gamescope`, ne tue que l'appli (arrêt propre avant de couper
/// gamescope/Xwayland : sinon Qt/Jellyfin reçoit une erreur X et plante
/// avec un rapport de crash). SIGTERM d'abord, puis SIGKILL après 1,5 s si
/// des processus résistent.
fn kill_existing_app_instances(path: &str, skip_gamescope: bool) -> Vec<i32> {
    if gamelist::app_process_patterns(path).is_empty() {
        return Vec::new();
    }
    let me = std::process::id() as i32;
    let mut all_pids = Vec::new();
    let mut main_pids = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
                continue;
            };
            if pid == me {
                continue;
            }
            let Ok(raw) = fs::read(format!("/proc/{}/cmdline", pid)) else {
                continue;
            };
            if raw.is_empty() {
                continue;
            }
            let cmdline = String::from_utf8_lossy(&raw).into_owned();
            if skip_gamescope && is_gamescope_cmdline(&cmdline) {
                continue;
            }
            if cmdline_matches_app(path, &cmdline) && pid_alive_non_zombie(pid) {
                all_pids.push(pid);
                if app_is_main_process(path, &cmdline) {
                    main_pids.push(pid);
                }
            }
        }
    }
    if all_pids.is_empty() {
        return all_pids;
    }
    // 1) Arrêt propre du processus principal (et lui seul d'abord) :
    //    SIGTERM puis SIGKILL après 1,5 s s'il résiste.
    let first = if main_pids.is_empty() {
        all_pids.clone()
    } else {
        main_pids.clone()
    };
    signal_pids(&first, libc::SIGTERM, Duration::from_millis(1500));
    let left: Vec<i32> = first
        .iter()
        .copied()
        .filter(|&pid| pid_alive_non_zombie(pid))
        .collect();
    if !left.is_empty() {
        signal_pids(&left, libc::SIGKILL, Duration::from_millis(400));
    }
    // 2) Au lancement (ou pour un orphelin), nettoie ensuite wrappers/gamescope
    //    restants ; à l'arrêt, stop_game_run() s'occupe du gamescope après le
    //    processus principal (ses enfants sont déjà partis avec lui).
    if !skip_gamescope {
        let rest: Vec<i32> = all_pids
            .iter()
            .copied()
            .filter(|pid| !first.contains(pid) && pid_alive_non_zombie(*pid))
            .collect();
        if !rest.is_empty() {
            signal_pids(&rest, libc::SIGTERM, Duration::from_millis(800));
            let left: Vec<i32> = rest
                .into_iter()
                .filter(|&pid| pid_alive_non_zombie(pid))
                .collect();
            if !left.is_empty() {
                signal_pids(&left, libc::SIGKILL, Duration::from_millis(400));
            }
        }
    }
    let killed: Vec<i32> = all_pids
        .iter()
        .copied()
        .filter(|&pid| !pid_alive_non_zombie(pid))
        .collect();
    let mut logged = killed;
    logged.sort_unstable();
    log(
        "APP",
        &format!(
            "{} {} : {:?}",
            if skip_gamescope {
                "processus arrêtés avant gamescope pour"
            } else {
                "instances existantes tuées avant lancement de"
            },
            path,
            logged
        ),
    );
    logged
}

fn parse_game_audio_streams(
    dump: &[Value],
    pids: &HashSet<i32>,
    sink_name: &str,
) -> (Option<String>, Vec<(String, String, bool)>) {
    let mut clients: HashMap<i64, String> = HashMap::new();
    let mut sink_node_id: Option<i64> = None;
    let mut sink_serial: Option<String> = None;
    for obj in dump {
        let typ = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let props = obj
            .get("info")
            .and_then(|i| i.get("props"))
            .unwrap_or(&Value::Null);
        if typ == "PipeWire:Interface:Client" {
            // `pipewire.sec.pid` est le PID du peer vu par PipeWire côté hôte
            // (SO_PEERCRED) : fiable pour les flatpaks, dont
            // `application.process.id` est évalué dans le namespace PID du
            // sandbox et ne correspond à aucun descendant de gamescope.
            fn pid_prop(v: &Value) -> Option<i32> {
                v.as_str()
                    .and_then(|s| s.parse::<i32>().ok())
                    .or_else(|| v.as_i64().map(|n| n as i32))
            }
            let pid = props
                .get("pipewire.sec.pid")
                .and_then(pid_prop)
                .or_else(|| props.get("application.process.id").and_then(pid_prop));
            if let Some(pid) = pid {
                if pids.contains(&pid) {
                    let id = obj.get("id").and_then(|v| v.as_i64()).unwrap_or(-1);
                    let app = props
                        .get("application.name")
                        .and_then(|v| v.as_str())
                        .or_else(|| props.get("node.name").and_then(|v| v.as_str()))
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| format!("pid {}", pid));
                    clients.insert(id, app);
                }
            }
        } else if typ == "PipeWire:Interface:Node" {
            if props.get("media.class").and_then(|v| v.as_str()) == Some("Audio/Sink")
                && props.get("node.name").and_then(|v| v.as_str()) == Some(sink_name)
            {
                sink_node_id = obj.get("id").and_then(|v| v.as_i64());
                sink_serial = props
                    .get("object.serial")
                    .and_then(|v| v.as_str().map(|s| s.to_string()).or_else(|| v.as_i64().map(|n| n.to_string())));
            }
        }
    }
    let mut streams: Vec<(i64, String, String)> = Vec::new();
    for obj in dump {
        if obj.get("type").and_then(|v| v.as_str()) != Some("PipeWire:Interface:Node") {
            continue;
        }
        let props = obj
            .get("info")
            .and_then(|i| i.get("props"))
            .unwrap_or(&Value::Null);
        if props.get("media.class").and_then(|v| v.as_str()) != Some("Stream/Output/Audio") {
            continue;
        }
        let cid = props
            .get("client.id")
            .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
        let Some(cid) = cid else { continue };
        let Some(app) = clients.get(&cid) else { continue };
        let serial = props
            .get("object.serial")
            .and_then(|v| v.as_str().map(|s| s.to_string()).or_else(|| v.as_i64().map(|n| n.to_string())));
        let Some(serial) = serial else { continue };
        let node_id = obj.get("id").and_then(|v| v.as_i64()).unwrap_or(-1);
        streams.push((node_id, serial, app.clone()));
    }
    let mut linked: HashSet<i64> = HashSet::new();
    if let Some(sink_id) = sink_node_id {
        for obj in dump {
            if obj.get("type").and_then(|v| v.as_str()) != Some("PipeWire:Interface:Link") {
                continue;
            }
            let info = obj.get("info").unwrap_or(&Value::Null);
            if info.get("input-node-id").and_then(|v| v.as_i64()) == Some(sink_id) {
                if let Some(out) = info.get("output-node-id").and_then(|v| v.as_i64()) {
                    linked.insert(out);
                }
            }
        }
    }
    let out = streams
        .into_iter()
        .map(|(node_id, serial, app)| (serial, app, linked.contains(&node_id)))
        .collect();
    (sink_serial, out)
}

pub fn route_game_audio_from_dump(
    dump: &[Value],
    pids: &HashSet<i32>,
    sink_name: &str,
    seen: &mut HashSet<String>,
    mut mover: impl FnMut(&str, &str) -> bool,
) -> Vec<String> {
    let (sink_serial, streams) = parse_game_audio_streams(dump, pids, sink_name);
    let Some(sink_serial) = sink_serial else {
        return Vec::new();
    };
    let mut moved = Vec::new();
    for (serial, app, linked) in streams {
        if linked {
            continue;
        }
        if mover(&serial, &sink_serial) && !seen.contains(&serial) {
            seen.insert(serial.clone());
            moved.push(format!("{} (flux {})", app, serial));
        }
    }
    moved
}

/// Démute une seule fois chaque flux audio d'appli identifié par son
/// affichage X (`window.x11.display`) : pour les flatpaks (VacuumTube,
/// Jellyfin), le PID PipeWire est le PID sandbox et ne matche aucun
/// descendant de gamescope. Le flux VacuumTube démarre muet si son état
/// persistant l'est ; on le réactive au lancement sans annuler un mute
/// volontaire ensuite (flux mémorisé dès sa première observation).
fn unmute_app_streams_from_dump(
    dump: &[Value],
    display: &str,
    seen: &mut HashSet<String>,
    mut unmuter: impl FnMut(&str) -> bool,
) -> Vec<String> {
    let mut out = Vec::new();
    for obj in dump {
        if obj.get("type").and_then(|v| v.as_str()) != Some("PipeWire:Interface:Node") {
            continue;
        }
        let info = obj.get("info").unwrap_or(&Value::Null);
        let props = info.get("props").unwrap_or(&Value::Null);
        if props.get("media.class").and_then(|v| v.as_str()) != Some("Stream/Output/Audio") {
            continue;
        }
        if props.get("window.x11.display").and_then(|v| v.as_str()) != Some(display) {
            continue;
        }
        let node_id = obj.get("id").and_then(|v| v.as_i64()).unwrap_or(-1);
        if node_id < 0 {
            continue;
        }
        let key = props
            .get("object.serial")
            .and_then(|v| {
                v.as_str()
                    .map(|s| s.to_string())
                    .or_else(|| v.as_i64().map(|n| n.to_string()))
            })
            .unwrap_or_else(|| node_id.to_string());
        if seen.contains(&key) {
            continue;
        }
        seen.insert(key.clone());
        let mute = info
            .get("params")
            .and_then(|p| p.get("Props"))
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|p| p.get("mute"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if !mute {
            continue;
        }
        let id = node_id.to_string();
        if unmuter(&id) {
            let app = props
                .get("application.name")
                .and_then(|v| v.as_str())
                .unwrap_or("appli");
            log(
                "AUDIO",
                &format!("flux muet de {} démute (nœud {})", app, node_id),
            );
            out.push(format!("{} (flux {})", app, key));
        }
    }
    out
}

/// Redirige les flux du jeu vers le sink nul et, pour une appli
/// (`app_display` fourni), démute ses flux muets au lancement.
pub fn route_game_audio(
    root_pid: i32,
    sink_name: &str,
    seen: &mut HashSet<String>,
    app_display: Option<&str>,
    unmuted_seen: &mut HashSet<String>,
) -> Vec<String> {
    if sink_name.is_empty() {
        return Vec::new();
    }
    let out = match Command::new("pw-dump").output() {
        Ok(o) if o.status.success() => o.stdout,
        _ => return Vec::new(),
    };
    let dump: Vec<Value> = match serde_json::from_slice(&out) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    if let Some(display) = app_display {
        unmute_app_streams_from_dump(&dump, display, unmuted_seen, |id| {
            Command::new("wpctl")
                .args(["set-mute", id, "0"])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        });
    }
    let mut pids: HashSet<i32> = HashSet::new();
    pids.insert(root_pid);
    for pid in descendants(root_pid) {
        pids.insert(pid);
    }
    route_game_audio_from_dump(&dump, &pids, sink_name, seen, |serial, sink| {
        Command::new("pactl")
            .args(["move-sink-input", serial, sink])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    })
}

impl Manager {
    pub fn new(
        cache_dir: PathBuf,
        live: Arc<LiveSource>,
        timeout: f64,
        no_audio: bool,
        default_settings: Settings,
    ) -> Arc<Self> {
        let settings_file = cache_dir.join("client-settings.json");
        let mut inner = ManagerInner {
            proc: None,
            pid: None,
            source: None,
            pulse_module: None,
            sink_name: None,
            kind: None,
            info: None,
            run_dir: None,
            gs_log: None,
            display: None,
            input: None,
            sockets_before: HashSet::new(),
            audio_abort: None,
            repaint_pump: None,
            started_at: None,
            settings: None,
            pending_settings: None,
            active_cmd: None,
            active_path: None,
            active_info: None,
            default_settings,
            settings_persisted: false,
            last_exit_code: None,
        };
        if let Some(saved) = Settings::load_file(&settings_file, &inner.default_settings) {
            inner.default_settings = saved;
            inner.settings_persisted = true;
            let s = &inner.default_settings;
            log(
                "GAME",
                &format!(
                    "réglages restaurés du cache serveur : {} fps · {} · qualité {} · MangoHud {}",
                    s.fps,
                    s.size,
                    s.quality,
                    if s.mangohud { "on" } else { "off" }
                ),
            );
        }
        Arc::new(Self {
            inner: Mutex::new(inner),
            op: tokio::sync::Mutex::new(()),
            launching: Arc::new(AtomicBool::new(false)),
            live,
            cache_dir,
            timeout,
            no_audio,
            settings_file,
            counter: AtomicU64::new(0),
        })
    }

    pub fn active_settings(&self) -> Settings {
        let inner = self.inner.lock().unwrap();
        inner
            .settings
            .clone()
            .unwrap_or_else(|| inner.default_settings.clone())
    }

    pub fn desired_settings(&self) -> Settings {
        let inner = self.inner.lock().unwrap();
        inner
            .pending_settings
            .clone()
            .unwrap_or_else(|| inner.settings.clone().unwrap_or_else(|| inner.default_settings.clone()))
    }

    pub fn current_settings(&self) -> Settings {
        self.desired_settings()
    }

    pub fn running(&self) -> bool {
        let inner = self.inner.lock().unwrap();
        inner.proc.is_some() && inner.info.is_some()
    }

    pub fn pid(&self) -> Option<i32> {
        let inner = self.inner.lock().unwrap();
        if inner.proc.is_some() && inner.info.is_some() {
            inner.pid
        } else {
            None
        }
    }

    pub fn started_at(&self) -> Option<f64> {
        let inner = self.inner.lock().unwrap();
        if inner.info.is_some() {
            inner.started_at
        } else {
            None
        }
    }

    pub fn status(&self) -> Value {
        let inner = self.inner.lock().unwrap();
        let running = inner.proc.is_some() && inner.info.is_some();
        let desired = inner
            .pending_settings
            .clone()
            .unwrap_or_else(|| inner.settings.clone().unwrap_or_else(|| inner.default_settings.clone()));
        let active = inner
            .settings
            .clone()
            .unwrap_or_else(|| inner.default_settings.clone());
        json!({
            "running": running,
            "game": if running { inner.info.clone() } else { None },
            "pid": if running { inner.pid } else { None },
            "started_at": if running { inner.started_at } else { None },
            "settings": desired,
            "active_settings": active,
            "pending_restart": inner.pending_settings.is_some(),
            "settings_persisted": inner.settings_persisted,
        })
    }

    fn save_settings(&self, settings: &Settings) {
        let ok = Settings::save_file(&self.settings_file, settings);
        let mut inner = self.inner.lock().unwrap();
        if ok {
            inner.settings_persisted = true;
        }
    }

    pub async fn apply_settings(&self, raw: &Value) -> Result<Value, String> {
        let _op = self.op.lock().await;
        let (desired, running, active_opt) = {
            let inner = self.inner.lock().unwrap();
            let desired = inner
                .pending_settings
                .clone()
                .unwrap_or_else(|| inner.settings.clone().unwrap_or_else(|| inner.default_settings.clone()));
            let running = inner.proc.is_some() && inner.info.is_some();
            (desired, running, inner.settings.clone())
        };
        let patch = Settings::patch_keys(raw);
        let mut merged = serde_json::to_value(&desired).unwrap_or(json!({}));
        if let (Some(base), Some(p)) = (merged.as_object_mut(), patch.as_object()) {
            for (k, v) in p {
                base.insert(k.clone(), v.clone());
            }
        }
        let new = desired.normalize_with(Some(&merged))?;
        if new == desired {
            let inner = self.inner.lock().unwrap();
            return Ok(json!({
                "changed": false,
                "restart": false,
                "pending": inner.pending_settings.is_some(),
                "settings": desired,
                "active_settings": inner.settings.clone().unwrap_or_else(|| inner.default_settings.clone()),
                "game": inner.info.clone(),
            }));
        }
        if !running {
            {
                let mut inner = self.inner.lock().unwrap();
                inner.default_settings = new.clone();
                inner.pending_settings = None;
            }
            self.save_settings(&new);
            return Ok(json!({
                "changed": true,
                "restart": false,
                "pending": false,
                "settings": new,
                "active_settings": new,
                "game": null,
            }));
        }
        let active = active_opt.unwrap_or_else(|| desired.clone());
        let mut active_now = active.clone();
        if new.quality != active.quality {
            active_now.quality = new.quality.clone();
        }
        // MangoHud est préchargé (masqué par no_display au besoin) et bascule
        // à chaud via le keybind Shift_R+F12 injecté en XTest : pas de
        // relance, on reflète directement le nouvel état actif.
        let mangohud_changed = new.mangohud != active_now.mangohud;
        if mangohud_changed {
            active_now.mangohud = new.mangohud;
        }
        {
            let mut inner = self.inner.lock().unwrap();
            inner.settings = Some(active_now.clone());
            inner.default_settings = new.clone();
            let pending = new.fps != active_now.fps
                || new.size != active_now.size
                || new.max_size != active_now.max_size;
            inner.pending_settings = if pending { Some(new.clone()) } else { None };
        }
        self.save_settings(&new);
        if mangohud_changed {
            let ok = self.toggle_mangohud_hot().await;
            log(
                "MANGOHUD",
                &format!(
                    "stats en jeu {} à chaud (sans relance){}",
                    if new.mangohud { "affichées" } else { "masquées" },
                    if ok { "" } else { " — injection XTest impossible" }
                ),
            );
        }
        let inner = self.inner.lock().unwrap();
        Ok(json!({
            "changed": true,
            "restart": false,
            "pending": inner.pending_settings.is_some(),
            "settings": new,
            "active_settings": inner.settings.clone().unwrap_or(active_now),
            "game": inner.info.clone(),
        }))
    }

    /// Bascule l'overlay MangoHud du jeu en cours via le keybind par défaut
    /// (`Shift_R+F12`, XTest) : MangoHud lit les touches toutes les 100 ms
    /// (`check_keybinds`), donc on maintient la combinaison ~220 ms avant de
    /// relâcher. Une connexion XTest dédiée évite de perturber les touches
    /// tenues par le joueur.
    async fn toggle_mangohud_hot(&self) -> bool {
        let Some((dpy, w, h)) = ({
            let inner = self.inner.lock().unwrap();
            if inner.proc.is_none() {
                None
            } else {
                inner.display.clone().map(|dpy| {
                    let size = inner.settings.clone().unwrap_or_default().size;
                    let (w, h) = parse_size(&size).unwrap_or((1280, 720));
                    (dpy, w, h)
                })
            }
        }) else {
            return false;
        };
        let inp = match XTestInput::new(&dpy, w, h) {
            Ok(inp) => inp,
            Err(e) => {
                log("MANGOHUD", &format!("injection XTest indisponible: {}", e));
                return false;
            }
        };
        let key = |code: &str, down: bool| {
            inp.apply_key(&json!({"t": "key", "code": code, "down": down}));
        };
        key("ShiftRight", true);
        key("F12", true);
        tokio::time::sleep(Duration::from_millis(220)).await;
        key("F12", false);
        key("ShiftRight", false);
        true
    }

    fn pending_restart_plan(&self) -> Option<(Settings, Vec<String>, Option<PathBuf>, Value)> {
        let inner = self.inner.lock().unwrap();
        let running = inner.proc.is_some() && inner.info.is_some();
        if !running || inner.pending_settings.is_none() {
            return None;
        }
        Some((
            inner.pending_settings.clone().unwrap(),
            inner.active_cmd.clone().unwrap_or_default(),
            inner.active_path.clone(),
            inner.active_info.clone().unwrap_or_else(|| inner.info.clone().unwrap_or(json!({}))),
        ))
    }

    pub async fn restart_pending(self: &Arc<Self>) -> Result<Value, String> {
        if self.launching.swap(true, Ordering::SeqCst) {
            self.launching.store(false, Ordering::SeqCst);
            return Err(
                "un lancement est déjà en cours — patienter avant d'en lancer un autre".to_string(),
            );
        }
        let _op = self.op.lock().await;
        let Some((new, cmd, path, info)) = self.pending_restart_plan() else {
            self.launching.store(false, Ordering::SeqCst);
            return Ok(json!({
                "changed": false,
                "restart": false,
                "pending": false,
                "settings": self.desired_settings(),
                "active_settings": self.active_settings(),
                "game": self.inner.lock().unwrap().info.clone(),
            }));
        };
        let res = self.start_locked(cmd, path, info, new.clone()).await;
        self.launching.store(false, Ordering::SeqCst);
        match res {
            Ok(info) => {
                let mut inner = self.inner.lock().unwrap();
                inner.pending_settings = None;
                Ok(json!({
                    "changed": true,
                    "restart": true,
                    "pending": false,
                    "settings": new,
                    "active_settings": new,
                    "game": inner.info.clone().unwrap_or(info),
                }))
            }
            Err(e) => Err(e),
        }
    }

    pub async fn launch_initial(
        self: &Arc<Self>,
        cmd_arg: Option<&str>,
        game_arg: Option<&str>,
    ) -> Result<Value, String> {
        if let Some(cmdstr) = cmd_arg {
            let cmd = vec!["sh".to_string(), "-c".to_string(), cmdstr.to_string()];
            let info = json!({"name": cmdstr, "path": "", "kind": "cmd"});
            return self.start(cmd, None, info, None).await;
        }
        if let Some(game) = game_arg {
            let path = crate::util::expand_tilde(game);
            let path = fs::canonicalize(&path).unwrap_or(path);
            if !path.is_file() {
                return Err(format!("fichier introuvable: {}", path.display()));
            }
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if ext != "lgp" && ext != "wgp" {
                return Err("--game attend un .lgp ou .wgp (ou utiliser --cmd)".to_string());
            }
            let cmd = game_command_for_path(&path)?;
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let info = json!({"name": name, "path": path.to_string_lossy(), "kind": ext});
            return self.start(cmd, Some(path), info, None).await;
        }
        Err("aucun jeu".to_string())
    }

    pub async fn launch(self: &Arc<Self>, path_str: &str, raw_settings: Value) -> Result<Value, String> {
        if let Some(cmd) = gamelist::app_command(path_str) {
            let name = gamelist::list_apps()
                .into_iter()
                .find(|a| a.path == path_str)
                .map(|a| a.name.to_string())
                .unwrap_or_else(|| path_str.to_string());
            let info = json!({"name": name, "path": path_str, "kind": "app"});
            return self.start(cmd, None, info, Some(raw_settings)).await;
        }
        let games = gamelist::list_games();
        let Some(match_game) = games.into_iter().find(|g| g.path == path_str) else {
            return Err("jeu absent de la liste".to_string());
        };
        let path = PathBuf::from(&match_game.path);
        if !path.is_file() {
            return Err(format!("fichier introuvable: {}", path.display()));
        }
        let cmd = if let Ok(test_cmd) = std::env::var("GSHINE_TEST_LAUNCH_CMD") {
            if !test_cmd.is_empty() {
                vec!["sh".to_string(), "-c".to_string(), test_cmd]
            } else if let Ok(legacy) = std::env::var("LGPWEB_TEST_LAUNCH_CMD") {
                if !legacy.is_empty() {
                    vec!["sh".to_string(), "-c".to_string(), legacy]
                } else {
                    game_command_for_path(&path)?
                }
            } else {
                game_command_for_path(&path)?
            }
        } else if let Ok(legacy) = std::env::var("LGPWEB_TEST_LAUNCH_CMD") {
            if !legacy.is_empty() {
                vec!["sh".to_string(), "-c".to_string(), legacy]
            } else {
                game_command_for_path(&path)?
            }
        } else {
            game_command_for_path(&path)?
        };
        let info = json!({
            "name": match_game.name,
            "path": match_game.path,
            "kind": match_game.kind,
            "mtime": match_game.mtime,
        });
        self.start(cmd, Some(path), info, Some(raw_settings)).await
    }

    async fn start(
        self: &Arc<Self>,
        cmd: Vec<String>,
        path: Option<PathBuf>,
        info: Value,
        raw_settings: Option<Value>,
    ) -> Result<Value, String> {
        if self.launching.swap(true, Ordering::SeqCst) {
            self.launching.store(false, Ordering::SeqCst);
            return Err(
                "un lancement est déjà en cours — patienter avant d'en lancer un autre".to_string(),
            );
        }
        let _op = self.op.lock().await;
        let mut cmd = cmd;
        if cmd.first().map(|s| s.as_str()) == Some("gwine") {
            if let Some(patched) = prepare_gwine_sans_ds2xbox() {
                cmd[0] = patched;
                log("GAME", "gwine : ds2xbox désactivé (manettes Gshine uniquement)");
            }
        }
        let base = {
            let inner = self.inner.lock().unwrap();
            inner.default_settings.clone()
        };
        let settings = match raw_settings {
            Some(raw) if raw.is_object() && !raw.as_object().unwrap().is_empty() => {
                match base.normalize_with(Some(&raw)) {
                    Ok(s) => s,
                    Err(e) => {
                        self.launching.store(false, Ordering::SeqCst);
                        return Err(e);
                    }
                }
            }
            _ => base,
        };
        let res = self.start_locked(cmd, path, info, settings).await;
        self.launching.store(false, Ordering::SeqCst);
        res
    }

    async fn start_locked(
        self: &Arc<Self>,
        cmd: Vec<String>,
        path: Option<PathBuf>,
        info: Value,
        settings: Settings,
    ) -> Result<Value, String> {
        self.stop_locked().await;
        let (width, height) = parse_size(&settings.size)?;
        let (out_w, out_h) = cap_output_size(width, height, Some(&settings.max_size));
        let fps = settings.fps;
        let counter = self.counter.fetch_add(1, Ordering::SeqCst) + 1;
        let run_dir = self
            .cache_dir
            .join(format!("run-{}-{}", std::process::id(), counter));
        let _ = fs::create_dir_all(&run_dir);
        let gs_log = run_dir.join("gamescope.log");
        let sockets_before = gc_sockets();
        let sink_name = format!("gshine-{}-{}", std::process::id(), counter);
        let kind = info
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or(if path.is_none() { "cmd" } else { "" })
            .to_string();
        if kind == "app" {
            if let Some(app_path) = info.get("path").and_then(|v| v.as_str()) {
                kill_existing_app_instances(app_path, false);
            }
        }

        let pulse_module = match create_null_sink(&sink_name) {
            Ok(m) => {
                log(
                    "AUDIO",
                    &format!("sink nul '{}' créé (module {})", sink_name, m),
                );
                Some(m)
            }
            Err(e) => {
                self.stop_locked().await;
                return Err(e);
            }
        };

        let env_sink = sink_name.clone();
        let mut full_cmd = build_gamescope_command(
            width,
            height,
            fps,
            &cmd,
            settings.mangohud,
            Some(&settings.max_size),
        );
        let display_cmd = full_cmd.join(" ");
        log(
            "GAME",
            &format!(
                "lancement gamescope headless : {} [fps={}, size={}x{}, output={}x{}, max_size={}, quality={}, mangohud={}]",
                display_cmd, fps, width, height, out_w, out_h, settings.max_size, settings.quality, settings.mangohud
            ),
        );
        let program = full_cmd.remove(0);
        let mut command = tokio::process::Command::new(&program);
        command.args(&full_cmd);
        command.env_remove("WAYLAND_DISPLAY");
        // La couche Vulkan Korthos low_latency_layer (LOW_LATENCY_LAYER=1,
        // activée globalement par /etc/profile.d/vulkan-low-latency.sh sur
        // certaines images) provoque des timeouts du ring compute RDNA4 avec
        // vkd3d-proton (ring comp_1.x.y / thread vkd3d_queue, issue #39).
        // gwine ne transmet pas DISABLE_LOW_LATENCY_LAYER au sandbox : retirer
        // LOW_LATENCY_LAYER suffit pour gamescope et le jeu.
        command.env_remove("LOW_LATENCY_LAYER");
        command.env("DISABLE_LOW_LATENCY_LAYER", "1");
        command.env("GSHINE_NO_DS2XBOX", "1");
        command.env("PULSE_SINK", &env_sink);
        command.env("SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT", "0x045e/0x028e");
        if kind == "app" {
            // Pas de MangoHud pour les applis : l'overlay n'y sert pas et sa
            // couche Vulkan fait planter tvqt/libmpv (SEGV dans vkCreateDevice
            // au tout premier clic qui démarre le décodage vidéo).
            command.env_remove("MANGOHUD");
            command.env_remove("MANGOHUD_CONFIG");
            command.env_remove("GSHINE_MANGOHUD");
        } else {
            // MangoHud est TOUJOURS préchargé (masqué par no_display=1 quand la
            // case est décochée) pour que l'option « Afficher les stats » bascule
            // à chaud en cours de partie via Shift_R+F12 (XTest) sans relancer le
            // jeu : une couche Vulkan/OpenGL préchargée ne peut plus être ajoutée
            // après le démarrage du processus. `read_cfg` garde la config
            // utilisateur ; nos clés passées en MANGOHUD_CONFIG gagnent sur elle.
            command.env("MANGOHUD", "1");
            command.env("GSHINE_MANGOHUD", "1");
            let existing_cfg = std::env::var("MANGOHUD_CONFIG").unwrap_or_default();
            let mut extra = Vec::new();
            if !existing_cfg.split(',').any(|p| p.trim() == "read_cfg") {
                extra.push("read_cfg".to_string());
            }
            extra.push(if settings.mangohud {
                "no_display=0".to_string()
            } else {
                "no_display=1".to_string()
            });
            let combined_cfg = if existing_cfg.trim().is_empty() {
                extra.join(",")
            } else {
                format!("{},{}", existing_cfg.trim(), extra.join(","))
            };
            command.env("MANGOHUD_CONFIG", combined_cfg);
            // Chemin absolu du fichier du joueur : un game.sh qui redirige
            // XDG_CONFIG_HOME masquerait sinon le fichier (read_cfg lit XDG
            // sans repli). Une valeur héritée est laissée telle quelle.
            if std::env::var_os("MANGOHUD_CONFIGFILE").is_none() {
                let xdg = std::env::var("XDG_CONFIG_HOME").ok();
                let home = std::env::var("HOME").ok();
                if let Some(conf) = mangohud_configfile_path(xdg.as_deref(), home.as_deref()) {
                    command.env("MANGOHUD_CONFIGFILE", conf);
                }
            }
        }
        if let Some(p) = &path {
            command.env("GSHINE_GAME_PATH", p.to_string_lossy().as_ref());
            command.env("LGPWEB_GAME_PATH", p.to_string_lossy().as_ref());
        }
        let log_file = match fs::File::create(&gs_log) {
            Ok(f) => f,
            Err(e) => {
                unload_module(pulse_module.as_deref());
                return Err(format!("création journal gamescope impossible: {}", e));
            }
        };
        let log_file2 = match log_file.try_clone() {
            Ok(f) => f,
            Err(e) => {
                unload_module(pulse_module.as_deref());
                return Err(format!("clone journal gamescope impossible: {}", e));
            }
        };
        command
            .stdin(Stdio::null())
            .stdout(Stdio::from(log_file))
            .stderr(Stdio::from(log_file2));
        command.process_group(0);
        let child = match command.spawn() {
            Ok(c) => c,
            Err(e) => {
                unload_module(pulse_module.as_deref());
                return Err(format!("lancement gamescope impossible: {}", e));
            }
        };
        let child_pid = child.id().map(|p| p as i32);
        let started_at = now_epoch();
        {
            let mut inner = self.inner.lock().unwrap();
            inner.proc = Some(child);
            inner.pid = child_pid;
            inner.info = Some(info.clone());
            inner.settings = Some(settings.clone());
            inner.active_cmd = Some(cmd.clone());
            inner.active_path = path.clone();
            inner.active_info = Some(info.clone());
            inner.kind = Some(kind.clone());
            inner.sink_name = Some(sink_name.clone());
            inner.pulse_module = pulse_module.clone();
            inner.run_dir = Some(run_dir.clone());
            inner.gs_log = Some(gs_log.clone());
            inner.display = None;
            inner.sockets_before = sockets_before.clone();
            inner.started_at = Some(started_at);
            inner.last_exit_code = None;
        }

        // attend le node PipeWire et Xwayland
        let deadline = Instant::now() + Duration::from_secs_f64(self.timeout.max(1.0));
        let mut node: Option<i32> = None;
        let mut display: Option<String> = None;
        let mut exited = false;
        loop {
            if let Ok(txt) = fs::read_to_string(&gs_log) {
                if let Some(rest) = txt.rsplit("stream available on node ID: ").next() {
                    if rest.len() < txt.len() {
                        let digits: String = rest
                            .chars()
                            .take_while(|c| c.is_ascii_digit())
                            .collect();
                        if let Ok(n) = digits.parse::<i32>() {
                            node = Some(n);
                        }
                    }
                }
                if let Some(pos) = txt.rfind("Starting Xwayland on :") {
                    let rest = &txt[pos + "Starting Xwayland on :".len()..];
                    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                    if !digits.is_empty() {
                        display = Some(format!(":{}", digits));
                    }
                }
            }
            if node.is_some() {
                break;
            }
            if Instant::now() >= deadline {
                break;
            }
            {
                let mut inner = self.inner.lock().unwrap();
                if let Some(proc) = inner.proc.as_mut() {
                    if let Ok(Some(_)) = proc.try_wait() {
                        exited = true;
                        inner.proc = None;
                    }
                }
            }
            if exited {
                break;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        let Some(node) = node else {
            let tail = fs::read_to_string(&gs_log)
                .unwrap_or_default()
                .chars()
                .rev()
                .take(2000)
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>();
            let code = {
                let inner = self.inner.lock().unwrap();
                inner.proc.as_ref().and_then(|_| None::<i32>)
            };
            let _ = code;
            self.stop_locked().await;
            return Err(format!(
                "gamescope n'a pas exposé de flux PipeWire.\njournal {}:\n{}",
                gs_log.display(),
                tail
            ));
        };
        log(
            "GAME",
            &format!(
                "gamescope headless prêt : node PipeWire={}, Xwayland={} (log {})",
                node,
                display.as_deref().unwrap_or("?"),
                gs_log.display()
            ),
        );
        let src_id = self.counter.load(Ordering::SeqCst);
        let source = match CaptureSource::start(
            src_id,
            node,
            &sink_name,
            out_w,
            out_h,
            fps,
            !self.no_audio,
            false,
        ) {
            Ok(s) => s,
            Err(e) => {
                self.stop_locked().await;
                return Err(e);
            }
        };
        {
            let mut inner = self.inner.lock().unwrap();
            inner.source = Some(source.clone());
            inner.display = display.clone();
        }
        self.live.attach(source);

        if kind == "app" {
            if let Some(disp) = display.as_deref() {
                let pump = crate::input::spawn_repaint_pump(disp, Duration::from_millis(300));
                if pump.is_some() {
                    log("APP", &format!("pompe de rafraîchissement X11 sur {} (300 ms)", disp));
                }
                let mut inner = self.inner.lock().unwrap();
                inner.repaint_pump = pump;
            }
        }

        if !self.no_audio {
            if let Some(root_pid) = child_pid {
                let weak: Weak<Manager> = Arc::downgrade(self);
                let sink = sink_name.clone();
                let unmute_display = if kind == "app" {
                    display.clone()
                } else {
                    None
                };
                let handle = tokio::spawn(async move {
                    let seen: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
                    let unmuted_seen: Arc<Mutex<HashSet<String>>> =
                        Arc::new(Mutex::new(HashSet::new()));
                    loop {
                        tokio::time::sleep(Duration::from_millis(300)).await;
                        let Some(mgr) = weak.upgrade() else { break };
                        let still = {
                            let inner = mgr.inner.lock().unwrap();
                            inner.pid == Some(root_pid) && inner.proc.is_some()
                        };
                        if !still {
                            break;
                        }
                        let sink2 = sink.clone();
                        let seen2 = seen.clone();
                        let unmute2 = unmute_display.clone();
                        let unmuted2 = unmuted_seen.clone();
                        if let Ok(moved) = tokio::task::spawn_blocking(move || {
                            let mut seen_local = seen2.lock().unwrap();
                            let mut unmuted_local = unmuted2.lock().unwrap();
                            route_game_audio(
                                root_pid,
                                &sink2,
                                &mut seen_local,
                                unmute2.as_deref(),
                                &mut unmuted_local,
                            )
                        })
                        .await
                        {
                            for item in moved {
                                log("AUDIO", &format!("flux du jeu redirigé vers {}: {}", sink, item));
                            }
                        }
                    }
                });
                let mut inner = self.inner.lock().unwrap();
                inner.audio_abort = Some(handle.abort_handle());
            }
        }
        Ok(info)
    }

    pub async fn stop(&self) {
        let _op = self.op.lock().await;
        self.stop_locked().await;
    }

    async fn stop_locked(&self) {
        let (audio_abort, repaint_pump, source, input, pid, kind, pulse_module, before, display, proc_opt, app_path) = {
            let mut inner = self.inner.lock().unwrap();
            let audio_abort = inner.audio_abort.take();
            let repaint_pump = inner.repaint_pump.take();
            let source = inner.source.take();
            let app_path = inner
                .active_info
                .as_ref()
                .or(inner.info.as_ref())
                .and_then(|i| i.get("path"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let input = inner.input.take();
            let pid = inner.pid.take();
            let kind = inner.kind.take();
            let pulse_module = inner.pulse_module.take();
            let before = std::mem::take(&mut inner.sockets_before);
            let display = inner.display.take();
            let proc_opt = inner.proc.take();
            (audio_abort, repaint_pump, source, input, pid, kind, pulse_module, before, display, proc_opt, app_path)
        };
        if let Some(ab) = audio_abort {
            ab.abort();
        }
        drop(repaint_pump);
        if kind.as_deref() == Some("app") {
            if let Some(path) = app_path {
                let _ = tokio::task::spawn_blocking(move || {
                    kill_existing_app_instances(&path, true);
                })
                .await;
            }
        }
        // Arrêter gamescope/le jeu AVANT de déconnecter les flux PipeWire des
        // encodeurs : sur gamescope 3.17, une déconnexion PipeWire pendant
        // paint_pipewire provoque un SIGSEGV (destroy_buffer).
        let mut child = proc_opt;
        if let (Some(root), Some(kind_s)) = (pid, kind.as_deref()) {
            let kind_owned = kind_s.to_string();
            let _ = tokio::task::spawn_blocking(move || {
                stop_game_run(root, Some(&kind_owned), 4.0, 2.0);
            })
            .await;
        } else if let Some(root) = pid {
            let _ = tokio::task::spawn_blocking(move || {
                stop_game_run(root, None, 4.0, 2.0);
            })
            .await;
        }
        if let Some(ch) = child.as_mut() {
            let _ = tokio::time::timeout(Duration::from_secs(1), ch.wait()).await;
        }
        self.live.detach();
        if let Some(src) = source {
            let _ = tokio::task::spawn_blocking(move || src.stop()).await;
        }
        if let Some(inp) = input {
            inp.close();
            log("CLEANUP", "injection clavier/souris XTest fermée");
        }
        if let Some(module) = pulse_module {
            unload_module(Some(&module));
            log("CLEANUP", &format!("sink nul déchargé (module {})", module));
        }
        if let Some(_rd) = {
            let inner = self.inner.lock().unwrap();
            inner.run_dir.clone()
        } {
            let removed = cleanup_gamescope_sockets(&before, display.as_deref());
            if !removed.is_empty() {
                log("CLEANUP", &format!("sockets nettoyés : {}", removed.join(", ")));
            }
        }
        let mut inner = self.inner.lock().unwrap();
        inner.run_dir = None;
        inner.gs_log = None;
        inner.display = None;
        inner.started_at = None;
        inner.sockets_before.clear();
        inner.sink_name = None;
        inner.kind = None;
        inner.settings = None;
        inner.pending_settings = None;
        inner.info = None;
        inner.source = None;
        inner.pid = None;
        inner.audio_abort = None;
    }

    pub fn apply_key(&self, msg: &Value) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if inner.proc.is_none() || inner.display.is_none() {
            return false;
        }
        if inner.input.is_none() {
            let dpy = inner.display.clone().unwrap();
            let (w, h) = parse_size(&inner.settings.clone().unwrap_or_default().size)
                .unwrap_or((1280, 720));
            match XTestInput::new(&dpy, w, h) {
                Ok(inp) => {
                    log(
                        "INPUT",
                        &format!("injection clavier/souris XTest sur {} ({}x{})", dpy, w, h),
                    );
                    inner.input = Some(inp);
                }
                Err(e) => {
                    log("INPUT", &format!("injection XTest indisponible: {}", e));
                    return false;
                }
            }
        }
        inner.input.as_ref().map(|i| i.apply_key(msg)).unwrap_or(false)
    }

    pub fn apply_mouse(&self, msg: &Value) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if inner.proc.is_none() || inner.display.is_none() {
            return false;
        }
        if inner.input.is_none() {
            let dpy = inner.display.clone().unwrap();
            let (w, h) = parse_size(&inner.settings.clone().unwrap_or_default().size)
                .unwrap_or((1280, 720));
            match XTestInput::new(&dpy, w, h) {
                Ok(inp) => {
                    log(
                        "INPUT",
                        &format!("injection clavier/souris XTest sur {} ({}x{})", dpy, w, h),
                    );
                    inner.input = Some(inp);
                }
                Err(e) => {
                    log("INPUT", &format!("injection XTest indisponible: {}", e));
                    return false;
                }
            }
        }
        inner.input.as_ref().map(|i| i.apply_mouse(msg)).unwrap_or(false)
    }

    pub fn release_input(&self) {
        let inner = self.inner.lock().unwrap();
        if let Some(inp) = &inner.input {
            inp.release_all();
        }
    }

    /// Vérifie si le gamescope courant est sorti naturellement.
    pub fn poll_exit(&self) -> Option<i32> {
        let mut inner = self.inner.lock().unwrap();
        let proc = inner.proc.as_mut()?;
        match proc.try_wait() {
            Ok(Some(status)) => {
                let code = status.code().unwrap_or(-1);
                inner.proc = None;
                inner.last_exit_code = Some(code);
                Some(code)
            }
            _ => None,
        }
    }
}

// helper pour tests / cohérence
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

    fn temp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "gshine-mgr-{}-{}-{}",
            tag,
            std::process::id(),
            now_epoch() as u64
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn make_mgr(tag: &str, defaults: Settings) -> Arc<Manager> {
        let cache = temp_dir(tag);
        let live = Arc::new(LiveSource::new(false));
        Manager::new(cache, live, 30.0, true, defaults)
    }

    #[test]
    fn commandes_jeu() {
        let p_lgp = Path::new("/tmp/Mon Jeu.lgp");
        let p_wgp = Path::new("/tmp/Mon Jeu.wgp");
        assert_eq!(
            game_command_for_path(p_lgp).unwrap(),
            vec!["lgplaunch".to_string(), "/tmp/Mon Jeu.lgp".to_string()]
        );
        let w = game_command_for_path(p_wgp).unwrap();
        assert_eq!(w, vec!["gwine".to_string(), "/tmp/Mon Jeu.wgp".to_string()]);
        assert!(!w.iter().any(|x| x == "--xbox"));
        assert_eq!(
            game_command_for_path(Path::new("/tmp/x.WGP")).unwrap(),
            vec!["gwine".to_string(), "/tmp/x.WGP".to_string()]
        );
        assert!(game_command_for_path(Path::new("/tmp/x.exe")).is_err());
    }

    #[test]
    fn gwine_sans_ds2xbox_ignore_le_marqueur_xbox() {
        let src = "read_wgp_xbox_config() {\n    local XBOX_FILE=\"$MOUNT_DIR/.xbox\"\n}\n";
        let patched = gwine_script_sans_ds2xbox(src).unwrap();
        assert!(patched.contains("GSHINE_NO_DS2XBOX"));
        assert!(patched.contains("return 0"));
        assert_eq!(gwine_script_sans_ds2xbox(&patched).unwrap(), patched);
        assert!(gwine_script_sans_ds2xbox("sans fonction").is_none());
    }

    #[test]
    fn commande_gamescope_mangohud_et_max_size() {
        let off = build_gamescope_command(640, 360, 30, &["true".to_string()], false, None);
        assert!(!off.iter().any(|x| x == "--mangoapp"));
        assert_eq!(off[off.len() - 2..], ["--".to_string(), "true".to_string()]);
        assert_eq!(off[..5], ["gamescope", "--backend", "headless", "-W", "640"]);
        let on = build_gamescope_command(640, 360, 30, &["true".to_string()], true, None);
        assert!(!on.iter().any(|x| x == "--mangoapp"));
        assert_eq!(on, off, "MangoHud passe uniquement par MANGOHUD=1, pas --mangoapp");
        assert_eq!(on[on.len() - 2..], ["--".to_string(), "true".to_string()]);
        let cmd = build_gamescope_command(1920, 1080, 30, &["true".to_string()], false, Some("1280x720"));
        assert_eq!(cmd[..5], ["gamescope", "--backend", "headless", "-W", "1280"]);
        let i_h = cmd.iter().position(|x| x == "-H").unwrap();
        let i_r = cmd.iter().position(|x| x == "-r").unwrap();
        assert_eq!(cmd[i_h..i_r], ["-H", "720", "-w", "1920", "-h", "1080"]);
        let same = build_gamescope_command(1280, 720, 30, &["true".to_string()], false, Some("1920x1080"));
        let i_w = same.iter().position(|x| x == "-W").unwrap();
        let i_r = same.iter().position(|x| x == "-r").unwrap();
        assert_eq!(same[i_w..i_r], ["-W", "1280", "-H", "720", "-w", "1280", "-h", "720"]);
        let legacy = build_gamescope_command(640, 360, 30, &["true".to_string()], false, None);
        let i_w = legacy.iter().position(|x| x == "-W").unwrap();
        let i_r = legacy.iter().position(|x| x == "-r").unwrap();
        assert_eq!(legacy[i_w..i_r], ["-W", "640", "-H", "360", "-w", "640", "-h", "360"]);
    }

    #[test]
    fn mangohud_configfile_absolu_et_repli_home() {
        let tmp = std::env::temp_dir().join(format!("gshine-mh-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let xdg = tmp.join("xdg");
        let home = tmp.join("home");
        fs::create_dir_all(xdg.join("MangoHud")).unwrap();
        fs::create_dir_all(home.join(".config/MangoHud")).unwrap();
        let xdg_conf = xdg.join("MangoHud/MangoHud.conf");
        let home_conf = home.join(".config/MangoHud/MangoHud.conf");
        fs::write(&xdg_conf, "fps_limit=60\n").unwrap();
        let xdg_s = xdg.to_str().unwrap();
        let home_s = home.to_str().unwrap();
        assert_eq!(mangohud_configfile_path(Some(xdg_s), Some(home_s)), Some(xdg_conf));
        assert_eq!(mangohud_configfile_path(Some(""), Some(home_s)), None);
        fs::write(&home_conf, "fps_limit=30\n").unwrap();
        assert_eq!(mangohud_configfile_path(None, Some(home_s)), Some(home_conf.clone()));
        assert_eq!(mangohud_configfile_path(Some("  "), Some(home_s)), Some(home_conf));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rafraichissement_gamescope_multiple_et_limiteur() {
        assert_eq!(gamescope_refresh_for_fps(60), 480);
        assert_eq!(gamescope_refresh_for_fps(30), 480);
        assert_eq!(gamescope_refresh_for_fps(120), 480);
        assert_eq!(gamescope_refresh_for_fps(45), 450);
        assert_eq!(gamescope_refresh_for_fps(144), 432);
        for fps in 1..=144u32 {
            let refresh = gamescope_refresh_for_fps(fps);
            assert!(refresh >= fps, "fps {fps}: refresh {refresh}");
            assert!(refresh <= GAMESCOPE_VBLANK_TARGET_HZ, "fps {fps}: refresh {refresh}");
            assert_eq!(refresh % fps, 0, "fps {fps}: refresh {refresh}");
            let cmd = build_gamescope_command(640, 360, fps, &["true".to_string()], false, None);
            let i_r = cmd.iter().position(|x| x == "-r").unwrap();
            let i_o = cmd.iter().position(|x| x == "-o").unwrap();
            let i_lim = cmd.iter().position(|x| x == "--framerate-limit").unwrap();
            assert_eq!(cmd[i_r + 1], refresh.to_string());
            assert_eq!(cmd[i_o + 1], refresh.to_string());
            assert_eq!(cmd[i_lim + 1], fps.to_string());
            assert!(i_lim < cmd.iter().position(|x| x == "--").unwrap());
        }
    }

    #[test]
    fn reglages_sans_jeu_et_persistance() {
        let cache = temp_dir("settings");
        let live = Arc::new(LiveSource::new(false));
        let defaults = Settings { fps: 30, size: "960x540".into(), max_size: "1920x1080".into(), quality: "high".into(), mangohud: false };
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mgr = Manager::new(cache.clone(), live.clone(), 30.0, true, defaults.clone());
        assert_eq!(mgr.current_settings(), defaults);
        assert_eq!(mgr.status()["settings"], defaults.to_value());
        let res = rt.block_on(mgr.apply_settings(&json!({"quality": "low"}))).unwrap();
        assert_eq!(res["changed"], true);
        assert_eq!(res["restart"], false);
        assert_eq!(res["pending"], false);
        assert_eq!(res["settings"]["quality"], "low");
        assert_eq!(mgr.current_settings().quality, "low");
        assert_eq!(mgr.active_settings().quality, "low");
        let res2 = rt.block_on(mgr.apply_settings(&json!({"quality": "low"}))).unwrap();
        assert_eq!(res2["changed"], false);
        assert_eq!(res2["restart"], false);
        assert!(rt.block_on(mgr.apply_settings(&json!({"fps": 0}))).is_err());
        assert!(rt.block_on(mgr.apply_settings(&json!({"quality": "ultra"}))).is_err());
        // persistance : un nouveau Manager relit le cache serveur
        let mgr2 = Manager::new(cache.clone(), live, 30.0, true, Settings::default());
        assert_eq!(mgr2.current_settings().quality, "low");
        assert_eq!(mgr2.current_settings().fps, 30);
        assert_eq!(mgr2.status()["settings_persisted"], true);
        let _ = fs::remove_dir_all(&cache);
    }

    async fn make_running_mgr(tag: &str, defaults: Settings) -> (Arc<Manager>, PathBuf, tokio::process::Child) {
        let cache = temp_dir(tag);
        let live = Arc::new(LiveSource::new(false));
        let mgr = Manager::new(cache.clone(), live, 30.0, true, defaults.clone());
        let child = tokio::process::Command::new("sleep")
            .arg("30")
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let pid = child.id().map(|p| p as i32);
        {
            let mut inner = mgr.inner.lock().unwrap();
            inner.proc = Some(child);
            inner.pid = pid;
            inner.info = Some(json!({"name": "Test", "path": "/tmp/Test.lgp", "kind": "lgp"}));
            inner.settings = Some(defaults.clone());
            inner.default_settings = defaults.clone();
            inner.active_cmd = Some(vec!["lgplaunch".into(), "/tmp/Test.lgp".into()]);
            inner.active_path = Some(PathBuf::from("/tmp/Test.lgp"));
            inner.active_info = Some(json!({"name": "Test", "path": "/tmp/Test.lgp", "kind": "lgp"}));
            inner.started_at = Some(100.0);
        }
        // le Child est dans inner.proc ; on le récupère pas, kill_on_drop du champ
        (mgr, cache, child_stub())
    }

    fn child_stub() -> tokio::process::Child {
        // inutilisé : conservé pour satisfaire la signature simple des tests
        tokio::process::Command::new("true").spawn().unwrap()
    }

    #[tokio::test]
    async fn qualite_seule_a_chaud_sans_redemarrage() {
        let defaults = Settings { fps: 30, size: "640x360".into(), max_size: "1920x1080".into(), quality: "medium".into(), mangohud: false };
        let (mgr, cache, _stub) = make_running_mgr("hot", defaults.clone()).await;
        let pid_before = mgr.pid();
        let res = mgr.apply_settings(&json!({"quality": "low"})).await.unwrap();
        assert_eq!(res["changed"], true);
        assert_eq!(res["restart"], false);
        assert_eq!(res["pending"], false);
        assert_eq!(mgr.current_settings().quality, "low");
        assert_eq!(mgr.inner.lock().unwrap().settings.as_ref().unwrap().quality, "low");
        assert_eq!(mgr.pid(), pid_before);
        assert_eq!(res["active_settings"]["quality"], "low");
        drop(mgr);
        let _ = fs::remove_dir_all(&cache);
    }

    #[tokio::test]
    async fn resolution_ou_fps_en_attente_puis_plan_de_relance() {
        for patch in [json!({"size": "1280x720"}), json!({"fps": 60})] {
            let defaults = Settings { fps: 30, size: "640x360".into(), max_size: "1920x1080".into(), quality: "medium".into(), mangohud: false };
            let (mgr, cache, _stub) = make_running_mgr("pending", defaults.clone()).await;
            let res = mgr.apply_settings(&patch).await.unwrap();
            assert_eq!(res["changed"], true);
            assert_eq!(res["restart"], false);
            assert_eq!(res["pending"], true);
            let active = &res["active_settings"];
            for (key, value) in patch.as_object().unwrap() {
                assert_eq!(&res["settings"][key], value);
                assert_ne!(&active[key], value);
            }
            assert_eq!(res["active_settings"]["size"], "640x360");
            assert_eq!(mgr.current_settings().size, patch.get("size").and_then(|v| v.as_str()).unwrap_or("640x360"));
            let plan = mgr.pending_restart_plan().expect("plan de relance");
            assert_eq!(plan.1, vec!["lgplaunch".to_string(), "/tmp/Test.lgp".to_string()]);
            assert_eq!(plan.2, Some(PathBuf::from("/tmp/Test.lgp")));
            assert_eq!(plan.3["name"], "Test");
            for (key, value) in patch.as_object().unwrap() {
                assert_eq!(&serde_json::to_value(&plan.0).unwrap()[key], value);
            }
            drop(mgr);
            let _ = fs::remove_dir_all(&cache);
        }
    }

    #[tokio::test]
    async fn mangohud_dynamique_sans_relance() {
        let defaults = Settings { fps: 30, size: "640x360".into(), max_size: "1920x1080".into(), quality: "medium".into(), mangohud: false };
        let (mgr, cache, _stub) = make_running_mgr("mango", defaults.clone()).await;
        let pid_before = mgr.pid();
        let res = mgr.apply_settings(&json!({"mangohud": true})).await.unwrap();
        assert_eq!(res["changed"], true);
        assert_eq!(res["restart"], false);
        assert_eq!(res["pending"], false);
        assert_eq!(res["settings"]["mangohud"], true);
        assert_eq!(res["active_settings"]["mangohud"], true);
        assert_eq!(mgr.pid(), pid_before);
        assert!(mgr.pending_restart_plan().is_none());
        // Retour arrière immédiat, toujours sans relance.
        let res2 = mgr.apply_settings(&json!({"mangohud": false})).await.unwrap();
        assert_eq!(res2["pending"], false);
        assert_eq!(res2["active_settings"]["mangohud"], false);
        assert_eq!(mgr.pid(), pid_before);
        drop(mgr);
        let _ = fs::remove_dir_all(&cache);
    }

    #[tokio::test]
    async fn qualite_pendant_attente_et_retour_valeur_active() {
        let defaults = Settings { fps: 30, size: "640x360".into(), max_size: "1920x1080".into(), quality: "medium".into(), mangohud: false };
        let (mgr, cache, _stub) = make_running_mgr("mix", defaults.clone()).await;
        let res = mgr.apply_settings(&json!({"size": "1280x720"})).await.unwrap();
        assert_eq!(res["pending"], true);
        let res2 = mgr.apply_settings(&json!({"quality": "low"})).await.unwrap();
        assert_eq!(res2["pending"], true);
        assert_eq!(res2["settings"]["size"], "1280x720");
        assert_eq!(res2["settings"]["quality"], "low");
        assert_eq!(res2["active_settings"]["size"], "640x360");
        assert_eq!(res2["active_settings"]["quality"], "low");
        let res3 = mgr.apply_settings(&json!({"size": "640x360"})).await.unwrap();
        assert_eq!(res3["changed"], true);
        assert_eq!(res3["pending"], false);
        assert_eq!(res3["active_settings"]["size"], "640x360");
        assert!(mgr.pending_restart_plan().is_none());
        let res4 = mgr.restart_pending().await.unwrap();
        assert_eq!(res4["changed"], false);
        assert_eq!(res4["restart"], false);
        drop(mgr);
        let _ = fs::remove_dir_all(&cache);
    }

    #[tokio::test]
    async fn sans_jeu_ou_pas_de_run_pour_input() {
        let mgr = make_mgr("noinput", Settings::default());
        assert!(!mgr.apply_key(&json!({"code": "KeyA", "down": true})));
        assert!(!mgr.apply_mouse(&json!({"kind": "move", "rel": [1, 1]})));
        assert!(!mgr.running());
        assert!(mgr.pid().is_none());
        assert!(mgr.apply_settings(&json!({"quality": "high"})).await.unwrap()["changed"] == true);
    }

    fn fake_dump() -> Vec<Value> {
        vec![
            json!({"id": 145, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {"media.class": "Audio/Sink", "node.name": "gshine-1", "object.serial": 1222}}}),
            json!({"id": 135, "type": "PipeWire:Interface:Client", "info": {"props": {"application.process.id": 36620, "application.name": "BM64Recompiled"}}}),
            json!({"id": 999, "type": "PipeWire:Interface:Client", "info": {"props": {"application.process.id": 1234, "application.name": "opencode.exe"}}}),
            json!({"id": 149, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {"media.class": "Stream/Output/Audio", "client.id": "135", "object.serial": 1236}}}),
            json!({"id": 150, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {"media.class": "Stream/Output/Audio", "client.id": "999", "object.serial": 1235}}}),
            json!({"id": 151, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {"media.class": "Stream/Output/Audio", "client.id": "135", "object.serial": 1237}}}),
            json!({"id": 200, "type": "PipeWire:Interface:Link", "info": {"output-node-id": 151, "input-node-id": 145}}),
            json!({"id": 201, "type": "PipeWire:Interface:Link", "info": {"output-node-id": 149, "input-node-id": 52}}),
        ]
    }

    #[test]
    fn audio_parse_et_routage() {
        let dump = fake_dump();
        let pids: HashSet<i32> = [36620].into_iter().collect();
        let (sink, streams) = parse_game_audio_streams(&dump, &pids, "gshine-1");
        assert_eq!(sink.as_deref(), Some("1222"));
        let mut s = streams.clone();
        s.sort();
        assert_eq!(
            s,
            vec![
                ("1236".to_string(), "BM64Recompiled".to_string(), false),
                ("1237".to_string(), "BM64Recompiled".to_string(), true),
            ]
        );
        assert_eq!(parse_game_audio_streams(&dump, &pids, "autre-sink").0, None);
        let pids2: HashSet<i32> = [42].into_iter().collect();
        assert_eq!(parse_game_audio_streams(&dump, &pids2, "gshine-1").1, Vec::<(String, String, bool)>::new());
        let mut calls: Vec<(String, String)> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut mover = |serial: &str, sink: &str| {
            calls.push((serial.to_string(), sink.to_string()));
            true
        };
        let moved = route_game_audio_from_dump(&dump, &pids, "gshine-1", &mut seen, &mut mover);
        assert_eq!(moved, vec!["BM64Recompiled (flux 1236)".to_string()]);
        assert_eq!(calls, vec![("1236".to_string(), "1222".to_string())]);
        assert_eq!(seen, ["1236".to_string()].into_iter().collect::<HashSet<_>>());
        let mut calls2 = Vec::new();
        let mut mover2 = |s: &str, d: &str| {
            calls2.push((s.to_string(), d.to_string()));
            true
        };
        let moved2 = route_game_audio_from_dump(&dump, &pids, "inconnu", &mut HashSet::new(), &mut mover2);
        assert!(moved2.is_empty());
        assert!(calls2.is_empty());
    }

    #[test]
    fn audio_flatpak_utilise_le_pid_hote_pipewire() {
        // Flatpak (bubblewrap --unshare-pid) : application.process.id est le
        // PID dans le sandbox (55, pas un descendant de gamescope), tandis
        // que pipewire.sec.pid est le PID hôte (36620, descendant) : le flux
        // du flatpak doit être reconnu et redirigé vers le sink du jeu.
        let dump = vec![
            json!({"id": 145, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Sink", "node.name": "gshine-1", "object.serial": 1222}}}),
            json!({"id": 136, "type": "PipeWire:Interface:Client", "info": {"props": {"application.process.id": 55, "pipewire.sec.pid": 36620, "application.name": "VacuumTube"}}}),
            json!({"id": 152, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Stream/Output/Audio", "client.id": "136", "object.serial": 1240}}}),
        ];
        let pids: HashSet<i32> = [36620].into_iter().collect();
        let mut seen = HashSet::new();
        let mut moved_calls = Vec::new();
        let moved = route_game_audio_from_dump(&dump, &pids, "gshine-1", &mut seen, |s, d| {
            moved_calls.push((s.to_string(), d.to_string()));
            true
        });
        assert_eq!(moved, vec!["VacuumTube (flux 1240)".to_string()]);
        assert_eq!(moved_calls, vec![("1240".to_string(), "1222".to_string())]);
    }

    #[test]
    fn demute_flux_appli_une_seule_fois() {
        let dump = vec![json!({
            "id": 93,
            "type": "PipeWire:Interface:Node",
            "info": {
                "props": {
                    "media.class": "Stream/Output/Audio",
                    "window.x11.display": ":2",
                    "application.name": "VacuumTube",
                    "object.serial": 37984
                },
                "params": {"Props": [{"mute": true, "volume": 1.0}]}
            }
        })];
        let mut seen = HashSet::new();
        let mut calls = Vec::new();
        let out = unmute_app_streams_from_dump(&dump, ":2", &mut seen, |id| {
            calls.push(id.to_string());
            true
        });
        assert_eq!(calls, vec!["93".to_string()]);
        assert_eq!(out.len(), 1);
        // Deuxième passage : flux déjà vu, pas de démute (respecte un mute
        // volontaire de l'utilisateur en cours de lecture).
        let out2 = unmute_app_streams_from_dump(&dump, ":2", &mut seen, |id| {
            calls.push(id.to_string());
            true
        });
        assert!(out2.is_empty());
        assert_eq!(calls, vec!["93".to_string()]);
        // Un flux non muet n'est pas touché.
        let mut dump2 = dump.clone();
        dump2[0]["info"]["params"]["Props"][0]["mute"] = json!(false);
        let mut seen2 = HashSet::new();
        let mut calls2 = Vec::new();
        let out3 = unmute_app_streams_from_dump(&dump2, ":2", &mut seen2, |id| {
            calls2.push(id.to_string());
            true
        });
        assert!(out3.is_empty());
        assert!(calls2.is_empty());
        // Un flux d'un autre affichage X est ignoré.
        let mut seen3 = HashSet::new();
        let out4 = unmute_app_streams_from_dump(&dump, ":3", &mut seen3, |id| {
            calls.push(id.to_string());
            true
        });
        assert!(out4.is_empty());
    }

    #[test]
    fn motifs_detection_applis_existantes() {
        assert!(cmdline_matches_app(
            "app:gablue-tv",
            "/usr/bin/python3\0/usr/bin/tvqt\0--fullscreen"
        ));
        assert!(cmdline_matches_app(
            "app:gablue-tv",
            "gamescope\0--backend\0headless\0--\0/usr/bin/tvqt\0--fullscreen"
        ));
        assert!(cmdline_matches_app(
            "app:jellyfin",
            "/usr/bin/bwrap\0--args\076\0--\0jellyfin-desktop\0--tv\0--fullscreen"
        ));
        assert!(cmdline_matches_app(
            "app:youtube",
            "/usr/bin/flatpak\0run\0rocks.shy.VacuumTube\0--fullscreen"
        ));
        assert!(cmdline_matches_app(
            "app:youtube",
            "/app/bin/vacuumtube/vacuumtube\0--type=renderer\0--application-name=vacuumtube"
        ));
        assert!(!cmdline_matches_app(
            "app:gablue-tv",
            "/home/gab/.cache/opencode/cargo-target/release/gshine\0--bind\00.0.0.0\0--tls"
        ));
        assert!(!cmdline_matches_app(
            "app:youtube",
            "/home/gab/.cache/opencode/gshine/gwine-sans-ds2xbox/gwine\0/games/Castle of Illusion.wgp"
        ));
        assert!(!cmdline_matches_app("jeu", "/usr/bin/tvqt\0--fullscreen"));
        // Un shell dont le script (-c) mentionne le nom de l'appli ne doit
        // jamais être tué (faux positif fatal de l'ancienne sous-chaîne).
        assert!(!cmdline_matches_app(
            "app:jellyfin",
            "/bin/bash\0-c\0cat > /tmp/x.py <<EOF ... jellyfin-desktop ... EOF"
        ));
        assert!(!cmdline_matches_app(
            "app:youtube",
            "/usr/bin/python3\0/tmp/opencode/test_vacuumtube.py"
        ));
    }

    struct FakeOps {
        alive: HashSet<i32>,
        children: HashMap<i32, Vec<i32>>,
        cmdlines: HashMap<i32, String>,
        calls: Vec<(i32, i32)>,
        die_on_term: HashSet<i32>,
        root_check: Option<(i32, bool)>,
        release: HashMap<i32, (Vec<i32>, Vec<i32>)>,
        released: AtomicBool,
    }

    impl FakeOps {
        fn new(alive: &[i32], children: HashMap<i32, Vec<i32>>, cmdlines: HashMap<i32, String>, die_on_term: &[i32]) -> Self {
            Self {
                alive: alive.iter().copied().collect(),
                children,
                cmdlines,
                calls: Vec::new(),
                die_on_term: die_on_term.iter().copied().collect(),
                root_check: None,
                release: HashMap::new(),
                released: AtomicBool::new(false),
            }
        }
        fn sort_key(&self, pid: i32) -> i32 {
            pid
        }
    }

    impl ProcOps for FakeOps {
        fn descendants(&self, pid: i32) -> Vec<i32> {
            self.children.get(&pid).cloned().unwrap_or_default()
        }
        fn cmdline(&self, pid: i32) -> String {
            self.cmdlines.get(&pid).cloned().unwrap_or_default()
        }
        fn pid_alive(&self, pid: i32) -> bool {
            if self.alive.contains(&pid) {
                if let Some((kids, remove)) = self.release.get(&pid) {
                    if kids.iter().all(|k| !self.alive.contains(k)) {
                        return false;
                    }
                }
                return true;
            }
            false
        }
        fn kill(&self, pid: i32, sig: i32) -> bool {
            // &self pour l'interface : les tests n'utilisent que des ops mutables
            // via Cell ci-dessous en réalité ; remplacé par kill_mut_ref via interior.
            let _ = (pid, sig);
            false
        }
        fn getpgid(&self, _pid: i32) -> Option<i32> {
            None
        }
        fn killpg(&self, _pgid: i32, _sig: i32) {}
        fn kill_winedbg(&self) -> Vec<i32> {
            Vec::new()
        }
    }

    // Version mutable simple : on ne peut pas muter via &self dans FakeOps;
    // on utilise une structure avec RefCell pour enregistrer/alive.
    struct FakeOpsCell {
        alive: std::cell::RefCell<HashSet<i32>>,
        children: HashMap<i32, Vec<i32>>,
        cmdlines: HashMap<i32, String>,
        calls: Arc<std::sync::Mutex<Vec<(i32, i32)>>>,
        die_on_term: HashSet<i32>,
        root_violation: Arc<AtomicBool>,
        root_pid: Option<i32>,
        release: HashMap<i32, (Vec<i32>, Vec<i32>)>,
    }

    impl ProcOps for FakeOpsCell {
        fn descendants(&self, pid: i32) -> Vec<i32> {
            self.children.get(&pid).cloned().unwrap_or_default()
        }
        fn cmdline(&self, pid: i32) -> String {
            self.cmdlines.get(&pid).cloned().unwrap_or_default()
        }
        fn pid_alive(&self, pid: i32) -> bool {
            let mut alive = self.alive.borrow_mut();
            if let Some((kids, remove)) = self.release.get(&pid) {
                if alive.contains(&pid) && kids.iter().all(|k| !alive.contains(k)) {
                    alive.remove(&pid);
                    for r in remove {
                        alive.remove(r);
                    }
                    return false;
                }
            }
            alive.contains(&pid)
        }
        fn kill(&self, pid: i32, sig: i32) -> bool {
            self.calls.lock().unwrap().push((pid, sig));
            if let Some(root) = self.root_pid {
                if pid == root && sig == libc::SIGKILL {
                    let alive = self.alive.borrow();
                    if alive.iter().any(|&p| p != root) {
                        self.root_violation.store(true, AtomicOrdering::SeqCst);
                    }
                }
            }
            if sig == libc::SIGKILL || (sig == libc::SIGTERM && self.die_on_term.contains(&pid)) {
                self.alive.borrow_mut().remove(&pid);
            }
            true
        }
        fn getpgid(&self, _pid: i32) -> Option<i32> {
            None
        }
        fn killpg(&self, _pgid: i32, _sig: i32) {}
        fn kill_winedbg(&self) -> Vec<i32> {
            Vec::new()
        }
    }

    fn cmdline_map(pairs: &[(i32, &str)]) -> HashMap<i32, String> {
        pairs.iter().map(|(p, s)| (*p, s.to_string())).collect()
    }

    #[test]
    fn arret_wgp_sigkill_immediat_descendants_puis_racine() {
        let children = HashMap::from([(100, vec![10, 11, 12, 13]), (11, vec![12, 13])]);
        let cmds = cmdline_map(&[
            (100, "gamescope --backend headless -- gwine /tmp/Jeu.wgp"),
            (10, "Xwayland :2"),
            (11, "/usr/bin/gwine /tmp/Jeu.wgp"),
            (12, "bwrap --ro-bind / / -- wine"),
            (13, "wine game.exe"),
        ]);
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let violation = Arc::new(AtomicBool::new(false));
        let ops = FakeOpsCell {
            alive: std::cell::RefCell::new([100, 10, 11, 12, 13].into_iter().collect()),
            children,
            cmdlines: cmds,
            calls: calls.clone(),
            die_on_term: HashSet::new(),
            root_violation: violation.clone(),
            root_pid: Some(100),
            release: HashMap::new(),
        };
        let t0 = Instant::now();
        stop_game_run_with(100, Some("wgp"), 4.0, 2.0, &ops);
        assert!(t0.elapsed().as_secs_f64() < 0.5, "arrêt .wgp non immédiat");
        assert!(!violation.load(AtomicOrdering::SeqCst), "descendants encore vivants avant racine");
        let calls = calls.lock().unwrap();
        assert!(!calls.iter().any(|(_, sig)| *sig == libc::SIGTERM));
        assert!(calls.iter().any(|&(p, s)| p == 11 && s == libc::SIGKILL));
        assert!(calls.iter().any(|&(p, s)| p == 12 && s == libc::SIGKILL));
        assert!(calls.iter().any(|&(p, s)| p == 100 && s == libc::SIGKILL));
        let order: Vec<i32> = calls.iter().filter(|(_, s)| *s == libc::SIGKILL).map(|(p, _)| *p).collect();
        assert!(order.iter().position(|&p| p == 12) < order.iter().position(|&p| p == 11));
        assert!(order.iter().position(|&p| p == 11) < order.iter().position(|&p| p == 100));
        assert!(ops.alive.borrow().is_empty());
    }

    #[test]
    fn arret_lgp_children_sigkill_squashfuse_epargne() {
        let children = HashMap::from([(200, vec![20]), (20, vec![21, 22, 23])]);
        let cmds = cmdline_map(&[
            (200, "gamescope -- lgplaunch /tmp/Jeu.lgp"),
            (20, "/usr/bin/lgplaunch /tmp/Jeu.lgp"),
            (21, "python3 jeu.py"),
            (22, "squashfuse /tmp/lgpackmount /tmp/mnt"),
            (23, "sous-processus"),
        ]);
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let violation = Arc::new(AtomicBool::new(false));
        let ops = FakeOpsCell {
            alive: std::cell::RefCell::new([200, 20, 21, 22, 23].into_iter().collect()),
            children,
            cmdlines: cmds,
            calls: calls.clone(),
            die_on_term: [200].into_iter().collect(),
            root_violation: violation,
            root_pid: Some(200),
            release: HashMap::from([(20, (vec![21, 23], vec![22]))]),
        };
        stop_game_run_with(200, Some("lgp"), 0.2, 0.01, &ops);
        let calls = calls.lock().unwrap();
        assert!(calls.contains(&(21, libc::SIGKILL)));
        assert!(calls.contains(&(23, libc::SIGKILL)));
        assert!(!calls.iter().any(|(p, _)| *p == 22));
        assert!(!calls.iter().any(|&(p, s)| p == 20 && (s == libc::SIGTERM || s == libc::SIGKILL)));
        let idx_children: Vec<usize> = calls.iter().enumerate().filter(|(_, (p, _))| *p == 21 || *p == 23).map(|(i, _)| i).collect();
        let idx_root: Vec<usize> = calls.iter().enumerate().filter(|(_, (p, _))| *p == 200).map(|(i, _)| i).collect();
        assert!(!idx_children.is_empty() && !idx_root.is_empty());
        assert!(idx_children.iter().max().unwrap() < idx_root.iter().min().unwrap());
    }

    #[tokio::test]
    async fn poll_exit_detecte_fin_naturelle() {
        let mgr = make_mgr("exit", Settings::default());
        let child = tokio::process::Command::new("sh")
            .args(["-c", "exit 3"])
            .spawn()
            .unwrap();
        mgr.inner.lock().unwrap().proc = Some(child);
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut code = None;
        while Instant::now() < deadline {
            if let Some(c) = mgr.poll_exit() {
                code = Some(c);
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(code, Some(3));
        {
            let inner = mgr.inner.lock().unwrap();
            assert!(inner.proc.is_none());
            assert_eq!(inner.last_exit_code, Some(3));
        }
        assert!(mgr.poll_exit().is_none());
    }

    #[tokio::test]
    async fn lancement_concurrent_et_reglages_invalides_refuses() {
        let mgr = make_mgr("launch", Settings::default());
        mgr.launching.store(true, Ordering::SeqCst);
        let err = mgr
            .start(vec!["true".into()], None, json!({"name": "Autre", "kind": "cmd"}), None)
            .await
            .unwrap_err();
        assert!(err.contains("déjà en cours"), "{}", err);
        assert!(!mgr.launching.load(Ordering::SeqCst));
        let err = mgr
            .start(
                vec!["true".into()],
                None,
                json!({"name": "Autre", "kind": "cmd"}),
                Some(json!({"fps": 999})),
            )
            .await
            .unwrap_err();
        assert!(err.contains("fps"), "{}", err);
        assert!(!mgr.launching.load(Ordering::SeqCst));
        assert!(!mgr.running());
    }

    #[test]
    fn arret_cmd_arbre_descendants_puis_racine() {
        let children = HashMap::from([(300, vec![31, 32])]);
        let cmds = cmdline_map(&[(300, "gamescope -- sh -c jeu"), (31, "sh -c jeu"), (32, "python jeu")]);
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let ops = FakeOpsCell {
            alive: std::cell::RefCell::new([300, 31, 32].into_iter().collect()),
            children,
            cmdlines: cmds,
            calls: calls.clone(),
            die_on_term: [300, 31, 32].into_iter().collect(),
            root_violation: Arc::new(AtomicBool::new(false)),
            root_pid: Some(300),
            release: HashMap::new(),
        };
        stop_game_run_with(300, Some("cmd"), 4.0, 2.0, &ops);
        let calls = calls.lock().unwrap();
        let pids_term: Vec<i32> = calls.iter().filter(|(_, s)| *s == libc::SIGTERM).map(|(p, _)| *p).collect();
        assert_eq!(pids_term, vec![32, 31, 300]);
    }
}
