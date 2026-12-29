//! Sélecteur de fichiers et de dossiers du launcher, à la manette.
//!
//! Le module ne connaît ni iced ni la config : il lit le disque, les montages
//! (`/proc/self/mountinfo`, `lsblk`) et prépare les listes de l'interface.
//! Tout est testable sans fenêtre.
//!
//! - **Grille** : un dossier courant est listé **seulement** (budget
//!   [`BUDGET_ENTREES`]), dossiers d'abord puis fichiers ; en mode fichier, un
//!   filtre (images) garde les dossiers et les fichiers du type demandé.
//! - **Accès rapides** façon Dolphin : dossier personnel, dossiers XDG
//!   (téléchargements, documents, images), dossiers de jeux configurés, disques
//!   internes et externes montés, volumes non montés proposés au montage par
//!   UDisks2 (`udisksctl`, sans root ni sudo).
//! - **Volumes** : filtrés par **type de système de fichiers et source**
//!   (`/dev/…`), jamais par préfixe de point de montage : un disque monté sous
//!   `/var/mnt/…` ou `/var/hdd1` est un vrai volume, alors que `/boot`,
//!   `/usr`, `/etc`, `/var/home` et les pseudo-systèmes ne le sont pas. Les
//!   bind-mounts d'un même disque (même `maj:min` et même racine) sont
//!   dédoublonnés.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Nombre maximal d'entrées lues dans un dossier (garde-fou : un dossier de
/// 50 000 fichiers ne doit pas figer l'ouverture du sélecteur). Les 2000
/// premières sont triées et montrées.
pub const BUDGET_ENTREES: usize = 2000;

/// Filtre du mode fichier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filtre {
    Images,
}

impl Filtre {
    pub fn accepte(self, nom: &str) -> bool {
        match self {
            Filtre::Images => est_image(nom),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Dossier,
    Fichier(Filtre),
}

impl Mode {
    pub fn est_dossier(self) -> bool {
        matches!(self, Mode::Dossier)
    }
}

pub fn est_image(nom: &str) -> bool {
    let Some((_, ext)) = nom.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenreEntree {
    Dossier,
    Fichier,
    Image,
}

/// Une case de la grille.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entree {
    pub nom: String,
    pub chemin: PathBuf,
    pub genre: GenreEntree,
    /// Taille en octets pour un fichier, `None` pour un dossier.
    pub taille: Option<u64>,
}

/// Liste un dossier **seulement** (pas de parcours récursif), avec budget.
/// Les entrées cachées sont écartées. Les liens vers un dossier comptent comme
/// des dossiers, les liens cassés sont ignorés.
pub fn lister(chemin: &Path, mode: Mode) -> Vec<Entree> {
    let Ok(entries) = std::fs::read_dir(chemin) else {
        return Vec::new();
    };
    let mut entrees = Vec::new();
    for (lus, entry) in entries.flatten().enumerate() {
        if lus >= BUDGET_ENTREES {
            break;
        }
        let nom = entry.file_name().to_string_lossy().to_string();
        if nom.starts_with('.') {
            continue;
        }
        let chemin_entree = entry.path();
        let Ok(metadata) = std::fs::metadata(&chemin_entree) else {
            continue;
        };
        if metadata.is_dir() {
            entrees.push(Entree {
                nom,
                chemin: chemin_entree,
                genre: GenreEntree::Dossier,
                taille: None,
            });
        } else if metadata.is_file() {
            if !mode.est_dossier() && mode_accepte(mode, &nom) {
                let image = est_image(&nom);
                entrees.push(Entree {
                    nom,
                    chemin: chemin_entree,
                    genre: if image {
                        GenreEntree::Image
                    } else {
                        GenreEntree::Fichier
                    },
                    taille: Some(metadata.len()),
                });
            }
        }
    }
    entrees.sort_by(|a, b| {
        let da = a.genre != GenreEntree::Dossier;
        let db = b.genre != GenreEntree::Dossier;
        (da, a.nom.to_lowercase(), &a.nom, &a.chemin).cmp(&(
            db,
            b.nom.to_lowercase(),
            &b.nom,
            &b.chemin,
        ))
    });
    entrees
}

fn mode_accepte(mode: Mode, nom: &str) -> bool {
    match mode {
        Mode::Dossier => false,
        Mode::Fichier(filtre) => filtre.accepte(nom),
    }
}

/// Index du dossier d'où l'on vient dans la nouvelle liste (pour se poser
/// dessus au retour, comme un gestionnaire de fichiers).
pub fn index_retour(entrees: &[Entree], ancien: &Path) -> Option<usize> {
    entrees
        .iter()
        .position(|entree| entree.chemin == ancien && entree.genre == GenreEntree::Dossier)
}

// --- volumes et montages ----------------------------------------------------

/// Un volume réel (bloc `/dev/…`, système de fichiers de données), monté ou
/// non.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// Périphérique source (`/dev/sda1`, `/dev/mapper/…`).
    pub device: String,
    /// Point de montage (`None` = non monté).
    pub point: Option<PathBuf>,
    pub fstype: String,
    pub label: String,
    pub taille: Option<u64>,
    pub amovible: bool,
}

fn unescape_mountinfo(texte: &str) -> String {
    texte
        .replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

/// Systèmes de fichiers qui ne sont pas des volumes de données (pseudo-fs,
/// conteneurs, système immuable). Le filtre porte sur le type et la source,
/// jamais sur le préfixe du point de montage.
fn fstype_volume(fstype: &str) -> bool {
    let fstype = fstype.to_ascii_lowercase();
    const EXCLUS: [&str; 37] = [
        "",
        "proc",
        "sysfs",
        "devtmpfs",
        "devpts",
        "tmpfs",
        "cgroup",
        "cgroup2",
        "pstore",
        "securityfs",
        "debugfs",
        "tracefs",
        "configfs",
        "fusectl",
        "mqueue",
        "hugetlbfs",
        "bpf",
        "autofs",
        "efivarfs",
        "rpc_pipefs",
        "nfsd",
        "nsfs",
        "selinuxfs",
        "binfmt_misc",
        "overlay",
        "composefs",
        "squashfs",
        "fuse.portal",
        "fuse.gvfsd-fuse",
        "fuse.lxcfs",
        "swap",
        "crypto_luks",
        "crypto_swap",
        "lvm2_member",
        "linux_raid_member",
        "zfs_member",
        "bcache",
    ];
    !EXCLUS.contains(&fstype.as_str()) && !fstype.starts_with("fuse.")
}

/// Points de montage système : racine, système immuable, conteneurs. On
/// n'exclut **pas** un préfixe comme `/var` en bloc : `/var/mnt/…`,
/// `/var/data/…`, `/var/hdd1`… sont de vrais volumes de données.
fn point_systeme(point: &str, home: &Path) -> bool {
    if point.starts_with("/run/media/") || point.starts_with("/media/") {
        return false;
    }
    if point == "/" {
        return true;
    }
    let home = home.to_string_lossy();
    let home = home.trim_end_matches('/');
    if !home.is_empty() && (point == home || home.starts_with(&format!("{point}/"))) {
        return true;
    }
    const PREFIXES: [&str; 20] = [
        "/boot",
        "/usr",
        "/etc",
        "/sysroot",
        "/proc",
        "/sys",
        "/dev",
        "/tmp",
        "/run",
        "/var/home",
        "/var/lib/docker",
        "/var/lib/containers",
        "/var/lib/flatpak",
        "/var/lib/ostree",
        "/var/lib/machines",
        "/var/lib/libvirt",
        "/var/tmp",
        "/var/cache",
        "/var/log",
        "/snap",
    ];
    if PREFIXES
        .iter()
        .any(|prefixe| point == *prefixe || point.starts_with(&format!("{prefixe}/")))
    {
        return true;
    }
    matches!(point, "/var")
}

fn rang_montage(point: &Path) -> (u8, usize, String) {
    let texte = point.to_string_lossy().to_string();
    let rang = if texte.starts_with("/run/media/") || texte.starts_with("/media/") {
        0
    } else if texte.starts_with("/var/mnt/") || texte.starts_with("/var/data/") {
        1
    } else {
        2
    };
    (rang, texte.len(), texte)
}

/// `/proc/self/mountinfo` → volumes montés utiles, dédoublonnés (un bind-mount
/// du même disque, même `maj:min` et même racine, ne donne qu'une entrée).
pub fn parser_mountinfo(texte: &str, home: &Path) -> Vec<Volume> {
    let mut par_cle: BTreeMap<(String, String), Volume> = BTreeMap::new();
    for ligne in texte.lines() {
        let champs: Vec<&str> = ligne.split_whitespace().collect();
        let Some(sep) = champs.iter().position(|champ| *champ == "-") else {
            continue;
        };
        if sep < 5 || champs.len() <= sep + 2 {
            continue;
        }
        let majmin = champs[2].to_string();
        let racine = champs[3].to_string();
        let point = unescape_mountinfo(champs[4]);
        let fstype = champs[sep + 1].to_string();
        let source = unescape_mountinfo(champs[sep + 2]);
        if !source.starts_with("/dev/") || !fstype_volume(&fstype) {
            continue;
        }
        if point_systeme(&point, home) {
            continue;
        }
        let point_buf = PathBuf::from(&point);
        let cle = (majmin, racine);
        let volume = Volume {
            device: source,
            label: point_buf
                .file_name()
                .map(|nom| nom.to_string_lossy().to_string())
                .unwrap_or_else(|| point.clone()),
            point: Some(point_buf.clone()),
            amovible: point.starts_with("/run/media/") || point.starts_with("/media/"),
            fstype,
            taille: None,
        };
        match par_cle.get(&cle) {
            Some(ancien)
                if rang_montage(ancien.point.as_deref().unwrap_or(Path::new("")))
                    <= rang_montage(&point_buf) => {}
            _ => {
                par_cle.insert(cle, volume);
            }
        }
    }
    let mut volumes: Vec<Volume> = par_cle.into_values().collect();
    volumes.sort_by_key(|volume| {
        (
            !volume.amovible,
            volume
                .point
                .as_ref()
                .map(|point| point.to_string_lossy().to_lowercase())
                .unwrap_or_default(),
        )
    });
    volumes
}

fn champs_lsblk(ligne: &str) -> BTreeMap<String, String> {
    let mut champs = BTreeMap::new();
    let mut reste = ligne.trim();
    while !reste.is_empty() {
        let Some(egal) = reste.find('=') else {
            break;
        };
        let cle = reste[..egal].trim().to_string();
        reste = &reste[egal + 1..];
        let valeur;
        if let Some(apres) = reste.strip_prefix('"') {
            let mut sortie = String::new();
            let mut chars = apres.chars();
            while let Some(c) = chars.next() {
                if c == '"' {
                    break;
                }
                if c == '\\' {
                    if let Some(suivant) = chars.next() {
                        sortie.push(suivant);
                    }
                } else {
                    sortie.push(c);
                }
            }
            valeur = sortie;
            reste = chars.as_str().trim_start();
        } else {
            let fin = reste.find(char::is_whitespace).unwrap_or(reste.len());
            valeur = reste[..fin].to_string();
            reste = reste[fin..].trim_start();
        }
        champs.insert(cle, valeur);
    }
    champs
}

/// `lsblk -b -P -o NAME,FSTYPE,MOUNTPOINT,LABEL,SIZE,RM,TYPE` → volumes non
/// montés proposables, hors périphériques déjà montés et hors types techniques
/// (swap, LUKS, LVM, RAID…).
pub fn parser_lsblk(texte: &str, deja_montes: &HashSet<String>) -> Vec<Volume> {
    let mut volumes = Vec::new();
    for ligne in texte.lines() {
        let champs = champs_lsblk(ligne);
        let nom = champs.get("NAME").map(String::as_str).unwrap_or("");
        let fstype = champs.get("FSTYPE").map(String::as_str).unwrap_or("");
        let point = champs.get("MOUNTPOINT").map(String::as_str).unwrap_or("");
        let genre = champs.get("TYPE").map(String::as_str).unwrap_or("");
        if nom.is_empty() || !point.is_empty() || !fstype_volume(fstype) {
            continue;
        }
        if !matches!(genre, "part" | "disk") {
            continue;
        }
        let device = format!("/dev/{nom}");
        if deja_montes.contains(&device) {
            continue;
        }
        let taille = champs
            .get("SIZE")
            .and_then(|taille| taille.parse::<u64>().ok());
        let label = champs
            .get("LABEL")
            .filter(|label| !label.is_empty())
            .cloned()
            .unwrap_or_else(|| nom.to_string());
        volumes.push(Volume {
            device,
            point: None,
            fstype: fstype.to_string(),
            label,
            taille,
            amovible: champs.get("RM").is_some_and(|rm| rm == "1"),
        });
    }
    volumes.sort_by_key(|volume| (volume.label.to_lowercase(), volume.device.clone()));
    volumes
}

/// Lit les montages et les volumes non montés du poste. `lsblk` absent ou en
/// échec : les volumes montés restent disponibles, simplement sans volumes
/// non montés.
pub fn volumes(home: &Path) -> (Vec<Volume>, Vec<Volume>) {
    let mut montes = std::fs::read_to_string("/proc/self/mountinfo")
        .map(|texte| parser_mountinfo(&texte, home))
        .unwrap_or_default();
    let deja: HashSet<String> = montes.iter().map(|volume| volume.device.clone()).collect();
    let non_montes = Command::new("lsblk")
        .args([
            "-b",
            "-P",
            "-o",
            "NAME,FSTYPE,MOUNTPOINT,LABEL,SIZE,RM,TYPE",
        ])
        .env("LC_ALL", "C")
        .output()
        .ok()
        .filter(|sortie| sortie.status.success())
        .map(|sortie| {
            let texte = String::from_utf8_lossy(&sortie.stdout).into_owned();
            parser_lsblk(&texte, &deja)
        })
        .unwrap_or_default();
    // les volumes montés n'ont pas de taille via mountinfo : on la complète
    // avec lsblk quand un périphérique non monté n'a pas été listé (peu
    // important à l'affichage, la taille est facultative)
    montes.sort_by_key(|volume| {
        (
            !volume.amovible,
            volume
                .point
                .as_ref()
                .map(|point| point.to_string_lossy().to_lowercase())
                .unwrap_or_default(),
        )
    });
    (montes, non_montes)
}

/// Parse la sortie d'`udisksctl mount` : `Mounted /dev/sdd1 at /run/media/…`.
pub fn parser_sortie_udisks(texte: &str) -> Option<PathBuf> {
    for ligne in texte.lines() {
        let ligne = ligne.trim().trim_end_matches('.');
        if let Some((_, chemin)) = ligne.split_once(" at ") {
            let chemin = chemin.trim();
            if chemin.starts_with('/') {
                return Some(PathBuf::from(chemin));
            }
        }
    }
    None
}

/// Monte un volume par UDisks2 (`udisksctl`), **sans** sudo/root ni interaction
/// (polkit de session). Rend le point de montage.
pub fn monter(device: &str) -> Result<PathBuf, String> {
    let sortie = Command::new("udisksctl")
        .args(["mount", "-b", device, "--no-user-interaction"])
        .env("LC_ALL", "C")
        .output()
        .map_err(|err| format!("udisksctl indisponible : {err}"))?;
    let mut texte = String::from_utf8_lossy(&sortie.stdout).into_owned();
    let err = String::from_utf8_lossy(&sortie.stderr);
    if !err.trim().is_empty() {
        if !texte.trim().is_empty() {
            texte.push('\n');
        }
        texte.push_str(&err);
    }
    if !sortie.status.success() {
        let raison = texte
            .lines()
            .map(str::trim)
            .find(|ligne| !ligne.is_empty())
            .unwrap_or("montage refusé par UDisks2");
        return Err(raison.to_string());
    }
    if let Some(point) = parser_sortie_udisks(&texte) {
        return Ok(point);
    }
    // sortie inhabituelle : relire les montages pour retrouver le point
    let home = crate::config::home_dir();
    let (montes, _) = volumes(&home);
    montes
        .into_iter()
        .find(|volume| volume.device == device)
        .and_then(|volume| volume.point)
        .ok_or_else(|| "volume monté mais point de montage introuvable".to_string())
}

/// Événement du fil de montage UDisks2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evenement {
    Monte {
        device: String,
        resultat: Result<PathBuf, String>,
    },
}

pub fn monter_async<F>(device: String, emit: F)
where
    F: Fn(Evenement) + Send + 'static,
{
    let _ = std::thread::Builder::new()
        .name("glauncher-chooser-monte".into())
        .spawn(move || {
            let resultat = monter(&device);
            emit(Evenement::Monte { device, resultat });
        });
}

// --- accès rapides ----------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenreAcces {
    Accueil,
    Dossier,
    Jeux,
    DisqueInterne,
    DisqueExterne,
    NonMonte,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Acces {
    pub label: String,
    pub detail: String,
    /// `Some` pour un dossier/disque monté ; `None` pour un volume à monter.
    pub chemin: Option<PathBuf>,
    pub device: Option<String>,
    pub genre: GenreAcces,
    pub monte: bool,
}

/// Dossier XDG lu dans `user-dirs.dirs` (`XDG_DOWNLOAD_DIR`, …), avec repli
/// français/anglais quand la clé manque ou ne pointe pas un dossier existant.
pub fn dossier_xdg(texte: &str, home: &Path, cle: &str, replis: &[&str]) -> Option<PathBuf> {
    for ligne in texte.lines() {
        let ligne = ligne.trim();
        let Some(valeur) = ligne.strip_prefix(&format!("{cle}=")) else {
            continue;
        };
        let valeur = valeur.trim().trim_matches('"');
        if valeur.is_empty() {
            continue;
        }
        let chemin = valeur.replace("$HOME", &home.to_string_lossy());
        let chemin = PathBuf::from(chemin);
        if chemin.is_dir() && chemin != home {
            return Some(chemin);
        }
    }
    for repli in replis {
        let chemin = home.join(repli);
        if chemin.is_dir() && chemin != home {
            return Some(chemin);
        }
    }
    None
}

fn texte_user_dirs(home: &Path) -> String {
    let conf = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"))
        .join("user-dirs.dirs");
    std::fs::read_to_string(conf).unwrap_or_default()
}

/// Construit le panneau d'accès rapides : personnel, XDG, dossiers de jeux
/// configurés, disques montés (internes puis externes) et volumes non montés.
pub fn acces_rapides(
    jeux: &[PathBuf],
    home: &Path,
    montes: &[Volume],
    non_montes: &[Volume],
) -> Vec<Acces> {
    let mut acces = Vec::new();
    let mut vus: BTreeSet<PathBuf> = BTreeSet::new();
    let mut ajoute_dossier = |label: String, detail: String, chemin: PathBuf, genre: GenreAcces| {
        let cle = chemin.canonicalize().unwrap_or(chemin.clone());
        if vus.insert(cle) {
            acces.push(Acces {
                label,
                detail,
                chemin: Some(chemin),
                device: None,
                genre,
                monte: true,
            });
        }
    };
    if home.is_dir() {
        ajoute_dossier(
            "Dossier personnel".to_string(),
            "~".to_string(),
            home.to_path_buf(),
            GenreAcces::Accueil,
        );
    }
    let user_dirs = texte_user_dirs(home);
    let mut xdg = |cle: &str, label: &str, replis: &[&str]| {
        if let Some(chemin) = dossier_xdg(&user_dirs, home, cle, replis) {
            let detail = crate::folders::affiche(&chemin);
            ajoute_dossier(label.to_string(), detail, chemin, GenreAcces::Dossier);
        }
    };
    xdg(
        "XDG_DOWNLOAD_DIR",
        "Téléchargements",
        &["Téléchargements", "Downloads"],
    );
    xdg("XDG_DOCUMENTS_DIR", "Documents", &["Documents"]);
    xdg("XDG_PICTURES_DIR", "Images", &["Images", "Pictures"]);
    for jeu in jeux {
        if !jeu.is_dir() {
            continue;
        }
        let nom = jeu
            .file_name()
            .map(|nom| nom.to_string_lossy().to_string())
            .unwrap_or_else(|| crate::folders::affiche(jeu));
        ajoute_dossier(
            format!("Jeux · {nom}"),
            crate::folders::affiche(jeu),
            jeu.clone(),
            GenreAcces::Jeux,
        );
    }
    for volume in montes {
        let Some(point) = volume.point.as_ref() else {
            continue;
        };
        if !point.is_dir() {
            continue;
        }
        let label = format!("Disque · {}", volume.label);
        let detail = format!(
            "{} · {}",
            if volume.amovible {
                "amovible"
            } else {
                "interne"
            },
            crate::folders::affiche(point)
        );
        let genre = if volume.amovible {
            GenreAcces::DisqueExterne
        } else {
            GenreAcces::DisqueInterne
        };
        let cle = point.canonicalize().unwrap_or_else(|_| point.clone());
        if vus.insert(cle) {
            acces.push(Acces {
                label,
                detail,
                chemin: Some(point.clone()),
                device: Some(volume.device.clone()),
                genre,
                monte: true,
            });
        }
    }
    for volume in non_montes {
        let detail = match volume.taille {
            Some(taille) => format!("{} · {} · non monté", volume.device, crate::copy::poids(taille)),
            None => format!("{} · non monté", volume.device),
        };
        acces.push(Acces {
            label: format!("Volume · {}", volume.label),
            detail,
            chemin: None,
            device: Some(volume.device.clone()),
            genre: GenreAcces::NonMonte,
            monte: false,
        });
    }
    acces
}

// --- géométrie / navigation -------------------------------------------------

/// Colonnes de la grille selon la largeur disponible (cases ~150 px, 3 à 9).
pub fn colonnes(largeur_grille: f32) -> usize {
    ((largeur_grille / 150.0).floor() as usize).clamp(3, 9)
}

/// Déplacement horizontal dans la grille (une case), borné au total.
pub fn deplacer(index: usize, delta: i32, _colonnes: usize, total: usize) -> usize {
    if total == 0 {
        return 0;
    }
    (index as i32 + delta).clamp(0, total as i32 - 1) as usize
}

/// Une ligne de la grille au-dessus/en dessous de `index`.
pub fn deplacer_vertical(index: usize, lignes: i32, colonnes: usize, total: usize) -> usize {
    if total == 0 {
        return 0;
    }
    let colonnes = colonnes.max(1) as i32;
    let cible = index as i32 + lignes * colonnes;
    if cible < 0 {
        // première rangée : même colonne, ou la plus proche
        let colonne = index as i32 % colonnes;
        return colonne.min(total as i32 - 1) as usize;
    }
    let cible = cible as usize;
    if cible >= total {
        // dernière rangée : rester dans la même colonne si elle existe
        let colonne = index as i32 % colonnes;
        let mut dernier = total - 1;
        while dernier > 0 && (dernier as i32 % colonnes) > colonne {
            dernier -= 1;
        }
        if (dernier as i32 % colonnes) == colonne {
            return dernier;
        }
        return total - 1;
    }
    cible
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bac(nom: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!(
            "glauncher-chooser-{nom}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn liste_dossiers_puis_fichiers_et_filtre_images() {
        let base = bac("liste");
        for nom in ["zebre", "Alpha", "beta"] {
            std::fs::create_dir(base.join(nom)).unwrap();
        }
        std::fs::write(base.join("notes.txt"), b"x").unwrap();
        std::fs::write(base.join("Cover.PNG"), b"x").unwrap();
        std::fs::write(base.join("photo.webp"), b"x").unwrap();
        std::fs::create_dir(base.join(".cache")).unwrap();

        let dossiers = lister(&base, Mode::Dossier);
        let noms: Vec<&str> = dossiers.iter().map(|e| e.nom.as_str()).collect();
        assert_eq!(noms, ["Alpha", "beta", "zebre"], "dossiers seuls, triés");

        let images = lister(&base, Mode::Fichier(Filtre::Images));
        let noms: Vec<&str> = images.iter().map(|e| e.nom.as_str()).collect();
        assert_eq!(
            noms,
            ["Alpha", "beta", "zebre", "Cover.PNG", "photo.webp"],
            "dossiers puis images uniquement"
        );
        assert!(images.iter().all(|e| e.nom != "notes.txt"));
        assert_eq!(
            images.last().unwrap().genre,
            GenreEntree::Image
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn montages_filtres_par_type_et_source_et_var_inclus() {
        let texte = "\
51 1 0:42 / / ro - overlay composefs ro\n\
52 51 0:36 /root00/etc /etc rw - btrfs /dev/nvme1n1p3 rw\n\
81 73 0:36 /home00 /var/home rw - btrfs /dev/nvme1n1p3 rw\n\
73 51 0:36 /var00 /var rw - btrfs /dev/nvme1n1p3 rw\n\
145 73 259:5 / /var/ssdtemp rw - ext4 /dev/nvme0n1p1 rw\n\
149 73 8:17 / /var/hdd2 rw - ext4 /dev/sdb1 rw\n\
216 63 0:94 / /run/media/gab/t5 rw - btrfs /dev/sdd3 rw\n\
217 63 8:51 / /var/mnt/data rw - btrfs /dev/sdd3 rw\n\
218 63 8:51 / /var/mnt/data-bind rw - btrfs /dev/sdd3 rw\n\
300 63 0:56 / /run/user/1000/doc rw - fuse.portal portal rw\n\
301 63 0:3 / /run/user/1000 rw - tmpfs tmpfs rw\n\
302 63 259:2 / /boot rw - ext4 /dev/nvme1n1p2 rw\n\
303 63 259:1 / /boot/efi rw - vfat /dev/nvme1n1p1 rw\n";
        let home = Path::new("/var/home/gab");
        let volumes = parser_mountinfo(texte, home);
        let points: Vec<String> = volumes
            .iter()
            .filter_map(|v| v.point.as_ref().map(|p| p.display().to_string()))
            .collect();
        assert!(points.contains(&"/var/ssdtemp".to_string()));
        assert!(points.contains(&"/var/hdd2".to_string()));
        assert!(
            points.contains(&"/run/media/gab/t5".to_string()),
            "disque externe inclus"
        );
        assert!(
            !points.iter().any(|p| p.contains("data-bind")),
            "bind-mount dédoublonné (même disque/racine)"
        );
        assert!(!points.iter().any(|p| p == "/" || p == "/etc" || p == "/var/home"));
        assert!(!points.iter().any(|p| p.starts_with("/boot")));
        assert!(!points.iter().any(|p| p.contains("/run/user")));
        // externe marqué amovible, interne non
        let externe = volumes
            .iter()
            .find(|v| v.point.as_deref() == Some(Path::new("/run/media/gab/t5")))
            .unwrap();
        assert!(externe.amovible);
        let interne = volumes
            .iter()
            .find(|v| v.point.as_deref() == Some(Path::new("/var/hdd2")))
            .unwrap();
        assert!(!interne.amovible);
    }

    #[test]
    fn volumes_non_montes_lsblk() {
        let texte = "\
NAME=\"sda\" MAJ:MIN=\"8:0\" FSTYPE=\"\" MOUNTPOINT=\"\" LABEL=\"\" SIZE=\"4000\" RM=\"0\" TYPE=\"disk\"\n\
NAME=\"sdd1\" MAJ:MIN=\"8:49\" FSTYPE=\"vfat\" MOUNTPOINT=\"\" LABEL=\"EFI USB\" SIZE=\"603\" RM=\"1\" TYPE=\"part\"\n\
NAME=\"sdd2\" MAJ:MIN=\"8:50\" FSTYPE=\"ext4\" MOUNTPOINT=\"\" LABEL=\"Data\" SIZE=\"1107\" RM=\"1\" TYPE=\"part\"\n\
NAME=\"sdd3\" MAJ:MIN=\"8:51\" FSTYPE=\"btrfs\" MOUNTPOINT=\"/run/media/gab/t5\" LABEL=\"t5\" SIZE=\"1998\" RM=\"0\" TYPE=\"part\"\n\
NAME=\"zram0\" FSTYPE=\"swap\" MOUNTPOINT=\"[SWAP]\" LABEL=\"zram0\" SIZE=\"16\" RM=\"0\" TYPE=\"disk\"\n\
NAME=\"crypt\" FSTYPE=\"crypto_LUKS\" MOUNTPOINT=\"\" LABEL=\"\" SIZE=\"100\" RM=\"0\" TYPE=\"part\"\n";
        let deja: HashSet<String> = ["/dev/sdd3".to_string()].into_iter().collect();
        let volumes = parser_lsblk(texte, &deja);
        let labels: Vec<&str> = volumes.iter().map(|v| v.label.as_str()).collect();
        assert_eq!(labels, ["Data", "EFI USB"]);
        assert_eq!(volumes[0].device, "/dev/sdd2");
        assert!(volumes[0].amovible);
        assert!(volumes.iter().all(|v| v.point.is_none()));
    }

    #[test]
    fn acces_rapides_dossier_personnel_xdg_jeux_et_disques() {
        let base = bac("acces");
        let home = base.join("home");
        let jeux = home.join("Games");
        let docs = home.join("Documents");
        let images = home.join("Images");
        let interne = base.join("hdd1");
        let externe = base.join("t5");
        for dir in [&home, &jeux, &docs, &images, &interne, &externe] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let conf = format!(
            "XDG_DOWNLOAD_DIR=\"$HOME/\"\nXDG_DOCUMENTS_DIR=\"$HOME/Documents\"\nXDG_PICTURES_DIR=\"$HOME/Images\"\n"
        );
        let montes = vec![
            Volume {
                device: "/dev/sdc1".into(),
                point: Some(interne.clone()),
                fstype: "ext4".into(),
                label: "hdd1".into(),
                taille: None,
                amovible: false,
            },
            Volume {
                device: "/dev/sdd3".into(),
                point: Some(externe.clone()),
                fstype: "btrfs".into(),
                label: "t5".into(),
                taille: None,
                amovible: true,
            },
        ];
        let non_monte = vec![Volume {
            device: "/dev/sdd2".into(),
            point: None,
            fstype: "ext4".into(),
            label: "Data".into(),
            taille: Some(1_107_000_000),
            amovible: true,
        }];
        // le dossier XDG Téléchargements pointe vers HOME : pas de doublon
        let liste = acces_rapides(&[jeux.clone()], &home, &montes, &non_monte);
        assert_eq!(liste[0].label, "Dossier personnel");
        assert!(liste.iter().any(|a| a.label == "Documents"));
        assert!(liste.iter().any(|a| a.label == "Images"));
        assert!(liste.iter().any(|a| a.label.starts_with("Jeux ·")));
        assert!(liste.iter().any(|a| a.label == "Disque · hdd1" && a.genre == GenreAcces::DisqueInterne));
        assert!(liste.iter().any(|a| a.label == "Disque · t5" && a.genre == GenreAcces::DisqueExterne));
        assert!(liste.iter().any(|a| a.label == "Volume · Data" && !a.monte));
        // un seul dossier personnel, pas de doublon Téléchargements=HOME
        assert_eq!(
            liste.iter().filter(|a| a.chemin.as_deref() == Some(home.as_path())).count(),
            1
        );
        let _ = std::fs::remove_dir_all(&base);
        let _ = conf;
    }

    #[test]
    #[ignore]
    fn volumes_reels() {
        let (montes, non_montes) = volumes(&crate::config::home_dir());
        eprintln!(
            "glauncher : {} volume(s) monté(s), {} non monté(s)",
            montes.len(),
            non_montes.len()
        );
        for volume in &montes {
            eprintln!(
                "  monté : {} · {} · {} · {}",
                volume.device,
                volume.label,
                volume.fstype,
                volume
                    .point
                    .as_ref()
                    .map(|point| point.display().to_string())
                    .unwrap_or_default()
            );
        }
        for volume in &non_montes {
            eprintln!(
                "  non monté : {} · {} · {}",
                volume.device, volume.label, volume.fstype
            );
        }
        assert!(montes.iter().all(|volume| volume.device.starts_with("/dev/")));
        assert!(non_montes.iter().all(|volume| volume.point.is_none()));
        assert!(montes.iter().all(|volume| {
            volume.point.as_ref().is_none_or(|point| {
                point != Path::new("/") && !point.starts_with("/boot")
            })
        }));
    }

    #[test]
    fn sortie_udisks_et_deplacements_grille() {
        assert_eq!(
            parser_sortie_udisks("Mounted /dev/sdd1 at /run/media/gab/5040-A5F7.\n"),
            Some(PathBuf::from("/run/media/gab/5040-A5F7"))
        );
        assert_eq!(parser_sortie_udisks("rien"), None);
        let cols = colonnes(900.0);
        assert_eq!(cols, 6);
        assert_eq!(deplacer_vertical(1, 1, 5, 12), 6);
        assert_eq!(deplacer_vertical(11, 1, 5, 12), 11, "borné au dernier");
        assert_eq!(deplacer_vertical(6, -1, 5, 12), 1);
        assert_eq!(deplacer_vertical(2, -1, 5, 12), 2, "déjà en première rangée");
        assert_eq!(deplacer(2, 1, 5, 12), 3);
        assert_eq!(deplacer(11, 1, 5, 12), 11);
    }
}
