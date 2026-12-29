//! Notifications rapides (toasts) **non bloquantes** du launcher.
//!
//! Une petite carte discrète en bas à gauche (icône/point coloré + texte
//! court), qui apparaît en fondu, reste quelques secondes puis s'efface. La
//! pile monte depuis le bas-gauche, au-dessus du pied de page, plafonnée à
//! [`MAX_FILE`] : les plus anciennes laissent la place aux nouvelles. Jamais
//! de vol de clavier ni de manette, jamais de pause de la navigation.
//!
//! **Coût** : l'horloge d'animation ne tourne que pendant l'entrée ou la
//! sortie (20 Hz, [`FRAME_MS`]) ; pendant la tenue, aucun message n'est
//! envoyé — l'expiration est programmée une seule fois par un fil endormi
//! (`programmer`). La mise en page ne dépend que du nombre de cartes, pas du
//! temps : le fondu ne touche que les alphas.
//!
//! Tout ce qui est testable sans interface (file, plafond, anti-répétition,
//! durées, opacité, placement) vit ici, sans dépendance à iced.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Type de notification (couleur et symbole associés dans la vue).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Genre {
    Info,
    Succes,
    Avertissement,
    Erreur,
}

impl Genre {
    /// Les quatre types, dans l'ordre de la démonstration de banc.
    pub fn tous() -> [Genre; 4] {
        [Genre::Info, Genre::Succes, Genre::Avertissement, Genre::Erreur]
    }

    /// Lecture tolérante pour `GLAUNCHER_NOTIFY_DEMO` (accents ou non).
    pub fn depuis_str(valeur: &str) -> Option<Genre> {
        match valeur.trim().to_lowercase().as_str() {
            "info" => Some(Genre::Info),
            "succes" | "succès" | "ok" => Some(Genre::Succes),
            "avertissement" | "avert" | "attention" | "warn" => Some(Genre::Avertissement),
            "erreur" | "error" => Some(Genre::Erreur),
            _ => None,
        }
    }

}

/// Nombre maximal de notifications visibles en même temps (les plus anciennes
/// sont retirées pour laisser la place à la nouvelle).
pub const MAX_FILE: usize = 3;
/// Durée d'affichage par défaut (secondes).
pub const DUREE_DEFAUT: f32 = 4.0;
pub const DUREE_MIN: f32 = 1.0;
pub const DUREE_MAX: f32 = 12.0;
/// Même évènement (type + texte) : pas de nouvelle notification pendant ce
/// délai, pour ne jamais boucler sur un évènement répété.
pub const ANTI_REPETITION: f32 = 4.0;
/// Fondu d'entrée et de sortie (secondes).
pub const FONDU_ENTREE: f32 = 0.18;
pub const FONDU_SORTIE: f32 = 0.22;
/// Intervalle du minuteur d'animation (20 Hz, comme les autres effets).
pub const FRAME_MS: u64 = 50;
pub const FRAME_SECS: f32 = FRAME_MS as f32 / 1000.0;

/// Géométrie de la pile (px, indépendante de la résolution : lisible en 720p
/// comme en 1080p).
pub const LARGEUR: f32 = 340.0;
pub const HAUTEUR: f32 = 46.0;
pub const ECART: f32 = 8.0;
/// Marge du bord gauche et écart avec le pied de page.
pub const MARGE: f32 = 24.0;

/// Durée effective : une durée absente, nulle ou absurde retombe sur le défaut,
/// puis est bornée pour qu'une notification ne reste pas indéfiniment.
pub fn duree_valide(duree: f32) -> f32 {
    if !duree.is_finite() || duree <= 0.0 {
        DUREE_DEFAUT
    } else {
        duree.clamp(DUREE_MIN, DUREE_MAX)
    }
}

/// Une notification de la file.
#[derive(Debug, Clone)]
pub struct Notification {
    pub id: u64,
    pub genre: Genre,
    pub texte: String,
    /// Progression du fondu d'entrée (0 → 1).
    pub entree: f32,
    /// Progression du fondu de sortie (0 → 1), valable si `en_sortie`.
    pub sortie: f32,
    pub en_sortie: bool,
}

impl Notification {
    /// Opacité courante (0 → 1) : entrée ou sortie selon la phase.
    pub fn opacite(&self) -> f32 {
        let entree = self.entree.clamp(0.0, 1.0);
        if self.en_sortie {
            entree * (1.0 - self.sortie).clamp(0.0, 1.0)
        } else {
            entree
        }
    }

    /// Une animation (entrée ou sortie) est-elle en cours ?
    pub fn anime(&self) -> bool {
        if self.en_sortie {
            self.sortie < 1.0
        } else {
            self.entree < 1.0
        }
    }
}

/// File des notifications rapides (plafonnée, avec anti-répétition).
#[derive(Debug, Default)]
pub struct File {
    /// Du plus ancien (index 0, en haut de la pile) au plus récent (en bas).
    items: Vec<Notification>,
    prochain_id: u64,
    /// Dernier envoi par (type, texte), pour l'anti-répétition.
    derniers: HashMap<(Genre, String), f32>,
}

impl File {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn items(&self) -> &[Notification] {
        &self.items
    }

    pub fn est_vide(&self) -> bool {
        self.items.is_empty()
    }

    /// Une entrée ou une sortie est-elle en cours ? Seul cas où le minuteur
    /// d'animation doit tourner.
    pub fn anime(&self) -> bool {
        self.items.iter().any(Notification::anime)
    }

    /// Hauteur totale de la pile (px), pour le placement et l'évitement de la
    /// sélection.
    pub fn hauteur(&self) -> f32 {
        let n = self.items.len() as f32;
        if n == 0.0 {
            0.0
        } else {
            n * HAUTEUR + (n - 1.0) * ECART
        }
    }

    /// Ajoute une notification. Rend son identifiant, ou `None` si le texte est
    /// vide ou si le même évènement (type + texte) est déjà affiché ou vient
    /// d'être émis il y a moins de [`ANTI_REPETITION`] secondes.
    ///
    /// Au-delà de [`MAX_FILE`], la plus ancienne est retirée (elle s'efface) :
    /// la pile ne dépasse jamais le plafond.
    pub fn pousser(
        &mut self,
        genre: Genre,
        texte: &str,
        duree: f32,
        maintenant: f32,
    ) -> Option<u64> {
        let texte = normaliser(texte);
        if texte.is_empty() {
            return None;
        }
        if self
            .items
            .iter()
            .any(|n| n.genre == genre && n.texte == texte)
        {
            return None;
        }
        let cle = (genre, texte.clone());
        if let Some(&dernier) = self.derniers.get(&cle)
            && maintenant >= dernier
            && maintenant - dernier < ANTI_REPETITION
        {
            return None;
        }
        // ménage : les évènements oubliés depuis longtemps n'ont plus à être
        // retenus (la table reste minuscule de toute façon)
        self.derniers
            .retain(|_, &mut t| maintenant >= t && maintenant - t < 60.0);
        self.derniers.insert(cle, maintenant);

        if self.items.len() >= MAX_FILE {
            self.items.remove(0);
        }
        self.prochain_id += 1;
        let id = self.prochain_id;
        self.items.push(Notification {
            id,
            genre,
            texte,
            entree: 0.0,
            sortie: 0.0,
            en_sortie: false,
        });
        Some(id)
    }

    /// La durée est écoulée : passe la notification en fondu de sortie. Faux si
    /// elle n'existe plus ou sort déjà.
    pub fn expirer(&mut self, id: u64) -> bool {
        if let Some(notification) = self
            .items
            .iter_mut()
            .find(|n| n.id == id && !n.en_sortie)
        {
            notification.en_sortie = true;
            notification.sortie = 0.0;
            true
        } else {
            false
        }
    }

    /// Fermeture demandée par un geste (clic sur la carte, touche dédiée) :
    /// même fondu de sortie qu'une expiration.
    pub fn fermer(&mut self, id: u64) -> bool {
        self.expirer(id)
    }

    /// Touche dédiée : toutes les notifications visibles s'effacent.
    pub fn fermer_tout(&mut self) {
        for notification in self.items.iter_mut() {
            if !notification.en_sortie {
                notification.en_sortie = true;
                notification.sortie = 0.0;
            }
        }
    }

    /// Avance les fondus d'un pas `dt` et retire les sorties terminées.
    pub fn avancer(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.25);
        for notification in self.items.iter_mut() {
            if notification.en_sortie {
                notification.sortie =
                    (notification.sortie + dt / FONDU_SORTIE).min(1.0);
            } else if notification.entree < 1.0 {
                notification.entree = (notification.entree + dt / FONDU_ENTREE).min(1.0);
            }
        }
        self.items
            .retain(|notification| !(notification.en_sortie && notification.sortie >= 1.0));
    }
}

/// Texte court sur une seule ligne : bords rognés et espaces normalisés.
fn normaliser(texte: &str) -> String {
    texte.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Rectangle en coordonnées écran (la sélection à éviter, par exemple).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cadre {
    pub x: f32,
    pub y: f32,
    pub largeur: f32,
    pub hauteur: f32,
}

impl Cadre {
    fn intersecte(&self, autre: Cadre) -> bool {
        self.x < autre.x + autre.largeur
            && self.x + self.largeur > autre.x
            && self.y < autre.y + autre.hauteur
            && self.y + self.hauteur > autre.y
    }
}

/// Position de la pile dans la fenêtre : `(gauche, marge_bas)` en pixels.
///
/// Par défaut : bord gauche à [`MARGE`], au-dessus du pied de page (`pied` =
/// hauteur du pied de page + marge basse de la fenêtre) avec [`MARGE`] d'air.
/// Si la pile recouvrirait `selection`, elle monte juste au-dessus d'elle ;
/// sans place au-dessus, elle glisse à sa droite ou à sa gauche. Jamais à
/// droite de l'écran (la zone de `gpad` et des pastilles d'état est réservée).
pub fn placer(
    fenetre: (f32, f32),
    pile: (f32, f32),
    pied: f32,
    selection: Option<Cadre>,
) -> (f32, f32) {
    let gauche = MARGE;
    let bas = pied + MARGE;
    let Some(selection) = selection else {
        return (gauche, bas);
    };
    // rectangle de la pile dans l'état par défaut (y vers le bas)
    let y_bas = fenetre.1 - bas;
    let cadre = Cadre {
        x: gauche,
        y: y_bas - pile.1,
        largeur: pile.0,
        hauteur: pile.1,
    };
    if !cadre.intersecte(selection) {
        return (gauche, bas);
    }
    // au-dessus de la sélection, si la pile y tient entièrement
    if selection.y - ECART - pile.1 >= MARGE {
        return (MARGE, fenetre.1 - (selection.y - ECART));
    }
    // à droite de la sélection (en restant dans la moitié gauche de l'écran)
    let droite = selection.x + selection.largeur + ECART;
    if droite + pile.0 <= (fenetre.0 * 0.5).max(MARGE + pile.0) {
        return (droite, bas);
    }
    // à gauche de la sélection
    let gauche_sel = selection.x - ECART - pile.0;
    if gauche_sel >= MARGE {
        return (gauche_sel, bas);
    }
    // dernier recours : le plus haut possible sans sortir par le haut
    let bas_haut = (fenetre.1 - MARGE - pile.1).max(0.0);
    (MARGE, bas_haut.min(bas))
}

/// Fait dormir un fil `duree` secondes puis poste `Message::NotifyExpire(id)`.
/// Un seul réveil par notification : aucune image redessinée pendant la tenue.
pub fn programmer(id: u64, duree: f32) {
    let duree = Duration::from_secs_f32(duree_valide(duree));
    let _ = std::thread::Builder::new()
        .name("glauncher-toast-expire".into())
        .spawn(move || {
            std::thread::sleep(duree);
            crate::app::post(crate::app::Message::NotifyExpire(id));
        });
}

/// Le minuteur d'animation doit-il envoyer des images ? Piloté par
/// `App::subscription` : vrai seulement pendant une entrée ou une sortie.
static TICKING: AtomicBool = AtomicBool::new(false);

pub fn set_ticking(ticking: bool) {
    TICKING.store(ticking, Ordering::Relaxed);
}

/// Fil endormi qui envoie `Message::NotifyTick` à 20 Hz quand un fondu tourne.
pub fn spawn_ticker() {
    let _ = std::thread::Builder::new()
        .name("glauncher-toast-tick".into())
        .spawn(|| {
            loop {
                std::thread::sleep(Duration::from_millis(FRAME_MS));
                if TICKING.load(Ordering::Relaxed) {
                    crate::app::post(crate::app::Message::NotifyTick);
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plafond_de_trois_et_eviction_de_la_plus_ancienne() {
        let mut file = File::new();
        let a = file.pousser(Genre::Info, "un", DUREE_DEFAUT, 0.0).unwrap();
        let b = file.pousser(Genre::Info, "deux", DUREE_DEFAUT, 1.0).unwrap();
        let c = file.pousser(Genre::Succes, "trois", DUREE_DEFAUT, 2.0).unwrap();
        assert_eq!(file.items().len(), 3);
        assert_eq!(file.hauteur(), 3.0 * HAUTEUR + 2.0 * ECART);
        let d = file
            .pousser(Genre::Erreur, "quatre", DUREE_DEFAUT, 3.0)
            .unwrap();
        assert_eq!(file.items().len(), MAX_FILE);
        assert!(!file.items().iter().any(|n| n.id == a));
        assert_eq!(
            file.items().iter().map(|n| n.id).collect::<Vec<_>>(),
            vec![b, c, d]
        );
    }

    #[test]
    fn duree_bornee_et_expiration_en_fondu() {
        assert_eq!(duree_valide(0.0), DUREE_DEFAUT);
        assert_eq!(duree_valide(f32::NAN), DUREE_DEFAUT);
        assert_eq!(duree_valide(999.0), DUREE_MAX);
        assert_eq!(duree_valide(0.1), DUREE_MIN);

        let mut file = File::new();
        let id = file
            .pousser(Genre::Info, "message", 2.5, 0.0)
            .unwrap();
        assert_eq!(duree_valide(2.5), 2.5);
        // entrée : animée, puis au repos (le minuteur s'arrête pendant la tenue)
        assert!(file.anime());
        file.avancer(FONDU_ENTREE);
        assert_eq!(file.items()[0].entree, 1.0);
        assert_eq!(file.items()[0].opacite(), 1.0);
        assert!(!file.anime());
        // expiration : fondu de sortie puis retrait
        assert!(file.expirer(id));
        assert!(!file.expirer(id), "une seconde expiration est ignorée");
        assert!(file.anime());
        file.avancer(FONDU_SORTIE / 2.0);
        assert_eq!(file.items().len(), 1);
        assert!(file.items()[0].opacite() < 0.6 && file.items()[0].opacite() > 0.4);
        file.avancer(FONDU_SORTIE);
        assert!(file.est_vide());
        assert!(!file.anime());
    }

    #[test]
    fn pas_de_doublon_ni_de_boucle_pour_un_meme_evenement() {
        let mut file = File::new();
        assert!(file.pousser(Genre::Erreur, "échec réseau", DUREE_DEFAUT, 0.0).is_some());
        // pendant l'affichage : même évènement ignoré
        assert!(file.pousser(Genre::Erreur, "échec réseau", DUREE_DEFAUT, 1.0).is_none());
        // un autre type avec le même texte est un autre évènement
        assert!(file.pousser(Genre::Info, "échec réseau", DUREE_DEFAUT, 1.0).is_some());
        // sorti puis réémis trop tôt : toujours ignoré (anti-répétition)
        let id = file.items()[0].id;
        file.expirer(id);
        file.avancer(FONDU_SORTIE);
        assert!(file.pousser(Genre::Erreur, "échec réseau", DUREE_DEFAUT, 2.0).is_none());
        // passé le délai d'anti-répétition, un vrai nouvel évènement repasse
        assert!(
            file.pousser(
                Genre::Erreur,
                "échec réseau",
                DUREE_DEFAUT,
                ANTI_REPETITION + 0.1
            )
            .is_some()
        );
        // texte vide : rien
        assert!(file.pousser(Genre::Info, "   ", DUREE_DEFAUT, 10.0).is_none());
    }

    #[test]
    fn fermeture_par_geste_et_touche_dediee() {
        let mut file = File::new();
        let a = file.pousser(Genre::Info, "a", DUREE_DEFAUT, 0.0).unwrap();
        file.pousser(Genre::Succes, "b", DUREE_DEFAUT, 0.0).unwrap();
        file.avancer(FONDU_ENTREE);
        assert!(file.fermer(a));
        assert!(file.items()[0].en_sortie);
        assert!(!file.items()[1].en_sortie);
        file.fermer_tout();
        assert!(file.items().iter().all(|n| n.en_sortie));
        file.avancer(FONDU_SORTIE);
        assert!(file.est_vide());
    }

    #[test]
    fn genres_lisibles_pour_le_banc() {
        assert_eq!(Genre::depuis_str("info"), Some(Genre::Info));
        assert_eq!(Genre::depuis_str("succès"), Some(Genre::Succes));
        assert_eq!(Genre::depuis_str("succes"), Some(Genre::Succes));
        assert_eq!(Genre::depuis_str("avertissement"), Some(Genre::Avertissement));
        assert_eq!(Genre::depuis_str("erreur"), Some(Genre::Erreur));
        assert_eq!(Genre::depuis_str("inconnu"), None);
        for (genre, mot) in [
            (Genre::Info, "info"),
            (Genre::Succes, "succes"),
            (Genre::Avertissement, "avertissement"),
            (Genre::Erreur, "erreur"),
        ] {
            assert_eq!(Genre::depuis_str(mot), Some(genre));
        }
    }

    #[test]
    fn placement_gauche_au_dessus_du_pied_et_evitement_de_la_selection() {
        let fenetre = (1280.0, 720.0);
        let pile = (LARGEUR, 3.0 * HAUTEUR + 2.0 * ECART);
        let pied = 18.0 + 56.0;
        let defaut = placer(fenetre, pile, pied, None);
        assert_eq!(defaut, (MARGE, pied + MARGE));

        // sélection en haut à gauche : la pile du bas ne la touche pas
        let haut = Cadre { x: 26.0, y: 18.0, largeur: 200.0, hauteur: 280.0 };
        assert_eq!(placer(fenetre, pile, pied, Some(haut)), defaut);

        // sélection en bas à gauche : la pile monte au-dessus d'elle
        let bas = Cadre { x: 26.0, y: 520.0, largeur: 200.0, hauteur: 140.0 };
        let (g, b) = placer(fenetre, pile, pied, Some(bas));
        assert_eq!(g, MARGE);
        let haut_pile = fenetre.1 - b - pile.1;
        assert!(haut_pile >= MARGE, "la pile reste dans l'écran");
        assert!(haut_pile + pile.1 <= bas.y - ECART + 0.01, "au-dessus de la sélection");
        assert!(b > defaut.1);

        // ligne de liste qui occupe presque toute la largeur et le bas :
        // au-dessus aussi
        let ligne = Cadre { x: 80.0, y: 500.0, largeur: 1120.0, hauteur: 72.0 };
        let (g2, b2) = placer(fenetre, pile, pied, Some(ligne));
        assert_eq!(g2, MARGE);
        assert!(fenetre.1 - b2 - pile.1 + pile.1 <= ligne.y - ECART + 0.01);

        // sélection trop haute pour laisser la pile au-dessus et large :
        // la pile passe à droite (moitié gauche conservée)
        let haute = Cadre { x: MARGE, y: 100.0, largeur: 200.0, hauteur: 400.0 };
        let (g3, _) = placer(fenetre, pile, pied, Some(haute));
        assert!(g3 >= haute.x + haute.largeur + ECART - 0.01);
        assert!(g3 + pile.0 <= fenetre.0 * 0.5);
    }
}
