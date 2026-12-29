//! Transfert de fichiers entre le poste local et le bureau distant (TK-19).
//!
//! Fonctions pures partagées par `gremote-streamd`, `gremote-client` et la page
//! web d'assistance : assainissement des noms (aucune traversée de chemin),
//! construction `text/uri-list` pour le presse-papiers distant (collage
//! Dolphin), plafonds de taille et choix des dossiers de dépôt/locaux.

use std::path::{Path, PathBuf};

/// Plafond par fichier (2 Gio) et par session de transfert (4 Gio).
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Nombre maximal de chemins mis dans le presse-papiers distant en une fois.
pub const MAX_URI_PATHS: usize = 1024;
/// Longueur maximale d'un nom de composant (octets UTF-8).
pub const MAX_COMPONENT_BYTES: usize = 255;
/// Taille maximale d'une liste `text/uri-list` (cohérente avec le presse-papiers).
pub const MAX_URI_LIST_BYTES: usize = 256 * 1024;

/// Assainit un nom de composant : pas de séparateur, de caractère de contrôle,
/// ni `.`/`..`, taille bornée. Un nom hostile est refusé ou neutralisé.
pub fn sanitize_component(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("nom vide".to_string());
    }
    if trimmed == "." || trimmed == ".." {
        return Err(format!("nom interdit : {}", trimmed));
    }
    let mut out = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        if ch == '/' || ch == '\\' || ch.is_control() {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() || out == "." || out == ".." {
        return Err("nom invalide".to_string());
    }
    if out.len() > MAX_COMPONENT_BYTES {
        return Err(format!(
            "nom trop long ({} octets, maximum {})",
            out.len(),
            MAX_COMPONENT_BYTES
        ));
    }
    Ok(out)
}

/// Assainit un chemin relatif (fichiers d'un dossier déposé) : séparateurs
/// normalisés, chaque composant validé, aucune traversée (`..`) ni chemin absolu.
pub fn sanitize_rel_path(raw: &str) -> Result<String, String> {
    if raw.trim().is_empty() {
        return Err("chemin vide".to_string());
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err("chemin absolu refusé".to_string());
    }
    if raw.len() > 2048 {
        return Err("chemin trop long".to_string());
    }
    let normalized = raw.replace('\\', "/");
    let mut parts = Vec::new();
    for part in normalized.split('/') {
        if part.is_empty() {
            return Err("composant vide dans le chemin".to_string());
        }
        parts.push(sanitize_component(part)?);
    }
    if parts.is_empty() {
        return Err("chemin vide".to_string());
    }
    Ok(parts.join("/"))
}

/// Joint un chemin relatif assaini sous `base` (aucune sortie de `base`).
pub fn safe_join(base: &Path, rel: &str) -> Result<PathBuf, String> {
    let clean = sanitize_rel_path(rel)?;
    let mut out = base.to_path_buf();
    for part in clean.split('/') {
        out.push(part);
    }
    Ok(out)
}

/// Encodage pourcentage d'un chemin pour une URL `file://` (RFC 8089).
pub fn percent_encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.as_bytes() {
        let safe = matches!(
            byte,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/'
        );
        if safe {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

/// Décodage pourcentage (UTF-8 tolérant) pour relire un `file://` du presse-papiers.
pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// URI `file:///absolu/encodé` pour un chemin absolu.
pub fn file_uri(path: &Path) -> Result<String, String> {
    let text = path
        .to_str()
        .ok_or_else(|| "chemin non UTF-8".to_string())?;
    if !path.is_absolute() {
        return Err(format!("chemin non absolu : {}", text));
    }
    Ok(format!("file://{}", percent_encode_path(text)))
}

/// Contenu `text/uri-list` (lignes `file://...` séparées par CRLF).
pub fn uri_list(paths: &[PathBuf]) -> Result<String, String> {
    if paths.is_empty() {
        return Err("aucun chemin".to_string());
    }
    if paths.len() > MAX_URI_PATHS {
        return Err(format!("trop de chemins (maximum {})", MAX_URI_PATHS));
    }
    let mut out = String::new();
    for path in paths {
        out.push_str(&file_uri(path)?);
        out.push_str("\r\n");
    }
    if out.len() > MAX_URI_LIST_BYTES {
        return Err("liste de chemins trop longue".to_string());
    }
    Ok(out)
}

/// Extrait les chemins absolus d'un texte du presse-papiers (`file://...` ou
/// chemin absolu par ligne) ; les lignes invalides/relatives sont ignorées.
pub fn parse_clipboard_paths(text: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim().trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let raw = if let Some(rest) = line.strip_prefix("file://") {
            // file:///chemin ou file://localhost/chemin
            let path_part = if rest.starts_with('/') {
                rest.to_string()
            } else if let Some(idx) = rest.find('/') {
                rest[idx..].to_string()
            } else {
                continue;
            };
            percent_decode(&path_part)
        } else {
            line.to_string()
        };
        if !raw.starts_with('/') {
            continue;
        }
        let path = PathBuf::from(raw);
        if !out.contains(&path) {
            out.push(path);
            if out.len() >= MAX_URI_PATHS {
                break;
            }
        }
    }
    out
}

/// Dossier de dépôt distant : `~/Téléchargements` s'il existe, sinon
/// `~/Downloads`, sinon dossier temporaire de session (`runtime/gremote-files`).
pub fn deposit_dir_in(home: &Path, runtime: &Path) -> (PathBuf, &'static str) {
    let tel = home.join("Téléchargements");
    if tel.is_dir() {
        return (tel, "Téléchargements");
    }
    let dl = home.join("Downloads");
    if dl.is_dir() {
        return (dl, "Téléchargements");
    }
    (runtime.join("gremote-files"), "dossier temporaire")
}

/// Dossier de réception distant à partir de l'environnement.
pub fn server_deposit_dir() -> (PathBuf, &'static str) {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let uid = unsafe { libc::getuid() };
            PathBuf::from(format!("/tmp/gremote-{}", uid))
        });
    deposit_dir_in(&home, &runtime)
}

/// Destination locale par défaut du client natif : `~/Téléchargements` s'il
/// existe, sinon `~/Downloads`, sinon `~/Téléchargements` (créé à l'usage).
pub fn local_download_dir(home: &Path) -> (PathBuf, &'static str) {
    let tel = home.join("Téléchargements");
    if tel.is_dir() {
        return (tel, "Téléchargements");
    }
    let dl = home.join("Downloads");
    if dl.is_dir() {
        return (dl, "Téléchargements");
    }
    (tel, "Téléchargements")
}

/// Nombre de fichiers découverts dans une sélection (fichiers et dossiers),
/// avec contrôle des plafonds. `sizes` = tailles en octets des fichiers.
pub fn check_limits(sizes: &[u64]) -> Result<u64, String> {
    let mut total = 0u64;
    for size in sizes {
        if *size > MAX_FILE_BYTES {
            return Err(format!(
                "fichier trop gros ({} octets, plafond 2 Gio)",
                *size
            ));
        }
        total = total
            .checked_add(*size)
            .ok_or_else(|| "taille totale dépassée".to_string())?;
        if total > MAX_TOTAL_BYTES {
            return Err(format!(
                "transfert trop volumineux ({} octets, plafond 4 Gio)",
                total
            ));
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noms_hostiles_et_traversee() {
        assert_eq!(sanitize_component("photo été.jpg").unwrap(), "photo été.jpg");
        assert_eq!(sanitize_component("a\nb\tc").unwrap(), "a_b_c");
        assert_eq!(sanitize_component("a/b\\c").unwrap(), "a_b_c");
        assert!(sanitize_component("..").is_err());
        assert!(sanitize_component(".").is_err());
        assert!(sanitize_component("   ").is_err());
        assert!(sanitize_component(&"x".repeat(300)).is_err());

        assert_eq!(sanitize_rel_path("dossier/sous/fichier.txt").unwrap(), "dossier/sous/fichier.txt");
        assert_eq!(sanitize_rel_path("dossier\\sous\\fichier.txt").unwrap(), "dossier/sous/fichier.txt");
        assert!(sanitize_rel_path("../evil").is_err());
        assert!(sanitize_rel_path("a/../../b").is_err());
        assert!(sanitize_rel_path("/etc/passwd").is_err());
        assert!(sanitize_rel_path("a//b").is_err());
        assert!(sanitize_rel_path("").is_err());

        let base = Path::new("/tmp/depot");
        let joined = safe_join(base, "a/b/c.txt").unwrap();
        assert_eq!(joined, PathBuf::from("/tmp/depot/a/b/c.txt"));
        assert!(safe_join(base, "../etc/passwd").is_err());
    }

    #[test]
    fn uri_list_et_retour_presse_papiers() {
        let paths = vec![
            PathBuf::from("/home/gab/Téléchargements/photo été.jpg"),
            PathBuf::from("/home/gab/Téléchargements/a#b.txt"),
        ];
        let list = uri_list(&paths).unwrap();
        assert!(list.ends_with("\r\n"));
        let lines: Vec<&str> = list.trim_end().split("\r\n").collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("file:///home/gab/T%C3%A9l%C3%A9chargements/photo%20%C3%A9t%C3%A9.jpg"));
        assert_eq!(lines[1], "file:///home/gab/T%C3%A9l%C3%A9chargements/a%23b.txt");
        let parsed = parse_clipboard_paths(&list);
        assert_eq!(parsed, paths);
        // Chemins nus, commentaires, lignes relatives ignorées.
        let parsed = parse_clipboard_paths(
            "# commentaire\n/home/gab/x.txt\nrelatif/y\nfile://localhost/home/gab/z%20z.txt\n/home/gab/x.txt\n",
        );
        assert_eq!(parsed, vec![
            PathBuf::from("/home/gab/x.txt"),
            PathBuf::from("/home/gab/z z.txt"),
        ]);
        assert!(uri_list(&[PathBuf::from("relatif")]).is_err());
        assert!(uri_list(&[]).is_err());
    }

    #[test]
    fn dossiers_et_plafonds() {
        let tmp = std::env::temp_dir().join(format!("gremote-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let home = tmp.join("home");
        let runtime = tmp.join("run");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&runtime).unwrap();
        let (dir, label) = deposit_dir_in(&home, &runtime);
        assert_eq!(dir, runtime.join("gremote-files"));
        assert_eq!(label, "dossier temporaire");
        std::fs::create_dir_all(home.join("Téléchargements")).unwrap();
        let (dir, label) = deposit_dir_in(&home, &runtime);
        assert_eq!(dir, home.join("Téléchargements"));
        assert_eq!(label, "Téléchargements");
        let (local, label) = local_download_dir(&home);
        assert_eq!(local, home.join("Téléchargements"));
        assert_eq!(label, "Téléchargements");
        let _ = std::fs::remove_dir_all(&tmp);

        assert_eq!(check_limits(&[10, 20, 30]).unwrap(), 60);
        assert!(check_limits(&[MAX_FILE_BYTES + 1]).is_err());
        assert!(check_limits(&[MAX_TOTAL_BYTES / 2 + 1, MAX_TOTAL_BYTES / 2 + 1]).is_err());
    }
}
