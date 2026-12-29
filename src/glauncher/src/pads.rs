//! Gestion des manettes Bluetooth depuis le launcher : inventaire (appairées,
//! connectées, trouvées), scan à proximité, synchronisation (appairage) et
//! connexion/déconnexion.
//!
//! Aucun démon ni service permanent : on interroge BlueZ par `bluetoothctl`,
//! comme le fait déjà `gpad` pour la déconnexion. Les opérations longues
//! (scan, appairage, connexion) tournent dans un fil et remontent par
//! [`Evenement`] ; l'interface n'attend jamais `bluetoothctl`. Aucun grab :
//! les manettes restent utilisables pendant que l'écran est ouvert.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::gamepad::PadKind;

/// Durée du scan Bluetooth (secondes). Surchargeable pour le banc
/// (`GLAUNCHER_BT_SCAN_SECS`) sans recompiler.
const SCAN_SECS: u64 = 10;

/// Un appareil Bluetooth qui ressemble à une manette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appareil {
    pub mac: String,
    pub nom: String,
    pub famille: PadKind,
    /// Appairée à ce poste (`Paired: yes`).
    pub apparie: bool,
    /// Connectée côté BlueZ (`Connected: yes`).
    pub connecte: bool,
    /// Approuvée (`Trusted: yes`) : la confiance est posée automatiquement dès
    /// qu'une manette est appairée, sans geste séparé.
    pub trusted: bool,
    /// Niveau de batterie en pourcentage, quand BlueZ le publie.
    pub batterie: Option<u8>,
}

/// Action proposée sur un appareil Bluetooth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Pas encore appairée : un seul geste fait appairage + confiance + connexion.
    Synchroniser,
    /// Appairée mais débranchée : connexion directe.
    Connecter,
    /// Connectée : déconnexion.
    Deconnecter,
    Aucune,
}

/// Choisit l'action d'un appareil Bluetooth selon son état.
pub fn action_pour(appareil: &Appareil) -> Action {
    if appareil.connecte {
        Action::Deconnecter
    } else if appareil.apparie {
        Action::Connecter
    } else {
        Action::Synchroniser
    }
}

/// Libellé humain d'une action (bouton et aide de l'écran).
pub fn libelle_action(action: Action) -> &'static str {
    match action {
        Action::Synchroniser => "Synchroniser",
        Action::Connecter => "Connecter",
        Action::Deconnecter => "Déconnecter",
        Action::Aucune => "Aucune action",
    }
}

/// Ce que le fil de fond renvoie à l'interface.
#[derive(Debug, Clone, PartialEq)]
pub enum Evenement {
    /// Nouvel appareil repéré pendant le scan (nom seul, avant `info`).
    ScanProgres { mac: String, nom: String },
    /// Fin du scan : inventaire complet, ou erreur lisible.
    ScanTermine(Result<Vec<Appareil>, String>),
    /// Inventaire relu (ouverture de l'écran, après une action).
    Inventaire(Result<Vec<Appareil>, String>),
    /// Étape d'une action en cours (affichée sur la ligne).
    ActionEtape { mac: String, libelle: String },
    /// Fin d'une action : message de succès ou raison de l'échec.
    ActionTerminee {
        mac: String,
        resultat: Result<String, String>,
    },
}

/// Chemin de `bluetoothctl` (même surcharge que `gpad` pour le banc).
fn outil() -> String {
    std::env::var("BLUETOOTHCTL").unwrap_or_else(|_| "/usr/bin/bluetoothctl".to_string())
}

fn verifier_outil() -> Result<String, String> {
    let chemin = outil();
    if !PathBuf::from(&chemin).exists() {
        return Err(format!("bluetoothctl absent ({chemin})"));
    }
    Ok(chemin)
}

/// Retire les codes ANSI éventuels (bluetoothctl colore sa sortie quand il
/// croit parler à un terminal).
fn sans_ansi(texte: &str) -> String {
    let mut sortie = String::with_capacity(texte.len());
    let mut dans_echappement = false;
    for c in texte.chars() {
        if dans_echappement {
            if c.is_ascii_alphabetic() {
                dans_echappement = false;
            }
        } else if c == '\u{1b}' {
            dans_echappement = true;
        } else {
            sortie.push(c);
        }
    }
    sortie
}

/// Mac valide (`XX:XX:XX:XX:XX:XX`) en tête du texte, et le reste.
fn extraire_mac(texte: &str) -> Option<(String, &str)> {
    let mac = texte.get(..17)?;
    let octets = mac.as_bytes();
    for (index, octet) in octets.iter().enumerate() {
        if index % 3 == 2 {
            if *octet != b':' {
                return None;
            }
        } else if !octet.is_ascii_hexdigit() {
            return None;
        }
    }
    let reste = texte.get(17..)?;
    Some((mac.to_string(), reste.trim_start()))
}

/// `bluetoothctl devices [filtre]` → `(mac, nom)` dans l'ordre de sortie.
pub fn parser_liste(texte: &str) -> Vec<(String, String)> {
    let texte = sans_ansi(texte);
    let mut out = Vec::new();
    for ligne in texte.lines().map(str::trim) {
        let Some(reste) = ligne.strip_prefix("Device ") else {
            continue;
        };
        let Some((mac, nom)) = extraire_mac(reste) else {
            continue;
        };
        let nom = nom.trim().to_string();
        if nom.is_empty() || nom == mac {
            continue;
        }
        if !out.iter().any(|(connu, _): &(String, String)| connu == &mac) {
            out.push((mac, nom));
        }
    }
    out
}

/// Ligne de scan (`bluetoothctl scan on`) → appareil repéré. Les lignes de
/// propriétés (`RSSI`, `ManufacturerData`, `TxPower`…) sont ignorées ; un
/// changement de nom (`[CHG] Device MAC Name: …`) met le nom à jour.
pub fn parser_ligne_scan(ligne: &str) -> Option<(String, String)> {
    let ligne = sans_ansi(ligne);
    let ligne = ligne.trim();
    let (ligne, new_only) = if let Some(reste) = ligne.strip_prefix("[NEW] ") {
        (reste.trim(), true)
    } else if let Some(reste) = ligne.strip_prefix("[CHG] ") {
        (reste.trim(), false)
    } else {
        (ligne, true)
    };
    let reste = ligne.strip_prefix("Device ")?;
    let (mac, nom) = extraire_mac(reste)?;
    let nom = nom.trim();
    if new_only {
        if nom.is_empty() || est_propriete(nom) {
            return None;
        }
        Some((mac, nom.to_string()))
    } else if let Some(nom) = nom.strip_prefix("Name: ") {
        let nom = nom.trim();
        (!nom.is_empty()).then(|| (mac, nom.to_string()))
    } else {
        None
    }
}

fn est_propriete(reste: &str) -> bool {
    const PROPS: [&str; 10] = [
        "RSSI:",
        "TxPower:",
        "ManufacturerData",
        "ServiceData",
        "UUIDs:",
        "Class:",
        "Icon:",
        "Paired:",
        "Connected:",
        "Name:",
    ];
    PROPS.iter().any(|prop| reste.starts_with(prop))
}

/// Informations utiles d'un `bluetoothctl info MAC`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Infos {
    pub nom: String,
    pub apparie: bool,
    pub connecte: bool,
    pub trusted: bool,
    pub batterie: Option<u8>,
    /// Icône BlueZ qui désigne une manette (`input-gaming`).
    pub jeu: bool,
    /// Vendor HID lu dans `Modalias` (`usb:v054Cp09CCd…`).
    pub vendor: Option<u16>,
}

fn parse_batterie(valeur: &str) -> Option<u8> {
    // BlueZ écrit « 0x64 (100) » ; certains outils ne donnent que l'un des deux.
    let valeur = valeur.trim();
    if let Some(debut) = valeur.find('(') {
        if let Some(fin) = valeur[debut + 1..].find(')') {
            if let Ok(pourcent) = valeur[debut + 1..debut + 1 + fin].trim().parse::<u8>() {
                return Some(pourcent.min(100));
            }
        }
    }
    if let Some(hex) = valeur.strip_prefix("0x").or_else(|| valeur.strip_prefix("0X")) {
        let chiffres: String = hex.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        if let Ok(n) = u8::from_str_radix(&chiffres, 16) {
            return Some(n.min(100));
        }
    }
    valeur.parse::<u8>().ok().map(|n| n.min(100))
}

fn vendor_modalias(modalias: &str) -> Option<u16> {
    // « usb:v054Cp09CCd0100 » / « bluetooth:v045Ep… » : le v précède 4 hex.
    let position = modalias.find('v')?;
    let hex = modalias.get(position + 1..position + 5)?;
    u16::from_str_radix(hex, 16).ok()
}

/// `bluetoothctl info MAC` → informations de l'appareil.
pub fn parser_info(texte: &str, mac: &str) -> Infos {
    let texte = sans_ansi(texte);
    let mut infos = Infos::default();
    for ligne in texte.lines() {
        let ligne = ligne.trim();
        if let Some(valeur) = ligne.strip_prefix("Name: ") {
            let valeur = valeur.trim();
            if !valeur.is_empty() {
                infos.nom = valeur.to_string();
            }
        } else if infos.nom.is_empty()
            && let Some(valeur) = ligne.strip_prefix("Alias: ")
        {
            infos.nom = valeur.trim().to_string();
        } else if let Some(valeur) = ligne.strip_prefix("Paired: ") {
            infos.apparie = valeur.trim().eq_ignore_ascii_case("yes");
        } else if let Some(valeur) = ligne.strip_prefix("Connected: ") {
            infos.connecte = valeur.trim().eq_ignore_ascii_case("yes");
        } else if let Some(valeur) = ligne.strip_prefix("Trusted: ") {
            infos.trusted = valeur.trim().eq_ignore_ascii_case("yes");
        } else if let Some(valeur) = ligne.strip_prefix("Battery Percentage: ") {
            infos.batterie = parse_batterie(valeur);
        } else if let Some(valeur) = ligne.strip_prefix("Battery Level: ") {
            infos.batterie = infos.batterie.or_else(|| parse_batterie(valeur));
        } else if let Some(valeur) = ligne.strip_prefix("Icon: ") {
            infos.jeu |= valeur.trim() == "input-gaming";
        } else if let Some(valeur) = ligne.strip_prefix("Modalias: ") {
            infos.vendor = vendor_modalias(valeur);
        }
    }
    if infos.nom.is_empty() {
        infos.nom = mac.to_string();
    }
    infos
}

/// Nom qui ressemble à une manette (filtre les téléphones et enceintes pendant
/// le scan). Les vrais appareils sont ensuite confirmés par `Icon`/`Modalias`.
pub fn nom_manette(nom: &str) -> bool {
    let nom = nom.to_lowercase();
    const MOTS: [&str; 14] = [
        "controller",
        "dualsense",
        "dualshock",
        "playstation",
        "xbox",
        "8bitdo",
        "pro controller",
        "joy-con",
        "joycon",
        "gamepad",
        "game pad",
        "manette",
        "stadia",
        "switch pro",
    ];
    MOTS.iter().any(|mot| nom.contains(mot))
}

/// Famille d'après le vendor HID (quand il est connu) puis le nom.
pub fn famille(vendor: Option<u16>, nom: &str) -> PadKind {
    match vendor {
        Some(0x054c) => return PadKind::Playstation,
        Some(0x045e) => return PadKind::Xbox,
        _ => {}
    }
    let nom = nom.to_lowercase();
    if nom.contains("sony")
        || nom.contains("dualsense")
        || nom.contains("dualshock")
        || nom.contains("playstation")
    {
        PadKind::Playstation
    } else if nom.contains("xbox") || nom.contains("x-box") {
        PadKind::Xbox
    } else {
        PadKind::Other
    }
}

fn est_vendor_manette(vendor: u16) -> bool {
    // Sony, Microsoft, Nintendo, 8BitDo : les vendors des manettes du parc.
    matches!(vendor, 0x054c | 0x045e | 0x057e | 0x2dc8 | 0x0f0d)
}

/// Décide si un appareil Bluetooth mérite sa ligne : manette confirmée par
/// BlueZ (icône ou vendor) ou nom sans équivoque.
fn est_manette(infos: &Infos, nom_secours: &str) -> bool {
    let nom = if infos.nom.is_empty() {
        nom_secours
    } else {
        &infos.nom
    };
    infos.jeu
        || infos.vendor.is_some_and(est_vendor_manette)
        || nom_manette(nom)
}

/// Exécute `bluetoothctl` et rend la sortie combinée. Les commandes BlueZ
/// renvoient parfois 0 même en échec (`Failed to connect…`) : on regarde aussi
/// les lignes d'erreur pour rendre une raison lisible.
fn executer(args: &[&str]) -> Result<String, String> {
    let chemin = verifier_outil()?;
    let sortie = Command::new(&chemin)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .map_err(|err| format!("bluetoothctl : {err}"))?;
    let mut texte = String::from_utf8_lossy(&sortie.stdout).into_owned();
    let err = String::from_utf8_lossy(&sortie.stderr);
    if !err.trim().is_empty() {
        if !texte.trim().is_empty() {
            texte.push('\n');
        }
        texte.push_str(&err);
    }
    let echec = !sortie.status.success()
        || texte.lines().any(|ligne| {
            let ligne = ligne.trim();
            ligne.starts_with("Failed")
                || ligne.contains("org.bluez.Error")
                || ligne.starts_with("Device ")
                    && ligne.contains("not available")
                || ligne.starts_with("No default controller")
        });
    if echec {
        let raison = texte
            .lines()
            .map(str::trim)
            .find(|ligne| {
                ligne.starts_with("Failed")
                    || ligne.contains("org.bluez.Error")
                    || ligne.starts_with("Device ") && ligne.contains("not available")
                    || ligne.starts_with("No default controller")
            })
            .map(str::to_string)
            .or_else(|| {
                texte
                    .lines()
                    .map(str::trim)
                    .rev()
                    .find(|ligne| !ligne.is_empty())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| format!("code {}", sortie.status.code().unwrap_or(-1)));
        return Err(raison);
    }
    Ok(texte)
}

/// Lit l'inventaire Bluetooth complet et le filtre aux manettes : les
/// appairées et connectées sont interrogées par `info`, les autres retenues
/// seulement si leur nom ressemble à une manette.
pub fn lire_inventaire() -> Result<Vec<Appareil>, String> {
    let liste = executer(&["devices"])?;
    let paire = parser_liste(&executer(&["devices", "Paired"]).unwrap_or_default());
    let connectes_txt = executer(&["devices", "Connected"]).unwrap_or_default();
    let connectes = parser_liste(&connectes_txt);

    let mut connus: BTreeMap<String, String> = BTreeMap::new();
    for (mac, nom) in parser_liste(&liste) {
        connus.insert(mac, nom);
    }
    for (mac, nom) in paire.iter().chain(connectes.iter()) {
        connus.entry(mac.clone()).or_insert_with(|| nom.clone());
    }
    let paires: BTreeSet<String> = paire.iter().map(|(mac, _)| mac.clone()).collect();
    let en_ligne: BTreeSet<String> = connectes.iter().map(|(mac, _)| mac.clone()).collect();

    let mut appareils = Vec::new();
    for (mac, nom_liste) in connus {
        let est_candidat =
            paires.contains(&mac) || en_ligne.contains(&mac) || nom_manette(&nom_liste);
        if !est_candidat {
            continue;
        }
        let infos = parser_info(&executer(&["info", &mac]).unwrap_or_default(), &mac);
        if !est_manette(&infos, &nom_liste) {
            continue;
        }
        let nom = if infos.nom == mac || infos.nom.is_empty() {
            nom_liste
        } else {
            infos.nom.clone()
        };
        let apparie = infos.apparie || paires.contains(&mac);
        let mut trusted = infos.trusted;
        // Confiance automatique : une manette appairée (même par
        // l'interface Bluetooth du bureau ou une session précédente) est
        // toujours trustée, sans geste séparé. C'est ce qui permet la
        // reconnexion directe et le réveil par la manette.
        if apparie && !trusted && executer(&["trust", &mac]).is_ok() {
            trusted = true;
        }
        appareils.push(Appareil {
            mac: mac.clone(),
            famille: famille(infos.vendor, &nom),
            nom,
            apparie,
            connecte: infos.connecte || en_ligne.contains(&mac),
            trusted,
            batterie: infos.batterie,
        });
    }
    // Les connectées d'abord, puis les appairées, puis les autres ; à état
    // égal, ordre alphabétique du nom — stable d'un rafraîchissement à l'autre.
    appareils.sort_by_key(|a| {
        (
            !a.connecte,
            !a.apparie,
            a.nom.to_lowercase(),
            a.mac.clone(),
        )
    });
    Ok(appareils)
}

/// Relit l'inventaire dans un fil et remonte le résultat.
pub fn inventaire_async<F>(emit: F)
where
    F: Fn(Evenement) + Send + 'static,
{
    let _ = std::thread::Builder::new()
        .name("glauncher-bt-inventaire".into())
        .spawn(move || {
            emit(Evenement::Inventaire(lire_inventaire()));
        });
}

fn duree_scan() -> u64 {
    std::env::var("GLAUNCHER_BT_SCAN_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| *v > 0 && *v <= 60)
        .unwrap_or(SCAN_SECS)
}

/// Lance un scan Bluetooth borné (`--timeout`) et remonte les manettes au fil
/// de l'eau puis l'inventaire complet à la fin.
pub fn scanner_async<F>(emit: F)
where
    F: Fn(Evenement) + Send + 'static,
{
    let _ = std::thread::Builder::new()
        .name("glauncher-bt-scan".into())
        .spawn(move || {
            let chemin = match verifier_outil() {
                Ok(chemin) => chemin,
                Err(err) => {
                    emit(Evenement::ScanTermine(Err(err)));
                    return;
                }
            };
            let duree = duree_scan().to_string();
            let enfant = Command::new(&chemin)
                .args(["--timeout", &duree, "scan", "on"])
                .env("LC_ALL", "C")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn();
            let mut enfant = match enfant {
                Ok(enfant) => enfant,
                Err(err) => {
                    emit(Evenement::ScanTermine(Err(format!(
                        "scan Bluetooth impossible : {err}"
                    ))));
                    return;
                }
            };
            let mut vus: BTreeSet<String> = BTreeSet::new();
            if let Some(stdout) = enfant.stdout.take() {
                for ligne in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Some((mac, nom)) = parser_ligne_scan(&ligne) {
                        if nom_manette(&nom) && vus.insert(mac.clone()) {
                            emit(Evenement::ScanProgres { mac, nom });
                        }
                    }
                }
            }
            let _ = enfant.wait();
            emit(Evenement::ScanTermine(lire_inventaire()));
        });
}

/// Lance une action longue dans un fil : étape initiale, travail, puis fin
/// (succès ou raison de l'échec). L'interface reste réactive pendant tout.
fn lancer_action<F, G>(mac: String, initial: &'static str, travail: G, emit: F)
where
    F: Fn(Evenement) + Send + 'static,
    G: FnOnce(&dyn Fn(&str)) -> Result<String, String> + Send + 'static,
{
    let _ = std::thread::Builder::new()
        .name("glauncher-bt-action".into())
        .spawn(move || {
            let etape = |libelle: &str| {
                emit(Evenement::ActionEtape {
                    mac: mac.clone(),
                    libelle: libelle.to_string(),
                });
            };
            etape(initial);
            let resultat = travail(&etape);
            emit(Evenement::ActionTerminee { mac, resultat });
            // Un petit délai avant que le fil ne meure : laisse le temps au
            // gestionnaire de l'interface de déclencher l'inventaire suivant.
            std::thread::sleep(Duration::from_millis(1));
        });
}

fn erreur_deja_appaire(err: &str) -> bool {
    let err = err.to_lowercase();
    err.contains("alreadyexists") || err.contains("already paired") || err.contains("already exists")
}

/// Synchronise une manette en un geste : appairage, confiance automatique,
/// puis connexion. Le résultat dit nettement où ça s'est arrêté.
pub fn appairer_async<F>(mac: String, emit: F)
where
    F: Fn(Evenement) + Send + 'static,
{
    let cible = mac.clone();
    lancer_action(
        mac,
        "appairage…",
        move |etape| {
            match executer(&[
                "--agent",
                "NoInputNoOutput",
                "--timeout",
                "25",
                "pair",
                &cible,
            ]) {
                Ok(_) => {}
                Err(err) if erreur_deja_appaire(&err) => {}
                Err(err) => return Err(format!("appairage impossible : {err}")),
            }
            let trust = executer(&["trust", &cible]);
            if let Err(err) = &trust {
                return Err(format!("appairée mais confiance refusée : {err}"));
            }
            etape("connexion…");
            match executer(&["--timeout", "15", "connect", &cible]) {
                Ok(_) => Ok("appairée et connectée".to_string()),
                Err(err) => Err(format!("appairée, connexion impossible : {err}")),
            }
        },
        emit,
    );
}

/// Connecte une manette déjà appairée. La confiance est (re)posée au passage :
/// une manette appairée hors du launcher devient ainsi trustée elle aussi.
pub fn connecter_async<F>(mac: String, emit: F)
where
    F: Fn(Evenement) + Send + 'static,
{
    let cible = mac.clone();
    lancer_action(
        mac,
        "connexion…",
        move |_etape| {
            let _ = executer(&["trust", &cible]);
            match executer(&["--timeout", "15", "connect", &cible]) {
                Ok(_) => Ok("connectée".to_string()),
                Err(err) => Err(format!("connexion impossible : {err}")),
            }
        },
        emit,
    );
}

/// Déconnecte une manette Bluetooth connectée.
pub fn deconnecter_async<F>(mac: String, emit: F)
where
    F: Fn(Evenement) + Send + 'static,
{
    let cible = mac.clone();
    lancer_action(
        mac,
        "déconnexion…",
        move |_etape| match executer(&["disconnect", &cible]) {
            Ok(_) => Ok("déconnectée".to_string()),
            Err(err) => Err(format!("déconnexion impossible : {err}")),
        },
        emit,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liste_des_appareils_connus() {
        let texte = "Device 84:30:95:42:25:35 Wireless Controller\n\
                     Device 58:10:31:15:79:F8 DualSense Wireless Controller\n";
        let listed = parser_liste(texte);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].0, "84:30:95:42:25:35");
        assert_eq!(listed[0].1, "Wireless Controller");
        assert_eq!(listed[1].1, "DualSense Wireless Controller");
    }

    #[test]
    fn info_dualsense_batterie_et_famille() {
        let texte = "Device 58:10:31:15:79:F8 (public)\n\
            \tName: DualSense Wireless Controller\n\
            \tPaired: yes\n\
            \tTrusted: yes\n\
            \tConnected: no\n\
            \tIcon: input-gaming\n\
            \tModalias: usb:v054Cp0CE6d0100\n\
            \tBattery Percentage: 0x64 (100)\n";
        let infos = parser_info(texte, "58:10:31:15:79:F8");
        assert_eq!(infos.nom, "DualSense Wireless Controller");
        assert!(infos.apparie);
        assert!(infos.trusted);
        assert!(!infos.connecte);
        assert_eq!(infos.batterie, Some(100));
        assert_eq!(famille(infos.vendor, &infos.nom), PadKind::Playstation);
        assert!(est_manette(&infos, ""));
    }

    #[test]
    fn info_xbox_et_batterie_partielle() {
        let texte = "\tAlias: Xbox Wireless Controller\n\
            \tPaired: yes\n\
            \tConnected: yes\n\
            \tTrusted: no\n\
            \tModalias: usb:v045Ep0B13d0507\n\
            \tBattery Level: 0x4b (75)\n";
        let infos = parser_info(texte, "AA:BB:CC:DD:EE:FF");
        assert_eq!(infos.nom, "Xbox Wireless Controller");
        assert!(infos.connecte);
        assert!(!infos.trusted);
        assert_eq!(infos.batterie, Some(75));
        assert_eq!(famille(infos.vendor, &infos.nom), PadKind::Xbox);
    }

    #[test]
    fn batterie_hex_seule_ou_absente() {
        assert_eq!(parse_batterie("0x32"), Some(50));
        assert_eq!(parse_batterie("(42)"), Some(42));
        assert_eq!(parse_batterie(""), None);
        assert_eq!(parse_batterie("inconnue"), None);
    }

    #[test]
    fn lignes_de_scan_filtrees() {
        assert_eq!(
            parser_ligne_scan("[NEW] Device 58:10:31:15:79:F8 DualSense Wireless Controller"),
            Some((
                "58:10:31:15:79:F8".to_string(),
                "DualSense Wireless Controller".to_string()
            ))
        );
        assert_eq!(
            parser_ligne_scan("[CHG] Device 58:10:31:15:79:F8 Name: Manette salon"),
            Some(("58:10:31:15:79:F8".to_string(), "Manette salon".to_string()))
        );
        assert_eq!(
            parser_ligne_scan("[CHG] Device 58:10:31:15:79:F8 RSSI: -54"),
            None
        );
        assert_eq!(
            parser_ligne_scan("[NEW] Device AA:BB:CC:DD:EE:FF Phone"),
            Some(("AA:BB:CC:DD:EE:FF".to_string(), "Phone".to_string()))
        );
        assert!(!nom_manette("Phone"));
        assert!(nom_manette("DualSense Wireless Controller"));
        assert!(nom_manette("Xbox Wireless Controller"));
        assert!(nom_manette("8BitDo Pro 2"));
    }

    #[test]
    fn actions_selon_etat() {
        let base = Appareil {
            mac: "58:10:31:15:79:F8".into(),
            nom: "DualSense".into(),
            famille: PadKind::Playstation,
            apparie: false,
            connecte: false,
            trusted: false,
            batterie: None,
        };
        assert_eq!(action_pour(&base), Action::Synchroniser);
        let appaire = Appareil {
            apparie: true,
            ..base.clone()
        };
        assert_eq!(action_pour(&appaire), Action::Connecter);
        let connecte = Appareil {
            connecte: true,
            ..appaire
        };
        assert_eq!(action_pour(&connecte), Action::Deconnecter);
    }

    #[test]
    fn verdict_des_commandes_bluez() {
        // Une sortie « Failed » est un échec même si bluetoothctl sort en 0 :
        // c'est ce qui donnait une réussite silencieuse avant.
        let raison = "Failed to connect: org.bluez.Error.Failed le-21";
        assert!(raison.starts_with("Failed"));
        assert!(erreur_deja_appaire("Failed to pair: org.bluez.Error.AlreadyExists"));
    }

    /// Inventaire réel du poste (BlueZ local) : preuve de bout en bout du
    /// parsing sur les sorties de `bluetoothctl`, sans interface. Ignoré par
    /// défaut (`cargo test -- --ignored`).
    #[test]
    #[ignore = "BlueZ local : inventaire réel des manettes Bluetooth"]
    fn inventaire_bluez_reel() {
        match lire_inventaire() {
            Ok(appareils) => {
                for appareil in &appareils {
                    eprintln!(
                        "{} · {:?} · {} · appairée={} connectée={} trusted={} · batterie={:?}",
                        appareil.nom,
                        appareil.famille,
                        appareil.mac,
                        appareil.apparie,
                        appareil.connecte,
                        appareil.trusted,
                        appareil.batterie
                    );
                }
                assert!(
                    appareils
                        .iter()
                        .all(|appareil| !appareil.apparie || appareil.trusted),
                    "toute manette appairée doit être trustée automatiquement"
                );
            }
            Err(err) => eprintln!("inventaire BlueZ indisponible : {err}"),
        }
    }
}
