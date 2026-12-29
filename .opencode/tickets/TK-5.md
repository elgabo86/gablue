---
id: TK-5
title: "Gablue Manager : réorganiser les options (services réunis sur une même page, regroupement cohérent)"
status: open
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
