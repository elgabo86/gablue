use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::util::{cache_dir, expand_tilde};

const DEFAULT_SKIP: &[&str] = &[
    "Prefixes",
    "drive_c",
    "dosdevices",
    "Content",
    "Saved",
    "Config",
    "Engine",
    "Binaries",
    "node_modules",
];
const DISK_DEPTH: usize = 4;
const DISK_BUDGET: usize = 4000;
const DISK_IGNORES: &[&str] = &[
    "node_modules",
    ".git",
    "lost+found",
    "$RECYCLE.BIN",
    "System Volume Information",
    ".Trash-1000",
    "proc",
    "sys",
    "dev",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Game {
    pub name: String,
    pub path: String,
    pub kind: String,
    pub mtime: f64,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub game_dirs: Vec<String>,
    pub scan_disks: bool,
    pub scan_depth: i64,
    pub scan_skip: Vec<String>,
    pub cache_dir: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            game_dirs: Vec::new(),
            scan_disks: false,
            scan_depth: 3,
            scan_skip: DEFAULT_SKIP.iter().map(|s| s.to_string()).collect(),
            cache_dir: "~/.local/share/glauncher".to_string(),
        }
    }
}

pub fn config_path() -> PathBuf {
    let base = env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var("HOME").unwrap_or_default()).join(".config"));
    base.join("glauncher").join("config.toml")
}

pub fn parse_config(text: &str) -> Config {
    let mut cfg = Config::default();
    let Ok(val) = toml::from_str::<toml::Value>(text) else {
        return cfg;
    };
    if let Some(arr) = val.get("game_dirs").and_then(|v| v.as_array()) {
        let dirs: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect();
        if dirs.len() == arr.len() {
            cfg.game_dirs = dirs;
        }
    }
    if let Some(b) = val.get("scan_disks").and_then(|v| v.as_bool()) {
        cfg.scan_disks = b;
    }
    if let Some(n) = val.get("scan_depth").and_then(|v| v.as_integer()) {
        cfg.scan_depth = n;
    }
    if let Some(arr) = val.get("scan_skip").and_then(|v| v.as_array()) {
        let skip: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect();
        if skip.len() == arr.len() {
            cfg.scan_skip = skip;
        }
    }
    if let Some(s) = val.get("cache_dir").and_then(|v| v.as_str()) {
        cfg.cache_dir = s.to_string();
    }
    cfg
}

pub fn load_config() -> Config {
    let path = config_path();
    match fs::read_to_string(&path) {
        Ok(text) => parse_config(&text),
        Err(_) => Config::default(),
    }
}

fn external_mounts_from(text: &str) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut points = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split(' ').collect();
        if fields.len() < 5 {
            continue;
        }
        let point = fields[4];
        if !(point.starts_with("/run/media/") || point.starts_with("/media/")) {
            continue;
        }
        if point.matches('/').count() < 4 {
            continue;
        }
        let p = PathBuf::from(point);
        if seen.insert(p.clone()) {
            points.push(p);
        }
    }
    points.sort();
    points
}

fn external_mounts() -> Vec<PathBuf> {
    let text = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    external_mounts_from(&text)
}

fn chercher(racine: &Path, profondeur: usize, budget: usize) -> Vec<PathBuf> {
    let mut trouves = Vec::new();
    let mut a_voir: Vec<(PathBuf, usize)> = vec![(racine.to_path_buf(), 0)];
    let mut visites = 0usize;
    while let Some((dossier, niveau)) = a_voir.pop() {
        if visites >= budget {
            break;
        }
        visites += 1;
        let Ok(entries) = fs::read_dir(&dossier) else {
            continue;
        };
        let mut contient = false;
        let mut sous_dossiers = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let file_type = match entry.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            if file_type.is_dir() {
                if niveau < profondeur && !DISK_IGNORES.contains(&name.as_str()) {
                    sous_dossiers.push((entry.path(), niveau + 1));
                }
            } else if name.ends_with(".lgp") || name.ends_with(".wgp") {
                contient = true;
            }
        }
        if contient {
            trouves.push(dossier);
        }
        a_voir.extend(sous_dossiers);
    }
    trouves.sort();
    trouves
}

fn disk_roots_with_mounts(cfg: &Config, mounts: &[PathBuf]) -> Vec<PathBuf> {
    let cache = expand_tilde(&cfg.cache_dir).join("disks.txt");
    let mut memo: Vec<(PathBuf, PathBuf)> = Vec::new();
    if let Ok(text) = fs::read_to_string(&cache) {
        for line in text.lines() {
            if let Some((m, r)) = line.split_once('\t') {
                let m = m.trim();
                let r = r.trim();
                if !m.is_empty() && !r.is_empty() {
                    memo.push((PathBuf::from(m), PathBuf::from(r)));
                }
            }
        }
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for mount in mounts {
        let mut connues: Vec<PathBuf> = memo
            .iter()
            .filter(|(m, r)| *m == *mount && r.is_dir())
            .map(|(_, r)| r.clone())
            .collect();
        if connues.is_empty() {
            connues = chercher(mount, DISK_DEPTH, DISK_BUDGET);
        }
        for root in connues {
            if !out.contains(&root) {
                out.push(root);
            }
        }
    }
    out.sort();
    out
}

fn scan_walk(
    root: &Path,
    games: &mut HashMap<String, Game>,
    visited: &mut HashSet<PathBuf>,
    depth_limit: Option<i64>,
    skip: &HashSet<String>,
) {
    let mut stack: Vec<(PathBuf, i64)> = vec![(root.to_path_buf(), 0)];
    while let Some((directory, depth)) = stack.pop() {
        let canonical = fs::canonicalize(&directory).unwrap_or_else(|_| directory.clone());
        if !visited.insert(canonical) {
            continue;
        }
        if !directory.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            let is_dir = if meta.file_type().is_symlink() {
                path.is_dir()
            } else {
                meta.is_dir()
            };
            if is_dir {
                if skip.contains(&name) {
                    continue;
                }
                if let Some(limit) = depth_limit {
                    if depth + 1 >= limit {
                        continue;
                    }
                }
                stack.push((path, depth + 1));
                continue;
            }
            if !path.is_file() {
                continue;
            }
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if ext != "lgp" && ext != "wgp" {
                continue;
            }
            let key = path.to_string_lossy().to_string();
            if !games.contains_key(&key) {
                let mtime = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs_f64())
                    .unwrap_or(0.0);
                let name = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| key.clone());
                games.insert(
                    key.clone(),
                    Game {
                        name,
                        path: key,
                        kind: ext,
                        mtime,
                    },
                );
            }
        }
    }
}

pub fn collect_games(cfg: &Config) -> Vec<Game> {
    let mounts = if cfg.scan_disks { external_mounts() } else { Vec::new() };
    collect_games_with_mounts(cfg, &mounts)
}

pub fn collect_games_with_mounts(cfg: &Config, mounts: &[PathBuf]) -> Vec<Game> {
    let mut roots: Vec<PathBuf> = cfg.game_dirs.iter().map(|d| expand_tilde(d)).collect();
    if cfg.scan_disks {
        roots.extend(disk_roots_with_mounts(cfg, mounts));
    }
    let depth_limit = if cfg.scan_depth > 0 {
        Some(cfg.scan_depth)
    } else {
        None
    };
    let skip: HashSet<String> = cfg.scan_skip.iter().cloned().collect();
    let mut games: HashMap<String, Game> = HashMap::new();
    let mut visited: HashSet<PathBuf> = HashSet::new();
    for root in roots {
        if root.is_dir() {
            scan_walk(&root, &mut games, &mut visited, depth_limit, &skip);
        }
    }
    let mut list: Vec<Game> = games.into_values().collect();
    list.sort_by(|a, b| {
        let am = -a.mtime;
        let bm = -b.mtime;
        am.partial_cmp(&bm)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.path.cmp(&b.path))
    });
    list
}

pub fn list_games() -> Vec<Game> {
    collect_games(&load_config())
}

/// Application lançable depuis la page Gshine (en plus des jeux .lgp/.wgp).
/// Commande fixe côté serveur : le client n'envoie qu'un identifiant `app:*`,
/// jamais une ligne de commande.
#[derive(Debug, Clone, Serialize)]
pub struct AppEntry {
    pub name: &'static str,
    pub path: &'static str,
    pub kind: &'static str,
    pub icon: &'static str,
}

pub fn list_apps() -> Vec<AppEntry> {
    vec![
        AppEntry {
            name: "Jellyfin",
            path: "app:jellyfin",
            kind: "app",
            icon: "/apps/jellyfin.svg",
        },
        AppEntry {
            name: "Gablue TV",
            path: "app:gablue-tv",
            kind: "app",
            icon: "/apps/gablue-tv.svg",
        },
        AppEntry {
            name: "YouTube",
            path: "app:youtube",
            kind: "app",
            icon: "/apps/youtube.svg",
        },
    ]
}

/// Commande de lancement d'une appli (sans GABLUE_ES_LAUNCH : killthemall,
/// réservé à ES-DE, ne doit pas tuer une appli lancée par Gshine).
pub fn app_command(path: &str) -> Option<Vec<String>> {
    let args: &[&str] = match path {
        "app:jellyfin" => &["flatpak", "run", "org.jellyfin.JellyfinDesktop", "--tv", "--fullscreen"],
        "app:gablue-tv" => &["/usr/bin/tvqt", "--fullscreen"],
        "app:youtube" => &["flatpak", "run", "rocks.shy.VacuumTube", "--fullscreen"],
        _ => return None,
    };
    Some(args.iter().map(|s| s.to_string()).collect())
}

/// Motifs de ligne de commande identifiant une appli déjà lancée (hors Gshine
/// ou instance orpheline d'un gamescope précédent). Avant de lancer une appli
/// dans Gshine, tout processus qui correspond est tué : ce sont des applis
/// mono-instance (tvqt/Qt, flatpaks) qui se contenteraient d'activer la
/// fenêtre existante puis quitteraient aussitôt dans gamescope.
pub fn app_process_patterns(path: &str) -> &'static [&'static str] {
    match path {
        "app:jellyfin" => &["org.jellyfin.JellyfinDesktop", "jellyfin-desktop"],
        "app:gablue-tv" => &["/usr/bin/tvqt", "tvqt"],
        "app:youtube" => &["rocks.shy.VacuumTube", "startvacuumtube", "vacuumtube"],
        _ => &[],
    }
}

pub fn list_games_value() -> Value {
    serde_json::json!({"games": list_games(), "apps": list_apps()})
}

pub fn slugify(name: &str) -> String {
    let mut slug = String::new();
    for ch in name.chars() {
        if ch.is_alphanumeric() {
            slug.extend(ch.to_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_string()
}

fn valid_icon(data: &[u8]) -> bool {
    data.len() >= 64 && data.starts_with(b"\x89PNG\r\n\x1a\n")
}

fn extract_pack_icon(pack: &Path) -> Option<Vec<u8>> {
    let mut child = Command::new("unsquashfs")
        .args(["-no-progress", "-cat"])
        .arg(pack)
        .arg(".icon.png")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = child.wait_with_output().ok()?;
                if !status.success() {
                    return None;
                }
                return if valid_icon(&out.stdout) {
                    Some(out.stdout)
                } else {
                    None
                };
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return None,
        }
    }
}

fn gablue_pack_icon(name: &str, cfg: &Config) -> Option<Vec<u8>> {
    let cache = expand_tilde(&cfg.cache_dir);
    let icon = cache
        .join("pack-icons")
        .join(format!("{}.png", slugify(name)));
    let data = fs::read(icon).ok()?;
    if valid_icon(&data) {
        Some(data)
    } else {
        None
    }
}

pub fn game_icon(pack_path: &str) -> Option<Vec<u8>> {
    let icon_cache = cache_dir();
    let cfg = load_config();
    game_icon_inner(pack_path, &icon_cache, &cfg)
}

fn game_icon_inner(pack_path: &str, cache_base: &Path, cfg: &Config) -> Option<Vec<u8>> {
    let path = Path::new(pack_path);
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if ext != "lgp" && ext != "wgp" {
        return None;
    }
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let slug = {
        let s = slugify(&stem);
        if s.is_empty() {
            "jeu".to_string()
        } else {
            s
        }
    };
    let mut hasher = Sha1::new();
    hasher.update(pack_path.as_bytes());
    let digest = format!("{:x}", hasher.finalize());
    let digest = &digest[..16];
    let icon_dir = cache_base.join("game-icons");
    let base = format!("{}-{}-{}", slug, digest, mtime_ns);
    let cached = icon_dir.join(format!("{}.png", base));
    let missed = icon_dir.join(format!("{}.miss", base));
    if let Ok(data) = fs::read(&cached) {
        if valid_icon(&data) {
            return Some(data);
        }
    }
    if missed.is_file() {
        return None;
    }
    let mut data = extract_pack_icon(path);
    if data.is_none() {
        data = gablue_pack_icon(&stem, cfg);
    }
    let _ = fs::create_dir_all(&icon_dir);
    match &data {
        Some(d) => {
            let tmp = icon_dir.join(format!("{}.png.tmp", base));
            if fs::write(&tmp, d).is_ok() {
                let _ = fs::rename(&tmp, &cached);
                let _ = fs::remove_file(&missed);
            }
        }
        None => {
            let _ = fs::write(&missed, b"");
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::TEST_ENV_LOCK;
    use std::os::unix::fs::PermissionsExt;

    fn temp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "gshine-games-{}-{}-{}",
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
    fn applis_listees_et_commandes() {
        let apps = list_apps();
        let names: Vec<&str> = apps.iter().map(|a| a.name).collect();
        assert_eq!(names, vec!["Jellyfin", "Gablue TV", "YouTube"]);
        assert!(apps.iter().all(|a| a.kind == "app" && a.path.starts_with("app:")));
        assert!(list_games_value().get("apps").and_then(|v| v.as_array()).map(|a| a.len()) == Some(3));
        let jelly = app_command("app:jellyfin").unwrap();
        assert_eq!(jelly[0], "flatpak");
        assert!(jelly.contains(&"org.jellyfin.JellyfinDesktop".to_string()));
        let tv = app_command("app:gablue-tv").unwrap();
        assert_eq!(tv, vec!["/usr/bin/tvqt".to_string(), "--fullscreen".to_string()]);
        let yt = app_command("app:youtube").unwrap();
        assert!(yt.contains(&"rocks.shy.VacuumTube".to_string()));
        assert!(app_command("app:inconnue").is_none());
        assert!(app_command("/usr/bin/rm").is_none());
    }

    #[test]
    fn config_defauts_et_parse() {
        let cfg = parse_config("");
        assert!(cfg.game_dirs.is_empty());
        assert!(!cfg.scan_disks);
        assert_eq!(cfg.scan_depth, 3);
        assert!(cfg.scan_skip.iter().any(|s| s == "drive_c"));
        assert!(collect_games_with_mounts(&cfg, &[]).is_empty());
        let cfg = parse_config("game_dirs = [\"~/Jeux\"]\nscan_disks = true\n");
        assert_eq!(cfg.game_dirs, vec!["~/Jeux"]);
        assert!(cfg.scan_disks);
        assert_eq!(cfg.scan_depth, 3);
        let bad = parse_config("ceci n'est pas du toml [");
        assert!(bad.game_dirs.is_empty());
        assert!(!bad.scan_disks);
    }

    fn fixture(tag: &str) -> (PathBuf, PathBuf, Config) {
        let root = temp_dir(tag);
        let games = root.join("Jeux");
        fs::create_dir_all(games.join("sub")).unwrap();
        fs::write(games.join("a.lgp"), b"x").unwrap();
        fs::write(games.join("sub").join("b.WGP"), b"x").unwrap();
        fs::create_dir_all(games.join("l1").join("l2").join("l3")).unwrap();
        fs::write(games.join("l1").join("l2").join("deep.lgp"), b"x").unwrap();
        fs::write(games.join("l1").join("l2").join("l3").join("trop.lgp"), b"x").unwrap();
        fs::create_dir_all(games.join("drive_c")).unwrap();
        fs::write(games.join("drive_c").join("ignore.wgp"), b"x").unwrap();
        fs::create_dir_all(games.join(".cache")).unwrap();
        fs::write(games.join(".cache").join("hidden.wgp"), b"x").unwrap();
        fs::write(games.join(".hidden.wgp"), b"x").unwrap();
        let cfg = Config {
            game_dirs: vec![games.to_string_lossy().to_string(), games.to_string_lossy().to_string()],
            scan_disks: false,
            ..Config::default()
        };
        (root, games, cfg)
    }

    #[test]
    fn scan_dossiers_configurees_et_tri() {
        let (root, games, cfg) = fixture("scan");
        let list = collect_games_with_mounts(&cfg, &[]);
        let mut names: Vec<String> = list.iter().map(|g| g.name.clone()).collect();
        names.sort();
        assert_eq!(names, vec!["a", "b", "deep"]);
        let kinds: HashMap<String, String> = list.iter().map(|g| (g.name.clone(), g.kind.clone())).collect();
        assert_eq!(kinds.get("a").map(String::as_str), Some("lgp"));
        assert_eq!(kinds.get("b").map(String::as_str), Some("wgp"));
        assert!(list.iter().all(|g| !g.path.contains("ignore") && !g.path.contains("hidden") && !g.path.contains("trop")));
        let a = games.join("a.lgp");
        let b = games.join("sub").join("b.WGP");
        let deep = games.join("l1").join("l2").join("deep.lgp");
        set_mtime(&a, 1000);
        set_mtime(&deep, 2000);
        set_mtime(&b, 3000);
        let list = collect_games_with_mounts(&cfg, &[]);
        assert_eq!(list.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), vec!["b", "deep", "a"]);
        assert_eq!(list.iter().map(|g| g.mtime).collect::<Vec<_>>(), vec![3000.0, 2000.0, 1000.0]);
        let _ = fs::remove_dir_all(&root);
    }

    fn set_mtime(p: &Path, secs: u64) {
        let c_path = std::ffi::CString::new(p.to_string_lossy().as_bytes()).unwrap();
        let times = [
            libc::timeval { tv_sec: secs as libc::time_t, tv_usec: 0 },
            libc::timeval { tv_sec: secs as libc::time_t, tv_usec: 0 },
        ];
        unsafe {
            libc::utimes(c_path.as_ptr(), times.as_ptr());
        }
    }

    #[test]
    fn scan_disques_et_mountinfo() {
        let root = temp_dir("disks");
        let disk_root = root.join("disque");
        fs::create_dir_all(disk_root.join("home00").join("gab").join("Games")).unwrap();
        fs::write(disk_root.join("home00").join("gab").join("Games").join("disk.wgp"), b"x").unwrap();
        let cfg_off = Config {
            game_dirs: vec![],
            scan_disks: false,
            cache_dir: root.join("cache").to_string_lossy().to_string(),
            ..Config::default()
        };
        let list = collect_games_with_mounts(&cfg_off, &[disk_root.clone()]);
        assert!(list.is_empty());
        let cache = root.join("cache");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("disks.txt"), format!("{}\t{}\n", disk_root.display(), disk_root.join("home00/gab/Games").display())).unwrap();
        let cfg_on = Config {
            game_dirs: vec![],
            scan_disks: true,
            cache_dir: cache.to_string_lossy().to_string(),
            ..Config::default()
        };
        let list = collect_games_with_mounts(&cfg_on, &[disk_root.clone()]);
        assert_eq!(list.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), vec!["disk"]);
        assert_eq!(list[0].kind, "wgp");
        // sans cache : recherche bornée, ignore node_modules
        let disk2 = root.join("disque2");
        fs::create_dir_all(disk2.join("home00").join("gab").join("Games")).unwrap();
        fs::write(disk2.join("home00").join("gab").join("Games").join("trouve.lgp"), b"x").unwrap();
        fs::create_dir_all(disk2.join("node_modules").join("pkg")).unwrap();
        fs::write(disk2.join("node_modules").join("pkg").join("faux.lgp"), b"x").unwrap();
        let cfg2 = Config {
            game_dirs: vec![],
            scan_disks: true,
            cache_dir: root.join("cache_vide").to_string_lossy().to_string(),
            ..Config::default()
        };
        let list = collect_games_with_mounts(&cfg2, &[disk2]);
        assert_eq!(list.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), vec!["trouve"]);
        let mountinfo = "\
1 0 8:1 / / rw - ext4 /dev/sda1 rw
2 1 8:2 / /run/media/gab/t5 rw - ext4 /dev/sdb1 rw
3 1 8:3 / /media/gab/usb rw - exfat /dev/sdc1 rw
4 1 8:4 / /run/media/gab rw - tmpfs tmpfs rw
";
        let mounts = external_mounts_from(mountinfo);
        assert_eq!(
            mounts.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>(),
            vec!["/run/media/gab/t5".to_string()]
        );
        let _ = fs::remove_dir_all(&root);
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";

    #[test]
    fn slugify_et_icones() {
        assert_eq!(slugify("Skyward Odyssey"), "skyward-odyssey");
        assert_eq!(slugify("  Conker's BFD!! "), "conker-s-bfd");
        assert_eq!(slugify("Pokémon Écarlate"), "pokémon-écarlate");
        let root = temp_dir("icons");
        let pack = root.join("Skyward Odyssey.lgp");
        fs::write(&pack, b"paquet").unwrap();
        let glaucache = root.join("glauncher");
        let icons = glaucache.join("pack-icons");
        fs::create_dir_all(&icons).unwrap();
        fs::write(icons.join("skyward-odyssey.png"), PNG).unwrap();
        let cfg = Config { cache_dir: glaucache.to_string_lossy().to_string(), ..Config::default() };
        let cache_base = root.join("cache");
        let data = game_icon_inner(pack.to_string_lossy().as_ref(), &cache_base, &cfg);
        assert_eq!(data.as_deref(), Some(PNG));
        assert!(!fs::read_dir(cache_base.join("game-icons")).unwrap().next().is_none());
        let again = game_icon_inner(pack.to_string_lossy().as_ref(), &cache_base, &cfg);
        assert_eq!(again.as_deref(), Some(PNG));
        assert!(game_icon_inner("/tmp/pas_un_paquet.txt", &cache_base, &cfg).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn extraction_unsquashfs_et_marqueur_miss() {
        let _lock = TEST_ENV_LOCK.lock().unwrap();
        let root = temp_dir("unsq");
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let counter = root.join("appels.txt");
        let script = bin.join("unsquashfs");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\necho x >> {}\ncase \"$*\" in\n  *avec.lgp*) printf '\\211PNG\\r\\n\\032\\n' ; head -c 80 /dev/zero ;;\n  *) exit 1 ;;\nesac\n",
                counter.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let avec = root.join("avec.lgp");
        let sans = root.join("sans.wgp");
        fs::write(&avec, b"x").unwrap();
        fs::write(&sans, b"x").unwrap();
        let old_path = std::env::var("PATH").ok();
        std::env::set_var("PATH", format!("{}:{}", bin.display(), old_path.clone().unwrap_or_default()));
        let cfg = Config { cache_dir: root.join("glaucache").to_string_lossy().to_string(), ..Config::default() };
        let cache_base = root.join("cache");
        let data = game_icon_inner(avec.to_string_lossy().as_ref(), &cache_base, &cfg);
        assert!(valid_icon(data.as_deref().unwrap_or(&[])));
        assert!(game_icon_inner(sans.to_string_lossy().as_ref(), &cache_base, &cfg).is_none());
        let avant = fs::read_to_string(&counter).unwrap().matches('x').count();
        assert!(game_icon_inner(sans.to_string_lossy().as_ref(), &cache_base, &cfg).is_none());
        assert_eq!(fs::read_to_string(&counter).unwrap().matches('x').count(), avant);
        match old_path { Some(v) => std::env::set_var("PATH", v), None => std::env::remove_var("PATH") }
        let _ = fs::remove_dir_all(&root);
    }
}
