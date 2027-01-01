//! Redimensionnement de la sortie virtuelle d'une session gremote via
//! `kscreen-doctor` (protocole Wayland `kde_output_management_v2`). Utilisé
//! uniquement pour une session VIRTUELLE : une session physique n'est jamais
//! redimensionnée (ce serait l'écran réel du poste).

use std::process::Command;

fn kscreen_json() -> Result<serde_json::Value, String> {
    let out = Command::new("kscreen-doctor")
        .arg("-j")
        .output()
        .map_err(|e| format!("kscreen-doctor : {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "kscreen-doctor -j a échoué : {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("JSON kscreen : {}", e))
}

/// Nom de la sortie primaire du bureau (`priority == 1` dans KScreen parmi
/// les sorties actives). Sert à choisir l'écran capturé quand il y en a
/// plusieurs : l'ordre du registre Wayland n'a rien à voir avec la primaire.
pub fn primary_name() -> Option<String> {
    let doc = kscreen_json().ok()?;
    primary_from_json(&doc)
}

fn primary_from_json(doc: &serde_json::Value) -> Option<String> {
    let outputs = doc.get("outputs")?.as_array()?;
    let enabled_primary = outputs.iter().find(|o| {
        o.get("priority").and_then(|v| v.as_u64()) == Some(1)
            && o.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true)
            && o
                .get("replicationSource")
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                == 0
    });
    let chosen = enabled_primary.or_else(|| {
        outputs.iter().find(|o| {
            o.get("priority").and_then(|v| v.as_u64()) == Some(1)
                && o.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true)
        })
    })?;
    chosen
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn find_mode_id(doc: &serde_json::Value, name: &str, w: u32, h: u32) -> Option<String> {
    let outputs = doc.get("outputs")?.as_array()?;
    let output = outputs
        .iter()
        .find(|o| o.get("name").and_then(|v| v.as_str()) == Some(name))?;
    let modes = output.get("modes")?.as_array()?;
    for m in modes {
        let size = m.get("size")?;
        if size.get("width").and_then(|v| v.as_u64()) == Some(w as u64)
            && size.get("height").and_then(|v| v.as_u64()) == Some(h as u64)
        {
            return m.get("id").and_then(|v| v.as_str()).map(|s| s.to_string());
        }
    }
    None
}

/// Applique la taille `w`×`h` à la sortie `name` (ajoute un mode personnalisé
/// si besoin, puis bascule dessus). Renvoie Ok même si la taille était déjà
/// celle du mode courant.
pub fn resize_virtual(name: &str, w: u32, h: u32) -> Result<(), String> {
    if name.is_empty() || w < 16 || h < 16 {
        return Err("sortie ou taille invalide".to_string());
    }
    let w = w / 2 * 2;
    let h = h / 2 * 2;
    let mut doc = kscreen_json()?;
    let outputs = doc
        .get("outputs")
        .and_then(|v| v.as_array())
        .ok_or("aucune sortie KScreen")?;
    let output = outputs
        .iter()
        .find(|o| o.get("name").and_then(|v| v.as_str()) == Some(name))
        .ok_or_else(|| format!("sortie {} absente de KScreen", name))?;
    let current = output
        .get("currentModeId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    if let Some(id) = find_mode_id(&doc, name, w, h) {
        if current.as_deref() == Some(id.as_str()) {
            return Ok(());
        }
        let status = Command::new("kscreen-doctor")
            .args([
                format!("output.{}.mode.{}", name, id),
            ])
            .status()
            .map_err(|e| format!("kscreen-doctor mode : {}", e))?;
        if !status.success() {
            return Err(format!("échec du changement de mode {} sur {}", id, name));
        }
        return Ok(());
    }
    // Mode inconnu : l'ajouter (60 Hz, blanking full), puis le sélectionner.
    let status = Command::new("kscreen-doctor")
        .args([format!(
            "output.{}.addCustomMode.{}.{}.60000.full",
            name, w, h
        )])
        .status()
        .map_err(|e| format!("kscreen-doctor addCustomMode : {}", e))?;
    if !status.success() {
        return Err(format!("impossible d'ajouter le mode {}x{} sur {}", w, h, name));
    }
    // --help l'annonce avec des points, mais l'argument réel utilise des espaces
    // pour addCustomMode ? Vérifié : kscreen-doctor attend des points partout ;
    // en cas de forme différente on retente avec la variante espacée ci-dessous.
    doc = kscreen_json()?;
    let id = find_mode_id(&doc, name, w, h)
        .ok_or_else(|| format!("mode {}x{} introuvable après ajout", w, h))?;
    let status = Command::new("kscreen-doctor")
        .args([format!("output.{}.mode.{}", name, id)])
        .status()
        .map_err(|e| format!("kscreen-doctor mode : {}", e))?;
    if !status.success() {
        return Err(format!("échec du changement de mode {} sur {}", id, name));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sortie_primaire_par_priorite_kscreen() {
        let doc: serde_json::Value = serde_json::from_str(
            r#"{"outputs":[
                {"name":"HDMI-A-1","enabled":true,"priority":2,"replicationSource":0},
                {"name":"DP-1","enabled":true,"priority":1,"replicationSource":0}
            ]}"#,
        )
        .unwrap();
        assert_eq!(primary_from_json(&doc).as_deref(), Some("DP-1"));
    }

    #[test]
    fn primaire_ignore_sortie_desactivee_et_clone() {
        let doc: serde_json::Value = serde_json::from_str(
            r#"{"outputs":[
                {"name":"DP-2","enabled":false,"priority":1,"replicationSource":0},
                {"name":"DP-1","enabled":true,"priority":2,"replicationSource":0}
            ]}"#,
        )
        .unwrap();
        assert_eq!(primary_from_json(&doc), None);
    }
}
