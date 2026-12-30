//! Audio via `pactl` : volumes par flux, sorties/entrées et routage par
//! application (page OPTIONS AUDIO de l'overlay).
//!
//! `pactl list sink-inputs` est aussi la source qui donne, pour CHAQUE flux,
//! son `application.process.id` et son volume : c'est ce qui permet de régler
//! le jeu sans toucher à la musique de fond, ni au son d'une vidéo lancée à
//! côté (la sortie par défaut n'est qu'un des flux).
//!
//! Aucun démon, aucune dépendance : on lit la sortie texte de `pactl` (locale
//! C, format stable) et on écrit par `pactl set-default-sink|source`,
//! `move-sink-input`… Les fonctions de parsing sont pures et testées sur des
//! sorties réelles figées.

use std::process::Command;

/// Chemin absolu par défaut : `gpad` tourne dans une session où le `PATH`
/// n'est pas garanti (même choix que `pactl` dans `refresh_volume`).
/// `PACTL` permet au banc de substituer un binaire factice.
const PACTL: &str = "/usr/bin/pactl";

fn pactl() -> String {
    std::env::var("PACTL").unwrap_or_else(|_| PACTL.to_string())
}

/// Un flux de lecture (une application qui émet du son).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flux {
    /// Index `Sink Input #N` — c'est lui que `pactl` attend pour agir.
    pub index: u32,
    /// PID applicatif (`application.process.id`), 0 si absent.
    pub pid: i32,
    /// Nom de l'application (`application.name`), pour l'affichage.
    pub nom: String,
    pub pourcent: u8,
    pub mute: bool,
    /// Index de la sortie (`Sink: N`) qui reçoit ce flux.
    pub sink: u32,
}

/// Une sortie audio (`Sink #N`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sortie {
    pub index: u32,
    /// Nom pactl (`alsa_output.pci-0000_03_00.1.hdmi-stereo`, `ds4_headphones`…).
    pub name: String,
    /// `Description` de pactl, telle quelle (localisée par le poste).
    pub description: String,
    /// `device.description` (nom matériel : « USB Audio », « Navi 48 HDMI/DP… »).
    pub device: String,
    /// `node.nick`, sinon `alsa.name` (nom du moniteur sur HDMI/DP).
    pub nick: String,
    /// `device.profile.name` (ex. `hdmi-stereo-extra1`).
    pub profile: String,
    /// `device.profile.description` (ex. « Stéréo numérique (HDMI) »).
    pub profile_desc: String,
    /// `Active Port` (ex. `hdmi-output-1`).
    pub port: String,
}

impl Sortie {
    /// Numéro du port HDMI/DP (1, 2…) d'après le profil ALSA ou le port actif.
    /// `None` pour une sortie non HDMI (USB, manette…).
    ///
    /// Les profils PipeWire/ALSA numérotent les ports ainsi : `hdmi-stereo`
    /// (HDMI 1), `hdmi-stereo-extra1` (HDMI 2), `hdmi-stereo-extra2` (HDMI 3) ;
    /// le port actif s'appelle `hdmi-output-0`, `hdmi-output-1`, etc. Se fier
    /// à la seule description ne suffit pas : deux ports HDMI de la même
    /// carte annoncent parfois le même libellé, d'où ce numéro explicite.
    pub fn port_hdmi(&self) -> Option<usize> {
        let noms = format!("{} {}", self.profile, self.name).to_lowercase();
        // suffixe `-extraN` : extra1 = deuxième port, etc.
        if let Some(pos) = noms.find("extra") {
            let chiffres: String = noms[pos + 5..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(n) = chiffres.parse::<usize>() {
                return Some(n + 1);
            }
        }
        let port = self.port.to_lowercase();
        if let Some(pos) = port.find("hdmi-output-") {
            let chiffres: String = port[pos + 12..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(n) = chiffres.parse::<usize>() {
                return Some(n + 1);
            }
        }
        if noms.contains("hdmi") {
            Some(1)
        } else {
            None
        }
    }

    /// Nom du moniteur/écran branché (pour distinguer deux HDMI sur le même
    /// contrôleur), vide si inconnu.
    fn moniteur(&self) -> String {
        let nick = self.nick.trim();
        let generique = nick.is_empty()
            || nick.eq_ignore_ascii_case("hdmi")
            || nick.eq_ignore_ascii_case("displayport")
            || nick.eq_ignore_ascii_case("hdmi/dp");
        if !generique {
            return nick.to_string();
        }
        // repli : crochet final de la description pactl (« [… [VX2718-2KPC] »)
        if let Some(debut) = self.description.find('[') {
            if let Some(fin) = self.description[debut + 1..].find(']') {
                let valeur = self.description[debut + 1..debut + 1 + fin].trim();
                if !valeur.is_empty() {
                    return valeur.to_string();
                }
            }
        }
        String::new()
    }

    /// Libellé principal, unique et lisible : « HDMI 1 - VX2718-2KPC » pour
    /// une sortie HDMI/DP (le numéro de port est toujours dit, une carte peut
    /// en avoir plusieurs), sinon la description pactl.
    pub fn libelle(&self) -> String {
        if let Some(n) = self.port_hdmi() {
            let moniteur = self.moniteur();
            if moniteur.is_empty() {
                format!("HDMI {n}")
            } else {
                format!("HDMI {n} - {moniteur}")
            }
        } else if !self.description.trim().is_empty() {
            self.description.trim().to_string()
        } else if !self.device.trim().is_empty() {
            self.device.trim().to_string()
        } else if !self.nick.trim().is_empty() {
            self.nick.trim().to_string()
        } else {
            self.name.clone()
        }
    }

    /// Seconde ligne : détail matériel utile (contrôleur pour HDMI), ou vide
    /// si le libellé dit déjà tout.
    pub fn detail(&self) -> String {
        if self.port_hdmi().is_some() {
            let d = self.device.trim();
            if !d.is_empty() {
                return d.to_string();
            }
            let p = self.profile_desc.trim();
            if !p.is_empty() {
                return p.to_string();
            }
            return String::new();
        }
        let titre = self.libelle().to_lowercase();
        for candidat in [
            self.profile_desc.trim(),
            self.device.trim(),
            self.nick.trim(),
        ] {
            if !candidat.is_empty() && !titre.contains(&candidat.to_lowercase()) {
                return candidat.to_string();
            }
        }
        String::new()
    }
}

/// Une entrée audio (`Source #N`), hors sources « monitor » des sorties.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EntreeAudio {
    pub index: u32,
    pub name: String,
    pub description: String,
    pub device: String,
    pub nick: String,
    pub profile: String,
    pub profile_desc: String,
    /// `Monitor of Sink` renseigné (≠ `n/a`) : source de monitoring d'une
    /// sortie, pas un micro.
    pub moniteur: bool,
}

/// Suffixe de port qu'ALSA/PipeWire accole parfois à la description d'un
/// micro (« DualSense wireless controller (PS5) Internal Microphone ») : on
/// le sépare en 2e ligne plutôt que de laisser un titre interminable tronqué.
const SUFFIXE_MICRO: &str = " Internal Microphone";

impl EntreeAudio {
    /// Description sans le suffixe de port micro, si présent.
    fn description_courte(&self) -> Option<&str> {
        let desc = self.description.trim();
        let nom = desc.strip_suffix(SUFFIXE_MICRO)?.trim();
        (!nom.is_empty()).then_some(nom)
    }

    pub fn libelle(&self) -> String {
        if let Some(nom) = self.description_courte() {
            nom.to_string()
        } else if !self.description.trim().is_empty() {
            self.description.trim().to_string()
        } else if !self.device.trim().is_empty() {
            self.device.trim().to_string()
        } else if !self.nick.trim().is_empty() {
            self.nick.trim().to_string()
        } else {
            self.name.clone()
        }
    }

    pub fn detail(&self) -> String {
        if self.description_courte().is_some() {
            return SUFFIXE_MICRO.trim().to_string();
        }
        let titre = self.libelle().to_lowercase();
        for candidat in [
            self.profile_desc.trim(),
            self.device.trim(),
            self.nick.trim(),
        ] {
            if !candidat.is_empty() && !titre.contains(&candidat.to_lowercase()) {
                return candidat.to_string();
            }
        }
        String::new()
    }
}

/// Photographie cohérente de l'audio du poste pour la page OPTIONS AUDIO.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstantaneAudio {
    pub sorties: Vec<Sortie>,
    /// Vraies entrées seulement (les monitors de sortie sont écartés).
    pub entrees: Vec<EntreeAudio>,
    pub applications: Vec<Flux>,
    /// Nom pactl de la sortie par défaut (`Default Sink`).
    pub sortie_defaut: String,
    /// Nom pactl de l'entrée par défaut (`Default Source`).
    pub entree_defaut: String,
}

/// Applications regroupées par nom : « changer la sortie de l'appli » déplace
/// tous ses flux d'un coup (un jeu ou un navigateur peut en avoir plusieurs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupeApplication {
    pub nom: String,
    /// Index `Sink Input #N` du groupe.
    pub indices: Vec<u32>,
    /// Sortie commune du groupe ; `None` si ses flux sont sur plusieurs
    /// sorties.
    pub sink: Option<u32>,
    pub pourcent: u8,
    pub mute: bool,
}

/// Applications compagnes reconnues : leur son ne doit pas être pris pour
/// celui du jeu. Comparaison insensible à la casse, en sous-chaîne — un
/// flatpak annonce parfois son nom d'app id (`rocks.shy.VacuumTube`).
const COMPAGNES: [&str; 5] = ["vacuumtube", "jellyfin", "gablue-tv", "tvqt", "youtube"];

/// Ce nom d'application est-il une application compagne (vidéo lancée à côté
/// du jeu) ?
pub fn est_compagne(nom: &str) -> bool {
    let minuscule = nom.to_lowercase();
    COMPAGNES.iter().any(|connue| minuscule.contains(connue))
}

/// Valeur d'une ligne `clé = "valeur"` de la section `Properties`.
fn valeur(ligne: &str, cle: &str) -> Option<String> {
    let reste = ligne.strip_prefix(cle)?.trim_start().strip_prefix('=')?.trim();
    Some(reste.trim_matches('"').to_string())
}

/// Premier pourcentage d'une ligne `Volume: front-left: … / 45% / …`.
fn pourcent(ligne: &str) -> Option<u8> {
    ligne
        .split_whitespace()
        .find_map(|mot| mot.strip_suffix('%').and_then(|chiffres| chiffres.parse::<f32>().ok()))
        .map(|valeur| valeur.round().clamp(0.0, 100.0) as u8)
}

/// Bloc brut de `pactl list sink-inputs` : PID du flux s'il est publié par
/// l'application, sinon celui du client (voir `parser_clients`).
struct Brut {
    index: u32,
    client: u32,
    pid: i32,
    nom: String,
    pourcent: u8,
    mute: bool,
    sink: u32,
}

/// Analyse de `pactl list sink-inputs`. Pure : le banc l'essaie sur une sortie
/// réelle figée, sans toucher au son du poste.
fn parser_brut(texte: &str) -> Vec<Brut> {
    let mut flux: Vec<Brut> = Vec::new();
    let mut courant: Option<Brut> = None;
    for ligne in texte.lines() {
        let texte = ligne.trim();
        if let Some(reste) = texte.strip_prefix("Sink Input #") {
            flux.extend(courant.take());
            courant = reste.trim().parse().ok().map(|index| Brut {
                index,
                client: 0,
                pid: 0,
                nom: String::new(),
                // 100 % tant qu'aucune ligne `Volume:` n'est lue : un flux
                // muet sans volume connu ne doit pas apparaître à 0 %
                pourcent: 100,
                mute: false,
                sink: 0,
            });
            continue;
        }
        let Some(flux) = courant.as_mut() else {
            continue;
        };
        if let Some(reste) = texte.strip_prefix("Client:") {
            flux.client = reste.trim().parse().unwrap_or(0);
        } else if let Some(reste) = texte.strip_prefix("Sink:") {
            flux.sink = reste.trim().parse().unwrap_or(0);
        } else if let Some(valeur) = valeur(texte, "application.process.id") {
            flux.pid = valeur.parse().unwrap_or(0);
        } else if let Some(valeur) = valeur(texte, "application.name") {
            flux.nom = valeur;
        } else if let Some(reste) = texte.strip_prefix("Mute:") {
            flux.mute = reste.trim() == "yes";
        } else if texte.starts_with("Volume:")
            && let Some(valeur) = pourcent(texte)
        {
            flux.pourcent = valeur;
        }
    }
    flux.extend(courant);
    flux
}

/// `pactl list clients` → client → PID applicatif.
///
/// **Indispensable** : sous PipeWire, un flux `mpv` ne publie PAS
/// `application.process.id` dans ses propriétés (constaté le 22/11 sur cette
/// machine : ni mpv, ni une session PipeWire standard ne l'exposent). Le PID
/// est en revanche sur le **client** (`application.process.id`, à défaut
/// `pipewire.sec.pid`), que le flux désigne par `Client: N`.
pub fn parser_clients(texte: &str) -> std::collections::HashMap<u32, i32> {
    let mut carte = std::collections::HashMap::new();
    let mut client: Option<u32> = None;
    let mut pid = 0;
    for ligne in texte.lines() {
        let texte = ligne.trim();
        if let Some(reste) = texte.strip_prefix("Client #") {
            if let Some(client) = client {
                carte.insert(client, pid);
            }
            client = reste.trim().parse().ok();
            pid = 0;
            continue;
        }
        if client.is_none() {
            continue;
        }
        if let Some(valeur) = valeur(texte, "application.process.id") {
            pid = valeur.parse().unwrap_or(0);
        } else if pid == 0
            && let Some(valeur) = valeur(texte, "pipewire.sec.pid")
        {
            pid = valeur.parse().unwrap_or(0);
        }
    }
    if let Some(client) = client {
        carte.insert(client, pid);
    }
    carte
}

/// Fusionne les deux sorties : le PID d'un flux vient de ses propres
/// propriétés, sinon de son client.
pub fn parser(
    texte: &str,
    clients: &std::collections::HashMap<u32, i32>,
) -> Vec<Flux> {
    parser_brut(texte)
        .into_iter()
        .map(|brut| Flux {
            index: brut.index,
            pid: if brut.pid > 0 {
                brut.pid
            } else {
                clients.get(&brut.client).copied().unwrap_or(0)
            },
            nom: brut.nom,
            pourcent: brut.pourcent,
            mute: brut.mute,
            sink: brut.sink,
        })
        .collect()
}

/// `pactl info` → noms de la sortie et de l'entrée par défaut.
pub fn parser_info(texte: &str) -> (String, String) {
    let mut sortie = String::new();
    let mut entree = String::new();
    for ligne in texte.lines() {
        let texte = ligne.trim();
        if let Some(reste) = texte.strip_prefix("Default Sink:") {
            sortie = reste.trim().to_string();
        } else if let Some(reste) = texte.strip_prefix("Default Source:") {
            entree = reste.trim().to_string();
        }
    }
    (sortie, entree)
}

/// `pactl list sinks` → sorties audio.
pub fn parser_sorties(texte: &str) -> Vec<Sortie> {
    let mut sorties: Vec<Sortie> = Vec::new();
    let mut courant: Option<Sortie> = None;
    for ligne in texte.lines() {
        let texte = ligne.trim();
        if let Some(reste) = texte.strip_prefix("Sink #") {
            sorties.extend(courant.take());
            courant = reste.trim().parse().ok().map(|index| Sortie {
                index,
                ..Sortie::default()
            });
            continue;
        }
        let Some(sortie) = courant.as_mut() else {
            continue;
        };
        if let Some(valeur) = texte.strip_prefix("Name:") {
            sortie.name = valeur.trim().to_string();
        } else if let Some(valeur) = texte.strip_prefix("Description:") {
            sortie.description = valeur.trim().to_string();
        } else if let Some(valeur) = texte.strip_prefix("Active Port:") {
            sortie.port = valeur.trim().to_string();
        } else if let Some(valeur) = valeur_cle(texte, "device.description") {
            if !valeur.is_empty() {
                sortie.device = valeur;
            }
        } else if let Some(valeur) = valeur_cle(texte, "node.nick") {
            if !valeur.is_empty() {
                sortie.nick = valeur;
            }
        } else if let Some(valeur) = valeur_cle(texte, "alsa.name") {
            if sortie.nick.is_empty() && !valeur.is_empty() {
                sortie.nick = valeur;
            }
        } else if let Some(valeur) = valeur_cle(texte, "device.profile.name") {
            sortie.profile = valeur;
        } else if let Some(valeur) = valeur_cle(texte, "device.profile.description") {
            sortie.profile_desc = valeur;
        }
    }
    sorties.extend(courant);
    sorties
}

/// `pactl list sources` → entrées (y compris monitors, marqués `moniteur`).
pub fn parser_entrees(texte: &str) -> Vec<EntreeAudio> {
    let mut entrees: Vec<EntreeAudio> = Vec::new();
    let mut courant: Option<EntreeAudio> = None;
    for ligne in texte.lines() {
        let texte = ligne.trim();
        if let Some(reste) = texte.strip_prefix("Source #") {
            entrees.extend(courant.take());
            courant = reste.trim().parse().ok().map(|index| EntreeAudio {
                index,
                ..EntreeAudio::default()
            });
            continue;
        }
        let Some(entree) = courant.as_mut() else {
            continue;
        };
        if let Some(valeur) = texte.strip_prefix("Name:") {
            entree.name = valeur.trim().to_string();
        } else if let Some(valeur) = texte.strip_prefix("Description:") {
            entree.description = valeur.trim().to_string();
        } else if let Some(valeur) = texte.strip_prefix("Monitor of Sink:") {
            let valeur = valeur.trim();
            entree.moniteur = !valeur.is_empty() && valeur != "n/a";
        } else if let Some(valeur) = valeur_cle(texte, "device.description") {
            if !valeur.is_empty() {
                entree.device = valeur;
            }
        } else if let Some(valeur) = valeur_cle(texte, "node.nick") {
            if !valeur.is_empty() {
                entree.nick = valeur;
            }
        } else if let Some(valeur) = valeur_cle(texte, "alsa.name") {
            if entree.nick.is_empty() && !valeur.is_empty() {
                entree.nick = valeur;
            }
        } else if let Some(valeur) = valeur_cle(texte, "device.profile.name") {
            entree.profile = valeur;
        } else if let Some(valeur) = valeur_cle(texte, "device.profile.description") {
            entree.profile_desc = valeur;
        }
    }
    entrees.extend(courant);
    entrees
}

/// `pactl list source-outputs` → `(index du flux d'enregistrement, index de
/// la source qui le reçoit)`.
pub fn parser_source_outputs(texte: &str) -> Vec<(u32, u32)> {
    let mut sorties = Vec::new();
    let mut courant: Option<(u32, u32)> = None;
    for ligne in texte.lines() {
        let texte = ligne.trim();
        if let Some(reste) = texte.strip_prefix("Source Output #") {
            if let Some((index, source)) = courant.take() {
                if source > 0 {
                    sorties.push((index, source));
                }
            }
            courant = reste.trim().parse().ok().map(|index| (index, 0));
            continue;
        }
        if let Some((_, source)) = courant.as_mut() {
            if let Some(reste) = texte.strip_prefix("Source:") {
                *source = reste.trim().parse().unwrap_or(0);
            }
        }
    }
    if let Some((index, source)) = courant {
        if source > 0 {
            sorties.push((index, source));
        }
    }
    sorties
}

/// Comme [`valeur`], pour une ligne de propriétés sans risque de confondre
/// `device.description` avec un autre préfixe.
fn valeur_cle(ligne: &str, cle: &str) -> Option<String> {
    let reste = ligne.strip_prefix(cle)?.trim_start().strip_prefix('=')?;
    Some(reste.trim().trim_matches('"').to_string())
}

/// Regroupe les flux par nom d'application (ordre alphabétique stable).
pub fn grouper_applications(flux: &[Flux]) -> Vec<GroupeApplication> {
    let mut groupes: Vec<GroupeApplication> = Vec::new();
    for f in flux {
        let nom = if f.nom.trim().is_empty() {
            "Application".to_string()
        } else {
            f.nom.trim().to_string()
        };
        if let Some(groupe) = groupes.iter_mut().find(|g| g.nom == nom) {
            groupe.indices.push(f.index);
            groupe.sink = match (groupe.sink, f.sink) {
                (Some(a), b) if a == b => Some(a),
                _ => None,
            };
            groupe.pourcent = groupe.pourcent.max(f.pourcent);
            groupe.mute &= f.mute;
        } else {
            groupes.push(GroupeApplication {
                nom,
                indices: vec![f.index],
                sink: Some(f.sink),
                pourcent: f.pourcent,
                mute: f.mute,
            });
        }
    }
    for groupe in &mut groupes {
        groupe.indices.sort_unstable();
        groupe.indices.dedup();
    }
    groupes.sort_by(|a, b| {
        a.nom.to_lowercase()
            .cmp(&b.nom.to_lowercase())
            .then_with(|| a.nom.cmp(&b.nom))
    });
    groupes
}

/// Flux en cours de lecture sur le poste.
///
/// `LC_ALL=C` est **obligatoire** : pactl est traduit (« Entrée de la
/// destination #88 », « Bouchonné : non », « Sourdine : non »), et un poste en
/// français ne produisait alors AUCUN flux — les lignes VOLUME JEU et VOLUME
/// APP n'apparaissaient jamais (constaté 22/11 sur la session française, le
/// banc à fixtures anglaises ne le voyait pas).
pub fn flux() -> Vec<Flux> {
    let lire = |quoi: &str| {
        std::process::Command::new(pactl())
            .args(["list", quoi])
            .env("LC_ALL", "C")
            .output()
            .map(|sortie| String::from_utf8_lossy(&sortie.stdout).to_string())
            .unwrap_or_default()
    };
    let clients = parser_clients(&lire("clients"));
    parser(&lire("sink-inputs"), &clients)
}

fn executer_pactl(args: &[&str]) -> Result<String, String> {
    let sortie = Command::new(pactl())
        .args(args)
        .env("LC_ALL", "C")
        .env("LANGUAGE", "C")
        .output()
        .map_err(|err| format!("pactl indisponible : {err}"))?;
    let stdout = String::from_utf8_lossy(&sortie.stdout).into_owned();
    if sortie.status.success() {
        return Ok(stdout);
    }
    let stderr = String::from_utf8_lossy(&sortie.stderr);
    let brut = if stderr.trim().is_empty() {
        stdout
    } else {
        stderr.into_owned()
    };
    let ligne = brut
        .lines()
        .map(str::trim)
        .find(|ligne| !ligne.is_empty())
        .unwrap_or("échec de pactl");
    Err(format!(
        "pactl : {}",
        ligne.strip_prefix("Failure: ").unwrap_or(ligne)
    ))
}

/// Lit l'audio complet du poste : sorties, entrées (hors monitors), flux
/// applicatifs et défauts. `pactl` est rapide (~20 ms pour l'ensemble) : appel
/// synchrone à l'ouverture de la page, après une action et une fois par
/// seconde pendant qu'elle est visible.
pub fn lire_instantane() -> Result<InstantaneAudio, String> {
    let info = executer_pactl(&["info"])?;
    let (sortie_defaut, entree_defaut) = parser_info(&info);
    let mut sorties = parser_sorties(&executer_pactl(&["list", "sinks"])?);
    let mut entrees: Vec<EntreeAudio> = parser_entrees(&executer_pactl(&["list", "sources"])?)
        .into_iter()
        .filter(|entree| !entree.moniteur)
        .collect();
    let mut applications = match executer_pactl(&["list", "clients"]) {
        Ok(clients) => {
            let carte = parser_clients(&clients);
            executer_pactl(&["list", "sink-inputs"])
                .map(|texte| parser(&texte, &carte))
                .unwrap_or_default()
        }
        Err(_) => Vec::new(),
    };
    sorties.sort_by(|a, b| {
        a.libelle()
            .to_lowercase()
            .cmp(&b.libelle().to_lowercase())
            .then_with(|| a.index.cmp(&b.index))
    });
    entrees.sort_by(|a, b| {
        a.libelle()
            .to_lowercase()
            .cmp(&b.libelle().to_lowercase())
            .then_with(|| a.index.cmp(&b.index))
    });
    applications.sort_by(|a, b| {
        a.nom
            .to_lowercase()
            .cmp(&b.nom.to_lowercase())
            .then_with(|| a.index.cmp(&b.index))
    });
    Ok(InstantaneAudio {
        sorties,
        entrees,
        applications,
        sortie_defaut,
        entree_defaut,
    })
}

/// Règle le volume d'un flux (0..100 %).
pub fn regler(index: u32, pourcent: u8) -> bool {
    std::process::Command::new(pactl())
        .args([
            "set-sink-input-volume",
            &index.to_string(),
            &format!("{}%", pourcent.min(100)),
        ])
        .env("LC_ALL", "C")
        .status()
        .is_ok_and(|statut| statut.success())
}

/// Pose le muet d'un flux, valeur **explicite** (contrairement à
/// `basculer_mute`, rejouable sans dépendre de l'état courant).
pub fn muet(index: u32, muet: bool) -> bool {
    std::process::Command::new(pactl())
        .args([
            "set-sink-input-mute",
            &index.to_string(),
            if muet { "1" } else { "0" },
        ])
        .env("LC_ALL", "C")
        .status()
        .is_ok_and(|statut| statut.success())
}

/// Bascule le muet d'un flux.
pub fn basculer_mute(index: u32) -> bool {
    std::process::Command::new(pactl())
        .args(["set-sink-input-mute", &index.to_string(), "toggle"])
        .env("LC_ALL", "C")
        .status()
        .is_ok_and(|statut| statut.success())
}

/// Change la sortie par défaut. Les flux qui étaient sur l'ancienne sortie
/// par défaut suivent le changement (sinon le son du jeu restait sur
/// l'ancienne sortie et le choix semblait sans effet) ; un flux déjà routé à
/// la main sur une autre sortie n'est pas touché.
pub fn definir_sortie_defaut(
    nom: &str,
    ancien_index: Option<u32>,
) -> Result<String, String> {
    executer_pactl(&["set-default-sink", nom])?;
    let mut deplaces = 0u32;
    if let Some(ancien) = ancien_index {
        if let Ok(clients) = executer_pactl(&["list", "clients"]) {
            let carte = parser_clients(&clients);
            if let Ok(texte) = executer_pactl(&["list", "sink-inputs"]) {
                for flux in parser(&texte, &carte) {
                    if flux.sink == ancien
                        && executer_pactl(&[
                            "move-sink-input",
                            &flux.index.to_string(),
                            nom,
                        ])
                        .is_ok()
                    {
                        deplaces += 1;
                    }
                }
            }
        }
    }
    if deplaces > 0 {
        Ok(format!(
            "sortie par défaut, {deplaces} flux déplacé{}",
            if deplaces > 1 { "s" } else { "" }
        ))
    } else {
        Ok("sortie par défaut".to_string())
    }
}

/// Change l'entrée par défaut. Les flux d'enregistrement (source-outputs)
/// branchés sur l'ancienne entrée par défaut suivent le changement.
pub fn definir_entree_defaut(
    nom: &str,
    ancien_index: Option<u32>,
) -> Result<String, String> {
    executer_pactl(&["set-default-source", nom])?;
    let mut deplaces = 0u32;
    if let Some(ancien) = ancien_index {
        if let Ok(texte) = executer_pactl(&["list", "source-outputs"]) {
            for (index, source) in parser_source_outputs(&texte) {
                if source == ancien
                    && executer_pactl(&[
                        "move-source-output",
                        &index.to_string(),
                        nom,
                    ])
                    .is_ok()
                {
                    deplaces += 1;
                }
            }
        }
    }
    if deplaces > 0 {
        Ok(format!(
            "entrée par défaut, {deplaces} flux déplacé{}",
            if deplaces > 1 { "s" } else { "" }
        ))
    } else {
        Ok("entrée par défaut".to_string())
    }
}

/// Déplace un ou plusieurs flux vers une sortie (`move-sink-input`). Tous les
/// flux d'une application sont déplacés ensemble ; le premier échec remonte.
pub fn deplacer_flux(indices: &[u32], nom_sortie: &str) -> Result<String, String> {
    for index in indices {
        executer_pactl(&["move-sink-input", &index.to_string(), nom_sortie])?;
    }
    Ok("sortie changée".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SORTIE: &str = "\
Sink Input #63
\tDriver: protocol-native.c
\tOwner Module: 12
\tClient: 145
\tSink: 0
\tMute: no
\tVolume: front-left: 65536 / 100% / 0.00 dB,   front-right: 65536 / 100% / 0.00 dB
\t        balance 0.00
\tProperties:
\t\tmedia.name = \"playStream\"
\t\tapplication.name = \"VacuumTube\"
\t\tapplication.process.id = \"3895\"
\t\tapplication.icon_name = \"rocks.shy.VacuumTube\"

Sink Input #71
\tClient: 146
\tSink: 52
\tMute: yes
\tVolume: front-left: 32768 / 50% / -18.06 dB,   front-right: 32768 / 50% / -18.06 dB
\tProperties:
\t\tapplication.name = \"gwine\"
\t\tapplication.process.id = \"4242\"
";

    /// Aucune table de clients : les PID viennent des propriétés du flux.
    fn seuls() -> std::collections::HashMap<u32, i32> {
        std::collections::HashMap::new()
    }

    #[test]
    fn deux_flux_lus() {
        let flux = parser(SORTIE, &seuls());
        assert_eq!(flux.len(), 2);
        assert_eq!(
            flux[0],
            Flux {
                index: 63,
                pid: 3895,
                nom: "VacuumTube".to_string(),
                pourcent: 100,
                mute: false,
                sink: 0,
            }
        );
        assert_eq!(flux[1].index, 71);
        assert_eq!(flux[1].pid, 4242);
        assert_eq!(flux[1].pourcent, 50);
        assert!(flux[1].mute);
        assert_eq!(flux[1].sink, 52);
    }

    #[test]
    fn sortie_traduite_non_interpretable() {
        // un poste en français : c'est pourquoi `flux()` force LC_ALL=C
        let francais = "\
Entrée de la destination #88\n\tBouchonné : non\n\tSourdine : non\n\tVolume : mono: 65536 / 100% / 0.00 dB\n";
        assert!(parser(francais, &seuls()).is_empty());
    }

    #[test]
    fn sortie_vide_ou_bruitee() {
        assert!(parser("", &seuls()).is_empty());
        assert!(
            parser("Sink Input #x\n\tMute: no\n", &seuls()).is_empty(),
            "index illisible"
        );
        assert!(
            parser("Volume: front-left: 1 / 3% / x\n", &seuls()).is_empty(),
            "hors bloc"
        );
    }

    #[test]
    fn pourcentage_arrondi_et_borne() {
        assert_eq!(pourcent("Volume: front-left: 1 / 44% / x"), Some(44));
        assert_eq!(pourcent("Volume: front-left: 1 / 140% / x"), Some(100));
        assert_eq!(pourcent("Volume: sans valeur"), None);
    }

    #[test]
    fn pid_du_client_quand_le_flux_ne_le_publie_pas() {
        // constaté le 22/11 sur cette machine : sous PipeWire, `mpv` ne met
        // PAS `application.process.id` dans les propriétés de son flux. Sans
        // le client, le flux du jeu n'était rattaché à aucun PID — les lignes
        // VOLUME JEU / VOLUME APP restaient absentes.
        let fluxs = "\
Sink Input #117
\tClient: 125
\tSink: 52
\tMute: no
\tVolume: front-center: 65536 / 100% / 0.00 dB
\tProperties:
\t\tapplication.name = \"mpv\"

Sink Input #118
\tClient: 126
\tSink: 52
\tProperties:
\t\tapplication.name = \"gwine\"
\t\tapplication.process.id = \"4242\"
";
        let clients = "\
Client #125
\tProperties:
\t\tpipewire.sec.pid = \"4241\"
\t\tapplication.process.id = \"4241\"
\t\tapplication.name = \"mpv\"

Client #126
\tProperties:
\t\tpipewire.sec.pid = \"4242\"
\t\tapplication.process.id = \"4242\"
";
        let carte = parser_clients(clients);
        assert_eq!(carte.get(&125), Some(&4241));
        assert_eq!(carte.get(&126), Some(&4242));
        let flux = parser(fluxs, &carte);
        assert_eq!(flux.len(), 2);
        assert_eq!(flux[0].pid, 4241, "PID pris sur le client");
        assert_eq!(flux[1].pid, 4242, "propriété du flux prioritaire");
    }

    #[test]
    fn client_sans_pid_retombe_sur_le_sec_pid() {
        let clients = "\
Client #9
\tProperties:
\t\tpipewire.sec.pid = \"3141\"
";
        assert_eq!(parser_clients(clients).get(&9), Some(&3141));
        assert!(parser_clients("").is_empty());
    }

    #[test]
    fn applications_compagnes() {
        assert!(est_compagne("VacuumTube"));
        assert!(est_compagne("rocks.shy.VacuumTube"));
        assert!(est_compagne("Jellyfin Desktop"));
        assert!(est_compagne("tvqt"));
        assert!(!est_compagne("gwine"));
        assert!(!est_compagne("plasmashell"));
    }

    #[test]
    fn info_sortie_et_entree_par_defaut() {
        let info = "\
Server Name: PulseAudio (on PipeWire 1.6.12)
Default Sink: alsa_output.pci-0000_03_00.1.hdmi-stereo
Default Source: alsa_input.usb-Generic_USB_Audio-00.HiFi__Mic__source
";
        assert_eq!(
            parser_info(info),
            (
                "alsa_output.pci-0000_03_00.1.hdmi-stereo".to_string(),
                "alsa_input.usb-Generic_USB_Audio-00.HiFi__Mic__source".to_string(),
            )
        );
        assert_eq!(parser_info(""), (String::new(), String::new()));
    }

    const SINKS: &str = "\
Sink #52
\tState: RUNNING
\tName: alsa_output.pci-0000_03_00.1.hdmi-stereo
\tDescription: Navi 48 HDMI/DP Audio Controller Stéréo numérique (HDMI) [VX2718-2KPC]
\tProperties:
\t\talsa.name = \"VX2718-2KPC\"
\t\tnode.nick = \"VX2718-2KPC\"
\t\tdevice.profile.name = \"hdmi-stereo\"
\t\tdevice.profile.description = \"Stéréo numérique (HDMI)\"
\t\tdevice.description = \"Navi 48 HDMI/DP Audio Controller\"
\tActive Port: hdmi-output-0

Sink #77
\tName: alsa_output.usb-Generic_USB_Audio-00.HiFi__Speaker__sink
\tDescription: USB Audio Speakers
\tProperties:
\t\tnode.nick = \"USB Audio\"
\t\tdevice.profile.name = \"HiFi__Speaker__sink\"
\t\tdevice.profile.description = \"Speakers\"
\t\tdevice.description = \"USB Audio\"
\tActive Port: [Out] Speaker

Sink #90
\tName: alsa_output.pci-0000_03_00.1.hdmi-stereo-extra1
\tDescription: Navi 48 HDMI/DP Audio Controller Stéréo numérique (HDMI)
\tProperties:
\t\tnode.nick = \"LG TV\"
\t\tdevice.profile.name = \"hdmi-stereo-extra1\"
\t\tdevice.profile.description = \"Stéréo numérique (HDMI)\"
\t\tdevice.description = \"Navi 48 HDMI/DP Audio Controller\"
\tActive Port: hdmi-output-1
";

    #[test]
    fn sorties_lues_et_hdmi_numerotes() {
        let sorties = parser_sorties(SINKS);
        assert_eq!(sorties.len(), 3);
        assert_eq!(sorties[0].index, 52);
        assert_eq!(sorties[0].name, "alsa_output.pci-0000_03_00.1.hdmi-stereo");
        assert_eq!(sorties[0].port_hdmi(), Some(1));
        assert_eq!(sorties[0].libelle(), "HDMI 1 - VX2718-2KPC");
        assert_eq!(sorties[0].detail(), "Navi 48 HDMI/DP Audio Controller");
        assert_eq!(sorties[1].port_hdmi(), None);
        assert_eq!(sorties[1].libelle(), "USB Audio Speakers");
        assert_eq!(sorties[2].port_hdmi(), Some(2), "extra1 = deuxième port HDMI");
        assert_eq!(sorties[2].libelle(), "HDMI 2 - LG TV");
        // même libellé de description pour les deux HDMI : le numéro de port
        // les distingue toujours (demandé)
        assert_ne!(sorties[0].libelle(), sorties[2].libelle());
        // un nick générique « HDMI » ne doit pas produire « HDMI 1 - HDMI »
        let generique = Sortie {
            profile: "hdmi-stereo".to_string(),
            nick: "HDMI".to_string(),
            ..Sortie::default()
        };
        assert_eq!(generique.libelle(), "HDMI 1");
    }

    #[test]
    fn port_actif_hdmi_distingue_sans_suffixe_extra() {
        let mut sortie = Sortie {
            profile: "hdmi-stereo".to_string(),
            name: "alsa_output.pci-0000_03_00.1.hdmi-stereo".to_string(),
            port: "hdmi-output-2".to_string(),
            nick: "TV Salon".to_string(),
            ..Sortie::default()
        };
        assert_eq!(sortie.port_hdmi(), Some(3), "hdmi-output-2 = HDMI 3");
        assert_eq!(sortie.libelle(), "HDMI 3 - TV Salon");
        sortie.port = "hdmi-output-1".to_string();
        assert_eq!(sortie.port_hdmi(), Some(2));
        sortie.port = "hdmi-output-0".to_string();
        assert_eq!(sortie.port_hdmi(), Some(1));
    }

    const SOURCES: &str = "\
Source #79
\tName: alsa_input.usb-Generic_USB_Audio-00.HiFi__Mic__source
\tDescription: USB Audio Microphone
\tMonitor of Sink: n/a
\tProperties:
\t\tnode.nick = \"USB Audio\"
\t\tdevice.description = \"USB Audio\"

Source #52
\tName: alsa_output.pci-0000_03_00.1.hdmi-stereo.monitor
\tDescription: Monitor of Navi 48 HDMI/DP Audio Controller
\tMonitor of Sink: 52
\tProperties:
\t\tnode.nick = \"VX2718-2KPC\"

Source #3302
\tName: alsa_input.usb-Sony_Interactive_Entertainment_DualSense_Wireless_Controller-00.Default__Mic__source
\tDescription: DualSense wireless controller (PS5) Internal Microphone
\tMonitor of Sink: n/a
";

    #[test]
    fn entrees_lues_et_monitors_marques() {
        let entrees = parser_entrees(SOURCES);
        assert_eq!(entrees.len(), 3);
        assert_eq!(entrees[0].index, 79);
        assert!(!entrees[0].moniteur);
        assert_eq!(entrees[0].libelle(), "USB Audio Microphone");
        assert!(entrees[1].moniteur, "monitor d'une sortie");
        assert!(!entrees[2].moniteur);
        assert_eq!(
            entrees[2].libelle(),
            "DualSense wireless controller (PS5)"
        );
        assert_eq!(entrees[2].detail(), "Internal Microphone");
    }

    #[test]
    fn source_outputs_relus() {
        let texte = "\
Source Output #12
\tClient: 44
\tSource: 79
\tProperties:
\t\tapplication.name = \"OBS\"

Source Output #13
\tClient: 45
\tSource: 80
";
        assert_eq!(parser_source_outputs(texte), vec![(12, 79), (13, 80)]);
        assert!(parser_source_outputs("").is_empty());
    }

    #[test]
    fn applications_groupees_par_nom_et_sortie() {
        let flux = |index, nom: &str, sink| Flux {
            index,
            pid: 1,
            nom: nom.to_string(),
            pourcent: 50,
            mute: false,
            sink,
        };
        let liste = vec![
            flux(7, "gwine", 52),
            flux(3, "VacuumTube", 52),
            flux(9, "gwine", 52),
            flux(10, "mpv", 52),
            flux(11, "mpv", 77),
        ];
        let groupes = grouper_applications(&liste);
        assert_eq!(
            groupes.iter().map(|g| g.nom.as_str()).collect::<Vec<_>>(),
            vec!["gwine", "mpv", "VacuumTube"]
        );
        let gwine = groupes.iter().find(|g| g.nom == "gwine").unwrap();
        assert_eq!(gwine.indices, vec![7, 9]);
        assert_eq!(gwine.sink, Some(52));
        let mpv = groupes.iter().find(|g| g.nom == "mpv").unwrap();
        assert_eq!(mpv.indices, vec![10, 11]);
        assert_eq!(mpv.sink, None, "deux sorties différentes : ambigu");
        // nom vide replié sur un libellé lisible
        let vide = grouper_applications(&[flux(1, "  ", 0)]);
        assert_eq!(vide[0].nom, "Application");
    }

    /// Photographie réelle du poste via pactl (lecture seule). Ignorée par
    /// défaut (`cargo test -- --ignored`).
    #[test]
    #[ignore = "pactl local : photographie réelle, aucune action"]
    fn instantane_audio_reel() {
        match lire_instantane() {
            Ok(instantane) => {
                for sortie in &instantane.sorties {
                    eprintln!(
                        "sortie #{} : {} | detail={:?} | defaut={} | nom={}",
                        sortie.index,
                        sortie.libelle(),
                        sortie.detail(),
                        sortie.name == instantane.sortie_defaut,
                        sortie.name
                    );
                }
                for entree in &instantane.entrees {
                    eprintln!(
                        "entree #{} : {} | detail={:?} | defaut={} | nom={}",
                        entree.index,
                        entree.libelle(),
                        entree.detail(),
                        entree.name == instantane.entree_defaut,
                        entree.name
                    );
                }
                for groupe in grouper_applications(&instantane.applications) {
                    eprintln!(
                        "appli {} : flux={:?} sortie={:?}",
                        groupe.nom, groupe.indices, groupe.sink
                    );
                }
            }
            Err(err) => eprintln!("pactl indisponible : {err}"),
        }
    }
}
