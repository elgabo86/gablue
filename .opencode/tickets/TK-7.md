---
id: TK-7
title: "glauncher : vue Liste sans aperçu à droite et liste centrée (largeur maîtrisée)"
status: closed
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

## Rapport

Vue Liste seule : suppression du panneau d'aperçu de droite (`preview()` retiré, plus de `FillPortion(3)/FillPortion(2)`), la liste occupe toute la zone de contenu. Colonne centrée et bornée par `list_column_width` (plafond `LIST_MAX_WIDTH` = 1120 px, marges symétriques `PAGE_PADDING_X` en Liste ; toute la largeur utile sur petit écran, jamais de débordement). Le bandeau de partage, le champ de recherche, les lignes et le pied de page (tri, compteur, aide) sont dans cette même colonne ; grille et mosaïque inchangées (pleine largeur, `SCROLLBAR_GUTTER` à droite). Défilement, `list_top`, cadre/filet d'accent, navigation haut/bas, sections datées, recherche, repli icône/cover et trois crans de taille (38/56/78) inchangés. Test pur ajouté : `largeur_liste_centree_et_bornee`. `src/glauncher/AGENTS.md` mis à jour.

```
test music::tests::une_position_indisponible_ne_bloque_pas ... ok
test covers::tests::normalisation_allege_et_respecte_le_format ... ok

test result: ok. 185 passed; 0 failed; 9 ignored; 0 measured; 0 filtered out; finished in 0.83s

OK
```
