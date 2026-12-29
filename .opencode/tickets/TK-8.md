---
id: TK-8
title: "glauncher : saisir la recherche à la manette (clavier virtuel pilotable)"
status: open
labels: []
parent: null
blocked_by: []
---

## Je veux

Rendre la **recherche par nom** utilisable entièrement à la manette, sans clavier physique :

- depuis la liste, un geste manette ouvre le mode recherche (bouton ou entrée de menu des vues, à choisir et afficher dans les glyphes) ;
- un **clavier virtuel** pilotable à la manette (croix/stick pour se déplacer, A/Croix pour taper, B/Rond pour effacer/fermer, gâchettes ou boutons pour espace, majuscules/chiffres si utile, effacer tout et valider) permet de **saisir les lettres** du filtre ;
- le filtre se met à jour **en direct** pendant la saisie comme à la frappe clavier (`normalise` : minuscules, sans accents ni ligatures), avec le champ/bannière de recherche visible et la liste filtrée derrière ; Entrée/A ouvre le jeu sélectionné, Échap/B efface puis referme ;
- fonctionne en **session console** (pas de clavier physique) **et** au bureau, en réutilisant au maximum l'existant : `gpad-clavier` comme pour les prompts d'identification/date, ou un clavier intégré au launcher si c'est plus fluide — dans tous les cas la saisie revient au launcher et le clavier ne reste pas bloqué ;
- le comportement au clavier physique (`/`, frappe directe, Échap, Entrée) reste inchangé.

## Fini quand

- À la manette seule, on peut ouvrir la recherche, taper un nom complet, voir la liste se filtrer, corrigé avec retour arrière, valider et ouvrir un jeu, puis revenir à la liste.
- Le clavier virtuel est navigable à la manette sur un écran de salon (grandes touches, sélection visible, pas de dépendance à une souris) ; un banc headless/démo ou des tests couvrent la logique de saisie (touches → texte, bordures, effacement, validation).
- `./check.sh` est vert et `src/glauncher/AGENTS.md` décrit le parcours manette et le clavier (remplace la mention « Clavier uniquement »).

## Ne pas

- Ne pas supprimer le raccourci `/` ni la saisie clavier directe.
- Ne pas laisser `gpad-clavier` ouvert après validation/annulation ni voler la manette durablement au launcher.
- Ne pas ajouter de dépendance lourde ni de nouveau démon : réutiliser `gpad-clavier` (déjà livré par l'image) ou les widgets iced existants.
