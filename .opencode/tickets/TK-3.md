---
id: TK-3
title: "glauncher : refonte du sélecteur de fichiers/dossiers (joli, manette, accès rapides et disques comme Dolphin)"
status: closed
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

## Rapport

Refonte du sélecteur de fichiers/dossiers de glauncher : `src/chooser.rs` (logique pure testée) + interface `App::chooser_view` (grille à vignettes, fil d'Ariane cliquable, panneau d'accès rapides, aide clavier/manette). L'ancien navigateur textuel (`folders::lister`/`Dossier`) et le dialogue système (`dialog.rs`, kdialog/zenity) sont supprimés ; tous les choix de chemin passent par le sélecteur : ajout de dossier de jeux, dossiers enregistrements/captures, image perso (mode fichier filtré png/jpg/jpeg/webp, `F` ou Carré/X).

- **Accès rapides** : dossier personnel, XDG (Téléchargements/Documents/Images via `user-dirs.dirs` + repli), dossiers de jeux configurés, disques montés et volumes non montés.
- **Disques** : lecture de `/proc/self/mountinfo`, filtre par type de fs et source `/dev/…` (jamais par préfixe de chemin) : `/run/media/<user>/…`, `/media/…`, `/var/mnt/…`, `/var/data/…` et `/var/hdd*` inclus ; racine, pseudo-fs, `/boot`, `/usr`, `/etc`, `/sysroot`, conteneurs et bind-mounts système écartés, bind-mounts d'un même disque (`maj:min`+`racine`) dédoublonnés. Volumes non montés via `lsblk` (swap/LUKS/LVM/RAID exclus), état monté/non monté explicite.
- **Montage** : confirmation obligatoire (Croix/Entrée = monter, Rond/Échap = annuler), puis `udisksctl mount -b <dev> --no-user-interaction` en fil de fond, sans sudo/root ; rafraîchissement des accès et ouverture sur le point de montage en cas de succès, raison exacte affichée sinon.
- **Navigation** : grille dossiers puis fichiers du dossier courant seulement (budget 2000 entrées lues), filtre images, fil d'Ariane, remonter avec retour sur le dossier quitté, flèches/stick/croix, Entrée/Croix entrer/choisir, C ou Triangle/Y choisir, Tab ou L1/R1/Start changer de panneau, Échap/Rond remonter/fermer.
- **Banc / démo** : `GLAUNCHER_CHOOSER_DEMO=1` (mode dossier) et `=images` (mode fichier filtré sur ~/Images) ouvrent le sélecteur sans jeu ni disque réel ; vérifié sous gamescope headless (premier rendu en 129 ms, aucune erreur).
- **Tests réels ignorés** : `volumes_reels` sur le poste → 5 volumes montés (`/run/media/gab/t5`, `/var/hdd1-3`, `/var/ssdtemp`) et 2 non montés (`sdd1`, `sdd2`).
- `src/glauncher/AGENTS.md` mis à jour (nouvelle section Sélecteur, Réglages, image perso, banc, structure).

```
test updates::tests::etape_compte_en_n_moins_un ... ok
test updates::tests::lignes_ignorees ... ok
test updates::tests::pourcentage_borne ... ok
test watch::tests::un_dossier_qui_apparait_ou_change_d_inode_est_signale ... ok
test library::tests::parcours_recursif_et_index ... ok
test kwin::tests::game_pids_contient_le_processus_courant ... ok
test kwin::tests::game_pids_ne_prend_pas_toute_la_session ... ok
test kwin::tests::descendants_d_un_processus_reel ... ok
test sparkles::tests::les_particules_restent_dans_le_cadre ... ok
test copy::tests::copie_ecrit_le_fichier_et_supprime_le_part ... ok
test thumbs::tests::pas_d_agrandissement ... ok
test gallery::tests::copie_avec_logo_d_un_jpeg_nomme_png ... ok
test thumbs::tests::reduit_et_cache ... ok
test thumbs::tests::refaite_si_la_cover_change ... ok
test covers::tests::une_image_perso_remplit_le_format_du_type ... ok
test music::tests::une_position_indisponible_ne_bloque_pas ... ok
test covers::tests::normalisation_allege_et_respecte_le_format ... ok

test result: ok. 181 passed; 0 failed; 9 ignored; 0 measured; 0 filtered out; finished in 0.85s

OK
```
