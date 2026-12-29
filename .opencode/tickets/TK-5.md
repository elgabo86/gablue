---
id: TK-5
title: "Gablue Manager : réorganiser les options (services réunis sur une même page, regroupement cohérent)"
status: closed
labels: []
parent: null
blocked_by: []
---

## Je veux

Faire un **audit de l'organisation actuelle** de Gablue Manager puis réorganiser les options pour qu'un même domaine soit réuni au même endroit, au lieu d'être éparpillé entre le menu Configuration, ses sous-menus, le panneau « Matériel et système » et les dialogues :

- **les services** (Docker, Serveur SSH, annonce locale Avahi, Tailscale, Gablue Share, Manette Gablue / `gablue-pad`, OpenCode, Gshine, mises à jour automatiques, etc.) ne doivent plus être séparés entre le récap de « Matériel et système » (`services_recap`) et le dialogue « Services et pilotes » (`dialogs/services.py`) : réunir sur **une seule page Services** l'état de chaque service (activé au démarrage, tourne) et ses actions (activer/désactiver, démarrer/arrêter, selon ce qui existe déjà) ;
- regrouper les autres options par domaine clair et cohérent (noyau/démarrage, matériel, réseau, stockage, services, lanceurs/applications…) dans le menu **Configuration** et, si utile, dans une page Réglages unique navigable localement et à distance ; supprimer les doublons et les entrées orphelines plutôt que d'ajouter une énième couche ;
- conserver le comportement local ET distant de chaque action (mêmes helpers `sudo -n`, mêmes scripts SSH), sans régression sur les dialogues existants ;
- le panneau « Matériel et système » reste un résumé de lecture (matériel + état), pas un second menu d'options, mais **ses sections « Services » et « Noyau » sont cliquables** : clic sur Services → ouvre la page Services unique (celle qui réunit état et actions), clic sur Noyau → ouvre le dialogue « Noyau et matériel » de TK-4 ; lien/cursor main et affordance visible sur toute la section.

Livrer d'abord la liste des options et leur nouvel emplacement dans le ticket (ou en commentaire avant de coder) pour valider le découpage, puis l'implémenter.

## Fini quand

- Toutes les options de Gablue Manager ont un emplacement unique et cohérent, documenté dans `src/gablue-manager/AGENTS.md` (tableau domaine → entrée de menu/page).
- Les services sont consultables et pilotables depuis une seule page, avec l'état activé/tourne partout identique (pas de divergence entre récap et page) ; un clic sur la section Services de « Matériel et système » y mène directement (local et distant).
- Les tests existants de `src/gablue-manager/tests/` passent (plus les tests des nouvelles fonctions pures) et un lancement local de `gablue-manager --help` / import ne casse pas.
- Aucun ancien doublon n'est laissé cliquable en double sans raison.

## Ne pas

- Ne pas réintroduire d'options supprimées (ex-ujust ou scripts retirés) sous prétexte de réorganisation.
- Ne pas déplacer les actions distantes vers des helpers différents ni demander un mot de passe là où `sudo -n` suffisait.
- Ne pas casser les raccourcis/CLI existants (`--progress`, `--confirm`, `--choose`, `--tray-state`).

## Découpage proposé (avant code)

Audit des options existantes et nouvel emplacement unique :

| Domaine | Entrée de menu / page | Contenu (local / distant) |
|---|---|---|
| Services | **Configuration ▸ Services…** (page unique, et clic sur la section « Services » de « Matériel et système ») | État « activé/tourne » de tous les services suivis (même source `services_recap_from` que le panneau) + actions existantes : Docker, DisplayLink, Gshine, OpenCode, Manette Gablue (options menu/raccourcis/veille), Serveur SSH, Annonce locale Avahi (boutons), Tailscale/Partage local (ouvrent leurs dialogues existants) ; pilotes/options Vulkan low-latency, Wi-Fi Broadcom wl, historique atuin conservés sur la même page. Local et distant (mêmes helpers `sudo -n`, même script `system_apply_script` par SSH). |
| Noyau / démarrage | **Configuration ▸ Noyau et matériel…** + section « Noyau » cliquable du panneau ; **Configuration ▸ Démarrage ▸** | Noyau et matériel (local+distant, inchangé) ; Démarrage : Menu GRUB, Secure Boot, Démarrer sur un autre système, Redémarrer dans le BIOS (local uniquement). |
| Matériel | **Configuration ▸ Matériel ▸** | Limite thermique NVMe (local+distant), Limite de température CPU (local, si ryzenadj), Optimiser au premier plan (local+distant). |
| Réseau | **Configuration ▸ Réseau ▸** | Tailscale (local+distant), Veille Wi-Fi (local+distant). Serveur SSH / Annonce locale / Partage local ne sont plus dupliqués dans ce menu : leurs actions vivent dans Services… (et le panneau « Accès à ce poste » reste le raccourci de l'onglet Postes SSH). |
| Stockage | **Configuration ▸ Stockage ▸** | Compression Btrfs (local+distant). |
| Lanceurs et jeux | **Configuration ▸ Lanceurs et jeux ▸** | Lanceur de jeux (local), Options de gwine (local+distant), MangoHud (local+distant), Enregistreur et replay (local). |
| Système | **Configuration ▸ Système ▸** | Mises à jour automatiques, Variante de l'image, Session graphique, Écran de connexion (local uniquement). |
| Applications / entretien | **Configuration ▸ Applications…**, **Nettoyer le système…** | Applications (local+distant), Nettoyer le système (local+distant). |
| Actions du poste | **Configuration ▸ Actions ▸** | Distant : Fermer la session de bureau distant, Redémarrer, Éteindre, Installer la clé SSH, Modifier, Supprimer. Local : rien (les actions de démarrage sont dans Démarrage). |

Le panneau « Matériel et système » reste un résumé de lecture : sections **Services** et **Noyau** cliquables (curseur main + « Gérer… »/« Configurer… »), menant respectivement à la page Services et au dialogue Noyau et matériel du bon poste. Aucun second dialogue d'options, aucun doublon de menu.

## Rapport

Page Services unifiée (local et distant) : section « État des services » alimentée par la même source que le panneau (`services_recap_from`), actions directes Serveur SSH / Annonce locale / Tailscale / Partage local + les dix réglages existants. Sonde distante unique `services_probe_script` / `parse_services_probe` (ajoutée à `HARDWARE_SCRIPT`, une connexion SSH), état local via `services_state_local`. `system_apply_script` gère aussi `sshd` et `avahi` en `sudo -n` (mêmes règles sudoers) ; à distance, `RemoteTaskDialog` avec mot de passe seulement sans NOPASSWD.

Menus Configuration local et distant réorganisés par domaine (Services…, Noyau et matériel…, Démarrage, Matériel, Réseau, Stockage, Lanceurs et jeux, Système, puis Nettoyer / Applications ; Actions distantes inchangées). Doublons Serveur SSH / Annonce locale / Partage local retirés du menu ; sections « Services » et « Noyau » du panneau cliquables (curseur main, lien Gérer…/Configurer…), Services ouvre la page du poste affiché.

Vérifications : 247 tests manager OK (dont `test_services_probe_parse`, `test_ssh_avahi_script`, `test_services_section_distante`), dialogue Services local réel (9 lignes d'état) et distant mocké testés hors écran, menus local/distant testés, `gablue-manager --help` et import OK, `./check.sh` vert. `src/gablue-manager/AGENTS.md` mis à jour (tableau domaine → entrée).

```
test thumbs::tests::pas_d_agrandissement ... ok
test sparkles::tests::les_particules_restent_dans_le_cadre ... ok
test gallery::tests::copie_avec_logo_d_un_jpeg_nomme_png ... ok
test thumbs::tests::reduit_et_cache ... ok
test covers::tests::refaite_si_la_cover_change ... ok
test covers::tests::une_image_perso_remplit_le_format_du_type ... ok
test music::tests::une_position_indisponible_ne_bloque_pas ... ok
test covers::tests::normalisation_allege_et_respecte_le_format ... ok

test result: ok. 181 passed; 0 failed; 9 ignored; 0 measured; 0 filtered out; finished in 0.87s

OK
```
