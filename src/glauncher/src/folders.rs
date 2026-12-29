//! Choix des dossiers de jeux depuis le launcher, à la manette.
//!
//! La liste des dossiers surveillés (`game_dirs` de `config.toml`) : on ajoute,
//! on retire — retirer ne touche **jamais** au disque, c'est seulement « ne plus
//! scanner ce dossier ». La navigation dans les dossiers vit dans `chooser.rs`.
//!
//! Ce module ne connaît ni iced ni la config : il fabrique et vérifie des
//! chemins. Tout est testable sans manette ni fenêtre.

use std::path::{Path, PathBuf};

/// Libellé d'un chemin pour l'écran : `~` remplace le dossier personnel.
pub fn affiche(chemin: &Path) -> String {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return chemin.display().to_string();
    };
    match chemin.strip_prefix(&home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => chemin.display().to_string(),
    }
}

/// Le chemin à parcourir : résolu (`~`, liens) et vérifié comme dossier.
pub fn resolu(chemin: &Path) -> PathBuf {
    let expanse = crate::config::expand(&chemin.to_string_lossy());
    expanse.canonicalize().unwrap_or(expanse)
}

/// Ajoute un dossier à la liste. Refuse un doublon (comparaison sur le chemin
/// résolu : `~/Games` et `/var/home/gab/Games` sont le même dossier) et un
/// fichier qui n'est pas un dossier.
///
/// Le chemin est mémorisé en `~/…` quand il est sous le dossier personnel :
/// c'est la convention déjà écrite par Gablue Manager, et elle survit à un
/// changement de compte.
pub fn ajouter(liste: &mut Vec<String>, chemin: &Path) -> Result<(), String> {
    let cible = resolu(chemin);
    if !cible.is_dir() {
        return Err(format!("{} n'est pas un dossier", affiche(&cible)));
    }
    let deja = liste.iter().any(|connu| resolu(Path::new(connu)) == cible);
    if deja {
        return Err(format!("{} est déjà dans la liste", affiche(&cible)));
    }
    liste.push(affiche(&cible));
    Ok(())
}

/// Retire une entrée de la liste (par index). Rend le chemin retiré, ou
/// `None` si l'index n'existe pas. **Aucun accès disque** : le dossier et son
/// contenu restent intacts.
pub fn retirer(liste: &mut Vec<String>, index: usize) -> Option<String> {
    (index < liste.len()).then(|| liste.remove(index))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bac(nom: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!("glauncher-folders-{nom}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn ajout_refuse_doublon_et_fichier() {
        let base = bac("ajout");
        let jeux = base.join("Jeux");
        std::fs::create_dir(&jeux).unwrap();
        let mut liste: Vec<String> = Vec::new();
        ajouter(&mut liste, &jeux).unwrap();
        assert_eq!(liste.len(), 1);
        assert_eq!(ajouter(&mut liste, &jeux).unwrap_err().contains("déjà"), true);
        // la même cible écrite autrement est reconnue
        let alias = base.join(".").join("Jeux");
        assert!(ajouter(&mut liste, &alias).is_err());
        let fichier = base.join("jeu.lgp");
        std::fs::write(&fichier, b"x").unwrap();
        assert!(ajouter(&mut liste, &fichier).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn retrait_ne_touche_pas_au_disque() {
        let base = bac("retrait");
        let jeux = base.join("Jeux");
        std::fs::create_dir(&jeux).unwrap();
        std::fs::write(jeux.join("jeu.lgp"), b"x").unwrap();
        let mut liste = vec![affiche(&jeux)];
        assert_eq!(retirer(&mut liste, 0).is_some_and(|p| p.contains("Jeux")), true);
        assert!(liste.is_empty());
        assert!(jeux.join("jeu.lgp").exists(), "le dossier reste sur le disque");
        assert!(retirer(&mut liste, 3).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }
}
