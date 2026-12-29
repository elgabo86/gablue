---
id: TK-9
title: "glauncher : description du jeu sur demande (bouton + panneau centré) au lieu de la carte latérale"
status: open
labels: []
parent: null
blocked_by: []
---

## Je veux

Dans la page d'un jeu de glauncher, retirer la carte « DESCRIPTION » collée à droite (qui écrase la cover et casse la symétrie de la page) et afficher la description **à la demande** dans un panneau centré :

- **page du jeu** : conserver bande héros, cover, titre, année/temps de jeu et pastilles `Jouer`, `☆ Favori`, `Options ▸`, `Galerie` ; ajouter une pastille **`Description`** (affichée seulement si la description française est disponible) ou `À propos ▸`, accessible au clavier (`D`) et à la manette (bouton choisi et affiché dans les glyphes), et intégrée à `page_actions()` pour que flèches/croix l'atteignent comme les autres ;
- **au clic** : voile sombre léger sur la page, puis une **carte centrée** de largeur bornée (~760–880 px ou ~70 % de l'écran) et hauteur max ~75 %, coins arrondis, style carte du launcher ; en-tête avec le nom du jeu et « Description » ; texte en colonne lisible (largeur ~65–75 caractères, 15–16 px, interligne 1.5) ;
- **animation de fondu** : apparition en fade (voile + carte ensemble, ~0,18 s comme les menus/prompts via le mécanisme existant `overlay_fade`/`FONDU_MENUS`, 60 Hz uniquement pendant la transition) et disparition en fondu inverse à la fermeture ; pendant le fondu, la carte monte très légèrement (quelques pixels) si c'est fluide et cohérent avec les autres overlays ; une fois ouvert, aucun recalcul par image ;
- **défilement** : au stick/flèches/page, scrollbar discrète ou masquée selon l'usage, et conserver le défilement lent automatique existant uniquement quand le texte dépasse la carte ; pause en haut, descente lente, pause en bas, retour ;
- **fermeture** : `B`/`Échap`, clic hors de la carte ou bouton `Fermer` ; le retour rend la page intacte (sélection et défilement conservés) ;
- au clavier physique, garder les aides cohérentes (pastilles de touche) ; sans description disponible, la pastille n'apparaît pas et rien ne change.

## Fini quand

- La page d'un jeu n'affiche plus de carte description à droite ; la cover et le bloc titre/pastilles sont centrés et symétriques comme sans description.
- La pastille `Description` ouvre le panneau centré avec un fondu d'apparition et une disparition en fondu, navigable/défilable clavier et manette, fermable proprement ; le texte long défile sans casser la mise en page.
- Un test ou banc headless couvre la logique d'ouverture/fermeture/défilement si extraite, et `./check.sh` est vert.
- `src/glauncher/AGENTS.md` décrit le bouton, le panneau centré, les touches et le défilement (remplace la description de la carte latérale).

## Ne pas

- Ne pas supprimer la récupération, le cache `descriptions.txt`, ni l'action `Rafraîchir la description` du menu Options.
- Ne pas afficher le panneau si aucune description n'existe (pas de carte vide).
- Ne pas ajouter d'animation par image ni recalculer la mise en page de la page pendant le défilement.
