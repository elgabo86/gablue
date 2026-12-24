use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use ksni::menu::StandardItem;
use ksni::TrayMethods;

use crate::auth::save_password_override;
use crate::server::AppState;
use crate::tunnel::{provider_label, TunnelStatus};
use crate::util::{copy_to_clipboard, log, open_in_browser};

pub struct GshineTray {
    pub state: Arc<AppState>,
    pub local_ip: Option<String>,
    pub tailscale_ip: Option<String>,
}

/// Rubis bleu brillant style Zelda (rupee), 64x64 RGBA non prémultiplié.
/// Source vectorielle : assets/gshine-ruby.svg ; PNG réutilisable comme
/// icône de bureau : assets/gshine-ruby-*.png.
const TRAY_ICON_SIZE: usize = 64;
const TRAY_ICON_RGBA: &[u8] = include_bytes!("../assets/gshine-ruby-64.rgba");

fn make_icon() -> ksni::Icon {
    let size = TRAY_ICON_SIZE;
    let mut data = Vec::with_capacity(size * size * 4);
    for px in TRAY_ICON_RGBA.chunks_exact(4) {
        // ARGB32 network byte order : A, R, G, B (entrée RGBA)
        data.push(px[3]);
        data.push(px[0]);
        data.push(px[1]);
        data.push(px[2]);
    }
    ksni::Icon {
        width: size as i32,
        height: size as i32,
        data,
    }
}

fn tray_switch(tray: &mut GshineTray, provider: &str) {
    let Some(mgr) = tray.state.tunnel.get() else {
        log("TRAY", "gestionnaire de tunnel indisponible");
        return;
    };
    match mgr.request_provider(provider, true) {
        Ok(()) => log(
            "TRAY",
            &format!(
                "bascule vers {} demandée (confirmation explicite)",
                provider_label(provider)
            ),
        ),
        Err(e) => log(
            "TRAY",
            &format!("bascule vers {} impossible : {}", provider_label(provider), e),
        ),
    }
}

fn tray_restart(tray: &mut GshineTray) {
    let Some(mgr) = tray.state.tunnel.get() else {
        log("TRAY", "gestionnaire de tunnel indisponible");
        return;
    };
    match mgr.restart_current(true) {
        Ok(()) => log("TRAY", "relance d'un nouveau tunnel demandée depuis le tray"),
        Err(e) => log("TRAY", &format!("relance du tunnel impossible : {}", e)),
    }
}

fn tray_request_cloudflare(tray: &mut GshineTray) {
    let Some(mgr) = tray.state.tunnel.get() else {
        log("TRAY", "gestionnaire de tunnel indisponible");
        return;
    };
    match mgr.request_provider("cloudflare", true) {
        Ok(()) => log("TRAY", "demande de tunnel Cloudflare depuis le tray"),
        Err(e) => log("TRAY", &format!("demande de tunnel Cloudflare impossible : {}", e)),
    }
}

fn prompt_password_dialog() -> Result<Option<String>, String> {
    let prompt = "Nouveau mot de passe Gshine (laisser vide pour annuler) :";
    let attempts: [(&str, Vec<&str>); 3] = [
        ("kdialog", vec!["--title", "Gshine", "--password", prompt]),
        ("zenity", vec!["--password", "--title=Gshine"]),
        ("yad", vec!["--password", "--title=Gshine"]),
    ];
    for (bin, args) in attempts {
        if crate::util::find_in_path(bin).is_none() {
            continue;
        }
        let out = Command::new(bin).args(&args).output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            // Annulation (kdialog/zenity code 1) = pas de changement.
            return Ok(None);
        }
        let pw = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return Ok(if pw.is_empty() { None } else { Some(pw) });
    }
    Err("aucun dialogue disponible (kdialog/zenity/yad introuvable)".to_string())
}

fn tray_set_password(tray: &mut GshineTray) {
    let state = tray.state.clone();
    let current = state.auth.enabled();
    std::thread::spawn(move || {
        match prompt_password_dialog() {
            Ok(Some(pw)) => {
                state.auth.set_password(Some(pw.clone()));
                let saved = save_password_override(&state.cache_dir, Some(&pw));
                log(
                    "TRAY",
                    if current {
                        "mot de passe changé depuis le tray (sessions invalidées)"
                    } else {
                        "mot de passe défini depuis le tray (authentification activée)"
                    },
                );
                if let Err(e) = saved {
                    log("TRAY", &format!("persistance du mot de passe impossible : {}", e));
                }
            }
            Ok(None) => log("TRAY", "définition du mot de passe annulée"),
            Err(e) => log("TRAY", &format!("dialogue mot de passe impossible : {}", e)),
        }
    });
}

fn tray_remove_password(tray: &mut GshineTray) {
    let state = tray.state.clone();
    if !state.auth.enabled() {
        return;
    }
    std::thread::spawn(move || {
        state.auth.set_password(None);
        let saved = save_password_override(&state.cache_dir, None);
        log(
            "TRAY",
            "mot de passe retiré depuis le tray — accès libre (sessions invalidées)",
        );
        if let Err(e) = saved {
            log("TRAY", &format!("persistance du retrait impossible : {}", e));
        }
    });
}

fn tunnel_failure_reason(detail: Option<&str>) -> String {
    let d = detail.unwrap_or("").trim();
    if d.is_empty() {
        return "raison inconnue".to_string();
    }
    let low = d.to_lowercase();
    if low.contains("dns public non publié") || low.contains("dns public de") {
        return "DNS public non publié".to_string();
    }
    if low.contains("status 429")
        || low.contains("error code: 1015")
        || low.contains("too many requests")
        || low.contains("limite de création")
    {
        return "limite Cloudflare (quota 429/1015)".to_string();
    }
    let first = d.split(" — ").next().unwrap_or(d).trim();
    if first.chars().count() > 80 {
        format!("{}…", first.chars().take(80).collect::<String>())
    } else {
        first.to_string()
    }
}

fn tunnel_notification(snapshot: &TunnelStatus) -> Option<(String, String)> {
    if snapshot.provider == "none" || matches!(snapshot.state.as_str(), "disabled" | "idle" | "stopped") {
        return None;
    }
    let label = provider_label(&snapshot.provider);
    let fallback = snapshot.provider == "pinggy" || snapshot.provider == "tunnl";
    let body = match snapshot.state.as_str() {
        "starting" => {
            if fallback {
                format!("Bascule vers {}…", label)
            } else {
                "Demande de tunnel Cloudflare en cours…".to_string()
            }
        }
        "active" => {
            if fallback {
                format!("Relais {} actif — lien copié dans le presse-papiers.", label)
            } else {
                "Tunnel Cloudflare actif — lien copié dans le presse-papiers.".to_string()
            }
        }
        "rate_limited" => {
            "Cloudflare limité (429) — choisir Pinggy/tunnl.gg dans le tray.".to_string()
        }
        "failed" => {
            if fallback {
                format!("Relais {} indisponible — nouvel essai en cours.", label)
            } else {
                format!(
                    "Tunnel Cloudflare en échec — {}. Choisir un relais dans le tray.",
                    tunnel_failure_reason(snapshot.detail.as_deref())
                )
            }
        }
        _ => return None,
    };
    Some(("Gshine — tunnel".to_string(), body))
}

fn tray_tunnel_key(state: &AppState) -> String {
    let snapshot = state
        .tunnel
        .get()
        .map(|m| m.status_snapshot())
        .unwrap_or_else(TunnelStatus::default);
    format!(
        "{}|{}|{}|{}",
        snapshot.provider,
        snapshot.state,
        snapshot.url.unwrap_or_default(),
        snapshot.detail.unwrap_or_default()
    )
}

fn tray_state_key(state: &AppState) -> String {
    let (running, game) = match state.manager.get() {
        Some(mgr) => {
            let st = mgr.status();
            let running = st.get("running").and_then(|v| v.as_bool()).unwrap_or(false);
            let game = st
                .get("game")
                .and_then(|v| v.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            (running, game)
        }
        None => (false, String::new()),
    };
    format!(
        "{}|{}|{}|{}|{}",
        running,
        game,
        tray_tunnel_key(state),
        state.hub.count(),
        state.auth.enabled()
    )
}

impl GshineTray {
    fn tunnel_snapshot(&self) -> TunnelStatus {
        self.state
            .tunnel
            .get()
            .map(|m| m.status_snapshot())
            .unwrap_or_else(TunnelStatus::default)
    }

    fn state_summary(&self) -> String {
        if let Some(mgr) = self.state.manager.get() {
            let st = mgr.status();
            if st.get("running").and_then(|v| v.as_bool()).unwrap_or(false) {
                let name = st
                    .get("game")
                    .and_then(|v| v.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("Jeu");
                return format!("en jeu : {}", name);
            }
        }
        "prêt (aucun jeu)".to_string()
    }

    fn tooltip_description(&self) -> String {
        let snapshot = self.tunnel_snapshot();
        let tunnel_text = if snapshot.provider == "none" || snapshot.state == "disabled" {
            "désactivé".to_string()
        } else if snapshot.state == "idle" {
            "inactif (aucune demande)".to_string()
        } else {
            let provider = if snapshot.provider == "none" {
                "cloudflare"
            } else {
                snapshot.provider.as_str()
            };
            let state = match snapshot.state.as_str() {
                "active" => "actif",
                "starting" => "démarrage",
                "idle" => "inactif (aucune demande)",
                "rate_limited" => "échec (limite quota)",
                "failed" => "échec",
                other => other,
            };
            format!("{} ({})", provider_label(provider), state)
        };
        let mut desc = format!(
            "État : {}\nTunnel : {}\nMot de passe : {}\nSpectateurs : {}",
            self.state_summary(),
            tunnel_text,
            if self.state.auth.enabled() {
                "requis"
            } else {
                "aucun (accès libre)"
            },
            self.state.hub.count()
        );
        if matches!(snapshot.state.as_str(), "failed" | "rate_limited") {
            desc.push_str(&format!(
                "\nDétail : {}",
                tunnel_failure_reason(snapshot.detail.as_deref())
            ));
        }
        if let Some(url) = snapshot.url {
            desc.push_str(&format!("\nLien : {}", url));
        }
        desc
    }

    fn open_url(&self) -> String {
        if let Some(url) = self
            .state
            .tunnel_url
            .read()
            .ok()
            .and_then(|guard| guard.clone())
        {
            return url;
        }
        let scheme = if self.state.tls { "https" } else { "http" };
        let host = match self.state.bind.as_str() {
            "" | "0.0.0.0" | "::" => "127.0.0.1".to_string(),
            "::1" => "[::1]".to_string(),
            other => other.to_string(),
        };
        format!("{}://{}:{}/", scheme, host, self.state.port)
    }
}

impl ksni::Tray for GshineTray {
    fn id(&self) -> String {
        "gshine".to_string()
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        let url = self.open_url();
        std::thread::spawn(move || {
            let (ok, tool) = open_in_browser(&url);
            if ok {
                log(
                    "TRAY",
                    &format!("navigateur ouvert ({}) : {}", tool.unwrap_or_default(), url),
                );
            } else {
                log("TRAY", &format!("ouverture du navigateur impossible : {}", url));
            }
        });
    }
    fn title(&self) -> String {
        let base = format!("Gshine — {}", self.state_summary());
        let snapshot = self.tunnel_snapshot();
        if snapshot.provider == "cloudflare"
            && matches!(snapshot.state.as_str(), "failed" | "rate_limited")
        {
            format!("{} · tunnel Cloudflare en échec", base)
        } else {
            base
        }
    }
    fn status(&self) -> ksni::Status {
        let snapshot = self.tunnel_snapshot();
        if snapshot.provider == "cloudflare"
            && matches!(snapshot.state.as_str(), "failed" | "rate_limited")
        {
            ksni::Status::NeedsAttention
        } else {
            ksni::Status::Active
        }
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        let snapshot = self.tunnel_snapshot();
        let title = if snapshot.provider == "cloudflare"
            && matches!(snapshot.state.as_str(), "failed" | "rate_limited")
        {
            "Gshine — tunnel Cloudflare en échec".to_string()
        } else {
            "Gshine".to_string()
        };
        ksni::ToolTip {
            icon_name: self.icon_name(),
            icon_pixmap: self.icon_pixmap(),
            title,
            description: self.tooltip_description(),
        }
    }
    fn icon_name(&self) -> String {
        // Nom de thème (hicolor) : KDE privilégie IconName à IconPixmap ;
        // « input-gaming » affichait donc l'icône manette du thème.
        "gshine".to_string()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![make_icon()]
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        let scheme = if self.state.tls { "https" } else { "http" };
        let local_url = self
            .local_ip
            .as_ref()
            .map(|ip| format!("{}://{}:{}/", scheme, ip, self.state.port));
        let snapshot = self.tunnel_snapshot();
        let provider = if snapshot.provider == "none" {
            "cloudflare".to_string()
        } else {
            snapshot.provider.clone()
        };
        let provider_lbl = provider_label(&provider);
        let cf_available = self
            .state
            .tunnel_url
            .read()
            .ok()
            .and_then(|guard| guard.clone())
            .is_some();
        let mut items: Vec<ksni::MenuItem<Self>> = Vec::new();
        let status_line = if snapshot.provider == "none" || snapshot.state == "disabled" {
            "Tunnel public : désactivé".to_string()
        } else {
            match snapshot.state.as_str() {
                "active" => format!("Tunnel {} : actif", provider_lbl),
                "starting" => format!("Tunnel {} : demande en cours…", provider_lbl),
                "idle" => "Tunnel public : inactif (aucune demande)".to_string(),
                "failed" | "rate_limited" => format!(
                    "Tunnel {} : échec — {}",
                    provider_lbl,
                    tunnel_failure_reason(snapshot.detail.as_deref())
                ),
                other => format!("Tunnel {} : {}", provider_lbl, other),
            }
        };
        items.push(
            StandardItem {
                label: status_line,
                enabled: false,
                ..Default::default()
            }
            .into(),
        );
        items.push(ksni::MenuItem::Separator);
        items.push(
            StandardItem {
                label: if cf_available {
                    format!("Copier le lien {}", provider_lbl)
                } else if snapshot.state == "idle" || snapshot.provider == "none" {
                    "Copier le lien (indisponible)".to_string()
                } else if provider == "cloudflare" {
                    "Copier le lien Cloudflare (indisponible)".to_string()
                } else {
                    format!("Copier le lien {} (indisponible)", provider_lbl)
                },
                enabled: cf_available,
                activate: Box::new(|tray: &mut Self| {
                    let url = tray
                        .state
                        .tunnel_url
                        .read()
                        .unwrap()
                        .clone();
                    match url {
                        Some(u) => {
                            let label = provider_label(
                                &tray.state.tunnel.get().map(|m| m.status_snapshot().provider).unwrap_or_default(),
                            );
                            std::thread::spawn(move || {
                                let (ok, tool) = copy_to_clipboard(&u);
                                if ok {
                                    log(
                                        "TRAY",
                                        &format!(
                                            "lien {} copié ({}) : {}",
                                            label,
                                            tool.unwrap_or_default(),
                                            u
                                        ),
                                    );
                                } else {
                                    log("TRAY", &format!("copie du lien {} impossible", label));
                                }
                            });
                        }
                        None => log("TRAY", "aucun lien de tunnel disponible pour le moment"),
                    }
                }),
                ..Default::default()
            }
            .into(),
        );
        let fallback_active = snapshot.provider == "pinggy" || snapshot.provider == "tunnl";
        let cf_idle = snapshot.provider == "cloudflare"
            && matches!(snapshot.state.as_str(), "idle" | "stopped");
        let tunnel_available =
            !(snapshot.provider == "none" && matches!(snapshot.state.as_str(), "disabled" | "stopped"));
        let can_restart = tunnel_available && snapshot.state != "starting";
        let cf_failed = snapshot.provider == "cloudflare"
            && matches!(snapshot.state.as_str(), "failed" | "rate_limited");
        let cf_starting = snapshot.provider == "cloudflare" && snapshot.state == "starting";
        // Redemander Cloudflare reste possible pendant une demande en cours :
        // cela annule l'ancienne (cloudflared tué) et en lance une nouvelle.
        let cf_direct_request = tunnel_available && (cf_failed || cf_idle || cf_starting);
        let main_enabled = can_restart || cf_direct_request;
        let main_label = if cf_idle {
            "Demander un tunnel Cloudflare".to_string()
        } else if cf_starting {
            "Relancer la demande Cloudflare".to_string()
        } else if cf_failed {
            "Redemander un tunnel Cloudflare".to_string()
        } else if can_restart {
            "Relancer un nouveau tunnel".to_string()
        } else if tunnel_available {
            "Relancer un nouveau tunnel (démarrage en cours)".to_string()
        } else {
            "Relancer un nouveau tunnel (indisponible)".to_string()
        };
        let main_item = StandardItem {
            label: main_label,
            enabled: main_enabled,
            activate: Box::new(move |tray: &mut Self| {
                if cf_direct_request {
                    tray_request_cloudflare(tray);
                } else {
                    tray_restart(tray);
                }
            }),
            ..Default::default()
        };
        if fallback_active {
            // Cloudflare en premier, puis les autres relais, puis relance du
            // relais courant.
            items.push(
                StandardItem {
                    label: "Revenir à Cloudflare".to_string(),
                    enabled: true,
                    activate: Box::new(|tray: &mut Self| tray_switch(tray, "cloudflare")),
                    ..Default::default()
                }
                .into(),
            );
            if snapshot.provider != "pinggy" {
                items.push(
                    StandardItem {
                        label: "Basculer vers Pinggy".to_string(),
                        enabled: true,
                        activate: Box::new(|tray: &mut Self| tray_switch(tray, "pinggy")),
                        ..Default::default()
                    }
                    .into(),
                );
            }
            if snapshot.provider != "tunnl" {
                items.push(
                    StandardItem {
                        label: "Basculer vers tunnl.gg".to_string(),
                        enabled: true,
                        activate: Box::new(|tray: &mut Self| tray_switch(tray, "tunnl")),
                        ..Default::default()
                    }
                    .into(),
                );
            }
            items.push(main_item.into());
        } else {
            // À l'état inactif ou côté Cloudflare : Cloudflare en premier.
            items.push(main_item.into());
            if matches!(
                snapshot.provider.as_str(),
                "cloudflare"
            ) && matches!(
                snapshot.state.as_str(),
                "idle" | "stopped" | "starting" | "rate_limited" | "failed"
            ) {
                items.push(
                    StandardItem {
                        label: if cf_idle {
                            "Demander un tunnel Pinggy".to_string()
                        } else {
                            "Basculer vers Pinggy".to_string()
                        },
                        enabled: true,
                        activate: Box::new(|tray: &mut Self| tray_switch(tray, "pinggy")),
                        ..Default::default()
                    }
                    .into(),
                );
                items.push(
                    StandardItem {
                        label: if cf_idle {
                            "Demander un tunnel tunnl.gg".to_string()
                        } else {
                            "Basculer vers tunnl.gg".to_string()
                        },
                        enabled: true,
                        activate: Box::new(|tray: &mut Self| tray_switch(tray, "tunnl")),
                        ..Default::default()
                    }
                    .into(),
                );
            }
        }
        let auth_enabled = self.state.auth.enabled();
        items.push(
            StandardItem {
                label: if auth_enabled {
                    "Changer le mot de passe…".to_string()
                } else {
                    "Définir un mot de passe…".to_string()
                },
                enabled: true,
                activate: Box::new(|tray: &mut Self| tray_set_password(tray)),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: if auth_enabled {
                    "Retirer le mot de passe".to_string()
                } else {
                    "Retirer le mot de passe (aucun)".to_string()
                },
                enabled: auth_enabled,
                activate: Box::new(|tray: &mut Self| tray_remove_password(tray)),
                ..Default::default()
            }
            .into(),
        );
        items.push(ksni::MenuItem::Separator);
        let local_label = match &local_url {
            Some(_) => format!(
                "Copier l'adresse locale ({})",
                self.local_ip.as_deref().unwrap_or("?")
            ),
            None => "Copier l'adresse locale (indisponible)".to_string(),
        };
        items.push(
            StandardItem {
                label: local_label,
                enabled: local_url.is_some(),
                activate: Box::new(move |tray: &mut Self| {
                    let scheme = if tray.state.tls { "https" } else { "http" };
                    let ip = tray.local_ip.clone().or_else(crate::util::local_ip);
                    if let Some(ip) = ip {
                        let url = format!("{}://{}:{}/", scheme, ip, tray.state.port);
                        std::thread::spawn(move || {
                            let (ok, _) = copy_to_clipboard(&url);
                            if ok {
                                log("TRAY", &format!("adresse locale copiée : {}", url));
                            } else {
                                log("TRAY", "copie de l'adresse locale impossible");
                            }
                        });
                    }
                }),
                ..Default::default()
            }
            .into(),
        );
        if self.tailscale_ip.is_some() {
            let label = format!(
                "Copier l'adresse Tailscale ({})",
                self.tailscale_ip.as_deref().unwrap_or("?")
            );
            items.push(
                StandardItem {
                    label,
                    enabled: true,
                    activate: Box::new(move |tray: &mut Self| {
                        let scheme = if tray.state.tls { "https" } else { "http" };
                        let ip = tray.tailscale_ip.clone().or_else(crate::util::tailscale_ip);
                        if let Some(ip) = ip {
                            let url = format!("{}://{}:{}/", scheme, ip, tray.state.port);
                            std::thread::spawn(move || {
                                let (ok, _) = copy_to_clipboard(&url);
                                if ok {
                                    log("TRAY", &format!("adresse Tailscale copiée : {}", url));
                                } else {
                                    log("TRAY", "copie de l'adresse Tailscale impossible");
                                }
                            });
                        }
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }
        items.push(ksni::MenuItem::Separator);
        items.push(
            StandardItem {
                label: "Quitter Gshine".to_string(),
                enabled: true,
                activate: Box::new(|tray: &mut Self| {
                    log("TRAY", "arrêt demandé depuis le tray");
                    tray.state.shutdown.notify_one();
                }),
                ..Default::default()
            }
            .into(),
        );
        items
    }
}

pub fn spawn_tray(state: Arc<AppState>) {
    tokio::spawn(async move {
        let tray = GshineTray {
            state: state.clone(),
            local_ip: crate::util::local_ip(),
            tailscale_ip: crate::util::tailscale_ip(),
        };
        match tray.spawn().await {
            Ok(handle) => {
                log("TRAY", "icône de notification prête");
                let mut local = crate::util::local_ip();
                let mut ts = crate::util::tailscale_ip();
                let mut last_state = tray_state_key(&state);
                let initial_tunnel = state
                    .tunnel
                    .get()
                    .map(|m| m.status_snapshot())
                    .unwrap_or_else(TunnelStatus::default);
                let mut last_tunnel_note = format!(
                    "{}|{}|{}",
                    initial_tunnel.provider,
                    initial_tunnel.state,
                    initial_tunnel.url.unwrap_or_default()
                );
                let mut ticks = 0u32;
                loop {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    ticks += 1;
                    let refresh_ips = ticks >= 5;
                    if refresh_ips {
                        ticks = 0;
                        local = crate::util::local_ip();
                        ts = crate::util::tailscale_ip();
                    }
                    let tunnel_now = state
                        .tunnel
                        .get()
                        .map(|m| m.status_snapshot())
                        .unwrap_or_else(TunnelStatus::default);
                    let tunnel_note_key = format!(
                        "{}|{}|{}",
                        tunnel_now.provider,
                        tunnel_now.state,
                        tunnel_now.url.clone().unwrap_or_default()
                    );
                    if tunnel_note_key != last_tunnel_note {
                        last_tunnel_note = tunnel_note_key;
                        if let Some((title, body)) = tunnel_notification(&tunnel_now) {
                            log("TRAY", &format!("notification : {}", body));
                            std::thread::spawn(move || {
                                crate::util::notify_desktop(&title, &body, 4000);
                            });
                        }
                    }
                    let state_now = tray_state_key(&state);
                    if refresh_ips || state_now != last_state {
                        last_state = state_now;
                        let l = local.clone();
                        let t = ts.clone();
                        let _ = handle
                            .update(move |tray: &mut GshineTray| {
                                tray.local_ip = l;
                                tray.tailscale_ip = t;
                            })
                            .await;
                    }
                }
            }
            Err(e) => {
                log("TRAY", &format!("icône de notification indisponible : {}", e));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icone_rubis_tray_valide() {
        let icon = make_icon();
        assert_eq!(icon.width, TRAY_ICON_SIZE as i32);
        assert_eq!(icon.height, TRAY_ICON_SIZE as i32);
        assert_eq!(icon.data.len(), TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4);
        // Pixel central opaque, coin transparent, et conversion ARGB (B avant A)
        let center = (TRAY_ICON_SIZE / 2 * TRAY_ICON_SIZE + TRAY_ICON_SIZE / 2) * 4;
        assert_eq!(icon.data[center], 255, "alpha central");
        assert!(icon.data[center + 3] > 100, "bleu présent au centre");
        assert_eq!(icon.data[0], 0, "coin transparent");
        let raw_center = &TRAY_ICON_RGBA[center..center + 4];
        assert_eq!(icon.data[center + 1], raw_center[0]);
        assert_eq!(icon.data[center + 2], raw_center[1]);
        assert_eq!(icon.data[center + 3], raw_center[2]);
    }

    #[test]
    fn raison_echec_tunnel_lisible() {
        assert_eq!(
            tunnel_failure_reason(Some("DNS public non publié après 90 s — logs…")),
            "DNS public non publié"
        );
        assert_eq!(
            tunnel_failure_reason(Some("quick tunnel provisioning failed with status 429")),
            "limite Cloudflare (quota 429/1015)"
        );
        assert_eq!(tunnel_failure_reason(Some("ssh introuvable")), "ssh introuvable");
        assert_eq!(tunnel_failure_reason(None), "raison inconnue");
        let long = "x".repeat(120);
        assert_eq!(tunnel_failure_reason(Some(&long)).chars().count(), 81);
    }

    #[test]
    fn notifications_etat_tunnel() {
        let st = |provider: &str, state: &str, detail: Option<&str>| TunnelStatus {
            provider: provider.to_string(),
            state: state.to_string(),
            url: None,
            detail: detail.map(|d| d.to_string()),
            fallback_active: provider == "pinggy" || provider == "tunnl",
        };
        assert!(tunnel_notification(&st("cloudflare", "idle", None)).is_none());
        assert!(tunnel_notification(&st("none", "disabled", None)).is_none());
        let (_, body) = tunnel_notification(&st("cloudflare", "starting", None)).unwrap();
        assert!(body.contains("Demande de tunnel Cloudflare"));
        let (_, body) = tunnel_notification(&st("cloudflare", "active", None)).unwrap();
        assert!(body.contains("Tunnel Cloudflare actif"));
        let (_, body) = tunnel_notification(&st("pinggy", "active", None)).unwrap();
        assert!(body.contains("Relais Pinggy actif"));
        let (_, body) = tunnel_notification(&st(
            "cloudflare",
            "failed",
            Some("DNS public non publié après 600 s"),
        ))
        .unwrap();
        assert!(body.contains("échec"));
        assert!(body.contains("DNS public non publié"));
        let (_, body) = tunnel_notification(&st("cloudflare", "rate_limited", None)).unwrap();
        assert!(body.contains("limité (429)"));
    }
}
