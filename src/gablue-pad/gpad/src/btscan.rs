//! Scan Bluetooth et appairage automatique des manettes.
//!
//! Le même code sert au **mode jeu** (choix automatique tant qu'aucune manette
//! n'est connectée) et à la **page MANETTES** de l'overlay (recherche
//! `--manual` sans timeout : associe toutes les manettes trouvées jusqu'à
//! l'arrêt manuel ou la fermeture de la page). Il tourne dans un processus
//! court, lancé par `gpad-trigger` (auto) ou par `gpad` (manuel), et publie son
//! état dans un fichier `clé=valeur` relu par l'interface.
//!
//! BlueZ seulement (`bluetoothctl`), aucun démon supplémentaire. Filtrer
//! strictement : une manette est reconnue par l'icône BlueZ `input-gaming`,
//! la classe Bluetooth (joystick/gamepad), l'apparence (joystick/gamepad), un
//! vendor de manette connu + HID, ou un nom de famille connue (DualSense,
//! DualShock, Xbox, Switch, 8BitDo…). Un téléphone, un casque, une souris ou un
//! clavier ne sont jamais appairés et ne sont journalisés qu'une fois.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

// Parsing BlueZ, filtre strict des manettes et appels `bluetoothctl` vivent
// dans la crate partagée `gablue-pads` (une seule copie avec `glauncher`).
use gablue_pads::{
    Infos, erreur_deja_appaire, est_manette, executer, parser_info, parser_ligne_scan,
    raison_refus,
};

/// Durée d'un scan automatique (secondes), surchargeable au banc.
const SCAN_AUTO_DEF: u64 = 20;
/// Pause entre deux scans automatiques (secondes), surchargeable au banc.
const PAUSE_AUTO_DEF: u64 = 5;
/// Délai de grâce avant d'appairer un appareil inconnu : laisse une manette
/// déjà appairée réapparaître et être reconnectée en priorité.
const GRACE_PAIR_MS_DEF: u64 = 1000;
/// Délai avant de retenter une manette qui vient d'échouer (secondes).
const COOLDOWN_ECHEC_SECS: u64 = 30;

/// État du parcours, publié dans le fichier d'état.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Scan,
    Trouve,
    Appairage,
    Connexion,
    Connecte,
    Pause,
    Erreur,
    Arrete,
}

impl Phase {
    pub fn cle(self) -> &'static str {
        match self {
            Phase::Scan => "scan",
            Phase::Trouve => "found",
            Phase::Appairage => "pairing",
            Phase::Connexion => "connecting",
            Phase::Connecte => "connected",
            Phase::Pause => "paused",
            Phase::Erreur => "error",
            Phase::Arrete => "stopped",
        }
    }

    pub fn depuis(texte: &str) -> Option<Self> {
        Some(match texte.trim().to_ascii_lowercase().as_str() {
            "scan" => Phase::Scan,
            "found" => Phase::Trouve,
            "pairing" => Phase::Appairage,
            "connecting" => Phase::Connexion,
            "connected" => Phase::Connecte,
            "paused" => Phase::Pause,
            "error" => Phase::Erreur,
            "stopped" => Phase::Arrete,
            _ => return None,
        })
    }
}

/// État partagé entre le helper de scan et l'interface (`gpad`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EtatScan {
    pub pid: u32,
    pub mode: String,
    pub phase: Phase,
    pub mac: String,
    pub nom: String,
    pub trouves: u32,
    pub message: String,
}

/// Texte principal affiché sur l'écran d'attente et dans le menu de scan.
pub fn libelle_etat(etat: &EtatScan) -> String {
    let nom = if etat.nom.is_empty() {
        etat.mac.clone()
    } else {
        etat.nom.clone()
    };
    match etat.phase {
        Phase::Scan | Phase::Pause => "RECHERCHE DE MANETTE...".to_string(),
        Phase::Trouve => format!("MANETTE TROUVEE : {nom}"),
        Phase::Appairage => format!("APPAIRAGE : {nom}"),
        Phase::Connexion => format!("CONNEXION : {nom}"),
        Phase::Connecte => format!("MANETTE CONNECTEE : {nom}"),
        Phase::Erreur => {
            if etat.message.is_empty() {
                "ERREUR BLUETOOTH".to_string()
            } else {
                format!("ERREUR BLUETOOTH : {}", etat.message)
            }
        }
        Phase::Arrete => "SCAN ARRETE".to_string(),
    }
}

/// Seconde ligne : nombre de manettes repérées pendant ce scan.
pub fn libelle_trouves(etat: Option<&EtatScan>) -> String {
    format!(
        "APPAREILS TROUVES : {}",
        etat.map(|e| e.trouves).unwrap_or(0)
    )
}

/// Chemin par défaut du fichier d'état (surcharge `GPAD_BT_STATE`).
pub fn chemin_etat() -> PathBuf {
    if let Ok(p) = std::env::var("GPAD_BT_STATE") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    let base = std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|v| !v.is_empty())
        .map(|v| format!("{v}/gablue"))
        .unwrap_or_else(|| format!("/tmp/gablue-{}", unsafe { libc::getuid() }));
    PathBuf::from(base).join("gpad-btscan.state")
}

fn chemin_verrou(chemin_etat: &Path) -> PathBuf {
    let mut nom = chemin_etat.as_os_str().to_os_string();
    nom.push(".lock");
    PathBuf::from(nom)
}

fn sanitiser(valeur: &str) -> String {
    valeur
        .chars()
        .map(|c| if c == '\n' || c == '\r' || c == '\0' { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

impl EtatScan {
    pub fn ecrire_dans(&self, chemin: &Path) -> std::io::Result<()> {
        if let Some(parent) = chemin.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut txt = String::new();
        txt.push_str(&format!("pid={}\n", self.pid));
        txt.push_str(&format!("mode={}\n", sanitiser(&self.mode)));
        txt.push_str(&format!("phase={}\n", self.phase.cle()));
        txt.push_str(&format!("mac={}\n", sanitiser(&self.mac)));
        txt.push_str(&format!("nom={}\n", sanitiser(&self.nom)));
        txt.push_str(&format!("trouves={}\n", self.trouves));
        txt.push_str(&format!("message={}\n", sanitiser(&self.message)));
        let tmp = chemin.with_extension(format!("tmp.{}", std::process::id()));
        fs::write(&tmp, txt)?;
        fs::rename(&tmp, chemin)
    }

    pub fn lire_depuis(chemin: &Path) -> Option<Self> {
        let texte = fs::read_to_string(chemin).ok()?;
        let mut etat = EtatScan {
            mode: String::new(),
            phase: Phase::Scan,
            ..Default::default()
        };
        for ligne in texte.lines() {
            let Some((cle, valeur)) = ligne.split_once('=') else {
                continue;
            };
            let valeur = valeur.trim();
            match cle.trim() {
                "pid" => etat.pid = valeur.parse().unwrap_or(0),
                "mode" => etat.mode = valeur.to_string(),
                "phase" => etat.phase = Phase::depuis(valeur).unwrap_or(Phase::Scan),
                "mac" => etat.mac = valeur.to_string(),
                "nom" => etat.nom = valeur.to_string(),
                "trouves" => etat.trouves = valeur.parse().unwrap_or(0),
                "message" => etat.message = valeur.to_string(),
                _ => {}
            }
        }
        Some(etat)
    }
}

/// Le processus `pid` existe-t-il encore ?
pub fn process_vivant(pid: u32) -> bool {
    if pid <= 1 {
        return false;
    }
    Path::new(&format!("/proc/{pid}")).exists()
}

/// Arrête le helper de scan et le laisse le temps de rendre la main.
pub fn arreter(pid: u32) {
    if pid > 1 {
        unsafe {
            libc::kill(pid as i32, libc::SIGTERM);
        }
    }
}

pub fn attendre_mort(pid: u32, delai: Duration) {
    let debut = Instant::now();
    while process_vivant(pid) && debut.elapsed() < delai {
        std::thread::sleep(Duration::from_millis(20));
    }
    if process_vivant(pid) && pid > 1 {
        unsafe {
            libc::kill(pid as i32, libc::SIGKILL);
        }
    }
}

fn duree_env(nom: &str, defaut: u64, min: u64, max: u64) -> u64 {
    std::env::var(nom)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| *v >= min && *v <= max)
        .unwrap_or(defaut)
}

fn grace_pair_ms() -> u64 {
    duree_env("GPAD_BT_GRACE_MS", GRACE_PAIR_MS_DEF, 0, 5000)
}

struct Verrou {
    _fichier: fs::File,
}

fn prendre_verrou(chemin: &Path, mode_manuel: bool) -> Result<Verrou, String> {
    let verrou = chemin_verrou(chemin);
    if let Some(parent) = verrou.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let fichier = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&verrou)
        .map_err(|e| format!("verrou {verrou:?} : {e}"))?;
    let moi = std::process::id();
    if mode_manuel {
        // Le scan manuel est prioritaire : coupe un éventuel scan automatique
        // encore en cours avant de prendre le verrou.
        if let Some(etat) = EtatScan::lire_depuis(chemin) {
            if etat.pid > 1 && etat.pid != moi && etat.mode != "manual" && process_vivant(etat.pid) {
                eprintln!(
                    "[gpad-btscan] scan auto {} cede la place au scan manuel",
                    etat.pid
                );
                arreter(etat.pid);
                attendre_mort(etat.pid, Duration::from_millis(1200));
            }
        }
    }
    let essais = if mode_manuel { 30 } else { 3 };
    for _ in 0..essais {
        let rc = unsafe { libc::flock(fichier.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            return Ok(Verrou { _fichier: fichier });
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("un scan Bluetooth est déjà en cours".to_string())
}

/// Statut d'une passe de scan.
enum Passe {
    Connecte,
    CycleFini,
    Erreur(String),
}

struct Session {
    etat: EtatScan,
    chemin: PathBuf,
    outil: String,
    manuel: bool,
    trouves: HashSet<String>,
    ignores: HashSet<String>,
    vus: HashMap<String, String>,
    echecs: HashMap<String, Instant>,
    deja_tentes: HashMap<String, Instant>,
    /// Manettes déjà appairées/connectées pendant ce scan manuel : on les
    /// ignore ensuite pour continuer à associer les autres.
    associes: HashSet<String>,
}

impl Session {
    fn ecrire(&self, phase: Phase) {
        let mut e = self.etat.clone();
        e.phase = phase;
        let _ = e.ecrire_dans(&self.chemin);
    }

    fn log(&self, message: &str) {
        eprintln!("[gpad-btscan] {message}");
    }

    fn cooldown(&self, mac: &str) -> bool {
        self.echecs
            .get(mac)
            .is_some_and(|t| t.elapsed() < Duration::from_secs(COOLDOWN_ECHEC_SECS))
    }

    fn marquer_echec(&mut self, mac: &str, raison: &str) {
        self.echecs.insert(mac.to_string(), Instant::now());
        self.etat.message = raison.to_string();
        self.ecrire(Phase::Scan);
    }

    fn succes(&mut self, mac: &str, nom: &str) -> Passe {
        self.associes.insert(mac.to_string());
        self.etat.mac = mac.to_string();
        self.etat.nom = nom.to_string();
        self.etat.message.clear();
        self.ecrire(Phase::Connecte);
        self.log(&format!("CONNECTE {mac} ({nom})"));
        Passe::Connecte
    }

    /// Relance une manette déjà appairée (jamais de re-pairing).
    fn reconnecter(&mut self, mac: &str, nom: &str, infos: &Infos) -> Passe {
        if infos.connecte {
            return self.succes(mac, nom);
        }
        self.etat.mac = mac.to_string();
        self.etat.nom = nom.to_string();
        self.ecrire(Phase::Connexion);
        self.log(&format!("RECONNEXION {mac} ({nom})"));
        if let Err(e) = executer(&["trust", mac]) {
            self.log(&format!("trust {mac} refuse (connexion tentee) : {e}"));
        }
        match executer(&["--timeout", "15", "connect", mac]) {
            Ok(_) => self.succes(mac, nom),
            Err(e) => {
                self.log(&format!("ECHEC connexion {mac} ({nom}) : {e}"));
                self.marquer_echec(mac, &e);
                Passe::CycleFini
            }
        }
    }

    /// Appaire puis connecte une manette inconnue (jamais appelée pour un
    /// appareil qui n'a pas passé le filtre `est_manette`).
    fn appairer(&mut self, mac: &str, nom: &str) -> Passe {
        self.etat.mac = mac.to_string();
        self.etat.nom = nom.to_string();
        self.ecrire(Phase::Appairage);
        self.log(&format!("APPAIRAGE {mac} ({nom})"));
        match executer(&[
            "--agent",
            "NoInputNoOutput",
            "--timeout",
            "25",
            "pair",
            mac,
        ]) {
            Ok(_) => {}
            Err(e) if erreur_deja_appaire(&e) => {}
            Err(e) => {
                self.log(&format!("ECHEC appairage {mac} ({nom}) : {e}"));
                self.marquer_echec(mac, &e);
                return Passe::CycleFini;
            }
        }
        if let Err(e) = executer(&["trust", mac]) {
            self.log(&format!("trust {mac} refuse (connexion tentee) : {e}"));
        }
        self.ecrire(Phase::Connexion);
        self.log(&format!("CONNEXION {mac} ({nom})"));
        match executer(&["--timeout", "15", "connect", mac]) {
            Ok(_) => self.succes(mac, nom),
            Err(e) => {
                self.log(&format!("ECHEC connexion {mac} ({nom}) : {e}"));
                self.marquer_echec(mac, &e);
                Passe::CycleFini
            }
        }
    }

    /// Traite les manettes inconnues dont le délai de grâce est écoulé.
    fn appairer_en_attente(
        &mut self,
        attente: &mut BTreeMap<String, (String, Instant)>,
    ) -> Option<Passe> {
        let grace = Duration::from_millis(grace_pair_ms());
        let maintenant = Instant::now();
        let dues: Vec<(String, String)> = attente
            .iter()
            .filter(|(_, (_, quand))| maintenant.duration_since(*quand) >= grace)
            .map(|(mac, (nom, _))| (mac.clone(), nom.clone()))
            .collect();
        for (mac, nom) in dues {
            attente.remove(&mac);
            if self.cooldown(&mac) {
                continue;
            }
            let p = self.appairer(&mac, &nom);
            match p {
                Passe::Connecte => return Some(Passe::Connecte),
                _ => {
                    attente.remove(&mac);
                }
            }
        }
        None
    }

    fn lancer_scan(&self) -> Result<(Child, Option<ChildStdin>, mpsc::Receiver<String>), String> {
        let mut cmd = Command::new(&self.outil);
        if self.manuel {
            // Mode interactif : `scan on` reste actif sans timeout ; le helper
            // vit jusqu'à l'arrêt manuel ou la connexion d'une manette.
            cmd.env("LC_ALL", "C")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
        } else {
            let secs = duree_env(
                "GPAD_BT_SCAN_SECS",
                SCAN_AUTO_DEF,
                1,
                300,
            )
            .to_string();
            cmd.args(["--timeout", &secs, "scan", "on"])
                .env("LC_ALL", "C")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
        }
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let mut enfant = cmd
            .spawn()
            .map_err(|e| format!("scan Bluetooth impossible : {e}"))?;
        let stdin = if self.manuel {
            let mut entree = enfant.stdin.take();
            if let Some(e) = &mut entree {
                let _ = e.write_all(b"scan on\n");
                let _ = e.flush();
            }
            entree
        } else {
            None
        };
        let (tx, rx) = mpsc::channel();
        if let Some(sortie) = enfant.stdout.take() {
            let tx = tx.clone();
            std::thread::spawn(move || {
                for ligne in BufReader::new(sortie).lines().map_while(Result::ok) {
                    if tx.send(ligne).is_err() {
                        break;
                    }
                }
            });
        }
        if let Some(err) = enfant.stderr.take() {
            let tx = tx.clone();
            std::thread::spawn(move || {
                for ligne in BufReader::new(err).lines().map_while(Result::ok) {
                    if tx.send(ligne).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        Ok((enfant, stdin, rx))
    }

    fn arreter_scan(enfant: &mut Child) {
        let _ = enfant.kill();
        let _ = enfant.wait();
    }

    fn une_passe(&mut self, rx: &mpsc::Receiver<String>, enfant: &mut Child) -> Passe {
        let mut attente: BTreeMap<String, (String, Instant)> = BTreeMap::new();
        let fin_cycle = if self.manuel {
            None
        } else {
            Some(Instant::now() + Duration::from_secs(duree_env("GPAD_BT_SCAN_SECS", SCAN_AUTO_DEF, 1, 300)))
        };
        loop {
            if let Some(p) = self.appairer_en_attente(&mut attente) {
                if matches!(p, Passe::Connecte) {
                    if self.manuel {
                        // recherche continue : associe les autres manettes
                        std::thread::sleep(Duration::from_millis(900));
                        self.ecrire(Phase::Scan);
                        continue;
                    }
                    Self::arreter_scan(enfant);
                }
                return p;
            }
            if let Some(fin) = fin_cycle {
                if Instant::now() >= fin {
                    Self::arreter_scan(enfant);
                    return Passe::CycleFini;
                }
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(ligne) => {
                    if let Some((mac, nom)) = parser_ligne_scan(&ligne) {
                        if attente.contains_key(&mac) {
                            if let Some((n, _)) = attente.get_mut(&mac) {
                                *n = nom;
                            }
                            continue;
                        }
                        // Première rencontre : on note, mais l'appairage
                        // attend la grâce (priorité à une manette appairée).
                        if self.associes.contains(&mac)
                            || self.ignores.contains(&mac)
                            || self.cooldown(&mac)
                        {
                            continue;
                        }
                        if self.deja_tentes.contains_key(&mac) {
                            continue;
                        }
                        // Sonde `info` maintenant : filtre strict AVANT toute
                        // mise en attente (un téléphone ne doit jamais y entrer).
                        if self.vus.get(&mac).is_some_and(|n| n == &nom) {
                            continue;
                        }
                        self.vus.insert(mac.clone(), nom.clone());
                        let Ok(sortie) = executer(&["info", &mac]) else {
                            continue;
                        };
                        let infos = parser_info(&sortie, &mac);
                        let nom_final = if infos.nom.is_empty() || infos.nom == mac {
                            nom.clone()
                        } else {
                            infos.nom.clone()
                        };
                        if !est_manette(&infos, &nom) {
                            if self.ignores.insert(mac.clone()) {
                                self.log(&format!(
                                    "IGNORE {mac} ({nom_final}) : {}",
                                    raison_refus(&infos, &nom)
                                ));
                            }
                            continue;
                        }
                        if self.trouves.insert(mac.clone()) {
                            self.etat.trouves = self.trouves.len() as u32;
                            self.log(&format!("TROUVE {mac} ({nom_final})"));
                        }
                        if infos.apparie {
                            self.deja_tentes.insert(mac.clone(), Instant::now());
                            let p = self.reconnecter(&mac, &nom_final, &infos);
                            if matches!(p, Passe::Connecte) {
                                if self.manuel {
                                    std::thread::sleep(Duration::from_millis(900));
                                    self.ecrire(Phase::Scan);
                                    continue;
                                }
                                Self::arreter_scan(enfant);
                                return p;
                            }
                            continue;
                        }
                        self.deja_tentes.insert(mac.clone(), Instant::now());
                        self.etat.mac = mac.clone();
                        self.etat.nom = nom_final.clone();
                        self.ecrire(Phase::Trouve);
                        attente.insert(mac, (nom_final, Instant::now()));
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    let _ = enfant.wait();
                    return if self.manuel {
                        Passe::Erreur("scan Bluetooth interrompu".to_string())
                    } else {
                        Passe::CycleFini
                    };
                }
            }
        }
    }
}

/// Exécute le helper de scan : `manuel = false` boucle sur des scans bornés
/// (20 s + pause 5 s) ; `manuel = true` scanne sans timeout jusqu'à l'arrêt
/// du processus ou la connexion d'une manette. Retourne le code de sortie.
pub fn executer_scan(manuel: bool, chemin: &Path) -> i32 {
    let pid = std::process::id();
    let verrou = match prendre_verrou(chemin, manuel) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[gpad-btscan] {e}");
            return 3;
        }
    };
    let outil = gablue_pads::outil();
    if !Path::new(&outil).exists() {
        eprintln!("[gpad-btscan] bluetoothctl absent ({outil})");
        if manuel {
            let etat = EtatScan {
                pid,
                mode: "manual".to_string(),
                phase: Phase::Erreur,
                message: format!("bluetoothctl absent ({outil})"),
                ..Default::default()
            };
            let _ = etat.ecrire_dans(chemin);
        }
        drop(verrou);
        return 1;
    }
    let mode = if manuel { "manual" } else { "auto" }.to_string();
    eprintln!(
        "[gpad-btscan] demarrage mode={mode} pid={pid} etat={}",
        chemin.display()
    );
    let mut session = Session {
        etat: EtatScan {
            pid,
            mode: mode.clone(),
            phase: Phase::Scan,
            ..Default::default()
        },
        chemin: chemin.to_path_buf(),
        outil,
        manuel,
        trouves: HashSet::new(),
        ignores: HashSet::new(),
        vus: HashMap::new(),
        echecs: HashMap::new(),
        deja_tentes: HashMap::new(),
        associes: HashSet::new(),
    };
    let _ = executer(&["power", "on"]);
    loop {
        session.vus.clear();
        session.deja_tentes.clear();
        session.ecrire(Phase::Scan);
        let (mut enfant, _stdin, rx) = match session.lancer_scan() {
            Ok(v) => v,
            Err(e) => {
                session.log(&e);
                session.etat.message = e;
                session.ecrire(Phase::Erreur);
                if manuel {
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                }
                std::thread::sleep(Duration::from_secs(duree_env(
                    "GPAD_BT_PAUSE_SECS",
                    PAUSE_AUTO_DEF,
                    1,
                    120,
                )));
                continue;
            }
        };
        let resultat = session.une_passe(&rx, &mut enfant);
        let _ = enfant.wait();
        match resultat {
            Passe::Connecte => {
                // Le scan est coupé ; le processus reste en veille pour que
                // l'état `connected` soit lu par l'interface, puis il est
                // arrêté par gpad (manuel) ou gpad-trigger (auto, dès que le
                // node evdev apparaît). En auto seul, filet : si aucune manette
                // evdev n'apparaît en 5 s, on rend la main pour retenter.
                // En manuel, `une_passe` ne rend jamais Connecte : la
                // recherche continue pour les autres manettes.
                session.etat.phase = Phase::Connecte;
                let _ = session.etat.ecrire_dans(&session.chemin);
                if !session.manuel {
                    std::thread::sleep(Duration::from_secs(5));
                    let _ = fs::remove_file(&session.chemin);
                    return 0;
                }
                loop {
                    std::thread::sleep(Duration::from_secs(60));
                }
            }
            Passe::CycleFini => {
                if session.manuel {
                    session.ecrire(Phase::Scan);
                    continue;
                }
                let pause = duree_env("GPAD_BT_PAUSE_SECS", PAUSE_AUTO_DEF, 1, 120);
                session.etat.phase = Phase::Pause;
                let _ = session.etat.ecrire_dans(&session.chemin);
                session.log(&format!("pause {pause}s"));
                std::thread::sleep(Duration::from_secs(pause));
            }
            Passe::Erreur(e) => {
                session.log(&e);
                session.etat.message = e;
                session.etat.phase = Phase::Erreur;
                let _ = session.etat.ecrire_dans(&session.chemin);
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gablue_pads::{apparence_manette, class_manette};

    #[test]
    fn filtre_strict_manettes_seulement() {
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
    fn etat_lu_et_ecrit() {
        let dir = std::env::temp_dir().join(format!(
            "gpad-btscan-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let chemin = dir.join("etat");
        let etat = EtatScan {
            pid: 4242,
            mode: "manual".to_string(),
            phase: Phase::Appairage,
            mac: "AA:BB:CC:DD:EE:FF".to_string(),
            nom: "DualSense\nWireless".to_string(),
            trouves: 2,
            message: String::new(),
        };
        etat.ecrire_dans(&chemin).unwrap();
        let relu = EtatScan::lire_depuis(&chemin).unwrap();
        assert_eq!(relu.pid, 4242);
        assert_eq!(relu.mode, "manual");
        assert_eq!(relu.phase, Phase::Appairage);
        assert_eq!(relu.nom, "DualSense Wireless");
        assert_eq!(relu.trouves, 2);
        assert!(libelle_etat(&relu).contains("DualSense Wireless"));
        assert_eq!(libelle_trouves(Some(&relu)), "APPAREILS TROUVES : 2");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn libelles_des_phases() {
        let mut e = EtatScan {
            nom: "DualSense".to_string(),
            phase: Phase::Scan,
            ..Default::default()
        };
        assert_eq!(libelle_etat(&e), "RECHERCHE DE MANETTE...");
        e.phase = Phase::Connexion;
        assert_eq!(libelle_etat(&e), "CONNEXION : DualSense");
        e.phase = Phase::Connecte;
        assert_eq!(libelle_etat(&e), "MANETTE CONNECTEE : DualSense");
        e.phase = Phase::Arrete;
        assert_eq!(libelle_etat(&e), "SCAN ARRETE");
        assert_eq!(libelle_trouves(None), "APPAREILS TROUVES : 0");
    }
}
