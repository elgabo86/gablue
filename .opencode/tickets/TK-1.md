---
id: TK-1
title: "glauncher : écran de gestion des manettes (scanner, synchroniser, connecter)"
status: open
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
