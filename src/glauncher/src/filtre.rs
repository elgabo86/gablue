//! Filtres d'état de la bibliothèque (couvertures, identification) et
//! prédicat pur commun avec recherche, année, portée et favoris.
//!
//! Les filtres d'état se lisent uniquement dans l'état déjà chargé
//! (`assets/identities.txt`, `manuals.txt` et handles d'images mémorisés) :
//! aucune requête SteamGridDB n'est déclenchée pour déterminer l'état d'un jeu.

use std::path::{Path, PathBuf};

use crate::state::Scope;

/// Filtre sur la cover (visuel **Grid** présent dans le cache/la mémoire).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CoverFilter {
    #[default]
    Toutes,
    /// Grid présent (`game.cover.is_some()`).
    Avec,
    /// Grid absent (aucun visuel de type Grid).
    Sans,
}

impl CoverFilter {
    /// Libellé de la valeur dans le menu Tri.
    pub fn label(self) -> &'static str {
        match self {
            CoverFilter::Toutes => "toutes",
            CoverFilter::Avec => "avec cover",
            CoverFilter::Sans => "sans cover",
        }
    }

    /// Suffixe court de la pastille de tri, vide quand tout est affiché.
    pub fn short(self) -> &'static str {
        match self {
            CoverFilter::Toutes => "",
            CoverFilter::Avec => "avec cover",
            CoverFilter::Sans => "sans cover",
        }
    }

    /// Cran suivant en boucle : toutes → avec → sans → toutes.
    pub fn next(self) -> Self {
        match self {
            CoverFilter::Toutes => CoverFilter::Avec,
            CoverFilter::Avec => CoverFilter::Sans,
            CoverFilter::Sans => CoverFilter::Toutes,
        }
    }
}

/// Filtre sur l'identité SteamGridDB retenue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IdentFilter {
    #[default]
    Tous,
    /// Aucune identification retenue (`assets/identities.txt`) : les jeux
    /// marqués `.miss` ou `absents.txt` en font partie.
    NonIdentifies,
    /// Identification retenue (automatique ou choisie à la main).
    Identifies,
    /// Identification choisie explicitement (`assets/manuals.txt`).
    Manuels,
}

impl IdentFilter {
    /// Libellé de la valeur dans le menu Tri.
    pub fn label(self) -> &'static str {
        match self {
            IdentFilter::Tous => "tous",
            IdentFilter::NonIdentifies => "non identifiés",
            IdentFilter::Identifies => "identifiés",
            IdentFilter::Manuels => "à la main",
        }
    }

    /// Suffixe court de la pastille de tri, vide quand tout est affiché.
    pub fn short(self) -> &'static str {
        match self {
            IdentFilter::Tous => "",
            IdentFilter::NonIdentifies => "non identifiés",
            IdentFilter::Identifies => "identifiés",
            IdentFilter::Manuels => "à la main",
        }
    }

    /// Cran suivant en boucle : tous → non identifiés → identifiés → à la main.
    pub fn next(self) -> Self {
        match self {
            IdentFilter::Tous => IdentFilter::NonIdentifies,
            IdentFilter::NonIdentifies => IdentFilter::Identifies,
            IdentFilter::Identifies => IdentFilter::Manuels,
            IdentFilter::Manuels => IdentFilter::Tous,
        }
    }
}

/// Ce que le filtrage doit savoir d'un jeu (extrait de `Game` + tables de
/// l'application), sans dépendre d'iced ni de l'état mutable.
pub struct GameFacts<'a> {
    pub name: &'a str,
    pub path: &'a Path,
    pub has_cover: bool,
    pub year: Option<u32>,
    pub identified: bool,
    pub manual: bool,
    pub favorite: bool,
}

/// Critères combinés : recherche, année, portée, filtres d'état, favoris.
pub struct FilterCriteria<'a> {
    pub search: &'a str,
    pub year: Option<u32>,
    pub scope: Scope,
    pub cover: CoverFilter,
    pub identification: IdentFilter,
    pub favorites_only: bool,
    pub game_dirs: &'a [PathBuf],
    pub extra_dirs: &'a [PathBuf],
    pub share_dirs: &'a [PathBuf],
    pub share_point: Option<&'a Path>,
}

/// Texte de comparaison de la recherche : minuscules, sans accents ni
/// ligatures. « Épée » et « epee » doivent trouver le même jeu, et un titre
/// français tapé sans accent ne doit pas demander de le taper avec.
pub fn normalise(texte: &str) -> String {
    let mut sortie = String::with_capacity(texte.len());
    for c in texte.to_lowercase().chars() {
        match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => sortie.push('a'),
            'ç' => sortie.push('c'),
            'è' | 'é' | 'ê' | 'ë' => sortie.push('e'),
            'ì' | 'í' | 'î' | 'ï' => sortie.push('i'),
            'ñ' => sortie.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => sortie.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => sortie.push('u'),
            'ý' | 'ÿ' => sortie.push('y'),
            'œ' => sortie.push_str("oe"),
            'æ' => sortie.push_str("ae"),
            _ => sortie.push(c),
        }
    }
    sortie
}

/// Vrai si le jeu passe tous les critères combinés.
pub fn matches(game: &GameFacts, criteria: &FilterCriteria) -> bool {
    let requete = normalise(criteria.search);
    if !requete.is_empty() && !normalise(game.name).contains(&requete) {
        return false;
    }
    let portee_ok = match criteria.scope {
        // les jeux d'un partage réseau ne font pas partie de la bibliothèque
        Scope::Tous => !criteria
            .share_dirs
            .iter()
            .any(|dir| game.path.starts_with(dir)),
        Scope::Dossiers => criteria
            .game_dirs
            .iter()
            .any(|dir| game.path.starts_with(dir)),
        Scope::Disques => {
            criteria
                .extra_dirs
                .iter()
                .any(|dir| game.path.starts_with(dir))
                && !criteria
                    .game_dirs
                    .iter()
                    .any(|dir| game.path.starts_with(dir))
        }
        Scope::Partage => match criteria.share_point {
            Some(point) => game.path.starts_with(point),
            None => false,
        },
    };
    if !portee_ok {
        return false;
    }
    if criteria.favorites_only && !game.favorite {
        return false;
    }
    // seuls les jeux dont l'année est connue répondent au filtre d'année
    if let Some(year) = criteria.year
        && game.year != Some(year)
    {
        return false;
    }
    let cover_ok = match criteria.cover {
        CoverFilter::Toutes => true,
        CoverFilter::Avec => game.has_cover,
        CoverFilter::Sans => !game.has_cover,
    };
    if !cover_ok {
        return false;
    }
    match criteria.identification {
        IdentFilter::Tous => true,
        IdentFilter::NonIdentifies => !game.identified,
        IdentFilter::Identifies => game.identified,
        IdentFilter::Manuels => game.manual,
    }
}

/// Index du jeu à sélectionner après un filtrage : le jeu courant s'il est
/// encore visible, sinon le premier jeu visible (0, même liste vide).
pub fn selection_apres_filtre(current: Option<&str>, visibles: &[&str]) -> usize {
    current
        .and_then(|slug| visibles.iter().position(|&visible| visible == slug))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::LazyLock;

    fn faits<'a>(
        name: &'a str,
        path: &'a Path,
        has_cover: bool,
        year: Option<u32>,
        identified: bool,
        manual: bool,
        favorite: bool,
    ) -> GameFacts<'a> {
        GameFacts {
            name,
            path,
            has_cover,
            year,
            identified,
            manual,
            favorite,
        }
    }

    struct Jeu {
        slug: &'static str,
        name: &'static str,
        path: &'static str,
        has_cover: bool,
        year: Option<u32>,
        identified: bool,
        manual: bool,
        favorite: bool,
    }

    const JEUX: [Jeu; 5] = [
        Jeu {
            slug: "alpha",
            name: "Alpha",
            path: "/jeux/alpha.lgp",
            has_cover: true,
            year: Some(1998),
            identified: true,
            manual: false,
            favorite: true,
        },
        Jeu {
            slug: "beta",
            name: "Bêta",
            path: "/jeux/beta.lgp",
            has_cover: false,
            year: Some(1998),
            identified: false,
            manual: false,
            favorite: false,
        },
        Jeu {
            slug: "gamma",
            name: "Gamma",
            path: "/disques/gamma.lgp",
            has_cover: true,
            year: Some(2010),
            identified: false,
            manual: false,
            favorite: true,
        },
        Jeu {
            slug: "delta",
            name: "Delta",
            path: "/jeux/delta.wgp",
            has_cover: false,
            year: None,
            identified: true,
            manual: true,
            favorite: false,
        },
        Jeu {
            slug: "partage",
            name: "Partage",
            path: "/partage/x/jeu.lgp",
            has_cover: true,
            year: Some(2010),
            identified: true,
            manual: true,
            favorite: false,
        },
    ];

    static JEUX_DIRS: LazyLock<[PathBuf; 1]> = LazyLock::new(|| [PathBuf::from("/jeux")]);
    static DISQUES_DIRS: LazyLock<[PathBuf; 1]> = LazyLock::new(|| [PathBuf::from("/disques")]);
    static PARTAGE_DIRS: LazyLock<[PathBuf; 1]> = LazyLock::new(|| [PathBuf::from("/partage")]);

    fn criteres<'a>() -> FilterCriteria<'a> {
        FilterCriteria {
            search: "",
            year: None,
            scope: Scope::Tous,
            cover: CoverFilter::Toutes,
            identification: IdentFilter::Tous,
            favorites_only: false,
            game_dirs: &JEUX_DIRS[..],
            extra_dirs: &DISQUES_DIRS[..],
            share_dirs: &PARTAGE_DIRS[..],
            share_point: None,
        }
    }

    fn slugs(criteres: &FilterCriteria) -> Vec<&'static str> {
        JEUX
            .iter()
            .filter(|jeu| {
                let path = Path::new(jeu.path);
                let facts = faits(
                    jeu.name,
                    path,
                    jeu.has_cover,
                    jeu.year,
                    jeu.identified,
                    jeu.manual,
                    jeu.favorite,
                );
                matches(&facts, criteres)
            })
            .map(|jeu| jeu.slug)
            .collect()
    }

    #[test]
    fn filtres_d_etat_couvertures() {
        let mut c = criteres();
        c.cover = CoverFilter::Avec;
        assert_eq!(slugs(&c), vec!["alpha", "gamma"]);
        c.cover = CoverFilter::Sans;
        assert_eq!(slugs(&c), vec!["beta", "delta"]);
        c.cover = CoverFilter::Toutes;
        assert_eq!(
            slugs(&c),
            vec!["alpha", "beta", "gamma", "delta"]
        );
    }

    #[test]
    fn filtres_d_etat_identification() {
        let mut c = criteres();
        c.identification = IdentFilter::NonIdentifies;
        assert_eq!(slugs(&c), vec!["beta", "gamma"]);
        c.identification = IdentFilter::Identifies;
        assert_eq!(slugs(&c), vec!["alpha", "delta"]);
        c.identification = IdentFilter::Manuels;
        assert_eq!(slugs(&c), vec!["delta"]);
        c.identification = IdentFilter::Tous;
        assert_eq!(
            slugs(&c),
            vec!["alpha", "beta", "gamma", "delta"]
        );
    }

    #[test]
    fn combinaisons_recherche_annee_portee_etat() {
        // recherche sans accent + cover sans + année + portée dossiers
        let mut c = criteres();
        c.search = "beta";
        c.cover = CoverFilter::Sans;
        c.year = Some(1998);
        c.scope = Scope::Dossiers;
        assert_eq!(slugs(&c), vec!["beta"]);

        // année + non identifiés : Bêta seulement
        let mut c = criteres();
        c.year = Some(1998);
        c.identification = IdentFilter::NonIdentifies;
        assert_eq!(slugs(&c), vec!["beta"]);

        // favoris + cover avec + dossiers choisis : Alpha seulement
        let mut c = criteres();
        c.favorites_only = true;
        c.cover = CoverFilter::Avec;
        c.scope = Scope::Dossiers;
        assert_eq!(slugs(&c), vec!["alpha"]);

        // identifiés + sans cover : Delta seulement
        let mut c = criteres();
        c.identification = IdentFilter::Identifies;
        c.cover = CoverFilter::Sans;
        assert_eq!(slugs(&c), vec!["delta"]);

        // disques scannés : Gamma (hors dossier choisi)
        let mut c = criteres();
        c.scope = Scope::Disques;
        assert_eq!(slugs(&c), vec!["gamma"]);

        // portée partage : le point de montage filtre, Tous l'écarte
        static POINT: LazyLock<PathBuf> = LazyLock::new(|| PathBuf::from("/partage/x"));
        let mut c = criteres();
        c.scope = Scope::Partage;
        c.share_point = Some(POINT.as_path());
        assert_eq!(slugs(&c), vec!["partage"]);
        c.scope = Scope::Tous;
        c.share_point = None;
        assert!(!slugs(&c).contains(&"partage"));

        // année inconnue : Delta n'apparaît jamais dans un filtre d'année
        let mut c = criteres();
        c.year = Some(2010);
        assert_eq!(slugs(&c), vec!["gamma"]);
        c.year = Some(1999);
        assert!(slugs(&c).is_empty());
    }

    #[test]
    fn cycles_et_libelles_des_filtres() {
        assert_eq!(CoverFilter::default(), CoverFilter::Toutes);
        assert_eq!(CoverFilter::Toutes.next(), CoverFilter::Avec);
        assert_eq!(CoverFilter::Avec.next(), CoverFilter::Sans);
        assert_eq!(CoverFilter::Sans.next(), CoverFilter::Toutes);
        assert_eq!(CoverFilter::Toutes.short(), "");
        assert_eq!(CoverFilter::Sans.label(), "sans cover");
        assert_eq!(CoverFilter::Sans.short(), "sans cover");

        assert_eq!(IdentFilter::default(), IdentFilter::Tous);
        assert_eq!(IdentFilter::Tous.next(), IdentFilter::NonIdentifies);
        assert_eq!(IdentFilter::NonIdentifies.next(), IdentFilter::Identifies);
        assert_eq!(IdentFilter::Identifies.next(), IdentFilter::Manuels);
        assert_eq!(IdentFilter::Manuels.next(), IdentFilter::Tous);
        assert_eq!(IdentFilter::Tous.short(), "");
        assert_eq!(IdentFilter::NonIdentifies.label(), "non identifiés");
        assert_eq!(IdentFilter::NonIdentifies.short(), "non identifiés");
    }

    #[test]
    fn selection_apres_filtrage_garde_le_jeu_ou_prend_le_premier() {
        let visibles = ["alpha", "gamma", "omega"];
        assert_eq!(selection_apres_filtre(Some("gamma"), &visibles), 1);
        // l'ancien jeu a disparu : premier visible
        assert_eq!(selection_apres_filtre(Some("beta"), &visibles), 0);
        assert_eq!(selection_apres_filtre(None, &visibles), 0);
        // liste vide : index 0 sans panique
        let vide: [&str; 0] = [];
        assert_eq!(selection_apres_filtre(Some("alpha"), &vide), 0);
    }

    #[test]
    fn normalise_recherche() {
        assert_eq!(normalise("Épée de Légende"), "epee de legende");
        assert!(normalise("The Legend of Zelda").contains(&normalise("ZELDA")));
        assert!(normalise("Cœur").contains(&normalise("coeur")));
        assert!(normalise("Æther").contains(&normalise("aether")));
    }

}
