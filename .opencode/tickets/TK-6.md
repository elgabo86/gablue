---
id: TK-6
title: "glauncher : raccourci clavier vers les options + menus et menu Options plus présentables"
status: open
labels: []
parent: null
blocked_by: []
---

## Je veux

Deux améliorations liées à l'ergonomie de glauncher, au clavier comme à la manette :

1. **Accès clavier aux options**
   - Un raccourci clavier **clair et documenté** pour ouvrir la page « Réglages » du launcher (aujourd'hui `F2` sur la liste, mais absent de la page d'un jeu et invisible dans les aides à l'écran) et pour ouvrir le **menu « Options ▸ »** d'un jeu (aujourd'hui sans raccourci depuis la liste ni depuis la page, retiré le 20/11).
   - Le raccourci doit fonctionner depuis la bibliothèque **et** depuis la page d'un jeu, sans entrer en conflit avec les touches existantes (`F`, `T`, `V`, `C`, `G`, `/`, `Échap`, `F11`…).
   - Afficher le rappel de la touche dans l'aide contextuelle (pied de page / glyphes) et dans le menu des vues, pour que l'accès soit découvrable ; côté manette, garder le chemin existant par les boutons.

2. **Menus et menu « Options » plus présentables**
   - Refondre la présentation de **tous les menus** de glauncher (menu des vues, Tri, Année, Partage, Options d'un jeu, sous-menu d'image, etc.) pour un rendu soigné et cohérent avec l'identité du launcher : panneau lisible, titres/lignes bien hiérarchisés, espacements réguliers, séparateurs entre groupes logiques, état sélectionné et état coché (`✓`) sans ambiguïté, glyphes/icônes cohérents et rappel des touches quand il y en a.
   - En particulier le menu **« Options ▸ »** d'un jeu : regrouper les entrées par thème (Visuels, Identification, Lancement, Copie…) avec des en-têtes de section non sélectionnables si utile, au lieu d'une liste plate qui melange visuels, date, description et options de lancement ; garder toutes les actions existantes.
   - Les animations d'ouverture/fermeture et la navigation clavier/manette restent fluides (pas de mise en page par image, coût maîtrisé comme documenté dans `IDEES.md`).

## Fini quand

- Un raccourci clavier ouvre les Réglages depuis la liste et depuis la page d'un jeu, et un raccourci ouvre le menu Options ; ils sont affichés dans l'aide à l'écran et testés au clavier.
- Tous les menus partagent le même langage visuel retravaillé, avec sectionnement et états clairs ; le menu Options du jeu est groupé par thèmes.
- La navigation manette et clavier de chaque menu reste complète (monter/descendre, valider, fermer) et `./check.sh` est vert.
- `src/glauncher/AGENTS.md` documente les raccourcis ajoutés et la nouvelle présentation.

## Ne pas

- Ne pas retirer d'action ni de ligne existante dans les menus pour simplifier (elles doivent toutes rester atteignables).
- Ne pas ajouter d'animation par image ni de mise en page recalculée à chaque frame dans les menus.
- Ne pas casser les raccourcis existants ni la navigation à la manette.
