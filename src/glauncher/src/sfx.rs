//! Bruitages de navigation du lanceur (modèle EmulationStation).
//!
//! Les quatre sons sont **embarqués** dans le binaire (`include_bytes!`,
//! sources dans `assets/sounds/`) puis recopiés une fois dans le cache : la
//! lecture est confiée à `pw-play`, présent dans l'image, sans décodeur ni
//! client PipeWire embarqués. Mesuré sur le poste : `Command::spawn` rend la
//! main en ~0,2 ms et `pw-play` démarre en ~11 ms (latence du nœud réglée à
//! 10 ms) ; le fil dédié ne bloque jamais l'interface.
//!
//! **Canal unique par bruitage** : un nouvel appui sur la même navigation
//! coupe le `pw-play` précédent du même canal avant de lancer le suivant
//! (répétition manette toutes les 130 ms). Les quatre canaux sont
//! indépendants : au plus quatre processus fils vivent à la fois, et ils sont
//! attendus dès leur fin (aucun zombie, aucune accumulation).
//!
//! **La musique de fond ne doit jamais se taire** à cause d'un bruitage :
//! les PID courants des `pw-play` sont publiés dans [`Pids`], que le fil de la
//! musique transmet à `sons::autre_flux` avec le PID de son propre `mpv`.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// Volume des bruitages (0 à 1) : présent pour accompagner l'interface sans
/// couvrir la musique de fond ni le jeu.
const VOLUME: &str = "0.8";
/// Latence demandée au nœud PipeWire (défaut de `pw-play` : 100 ms).
const LATENCE: &str = "10ms";

/// Les quatre bruitages demandés par les gestes du lanceur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bruitage {
    Navigation,
    Choix,
    Retour,
    Lancement,
}

impl Bruitage {
    pub const TOUS: [Bruitage; 4] = [
        Bruitage::Navigation,
        Bruitage::Choix,
        Bruitage::Retour,
        Bruitage::Lancement,
    ];

    /// Emplacement du canal (0 à 3).
    pub fn index(self) -> usize {
        match self {
            Bruitage::Navigation => 0,
            Bruitage::Choix => 1,
            Bruitage::Retour => 2,
            Bruitage::Lancement => 3,
        }
    }

    /// Nom du fichier embarqué (et dans `<cache>/sounds/`).
    pub fn fichier(self) -> &'static str {
        match self {
            Bruitage::Navigation => "quicksysselect.wav",
            Bruitage::Choix => "select.wav",
            Bruitage::Retour => "back.wav",
            Bruitage::Lancement => "launch.wav",
        }
    }

    /// Octets WAV embarqués dans le binaire.
    pub fn octets(self) -> &'static [u8] {
        match self {
            Bruitage::Navigation => include_bytes!("../assets/sounds/quicksysselect.wav"),
            Bruitage::Choix => include_bytes!("../assets/sounds/select.wav"),
            Bruitage::Retour => include_bytes!("../assets/sounds/back.wav"),
            Bruitage::Lancement => include_bytes!("../assets/sounds/launch.wav"),
        }
    }
}

/// Geste de l'interface réduit à ce qui décide d'un bruitage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Geste {
    /// Déplacement de la sélection dans la liste (clavier, manette, clic sur
    /// une autre vignette).
    Navigation,
    /// Choix d'un jeu / ouverture de sa page.
    Choix,
    /// Retour de la page d'un jeu vers la liste.
    Retour,
    /// Lancement d'un jeu (avant le voile noir).
    Lancement,
    /// Survol souris sans clic, tick des particules, etc. : aucun son.
    #[allow(dead_code)]
    Muet,
}

/// Mapping pur geste → bruitage (`None` pour les gestes sans son).
pub fn bruitage_pour(geste: Geste) -> Option<Bruitage> {
    match geste {
        Geste::Navigation => Some(Bruitage::Navigation),
        Geste::Choix => Some(Bruitage::Choix),
        Geste::Retour => Some(Bruitage::Retour),
        Geste::Lancement => Some(Bruitage::Lancement),
        Geste::Muet => None,
    }
}

/// Un emplacement par bruitage : l'état pur des canaux du fil de lecture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Canaux([Option<u32>; 4]);

impl Canaux {
    /// Place `pid` dans le canal de `bruitage` et rend l'ancien PID s'il y en
    /// avait déjà un (à couper : un seul son par bruitage à la fois).
    pub fn jouer(&mut self, bruitage: Bruitage, pid: u32) -> Option<u32> {
        self.0[bruitage.index()].replace(pid)
    }

    /// Libère le canal si `pid` en est encore le titulaire.
    pub fn liberer(&mut self, bruitage: Bruitage, pid: u32) {
        let slot = &mut self.0[bruitage.index()];
        if *slot == Some(pid) {
            *slot = None;
        }
    }

    /// Vide tous les canaux et rend les PID encore actifs.
    pub fn vider(&mut self) -> Vec<u32> {
        self.0.iter_mut().filter_map(Option::take).collect()
    }

    /// PID actuellement actifs.
    pub fn actifs(&self) -> Vec<u32> {
        self.0.iter().flatten().copied().collect()
    }
}

/// PID des bruitages en cours, partagés avec le fil de la musique pour qu'il
/// ne les prenne jamais pour une autre application.
#[derive(Clone, Default)]
pub struct Pids(Arc<Mutex<Vec<u32>>>);

impl Pids {
    pub fn liste(&self) -> Vec<u32> {
        self.0.lock().map(|garde| garde.clone()).unwrap_or_default()
    }

    fn publier(&self, pids: &[u32]) {
        if let Ok(mut garde) = self.0.lock() {
            *garde = pids.to_vec();
        }
    }
}

enum Ordre {
    Jouer(Bruitage),
    /// Active ou coupe les bruitages à chaud (Réglages ▸ Son).
    Activer(bool),
    /// Coupe tous les sons en cours (lancement d'un jeu, film).
    Arreter,
}

/// Lecteur de bruitages : une poignée légère, tout le travail vit dans son fil.
pub struct Sfx {
    commandes: mpsc::Sender<Ordre>,
}

impl Sfx {
    /// Prépare les WAV embarqués dans `<cache>/sounds/` et démarre le fil de
    /// lecture. `None` si le cache ne peut pas être écrit ou le fil lancé : le
    /// launcher reste simplement silencieux.
    pub fn start(cache: &Path, actif: bool, pids: Pids) -> Option<Self> {
        let fichiers = ecrire(cache)?;
        let (commandes, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("glauncher-sfx".into())
            .spawn(move || worker(fichiers, actif, pids, receiver))
            .ok()?;
        Some(Self { commandes })
    }

    pub fn jouer(&self, bruitage: Bruitage) {
        let _ = self.commandes.send(Ordre::Jouer(bruitage));
    }

    /// Active ou coupe à chaud ; couper arrête aussi le son en cours.
    pub fn activer(&self, actif: bool) {
        let _ = self.commandes.send(Ordre::Activer(actif));
    }

    /// Arrête tous les sons en cours sans changer le réglage.
    pub fn arreter(&self) {
        let _ = self.commandes.send(Ordre::Arreter);
    }
}

/// Recopie les WAV embarqués dans `<cache>/sounds/` (comme la musique : une
/// même taille veut dire le bon fichier, écriture `.part` + renommage).
fn ecrire(cache: &Path) -> Option<Vec<PathBuf>> {
    let dir = cache.join("sounds");
    std::fs::create_dir_all(&dir).ok()?;
    let mut chemins = Vec::with_capacity(Bruitage::TOUS.len());
    for bruitage in Bruitage::TOUS {
        let path = dir.join(bruitage.fichier());
        let octets = bruitage.octets();
        let a_jour = std::fs::metadata(&path).is_ok_and(|meta| meta.len() as usize == octets.len());
        if !a_jour {
            let part = dir.join(format!("{}.part", bruitage.fichier()));
            std::fs::write(&part, octets).ok()?;
            std::fs::rename(&part, &path).ok()?;
        }
        chemins.push(path);
    }
    Some(chemins)
}

fn worker(fichiers: Vec<PathBuf>, mut actif: bool, pids: Pids, commandes: mpsc::Receiver<Ordre>) {
    let mut canaux = Canaux::default();
    let mut enfants: [Option<Child>; 4] = [None, None, None, None];
    let mut signale = false;

    loop {
        // récolte des fils terminés (aucun zombie) et libération du canal
        for (index, slot) in enfants.iter_mut().enumerate() {
            let fini = slot
                .as_mut()
                .and_then(|child| child.try_wait().ok())
                .flatten()
                .is_some();
            if fini && let Some(child) = slot.take() {
                canaux.liberer(Bruitage::TOUS[index], child.id());
            }
        }
        pids.publier(&canaux.actifs());

        match commandes.recv_timeout(Duration::from_millis(20)) {
            Ok(Ordre::Jouer(bruitage)) => {
                if !actif {
                    continue;
                }
                let child = lancer(&fichiers[bruitage.index()]);
                match child {
                    Some(child) => {
                        let pid = child.id();
                        if let Some(ancien) = canaux.jouer(bruitage, pid) {
                            tuer(&mut enfants, ancien);
                        }
                        enfants[bruitage.index()] = Some(child);
                    }
                    None if !signale => {
                        signale = true;
                        eprintln!("glauncher : bruitages indisponibles (pw-play introuvable)");
                    }
                    None => {}
                }
                pids.publier(&canaux.actifs());
            }
            Ok(Ordre::Activer(etat)) => {
                actif = etat;
                if !etat {
                    tout_tuer(&mut enfants, &mut canaux);
                    pids.publier(&canaux.actifs());
                }
            }
            Ok(Ordre::Arreter) => {
                tout_tuer(&mut enfants, &mut canaux);
                pids.publier(&canaux.actifs());
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                tout_tuer(&mut enfants, &mut canaux);
                break;
            }
        }
    }
}

/// Lance `pw-play` sur un WAV avec une latence courte ; sortie muette.
fn lancer(fichier: &Path) -> Option<Child> {
    let mut command = Command::new("pw-play");
    command
        .arg(format!("--volume={VOLUME}"))
        .arg(format!("--latency={LATENCE}"))
        .arg(fichier)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // un lanceur tué (plantage compris) ne laisse pas un bruitage orphelin
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    command.spawn().ok()
}

/// Coupe le fils `pid` (s'il vit encore) et l'attend.
fn tuer(enfants: &mut [Option<Child>; 4], pid: u32) {
    for slot in enfants.iter_mut() {
        if slot.as_ref().is_some_and(|child| child.id() == pid)
            && let Some(mut child) = slot.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn tout_tuer(enfants: &mut [Option<Child>; 4], canaux: &mut Canaux) {
    canaux.vider();
    for slot in enfants.iter_mut() {
        if let Some(mut child) = slot.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapping_des_gestes() {
        assert_eq!(bruitage_pour(Geste::Navigation), Some(Bruitage::Navigation));
        assert_eq!(bruitage_pour(Geste::Choix), Some(Bruitage::Choix));
        assert_eq!(bruitage_pour(Geste::Retour), Some(Bruitage::Retour));
        assert_eq!(bruitage_pour(Geste::Lancement), Some(Bruitage::Lancement));
        // survol, particules… : aucun bruitage
        assert_eq!(bruitage_pour(Geste::Muet), None);
    }

    #[test]
    fn canal_unique_par_bruitage() {
        let mut canaux = Canaux::default();
        // premier son de navigation : aucun ancien à couper
        assert_eq!(canaux.jouer(Bruitage::Navigation, 100), None);
        // répétition rapide : l'ancien PID est rendu pour être coupé
        assert_eq!(canaux.jouer(Bruitage::Navigation, 101), Some(100));
        // un autre bruitage a son propre canal et ne coupe pas la navigation
        assert_eq!(canaux.jouer(Bruitage::Choix, 200), None);
        assert_eq!(canaux.actifs(), vec![101, 200]);

        // libérer un ancien PID ne touche pas au titulaire courant
        canaux.liberer(Bruitage::Navigation, 100);
        assert_eq!(canaux.actifs(), vec![101, 200]);
        canaux.liberer(Bruitage::Navigation, 101);
        assert_eq!(canaux.actifs(), vec![200]);

        // vider rend tout et laisse les canaux propres
        assert_eq!(canaux.vider(), vec![200]);
        assert!(canaux.actifs().is_empty());
    }

    #[test]
    fn les_quatre_sons_sont_embarques_en_wav() {
        for bruitage in Bruitage::TOUS {
            assert_eq!(
                bruitage.index(),
                Bruitage::TOUS.iter().position(|b| *b == bruitage).unwrap()
            );
            assert!(bruitage.octets().starts_with(b"RIFF"), "{bruitage:?}");
        }
        let noms: Vec<&str> = Bruitage::TOUS.iter().map(|b| b.fichier()).collect();
        assert_eq!(
            noms,
            ["quicksysselect.wav", "select.wav", "back.wav", "launch.wav"]
        );
    }
}
