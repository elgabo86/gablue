mod auth;
mod gamelist;
mod gamepad;
mod input;
mod keycodes;
mod manager;
mod media;
mod server;
mod settings;
mod tray;
mod tunnel;
mod util;

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use serde_json::json;

use crate::auth::AuthManager;
use crate::gamepad::{GamepadSet, RumbleCallback};
use crate::manager::Manager;
use crate::media::LiveSource;
use crate::server::{build_router, AppState, SessionHub};
use crate::settings::Settings;
use crate::tunnel::TunnelManager;

fn resolve_password(args: &server::Args) -> Result<Option<String>, String> {
    if let Some(p) = &args.password {
        if p.is_empty() {
            return Err("--password ne peut pas être vide".to_string());
        }
        return Ok(Some(p.clone()));
    }
    if let Some(path) = &args.password_file {
        let text = fs::read_to_string(util::expand_tilde(path))
            .map_err(|e| format!("lecture du fichier mot de passe impossible: {}", e))?;
        let pw = text.trim_end_matches(['\r', '\n']).to_string();
        if pw.is_empty() {
            return Err(format!("fichier mot de passe vide: {}", path));
        }
        return Ok(Some(pw));
    }
    for name in ["GSHINE_PASSWORD", "LGPWEB_PASSWORD"] {
        if let Ok(v) = std::env::var(name) {
            if !v.is_empty() {
                return Ok(Some(v));
            }
        }
    }
    Ok(None)
}

fn resolve_idle_stop(args: &server::Args) -> Result<f64, String> {
    let raw = match args.idle_stop {
        Some(v) => v,
        None => match std::env::var("GSHINE_IDLE_STOP_SECONDS") {
            Ok(env) if !env.trim().is_empty() => env
                .trim()
                .parse::<f64>()
                .map_err(|_| "GSHINE_IDLE_STOP_SECONDS invalide".to_string())?,
            _ => 300.0,
        },
    };
    if !raw.is_finite() || raw < 0.0 {
        return Err("--idle-stop attend un nombre de secondes >= 0".to_string());
    }
    Ok(raw)
}

fn parse_args() -> Result<server::Args, String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    parse_args_from(argv)
}

fn parse_args_from(argv: Vec<String>) -> Result<server::Args, String> {
    let mut game = None;
    let mut cmd = None;
    let mut size = settings::DEFAULT_SIZE.to_string();
    let mut max_size = settings::DEFAULT_MAX_SIZE.to_string();
    let mut fps: u32 = settings::DEFAULT_FPS;
    let mut quality = settings::DEFAULT_QUALITY.to_string();
    let mut mangohud = false;
    let mut port: u16 = 8090;
    let mut bind = "127.0.0.1".to_string();
    let mut timeout: f64 = 30.0;
    let mut idle_stop: Option<f64> = None;
    let mut no_audio = false;
    let mut tls = false;
    let mut tls_cert: Option<String> = None;
    let mut tls_key: Option<String> = None;
    let mut no_tunnel = false;
    let mut tunnel_bin: Option<String> = None;
    let mut password: Option<String> = None;
    let mut password_file: Option<String> = None;
    let mut i = 0usize;
    let value_of = |argv: &Vec<String>, i: &mut usize, name: &str| -> Result<String, String> {
        *i += 1;
        argv.get(*i)
            .cloned()
            .ok_or_else(|| format!("{} attend une valeur", name))
    };
    while i < argv.len() {
        let arg = argv[i].as_str();
        match arg {
            "--game" => game = Some(value_of(&argv, &mut i, "--game")?),
            "--cmd" => cmd = Some(value_of(&argv, &mut i, "--cmd")?),
            "--size" => size = value_of(&argv, &mut i, "--size")?,
            "--max-size" => max_size = value_of(&argv, &mut i, "--max-size")?,
            "--fps" => {
                let v = value_of(&argv, &mut i, "--fps")?;
                fps = v.parse::<u32>().map_err(|_| "--fps attend un entier".to_string())?;
            }
            "--quality" => {
                let v = value_of(&argv, &mut i, "--quality")?;
                if !matches!(v.as_str(), "low" | "medium" | "high" | "veryhigh" | "auto") {
                    return Err(
                        "--quality attend low, medium, high, veryhigh ou auto".to_string()
                    );
                }
                quality = v;
            }
            "--mangohud" => mangohud = true,
            "--port" => {
                let v = value_of(&argv, &mut i, "--port")?;
                port = v.parse::<u16>().map_err(|_| "--port attend un entier".to_string())?;
            }
            "--bind" => bind = value_of(&argv, &mut i, "--bind")?,
            "--timeout" => {
                let v = value_of(&argv, &mut i, "--timeout")?;
                timeout = v.parse::<f64>().map_err(|_| "--timeout attend un nombre".to_string())?;
            }
            "--idle-stop" => {
                let v = value_of(&argv, &mut i, "--idle-stop")?;
                idle_stop = Some(
                    v.parse::<f64>()
                        .map_err(|_| "--idle-stop attend un nombre de secondes >= 0".to_string())?,
                );
            }
            "--no-audio" => no_audio = true,
            "--transport" => {
                let v = value_of(&argv, &mut i, "--transport")?;
                if v != "ws" {
                    return Err(
                        "transport WebRTC supprimé : Gshine utilise uniquement WS+WebCodecs (--transport ws)"
                            .to_string(),
                    );
                }
            }
            "--tls" => tls = true,
            "--tls-cert" => {
                tls = true;
                tls_cert = Some(value_of(&argv, &mut i, "--tls-cert")?);
            }
            "--tls-key" => {
                tls = true;
                tls_key = Some(value_of(&argv, &mut i, "--tls-key")?);
            }
            "--no-tunnel" => no_tunnel = true,
            "--tunnel-bin" => tunnel_bin = Some(value_of(&argv, &mut i, "--tunnel-bin")?),
            "--password" => password = Some(value_of(&argv, &mut i, "--password")?),
            "--password-file" => password_file = Some(value_of(&argv, &mut i, "--password-file")?),
            "-h" | "--help" => {
                println!("Gshine — hôte local (gamescope headless) pour jeux .lgp/.wgp dans un navigateur");
                println!("Usage : gshine [--game PAQUET | --cmd COMMANDE] [--size WxH] [--max-size WxH] [--fps N]");
                println!("  [--quality low|medium|high|veryhigh|auto] [--mangohud] [--port N] [--bind ADRESSE] [--timeout S]");
                println!("  [--idle-stop S] [--no-audio] [--tls] [--no-tunnel] [--tunnel-bin CHEMIN]");
                println!("  [--password MOT | --password-file FICHIER] (ou GSHINE_PASSWORD / LGPWEB_PASSWORD)");
                std::process::exit(0);
            }
            other => return Err(format!("option inconnue : {}", other)),
        }
        i += 1;
    }
    if game.is_some() && cmd.is_some() {
        return Err("--game et --cmd sont mutuellement exclusifs".to_string());
    }
    if password.is_some() && password_file.is_some() {
        return Err("--password et --password-file sont mutuellement exclusifs".to_string());
    }
    Ok(server::Args {
        game,
        cmd,
        size,
        max_size,
        fps,
        quality,
        mangohud,
        port,
        bind,
        timeout,
        idle_stop,
        no_audio,
        tls,
        tls_cert,
        tls_key,
        no_tunnel,
        tunnel_bin,
        password,
        password_file,
        web_dir: find_web_dir(),
    })
}

fn find_web_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("GSHINE_WEB_DIR") {
        let p = PathBuf::from(dir);
        if p.is_dir() {
            return p;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for cand in [
                dir.join("web"),
                dir.parent().map(|p| p.join("web")).unwrap_or_default(),
                dir.parent().map(|p| p.join("share/gshine/web")).unwrap_or_default(),
            ] {
                if !cand.as_os_str().is_empty() && cand.is_dir() {
                    return cand;
                }
            }
        }
    }
    // Dépôt source : le web local (compile-time CARGO_MANIFEST_DIR) doit
    // primer sur l'installation /usr/share/gshine/web, sinon un binaire de
    // développement lancé depuis le dépôt sert l'ancienne copie de l'image
    // (contrôleurs adaptatifs et client désynchronisés de src/).
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("web");
    if manifest.is_dir() {
        return manifest;
    }
    // Installation Gablue : assets web posés hors de /usr/bin par le paquet.
    let installed = PathBuf::from("/usr/share/gshine/web");
    if installed.is_dir() {
        return installed;
    }
    if let Ok(cwd) = std::env::current_dir() {
        let p = cwd.join("web");
        if p.is_dir() {
            return p;
        }
    }
    PathBuf::from("web")
}

fn ensure_tls_cert(cache: &Path, cert: &Option<String>, key: &Option<String>) -> Result<(PathBuf, PathBuf), String> {
    let cert_path = cert
        .as_ref()
        .map(|s| util::expand_tilde(s))
        .unwrap_or_else(|| cache.join("cert.pem"));
    let key_path = key
        .as_ref()
        .map(|s| util::expand_tilde(s))
        .unwrap_or_else(|| cache.join("key.pem"));
    if !cert_path.exists() || !key_path.exists() {
        fs::create_dir_all(cache).map_err(|e| format!("création cache: {}", e))?;
        let out = std::process::Command::new("openssl")
            .args([
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-keyout",
                key_path.to_string_lossy().as_ref(),
                "-out",
                cert_path.to_string_lossy().as_ref(),
                "-days",
                "365",
                "-subj",
                "/CN=Gshine",
                "-addext",
                "subjectAltName=DNS:localhost,IP:127.0.0.1",
            ])
            .output()
            .map_err(|e| format!("génération certificat TLS impossible: {}", e))?;
        if !out.status.success() {
            return Err(format!(
                "génération certificat TLS impossible: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600));
        util::log("TLS", &format!("certificat auto-signé généré dans {}", cache.display()));
    }
    Ok((cert_path, key_path))
}

async fn run() -> i32 {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Gshine: {}", e);
            return 2;
        }
    };
    util::log("APP", "Gshine — streaming de jeux local (serveur Rust, WS+WebCodecs)");
    if let Err(e) = util::parse_size(&args.size) {
        eprintln!("Gshine: --size attend WxH (ex: 1280x720): {}", e);
        return 2;
    }
    if let Err(e) = util::parse_size(&args.max_size) {
        eprintln!("Gshine: --max-size attend WxH (ex: 1920x1080): {}", e);
        return 2;
    }
    let password = match resolve_password(&args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Gshine: {}", e);
            return 2;
        }
    };
    let idle_stop_seconds = match resolve_idle_stop(&args) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("Gshine: {}", e);
            return 2;
        }
    };
    let cache_dir = util::cache_dir();
    let _ = fs::create_dir_all(&cache_dir);
    // Un mot de passe défini/retiré depuis le tray est persisté et prioritaire
    // sur le mot de passe CLI/env au démarrage suivant.
    let password = crate::auth::load_password_override(&cache_dir).unwrap_or(password);
    let auth = Arc::new(AuthManager::new(
        password,
        (12 * 3600) as i64,
        args.tls || args.tls_cert.is_some(),
        Some(cache_dir.join("auth-sessions.json")),
        Some(cache_dir.join("auth-link-token")),
    ));
    util::log(
        "AUTH",
        if auth.enabled() {
            "authentification active (mot de passe requis)"
        } else {
            "accès libre (aucun mot de passe)"
        },
    );
    let station = util::station_identity(&cache_dir);
    let hub = Arc::new(SessionHub::new());
    let hub_rumble = hub.clone();
    let rumble_cb: RumbleCallback = Arc::new(move |slot, strong, weak, duration| {
        hub_rumble.broadcast_json(&json!({
            "t": "rumble",
            "slot": slot,
            "strong": strong,
            "weak": weak,
            "duration": duration,
        }));
    });
    let gamepad_set = GamepadSet::new(rumble_cb);
    let live = Arc::new(LiveSource::new(!args.no_audio));
    let default_settings = Settings {
        fps: args.fps,
        size: args.size.clone(),
        max_size: args.max_size.clone(),
        quality: args.quality.clone(),
        mangohud: args.mangohud,
    };
    let manager = Manager::new(
        cache_dir.clone(),
        live.clone(),
        args.timeout,
        args.no_audio,
        default_settings,
    );
    let tunnel_url: Arc<RwLock<Option<String>>> = Arc::new(RwLock::new(None));
    let tunnel = Arc::new(TunnelManager::new(
        args.port,
        args.tls || args.tls_cert.is_some(),
        if auth.enabled() {
            auth.link_token.clone()
        } else {
            None
        },
        args.tunnel_bin.clone(),
        tunnel_url.clone(),
        tunnel::auto_tunnel_disabled(args.no_tunnel),
        Some(cache_dir.clone()),
    ));
    let state = Arc::new(AppState {
        cache_dir: cache_dir.clone(),
        web_dir: args.web_dir.clone(),
        auth: auth.clone(),
        station,
        live: live.clone(),
        manager: OnceLock::new(),
        gamepad: Mutex::new(gamepad_set),
        hub: hub.clone(),
        chat_history: Mutex::new(VecDeque::new()),
        chat_seq: AtomicU64::new(0),
        player_counter: AtomicU64::new(0),
        idle_stop_seconds,
        idle_abort: Mutex::new(None),
        tunnel_url: tunnel_url.clone(),
        tunnel: OnceLock::new(),
        port: args.port,
        bind: args.bind.clone(),
        tls: args.tls || args.tls_cert.is_some(),
        shutdown: tokio::sync::Notify::new(),
    });
    let _ = state.tunnel.set(tunnel.clone());
    let _ = state.manager.set(manager.clone());

    if args.game.is_some() || args.cmd.is_some() {
        match manager
            .launch_initial(args.cmd.as_deref(), args.game.as_deref())
            .await
        {
            Ok(info) => {
                util::log(
                    "GAME",
                    &format!(
                        "jeu initial lancé : {}",
                        info.get("name").and_then(|v| v.as_str()).unwrap_or("?")
                    ),
                );
                state.refresh_idle_stop();
            }
            Err(e) => {
                util::log("ERREUR", &e);
                manager.stop().await;
                state.gamepad.lock().unwrap().close();
                return 1;
            }
        }
    }

    // surveillance de la fin naturelle du jeu
    {
        let mgr = manager.clone();
        let weak = Arc::downgrade(&state);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(300)).await;
                if let Some(code) = mgr.poll_exit() {
                    util::log("GAME", &format!("gamescope terminé (code {})", code));
                    if let Some(st) = weak.upgrade() {
                        st.handle_natural_stop(code).await;
                    }
                }
            }
        });
    }

    // Tunnel public : aucune demande au démarrage par défaut. Cloudflare,
    // Pinggy et tunnl.gg ne démarrent que sur demande explicite (tray/page)
    // ou, pour Cloudflare seulement, si l'option persistante « Tunnel
    // Cloudflare au démarrage » est active ; --no-tunnel coupe tout.
    if tunnel::auto_tunnel_disabled(args.no_tunnel) {
        util::log(
            "TUNNEL",
            "tunnel public désactivé (--no-tunnel / GSHINE_NO_TUNNEL)",
        );
    }
    tunnel.init();

    tray::spawn_tray(state.clone());

    let router = build_router(state.clone());
    let addr_str = format!("{}:{}", args.bind, args.port);
    let listener = match tokio::net::TcpListener::bind(&addr_str).await {
        Ok(l) => l,
        Err(e) => {
            util::log("ERREUR", &format!("écoute {} impossible: {}", addr_str, e));
            tunnel.stop().await;
            manager.stop().await;
            state.gamepad.lock().unwrap().close();
            return 1;
        }
    };
    let scheme = if args.tls || args.tls_cert.is_some() {
        "https"
    } else {
        "http"
    };
    util::log(
        "WEB",
        &format!("interface prête : {}://{}:{}/ (ws /ws)", scheme, args.bind, args.port),
    );
    if args.bind == "0.0.0.0" || args.bind == "::" {
        util::log(
            "WEB",
            &format!("accès LAN : {}://<ip-de-la-machine>:{}/", scheme, args.port),
        );
    }
    util::log(
        "WEB",
        "liste des jeux : /api/games · état : /api/status · lancement navigateur via WS {t:\"launch\"}",
    );

    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let serve_task = if args.tls || args.tls_cert.is_some() {
        let (cert, key) = match ensure_tls_cert(&cache_dir, &args.tls_cert, &args.tls_key) {
            Ok(v) => v,
            Err(e) => {
                util::log("ERREUR", &e);
                tunnel.stop().await;
                manager.stop().await;
                state.gamepad.lock().unwrap().close();
                return 1;
            }
        };
        match axum_server::tls_rustls::RustlsConfig::from_pem_file(&cert, &key).await {
            Ok(tls_cfg) => {
                let handle = axum_server::Handle::new();
                let handle_shutdown = handle.clone();
                // Réutiliser le TcpListener déjà lié ci-dessus : bind_rustls
                // rouvrait un second socket sur le même port (EADDRINUSE) et
                // le serveur TLS ne démarrait jamais.
                let std_listener = match listener.into_std() {
                    Ok(l) => l,
                    Err(e) => {
                        util::log("ERREUR", &format!("listener TLS: {}", e));
                        tunnel.stop().await;
                        manager.stop().await;
                        state.gamepad.lock().unwrap().close();
                        return 1;
                    }
                };
                let _ = std_listener.set_nonblocking(true);
                tokio::spawn(async move {
                    let _ = stop_rx.await;
                    handle_shutdown.graceful_shutdown(Some(Duration::from_secs(3)));
                });
                let app = router.into_make_service_with_connect_info::<std::net::SocketAddr>();
                tokio::spawn(async move {
                    // TCP_NODELAY aussi en TLS : sans lui, Nagle retarde les
                    // petites trames WebSocket (audio Opus, contrôle, manette)
                    // et la fin des paquets vidéo (< MSS) jusqu'à l'ACK
                    // (jusqu'à ~40 ms sur tunnel/HTTPS).
                    let acceptor = axum_server::tls_rustls::RustlsAcceptor::new(tls_cfg)
                        .acceptor(axum_server::accept::NoDelayAcceptor::new());
                    let server = axum_server::from_tcp(std_listener)
                        .acceptor(acceptor)
                        .handle(handle);
                    if let Err(e) = server.serve(app).await {
                        util::log("WEB", &format!("serveur TLS arrêté : {}", e));
                    }
                })
            }
            Err(e) => {
                util::log("ERREUR", &format!("TLS indisponible: {}", e));
                tunnel.stop().await;
                manager.stop().await;
                state.gamepad.lock().unwrap().close();
                return 1;
            }
        }
    } else {
        let handle = tokio::spawn(async move {
            let app = router.into_make_service_with_connect_info::<std::net::SocketAddr>();
            use axum::serve::ListenerExt;
            let listener = listener.tap_io(|stream| {
                let _ = stream.set_nodelay(true);
            });
            if let Err(e) = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = stop_rx.await;
                })
                .await
            {
                util::log("WEB", &format!("serveur arrêté : {}", e));
            }
        });
        handle
    };

    let mut sigterm = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(s) => s,
        Err(_) => {
            let (s, _) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .map(|s| (s, ()))
                .unwrap_or_else(|_| {
                    let _ = 0;
                    panic!("signal")
                });
            s
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {},
        _ = sigterm.recv() => {},
        _ = state.shutdown.notified() => {},
    }

    util::log("CLEANUP", "arrêt en cours…");
    tunnel.stop().await;
    state.cancel_idle_stop();
    hub.close_sessions();
    let _ = stop_tx.send(());
    let _ = tokio::time::timeout(Duration::from_secs(4), serve_task).await;
    util::log("CLEANUP", "serveur web arrêté");
    manager.stop().await;
    live.shutdown();
    state.gamepad.lock().unwrap().close();
    util::log("CLEANUP", "manette virtuelle fermée");
    util::log("CLEANUP", "terminé");
    0
}

#[tokio::main]
async fn main() {
    let code = run().await;
    std::process::exit(code);
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::TEST_ENV_LOCK;

    #[test]
    fn parse_args_defauts_et_options() {
        let a = parse_args_from(vec![]).unwrap();
        assert!(a.game.is_none());
        assert!(a.cmd.is_none());
        assert_eq!(a.port, 8090);
        assert_eq!(a.fps, 60);
        assert_eq!(a.size, "1920x1080");
        assert_eq!(a.max_size, "1920x1080");
        assert_eq!(a.quality, "auto");
        assert!(!a.mangohud);
        assert!(!a.no_tunnel);
        assert!(!a.tls);
        assert!(!a.no_audio);
        let b = parse_args_from(vec![
            "--fps".into(), "60".into(),
            "--size".into(), "1920x1080".into(),
            "--max-size".into(), "2560x1440".into(),
            "--quality".into(), "high".into(),
            "--mangohud".into(),
            "--no-tunnel".into(),
            "--tunnel-bin".into(), "/opt/cloudflared".into(),
            "--transport".into(), "ws".into(),
        ]).unwrap();
        assert_eq!((b.fps, b.size.as_str(), b.max_size.as_str(), b.quality.as_str()), (60, "1920x1080", "2560x1440", "high"));
        assert!(b.mangohud);
        assert!(b.no_tunnel);
        assert_eq!(b.tunnel_bin.as_deref(), Some("/opt/cloudflared"));
        assert!(parse_args_from(vec!["--transport".into(), "turn".into()]).is_err());
        assert!(parse_args_from(vec!["--transport".into(), "webrtc".into()]).is_err());
        assert!(parse_args_from(vec!["--quality".into(), "ultra".into()]).is_err());
        assert!(parse_args_from(vec!["--game".into(), "a".into(), "--cmd".into(), "b".into()]).is_err());
        assert!(parse_args_from(vec!["--password".into(), "a".into(), "--password-file".into(), "/tmp/x".into()]).is_err());
        assert!(parse_args_from(vec!["--inconnu".into()]).is_err());
    }

    #[test]
    fn resolve_password_precedence_et_fichier() {
        let _lock = TEST_ENV_LOCK.lock().unwrap();
        let saved: Vec<_> = ["GSHINE_PASSWORD", "LGPWEB_PASSWORD"].iter().map(|n| (*n, std::env::var(n).ok())).collect();
        std::env::remove_var("GSHINE_PASSWORD");
        std::env::remove_var("LGPWEB_PASSWORD");
        let a = parse_args_from(vec![]).unwrap();
        assert_eq!(resolve_password(&a).unwrap(), None);
        std::env::set_var("LGPWEB_PASSWORD", "envpass");
        assert_eq!(resolve_password(&a).unwrap().as_deref(), Some("envpass"));
        std::env::set_var("GSHINE_PASSWORD", "nouveau");
        assert_eq!(resolve_password(&a).unwrap().as_deref(), Some("nouveau"));
        std::env::remove_var("GSHINE_PASSWORD");
        std::env::remove_var("LGPWEB_PASSWORD");
        let a_pw = parse_args_from(vec!["--password".into(), "secret".into()]).unwrap();
        assert_eq!(resolve_password(&a_pw).unwrap().as_deref(), Some("secret"));
        assert!(resolve_password(&parse_args_from(vec!["--password".into(), "".into()]).unwrap()).is_err());
        let dir = std::env::temp_dir().join(format!("gshine-pw-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let pfile = dir.join("pw");
        fs::write(&pfile, "fichierpass\n").unwrap();
        let a_file = parse_args_from(vec!["--password-file".into(), pfile.to_string_lossy().to_string()]).unwrap();
        assert_eq!(resolve_password(&a_file).unwrap().as_deref(), Some("fichierpass"));
        fs::write(&pfile, "\n").unwrap();
        assert!(resolve_password(&a_file).is_err());
        let missing = parse_args_from(vec!["--password-file".into(), "/chemin/inexistant".into()]).unwrap();
        assert!(resolve_password(&missing).is_err());
        let _ = fs::remove_dir_all(&dir);
        for (n, v) in saved {
            match v { Some(v) => std::env::set_var(n, v), None => std::env::remove_var(n) }
        }
    }

    #[test]
    fn test_resolve_idle_stop() {
        let _lock = TEST_ENV_LOCK.lock().unwrap();
        let saved = std::env::var("GSHINE_IDLE_STOP_SECONDS").ok();
        std::env::remove_var("GSHINE_IDLE_STOP_SECONDS");
        let a = parse_args_from(vec![]).unwrap();
        assert_eq!(resolve_idle_stop(&a).unwrap(), 300.0);
        assert_eq!(resolve_idle_stop(&parse_args_from(vec!["--idle-stop".into(), "12".into()]).unwrap()).unwrap(), 12.0);
        std::env::set_var("GSHINE_IDLE_STOP_SECONDS", "7.5");
        assert_eq!(resolve_idle_stop(&a).unwrap(), 7.5);
        std::env::set_var("GSHINE_IDLE_STOP_SECONDS", "");
        assert_eq!(resolve_idle_stop(&a).unwrap(), 300.0);
        std::env::remove_var("GSHINE_IDLE_STOP_SECONDS");
        for bad in ["-1", "nan", "inf"] {
            let args = parse_args_from(vec!["--idle-stop".into(), bad.into()]).unwrap();
            assert!(resolve_idle_stop(&args).is_err(), "{}", bad);
        }
        match saved { Some(v) => std::env::set_var("GSHINE_IDLE_STOP_SECONDS", v), None => std::env::remove_var("GSHINE_IDLE_STOP_SECONDS") }
    }
}
