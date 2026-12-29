//! État et pilotage du réseau (filaire et Wi-Fi) via `nmcli`/NetworkManager.
//!
//! Aucun démon, aucun privilège root : `nmcli` passe par les règles polkit de
//! NetworkManager pour un utilisateur de session. Les mots de passe Wi-Fi ne
//! sont **jamais** écrits par le launcher : ils sont transmis à `nmcli` le
//! temps de la connexion, que NetworkManager range dans son propre profil.
//!
//! Le scan Wi-Fi est **à la demande** : une passe à l'ouverture de l'écran ou
//! sur la ligne « Scanner », jamais en boucle (coût radio). Les lectures qui
//! suivent une action utilisent `--rescan no`.

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

/// Durée de vie volontairement absente : aucune donnée n'est persistée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    pub device: String,
    /// `ethernet` ou `wifi`.
    pub genre: String,
    pub connecte: bool,
    /// État brut de NetworkManager (« 100 (connected) »…).
    pub etat: String,
    /// Nom du profil actif (souvent le nom du réseau ou de l'interface).
    pub connexion: String,
    /// Adresses IPv4 (`IP4.ADDRESS[n]`, avec le préfixe CIDR).
    pub adresses: Vec<String>,
}

impl Interface {
    pub fn est_filaire(&self) -> bool {
        self.genre == "ethernet"
    }

    pub fn est_wifi(&self) -> bool {
        self.genre == "wifi"
    }

    /// Adresse principale affichable, ou « connecté » si aucune IPv4 n'est
    /// encore posée (DHCP en cours).
    pub fn adresse(&self) -> String {
        self.adresses
            .first()
            .cloned()
            .unwrap_or_else(|| "adresse en attente".to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wifi {
    pub ssid: String,
    /// Signal en pourcentage (0 à 100).
    pub signal: u8,
    /// Chaîne de sécurité nmcli (« WPA2 WPA3 », « WPA2 », ‹ vide › pour ouvert).
    pub securite: String,
    pub securise: bool,
    /// Un profil NetworkManager existe pour ce SSID (déjà connu du poste).
    pub connu: bool,
    /// Réseau actif (`IN-USE` à `*`).
    pub connecte: bool,
}

/// Tout ce que l'écran Réseau affiche en une photographie cohérente.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Instantane {
    pub filaires: Vec<Interface>,
    pub wifi: Option<Interface>,
    pub wifi_actif: Option<String>,
    pub reseaux: Vec<Wifi>,
    /// Avertissement non bloquant (ex. rescan refusé juste après un scan).
    pub avertissement: Option<String>,
}

/// Ce que le fil de fond remonte à l'interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evenement {
    Instantane(Result<Instantane, String>),
    Etape { cible: String, libelle: String },
    ActionTerminee {
        cible: String,
        resultat: Result<String, String>,
    },
}

/// Découpe une ligne `nmcli -t` sur les `:` **non échappés** et retire les
/// échappements (`\:` pour un deux-points dans un SSID, `\\` pour un
/// antislash).
pub fn champs_terse(ligne: &str) -> Vec<String> {
    let mut champs = Vec::new();
    let mut courant = String::new();
    let mut echappe = false;
    for c in ligne.chars() {
        if echappe {
            courant.push(c);
            echappe = false;
        } else if c == '\\' {
            echappe = true;
        } else if c == ':' {
            champs.push(std::mem::take(&mut courant));
        } else {
            courant.push(c);
        }
    }
    if echappe {
        courant.push('\\');
    }
    champs.push(courant);
    champs
}

fn etat_connecte(etat: &str) -> bool {
    let etat = etat.to_lowercase();
    etat.contains("connected")
        && !etat.contains("disconnected")
        && !etat.contains("unavailable")
        && !etat.contains("deactivating")
}

/// `nmcli -t -f GENERAL.DEVICE,GENERAL.TYPE,GENERAL.STATE,... device show`
/// → interfaces filaires et Wi-Fi (les boucles, ponts, tun… sont écartés).
pub fn parser_device_show(texte: &str) -> Vec<Interface> {
    let mut interfaces = Vec::new();
    let mut courant: Option<Interface> = None;
    let terminer = |courant: &mut Option<Interface>, interfaces: &mut Vec<Interface>| {
        if let Some(interface) = courant.take()
            && (interface.est_filaire() || interface.est_wifi())
        {
            interfaces.push(interface);
        }
    };
    for ligne in texte.lines() {
        let ligne = ligne.trim_end_matches('\r');
        if ligne.trim().is_empty() {
            terminer(&mut courant, &mut interfaces);
            continue;
        }
        let Some((cle, valeur)) = ligne.split_once(':') else {
            continue;
        };
        let valeur = valeur.trim();
        match cle {
            "GENERAL.DEVICE" => {
                terminer(&mut courant, &mut interfaces);
                courant = Some(Interface {
                    device: valeur.to_string(),
                    genre: String::new(),
                    connecte: false,
                    etat: String::new(),
                    connexion: String::new(),
                    adresses: Vec::new(),
                });
            }
            "GENERAL.TYPE" => {
                if let Some(interface) = courant.as_mut() {
                    interface.genre = valeur.to_lowercase();
                }
            }
            "GENERAL.STATE" => {
                if let Some(interface) = courant.as_mut() {
                    interface.etat = valeur.to_string();
                    interface.connecte = etat_connecte(valeur);
                }
            }
            "GENERAL.CONNECTION" => {
                if let Some(interface) = courant.as_mut() {
                    interface.connexion = valeur.to_string();
                }
            }
            cle if cle.starts_with("IP4.ADDRESS") => {
                if let Some(interface) = courant.as_mut()
                    && !valeur.is_empty()
                {
                    interface.adresses.push(valeur.to_string());
                }
            }
            _ => {}
        }
    }
    terminer(&mut courant, &mut interfaces);
    interfaces
}

/// `nmcli -t -f NAME,TYPE connection show` → noms des profils Wi-Fi connus.
pub fn parser_profils_wifi(texte: &str) -> BTreeSet<String> {
    let mut profils = BTreeSet::new();
    for ligne in texte.lines() {
        let champs = champs_terse(ligne);
        if champs.len() < 2 {
            continue;
        }
        let genre = champs[1].to_lowercase();
        if genre.contains("wireless") || genre.contains("wifi") {
            let nom = champs[0].trim();
            if !nom.is_empty() {
                profils.insert(nom.to_string());
            }
        }
    }
    profils
}

/// `nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY device wifi list` → réseaux,
/// dédoublonnés par SSID (le meilleur signal — ou l'actif — gagne) et triés
/// connecté d'abord, puis signal décroissant.
pub fn parser_wifi_list(texte: &str, connus: &BTreeSet<String>) -> Vec<Wifi> {
    let mut par_ssid: BTreeMap<String, Wifi> = BTreeMap::new();
    for ligne in texte.lines() {
        let champs = champs_terse(ligne);
        if champs.len() < 4 {
            continue;
        }
        let ssid = champs[1].clone();
        if ssid.trim().is_empty() {
            continue;
        }
        let connecte = champs[0].trim() == "*";
        let signal = champs[2]
            .trim()
            .parse::<i32>()
            .unwrap_or(0)
            .clamp(0, 100) as u8;
        let securite = champs[3].trim().to_string();
        let securise = !securite.is_empty() && securite != "--";
        let wifi = Wifi {
            connu: connus.contains(&ssid),
            ssid: ssid.clone(),
            signal,
            securite,
            securise,
            connecte,
        };
        match par_ssid.get(&ssid) {
            Some(ancien)
                if !wifi.connecte && (ancien.connecte || ancien.signal >= wifi.signal) => {}
            _ => {
                par_ssid.insert(ssid, wifi);
            }
        }
    }
    let mut reseaux: Vec<Wifi> = par_ssid.into_values().collect();
    reseaux.sort_by(|a, b| {
        (!a.connecte)
            .cmp(&(!b.connecte))
            .then_with(|| b.signal.cmp(&a.signal))
            .then_with(|| a.ssid.to_lowercase().cmp(&b.ssid.to_lowercase()))
    });
    reseaux
}

/// Sépare le préfixe anglais « Error: » de nmcli pour un message lisible.
pub fn raison_nmcli(sortie: &str) -> String {
    let ligne = sortie
        .lines()
        .map(str::trim)
        .find(|ligne| !ligne.is_empty())
        .unwrap_or("échec de NetworkManager");
    ligne
        .strip_prefix("Error: ")
        .or_else(|| ligne.strip_prefix("Erreur : "))
        .unwrap_or(ligne)
        .trim()
        .to_string()
}

fn executer(args: &[&str]) -> Result<String, String> {
    let sortie = Command::new("nmcli")
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .map_err(|err| format!("nmcli indisponible : {err}"))?;
    let mut texte = String::from_utf8_lossy(&sortie.stdout).into_owned();
    let err = String::from_utf8_lossy(&sortie.stderr);
    if !err.trim().is_empty() {
        if !texte.trim().is_empty() {
            texte.push('\n');
        }
        texte.push_str(&err);
    }
    if !sortie.status.success() {
        return Err(raison_nmcli(&texte));
    }
    Ok(texte)
}

/// Lit l'état réseau complet. `rescan` = demander à NetworkManager une passe
/// de scan Wi-Fi (`--rescan yes`) ; sinon on se contente de sa dernière liste
/// (`--rescan no`), ce qui ne consomme pas de radio.
pub fn lire_instantane(rescan: bool) -> Result<Instantane, String> {
    let devices = executer(&[
        "-t",
        "-f",
        "GENERAL.DEVICE,GENERAL.TYPE,GENERAL.STATE,GENERAL.CONNECTION,IP4.ADDRESS",
        "device",
        "show",
    ])?;
    let interfaces = parser_device_show(&devices);
    let filaires: Vec<Interface> = interfaces
        .iter()
        .filter(|interface| interface.est_filaire())
        .cloned()
        .collect();
    let wifi = interfaces
        .into_iter()
        .find(|interface| interface.est_wifi());
    let profils = executer(&["-t", "-f", "NAME,TYPE", "connection", "show"])
        .map(|texte| parser_profils_wifi(&texte))
        .unwrap_or_default();

    let mut instantane = Instantane {
        filaires,
        wifi,
        ..Instantane::default()
    };
    let Some(interface_wifi) = instantane.wifi.clone() else {
        return Ok(instantane);
    };
    let mut avertissement = None;
    let wifi_args = |scan: bool| {
        let rescan = if scan { "yes" } else { "no" };
        vec![
            "-t",
            "-f",
            "IN-USE,SSID,SIGNAL,SECURITY",
            "device",
            "wifi",
            "list",
            "--rescan",
            rescan,
        ]
    };
    let args = wifi_args(rescan);
    let liste = match executer(&args) {
        Ok(texte) => Some(texte),
        Err(err) if rescan => {
            // NetworkManager refuse parfois un rescan trop rapproché : on
            // retombe sur sa dernière liste au lieu de tout échouer.
            avertissement = Some(err);
            executer(&wifi_args(false)).ok()
        }
        Err(err) => {
            avertissement = Some(err);
            None
        }
    };
    if let Some(texte) = liste {
        instantane.reseaux = parser_wifi_list(&texte, &profils);
        instantane.wifi_actif = instantane
            .reseaux
            .iter()
            .find(|reseau| reseau.connecte)
            .map(|reseau| reseau.ssid.clone());
    }
    if instantane.wifi_actif.is_none() && interface_wifi.connecte {
        instantane.wifi_actif = (!interface_wifi.connexion.is_empty())
            .then_some(interface_wifi.connexion);
    }
    instantane.avertissement = avertissement;
    Ok(instantane)
}

pub fn instantane_async<F>(rescan: bool, emit: F)
where
    F: Fn(Evenement) + Send + 'static,
{
    let _ = std::thread::Builder::new()
        .name("glauncher-reseau-lecture".into())
        .spawn(move || {
            emit(Evenement::Instantane(lire_instantane(rescan)));
        });
}

/// Action réseau demandée par l'écran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionReseau {
    ConnecterFilaire(String),
    DeconnecterFilaire(String),
    ConnecterWifi {
        device: Option<String>,
        ssid: String,
        /// Mot de passe saisi pour un réseau inconnu et sécurisé ; jamais
        /// conservé au-delà de la commande `nmcli`.
        mot_de_passe: Option<String>,
        /// Le profil existe déjà : on le réactive sans redemander le secret.
        connu: bool,
    },
    DeconnecterWifi {
        device: String,
        ssid: String,
    },
}

fn lancer_action<F>(cible: String, initial: &'static str, travail: impl FnOnce() -> Result<String, String> + Send + 'static, emit: F)
where
    F: Fn(Evenement) + Send + 'static,
{
    let _ = std::thread::Builder::new()
        .name("glauncher-reseau-action".into())
        .spawn(move || {
            emit(Evenement::Etape {
                cible: cible.clone(),
                libelle: initial.to_string(),
            });
            let resultat = travail();
            emit(Evenement::ActionTerminee { cible, resultat });
        });
}

pub fn lancer_reseau_async<F>(action: ActionReseau, emit: F)
where
    F: Fn(Evenement) + Send + 'static,
{
    match action {
        ActionReseau::ConnecterFilaire(device) => {
            let cible = device.clone();
            lancer_action(
                cible,
                "connexion…",
                move || {
                    executer(&["device", "connect", &device])?;
                    Ok("filaire connecté".to_string())
                },
                emit,
            );
        }
        ActionReseau::DeconnecterFilaire(device) => {
            let cible = device.clone();
            lancer_action(
                cible,
                "déconnexion…",
                move || {
                    executer(&["device", "disconnect", &device])?;
                    Ok("filaire déconnecté".to_string())
                },
                emit,
            );
        }
        ActionReseau::ConnecterWifi {
            device,
            ssid,
            mot_de_passe,
            connu,
        } => {
            let cible = ssid.clone();
            lancer_action(
                cible,
                "connexion…",
                move || {
                    if connu && mot_de_passe.is_none() {
                        // Profil déjà enregistré par NetworkManager : on le
                        // réactive sans manipuler le secret.
                        executer(&["connection", "up", "id", &ssid])?;
                        return Ok(format!("connecté à {ssid}"));
                    }
                    let mut args: Vec<&str> = vec!["device", "wifi", "connect", &ssid];
                    if let Some(mot) = mot_de_passe.as_deref() {
                        args.push("password");
                        args.push(mot);
                    }
                    if let Some(dev) = device.as_deref() {
                        args.push("ifname");
                        args.push(dev);
                    }
                    executer(&args)?;
                    Ok(format!("connecté à {ssid}"))
                },
                emit,
            );
        }
        ActionReseau::DeconnecterWifi { device, ssid } => {
            let cible = ssid;
            lancer_action(
                cible,
                "déconnexion…",
                move || {
                    executer(&["device", "disconnect", &device])?;
                    Ok("déconnecté du Wi-Fi".to_string())
                },
                emit,
            );
        }
    }
}

/// Action proposée sur une interface filaire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionFilaire {
    Connecter,
    Deconnecter,
}

pub fn action_filaire(interface: &Interface) -> ActionFilaire {
    if interface.connecte {
        ActionFilaire::Deconnecter
    } else {
        ActionFilaire::Connecter
    }
}

/// Action proposée sur un réseau Wi-Fi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionWifi {
    Deconnecter,
    Connecter,
    /// Réseau sécurisé inconnu : demander le mot de passe avant `nmcli`.
    ConnecterAvecMotDePasse,
}

pub fn action_wifi(wifi: &Wifi) -> ActionWifi {
    if wifi.connecte {
        ActionWifi::Deconnecter
    } else if wifi.securise && !wifi.connu {
        ActionWifi::ConnecterAvecMotDePasse
    } else {
        ActionWifi::Connecter
    }
}

pub fn libelle_action_filaire(action: ActionFilaire) -> &'static str {
    match action {
        ActionFilaire::Connecter => "Connecter",
        ActionFilaire::Deconnecter => "Déconnecter",
    }
}

pub fn libelle_action_wifi(action: ActionWifi) -> &'static str {
    match action {
        ActionWifi::Deconnecter => "Déconnecter",
        ActionWifi::Connecter => "Connecter",
        ActionWifi::ConnecterAvecMotDePasse => "Connecter (mot de passe)",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terse_echappe_les_deux_points() {
        assert_eq!(
            champs_terse(" :Mon\\:Reseau:87:WPA2"),
            vec![" ", "Mon:Reseau", "87", "WPA2"]
        );
        assert_eq!(champs_terse("a:b\\\\c:d"), vec!["a", "b\\c", "d"]);
    }

    #[test]
    fn devices_filaire_wifi_et_ip() {
        let texte = "GENERAL.DEVICE:eno1\n\
            GENERAL.TYPE:ethernet\n\
            GENERAL.STATE:100 (connected)\n\
            GENERAL.CONNECTION:eno1\n\
            IP4.ADDRESS[1]:192.168.1.109/24\n\
            \n\
            GENERAL.DEVICE:wlp11s0\n\
            GENERAL.TYPE:wifi\n\
            GENERAL.STATE:30 (disconnected)\n\
            GENERAL.CONNECTION:\n\
            \n\
            GENERAL.DEVICE:tailscale0\n\
            GENERAL.TYPE:tun\n\
            GENERAL.STATE:100 (connected (externally))\n\
            IP4.ADDRESS[1]:100.64.0.45/32\n";
        let interfaces = parser_device_show(texte);
        assert_eq!(interfaces.len(), 2);
        assert_eq!(interfaces[0].device, "eno1");
        assert!(interfaces[0].est_filaire());
        assert!(interfaces[0].connecte);
        assert_eq!(interfaces[0].adresse(), "192.168.1.109/24");
        assert_eq!(interfaces[1].device, "wlp11s0");
        assert!(interfaces[1].est_wifi());
        assert!(!interfaces[1].connecte);
    }

    #[test]
    fn wifi_liste_dedoublonnee_triee_et_marquee() {
        let profils = parser_profils_wifi(
            "eno1:802-3-ethernet\nGabWifi:802-11-wireless\nMon\\:Reseau:802-11-wireless\n",
        );
        assert!(profils.contains("GabWifi"));
        assert!(profils.contains("Mon:Reseau"));
        let texte = " :GabWifiN:87:WPA2 WPA3\n\
            *:GabWifi:78:WPA2 WPA3\n\
            :Ouvert:60:\n\
            :Mon\\:Reseau:55:WPA2\n\
            :GabWifi:45:WPA2 WPA3\n\
            :Ecole:99:--\n";
        let reseaux = parser_wifi_list(texte, &profils);
        assert_eq!(reseaux.len(), 5);
        assert_eq!(reseaux[0].ssid, "GabWifi");
        assert!(reseaux[0].connecte);
        assert!(reseaux[0].connu);
        assert_eq!(reseaux[0].signal, 78, "le doublon faible ne doit pas gagner");
        let ouvert = reseaux
            .iter()
            .find(|reseau| reseau.ssid == "Ouvert")
            .expect("réseau ouvert");
        assert!(!ouvert.securise);
        let inconnu = reseaux
            .iter()
            .find(|reseau| reseau.ssid == "Mon:Reseau")
            .expect("SSID échappé");
        assert!(inconnu.connu);
        assert!(inconnu.securise);
        // connecté d'abord, puis signal décroissant
        assert!(reseaux.windows(2).all(|paire| {
            paire[0].connecte && !paire[1].connecte
                || paire[0].connecte == paire[1].connecte
                    && paire[0].signal >= paire[1].signal
        }));
    }

    #[test]
    fn actions_selon_etat_du_reseau() {
        let filaire = Interface {
            device: "eno1".into(),
            genre: "ethernet".into(),
            connecte: true,
            etat: "100 (connected)".into(),
            connexion: "eno1".into(),
            adresses: vec!["192.168.1.109/24".into()],
        };
        assert_eq!(action_filaire(&filaire), ActionFilaire::Deconnecter);
        let debranche = Interface {
            connecte: false,
            ..filaire
        };
        assert_eq!(action_filaire(&debranche), ActionFilaire::Connecter);

        let base = Wifi {
            ssid: "GabWifi".into(),
            signal: 80,
            securite: "WPA2".into(),
            securise: true,
            connu: false,
            connecte: false,
        };
        assert_eq!(action_wifi(&base), ActionWifi::ConnecterAvecMotDePasse);
        let connu = Wifi {
            connu: true,
            ..base.clone()
        };
        assert_eq!(action_wifi(&connu), ActionWifi::Connecter);
        let ouvert = Wifi {
            securise: false,
            securite: String::new(),
            ..base.clone()
        };
        assert_eq!(action_wifi(&ouvert), ActionWifi::Connecter);
        let connecte = Wifi {
            connecte: true,
            ..base
        };
        assert_eq!(action_wifi(&connecte), ActionWifi::Deconnecter);
    }

    #[test]
    fn raisons_d_erreur_nmcli_nettoyees() {
        assert_eq!(
            raison_nmcli("Error: Connection activation failed: (7) Secrets were required, but not provided.\n"),
            "Connection activation failed: (7) Secrets were required, but not provided."
        );
        assert_eq!(
            raison_nmcli("Erreur : aucune connexion trouvée"),
            "aucune connexion trouvée"
        );
        assert_eq!(raison_nmcli(""), "échec de NetworkManager");
    }

    /// Photographie réelle du poste via nmcli, sans rescan radio. Ignorée par
    /// défaut (`cargo test -- --ignored`).
    #[test]
    #[ignore = "NetworkManager local : photographie réelle sans rescan"]
    fn instantane_reseau_reel() {
        match lire_instantane(false) {
            Ok(instantane) => {
                for filaire in &instantane.filaires {
                    eprintln!(
                        "filaire {} : connecté={} adresse={}",
                        filaire.device,
                        filaire.connecte,
                        filaire.adresse()
                    );
                }
                if let Some(wifi) = &instantane.wifi {
                    eprintln!(
                        "wifi {} : connecté={} actif={:?} réseaux={}",
                        wifi.device,
                        wifi.connecte,
                        instantane.wifi_actif,
                        instantane.reseaux.len()
                    );
                }
                eprintln!("avertissement={:?}", instantane.avertissement);
            }
            Err(err) => eprintln!("nmcli indisponible : {err}"),
        }
    }
}
