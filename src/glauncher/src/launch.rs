//! Lancement d'un paquet : `gwine` pour un `.wgp`, `lgplaunch` pour un `.lgp`.

use std::path::Path;

use crate::config::Config;
use crate::kwin;
use crate::library::{Game, Kind};

#[derive(Debug, Clone)]
pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
}

impl Launch {
    pub fn describe(&self) -> String {
        std::iter::once(self.program.clone())
            .chain(self.args.iter().cloned())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Construit la commande de lancement (surchargeable pour les tests).
///
/// Surcharge : `launch_override` (posé par `--simulate`) puis la variable
/// d'environnement `GLAUNCHER_LAUNCH_CMD`.
pub fn build(config: &Config, game: &Game) -> Launch {
    let override_cmd = config
        .launch_override
        .clone()
        .or_else(|| std::env::var("GLAUNCHER_LAUNCH_CMD").ok())
        .filter(|cmd| !cmd.trim().is_empty());

    if let Some(override_cmd) = override_cmd {
        return Launch {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), override_cmd],
        };
    }

    let program = match game.kind {
        Kind::Wgp => config.launch_wgp.clone(),
        Kind::Lgp => config.launch_lgp.clone(),
    };
    // options du jeu, **propres à ce poste** (`~/.local/share/glauncher/
    // games.txt`, jamais dans `assets/` partagé) : gamescope, résolution
    // forcée, manettes en mode Xbox. Elles passent devant le paquet, comme
    // n'importe quelle option de `gwine` / `lgplaunch`.
    let options = crate::pergame::lire(&game.slug);
    build_avec(program, game, options)
}

/// La commande, une fois les options du jeu connues (testable sans toucher au
/// fichier de l'utilisateur).
fn build_avec(program: String, game: &Game, options: crate::pergame::Options) -> Launch {
    let mut args = options.arguments();
    args.push(game.path.display().to_string());
    Launch { program, args }
}

/// Relance **headless** d'un paquet `.wgp`/`.lgp` (bouton RELANCER LE JEU de
/// l'overlay manette) : mêmes options propres au jeu, même plein écran KWin et
/// même publication `running.txt` que le launcher normal, sans ouvrir la
/// fenêtre de la bibliothèque. Bloquant jusqu'à la fin de la partie.
pub fn run_pack(config: &Config, pack: &Path) -> Result<i32, String> {
    let ext = pack
        .extension()
        .map(|ext| ext.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let kind = match ext.as_str() {
        "wgp" => Kind::Wgp,
        "lgp" => Kind::Lgp,
        _ => {
            return Err(format!(
                "paquet attendu (.wgp/.lgp) : {}",
                pack.display()
            ));
        }
    };
    if !pack.is_file() {
        return Err(format!("paquet introuvable : {}", pack.display()));
    }
    let nom = pack
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default();
    if nom.is_empty() {
        return Err(format!("nom de paquet illisible : {}", pack.display()));
    }
    let slug = crate::library::slugify(&nom);
    let identities =
        crate::covers::load_identities(&crate::covers::identities_path(&config.assets_dir()));
    let key = crate::covers::key_of(&identities, &slug);
    let game = Game {
        path: pack.to_path_buf(),
        name: nom.clone(),
        kind,
        slug: slug.clone(),
        mtime: 0,
        icon: None,
        cover: None,
        hero: None,
        logo: None,
        thumb: None,
    };
    let commande = build(config, &game);
    let mode = crate::mode::Mode::detect();
    run(
        &commande,
        &config.cache_dir(),
        &slug,
        &key,
        &nom,
        !mode.is_console(),
    )
}

/// Une **autre** partie est-elle en cours ? Renvoie son nom, pour le message.
///
/// `running.txt` est la seule vérité partagée : ce launcher l'écrit pour un
/// `.wgp`/`.lgp`, `gablue-steam-run` pour un jeu Steam (`slug=steam-…`, pour
/// que deux copies du même titre ne se confondent pas). Un fichier dont aucun
/// PID n'existe encore est un reste de plantage : il ne compte pour rien.
///
/// Le mode console n'autorise qu'une partie à la fois (voir `App::launch`) ;
/// le bureau ne bride rien. Limite assumée : un paquet lancé **hors** du
/// launcher (gwine/lgplaunch en direct) publie dans `$XDG_RUNTIME_DIR/gablue`,
/// pas dans ce cache — il reste invisible ici.
pub fn autre_partie(cache: &Path, slug: &str) -> Option<String> {
    let texte = std::fs::read_to_string(kwin::running_path(cache)).ok()?;
    let mut fichier_slug = String::new();
    let mut nom = String::new();
    let mut vivant = false;
    for ligne in texte.lines() {
        let Some((cle, valeur)) = ligne.split_once('=') else {
            continue;
        };
        match cle.trim() {
            "slug" => fichier_slug = valeur.trim().to_string(),
            "nom" => nom = valeur.trim().to_string(),
            "pids" => {
                vivant = valeur
                    .split(',')
                    .filter_map(|p| p.trim().parse::<u32>().ok())
                    .any(|pid| Path::new(&format!("/proc/{pid}")).exists())
            }
            _ => {}
        }
    }
    if !vivant || fichier_slug == slug {
        return None;
    }
    Some(if nom.is_empty() { fichier_slug } else { nom })
}

/// Lance le jeu et attend sa fin ; renvoie le code de sortie.
///
/// Le jeu est mis en plein écran par KWin dès que sa fenêtre apparaît (voir
/// [`crate::kwin`]) : beaucoup de jeux `gwine` / `lgplaunch` s'ouvrent sinon
/// dans une fenêtre 1280×720 au milieu du bureau. La même surveillance publie
/// le jeu en cours (`running.txt`) pour l'overlay manette, qui y lit le slug et
/// les PID du jeu (et le logo s'il est en cache).
///
/// Bloquant : à appeler depuis une tâche iced, jamais depuis l'UI.
///
/// `slug` = paquet (temps de jeu, `running.txt`), `key` = nom **partagé** de
/// ses visuels dans `assets/` (le jeu SteamGridDB, voir `covers::key`) : c'est
/// sous ce nom que l'overlay manette trouvera logo et icône.
pub fn run(
    launch: &Launch,
    cache: &Path,
    slug: &str,
    key: &str,
    nom: &str,
    masquer_curseur: bool,
) -> Result<i32, String> {
    eprintln!("glauncher : lancement de {}", launch.describe());

    let mut child = std::process::Command::new(&launch.program)
        .args(&launch.args)
        .stdin(std::process::Stdio::null())
        .spawn()
        .map_err(|err| format!("lancement impossible ({}) : {err}", launch.program))?;

    let kwin_stop = kwin::watch(child.id(), cache, slug, key, nom, masquer_curseur);

    let status = child
        .wait()
        .map_err(|err| format!("attente de la fin du jeu : {err}"))?;

    kwin_stop.store(true, std::sync::atomic::Ordering::Relaxed);
    kwin::release(cache);

    Ok(status.code().unwrap_or(-1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Kind;

    fn jeu(kind: Kind) -> Game {
        Game {
            path: std::path::PathBuf::from("/tmp/Jeu.lgp"),
            name: "Jeu test".to_string(),
            kind,
            slug: "jeu-test-options".to_string(),
            mtime: 0,
            icon: None,
            cover: None,
            hero: None,
            logo: None,
            thumb: None,
        }
    }

    #[test]
    fn options_du_jeu_dans_la_commande() {
        let config = Config::default();
        // sans réglage : juste le paquet
        let launch = build_avec(
            config.launch_lgp.clone(),
            &jeu(Kind::Lgp),
            crate::pergame::Options::default(),
        );
        assert_eq!(launch.args, vec!["/tmp/Jeu.lgp"]);

        // réglages par jeu, devant le paquet (comme toute option du lanceur)
        let options = crate::pergame::Options {
            gamescope: true,
            resolution: Some(1080),
            xbox: true,
        };
        let launch = build_avec(config.launch_wgp.clone(), &jeu(Kind::Wgp), options);
        assert_eq!(launch.program, "gwine");
        assert_eq!(
            launch.args,
            vec!["--gamescope", "--resolution", "1080", "--xbox", "/tmp/Jeu.lgp"]
        );
    }

    /// `autre_partie` : un AUTRE jeu vivant bloque (et son nom est rendu), le
    /// nôtre non, un fichier dont les PID sont morts (reste de plantage) ne
    /// bloque rien, et l'absence de fichier laisse lancer.
    #[test]
    fn une_seule_partie_a_la_fois() {
        let cache = std::env::temp_dir().join(format!("glauncher-partie-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&cache);
        std::fs::create_dir_all(&cache).unwrap();
        let chemin = crate::kwin::running_path(&cache);
        let moi = std::process::id();

        assert_eq!(autre_partie(&cache, "jeu-a"), None, "aucun fichier");

        std::fs::write(&chemin, format!("slug=jeu-b\nnom=Jeu B\npids={moi}\n")).unwrap();
        assert_eq!(autre_partie(&cache, "jeu-a").as_deref(), Some("Jeu B"));

        assert_eq!(autre_partie(&cache, "jeu-b"), None, "notre propre partie");

        // au-delà de pid_max : aucun /proc, donc un reste de plantage
        std::fs::write(&chemin, "slug=jeu-c\nnom=Jeu C\npids=2147483646\n").unwrap();
        assert_eq!(autre_partie(&cache, "jeu-a"), None, "reste de plantage");

        let _ = std::fs::remove_dir_all(&cache);
    }
}
