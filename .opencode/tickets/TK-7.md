---
id: TK-7
title: "glauncher : vue Liste sans aperçu à droite et liste centrée (largeur maîtrisée)"
status: open
labels: []
parent: null
blocked_by: []
---

## Je veux

Retravailler la **vue Liste** de glauncher (hors jeu) pour que l'écran ne soit plus encombré ni étiré sur toute la largeur :

- **supprimer le panneau d'aperçu à droite** (bannière héros / pochette dans sa carte) : la liste occupe seule la zone de contenu, sans colonne vide ni carte fantôme à droite ;
- **centrer la liste** dans la fenêtre avec une **largeur maximale raisonnable** (la liste cesse de s'étirer jusqu'aux bords sur un grand écran), comme un bloc posé au centre ; les éléments internes (miniature, nom, titre, année, temps de jeu, étoile, filet d'accent, compteur, en-tête, pied de page) restent alignés proprement dans cette colonne ;
- adapter ce qui dépendait de la largeur : défilement/scroll, cadre d'accent qui part du haut réel de la liste, sélection et navigation haut/bas (le nombre de lignes visibles peut augmenter), tailles de la liste (trois crans via L2/R2 et `+`/`−`) restent fonctionnelles ;
- conserver le rendu des sections datées, la recherche et le comportement de repli (icône du paquet, cover) sans changement.

## Fini quand

- En vue Liste, aucun aperçu n'est affiché à droite et le bloc de liste est centré avec une largeur bornée sur grand écran comme sur petit écran (aucune bande vide gênante ni débordement).
- La navigation clavier/manette, le zoom de liste, le défilement et l'aide contextuelle fonctionnent comme avant.
- `./check.sh` est vert et `src/glauncher/AGENTS.md` est à jour (description de la vue Liste, largeur, absence d'aperçu).

## Ne pas

- Ne pas toucher à la **grille** ni à la **mosaïque** (seule la vue Liste est concernée).
- Ne pas supprimer la fonctionnalité d'aperçu héros ailleurs que dans la vue Liste (page d'un jeu, galerie, etc. restent telles quelles).
- Ne pas casser les trois crans de taille de liste ni les raccourcis existants.
