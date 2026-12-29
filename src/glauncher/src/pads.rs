//! Manettes Bluetooth depuis le launcher : simple adaptateur au-dessus de la
//! crate partagée `gablue-pads` (même logique BlueZ que l'overlay `gpad`).
//!
//! Aucun démon ni service permanent : on interroge BlueZ par `bluetoothctl`.
//! Les opérations longues (scan, appairage, connexion, oubli) tournent dans un
//! fil et remontent par [`Evenement`] ; l'interface n'attend jamais
//! `bluetoothctl`. Aucun grab : les manettes restent utilisables pendant que
//! l'écran est ouvert.

pub use gablue_pads::{
    Action, Appareil, Evenement, Famille, Infos, action_pour, appairer_async, connecter_async,
    deconnecter_async, est_annule, famille, inventaire_async, libelle_action, lire_inventaire,
    nom_manette, oublier_async, parser_info, parser_ligne_scan, parser_liste,
};

/// Durée du scan Bluetooth (secondes). Surchargeable pour le banc
/// (`GLAUNCHER_BT_SCAN_SECS`) sans recompiler.
const SCAN_SECS: u64 = 10;

fn duree_scan() -> u64 {
    std::env::var("GLAUNCHER_BT_SCAN_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| *v > 0 && *v <= 60)
        .unwrap_or(SCAN_SECS)
}

/// Lance un scan Bluetooth borné (`--timeout`) et remonte les manettes au fil
/// de l'eau puis l'inventaire complet à la fin.
pub fn scanner_async<F>(emit: F)
where
    F: Fn(Evenement) + Send + 'static,
{
    let _ = gablue_pads::scanner_async(duree_scan(), emit);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_selon_etat_et_famille() {
        let base = Appareil {
            mac: "58:10:31:15:79:F8".into(),
            nom: "DualSense Wireless Controller".into(),
            famille: famille(None, "DualSense Wireless Controller"),
            apparie: false,
            connecte: false,
            trusted: false,
            batterie: None,
        };
        assert_eq!(base.famille, Famille::Playstation);
        assert_eq!(action_pour(&base), Action::Synchroniser);
        let appaire = Appareil {
            apparie: true,
            ..base
        };
        assert_eq!(action_pour(&appaire), Action::Connecter);
        assert_eq!(
            action_pour(&Appareil {
                connecte: true,
                ..appaire.clone()
            }),
            Action::Deconnecter
        );
        assert_eq!(libelle_action(Action::Deconnecter), "Déconnecter");
    }
}
