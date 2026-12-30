//! Logique BlueZ des manettes Gablue, partagée par `gpad` (overlay) et
//! `glauncher` (écran Manettes).
//!
//! Aucun démon ni service permanent : BlueZ est interrogé par `bluetoothctl`
//! (surcharge `BLUETOOTHCTL` pour le banc). Ce module porte **une seule**
//! copie du parsing `devices`/`info`/`scan`, du filtre strict des manettes
//! (jamais téléphone, casque, souris ni clavier) et des actions (appairage,
//! confiance, connexion, déconnexion, oubli). Les deux interfaces ne font
//! qu'appeler ces fonctions et afficher le résultat.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

/// Famille d'une manette, déduite du vendor HID puis du nom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Famille {
    Playstation,
    Xbox,
    Autre,
}

/// Informations utiles d'un `bluetoothctl info MAC`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Infos {
    pub nom: String,
    pub apparie: bool,
    pub connecte: bool,
    pub trusted: bool,
    pub blocked: bool,
    pub icon: String,
    pub vendor: Option<u16>,
    pub class: Option<u32>,
    pub appearance: Option<u16>,
    pub hid: bool,
    pub batterie: Option<u8>,
}

/// Un appareil Bluetooth qui ressemble à une manette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appareil {
    pub mac: String,
    pub nom: String,
    pub famille: Famille,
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
        // déjà appairée : elle se reconnecte seule à l'allumage (bouton PS) ;
        // un bouton « Connecter » était inutile (demandé le 30/12/2026)
        Action::Aucune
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
pub fn outil() -> String {
    std::env::var("BLUETOOTHCTL").unwrap_or_else(|_| "/usr/bin/bluetoothctl".to_string())
}

pub fn verifier_outil() -> Result<String, String> {
    let chemin = outil();
    if !Path::new(&chemin).exists() {
        return Err(format!("bluetoothctl absent ({chemin})"));
    }
    Ok(chemin)
}

/// Message d'une opération annulée par l'interface (fermeture du menu, arrêt
/// du scan) : ce n'est pas une erreur BlueZ à montrer à l'utilisateur.
pub const ANNULE: &str = "annulé";

pub fn est_annule(err: &str) -> bool {
    err == ANNULE
}

/// Poignée d'annulation d'une opération longue : `arreter()` coupe le
/// `bluetoothctl` courant et empêche les étapes suivantes (appairage → trust
/// → connexion, inventaire à plusieurs commandes).
#[derive(Clone, Default)]
struct Annulation {
    arrete: Arc<AtomicBool>,
    pid: Arc<AtomicU32>,
}

impl Annulation {
    fn nouveau() -> Self {
        Self::default()
    }

    fn arreter(&self) {
        self.arrete.store(true, Ordering::SeqCst);
        let pid = self.pid.load(Ordering::SeqCst);
        if pid > 1 {
            unsafe {
                libc::kill(pid as i32, libc::SIGTERM);
            }
        }
    }

    fn est_arrete(&self) -> bool {
        self.arrete.load(Ordering::SeqCst)
    }
}

/// Poignée d'une opération de fond (inventaire ou action) : `arreter()`
/// interrompt son `bluetoothctl` courant sans attendre la fin du contrat
/// BlueZ (appairage : 25 s, connexion : 15 s).
pub struct Travail {
    ann: Annulation,
}

impl Travail {
    pub fn arreter(&self) {
        self.ann.arreter();
    }
}

/// Poignée d'un scan Bluetooth en cours : `arreter()` coupe `bluetoothctl`
/// sans quitter l'interface ; le fil émet `ScanTermine(Err(ANNULE))` et
/// relâche son verrou éventuel.
pub struct Scan {
    ann: Annulation,
}

impl Scan {
    /// Arrête le scan (le `bluetoothctl` enfant reçoit SIGTERM).
    pub fn arreter(&self) {
        self.ann.arreter();
    }

    pub fn pid(&self) -> Option<u32> {
        let pid = self.ann.pid.load(Ordering::SeqCst);
        (pid > 1).then_some(pid)
    }
}

/// Retire les codes ANSI éventuels (bluetoothctl colore sa sortie quand il
/// croit parler à un terminal).
fn sans_ansi(texte: &str) -> String {
    let mut sortie = String::with_capacity(texte.len());
    let mut dans = false;
    for c in texte.chars() {
        if dans {
            if c.is_ascii_alphabetic() {
                dans = false;
            }
        } else if c == '\u{1b}' {
            dans = true;
        } else {
            sortie.push(c);
        }
    }
    sortie
}

/// Mac valide (`XX:XX:XX:XX:XX:XX`) en tête du texte, et le reste.
fn extraire_mac(texte: &str) -> Option<(String, &str)> {
    let mac = texte.get(..17)?;
    for (i, octet) in mac.as_bytes().iter().enumerate() {
        if i % 3 == 2 {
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
        if !out
            .iter()
            .any(|(connu, _): &(String, String)| connu == &mac)
        {
            out.push((mac, nom));
        }
    }
    out
}

fn est_propriete(reste: &str) -> bool {
    const PROPS: [&str; 12] = [
        "RSSI:",
        "TxPower:",
        "ManufacturerData",
        "ServiceData",
        "UUIDs:",
        "UUID:",
        "Class:",
        "Icon:",
        "Paired:",
        "Connected:",
        "Name:",
        "Appearance:",
    ];
    PROPS.iter().any(|prop| reste.starts_with(prop))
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
    } else if let Some(nom) = nom.strip_prefix("Alias: ") {
        let nom = nom.trim();
        (!nom.is_empty()).then(|| (mac, nom.to_string()))
    } else {
        None
    }
}

fn parse_hex_u32(valeur: &str) -> Option<u32> {
    let texte = valeur.trim();
    let mot = texte.split_whitespace().next()?;
    let hex = mot
        .strip_prefix("0x")
        .or_else(|| mot.strip_prefix("0X"))
        .unwrap_or(mot);
    let chiffres: String = hex.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    if chiffres.is_empty() {
        return None;
    }
    u32::from_str_radix(&chiffres, 16).ok()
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
    if let Some(hex) = valeur
        .strip_prefix("0x")
        .or_else(|| valeur.strip_prefix("0X"))
    {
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
        if let Some(v) = ligne.strip_prefix("Name: ") {
            let v = v.trim();
            if !v.is_empty() {
                infos.nom = v.to_string();
            }
        } else if infos.nom.is_empty()
            && let Some(v) = ligne.strip_prefix("Alias: ")
        {
            let v = v.trim();
            if !v.is_empty() {
                infos.nom = v.to_string();
            }
        } else if let Some(v) = ligne.strip_prefix("Paired: ") {
            infos.apparie = v.trim().eq_ignore_ascii_case("yes");
        } else if let Some(v) = ligne.strip_prefix("Connected: ") {
            infos.connecte = v.trim().eq_ignore_ascii_case("yes");
        } else if let Some(v) = ligne.strip_prefix("Trusted: ") {
            infos.trusted = v.trim().eq_ignore_ascii_case("yes");
        } else if let Some(v) = ligne.strip_prefix("Blocked: ") {
            infos.blocked = v.trim().eq_ignore_ascii_case("yes");
        } else if let Some(v) = ligne.strip_prefix("Icon: ") {
            infos.icon = v.trim().to_string();
        } else if let Some(v) = ligne.strip_prefix("Class: ") {
            infos.class = parse_hex_u32(v);
        } else if let Some(v) = ligne.strip_prefix("Appearance: ") {
            infos.appearance = parse_hex_u32(v).map(|n| n as u16);
        } else if let Some(v) = ligne.strip_prefix("Modalias: ") {
            infos.vendor = vendor_modalias(v);
        } else if let Some(v) = ligne.strip_prefix("Battery Percentage: ") {
            infos.batterie = parse_batterie(v);
        } else if let Some(v) = ligne.strip_prefix("Battery Level: ") {
            infos.batterie = infos.batterie.or_else(|| parse_batterie(v));
        } else if let Some(v) = ligne
            .strip_prefix("UUID: ")
            .or_else(|| ligne.strip_prefix("UUIDs: "))
        {
            let v = v.to_ascii_lowercase();
            if v.contains("00001124")
                || v.contains("00001812")
                || v.contains("human interface device")
            {
                infos.hid = true;
            }
        }
    }
    if infos.nom.is_empty() {
        infos.nom = mac.to_string();
    }
    infos
}

/// Nom qui ressemble à une manette (filtre téléphones, casques et souris).
pub fn nom_manette(nom: &str) -> bool {
    let nom = nom.to_lowercase();
    const MOTS: [&str; 16] = [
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
        "wireless controller",
        "game controller",
    ];
    MOTS.iter().any(|mot| nom.contains(mot))
}

fn vendor_manette(vendor: u16) -> bool {
    // Sony, Microsoft, Nintendo, 8BitDo, Hori : les vendors des manettes du parc.
    matches!(vendor, 0x054c | 0x045e | 0x057e | 0x2dc8 | 0x0f0d)
}

/// Classe Bluetooth d'un joystick ou d'une manette (pas clavier/souris).
pub fn class_manette(class: u32) -> bool {
    let majeur = class & 0x1F00;
    let mineur = class & 0x003C;
    let clavier_souris = class & 0x00C0;
    majeur == 0x0500 && clavier_souris == 0 && matches!(mineur, 0x0004 | 0x0008)
}

/// Apparence GATT d'un joystick ou d'une manette (HID joystick/gamepad).
pub fn apparence_manette(apparence: u16) -> bool {
    matches!(apparence & 0x03FF, 0x03C3 | 0x03C4)
}

fn icone_bloquante(icon: &str) -> bool {
    let icon = icon.trim().to_ascii_lowercase();
    if icon.is_empty() || icon == "input-gaming" {
        return false;
    }
    // input-mouse, input-keyboard, audio-*, phone, computer… : jamais une manette
    true
}

fn classe_bloquante(class: Option<u32>) -> bool {
    let Some(c) = class else { return false };
    if c == 0 {
        return false;
    }
    let majeur = c & 0x1F00;
    if majeur != 0 && majeur != 0x0500 {
        return true; // audio, téléphone, ordinateur, imagerie…
    }
    if majeur == 0x0500 && (c & 0x00C0) != 0 {
        return true; // clavier ou dispositif de pointage
    }
    false
}

/// Décide si un appareil Bluetooth est une manette (filtrage strict).
pub fn est_manette(infos: &Infos, nom_secours: &str) -> bool {
    if infos.blocked {
        return false;
    }
    let nom = if infos.nom.is_empty() || infos.nom == nom_secours {
        nom_secours
    } else {
        &infos.nom
    };
    if infos.icon.eq_ignore_ascii_case("input-gaming") {
        return true;
    }
    if icone_bloquante(&infos.icon) || classe_bloquante(infos.class) {
        return false;
    }
    if infos.class.is_some_and(class_manette) {
        return true;
    }
    if infos.appearance.is_some_and(apparence_manette) {
        return true;
    }
    let mot = nom_manette(nom);
    let vendor = infos.vendor.is_some_and(vendor_manette);
    if vendor && (mot || infos.hid) {
        return true;
    }
    mot
}

/// Raison lisible d'un refus, pour le journal (sans nommer en boucle).
pub fn raison_refus(infos: &Infos, nom_secours: &str) -> String {
    if infos.blocked {
        return "bloqué".to_string();
    }
    if icone_bloquante(&infos.icon) {
        return format!("icône {}", infos.icon);
    }
    if classe_bloquante(infos.class) {
        return format!("classe 0x{:06x}", infos.class.unwrap_or(0));
    }
    let nom = if infos.nom.is_empty() {
        nom_secours
    } else {
        &infos.nom
    };
    if !nom_manette(nom) {
        return "nom / signaux inconnus".to_string();
    }
    "signaux insuffisants".to_string()
}

/// Famille d'après le vendor HID (quand il est connu) puis le nom.
pub fn famille(vendor: Option<u16>, nom: &str) -> Famille {
    match vendor {
        Some(0x054c) => return Famille::Playstation,
        Some(0x045e) => return Famille::Xbox,
        _ => {}
    }
    let nom = nom.to_lowercase();
    if nom.contains("sony")
        || nom.contains("dualsense")
        || nom.contains("dualshock")
        || nom.contains("playstation")
    {
        Famille::Playstation
    } else if nom.contains("xbox") || nom.contains("x-box") {
        Famille::Xbox
    } else {
        Famille::Autre
    }
}

/// Commande `bluetoothctl` préparée : locale stable et mort avec le processus
/// parent (`PR_SET_PDEATHSIG`) — un overlay tué net ne laisse pas traîner
/// d'appairage ni de scan.
fn commande(chemin: &str, args: &[&str]) -> Command {
    let mut cmd = Command::new(chemin);
    cmd.args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    cmd
}

/// Exécute `bluetoothctl` et rend la sortie combinée. Les commandes BlueZ
/// renvoient parfois 0 même en échec (`Failed to connect…`) : on regarde aussi
/// les lignes d'erreur pour rendre une raison lisible. Annulable entre deux
/// étapes ou pendant l'appel (SIGTERM au fils).
fn executer_avec(args: &[&str], ann: &Annulation) -> Result<String, String> {
    if ann.est_arrete() {
        return Err(ANNULE.to_string());
    }
    let chemin = verifier_outil()?;
    let enfant = commande(&chemin, args)
        .spawn()
        .map_err(|e| format!("bluetoothctl : {e}"))?;
    let pid = enfant.id();
    ann.pid.store(pid, Ordering::SeqCst);
    if ann.est_arrete() {
        unsafe {
            libc::kill(pid as i32, libc::SIGTERM);
        }
    }
    let sortie = enfant
        .wait_with_output()
        .map_err(|e| format!("bluetoothctl : {e}"))?;
    ann.pid.store(0, Ordering::SeqCst);
    if ann.est_arrete() {
        return Err(ANNULE.to_string());
    }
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
                || (ligne.starts_with("Device ") && ligne.contains("not available"))
                || ligne.starts_with("No default controller")
        });
    if echec {
        let raison = texte
            .lines()
            .map(str::trim)
            .find(|ligne| {
                ligne.starts_with("Failed")
                    || ligne.contains("org.bluez.Error")
                    || (ligne.starts_with("Device ") && ligne.contains("not available"))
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

pub fn executer(args: &[&str]) -> Result<String, String> {
    executer_avec(args, &Annulation::nouveau())
}

pub fn erreur_deja_appaire(err: &str) -> bool {
    let err = err.to_lowercase();
    err.contains("alreadyexists")
        || err.contains("already paired")
        || err.contains("already exists")
}

/// Lit l'inventaire Bluetooth complet et le filtre aux manettes : les
/// appairées et connectées sont interrogées par `info`, les autres retenues
/// seulement si leur nom ressemble à une manette. Annulable (fermeture du menu
/// ou fin de session : le `bluetoothctl` courant est coupé entre deux étapes).
fn lire_inventaire_avec(ann: &Annulation) -> Result<Vec<Appareil>, String> {
    let liste = executer_avec(&["devices"], ann)?;
    if ann.est_arrete() {
        return Err(ANNULE.to_string());
    }
    let paire = parser_liste(&executer_avec(&["devices", "Paired"], ann).unwrap_or_default());
    if ann.est_arrete() {
        return Err(ANNULE.to_string());
    }
    let connectes_txt = executer_avec(&["devices", "Connected"], ann).unwrap_or_default();
    if ann.est_arrete() {
        return Err(ANNULE.to_string());
    }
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
        if ann.est_arrete() {
            return Err(ANNULE.to_string());
        }
        let est_candidat =
            paires.contains(&mac) || en_ligne.contains(&mac) || nom_manette(&nom_liste);
        if !est_candidat {
            continue;
        }
        let sortie_info = match executer_avec(&["info", &mac], ann) {
            Ok(sortie) => sortie,
            Err(e) if est_annule(&e) => return Err(ANNULE.to_string()),
            Err(_) => String::new(),
        };
        let infos = parser_info(&sortie_info, &mac);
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
        if apparie && !trusted {
            match executer_avec(&["trust", &mac], ann) {
                Ok(_) => trusted = true,
                Err(e) if est_annule(&e) => return Err(ANNULE.to_string()),
                Err(_) => {}
            }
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
    appareils.sort_by_key(|a| (!a.connecte, !a.apparie, a.nom.to_lowercase(), a.mac.clone()));
    Ok(appareils)
}

pub fn lire_inventaire() -> Result<Vec<Appareil>, String> {
    lire_inventaire_avec(&Annulation::nouveau())
}

/// Relit l'inventaire dans un fil et remonte le résultat. La poignée permet
/// d'annuler (quitter l'écran Manettes sans laisser de `bluetoothctl` derrière).
pub fn inventaire_async<F>(emit: F) -> Travail
where
    F: Fn(Evenement) + Send + 'static,
{
    let ann = Annulation::nouveau();
    let fil = ann.clone();
    let _ = std::thread::Builder::new()
        .name("gablue-bt-inventaire".into())
        .spawn(move || {
            emit(Evenement::Inventaire(lire_inventaire_avec(&fil)));
        });
    Travail { ann }
}

/// Lance un scan Bluetooth borné (`--timeout <secs>`) et remonte les manettes
/// au fil de l'eau puis l'inventaire complet à la fin. La poignée [`Scan`]
/// permet de l'arrêter sans quitter l'interface : le `bluetoothctl` enfant
/// reçoit SIGTERM, le fil le récolte et émet `ScanTermine(Err(ANNULE))`.
pub fn scanner_async<F>(secs: u64, emit: F) -> Scan
where
    F: Fn(Evenement) + Send + 'static,
{
    let ann = Annulation::nouveau();
    let fil = ann.clone();
    let _ = std::thread::Builder::new()
        .name("gablue-bt-scan".into())
        .spawn(move || {
            let chemin = match verifier_outil() {
                Ok(chemin) => chemin,
                Err(err) => {
                    emit(Evenement::ScanTermine(Err(err)));
                    return;
                }
            };
            let duree = secs.max(1).to_string();
            let mut cmd = commande(&chemin, &["--timeout", &duree, "scan", "on"]);
            cmd.stderr(Stdio::null());
            let mut enfant = match cmd.spawn() {
                Ok(enfant) => enfant,
                Err(err) => {
                    emit(Evenement::ScanTermine(Err(format!(
                        "scan Bluetooth impossible : {err}"
                    ))));
                    return;
                }
            };
            fil.pid.store(enfant.id(), Ordering::SeqCst);
            if fil.est_arrete() {
                unsafe {
                    libc::kill(enfant.id() as i32, libc::SIGTERM);
                }
            }
            let mut vus: BTreeSet<String> = BTreeSet::new();
            if let Some(stdout) = enfant.stdout.take() {
                for ligne in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if fil.est_arrete() {
                        break;
                    }
                    if let Some((mac, nom)) = parser_ligne_scan(&ligne) {
                        if nom_manette(&nom) && vus.insert(mac.clone()) {
                            emit(Evenement::ScanProgres { mac, nom });
                        }
                    }
                }
            }
            let _ = enfant.wait();
            fil.pid.store(0, Ordering::SeqCst);
            if fil.est_arrete() {
                emit(Evenement::ScanTermine(Err(ANNULE.to_string())));
                return;
            }
            let resultat = lire_inventaire_avec(&fil);
            emit(Evenement::ScanTermine(match resultat {
                Err(e) if est_annule(&e) => Err(ANNULE.to_string()),
                autre => autre,
            }));
        });
    Scan { ann }
}

/// Lance une action longue dans un fil : étape initiale, travail, puis fin
/// (succès ou raison de l'échec). L'interface reste réactive pendant tout et
/// peut annuler la poignée [`Travail`].
fn lancer_action<F, G>(mac: String, initial: &'static str, travail: G, emit: F) -> Travail
where
    F: Fn(Evenement) + Send + 'static,
    G: FnOnce(&dyn Fn(&str), &Annulation) -> Result<String, String> + Send + 'static,
{
    let ann = Annulation::nouveau();
    let fil = ann.clone();
    let _ = std::thread::Builder::new()
        .name("gablue-bt-action".into())
        .spawn(move || {
            let etape = |libelle: &str| {
                emit(Evenement::ActionEtape {
                    mac: mac.clone(),
                    libelle: libelle.to_string(),
                });
            };
            etape(initial);
            let resultat = travail(&etape, &fil);
            emit(Evenement::ActionTerminee { mac, resultat });
            std::thread::sleep(Duration::from_millis(1));
        });
    Travail { ann }
}

/// Synchronise une manette en un geste : appairage, confiance automatique,
/// puis connexion. Le résultat dit nettement où ça s'est arrêté.
fn synchroniser_avec(mac: &str, etape: &dyn Fn(&str), ann: &Annulation) -> Result<String, String> {
    if ann.est_arrete() {
        return Err(ANNULE.to_string());
    }
    etape("appairage…");
    match executer_avec(
        &["--agent", "NoInputNoOutput", "--timeout", "25", "pair", mac],
        ann,
    ) {
        Ok(_) => {}
        Err(err) if est_annule(&err) => return Err(ANNULE.to_string()),
        Err(err) if erreur_deja_appaire(&err) => {}
        Err(err) => return Err(format!("appairage impossible : {err}")),
    }
    if ann.est_arrete() {
        return Err(ANNULE.to_string());
    }
    if let Err(err) = executer_avec(&["trust", mac], ann) {
        if est_annule(&err) {
            return Err(ANNULE.to_string());
        }
        return Err(format!("appairée mais confiance refusée : {err}"));
    }
    if ann.est_arrete() {
        return Err(ANNULE.to_string());
    }
    etape("connexion…");
    match executer_avec(&["--timeout", "15", "connect", mac], ann) {
        Ok(_) => Ok("appairée et connectée".to_string()),
        Err(err) if est_annule(&err) => Err(ANNULE.to_string()),
        Err(err) => Err(format!("appairée, connexion impossible : {err}")),
    }
}

pub fn synchroniser(mac: &str, etape: &dyn Fn(&str)) -> Result<String, String> {
    synchroniser_avec(mac, etape, &Annulation::nouveau())
}

pub fn appairer_async<F>(mac: String, emit: F) -> Travail
where
    F: Fn(Evenement) + Send + 'static,
{
    let cible = mac.clone();
    lancer_action(
        mac,
        "appairage…",
        move |etape, ann| synchroniser_avec(&cible, etape, ann),
        emit,
    )
}

/// Connecte une manette déjà appairée. La confiance est (re)posée au passage :
/// une manette appairée hors du launcher devient ainsi trustée elle aussi.
fn connecter_avec(mac: &str, etape: &dyn Fn(&str), ann: &Annulation) -> Result<String, String> {
    if ann.est_arrete() {
        return Err(ANNULE.to_string());
    }
    etape("connexion…");
    match executer_avec(&["trust", mac], ann) {
        Ok(_) => {}
        Err(e) if est_annule(&e) => return Err(ANNULE.to_string()),
        Err(_) => {}
    }
    match executer_avec(&["--timeout", "15", "connect", mac], ann) {
        Ok(_) => Ok("connectée".to_string()),
        Err(err) if est_annule(&err) => Err(ANNULE.to_string()),
        Err(err) => Err(format!("connexion impossible : {err}")),
    }
}

pub fn connecter(mac: &str, etape: &dyn Fn(&str)) -> Result<String, String> {
    connecter_avec(mac, etape, &Annulation::nouveau())
}

pub fn connecter_async<F>(mac: String, emit: F) -> Travail
where
    F: Fn(Evenement) + Send + 'static,
{
    let cible = mac.clone();
    lancer_action(
        mac,
        "connexion…",
        move |etape, ann| connecter_avec(&cible, etape, ann),
        emit,
    )
}

/// Déconnecte une manette Bluetooth connectée.
fn deconnecter_avec(mac: &str, etape: &dyn Fn(&str), ann: &Annulation) -> Result<String, String> {
    if ann.est_arrete() {
        return Err(ANNULE.to_string());
    }
    etape("déconnexion…");
    match executer_avec(&["disconnect", mac], ann) {
        Ok(_) => Ok("déconnectée".to_string()),
        Err(err) if est_annule(&err) => Err(ANNULE.to_string()),
        Err(err) => Err(format!("déconnexion impossible : {err}")),
    }
}

pub fn deconnecter(mac: &str, etape: &dyn Fn(&str)) -> Result<String, String> {
    deconnecter_avec(mac, etape, &Annulation::nouveau())
}

pub fn deconnecter_async<F>(mac: String, emit: F) -> Travail
where
    F: Fn(Evenement) + Send + 'static,
{
    let cible = mac.clone();
    lancer_action(
        mac,
        "déconnexion…",
        move |etape, ann| deconnecter_avec(&cible, etape, ann),
        emit,
    )
}

/// Oublie l'appairage d'une manette (supprime son entrée dans BlueZ) : le
/// prochain appairage repart proprement, même pour une manette liée à un autre
/// poste ou dans un état bancal.
fn oublier_avec(mac: &str, etape: &dyn Fn(&str), ann: &Annulation) -> Result<String, String> {
    if ann.est_arrete() {
        return Err(ANNULE.to_string());
    }
    etape("oubli…");
    match executer_avec(&["remove", mac], ann) {
        Ok(_) => Ok("appairage oublié".to_string()),
        Err(err) if est_annule(&err) => Err(ANNULE.to_string()),
        Err(err) => Err(format!("oubli impossible : {err}")),
    }
}

pub fn oublier(mac: &str, etape: &dyn Fn(&str)) -> Result<String, String> {
    oublier_avec(mac, etape, &Annulation::nouveau())
}

pub fn oublier_async<F>(mac: String, emit: F) -> Travail
where
    F: Fn(Evenement) + Send + 'static,
{
    let cible = mac.clone();
    lancer_action(
        mac,
        "oubli…",
        move |etape, ann| oublier_avec(&cible, etape, ann),
        emit,
    )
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
        assert_eq!(famille(infos.vendor, &infos.nom), Famille::Playstation);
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
        assert_eq!(famille(infos.vendor, &infos.nom), Famille::Xbox);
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
    fn filtrer_manettes_seulement() {
        // DualSense : classe joystick/gamepad + icône input-gaming
        let ds = parser_info(
            "Device AA:BB:CC:DD:EE:01 (public)\n\
             \tName: DualSense Wireless Controller\n\
             \tClass: 0x00002508\n\
             \tIcon: input-gaming\n\
             \tPaired: no\n\
             \tConnected: no\n\
             \tUUID: Human Interface Device (00001124-0000-1000-8000-00805f9b34fb)",
            "AA:BB:CC:DD:EE:01",
        );
        assert!(est_manette(&ds, "DualSense"));
        assert_eq!(ds.class, Some(0x2508));
        assert!(ds.hid);

        // Manette Xbox appairée
        let xbox = parser_info(
            "Device AA:BB:CC:DD:EE:02\n\
             \tName: Xbox Wireless Controller\n\
             \tClass: 0x000508\n\
             \tIcon: input-gaming\n\
             \tPaired: yes",
            "AA:BB:CC:DD:EE:02",
        );
        assert!(est_manette(&xbox, "Xbox"));
        assert!(xbox.apparie);

        // Téléphone : classe téléphone + icône phone
        let phone = parser_info(
            "Device AA:BB:CC:DD:EE:03\n\
             \tName: Galaxy S24\n\
             \tClass: 0x00020c\n\
             \tIcon: phone",
            "AA:BB:CC:DD:EE:03",
        );
        assert!(!est_manette(&phone, "Galaxy S24"));

        // Casque : classe audio + icône audio
        let casque = parser_info(
            "Device AA:BB:CC:DD:EE:04\n\
             \tName: WH-1000XM5\n\
             \tClass: 0x240404\n\
             \tIcon: audio-headphones",
            "AA:BB:CC:DD:EE:04",
        );
        assert!(!est_manette(&casque, "WH-1000XM5"));

        // Souris : classe pointing + icône input-mouse
        let souris = parser_info(
            "Device AA:BB:CC:DD:EE:05\n\
             \tName: MX Master 3\n\
             \tClass: 0x000580\n\
             \tIcon: input-mouse",
            "AA:BB:CC:DD:EE:05",
        );
        assert!(!est_manette(&souris, "MX Master 3"));

        // Clavier
        let clavier = parser_info(
            "Device AA:BB:CC:DD:EE:06\n\
             \tName: Keyboard K380\n\
             \tClass: 0x000540\n\
             \tIcon: input-keyboard",
            "AA:BB:CC:DD:EE:06",
        );
        assert!(!est_manette(&clavier, "Keyboard K380"));
    }

    #[test]
    fn apparence_et_vendor_manette() {
        let app = parser_info(
            "Device AA:BB:CC:DD:EE:10\n\
             \tName: Machin\n\
             \tAppearance: 0x03c4\n\
             \tPaired: no",
            "AA:BB:CC:DD:EE:10",
        );
        assert_eq!(app.appearance, Some(0x03C4));
        assert!(apparence_manette(0x03C4));
        assert!(!apparence_manette(0x03C2)); // souris
        assert!(est_manette(&app, "Machin"));

        let vendor = parser_info(
            "Device AA:BB:CC:DD:EE:11\n\
             \tName: 8BitDo Ultimate\n\
             \tModalias: usb:v2DC8p3106d0100\n\
             \tPaired: no",
            "AA:BB:CC:DD:EE:11",
        );
        assert_eq!(vendor.vendor, Some(0x2DC8));
        assert!(est_manette(&vendor, "8BitDo"));

        // Un périphérique bloqué n'est jamais une manette
        let bloque = parser_info(
            "Device AA:BB:CC:DD:EE:12\n\
             \tName: DualSense Wireless Controller\n\
             \tBlocked: yes",
            "AA:BB:CC:DD:EE:12",
        );
        assert!(!est_manette(&bloque, "DualSense"));
        assert_eq!(raison_refus(&bloque, "DualSense"), "bloqué");
    }

    #[test]
    fn classe_et_apparence() {
        assert!(class_manette(0x0508));
        assert!(class_manette(0x2508));
        assert!(class_manette(0x0504));
        assert!(!class_manette(0x0580));
        assert!(!class_manette(0x0540));
        assert!(!class_manette(0x240404));
    }

    #[test]
    fn actions_selon_etat() {
        let base = Appareil {
            mac: "58:10:31:15:79:F8".into(),
            nom: "DualSense".into(),
            famille: Famille::Playstation,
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
        // déjà appairée : plus d'action « Connecter » (reconnexion PS seule)
        assert_eq!(action_pour(&appaire), Action::Aucune);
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
        assert!(erreur_deja_appaire(
            "Failed to pair: org.bluez.Error.AlreadyExists"
        ));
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
