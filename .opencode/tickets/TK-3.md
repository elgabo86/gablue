---
id: TK-3
title: "glauncher : refonte du sélecteur de fichiers/dossiers (joli, manette, accès rapides et disques comme Dolphin)"
status: open
labels: []
parent: null
blocked_by: []
---

## Je veux

Remplacer le navigateur de dossiers actuel de glauncher (`folders.rs`, liste textuelle avec « ▸ », « ✓ Choisir ce dossier ») par une vraie interface de sélection de fichiers et de dossiers, visuellement soignée et facilement pilotable à la manette comme au clavier :

- **grille de dossiers/fichiers** avec icônes, noms lisibles et sélection claire (même langage visuel que la bibliothèque de jeux : vignettes, accent, défilement fluide) ;
- **fil d'Ariane** (chemin cliquable/navigable) et bouton « remonter » évident ;
- **panneau d'accès rapides** à gauche, façon Dolphin : Dossier personnel, Téléchargements, Documents, Images, dossiers de jeux configurés, **disques internes et disques externes amovibles** : `/run/media/<utilisateur>/`, `/media/<utilisateur>/…`, volumes internes de données montés hors `/`, **y compris les disques montés sous `/var`** (ex. `/var/mnt/…`, `/var/data/…`) — filtrer par périphérique/type de montage, pas par préfixe de chemin : écarter pseudo-fs, racine `/` et bind-mounts système (`/usr`, `/etc`, `/boot`, `/boot/efi`, conteneurs), dédoublonner les bind-mounts d'un même disque ; volumes non montés proposés au montage si possible ;
- navigation complète **clavier + manette** (croix/flèches, A/Entrée pour entrer ou valider, B/Échap pour remonter ou annuler, gâchettes pour changer de panneau ou défiler) avec aides de touches à l'écran cohérentes avec le reste du launcher ;
- mode **choix de dossier** (bouton/action « Choisir ce dossier ») et mode **choix de fichier** (filtres par type quand c'est pertinent, ex. images pour le choix d'une cover), utilisés partout où glauncher demande un chemin : ajout de dossier de jeux, dossier d'enregistrements, dossier de captures d'écran, cover personnalisée…

## Fini quand

- Le nouveau sélecteur remplace l'ancien navigateur pour tous les choix de dossier et de fichier de glauncher ; aucun parcours ne dépend plus de la liste textuelle.
- Les disques externes branchés ainsi que les disques internes montés (y compris sous `/var`) apparaissent dans les accès rapides et sont navigables, avec état monté/non monté clair ; aucun disque réel n'est masqué par un filtre de préfixe.
- La logique (listage, tri, accès rapides, montage/lecture des points de montage, filtres) est couverte par des tests et `./check.sh` est vert.
- Un banc headless ou démo permet de voir et piloter le sélecteur sans jeu ni disque réel branché ; `src/glauncher/AGENTS.md` est à jour (écran, touches, sources des accès rapides).

## Ne pas

- Ne pas monter de disque sans confirmation ni utiliser `sudo`/root : s'appuyer sur UDisks2 ou les montages existants de l'utilisateur.
- Ne pas scanner récursivement tout le disque à l'ouverture : lister le dossier courant seulement, avec budget si un dossier est gigantesque.
- Ne pas exclure `/var` ni un autre préfixe par défaut : filtrer les montages système par type/périphérique, pas par chemin.
- Ne pas casser la navigation ni les raccourcis existants du launcher (retour, lancement, vue grille/liste).
