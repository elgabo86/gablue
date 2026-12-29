---
id: TK-1
title: "glauncher : écran de gestion des manettes (scanner, synchroniser, connecter)"
status: closed
labels: []
parent: null
blocked_by: []
---

## Je veux

Dans glauncher, une interface graphique dédiée aux manettes, pilotable au clavier et à la manette (comme le reste du launcher, y compris en session console sans clavier physique) :

- lister les manettes **actuellement connectées** (USB et Bluetooth) avec leur famille (Xbox, PlayStation, autre) et leur mode de liaison ;
- **scanner** les manettes Bluetooth à proximité (mise en mode appairage) et afficher les appareils trouvés avec leur nom et leur niveau de batterie si disponible ;
- **synchroniser / appairer** une manette en un geste, avec retour d'état clair (en cours, appairée, échec avec la raison) ;
- **connecter / déconnecter** une manette appairée sans quitter le launcher.

L'accès se fait depuis le coin des indicateurs d'état (icône manette) ou les Réglages de glauncher, sans casser la navigation existante ni le lancement de jeux.

## Fini quand

- Le nouvel écran est atteignable au clavier et à la manette depuis glauncher, et on en revient de la même façon.
- Un banc ou une preuve headless couvre la logique (parsing des sorties de scan/appairage, états de l'écran) et `./check.sh` est vert.
- La documentation `src/glauncher/AGENTS.md` décrit l'écran, ses commandes et ses limites.

## Ne pas

- Ne pas graber les manettes ni les couper pendant que l'écran est ouvert (le joueur doit rester libre de s'en servir).
- Ne pas installer de démon ni de service permanent ; réutiliser l'existant (`evdev`, `bluez`/`bluetoothctl`, `gablue-pad`) autant que possible.
- Ne pas ajouter de dépendance système lourde non déjà présente dans l'image Gablue.

## Rapport

Écran `Manettes` implémenté dans glauncher (ouvert depuis Réglages ▸ Manettes… ou clic sur l'icône de manette du coin bas droit) :

- liste des manettes connectées lues en direct via `evdev` (famille, liaison USB/Bluetooth lue dans `sysfs`, adresse `uniq`, batterie BlueZ quand disponible) ;
- inventaire Bluetooth BlueZ (`bluetoothctl devices`/`info`) avec filtre manettes, état appairée/connectée et batterie ;
- scan borné (`bluetoothctl --timeout 10 scan on`) dans un fil de fond, appareils affichés au fil de l'eau puis inventaire relu ;
- synchronisation en un geste (appairage + `trust` automatique + connexion), connexion et déconnexion ; confiance automatique de toute manette appairée à l'inventaire ;
- pilotage clavier et manette (haut/bas, Croix/Entrée, Rond/Échap), aucun grab des manettes, aucun service ajouté ;
- module `src/pads.rs` avec parsing testé (sorties `devices`/`info` réelles DualSense et DualShock 4, lignes de scan `[NEW]`/`[CHG]`, batterie, verdict des échecs BlueZ) ; test ignoré `inventaire_bluez_reel` vérifié sur le poste ;
- `src/glauncher/AGENTS.md` mis à jour (écran, commandes, confiance automatique, limites, banc `GLAUNCHER_PADS_DEMO=1`).

```
test result: ok. 174 passed; 0 failed; 7 ignored; 0 measured; 0 filtered out; finished in 0.80s
OK
```
