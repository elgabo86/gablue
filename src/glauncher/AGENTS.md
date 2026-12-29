# glauncher

Launcher de jeux pour Gablue : liste les paquets `.wgp` (Windows → `gwine`) et
`.lgp` (Linux → `lgplaunch`) des dossiers configurés, avec l'icône du jeu,
pilotable au clavier et à la manette, plein écran.

Le code vit **ici** (`gablue/src/glauncher/`) : c'est la référence, le dépôt
standalone d'origine n'est plus mis à jour. Binaire autonome, aucune dépendance
système au-delà de `unsquashfs` (icône dans un `.wgp`), `qdbus6`/`qdbus` (plein
écran KWin) et `gwine`/`lgplaunch` pour lancer les paquets.

## Installation dans l'image

- `Containerfile-gablue`, étape `glauncher-build` (toolchain jetée) :
  `COPY src/glauncher/{Cargo.toml,Cargo.lock,src,assets}` puis
  `files/scripts/build-glauncher` → `/out/glauncher`, récupéré par
  `COPY --from=glauncher-build /out/glauncher /usr/bin/glauncher`.
  **`assets/` est obligatoire** : les visuels sont embarqués par
  `include_bytes!`, sans le dossier la compilation échoue.
- `.desktop` : `files/system/all/usr/share/applications/glauncher.desktop`
  (catégorie `Game`, `StartupWMClass=glauncher`) ; icône :
  `files/system/all/usr/share/icons/hicolor/scalable/apps/glauncher.svg`
  (copie de `assets/glauncher.svg`).
- **Fenêtre** : `window::Settings` dans `main.rs` porte
  `platform_specific.application_id = "glauncher"` (app_id Wayland = nom du
  `.desktop` : sans lui KWin ne rattache pas la fenêtre et affiche l'icône
  générique Wayland, constaté 20/11) et `decorations: true` **en permanence**.
  Ne jamais conditionner les décorations au plein écran : sous Wayland
  (xdg-decoration) elles sont négociées **à la création** — winit demande du
  client-side quand `decorations` est faux, et `window::toggle_decorations` ne
  peut plus rien négocier ensuite → sortir du plein écran rendait une fenêtre
  sans barre de titre (20/11). En plein écran KWin n'en dessine pas, donc le
  drapeau fixe convient aux deux modes ; `Message::ToggleFullscreen` ne fait
  que changer de `window::Mode`.
- **Plein écran par défaut, partout** (27/12/2026) : `main.rs` ouvre la
  fenêtre avec `plein_ecran(options.fullscreen, config.fullscreen)` =
  `demande || config`, et `App::fullscreen` est initialisé sur la fenêtre
  RÉELLE (sinon le premier `F11` ne ferait rien). La clé `fullscreen` vaut
  `true` par défaut : le launcher s'ouvre donc plein écran au bureau Plasma
  comme en console, y compris lancé nu depuis `glauncher.desktop`. `--windowed`
  (met `config.fullscreen` à faux) et `F11` rendent la fenêtre ; `--fullscreen`
  est la demande explicite, ce que passe `toggle-glauncher` (l'entrée de
  l'overlay manette), qui prime sur une config passée en fenêtre. Avant le
  27/12/2026, le bureau ouvrait une fenêtre 1280×720 sans drapeau (constaté le
  29/11/2026 : plein écran enfermait l'utilisateur) ; la demande inverse a été
  faite par l'utilisateur le 27/12/2026.
- Réglages : le launcher lit `~/.config/glauncher/config.toml` et ne l'écrit
  **le launcher, lui, n'écrit QUE quatre clés** — `game_dirs`, `music`,
  `music_volume` et `sounds` —, chacune en préservant commentaires, ordre et
  clés inconnues (`save_game_dirs`, `save_music`, `save_sounds`), le même
  contrat que l'écrivain de Gablue Manager
  (`dialogs/glauncher.py`) : les deux sont interchangeables. Le reste
  (plein écran, SteamGridDB) appartient au manager. Vue, tri et taille des
  vignettes se règlent dans le launcher et vivent dans son cache
  (`state.txt`).
- Menu de l'overlay manette (`gablue-pad`) : entrée `GLAUNCHER`, au-dessus
  d'EmulationStation, via `scripts/toggle-glauncher`.
- Compilation locale : le `target-dir` vient de `~/.cargo/config.toml`
  (`~/.cache/opencode/cargo-target`), **doublé** par le `.cargo/config.toml` du
  dépôt (même valeur, versionnée : un poste où la config globale manque garde
  la sortie hors de `~/Syncthing`). **Jamais** de `target/` dans le dépôt
  (2,6 Go synchronisés constatés le 20/11 — garde-fou `.stignore` à la racine
  du dossier Syncthing). `test.sh` demande le chemin à `cargo metadata`.

## Commandes

```bash
cargo run -- --windowed --simulate 5 --dir demo-games   # test rapide (idem ./test.sh)
./run.sh                    # version du dépôt avec TA config réelle (~/.config/glauncher)
./test.sh                   # TES jeux, plein écran, lancement réel
./test.sh windowed          # TES jeux, en fenêtre
./test.sh pads              # manettes détectées + axes et bornes (diagnostic)
./test.sh simulate          # TES jeux, lancement simulé (fondu + écran noir)
./test.sh list              # liste numérotée (pour play)
./test.sh play 12           # lance vraiment le jeu n° 12 (« play <nom> » accepte un motif)
./test.sh index cold        # chrono du scan à froid puis à chaud
cargo test                  # tests unitaires (slug, extensions, troncature)
cargo build --release
glauncher --art "$HOME/Windows/Games/Jeu.wgp"   # logo + icône d'un paquet (overlay manette)
glauncher --descriptions    # descriptions FR manquantes de toute la bibliothèque
glauncher --shrink          # allège le cache existant (une passe après coup)
GLAUNCHER_NOTIFY_DEMO=info,succes,erreur GLAUNCHER_NOTIFY_DEMO_DUREE=30 \
  glauncher --windowed      # banc : notifications rapides des types demandés
```

`--simulate` remplace la commande de lancement par un `sleep N` : on teste
l'écran noir, le retour au launcher et le code de sortie sans `gwine`.
`demo-games/` contient des paquets **factices** (fichiers texte renommés) et
leurs icônes, pour l'interface.

## Structure

- `src/main.rs` — arguments, `window::Settings`, démarrage iced
- `src/config.rs` — config TOML, recherche du fichier, options CLI
- `src/library.rs` — parcours parallèle des dossiers, icône/cover, `slugify`
- `src/index.rs` — index SQLite des paquets et des dossiers (mtime)
- `src/covers.rs` — worker SteamGridDB (API publique ou clé v2), identification
  des jeux (`identities.txt`), années (`years.txt`)
- `src/descriptions.rs` — descriptions françaises : Steam `l=french`
  (`detailed_description` coupée après « À propos du jeu », repli
  `short_description`) puis Wikipédia FR, filtres langue/motifs promotionnels,
  année Steam reprise dans `years.txt`, fichier partagé
  `assets/descriptions.txt` (clé du jeu, comme `years.txt`)
- `src/chooser.rs` — sélecteur de fichiers/dossiers : listage borné du dossier
  courant (`BUDGET_ENTREES`), tri dossiers puis fichiers, filtre images, accès
  rapides (XDG, jeux, disques montés d'après `/proc/self/mountinfo` filtré par
  type/source, volumes non montés via `lsblk`), montage UDisks2 par
  `udisksctl mount` (sans sudo, après confirmation), géométrie de la grille ;
  logique pure testée + test réel ignoré `volumes_reels`
- `src/thumbs.rs` — miniatures 320 px de la grille (deux voies : `now`
  puis `sweep`), invalidation par `.settings` et mtime
- `src/updates.rs` — mise à jour de l'image : commande en tâche de fond, lue
  sur le protocole `::gablue:` (le même que les dialogues de Gablue Manager)
- `src/disks.rs` — disques externes : points de montage lus dans
  `/proc/self/mountinfo`, découverte **bornée** des dossiers porteurs de
  paquets, mémoire des racines trouvées (`<cache>/disks.txt`) et guetteur des
  branchements
- `src/share.rs` — partages `gablue-share` d'autres postes : découverte
  (mDNS `_gablueshare._tcp` + sonde `tailscale status`), catalogue lu par SSH
  dans `~/.config/gablue/share.json` du poste, montage `sshfs` en lecture seule
  sous `$XDG_RUNTIME_DIR/glauncher/partages/<poste>-<id>`, démontage
- `src/watch.rs` — surveillance inotify : rafale → chemins touchés ; sa
  `Veille` accepte une **nouvelle liste de dossiers à chaud**
- `src/folders.rs` — chemins des dossiers de jeux : affichage en `~/…`,
  résolution, ajout sans doublon (comparaison sur le chemin résolu) et retrait
  qui ne touche **jamais** au disque
- `src/recorder.rs` — dossiers de sortie dans `~/.config/gablue/recorder.conf`
  (clés `dossier` et `dossier_screenshot`) : lecture, écriture conservatrice,
  « remettre par défaut » = retirer la clé (aucun chemin en dur)
- `src/gallery.rs` — galerie : scan des captures et vidéos, vignettes 320 px
  (JPEG) sur un fil de fond, cache `<cache>/gallery/`, date locale
  (`localtime_r`), durée des vidéos lue dans l'en-tête `ffmpeg` (cache
  `<hash>.dur`), sections datées, minuteur de lecture
- `src/play.rs` — lecture d'un enregistrement : `mpv` plein écran piloté par
  socket IPC (pause, ±5 s, sortie), barre de progression en `osd-overlay` ASS
  (fil dédié), `PR_SET_PDEATHSIG` contre les films orphelins
- `src/gamepad.rs` — manettes via `evdev`, boutons normalisés (`BTN_SOUTH`…),
  liaison (`Liaison` : USB/Bluetooth/Inconnue lue dans `sysfs`, adresse `uniq`
  quand elle existe) et famille
- `src/pads.rs` — adaptateur mince au-dessus du crate partagé
  `gablue-pads` (`src/gablue-pads`) : manettes Bluetooth via `bluetoothctl`
  (sans démon) — inventaire, scan borné, appairage + confiance automatique,
  connexion, déconnexion (l'adaptateur réexporte aussi `oublier` du crate) ;
  parsing/filtre/actions et tests vivent
  dans `gablue-pads`, partagés avec `gpad` (même code BlueZ, `PR_SET_PDEATHSIG`
  sur chaque commande) ; `pads.rs` ne garde que `duree_scan()` et
  `scanner_async` local (`GLAUNCHER_BT_SCAN_SECS`)
- `src/network.rs` — reseau filaire et Wi-Fi via `nmcli`/NetworkManager :
  lecture des interfaces et adresses IPv4, scan Wi-Fi à la demande, profils
  connus, connexion/déconnexion ; parsing `nmcli -t` testé (échappement SSID,
  dédoublonnage, signal, sécurité), erreurs nmcli nettoyées
- `src/launch.rs` — construit la commande, refuse une seconde partie en console,
  lance le jeu, attend sa fin
- `src/playtime.rs` — temps de jeu cumulé, dans les dossiers de sauvegardes
  (`lgp-saves/glauncher/`, `LocalSavesWGP/glauncher/`), migration de l'ancien
  fichier du cache
- `src/music.rs` — musique de fond : `mpv` en tâche de fond, fondu par IPC
- `src/sfx.rs` — bruitages de navigation embarqués (`assets/sounds/*.wav`) :
  `pw-play` par canal unique dans un fil dédié, PID partagés avec la musique
- `src/sons.rs` — autres flux audio du poste (`pactl`), pour taire la musique
  quand quelqu'un d'autre joue du son (exclut les PID de `mpv` **et** des
  bruitages `pw-play` du lanceur)
- `src/sparkles.rs` — poussière d'étoiles du fond (`canvas`, minuteur 20 Hz)
- `src/pose.rs` — `Pose` : échelle + décalage d'un élément au rendu (plongée de
  la page, retour des vignettes, respiration de la sélection), sans surcouche
  ni mise en page
- `src/marquee.rs` — `Marquee` : titre recadré qui défile quand il ne tient pas
  (largeur naturelle, pause/aller/pause/retour)
- `src/spinner.rs` — roue de chargement du coin haut droit, dessinée au `canvas`,
  visible seulement pendant les téléchargements (`covers::busy`)
- `src/cursor.rs` — `Idle` : cache le pointeur quand il n'a pas bougé (enveloppe
  d'interaction au-dessus de toute la vue) + relève qui donne l'heure au repos
- `src/app.rs` — état, messages, bus interne, vue iced (grille + écran noir)
- `src/mode.rs` — mode de session : console (session nue) ou bureau, déduit de
  `XDG_SESSION_DESKTOP`/`XDG_CURRENT_DESKTOP` (`GLAUNCHER_MODE` pour le banc)
- `src/state.rs` — type de vue, tri **et portée** (tous / dossiers choisis /
  disques scannés) retenus (`<cache>/state.txt`)
- `src/filtre.rs` — filtres d'état `CoverFilter` / `IdentFilter`, critères
  combinés et prédicat pur `matches` (recherche, année, portée, favoris,
  couverture, identification), `selection_apres_filtre`, `normalise` —
  aucune requête SteamGridDB : lit les tables déjà chargées
- `src/copy.rs` — copie d'un paquet vers un autre dossier, en tâche de fond :
  destination (téléchargements XDG ou dossier de jeux), place libre
  (`statvfs`), règle de date, écriture `.part` + renommage, progression par
  morceaux de 8 Mio
- `src/status.rs` — indicateurs du coin haut gauche : manettes connectées
  (icône par famille, dessinée au canvas) et état du réseau lu dans
  `/sys/class/net`
- `src/notify.rs` — notifications rapides (toasts) non bloquantes : file
  plafonnée à 3, anti-répétition, durées/expiration, fondu 20 Hz seulement
  pendant l'entrée/sortie, placement en bas à gauche évitant la sélection
- `assets/glyphs/{xbox,playstation}/*.png` — glyphes Xelu (CC0), embarqués
  avec `include_bytes!`
- `assets/glauncher.svg` + `.png` (512) — icône de l'application, à la charte
  Gablue (tuile dégradée `#4a86d8` → `#24549a`, coins arrondis, marque blanche) :
  un **G** et une épée à 45° détachée par un liseré du fond. Le SVG est la source,
  le PNG sert aux `.desktop` et aux barres des tâches.
- `assets/star.svg` + `star.png` (128) — étoile des favoris, embarquée.
- `assets/sparkle.png` (128) — étoile de la poussière du fond : halo, cœur et
  quatre branches, blanc, uniquement de l'alpha (la teinte vient de l'opacité).
  Générée une fois (gaussiennes + branches, cf. l'historique du 20/11) ; la
  refaire n'a d'intérêt que pour changer la forme du scintillement.

## Page Réglages (hors jeu)

Le launcher porte ses propres réglages, **hors partie** (les réglages qu'on
veut pendant une partie vivent dans `gpad`). Aujourd'hui : les **dossiers de
jeux**, les **dossiers de sortie** (enregistrements, captures d'écran),
l'**écran du jeu**, l'accès aux **manettes** et l'**entretien** (scan des disques
externes, oubli des jeux disparus). Sept sections titrées (Dossiers de jeux /
Sortie / Son / Réseau / Manettes / Affichage / Entretien), les en-têtes n'étant pas
sélectionnables ; le compteur « position / total » et l'aide contextuelle
suivent la ligne. Ouverture : `F2` au clavier depuis la bibliothèque **et**
depuis la page d'un jeu, ou le menu des vues (triangle) → « Réglages… »
(raccourci `F2` rappelé sur la ligne) — aucun bouton manette n'était libre.
Le pied de page et l'aide de la page d'un jeu affichent aussi `F2 réglages`
et `O options`.

- **Liste** : « Ajouter un dossier… » puis les dossiers de `config.game_dirs`.
  `Croix`/Entrée choisit, `Carré` **arme** le retrait, `Rond`/Échap ferme.
- **Retrait confirmé** : le premier appui sur Carré affiche « retirer ? » et la
  ligne passe en rouge ; `Croix` retire, `Rond` désarme. Formulation à l'écran
  explicite : le dossier **et son contenu ne sont pas touchés**, seule la liste
  change. Changer de ligne désarme aussi (on ne confirme que ce qu'on voit).
- **Sélecteur de fichiers/dossiers** : tous les choix de chemin passent par le
  sélecteur maison pilotable à la manette (`src/chooser.rs`, voir *Sélecteur de
  fichiers et de dossiers*) — ajout d'un dossier de jeux, dossiers
  d'enregistrements et de captures, image perso.
- **Écriture** : `config::save_game_dirs` ne réécrit **que la clé
  `game_dirs`** — commentaires, ordre et clés inconnues du fichier sont
  conservés, comme l'écrivain de Gablue Manager : deux écrivains sur le fichier
  d'un compte doivent être interchangeables. Écriture atomique (temporaire +
  renommage), le manager lit le même fichier.
- **Effet immédiat** : `config.game_dirs` mis à jour, `Veille::definir` pour la
  surveillance (ajout et retrait à chaud), puis rescan complet — un dossier
  retiré doit faire disparaître ses jeux.
- **Dossiers de sortie** : deux lignes après les dossiers de jeux — *Dossier
  des enregistrements* (`dossier` de `~/.config/gablue/recorder.conf`, partagé
  avec `gpad-rec`, `grec` et Gablue Manager) et *Dossier des captures d'écran*
  (`dossier_screenshot`). `Croix` ouvre le **même sélecteur** de dossiers à
  partir du dossier courant (ou du défaut) ; `Carré` **retire la clé** : le dossier
  redevient le défaut du démon et de `screenshot.sh`, sans écrire un chemin en
  dur (le défaut peut changer avec l'image). L'écriture ne touche qu'à sa clé,
  commentaires et clés inconnues préservés (`src/recorder.rs`, même contrat que
  `save_game_dirs`). Un `~` littéral n'est jamais écrit : les chemins viennent
  du sélecteur, donc absolus.
- **Audio** (25/11/2026) : deux lignes ouvrent le bloc « Son » — *Sortie
  audio* et *Entrée audio* — réglées au **gauche/droite**, appliquées tout de
  suite par `pactl set-default-sink|source` (`src/audio.rs`). C'est le
  remplacement de l'applet audio de Plasma, absent en session console : le
  casque, la TV et le micro se changent sans quitter la session. La liste est
  relue à chaque ouverture des Réglages (`pactl list sinks|sources`, monitors
  écartés côté entrée) et la description de l'appareil est affichée ; le choix
  **survit** aux sessions, WirePlumber retenant le défaut par utilisateur —
  aucun fichier du launcher n'est écrit pour ça.
- **Son** : entre la sortie et l'affichage, *Musique de fond*, *Bruitages* et
  *Volume de la musique*. *Musique de fond* —
  `Croix` coupe ou relance, appliqué **tout de suite** (couper envoie `Stop` au
  fil de lecture, qui garde sa position : relancer reprend la piste où elle
  était) puis écrit `music = true|false`. *Bruitages* —
  `Croix` coupe ou réactive les bruitages de navigation, appliqué **tout de
  suite** (`Sfx::activer`, couper arrête aussi un son en cours) puis écrit
  `sounds = true|false` (`save_sounds`, même contrat que `save_music`), actif
  par défaut. *Volume de la musique* — au
  **gauche/droite**, par pas de 5 % (0 à 100), appliqué à chaud par
  `music::Music::volume` (la rampe de fondu suit, `mpv` ne redémarre pas) et
  écrit dans `music_volume`. Le retour de partie ne relance la musique que si
  `music` est vrai et le volume non nul : une musique coupée dans les Réglages
  ne revient pas après un jeu.
- **Écran du jeu** : dernière ligne de la page, réglée au **gauche/droite** —
  `Comme Plasma` (défaut : KWin applique la disposition enregistrée, étendue ou
  clonée), `Cloner` (réplique de l'écran principal), `Principal seul` (les
  autres sorties éteintes). La préférence n'est pas appliquée tout de suite :
  elle vit dans `~/.config/gablue/gaming.conf` et `gablue-gaming-launcher`
  l'applique au démarrage de la session console (`kscreen-doctor`, une seule
  invocation atomique). Le launcher ne parle jamais à KWin directement pour ça :
  il appelle `gablue-display` (`status`/`set`), seule vérité du format et de la
  validation (`GLAUNCHER_DISPLAY_HELPER` pour le banc).
- **Image perso disponible partout** : le sélecteur maison (`src/chooser.rs`)
  remplace `kdialog`/`zenity` et se pilote aussi à la manette, y compris en
  session console. Le menu d'images propose « Choisir un fichier… » (`F` ou
  Carré/X) ; `Message::PickerFile` ouvre le sélecteur en mode fichier filtré
  sur les images (png, jpg, jpeg, webp).
- **Session console : clavier virtuel automatique.** Les prompts de saisie
  (identification SteamGridDB, date de sortie) n'ont pas de clavier physique :
  `IdentifyOpen`/`DateOpen` lancent `gpad-clavier`, qui ouvre le clavier de
  l'overlay **résident** (frappe uinput dans le champ qui a le focus).
  Surcharge : `GLAUNCHER_KBD_CMD` (banc). Au bureau, rien n'est lancé. La
  **recherche par nom** a en revanche son propre clavier virtuel intégré au
  launcher (voir *Recherche par nom*), utilisable à la manette en console
  comme au bureau, sans processus externe à fermer.
- **Banc** : `GLAUNCHER_SETTINGS_DEMO=1` ouvre la page, `=browser` ouvre en
  plus le sélecteur de dossiers sur `$HOME`, `=son` pose le curseur sur la ligne de la
  musique (vérifié au banc : `Croix` → `music = false` écrit, commentaires
  conservés ; volume → `music_volume = 65`) ; la fenêtre glissante (`fenetre()`) remplace
  une zone défilante à état, donc rien à reconstruire d'un rendu à l'autre.
  `GLAUNCHER_RECORDER_CONF` redirige `recorder.conf` vers un bac à sable.

## Sélecteur de fichiers et de dossiers

Remplace l'ancien navigateur textuel (`folders::lister`) et le dialogue système
des images (`dialog.rs` supprimé). Ouvert par-dessus Réglages ou le menu
d'images (même couche `menus`, il capte tout clavier/manette jusque-là).
`ButChoix` porte le mode : dossier de jeux, dossier des enregistrements,
dossier des captures d'écran, ou image perso (mode fichier filtré).

- **Grille** : dossiers puis fichiers du dossier **courant seulement** (aucun
  parcours récursif), entrées cachées écartées, budget `BUDGET_ENTREES` (2000
  entrées lues au plus). Icônes dessinées (dossier jaune, tuile `IMG`, tuile
  `DOC`), nom tronqué, sélection en cadre d'accent + surface (langage visuel de
  la bibliothèque), défilement glissant sur la sélection (`snap_to`,
  `CHOOSER_SCROLL`).
- **Fil d'Ariane** cliquable (depuis `~` quand on est dessous, 4 derniers
  niveaux sinon, le courant en accent) + bouton « ↰ Remonter ». `Rond`/Échap/
  Retour arrière remonte d'un niveau et **referme à la racine** (jamais de
  cul-de-sac) ; en remontant, la sélection se pose sur le dossier quitté
  (`chooser::index_retour`).
- **Accès rapides** (panneau gauche) : Dossier personnel, Téléchargements,
  Documents, Images (lus dans `~/.config/user-dirs.dirs`, repli
  `~/Téléchargements`/`~/Downloads`, `~/Documents`, `~/Images`/`~/Pictures`),
  dossiers de jeux configurés, **disques montés** internes et amovibles, puis
  **volumes non montés**. Les disques montés viennent de
  `/proc/self/mountinfo`, filtrés par **type de système de fichiers et source
  `/dev/…`**, jamais par préfixe de point de montage : `/run/media/<utilisateur>/…`,
  `/media/<utilisateur>/…`, `/var/mnt/…`, `/var/data/…`, `/var/hdd1`… sont des
  volumes ; racine `/`, pseudo-fs (`proc`, `sysfs`, `tmpfs`, `overlay`,
  `composefs`, `fuse.*`…), `/boot`, `/usr`, `/etc`, `/sysroot`, conteneurs et
  bind-mounts d'un même disque (même `maj:min` + même racine) sont écartés.
  Les volumes non montés viennent de `lsblk -b -P -o …` (types `part`/`disk`,
  `FSTYPE` exploitable : vfat, ext4, btrfs, ntfs… ; swap, LUKS, LVM, RAID
  exclus). Un volume non monté affiche clairement son état ; le monter demande
  **confirmation** (Croix = monter, Rond/Échap = annuler) puis passe par
  `udisksctl mount -b <dev> --no-user-interaction` dans un fil de fond —
  **jamais de sudo/root**. En cas de succès, les accès sont relus et le
  sélecteur s'ouvre sur le point de montage ; un échec affiche la raison
  exacte.
- **Touches** : flèches/stick/croix déplacent (gauche depuis la première
  colonne passe au panneau d'accès rapides, droite revient à la grille),
  `Entrée`/Croix entre dans un dossier ou choisit un fichier, `C` ou
  Triangle/Y (`North`) choisit le dossier courant en mode dossier (ou le
  fichier sélectionné en mode fichier), `Tab` ou L1/R1/Start changent de
  panneau, `Échap`/Rond remontent ou annulent. En mode fichier, le bouton de
  validation devient « ✓ Choisir cette image » quand un fichier image est
  sélectionné (« Ouvrir le dossier » sur un dossier). Clic souris : sélectionne
  puis active au second clic. Aides en glyphes de manette ou `key_hint` clavier
  selon le dernier périphérique utilisé.
- **Usage** : mode dossier pour Réglages ▸ Ajouter un dossier…, dossiers
  d'enregistrements/captures (écrits dans `recorder.conf`), mode fichier filtré
  images pour « Choisir un fichier… » du menu d'images (cover perso, logo,
  icône), qui ouvre le sélecteur sur `~/Images` (ou `~`) et laisse le menu
  d'images dessous si on annule.
- **Preuve headless** : tests unitaires de `src/chooser.rs` (tri dossiers puis
  fichiers, filtre images, montages `/var` inclus + bind-mount dédoublonné,
  `lsblk` avec LUKS/swap écartés, accès rapides sans doublon, parsing
  `udisksctl`, déplacements grille) ; test réel ignoré `volumes_reels`
  (`cargo test -- --ignored volumes_reels`), vérifié sur le poste : 5 volumes
  montés (`/run/media/gab/t5`, `/var/hdd1-3`, `/var/ssdtemp`) et 2 non montés.
  Crochet de banc : `GLAUNCHER_CHOOSER_DEMO=1` ouvre le sélecteur en mode
  dossier au démarrage (sans jeu ni disque réel requis), `=images` en mode
  fichier filtré sur `~/Images` (ou `~`).

## Écran Manettes

Écran dédié dans le launcher, pilotable au clavier **et** à la manette, pour
gérer les manettes sans quitter le launcher. Ouverture : ligne
**« Manettes… »** des Réglages (`F2` puis Entrée/Croix) ou **clic sur une icône
de manette** dans le coin bas droit (`etat_view`). Fermeture : Rond/Échap/
retour (retour aux Réglages si on venait de là, sinon à la bibliothèque).

- **Contenu** : ligne 0 **« Scanner les manettes Bluetooth »**, puis les
  **manettes connectées** lues en direct dans `evdev` (famille Xbox /
  PlayStation / autre, liaison **USB** ou **Bluetooth** d'après le chemin
  `sysfs` — `uhid` = Bluetooth —, batterie quand BlueZ la publie), puis les
  **appareils Bluetooth** connus de BlueZ (appairés, connectés ou repérés au
  scan) avec nom, adresse MAC, famille, batterie et état (« connectée »,
  « appairée », « non appairée »). Une manette Bluetooth connectée n'apparaît
  qu'une fois (elle est dans « Connectées », pas en double dans la liste
  Bluetooth).
- **Commandes** : haut/bas (ou stick) choisit la ligne, **Croix/Entrée** agit,
  **Rond/Échap** ferme ; le clic sélectionne puis, sur la ligne déjà
  sélectionnée, agit comme Croix.
  - Sur « Scanner » : lance `bluetoothctl --timeout 10 scan on` dans un fil de
    fond ; les manettes repérées apparaissent au fil de l'eau, puis
    l'inventaire complet est relu à la fin. Durée réglable au banc par
    `GLAUNCHER_BT_SCAN_SECS` (1 à 60).
  - Sur une manette **non appairée** : **Synchroniser** en un geste =
    `bluetoothctl --agent NoInputNoOutput --timeout 25 pair MAC`, puis
    `trust MAC` (confiance **automatique**), puis `connect MAC` ; le message
    dit « appairée et connectée », ou la raison exacte de l'échec.
  - Sur une manette **appairée** : **Connecter** (re-pose `trust` au passage
    pour les manettes appairées hors du launcher, puis `connect`).
  - Sur une manette **connectée** : **Déconnecter** (`bluetoothctl disconnect
    MAC`). Une manette **filaire** (USB) est affichée mais n'a pas d'action de
    service : débrancher le câble. Le launcher ne touche jamais aux nœuds
    evdev des manettes : **aucun grab**, aucune coupure, le joueur reste libre
    de s'en servir.
- **Confiance automatique** : toute manette appairée rencontrée à
  l'inventaire est `trust`ée sans geste séparé (`pads::lire_inventaire`), et
  chaque appairage/connexion repose `trust` avant `connect`. C'est ce qui
  autorise la reconnexion directe et le réveil par la manette.
- **Limites assumées** : repose sur `bluetoothctl`/BlueZ (présent dans
  l'image Gablue ; surcharge `BLUETOOTHCTL` pour le banc, comme `gpad`) ;
  aucun démon ni service n'est ajouté ; le filtre des appareils garde les
  manettes reconnues par BlueZ (`Icon: input-gaming`, vendor HID Sony/Microsoft/
  Nintendo/8BitDo/0f0d) ou par un nom sans équivoque (`controller`,
  `dualsense`, `dualshock`, `xbox`, `8bitdo`, `joy-con`, `manette`, `stadia`,
  `switch pro`…) — un téléphone ou une enceinte Bluetooth n'encombre pas la
  liste ; l'agent `NoInputNoOutput` couvre l'appairage Just Works des manettes
  (pas de code PIN interactif) ; la batterie n'apparaît que si BlueZ la
  publie (souvent manquante quand la manette est éteinte).
- **Logique partagée** : toute la logique BlueZ (parsing `devices`/`info`/
  `scan`, filtre strict, familles, inventaire, actions et annulation) vit dans
  le crate `src/gablue-pads`, le même que `gpad` (`btscan.rs` + page `MANETTES`
  de l'overlay). Ne pas la recopier ici.
- **Preuve headless** : tests unitaires du crate `src/gablue-pads` (sorties
  réelles capturées du poste : `devices`, `info` DualSense/DualShock 4, lignes
  `[NEW]`/`[CHG]` de scan, batterie ; filtre téléphone/casque/souris/clavier ;
  actions et verdict des commandes `Failed…` = échec même si `bluetoothctl`
  sort en 0) plus `pads::tests` de l'adaptateur ; `cargo test` couvre
  l'ensemble. Crochet de banc : `GLAUNCHER_PADS_DEMO=1` ouvre l'écran au
  démarrage (inventaire BlueZ réel, sans scan).

## Écran Réseau

Écran dédié dans le launcher, pilotable au clavier **et** à la manette, pour
gérer le filaire et le Wi-Fi sans quitter le launcher. Ouverture : ligne
**« Réseau… »** des Réglages (`F2` puis Entrée/Croix) ou **clic sur l'icône
réseau** du coin bas droit (`etat_view`, toujours présente même hors ligne).
Fermeture : Rond/Échap/retour (retour aux Réglages si on venait de là, sinon à
la bibliothèque). L'indicateur réseau `src/status.rs` n'est pas modifié : il
continue de lire `/sys/class/net` toutes les 3 s.

- **Contenu** : ligne 0 **« Scanner les réseaux Wi-Fi »**, puis les
  **interfaces filaires** (nom, état connecté/déconnecté, adresse IPv4 avec
  préfixe, action Connecter/Déconnecter) et les **réseaux Wi-Fi** disponibles
  (SSID, signal en %, ouvert ou sécurisé avec sa chaîne de sécurité, déjà
  connu ou nouveau, connecté/connu/disponible, action Déconnecter / Connecter
  / Connecter (mot de passe)). Un résumé en tête donne l'état du filaire et du
  Wi-Fi actif (nom du SSID connecté, ou « aucune interface Wi-Fi »). Une
  manette Bluetooth ou une interface virtuelle (`tailscale0`, `docker0`, `lo`)
  n'apparaît pas : seuls `ethernet` et `wifi` sont gardés.
- **Commandes** : haut/bas (ou stick) choisit la ligne, **Croix/Entrée** agit,
  **Rond/Échap** ferme, **R** au clavier (ou Carré/Triangle à la manette)
  relance un scan Wi-Fi ; le clic sélectionne puis agit sur la ligne déjà
  sélectionnée.
  - **Scanner** : `nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY device wifi list
    --rescan yes`, une **passe unique** à l'ouverture de l'écran ou sur
    demande. Jamais de scan en boucle (coût radio) ; si NetworkManager refuse
    un rescan trop rapproché, on retombe sur `--rescan no` et l'avertissement
    est affiché. Les lectures après une action utilisent `--rescan no`.
  - **Filaire** : `nmcli device connect <iface>` (Connecter) ou `nmcli device
    disconnect <iface>` (Déconnecter). « Filaire · eno1 » est sélectionnable
    quand un câble est branché, même déconnecté.
  - **Wi-Fi déjà connu** : `nmcli connection up id <SSID>` (NetworkManager
    réutilise le secret de son profil, aucun mot de passe redemandé).
  - **Wi-Fi inconnu sécurisé** : un panneau centré demande le mot de passe
    (`text_input` masqué, focus automatique ; en **session console**,
    `gpad-clavier` est lancé comme pour les prompts d'identification/date).
    Entrée/Croix valide, Échap/Rond annule. Puis `nmcli device wifi connect
    <SSID> password <mot> ifname <iface>` ; la commande tourne dans un fil de
    fond, l'état de la ligne dit « connexion… », puis le pied du panneau
    « connecté à <SSID> » ou la raison exacte de l'échec (nettoyée de son
    préfixe `Error:`).
  - **Wi-Fi ouvert inconnu** : `nmcli device wifi connect <SSID> ifname
    <iface>` sans mot de passe.
  - **Déconnecter** un Wi-Fi connecté : `nmcli device disconnect <iface>`.
- **Mots de passe Wi-Fi** : jamais écrits dans `config.toml`, le cache ou
  `assets/` par le launcher. La saisie ne vit que dans `InviteWifi.saisie` le
  temps du prompt, puis part directement dans l'argument de `nmcli` ;
  NetworkManager range le secret dans son propre profil (polkit existant pour
  un utilisateur de session, aucun root demandé). Le champ est masqué
  (`secure(true)`) et n'est jamais journalisé ni recopié dans un message
  d'erreur.
- **Erreurs et états** : les commandes `nmcli` tournent dans un fil
  (`network::lancer_reseau_async`), l'interface ne bloque jamais ; une seule
  action à la fois (`occupe`), la ligne porte l'étape, le panneau garde le
  dernier retour (accent pour un succès, rouge pour une erreur). Une fin
  d'action relit l'état complet sans rescan radio.
- **Limites assumées** : repose sur `nmcli`/NetworkManager présent dans
  l'image Gablue ; pas de gestion des réseaux d'entreprise 802.1X ni des
  hotspots/captifs ; un profil Wi-Fi dont le nom diffère du SSID n'est pas
  reconnu comme « connu » ; la liste Wi-Fi est celle que NetworkManager a en
  cache hors rescan.
- **Preuve headless** : tests unitaires de `src/network.rs` sur les sorties
  réelles de nmcli du poste (`device show`, `wifi list`, `connection show`),
  l'échappement des SSID (`Mon\:Reseau`), le dédoublonnage par signal, le tri
  connecté d'abord puis signal décroissant, les états et actions
  (`ActionFilaire`, `ActionWifi`), et le nettoyage des erreurs `Error:` ;
  `cargo test` couvre l'ensemble, plus `instantane_reseau_reel` ignoré par
  défaut (`cargo test -- --ignored`, sans rescan radio) vérifié sur le poste.
  Crochet de banc : `GLAUNCHER_NETWORK_DEMO=1` ouvre l'écran au démarrage.

## Galerie (captures, enregistrements, replays)

Section **séparée** (menus des vues → « Galerie… », triangle/T), plein écran
en session console. Deux dossiers lus dans `recorder.conf` : `screenshot_*.png`
(captures) et `Video_*.mp4` / `Replay_*.mp4` (enregistrements, replays), triés
du plus récent au plus ancien. Un seul flux (captures **et** vidéos mêlées,
le filtre est une option), chaque tuile affiche **deux lignes posées sur le
visuel** (26/11) : le nom du jeu quand la capture le connaît (métadonnée) puis
la date **locale au propre** (« 26 nov. · 23:31 » — sans l'année quand c'est
l'année courante, `Item::date_courte`), ou la date puis le poids pour un
fichier sans nom de jeu. La légende n'est plus SOUS l'image mais dans un
**dégradé** collé au bas du visuel (transparent → noir 0.88), ce qui rend une
rangée de hauteur à la grille et fait lire la galerie comme une planche de
captures. **Jamais le nom du fichier** (`Video_20261120_101500.mp4` ne dit rien
à personne). Le genre n'est plus une ligne de texte : **triangle de lecture
centré** sur une vidéo (pastille ronde sombre, `PlayBadge`) et **pastille de
durée** en bas à droite (`0:20`, `1:02:03`) pour un enregistrement, **mini-icône**
en bas à droite pour une capture (`genre_icon`, cadre photo) — les deux natures
vivent dans la même grille et se distinguent d'un coup d'œil. Le fond
garde la **poussière d'étoiles** du launcher (`sparkles`), posée au-dessus de
la grille, sur la teinte `BG` de la liste (pas du noir pur : deux écrans du
même launcher).

- **Vue par jeu** : le bouton **`Galerie`** de la page d'un jeu (touche `G`)
  n'ouvre que **ses** captures et vidéos (`Galerie.jeu`, `GalleryOpen(Some(nom))` ;
  `None` pour la galerie complète des menus de vues). Le filtre est appliqué
  **dès l'ouverture** (`gallery_apply_filter`), donc les captures des autres
  jeux ne s'affichent pas même une image ; en-tête « Galerie <jeu> », légende
  et compteurs recalculés sur ce périmètre, et le Triangle continue de filtrer
  captures/vidéos **du jeu**. La clé de rapprochement est le **nom affiché du
  jeu = la tige du `.wgp`/`.lgp`** (`row.name`) : c'est la même chaîne que
  `nom=` de `running.txt`, donc que l'étiquette gravée dans la capture
  (`Title` de l'image, `title` du mp4, ou `nom=` d'un ancien `.jeu`), donc ça
  marche
  aussi pour un jeu **non identifié sur SteamGridDB** (son seul nom est celui
  du fichier). Un paquet **renommé** perd ses anciennes captures dans cette
  vue (elles restent dans la galerie complète).
- **Comptage en fond** : le bouton n'apparaît que si le jeu a quelque chose à
  montrer, or la page ne doit pas parcourir les dossiers de sortie (des
  milliers de fichiers) à chaque ouverture. `spawn_comptes_galerie` compte par
  jeu (`gallery::scanne` → `Message::GalerieComptes`), au démarrage, à
  l'ouverture d'une page (au plus toutes les 20 s) et à la fermeture de la
  galerie (une capture mise à la corbeille fait disparaître le bouton).

- **Nom du jeu et logo** : les captures le portent **dans l'image** (27/11) —
  iTXt `Title`/`Logo` d'un PNG, commentaire `Title=`/`Logo=` d'un JPEG,
  écrits par `gpad-shot` ; `gallery::metadonnees_image` les relit en
  reconnaissant le format aux **octets magiques** (le réglage par défaut
  produit du JPEG dans un fichier nommé `.png`). Aucun fichier à côté d'une
  capture. Les **clips** (mp4) portent la même étiquette **dans le
  conteneur** depuis le 05/12/2026 : `title` et `logo=<chemin>` (commentaire)
  écrits par `gpad-rec` sur l'entête, relus par `gallery::metadonnees_mp4`
  (`moov/udta/meta/ilst`, `©nam`/`©cmt`, `moov` en tête grâce à
  `+faststart`). Plus de `.jeu` pour un nouveau clip ; un sidecar restant est
  lu **en repli** (clips d'avant le 05/12/2026). `running.txt` sert de garde
  par les PID (un fichier qui traîne après un plantage n'étiquette rien), lu
  par le démon dans le **cache réel du launcher** (`GLAUNCHER_CACHE`,
  `cache_dir` de sa config, sinon `~/.local/share/glauncher`) —
  `~/.cache/glauncher` n'a jamais existé. Le nom est **dans la galerie**,
  jamais gravé dans les pixels.
- **Filtre** : `Triangle` cycle Tout → Captures → Vidéos (`GalleryFilter`,
  aussi `Tab`). Le libellé est affiché **capitalisé** à côté de « Galerie »,
  comme les aides de commande (demandé le 29/11/2026) : une minuscule isolée
  dans un en-tête se lisait comme une faute. C'est lui qui rend les captures
  accessibles quand une bibliothèque de milliers de vidéos les enterre en fin
  de tri (constaté le 23/11). **Taille fixe** : pas de zoom dans la galerie —
  un cran de zoom sur une grille plein écran n'apportait rien (retiré le
  23/11, `galerie_geometrie` ne prend plus de paramètre).
- **Confirmation d'effacement** : `Carré` ouvre un **panneau centré**
  (`gallery_confirm_view`) — nom/date/poids et deux glyphes, Croix = corbeille,
  Rond = annuler. Tant qu'il est ouvert, aucun autre bouton n'agit ; la tuile
  armée porte un liseré rouge. Pas de texte « effacer ? » sous la tuile (il
  décalait la grille).
- **Corbeille, jamais de suppression** : `gallery::mettre_a_la_corbeille`
  range le fichier dans la **corbeille XDG** (`~/.local/share/Trash/files` +
  `.trashinfo` URL-encodé, date locale, suffixes `.1`, `.2` en cas de
  collision) ; le sidecar `.jeu` suit **s'il existe** (clips). Échec =
  fichier laissé en place.
- **Copie partageable** : dans l'aperçu, `Carré` (ou `C`) écrit
  `<original>-logo.png` à côté : le screenshot avec le **logo du jeu** incrusté
  en bas à droite (18 % de la largeur, marge 2,5 %, jamais plus de 30 % de la
  hauteur), écriture atomique, sidecar recopié s'il y en avait un. L'original
  n'est pas touché ;
  sans logo connu (capture hors jeu), le bouton n'est pas proposé.
  La capture **et** le logo se décodent par leur **contenu**
  (`ImageReader::with_guessed_format`), comme les vignettes : le JPEG nommé
  `.png` de `gpad-shot` était refusé, et le geste ne faisait rien (vécu le
  01/12/2026, test `copie_avec_logo_d_un_jpeg_nomme_png`). Le résultat **se
  voit dans l'aperçu** : une ligne de statut au-dessus de l'aide dit le chemin
  écrit (accent) ou l'échec (rouge) — le pied de page de la liste n'est pas
  visible sur une image plein écran, donc sans elle un échec comme une
  réussite étaient muets. Ce statut est effacé à l'ouverture de l'aperçu et au
  passage à l'image suivante.

- **Vignettes** (`src/gallery.rs`) : fabriquées sur un fil de fond, une par une
  (`gallery::spawn`), pas sur le fil de l'interface — iced décode en plus sur un
  seul thread, et une capture 4K pèse 5 à 15 Mo. Réduction à 320 px en JPEG
  qualité 80 **d'après le contenu** (`ImageReader::with_guessed_format`) : le
  format se devine aux octets, jamais au suffixe — `gpad-shot` écrit du JPEG
  dans un fichier nommé `screenshot_*.png` (défaut `shot_format = jpeg`), et
  `image::open` refusait alors de décoder : tuile noire dans la galerie
  (constaté le 01/12/2026, test `vignette_d_un_jpeg_nomme_png`) ; pour une
  vidéo, `ffmpeg` extrait une image à 0,5 s (déjà présent
  pour le son de capture). Cache `<cache>/gallery/<hash>.jpg`, clé = chemin +
  mtime (un fichier remplacé est refait). **À la demande** : seules les
  vignettes de la fenêtre visible (+ un rang de marge) sont demandées
  (`gallery_prepare`, `prepared`), sinon ouvrir une galerie de milliers de
  vidéos lancerait autant de `ffmpeg`. Le **même lot** fait aussi la durée des
  vidéos : `gallery::duree` lit l'en-tête (`ffmpeg -hide_banner -i`, aucun
  décodage), cache `<hash>.dur` à côté de la vignette et remonte par
  `Event::Duree` (message `GalleryDuree`, `Galerie.durees`) — la tuile
  n'appelle jamais `ffmpeg` depuis l'interface. Rien n'anime la grille : pas de
  respiration, cadre de sélection fixe.
- **Géométrie** : `galerie_geometrie(largeur)` (pure, testée) choisit le
  nombre de colonnes pour une case visée de ~260 px (2 à 10), la **même** que
  la grille de jeux, et **étale les cases sur toute la largeur** via
  `grid_metrics` (une seule formule pour les deux grilles). Avant, 6 colonnes
  de 240 px figées : sur un écran 2K la galerie s'arrêtait « à la zone 1080 »,
  ~1500 px au milieu de 2560 (constaté le 22/11). À 1080p : 6 colonnes ; à 2K :
  9 depuis que la grille est plus serrée (26/11 : `GALERIE_GAP` 12 au lieu de
  `GAP` 20, la case s'élargit d'autant). Le visuel garde le 16:9 exact des
  captures et des vidéos, moins la matte et l'inset (`GALERIE_MATTE` 3 px,
  `GALERIE_INSET` 4 px — deux constantes propres à la galerie, la grille de
  jeux garde `PADDING`/`CARD_INSET`/`GAP`).
  **Rangées** : `lignes_vues` se calcule sur la hauteur réellement libre
  (`hauteur - GALERIE_CHROME`, 178 px : padding 2×18 de la page, titre,
  sous-titre, compteur, aide et leurs interlignes ; un ressort pousse le
  compteur et l'aide tout en bas), pas sur une constante pessimiste. `pas` =
  carte (visuel + 2 × `GALERIE_MATTE`) + 2 × `GALERIE_INSET` + `GALERIE_GAP`.
  La légende ayant quitté le dessous du visuel, `GALERIE_CAPTION` n'existe plus.
- **Sections datées** (26/11) : la liste est triée par date, donc ses sections
  sont **contiguës** — `gallery::sections` les calcule au chargement et à
  chaque filtre (`Aujourd'hui`, `Hier`, `Cette semaine` 2-6 j, `Ce mois-ci`
  7-29 j, `Plus ancien`), sur des **jours ordinaux locaux** (`jour_local`,
  `jours_civils` de Howard Hinnant : un changement d'heure ne décale pas la
  veille, une horloge en avance donne « Aujourd'hui »). `galerie_plan` découpe
  ensuite la liste en `GalerieRangee` : une rangée ne mélange **jamais** deux
  sections (elle est courte au besoin — sans ça un intertitre coiffait des
  éléments de la veille, constaté au banc), et son intertitre n'est posé que
  sur la première. Quand le début d'une section sort de la fenêtre,
  `galerie_entete` **répète** son titre sur la première rangée visible, sinon
  les tuiles flottent sans contexte. `galerie_fenetre` compte la hauteur des
  intertitres (et de celui répété) en plus des pas ; `GalerieLigne` déplace
  d'une **rangée** (haut/bas, clavier et manette) en gardant la colonne,
  bornée à la longueur de la rangée visée — `GalleryNav` reste l'horizontale.
- **Surface et cadre** (26/11) : chaque tuile porte une **surface constante**
  (`galerie_card_style` : `CELL_BG`, ombre portée, rayon `GALERIE_RADIUS` + la
  matte), pas seulement la sélection : la vignette ne flotte plus sur le fond
  de page. Le **filet** (1 px blanc à 10 %) et le cadre d'accent
  (`FOCUS_BORDER`, liseré `DANGER` quand la corbeille est armée) sont dessinés
  **au-dessus** du visuel dans un `stack` (`galerie_cadre_style`) : un bord de
  conteneur passe derrière une image pleine, donc invisible. Visuel arrondi à
  `GALERIE_RADIUS` (10 px, plus rond que `ART_RADIUS` de la grille de jeux).
  Pas de respiration : la grille de la galerie reste fixe (seule la grille de
  jeux respire). L'aide de commande est un **pied de page** centré en bas de
  l'écran, comme celle de la liste ; le compteur « N/M · vignettes prêtes » est
  à gauche au-dessus.
- **Ouverture** : `Croix` sur une capture → aperçu plein écran dans le launcher
  (image **pleine**, pas la vignette) : l'image est là **tout de suite**, seule
  une entrée de 0,16 s (opacité 0,70 → 1 et échelle 1,03 → 1) l'accompagne,
  pilotée à **60 Hz** par `tick` (`Apercu.entree`, dans `animating`). Avant,
  elle suivait le minuteur de la galerie (8 Hz) : il fallait une seconde
  entière pour la voir — jugé trop long (23/11). **L'image de l'aperçu est
  chargée par ses octets** (`Apercu.visuel` = `Handle::from_bytes`, iced
  décode par `image::load_from_memory`) et **pas** par `Handle::from_path` :
  celui-ci passe par `image::open`, qui se fie au suffixe et laissait un
  **écran noir** sur le JPEG nommé `.png` de `gpad-shot` (constaté le
  01/12/2026 ; la copie `-logo.png`, un vrai PNG, s'ouvrait bien — c'est ce
  qui a mis sur la piste). Un handle impossible à lire affiche `capture
  illisible` au pied de page. Gauche/droite passe à la capture
  précédente/suivante. Une vidéo → **voile noir séparé** (`video_veil`, sans
  l'« hyperespace » des étoiles qu'on voyait filer ~1 s), `mpv` lancé tout de
  suite, et le voile ne se lève que 400 ms après (`video_lift_at`). Le voile
  seul ne suffisait pas : la fenêtre de `mpv` passe **au-dessus** de celle du
  launcher, et KWin anime l'apparition de toute fenêtre normale (effet `scale`,
  échelle 0,8 + fondu) — le film « arrivait en zoomant » par-dessus le noir
  (constaté le 23/11, encore le 01/12/2026). `kwin::rideau_lecteur` charge donc
  un petit script qui pose `keepBelow` sur la fenêtre de `mpv` (couche du
  dessous, l'écran noir du launcher la couvre, animation comprise), puis la
  révèle à 400 ms (`keepBelow = false` + fenêtre active) : basculement de
  couche, aucun effet. Le script se décharge lui-même (`callDBus`
  `unloadScript`) et n'est posé que si le launcher est **plein écran** — en
  fenêtre, le voile ne couvrirait rien. Sans KWin joignable, comportement
  d'avant.
- **Lecture vidéo** (`src/play.rs`) : `mpv --no-config --fullscreen --osc=no`
  avec une socket IPC. La **musique de fond s'efface au lancement du film**
  (`music.fade_out()` en même temps que le voile, `resume()` à la fin, à la
  fermeture ou si `mpv` ne démarre pas) : compter sur la règle « un autre flux
  audible » laissait jusqu'à 2 s de musique par-dessus le début (contrôle
  toutes les `AUDIO_CHECK`, constaté le 27/11). Le launcher garde la main : **Croix = pause**, **gauche/
  droite = ±5 s** (`seek … relative`), **Rond = sortie** (puis délai de grâce
  de 3 s avant `SIGKILL`). La manette est lue en evdev direct, donc elle marche
  même quand la fenêtre de `mpv` a le focus (la garde de focus est court-
  circuitée quand un lecteur tourne). **Fin de vidéo : la fenêtre reste**
  (`--keep-open=yes`) — le dernier plan est affiché à l'arrêt, c'est `Rond` qui
  referme (puis `try_wait` relève la sortie, le voile se lève et le launcher
  reprend le focus) ; avant, la fenêtre disparaissait au moment où l'on
  regarde la fin.
- **Barre de progression dessinée par nous** (`osd-overlay` ASS, 26/11) : un
  fil dédié lit `time-pos` et `duration` sur **sa propre connexion IPC** puis
  pose une capsule arrondie en bas de l'écran — piste noire translucide,
  remplissage à l'accent (`#4F99FF`), temps `0:05 / 0:20` au-dessus, dessin en
  1920×1080 que `mpv` met à l'échelle (mêmes proportions en 1080p, 2K, 4K).
  Elle s'affiche à chaque **avance/recul et à la pause**, reste 2,4 s puis
  s'efface en fondu (trois alphas, 70 ms) : elle ne cache pas la vidéo.
  `--osd-level=0` coupe l'OSD natif (son rectangle blanc au milieu de l'écran
  et son texte en haut à gauche). Une nouvelle demande pendant l'affichage
  redessine sans passer par l'effacement — la barre repart sans clignoter.
  **Piège mesuré le 26/11** : `osd-overlay` exige les **cinq paramètres
  positionnels même pour `none`** ; `["osd-overlay", id, "none"]` est ignoré
  en silence et la barre reste figée à son dernier alpha. Debug :
  `GLAUNCHER_OSD_DEBUG=1` trace position et effacement.
- **Effacement confirmé** : `Carré` arme (« effacer ? Croix = oui »), `Croix`
  efface pour de bon, `Rond` annule, **tout déplacement désarme**. Le fichier
  est supprimé du disque (`remove_file`) : c'est la seule action destructive du
  launcher, d'où le double geste.
- **Banc** : `GLAUNCHER_GALLERY_DEMO=1` ouvre la grille au démarrage,
  `=apercu` ouvre aussi la première capture, `=video` la première vidéo
  (`GLAUNCHER_RECORDER_CONF` redirige le fichier des dossiers).

## Partages réseau (`src/share.rs`)

Menu des vues ▸ **« Partages réseau… »** : la grille ne montre alors que les
jeux du partage choisi, et ils se lancent et se copient **exactement comme ceux
d'un disque externe** (le montage est un vrai chemin, `copy.rs` et `launch.rs`
ne changent pas). Ligne 0 « Toute la bibliothèque » referme la portée et
démonte. **Les jeux d'un partage n'appartiennent pas à « Toute la
bibliothèque »** : la portée `Tous` les écarte (`apply_filter`), ils ne
sortent que par `Scope::Partage` — sinon un poste branché mélangerait ses
centaines de paquets à ceux du poste, et la recherche les trouverait sans
qu'on ait rien demandé. **La portée `Partage` n'est jamais écrite dans
`state.txt` ni relue** (`state::parse`/`save` l'écartent) : elle meurt avec son
montage, et un launcher qui redémarre sur cette portée n'a **aucun jeu** à
montrer (constaté le 29/11/2026, « il ne faut pas qu'il démarre sur un partage,
jamais ») — un partage s'ouvre par le menu, à la main. Le cycle de portée du
menu Tri saute la valeur quand aucun partage n'est monté.

- **Transport : `sshfs`, pas le HTTP du partage.** Mesuré le 28/11/2026 sur le
  même pack : 94 Mo/s dans les deux cas, mais HTTP paie un aller-retour par bloc
  (15,7 ms/Mio) contre 8,1 ms en SSH multiplexé. Et `sshfs` **ne ment pas** : le
  montage se fait **sans `ServerAliveInterval`** (c'est lui qui tuait la
  connexion après 4 s de gel, puis rendait `0 octet` = fin de fichier
  prématurée, fatale à un jeu). Vérifié : 12 s de coupure → lecture bloquée
  14 s puis données complètes, SHA-256 identique. `kernel_cache` garde en
  mémoire récupérable ce qui a été lu — aucune écriture disque.
- **Le partage donne le catalogue, SSH le système de fichiers.**
  `/api/info` ne publie pas le chemin d'un partage (l'identifiant `s…` en est
  dérivé, exprès) : `share::catalogue` lit `~/.config/gablue/share.json` du
  poste par `ssh -o BatchMode=yes`, d'où le chemin réel. Conséquence assumée :
  **lancer** un jeu exige un accès SSH au poste (les Gablue du parc) ; sans SSH
  le menu affiche « aucun partage joignable ».
- **Découverte bornée** : `timeout 3 avahi-browse -rp _gablueshare._tcp`
  (`-r` obligatoire, sinon aucune ligne `=` donc aucune adresse) + `tailscale
  status` (postes `100.x` non `offline`), doublons écartés par nom, le LAN
  gagnant, 8 postes au plus, et **jamais soi-même**.
- **Un seul partage monté à la fois** : choisir un autre partage démonte le
  précédent, `Quit` démonte aussi (jamais de montage orphelin). Le point de
  montage vit sous `$XDG_RUNTIME_DIR` (disparaît à la déconnexion).
- **Écran à part, pas une portée de la bibliothèque** (demandé le 28/11/2026,
  « ça doit être à part ») : un bandeau au-dessus de la grille nomme le partage
  (« Partages réseau · gen1 · lgp · 18 jeux ») ; `Partage` est **hors du cycle**
  de portée du menu Tri (on n'y arrive que par le menu des partages) ; en
  sortir passe par `SharesLeave` — Échap, rond/retour, clic droit ou la ligne
  « portée » — ce qui démonte et rend la bibliothèque. L'aide de pied de page
  dit « Bibliothèque », jamais « Quitter (2×) », et une grille vide affiche
  « Aucun jeu dans ce partage » plutôt que les dossiers de jeux du poste.
- `config.share_dirs` (rempli à chaud, `#[serde(skip)]`) entre dans
  `scan_dirs()` mais **pas** dans la clé de l'index (`index_path` ne regarde que
  `game_dirs`) : un montage qui change à chaque session ne doit pas créer une
  base neuve.
- **Le cadre d'accent part du haut RÉEL de la liste** (`list_top`) : marge de
  page plus les blocs posés au-dessus d'elle — bandeau de partage (`SHARE_BANNER`)
  et champ de recherche (`SEARCH_BANNER`), deux hauteurs **fixes** pour cette
  raison. Le canvas des particules couvre la fenêtre entière et calculait la
  géométrie depuis `PAGE_PADDING_Y` seul : dès qu'un bandeau poussait la
  grille, le cadre tombait **au-dessus** des covers (constaté 29/11/2026, « le
  focus bleu est décalé sur le dessus du cover »). La même valeur sert à la
  respiration (`breath_pulses`) et à la bande de découpe du canvas ; le défaut
  valait aussi pour la recherche, qui pousse la liste de la même façon.
- **Banc / diagnostic** : `glauncher --shares` liste les partages joignables
  (mDNS + SSH réels) et quitte ; `GLAUNCHER_SHARE_DEMO=1` ouvre le menu au
  démarrage. `cargo test -- --ignored` lance le seul test qui monte vraiment un
  partage du réseau.

## Notifications rapides (toasts, `src/notify.rs`)

- **Rôle** : informer sans interrompre. Une notification ne prend ni le
  clavier ni la manette, ne met jamais la navigation en pause et ne remplace
  aucun dialogue d'erreur/confirmation (qui demandent une décision). Elle
  s'affiche **en bas à gauche**, au-dessus du pied de page, pile qui monte
  depuis le bas-gauche (marge 24 px) : le bord droit reste libre pour
  l'overlay/menu `gpad` et les pastilles d'état en bas à droite. La pile
  évite la carte/ligne sélectionnée (`rect_selection` + `notify::placer`) et
  se dessine **sous** les menus et sous le voile de lancement : jamais
  par-dessus eux, jamais sur la sélection.
- **Types (`notify::Genre`)** : `Info` (accent bleu, `i`), `Succes` (vert,
  `✓`), `Avertissement` (ambre, `!`), `Erreur` (rouge `DANGER`, `✕`). Carte
  discrète 340 × 46 px, bord teinté, point coloré + texte court sur une ligne
  (`short` 46 car.), lisible en 720p comme en 1080p (tailles fixes cohérentes
  avec le pied de page).
- **File (`notify::File`)** : 3 notifications visibles au plus ; une nouvelle
  chute la plus ancienne (`MAX_FILE`, testé). Durée par défaut 4 s
  (`DUREE_DEFAUT`), bornée 1–12 s (`duree_valide`). Anti-répétition : le même
  couple (type, texte) n'est pas réémis tant qu'il est affiché ni dans les 4 s
  (`ANTI_REPETITION`) — jamais de boucle sur un évènement répété.
- **Animation et coût** : entrée en fondu 0,18 s, sortie 0,22 s, opacité
  multipliée sur les couleurs (aucune mise en page recalculée par image). Le
  minuteur dédié (`notify::spawn_ticker`, 20 Hz) n'est armé par
  `App::subscription` que pendant une entrée ou une sortie (`File::anime`) ;
  pendant la tenue, aucun message n'est envoyé : un fil endormi
  (`notify::programmer`) poste un unique `Message::NotifyExpire(id)`.
  `Message::NotifyTick` avance les fondus. Aucun dépendance ni animation 60 Hz
  ajoutée.
- **API et fermeture** : `Message::Notify { genre, texte, duree }` pousse une
  notification (helper `App::toast` pour les actions synchrones, `App::notifier`
  pour rendre un `Task::done(Message::Notify { .. })`). Elle disparaît seule
  à l'expiration (`NotifyExpire`), sur un clic sur sa carte
  (`NotifyDismiss(id)`), ou sur la touche dédiée **`F3`** (`NotifyDismissAll`)
  — sans voler le reste des raccourcis ni les gestes normaux.
- **Évènements qui l'émettent** : fin de copie de paquet (`CopyDone`, succès
  avec le compte et le poids ; `CopyFailed`, erreur) ; mise à jour de l'image
  (`Message::Update` : succès « prête au redémarrage » / « déjà à jour » ou
  erreur) ; rafraîchissement des visuels (`RefreshArt`, `ReplacePick` →
  info « mise à jour des visuels ») et de la description
  (`RefreshDescription` → info « recherche… », puis `Description` / nouveau
  `DescriptionFailed` → succès « description mise à jour » ou avertissement
  « description introuvable ») ; partages réseau (`ShareMounted` monté/échec,
  démontage par `SharesChoose(0)` / `SharesLeave`) ; actions de la page d'un
  jeu (favori, date saisie/effacée/invalide, résultat de date SteamGridDB,
  image appliquée ou refusée, identification / retour auto). Les statuts du
  pied de page existants sont conservés à côté (aucun retrait), les dialogues
  (remplacer, oublier, Wi-Fi…) restent inchangés.
- **Banc** : `GLAUNCHER_NOTIFY_DEMO` pose des notifications au démarrage —
  un ou plusieurs types séparés par des virgules (`info`, `succes`,
  `avertissement`, `erreur`), `1` = info + succès + avertissement ;
  `GLAUNCHER_NOTIFY_DEMO_DUREE` fixe leur durée (ex. 30 s pour photographier).
  Vérifié au banc headless (gamescope 1280×720) en grille, liste, mosaïque et
  page d'un jeu : pile bas-gauche au-dessus du pied de page, les 3 types
  empilés, sélection en bas à gauche → pile remontée au-dessus d'elle,
  disparition après expiration, effacement par `F3`. Tests unitaires dans
  `notify::tests` (plafond/éviction, durée/fondu/expiration, anti-répétition,
  fermeture, genres, placement/évitement).

## Contrats

- **Les aides de commande restent en glyphes en session console** : en console
  il n'y a pas de clavier physique, mais un mouvement de souris (gpad-mouse,
  pointeur du jeu) basculait l'état d'entrée en « clavier » et les pages de jeu
  affichaient des aides en texte, sans glyphes (signalé le 23/11/2026). Le
  critère `pad_hints()` accepte donc l'état souris quand `mode.is_console()`.
- **Page de jeu : logo borné, bloc centré, aide en bas** : le logo suivait
  `ech` sans plafond et poussait les pastilles puis la ligne d'aide hors du bas
  de page — sa hauteur est plafonnée à 150 px. Le bloc (cover, textes,
  pastilles) est **centré dans la place libre au-dessus de l'aide**, bande
  héros comprise : posé en bas (23/11), il descendait trop et tout l'espace
  gagné avec une bannière partait sous lui. L'aide de commande reste la
  dernière ligne, à 8 px du bord (demandé le 23/11). Implémentation : une
  colonne `[milieu (Fill, center_y), pied]`, et non plus un `align_y(End)`
  conditionnel.
- **Recherche par nom** : `/` au clavier physique ouvre le champ, filtre à
  la frappe (`normalise` : minuscules, sans accents ni ligatures — « epee »
  trouve « Épée », « coeur » trouve « Cœur »), Échap efface et referme, Entrée
  ouvre le jeu sélectionné ; ce comportement clavier physique est inchangé.
  La barre reste affichée tant que le filtre est actif, pour qu'une liste
  courte ne passe pas pour une bibliothèque vide.
  **À la manette (29/12/2026)** : `Start` ouvre le menu des vues → ligne
  **« Rechercher… »** (rappel `/`) → `Message::RecherchePad` ouvre le champ et
  le **clavier virtuel intégré** (`clavier_virtuel_view`, en bas de l'écran,
  voile léger : champ et liste filtrée restent visibles derrière). Grille de
  **7 colonnes de grandes touches** (`CLAVIER_CLE_W` 94 × `CLAVIER_CLE_H` 52) :
  croix/stick déplacent la sélection (`ClavierNav`, `clavier_deplacer` borné à
  la rangée et clampé sur la dernière rangée plus courte), `A/Croix` tape la
  touche (`ClavierActiver`, `appliquer_cle_clavier` : caractère, espace, ⌫,
  tout effacer, page, ✓ Valider — filtre mis à jour en direct par
  `apply_filter`), `B/Rond` efface le filtre et referme (`ClavierFermer`),
  `Carré/X` = ⌫, `Triangle/Y` = espace, `L2` = tout effacer, `R2` = valider,
  `Start` = bascule **Lettres / Chiffres** (`Page(Chiffres)` : 0-9, `- ' . :`).
  La touche ✓ Valider (ou `R2`) ferme le clavier et ouvre le jeu sélectionné
  (`RechercheValider` → `OpenPage`), le filtre restant actif au retour ; un
  clic souris sur une touche est aussi accepté (`ClavierChoisir`). Aucun
  `gpad-clavier` n'est lancé pour la recherche et aucun processus ne peut
  rester ouvert ; les prompts d'identification/date/Wi-Fi gardent le leur.
  Banc : `GLAUNCHER_SEARCH_DEMO=1` ouvre le clavier au démarrage,
  `GLAUNCHER_SEARCH_DEMO=zelda` tape le texte touche par touche. Tests purs :
  `clavier_virtuel_saisie_effacement_et_validation`,
  `clavier_virtuel_pages_et_libelles`, `clavier_virtuel_navigation_grille`.
- **Ordre « Derniers lancés »** : `recent.txt` dans le cache du launcher
  (`slug<TAB>epoch`, atomique, 24 entrées), écrit à chaque lancement. C'est un
  ordre de tri à part entière, **distinct de `Récents`** (date du paquet) ; il
  survit aux sessions (état `tri=derniers`). Le menu Tri porte une ligne
  **« Effacer les derniers lancés »**, présente seulement si l'historique
  n'est pas vide ; elle vide l'historique, **jamais** `playtime.txt`.
- **Barre de défilement pilotée par le périphérique** : `barre` démarre
  **éteinte** — un launcher ouvert à la manette n'a pas de barre à montrer
  (signalé le 23/11 : elle était là sans qu'on ait touché à la souris). Elle
  s'allume sur un **vrai** geste de souris (mouvement réel, clic, molette) ou
  une touche, et s'éteint au premier bouton de manette. Le geste est publié par
  l'enveloppe `cursor::Idle` (`.on_geste(Message::Souris)`), la seule à savoir
  distinguer un mouvement du `CursorMoved` synthétique que KWin envoie quand
  une surface apparaît sous le pointeur ; `.muet(self.barre)` coupe le message
  quand la barre est déjà là (sinon chaque mouvement du pointeur
  reconstruirait la vue). Style `barre_style` = rail et curseur transparents,
  marges conservées : la disparition ne décale pas le contenu d'un pixel.
- **La vue LISTE a sa propre présentation** : lignes en cartes (pochette,
  titre, année et temps de jeu alignés à droite, étoile), filet d'accent sur la
  ligne choisie, et **trois crans de taille** (`liste_taille` dans
  `state.txt`, 38/56/78 px d'art) pilotés par L2/R2 et `+`/`−` — le zoom
  modifiait les colonnes de la grille, jamais la liste (signalé le
  23/11/2026). **Aucun aperçu à droite** (29/12/2026 : bannière/pochette
  supprimées, plus de colonne vide ni de carte fantôme) : la liste occupe seule
  la zone de contenu dans une **colonne centrée et bornée**
  (`list_column_width`, plafond `LIST_MAX_WIDTH` = 1120 px, marges symétriques
  `PAGE_PADDING_X` ; sur petit écran elle prend toute la largeur utile). Le
  bandeau de partage, la recherche, les lignes et le pied de page (tri,
  compteur, aide) vivent dans cette même colonne en Liste ; grille et mosaïque
  gardent la pleine largeur et leur marge droite `SCROLLBAR_GUTTER`. Le
  défilement, la navigation et les trois crans de taille sont inchangés.
- **Aides au clavier en pastilles de touche** (`key_hint`) : « Entrée »,
  « Échap », « F », « ←↑→↓ »… sont dessinées comme de petits capuchons
  arrondis, suivis de l'action — le pendant exact des glyphes de manette
  (`hint`). Avant, le clavier avait de longues phrases en texte nu à côté des
  icônes de boutons : deux langages visuels pour le même écran (signalé le
  23/11). Partout où `pad_hints()` choisit les glyphes, la branche clavier
  passe par `key_hint` : pied de page, page d'un jeu, dialogues (remplacer,
  identifier, date, choix d'image) et prompts de saisie.
- **« Oublier les jeux disparus »** (Réglages ▸ Entretien, dernière ligne) :
  efface les fiches des jeux qui ne sont plus dans la liste — favoris,
  historique (`recent.txt`), temps de jeu (les trois fichiers), années,
  identifications, réglages de lancement (`games.txt`) et lignes d'index
  (`Index::purge_missing`, chemins absents). **Les images ne sont jamais
  touchées** (`assets/`, cache des vignettes) : un jeu rebranché retrouve ses
  visuels, mais repart sans favori ni temps de jeu. Confirmation par défaut sur
  « Annuler ». Nom choisi pour être lisible sans jargon (« vider la base »).
- **Le menu de choix d'image défile avec la sélection** : la grille
  (`PICKER_COLUMNS` = 5) a un `scrollable` identifié (`PICKER_SCROLL`) et
  `PickerNav` demande `operation::snap_to` avec un décalage relatif calculé sur
  la rangée sélectionnée. Sans ça, la manette descendait la sélection sous le
  panneau : les dernières rangées étaient inatteignables (signalé le
  23/11/2026).

- **Mode console ou bureau, jamais une option** : `src/mode.rs` lit
  `XDG_SESSION_DESKTOP` (nom posé par `DesktopNames` de
  `files/system/all/usr/share/wayland-sessions/gablue-gaming.desktop`, session
  KWin nue **sans plasmashell**) et `XDG_CURRENT_DESKTOP` en repli.
  `GLAUNCHER_MODE=console|desktop` ne sert qu'au banc d'essai. Aucun drapeau
  de ligne de commande à écrire deux fois : le mode décide de la **sortie**
  (Échap/retour fonctionnent sur le bureau, pas en console) ; la fenêtre est
  plein écran par défaut dans les deux modes depuis le 27/12/2026.
- **En session console, le launcher ne se ferme pas** : « retour » (manette) et
  `Échap`/`q` sont **inertes** — le launcher EST la session, donc le fermer
  laisserait un écran noir. La sortie passe par le **menu système de `gpad`**
  (Home maintenu : Mode bureau, Redémarrer, Éteindre), qui est joignable même
  quand le launcher a le focus (déclencheur evdev). L'aide du pied de page n'y
  affiche **aucune** mention de sortie (« Quitter (2×) », « Échap quitter »
  disparaissent) : proposer une sortie qui n'existe pas serait un mensonge.
  En mode bureau, rien ne change (double appui = fermer la fenêtre).
- **Sortie de session = code 0** : `/usr/libexec/gablue-gaming-launcher` relance
  le launcher tant qu'il sort en erreur (plantage = relance, une console ne
  laisse pas un écran noir) et rend la main à KWin (`--exit-with-session`) dès
  que le code est 0. Ne pas toucher à ce contrat sans mettre à jour
  `/usr/libexec/gablue-gaming-session`, qui en dépend.

- **Nom affiché** : le nom du fichier sans extension, jamais `.wgp`/`.lgp`, et
  aucun badge de format sur la vignette — **sauf identification choisie à la
  main** (`assets/manuals.txt`), où le nom SteamGridDB du jeu choisi remplace
  celui du paquet (`library::nom_affiche`, appliqué à chaud par
  `App::renommer_jeu` avec réordonnancement et page conservée). Une
  identification **automatique** (premier résultat de l'autocomplete) ne
  renomme jamais la carte : elle peut être fausse.
- **Affichage** : `view = "grid"` (vignettes + nom), `"list"` (lignes
  centrées, icône à gauche, sans aperçu à droite) ou `"mosaic"` (covers
  collées, sans nom, façon Switch Online) ; bascule V/Tab ou `BTN_NORTH` (Y/Triangle) sans relancer,
  dans l'ordre grille → liste → mosaïque. En liste, haut/bas avancent de 1,
  dans les deux grilles d'une rangée (`metrics().2`).
- **Remplissage** : la grille occupe toute la largeur de la fenêtre.
  `columns` = nombre MAXIMAL de colonnes, `cell_size` = largeur MINIMALE d'une
  vignette ; le reste est étalé (agrandir la fenêtre ne laisse pas de bande
  noire). **7 colonnes par défaut** (6 jusqu'au 23/11 : covers ~20 % plus
  petites demandées, 250 → 205 px de large sur 1920 px, une de plus par
  rangée ; 5 avant le 22/11, les covers mangeaient l'écran et le fond ne se
  voyait plus). Le nombre de colonnes est ENTIER : 7 donne −18 % de largeur
  (8 donnerait −31 %), c'est le cran le plus proche de la demande.
  En mosaïque, `columns` ne s'applique pas : `cell_size × 0.55`
  règle la densité. `+`/`−` (ou L2/R2) : en mosaïque ils changent `cell_size`
  en direct (bornes 120 à 520 px), ailleurs ils changent le **nombre de
  colonnes** (un cran = une colonne, bornes 3 à 12) et `cell_size` est
  recalculée À L'ENVERS (`cell_for_columns`) pour produire exactement ce nombre
  de colonnes.
  Pourquoi : `cell_size` n'est qu'une largeur MINIMALE — la fixer sur la largeur
  affichée plafonnait `fitted` au nombre de colonnes courant, donc le zoom
  arrière ne pouvait plus jamais en rajouter (constaté 18/11 : colonnes 5 → 6 en
  mémoire, 4 à l'écran, « je ne peux toujours pas dézoomer »).
- **Changement de taille ANIMÉ** (`Zoom`, `ZOOM_SECONDS` 0,16 s) : la nouvelle
  disposition est posée tout de suite, et chaque vignette **glisse** de
  l'ancienne case vers la nouvelle — position **et** taille — via `Pose`
  (`App::zoom_pose`). Le calcul se fait sur la **cover**, pas sur la case
  (`zoom_transform`) : à l'instant 0 la cover occupe exactement son ancien
  rectangle, l'écart se referme ensuite (échelle → 1, décalage → 0). Un cran
  pendant l'animation repart de la position **visuelle** courante
  (`layout_blend`) : appuyer sur R2 plusieurs fois ne fait aucun saut. Le cadre
  du canvas suit la même transformation (`sparkles::Breath::offset`) et la
  respiration se multiplie à l'échelle de la glissade. La liste n'anime rien
  (le zoom n'y change pas la taille des vignettes). `GLAUNCHER_ZOOM_MS` change
  la durée sans recompiler (40 à 2000 ms).
- **Marge de droite et taille des boîtes** : `usable_width()` retire la marge
  gauche et une marge droite plus large (`SCROLLBAR_GUTTER`), parce que la
  barre de défilement d'iced est une surimpression qui ne réserve aucune place —
  sans elle, la colonne de droite passait dessous (constaté 20/11). `CARD_INSET`
  (9 px) est une marge **transparente** entre la case et la boîte visible : la
  vignette rétrécit et l'air entre les boîtes augmente sans changer le nombre de
  colonnes. Tout ce qui situe une vignette utilise le pas de rangée
  `slot_height()` (boîte + ses deux marges) et non `row_height()`.
- **Sélection très visible** : cadre d'accent de 4 px (`FOCUS_BORDER`) **plus**
  fond teinté, sur les vignettes de la grille comme sur les lignes de liste — le
  fond seul se perdait parmi 666 vignettes (retour 18/11 « la sélection n'est
  pas assez visible »). En mosaïque (noms masqués, la sélection se lit au
  cadre) : cadre d'accent de 6 px **plus** un voile d'accent à 22 % posés **au-dessus** de la
  cover, aux dimensions explicites. Un cadre dessiné par le conteneur passait
  derrière l'image, et un `Fill` dans un `stack` se réduisait à zéro (retour
  18/11 : « on ne voit pas ce qui est sélectionné »).
- **Sans cover** : sample portrait (600×900, `assets/cover-sample.png`) à la
  taille exacte d'une cover, avec l'**icône du paquet** en petit (ratio
  conservé) et le **nom du jeu** par-dessus. Le sample ne porte **aucun
  texte** : le mot « glauncher » qu'il affichait en bas faisait doublon avec le
  nom du jeu et salissait toutes les vignettes sans cover (retiré le 22/11) —
  seul compte le dégradé, la tuile et le rond qui accueille l'emblème.
  Jamais d'image étirée.
- **Icône** : `<nom du paquet>.png` à côté du paquet, puis `icons/<slug>.png`,
  puis `<slug>.png` dans les `icon_dirs`, puis **`.icon.png` extrait du paquet**
  (`unsquashfs -no-progress -cat <pack> .icon.png`, ~15 ms) — même source que
  `create-game-shortcut.sh` de Gablue (squashfuse + repli icône d'exe là-bas).
  L'extraction est paresseuse (jeux affichés seulement, worker de fond sans
  délai de politesse) et le PNG atterrit dans `<cache>/icons/<slug>.png`. En
  liste c'est l'icône du paquet qui s'affiche, cover en repli.
- **Disparition** : un paquet absent (ou un dossier injoignable) sort de la
  liste au rescan. Le dossier, lui, reste dans la config — un disque externe
  débranché revient avec ses jeux dès qu'il est remonté (le veilleur re-teste
  les dossiers toutes les 2 s). **Rien ne le signale dans l'interface**
  (demandé le 20/11 : un « dossier introuvable » en pied de page, c'était
  moche) : la liste est simplement plus courte, sans message ni trou.
  Le veilleur mémorise **device + inode** de chaque dossier surveillé : un
  disque monté sur un point de montage qui existait déjà (dossier vide) garde
  le même chemin mais change d'inode, et la watch inotify de l'ancien inode ne
  reçoit plus rien. Un inode différent = watch reposée et dossier réindexé
  (constaté 20/11 : « si je branche le disque, rien ne se recharge »).
- **Assets** : `~/.local/share/glauncher/assets/` contient les visuels
  SteamGridDB (`grids/`, `heroes/`, `logos/`, `icons/`) **et quatre fichiers
  texte volontairement partagés** : `years.txt` (années de sortie),
  `identities.txt` (jeu SteamGridDB de chaque paquet), `manuals.txt` (slugs
  des identifications **choisies à la main**, seules à afficher le nom du jeu
  à la place du nom du paquet) et `absents.txt`
  (recherches négatives **datées**, voir *Identification d'un jeu*) : c'est le
  dossier **partageable** (Syncthing entre machines et entre amis), donc les
  visuels, les dates, l'identification, les noms choisis et les
  « introuvables » suivent.
- **Nom des visuels = le JEU, pas le paquet** (`covers::key`) :
  `<id SteamGridDB>-<nom slugifié>` (`8103-doom.jpg`), ou `<id>` seul si le nom
  manque ; jeu jamais identifié → slug du paquet (visuels locaux). Pourquoi :
  deux `.wgp`/`.lgp` du même jeu nommés différemment (postes, amis via
  Syncthing) doivent partager les **mêmes** fichiers — le slug du paquet, lui,
  change avec le nom de fichier. L'id en tête évite que « Doom » 1993 et 2016
  se marchent dessus. `covers::key_of` (table) et `gpad::cle_visuels` (relecture
  de `identities.txt`) appliquent la MÊME règle : les deux doivent rester
  d'accord. `covers::cached_for` accepte aussi le fichier `<id>` seul (écrit
  avant que le nom soit connu). Miniatures, marqueurs `.miss`/`.choice` et
  `pack-icons/` restent par paquet (propres à la machine).
- **Apprentissage automatique** : le premier résultat de l'autocomplete (ou la
  fiche d'un id) est retenu dans `assets/identities.txt` par le worker
  (`CoverEvent::Identified`) et ses visuels déjà là sont **renommés** vers la
  clé (`rename_to_key`). Sans ça le redémarrage — qui ne fait aucune requête
  réseau — ne saurait plus sous quel nom les fichiers sont rangés.
  `covers::migrate_names` fait le même renommage au démarrage pour les
  installations antérieures (et re-clé `years.txt`), **sans jamais écraser**
  (une clé déjà présente gagne : c'est l'image arrivée de l'autre poste).
- **Le reste est hors du dossier partagé** : sorti au démarrage par
  `Config::migrate_cache` — miniatures
  (`<cache>/thumbs/`), icônes de paquets (`<cache>/pack-icons/`) et marqueurs
  (`<cache>/marks/<type>/` pour `.miss` et `.choice`). Pourquoi : les
  miniatures se régénèrent en boucle, les icônes de paquets viennent des
  paquets de la machine, et un `.miss` synchronisé masquerait un visuel 30
  jours chez l'autre. `migrate_cache` range aussi l'ancienne disposition
  (`covers/`, `icons/` à la racine du cache) — sans ça les covers déjà choisies
  seraient perdues. Rien n'est jamais supprimé : un visuel survit à la
  disparition du jeu comme du dossier (seul `covers::forget`, après une
  réidentification, retire les visuels d'un jeu).
- **Écriture atomique** : `covers::save` écrit `<fichier>.part` puis renomme
  (`write_atomic`), et les marqueurs aussi. Un dossier `assets/` synchronisé
  ne doit jamais propager une image à moitié écrite.
- **Copier un paquet** (`C` sur la page, ou `Options ▸ Copier le jeu…`) :
  **seulement pour un paquet trouvé hors des dossiers choisis** (disque externe
  scanné) — `App::copiable` ; un jeu déjà sous un `game_dirs` n'a aucune
  destination qui ne soit la sienne, la ligne n'est ni dans `Options` ni
  derrière `C` (la garde est aussi dans `Message::CopyOpen`, donc tout chemin
  qui l'ouvrirait est inerte). Panneau des destinations — **Téléchargements**
  (`XDG_DOWNLOAD_DIR` de
  `~/.config/user-dirs.dirs`, repli `~/Téléchargements` puis `~/Downloads`,
  jamais `xdg-user-dir` qui n'existe pas en session console) puis chaque
  dossier de `game_dirs` — avec la **place libre** de chacun (`statvfs`,
  `f_bavail` : ce que l'utilisateur peut réellement écrire) et la taille du
  paquet en titre. L'original n'est **jamais** déplacé ni modifié.
  - **Règle de date** : destination vide → copie ; fichier présent et **plus
    ancien** que la source → question « Mettre à jour ? » (« Annuler » par
    défaut) ; fichier présent à jour (même date ou plus récent) → « déjà
    présent, rien à copier », aucune écriture.
  - **Place insuffisante** dite sur la ligne (rouge) et au moment de valider,
    en comptant ce qui reste à écrire des copies déjà en file : deux jeux
    lancés d'affilée ne doivent pas dépasser ensemble l'espace libre.
  - **Écriture en `.part` puis renommage** : un fichier à moitié copié porte
    le nom d'un paquet qu'il n'est pas (la bibliothèque l'indexerait et le
    launcher tenterait de le lancer) ; la taille est vérifiée avant le
    renommage, un `.part` de mauvaise taille est retiré.
  - **File et progression cumulée** : une seule bande de **20 px** tout en haut
    de la fenêtre (`copies`, `BANDE_COPIE`), « copie de <jeu> · 42 % ·
    2,9 Gio sur 6,0 Gio ». Le pourcentage porte sur **toutes** les copies
    demandées (total = somme des tailles, `fait` avance à chaque copie
    terminée), d'où une barre qui va de 0 à 100 % au lieu de trois barres
    successives. Deux demandes vers la **même destination** ne se doublent pas
    (`en_cours`), sinon deux fils écriraient le même `.part`. Une copie
    cassée arrête la file et le dit ; une file vide termine par « N jeux
    copiés · poids ».
  - La bande existe **toujours** dans la pile racine (transparente au repos) et
    son enveloppe est en `Fill` + `align_y(Start)` : un enfant de hauteur fixe
    posé directement dans une `stack` n'est pas collé au bord.
  - Un paquet copié dans un `game_dirs` apparaît tout seul (le veilleur le
    voit, le fondu de réindexation le pose).
  - **Banc** : `GLAUNCHER_COPY_DEMO=1` ouvre le panneau, `=go` copie le jeu
    sélectionné vers la première destination, `=file` en fait deux (deux jeux,
    pour la progression cumulée).
- **Indicateurs d'état, coin bas droit** (`src/status.rs`, `App::coin_bas_view`) :
  l'icône du **réseau** puis une **icône par manette** connectée (quatre au plus,
  un `+N` au-delà), **suivies des deux roues** (Scan puis Visuels) — le pied de
  page laisse cette zone libre, le tri et le compte sont partis à gauche. La
  couche est posée **avant le voile** du lancement : les icônes s'assombrissent
  avec le reste de l'écran au lieu de rester en pleine couleur sur le noir
  (signalé le 24/11). Aucune image embarquée : tout est dessiné au canvas (arcs
  du Wi-Fi, prise du filaire, arcs barrés hors ligne ; pour la manette un
  **tracé unique** — coque bombée, deux poignées qui descendent, creux central —
  puis croix à gauche et deux boutons à droite ; les trois formes de la
  première version — corps + deux ronds — se lisaient comme une tache,
  signalé le 24/11), teinté par famille (`gamepad::PadKind` : vert Xbox, bleu
  PlayStation, gris pour une manette non reconnue).
  - Réseau lu dans `/sys/class/net` : une interface **physique** (dossier
    `device`) et `operstate == up` — les interfaces virtuelles (`docker0`,
    `virbr0`, `tailscale0`, `veth…`) sont actives sans câble et feraient
    croire à un réseau en ligne. Un guetteur relève l'état toutes les 3 s et
    n'envoie un message qu'au changement (`status::surveiller`) : `/sys` est
    gratuit, aucune sonde réseau, aucun NetworkManager par DBus.
  - Les manettes viennent des évènements `evdev` existants (`pads`), donc rien
    à sonder ; bleuté/grisé selon la famille, `MUTED` quand tout va bien côté
    réseau n'était pas lisible — l'icône passe en `ACCENT` dès qu'un lien est
    actif.
- **Disques externes (`scan_disks`, décoché par défaut)** : coché, les
  **points de montage** sous `/run/media/<utilisateur>/` et
  `/media/<utilisateur>/` sont ajoutés aux dossiers scannés —
  `disks::racines` lit `/proc/self/mountinfo` (aucune commande externe) puis
  cherche, par disque, les dossiers porteurs de `.lgp`/`.wgp` : profondeur 4,
  [`disks::BUDGET`] = 4000 dossiers visités au plus, `node_modules`, `.git`,
  `lost+found`, `$RECYCLE.BIN`… sautés. **La découverte est mémorisée**
  (`<cache>/disks.txt`, `<montage>	<racine>`) y compris pour les disques
  débranchés : un rebranchement ne coûte qu'un `stat` par racine connue, pas un
  parcours. Un dossier de jeux **créé depuis le dernier branchement** est
  trouvé par un second passage borné (`disks::nouveaux`), lancé **après** le
  rafraîchissement (`spawn_refresh`, phase 2, seulement au branchement) —
  les jeux connus sont déjà à l'écran quand il commence.
  **Décochée, seuls les `game_dirs` comptent** : l'option vidée, un scan
  complet (`replace_all`) retire de l'index les paquets des disques externes,
  et les racines ne sont plus surveillées — c'est la clé de l'index
  (`game_dirs` seulement, `Config::index_path`) qui reste stable, elle ne
  bouge pas au branchement (sinon chaque disque créerait une base neuve).
  Deux dynamismes : le **guetteur** `disks::surveiller` (lecture de
  `mountinfo` toutes les 2 s, rien à entretenir) envoie `Message::Disks` quand
  l'ensemble des montages change → `refresh_disques` (découverte + scan), et
  la surveillance inotify couvre `scan_dirs()` (dossiers choisis **et** racines
  trouvées) donc un paquet ajouté sur un disque déjà vu arrive tout seul.
  `--reindex` (CLI) fait la même découverte, pour mesurer sans fenêtre
  (banc : 68 ms la première fois, 2 ms ensuite sur le T5, 646 paquets).
  La découverte tourne dans le fil d'index, jamais sur le fil de l'interface ;
  au démarrage elle est lancée tout de suite seulement si l'option est
  cochée (`Message::Disks` au boot), sinon aucun accès aux disques avant la
  première image.
- **Aucun dossier de jeux par défaut** : `Config::default()` laisse
  `game_dirs` **vide** (idem `GLAUNCHER_DEFAULTS` côté Gablue Manager) — le
  launcher ne scanne que les chemins écrits dans `config.toml`, jamais
  `~/Games` ou `~/Windows/Games` de sa propre initiative. Liste vide =
  bibliothèque vide (demandé, 19/11/2026).
- **Dossiers de jeux** : `game_dirs` vit dans `config.toml`. Le choix se fait
  à la manette dans **Réglages ▸ Ajouter un dossier…** (sélecteur, voir la
  section dédiée) : `config::save_game_dirs` ne réécrit que cette clé, en
  préservant commentaires et clés inconnues (même contrat que Gablue Manager,
  qui peut aussi l'écrire). Le veilleur inotify, lui, reste ici.
- **Miniatures (grille)** : `assets/thumbs/<slug>.jpg` — 320 px de large, JPEG
  qualité 80, générées par `src/thumbs.rs`. Au démarrage, une miniature plus
  ancienne que sa cover (`thumbs::cached_fresh`) n'est **pas** servie : sans
  ça, le cache existant masquait une cover remplacée et le worker ne la
  refaisait jamais (constaté 27/12 après le re-téléchargement des visuels). La grille, la mosaïque et les
  vignettes de liste affichent la **miniature** tant que la largeur demandée
  tient dans 320 px, la **cover pleine** au-delà (zoom max : aucune image
  agrandie). Pourquoi : `iced_wgpu` décode sur **un seul thread**, une fois par
  image et par session, au premier affichage — mesuré en release 3,18 ms pour
  une 600×900 contre 0,55 ms pour une 320×480 (×5,8), et 3× moins d'octets à
  téléverser. Deux voies comme les covers : `now` (jeux à l'écran) devant
  `sweep` (bibliothèque entière, pause de 40 ms entre deux images, remplacée à
  chaque réindexation) ; après quelques dizaines de secondes tout le cache est
  prêt. Invalidation : `.settings` (`w320-q80`) purge le cache quand on change
  largeur ou qualité, et une cover plus récente que sa miniature la refait
  (mtime). Sonde : `cargo test --release bench_decodage -- --ignored
  --nocapture`.
- **Options de lancement par jeu** (22/11) : trois lignes de plus dans
  `Options ▸`, dessinées comme dans l'overlay (interrupteur ou valeur, pas de
  texte « Croix = … ») — **Lancer dans gamescope**, **Résolution forcée**
  (cycle Croix : celle du jeu → 1080 → 900 → 720 → 480 → retour) et, **pour un
  `.wgp` seulement**, **Manettes en mode Xbox**. La **Résolution forcée
  n'apparaît que si gamescope est activé** (25/11/2026) : hors de lui le jeu
  prend la résolution de l'écran, la ligne n'aurait aucun effet ; la couper
  remet aussi la résolution à « celle du jeu » (`resolution = None`). Pour un
  `.wgp` seulement, **Manettes en mode Xbox** (`gwine --xbox`, filtre `all` =
  toutes les manettes ; `lgplaunch` n'a pas d'équivalent, la ligne n'existe
  donc pas pour un `.lgp`). Les bascules **ne referment pas le menu** :
  l'état se voit changer sous les yeux. Elles sont écrites tout de suite dans
  `~/.local/share/glauncher/games.txt` (`src/pergame.rs`, une ligne par jeu
  `<slug>\tgamescope=1\tres=1080\txbox=1`), **jamais dans `assets/`** : ce
  dossier est partagé par Syncthing, alors qu'une TV 2K et un portable
  n'appellent pas les mêmes réglages. Fusion à l'écriture (une ligne d'une
  version future ou d'une autre session est conservée), ligne supprimée quand
  tout revient au défaut. `launch::build` ajoute les options **devant le
  paquet** (`--gamescope --resolution 1080 --xbox`), contrat commun à `gwine`
  et `lgplaunch` (ce dernier a reçu `--gamescope`/`--resolution` pour ça).
- **Lancement** : `launch_wgp`/`launch_lgp` + chemin du paquet en argument.
  `GLAUNCHER_LAUNCH_CMD` remplace toute la commande (tests).
- **Temps de jeu** (`src/playtime.rs`) : écrit **avec les sauvegardes**, pas
  dans le cache du launcher — `~/.local/share/lgp-saves/glauncher/playtime.txt`
  pour les `.lgp` (même racine que `lgplaunch`, ici un lien Syncthing) et
  `~/Windows/UserData/<user>/LocalSavesWGP/glauncher/playtime.txt` pour les
  `.wgp` (même racine que `gwine`). Pourquoi un dossier dédié et non le dossier
  du jeu : la clé de sauvegarde d'un paquet est son `GAMENAME` interne (skill
  `pack`), que le launcher ne connaît pas sans ouvrir le squashfs. Une ligne
  `slug<TAB>secondes` par jeu, écriture atomique ; le temps suit donc les
  sauvegardes au lieu de disparaître avec le cache. Un jeu n'écrit que dans le
  fichier de son format. L'ancien `<cache>/playtime.txt` est **migré au
  démarrage** (le format de chaque slug est alors connu) ; les jeux absents de
  la liste y restent et seront rangés quand ils reviendront, rien n'est perdu.
  À la lecture, le plus grand total gagne entre les fichiers (format changé,
  fichier recopié) : additionner compterait deux fois une partie. Un lancement
  de moins de 5 s ne compte pas.
- **Mise à jour de l'image** (`src/updates.rs`) : `M` (clavier seul tant que
  le menu réglages n'existe pas) lance `sudo -n bootc upgrade` — autorisé sans
  mot de passe par `sudoers.d/nopasswd` — et lit sa sortie sur le protocole
  `::gablue:` (`step n total libellé`, `busy`, `percent`, `done`), **le même
  que les dialogues de Gablue Manager** (`parse_gablue_progress`) : une seule
  vérité, deux rendus, une commande branchable sur l'un ou l'autre sans
  réécriture. `step` compte en `(n-1)/total` (100 % seulement au `done`),
  `busy` = barre indéterminée (35 %), `percent` = mesuré. Fin : code 0 →
  « prête — s'appliquera au redémarrage » (bootc **stage**, jamais appliqué à
  chaud), « no changes » → « déjà à jour » ; code ≠ 0 → barre pleine en rouge
  et la **dernière ligne de journal** (`detail`) plutôt qu'un code de sortie.
  La barre vit au-dessus de l'aide du pied de page, **16 px de haut même au
  repos** (le pied de page ne saute pas), son libellé **à côté d'elle** : dans
  le message d'état il passait sous l'aide centrée (constaté au banc le 22/11).
  Le remplissage ne change qu'un `FillPortion`, sur message — jamais une
  horloge, jamais une mise en page par image. `GLAUNCHER_UPDATE_CMD` remplace
  la commande et `GLAUNCHER_UPDATE_DEMO=1` la lance au démarrage (banc, faux
  émetteur) ; `PR_SET_PDEATHSIG` évite qu'un launcher tué laisse une commande
  root orpheline.
- **Musique de fond** (`music = true`, défaut) : piste **embarquée**
  (`assets/music/menu.opus`) — 22 Mo de WAV source → **1,6 Mo** en Opus 96 kb/s,
  préparée une fois par
  `ffmpeg -t 115.289 -af "afade=t=out:st=115.281:d=0.008" -i src.wav
  -c:a libopus -b:a 96k -vbr on -compression_level 10 -application audio
  -map_metadata -1` (coupe la queue morte de l'export Suno, pose la garde
  anti-clic, jette le commentaire « made with suno studio »). Recopiée dans
  `<cache>/music/` (mpv a besoin d'un fichier *cherchable* pour boucler) puis
  lue par `mpv --no-config --no-video --ab-loop-a=… --ab-loop-b=…
  --gapless-audio=yes`, volume piloté par sa socket IPC (`set_property volume`) :
  c'est le seul moyen d'avoir un vrai fondu, une `--volume` en ligne de commande
  étant figée. **Volume** : `music_volume` (0 à 100, défaut 60 —
  `music::DEFAULT_VOLUME`), réglé par le curseur « Volume » de Gablue Manager →
  Lancement de jeux ; `0` ne lance pas `mpv` du tout.
  Fondu d'entrée 1,2 s, sortie 0,9 s **pendant le voile noir** du lancement ;
  `mpv` est **arrêté** (pas mis en pause) pendant une partie et relancé au
  retour. **La reprise repart de la position quittée** : juste avant de rendre
  la main, la position est demandée à `mpv` par IPC (`get_property time-pos`,
  budget 120 ms — elle répond en ~1 ms, et une réponse qui traîne ferait jouer
  la musique par-dessus le jeu) et le `mpv` suivant reçoit **`--start=<position>`
  dans sa ligne de commande**, donc il démarre directement là, volume encore à
  0 ; fondu d'entrée court (`FADE_IN_RESUME_MS`, 0,5 s) pour ne pas brusquer son
  arrivée (demandé le 20/11). Le morceau ne repart donc jamais de son intro à
  chaque retour. **Deux pièges mesurés le 20/11** (symptôme : « la musique
  rejoue depuis le début ») : (1) lire un nombre FIXE de lignes IPC ne suffit
  pas — chaque `set_property volume` d'un fondu reçoit sa réponse
  (`request_id:0`), un fondu de sortie en laisse ~30 devant celle du `time-pos`,
  donc il faut lire **jusqu'à la réponse** dans la limite du budget ; (2) un
  `seek` par IPC juste après la connexion est **refusé** (`error running
  command` : le fichier n'est pas encore chargé, `file-loaded` arrive après),
  d'où la position passée en argument de `mpv` plutôt qu'en `seek`.
  Mesuré : ~2 à 3 % d'un cœur, ~85 Mo (`pw-play` ferait 1 % sans fondu).
  **Un autre son coupe la musique** (`src/sons.rs`) : dès qu'un flux audible
  n'est pas le nôtre (vidéo à côté, navigateur, app compagne qui continue
  après le jeu), la musique descend à 0 et **reprend** quand le silence
  revient — elle est un fond sonore, pas une deuxième bande-son. Notre propre
  `mpv` est exclu par son **PID**, jamais par son nom ; sous PipeWire ce PID
  se lit sur le **client** (`pactl list clients`, le flux `mpv` ne publie pas
  `application.process.id` — constaté le 22/11, sans quoi la musique se taisait
  toute seule). Les PID des `pw-play` des **bruitages** du launcher sont exclus
  de la même façon (`sfx::Pids`, `autre_flux(&[…])` reçoit plusieurs PID) : un
  bruitage émis par le launcher ne fait jamais baisser la musique. Contrôle
  toutes les 2 s (`AUDIO_CHECK`), **et tout de suite à
  chaque changement de focus** (`Music::check` sur `Message::Active`, 01/12/2026) :
  une fenêtre qui passe devant (YouTube, Gablue TV, jeu) ne laissait sinon
  jusqu'à 2 s de musique par-dessus son début, plus la rampe de sortie. Au
  retour dans le launcher le contrôle repart aussi, donc la musique revient si
  plus rien ne joue. `LC_ALL=C` pour `pactl`, `GLAUNCHER_MUSIC_DEBUG=1` trace
  `veut`/`bloque`.
  **Boucle** : `--ab-loop-a=0.133 --ab-loop-b=115.289`, soit la première note →
  fin de la **48ᵉ mesure** (le morceau est calé sur 100 BPM, mesure de 2,4 s, et
  ses 48 mesures font 115,2 s) : intro jouée en entier au démarrage, puis chaque
  tour repart sur la première note, **sans mélange ni décalage**. Écarté le
  20/11, chiffres à l'appui : replier la fin sur le début (2 s) faisait démarrer
  la musique sur son dénouement ; boucler le fichier tel quel collait **170 ms
  de silence** par tour (fin à −67 dB + 128 ms de silence avant l'attaque) —
  c'est la « petite coupure » signalée. Le fichier embarqué est la piste d'origine
  dont on a seulement retiré la queue morte de l'export (51 ms) avec 8 ms de
  fondu de garde : saut de bouclage 173/32768, aucune plage silencieuse aux
  jonctions sur une capture de la sortie réelle. `--gapless-audio=yes` reste
  indispensable (sinon 31 ms de blanc par tour, réouverture de la sortie audio).
  `libc` + `PR_SET_PDEATHSIG` (dans `pre_exec`) : un launcher qui meurt, même
  par plantage, ne laisse pas une musique orpheline. Le réglage s'écrit dans
  Gablue Manager → Lanceur de jeux (case « Jouer une musique de fond »).
- **Bruitages de navigation** (`sounds = true`, défaut ; `src/sfx.rs`) : quatre
  WAV **embarqués** dans le binaire (`assets/sounds/quicksysselect.wav`,
  `select.wav`, `back.wav`, `launch.wav`, sources EmulationStation DE
  recopiées dans le dépôt — jamais lues depuis `/var/ssdtemp`), recopiés une
  fois dans `<cache>/sounds/` (comme la musique). Déclencheurs (mapping pur
  `sfx::bruitage_pour(Geste)`) :
  - **navigation dans la liste** (clavier, stick/croix, clic sur une autre
    vignette — seulement si la sélection change réellement) →
    `quicksysselect.wav` ;
  - **ouverture de la page d'un jeu** (Entrée/Croix, clic sur la vignette
    sélectionnée, valider la recherche, `O` depuis la liste) → `select.wav` ;
  - **retour page → liste** (Rond/Échap, un seul son même sur double appui) →
    `back.wav` ;
  - **lancement d'un jeu** (Jouer / `j` sur la page, avant le voile noir) →
    `launch.wav` ; `Geste::Muet` (survol, particules) ne joue rien ; muet dès
    que `running`/`to_launch` est posé (voile monté et en jeu) et les sons en
    cours sont coupés au lancement effectif du jeu.
  Lecture par **`pw-play`** (`--volume=0.8 --latency=10ms`, `PDEATHSIG`)
  dans un **fil dédié** (`glauncher-sfx`) : `spawn` ~0,2 ms, démarrage ~11 ms
  mesuré, l'UI n'attend jamais rien. **Un canal unique par bruitage**
  (`sfx::Canaux`) : une répétition manette (toutes les 130 ms) tue le `pw-play`
  précédent du même canal avant d'en lancer un autre ; au plus 4 processus
  fils vivants, récoltés dès leur fin (`try_wait`, aucun zombie). Les PID
  actifs sont publiés dans `sfx::Pids`, lu par le fil de la musique pour que
  `sons.rs` les exclue (la musique ne se tait pas). Réglage coupable/relancé
  à chaud dans Réglages ▸ Son (clé `sounds` de `config.toml`, défaut vrai ;
  `save_sounds` conserve commentaires et clés inconnues). `GLAUNCHER_SFX_DEBUG=1`
  trace chaque geste et son bruitage ; tests purs dans `sfx::tests` (mapping,
  canaux, WAV embarqués) et `config::tests` (`sounds`), test réel ignoré
  `sons::tests::flux_pw_play_reel` (PID `pw-play` attribué par `pactl`).
- **Plein écran du jeu (KWin)** : `kwin::watch` suit les PID du jeu et force
  l'attribut `fullScreen` de KWin sur leurs fenêtres **normales** via un script
  KWin chargé par D-Bus (`org.kde.kwin.Scripting`, `qdbus6` puis `qdbus`) :
  beaucoup de jeux `gwine`/`lgplaunch` s'ouvrent sinon en 1280×720 au milieu du
  bureau. Le script est rechargé quand la liste de PID change (forks de wine,
  script lgplaunch) et **déchargé à la fin du jeu** ; dialogues et launcher ne
  sont pas touchés.
- **Curseur masqué pendant un jeu, aussi en session bureau** : en console,
  `gablue-gaming-session` charge déjà l'effet KWin `hidecursor` ; sur le
  bureau Plasma ne le charge pas, donc le pointeur restait affiché. Au
  lancement d'un jeu hors console, `kwin::watch` charge l'effet pour la durée
  de la partie (`isEffectLoaded` d'abord : un effet déjà chargé n'est jamais
  touché ni déchargé ; `InactivityDuration=3` posé dans `kwinrc`, puis
  `loadEffect` **et** `reconfigureEffect` avant de remettre le fichier comme
  avant — `loadEffect` ne relit pas `kwinrc` dans KWin 6.8.4 (il charge
  l'effet avec la valeur en mémoire, `0` par défaut : le pointeur ne se
  masquait jamais, constaté 27/12/2026), `reconfigureEffect` fait le
  `reparseConfiguration` puis relit la valeur ; `kwin::release` décharge
  l'effet au retour. L'effet est global à KWin : si on Alt-Tab vers le bureau
  pendant la partie, le pointeur disparaît aussi après 3 s sans mouvement.
- **Wine daemonise : les PID du jeu ne sont pas tous des descendants.** Le
  processus qui porte la fenêtre est reparenté à `systemd --user` (constaté
  18/11 : `Antonblast.exe`, et `notepad.exe` en test — aucun plein écran alors
  que le script tournait, alors que l'overlay manette qui vise `activeWindow`
  marchait). `kwin::game_pids` ajoute donc aux descendants les processus qui
  partagent **leur session** (`bwrap --new-session` de gwine laisse une session
  propre au jeu ; `/proc/<pid>/stat` champ 6). La session du launcher est
  exclue : un jeu lancé sans sandbox hériterait de la session graphique et tout
  le bureau passerait en plein écran. Validé sur `notepad.exe` via gwine, à
  froid **et** wineserver déjà chaud : la fenêtre du jeu passe `fs=true`, un
  autre notepad lancé hors launcher reste intact, et `unloadScript` répond
  `false` après la sortie (script bien déchargé).
- **Barre Plasma entre l'écran noir et le jeu** : Plasma ne cache ses panneaux
  que lorsque la **fenêtre active** est plein écran (mesuré 18/11, reconfirmé le
  22/11 sur Plasma 6.8.3 : une fenêtre plein écran *inactive* laisse la barre
  devant). Deux mesures, deux protections dans le script KWin :
  1. la fenêtre du jeu est **activée avant** que son plein écran ne soit
     effectif (le client X11/wine met quelques centaines de ms à obéir) : tant
     qu'elle n'est pas réellement plein écran, le script **réactive l'écran noir
     du launcher** (qui l'est) puis rend la main dès que `fullScreen` passe à
     vrai (relance toutes les 30 ms, plafond 2 s). Contrepartie assumée : le jeu
     perd le focus quelques centaines de ms au démarrage ;
  2. la barre se voyait quand même **1 à 2 images** au moment où la fenêtre du
     jeu arrive (2 images sur 599 à 20 i/s, ~100 ms, bande du bas mesurée à
     20 Hz) : KWin ne réempile le plein écran qu'à l'image suivante. Le script
     pose donc `keepAbove` sur l'écran noir puis sur la fenêtre du jeu — la
     couche « Above » passe devant les panneaux, **y compris une barre
     `hiding=none` toujours visible** — et le retire `GRACE` (400 ms) après que
     le jeu est devenu actif plein écran, avec un garde-fou `MAX_AU_DESSUS`
     (8 s) pour ne jamais laisser une fenêtre au-dessus de la barre.
  **Aucun fichier de config Plasma n'est écrit** : une bascule de `panel.hiding`
  par `evaluateScript` réécrirait `plasma-org.kde.plasma.desktop-appletsrc`
  (écarté le 22/11). Vérifié par capture de la bande du bas pendant le
  lancement : 0 image de barre sur 561.
- **Focus rendu au jeu après un popup de lancement** (15/12/2026, complété
  27/12) : quand un jeu ouvre un popup (confirmation/choix de gwine ou lgplaunch,
  dialogue du jeu) ou qu'une fenêtre helper Wine prend le focus, l'écran noir du
  launcher ou le helper peuvent rester la fenêtre active alors que le jeu est
  visible plein écran devant — la manette ne marche plus (Wine/XInput ne livre
  qu'à la fenêtre active) jusqu'à un clic ou un passage par l'overlay.
  `rendreFocus` (appelée par le balayage, `windowAdded` et `surActivation`) rend
  le focus au jeu plein écran même après `rendues[k]` (le verrou de 400 ms
  bloquait la reprise quand le popup se fermait plus tard) ; elle ne vole le
  focus qu'au launcher **caché derrière** le jeu plein écran — en fenêtre sur le
  bureau aussi (constaté 27/12) : `passeDevant` lit `stackingOrder`, un Alt-Tab
  volontaire ayant remonté le launcher devant le jeu est respecté — ou à une
  fenêtre du jeu **cachée** (hors `normalWindow`, `skipTaskbar` ou sans titre —
  un dialogue visible du jeu garde le focus) ;
  jamais à une app compagne. La reprise est tracée (`glauncher : focus rendu au
  jeu « … »` dans le journal KWin). Le garde-fou `MAX_AU_DESSUS` retire
  `keepAbove` sans marquer la fenêtre « rendue au bureau » si elle n'a jamais été
  devant, pour qu'elle puisse encore reprendre le focus après la fermeture du
  popup.
- **Filet `uncurtain` en fin de partie** : si le jeu meurt avant que le script
  n'ait rendu la main, `kwin::release` charge un dernier script (nom unique par
  relève : KWin renvoie `-1` pour un nom déjà pris) qui retire `keepAbove` de la
  fenêtre du launcher, puis le décharge. **L'ordre compte** : le script de
  surveillance est déchargé *avant* le nettoyage, sinon son minuteur (20 ms)
  reposait `keepAbove` juste après et le launcher restait au-dessus de tout
  jusqu'à la partie suivante. Les noms uniques datent du 22/11 : « KWin a refusé
  le script de nettoyage » à chaque partie après la première.
- **Un plein écran retiré reste retiré** : le script ne force chaque fenêtre que
  pendant ses 3 premières secondes (`JEUNE`, clé = `internalId`). Ensuite la
  fenêtre appartient à l'utilisateur : `F`/F11 ou l'overlay manette retirent le
  plein écran et un balayage toutes les 200 ms ne le remet pas (vérifié :
  `fs=false` toujours 4 s après la demande). Ne jamais réintroduire un forçage
  permanent : c'était la régression qui empêchait de sortir du plein écran en
  cours de partie.
- **Relève du script sans trou, et rarement** : le nouveau script est chargé
  avant que l'ancien soit déchargé (noms `glauncher-fullscreen-<pid>-<n>`), et
  le thread relit `game_pids` toutes les 100 ms les 6 premières secondes (puis
  1 s, puis 5 s). Il ne **recharge** que si un nouveau PID **a chargé
  `libX11`/`libwayland-client`** (`owns_display`, vérifié : `notepad.exe` oui,
  `wineserver` non) — seul un client d'affichage peut ouvrir une fenêtre. Wine
  forke en permanence : recharger à chaque fork repartait d'un état vierge et
  réimposait le plein écran retiré par l'utilisateur (constaté 18/11, 2 relèves
  au lieu de 8, `fs=false` toujours 40 s après la demande).
- **Nom de script unique par partie** : un launcher tué en pleine partie laisse
  son script dans KWin et KWin refuse un nom déjà pris (`loadScript` → `-1`,
  constaté 18/11 : plus aucun plein écran). Le nom porte le PID du launcher, le
  nom courant est noté dans `<cache>/kwin-fullscreen.name`, et `drop_stale_script`
  décharge celui de la session précédente.
- **Bascule de liste (vue, tri, filtre d'année)** : même principe que la page,
  en plus court — voile monté à **92 %** (`SWAP_PEAK`, `SWAP_RISE` 0,12 s,
  `SWAP_FALL` 0,18 s), le contenu est réordonné **au sommet** (`begin_swap` /
  `pending_swap` / `apply_swap`) quand il n'est plus lisible, puis le voile
  redescend. Jamais de noir complet : on ne change pas d'écran, on réordonne
  le même. Tri et filtre remettent la sélection et le défilement au début
  (`apply_swap`), la vue conserve la vignette courante. Tout passe par lui —
  `V`, menu « Menu », menu « Tri », menu « Année » —, sinon le
  changement apparaîtrait d'un coup. **La réindexation aussi** :
  `Message::Refreshed` compare les chemins de la nouvelle liste à ceux à
  l'écran (`meme_liste`) ; si elle change (paquet ajouté, disque branché ou
  retiré), le résultat attend le sommet du même voile (`Swap::Reload`,
  `pending_reload`) au lieu de se réordonner sous les yeux. La sélection et le
  défilement ne bougent pas (on ne remonte pas en haut parce qu'un disque est
  apparu), et un fondu déjà en cours n'en reçoit pas un second (le résultat
  est appliqué directement).
- **Fondu de la page d'un jeu** : fondu **enchaîné par le fond**, pas un
  passage au noir (jugé « trop agressif » le 20/11 — ça sautait au noir puis
  ressortait, sans montée). Deux rampes : montée `PAGE_FADE_RISE` (0,12 s),
  bascule au sommet, descente `PAGE_FADE_FALL` (0,20 s). La page n'entre ou ne
  sort de l'arbre **qu'au sommet** (`pending_page: PageStep::Open/Close`), quand
  le fond est opaque : aucun changement d'écran ne se voit. Même voile que le
  fondu du lancement (`veil_opacity = max(fade, page_fade)`), donc aucun enfant
  de plus dans la pile. Le minuteur des particules reste coupé (page ouverte),
  c'est le fondu lui-même qui demande les images (`animating`).
- **Menus et entrée en galerie** : fondu d'apparition par un voile noir
  **au-dessus** de la couche `menus` (`overlay_fade`, `FONDU_MENUS` 0,18 s à
  60 Hz), relancé quand `overlay_signature` change : ouverture d'un menu ou
  d'un prompt, entrée en galerie, menu qui en remplace un autre. iced 0.14 n'a
  pas d'opacité de sous-arbre : ce voile est le seul fondu global possible
  sans repeindre chaque couleur de panneau. Il existe **toujours** dans la
  pile (opacité nulle au repos), comme le voile de lancement. L'aperçu d'une
  photo et le panneau d'effacement en sont exclus à l'**entrée** : ils ont
  leur propre transition et un noir plein écran clignoterait pour rien.
- **Sortie de la galerie et de l'aperçu : fondu aussi** (demandé le
  01/12/2026 — sans lui, Rond basculait d'un coup sur la grille ou la liste).
  Même voile, sens inverse : `sortie_fade` monte de 0 à 1 en 0,18 s **sur la
  couche qu'on quitte**, et la fermeture n'a lieu qu'au **sommet**
  (`demander_sortie` / `fermer_sortie` : `Message::ApercuClose` et
  `Message::GalleryClose` ne retirent plus rien tout de suite). Lever le voile
  sur la couche déjà retirée aurait noirci la liste une image de plus. Au
  sommet, `sortie_fade` **et** `overlay_fade` repassent à 0 avec le retrait,
  donc la scène d'arrivée n'est jamais vue à travers un reste de noir.
  Pendant les 0,18 s, tous les autres messages sont ignorés sauf `Tick` (un
  second appui ne peut pas agir sur une couche en partance).
- **Visuels arrivés en retard sur une page ouverte** (héros, logo, cover) : un
  compteur par visuel (`page_hero`, `page_logo`, `page_cover`, 0,30 s —
  `PAGE_ASSET_SECONDS`), remis à 1 à l'ouverture si l'image est déjà là
  (`reset_page_assets`), sinon il monte quand elle arrive (`advance_asset`).
  Le héros fait grandir la bande de 0 à sa hauteur **et** apparaît en fondu ;
  logo et cover n'ont pas de place à réserver, seule leur opacité monte
  (`ease_reveal`, décélération quadratique). La place réservée suit la même
  progression, donc les tailles (`dispo`/`cover_h`/`ech`) se compriment
  doucement — mise en page par image assumée, 0,30 s, une seule page.
- **Fondu** : la fenêtre s'ouvre noire et apparaît en fondu (`fade = 1` au
  démarrage, cible 0). Au lancement, un voile noir monte en 0,9 s **par-dessus
  le launcher** (ne jamais court-circuiter la vue sur `running`, sinon le
  passage au noir est brutal) ; le jeu démarre quand l'écran est noir. Au
  retour du processus : la page du jeu se referme (on revient à la **liste**),
  fondu inverse, launcher et `gain_focus`.
- **`test.sh` = binaire release** : `target/debug` décodait chaque image ~90×
  plus lentement (83 ms pour une cover, 47 ms pour une miniature, mesuré) — la
  grille mettait 8 s à se remplir alors que la liste était déjà dessinée. Les
  caisses de décodage sont en plus optimisées en debug
  (`[profile.dev.package] image/png/zune-jpeg/fdeflate/miniz_oxide/flate2/
  image-webp = opt-level 3`), donc `cargo run` reste utilisable.
- **Démarrage (aucun accès aux dossiers de jeux avant la première image)** :
  `library::from_rows` ne lit que le **cache local** (`icon_cached`), jamais le
  voisinage d'un paquet : les 666 paquets × 6 `stat` réveillaient un disque
  externe endormi et repoussaient l'affichage de plusieurs secondes (8 s
  constaté). Le voisinage est lu par `assets::spawn` (thread « maintenant »
  pour les jeux à l'écran, balayage 40 ms ensuite), et `missing_assets`
  n'extrait l'icône du squashfs ni ne demande l'icône SteamGridDB qu'une fois
  ce slug scanné (`icon_scanned`) — sinon on téléchargeait des icônes pour des
  jeux qui en ont une à côté du paquet. Le veilleur inotify est posé **5 s
  après** (`watch::START_DELAY`) : sa pose récursive est un parcours complet du
  disque (269 000 accès mesurés), elle attendait la première image pour rien.
  Mesuré (release, `strace`) : 0 accès aux dossiers de jeux avant 300 ms ;
  repères dans le journal : « préparation en 56 ms », « premier rendu en
  104 ms ».
- **Scan rapide** : index SQLite (`<cache>/index.sqlite`), parcours parallèle,
  `scan_depth` (défaut 3) et `scan_skip` (préfixes Wine, `Content`…). Un dossier
  dont la mtime n'a pas bougé n'est ni relu ni `stat`é : ses paquets viennent de
  l'index. Mesuré 18/11 sur le disque externe t5 (646 paquets, 170 000 fichiers
  au total) : **285 s sans limite de profondeur → 37 ms froid / 16 ms chaud**.
  `--reindex` reconstruit l'index sans ouvrir de fenêtre.
- **Covers** : seuls les jeux **affichés** sont demandés à SteamGridDB (worker
  throttlé 250 ms) ; les visuels déjà en cache ne sont jamais redemandés et un
  échec réseau n'est pas réessayé dans la session (`cover_failed`). **Toutes
  les pages** de l'API publique sont lues (48 assets par page, le serveur
  plafonne à 48 même si on demande plus) et dans l'ordre **`score_desc`**,
  celui par défaut de la page du site : la première image par défaut est donc
  celle du haut de `/game/<id>/<type>` (vérifié sur `/game/5247686/grids`,
  grille 658845) ; auparavant une seule page de 24 était lue dans l'ordre
  `age_desc`, et le menu n'en gardait que 12 (`MAX_CHOICES` supprimé). La vue
  courante ne demande que **cover et icône** (`DEUX_TYPES`) : héros et logo ne
  servent qu'à la page, et les demander partout saturait le worker throttlé.
  La **page** d'un jeu demande les quatre types en **urgent** et ignore la file
  de fond. **`top()` ne lit que jusqu'au premier candidat** (`Client::first`,
  sans parcourir les pages suivantes), le menu gardant toutes les pages
  (`assets`, `Choices`). Pour un **grid**, `first()` exige un **portrait** :
  l'API classe parfois un large (920×430) en « grid » (jeu 5508876) — sans
  portrait c'est « introuvable », jamais un héros en guise de cover. Les demandes
  **abandonnées** par un remplacement de la voie de fond
  sont libérées (`art_requested`) : sans ça, un jeu traversé trop vite restait
  marqué « demandé » pour la session et ne recevait **plus jamais** ses images
  en revenant dessus (constaté 18/11, « les images de Cat Quest ne se
  téléchargent pas quand je suis devant eux »).
- **« Introuvable » 30 jours (`.miss`)** : écrit seulement quand le jeu est
  inconnu de SteamGridDB (autocomplétion vide). Un jeu **connu** dont l'API ne
  rend aucune image remonte une **erreur** (« aucune cover », session visiteur
  périmée derrière Cloudflare) : l'appelant reprend une session, et le jeu
  n'est pas condamné pour 30 jours (marqueurs posés à tort observés 18/11 sur
  des jeux qui ont bien une cover). L'API publique rend parfois une
  **page vide** (session visiteur périmée derrière Cloudflare) : `candidates_public`
  en reprend une et réessaie une fois, avec `Referer` — sinon un jeu, et son
  menu d'image, restait sans résultat. Le cache de visuels (`Artwork`) est mis
  à jour à chaque visuel reçu : il alimente les réindexations, donc sans ça un
  rescan repartait des fichiers lus au démarrage et faisait disparaître ce qui
  venait d'être téléchargé. La plage demandée est calculée sur la
  **position de défilement** (et non sur la page de la sélection), avec une
  rangée de marge : une rangée à moitié visible charge aussi ses covers.
- **Priorités du worker** (`covers::Queue`, `Mutex` + `Condvar`, deux voies) :
  la voie `urgent` (menu d'image, puis extraction locale d'icône) passe
  toujours devant ; la voie `visible` (covers de fond) est **remplacée** à
  chaque changement de vue — aller loin dans la liste télécharge ce qui est
  là-bas, pas la file accumulée depuis le début. Ouvrir le menu d'image
  **suspend** les covers de fond (la voie est vidée) ; à la fermeture (Échap,
  retour, ou image choisie) `resume_covers` relance la couverture de la vue
  courante. Un seul worker suffit donc, la seconde file dédiée au menu a
  disparu.
- **Année de sortie** : SteamGridDB la donne dans l'autocomplete
  (`data[0].release_date`, secondes Unix) des deux API. Requête **dédiée**
  (`Query::Year`, file `urgent`) à l'ouverture de la page quand la clé du jeu
  est absente de la table : un jeu dont les visuels sont déjà en cache ne fait sinon
  aucune requête, donc n'aurait jamais son année. Avec une identification, la
  date vient de la **fiche du jeu choisi** (`/api/v2/games/id/<id>` ou
  `/api/public/game/<id>`), pas du premier résultat.
  **Mémoire : `assets/years.txt`** — le dossier partagé (Syncthing), donc les
  années suivent les visuels chez un autre poste. `<clé>=1998` par ligne (la
  clé du jeu, comme les visuels : `8103-doom=2016`), trié ;
  `<clé>=` note « regardé, SGDB n'en donne pas », et **rien n'est jamais
  redemandé** (ni par l'interface, ni par `--update`), sauf demande explicite
  « Demander à SteamGridDB » du prompt de date. Écriture atomique en
  **fusion** (`covers::save_years` relit le disque avant d'écrire) : le mode
  `--update` et l'interface peuvent écrire en même temps. Une erreur réseau,
  elle, ne note rien (la question pourra être reposée).
  **Date à la main** : `Options ▸` → `Date de sortie…` ouvre un prompt
  pré-rempli (année connue), Entrée enregistre (1950-2100), vide efface la
  date, et « Demander à SteamGridDB » relance la requête. C'est le recours
  quand le jeu n'est pas dans SteamGridDB du tout (le cas de « Marsupilami 2 »).
  `--update` apprend les années de tous les jeux qui en manquent (une requête
  + 250 ms chacun, comptées dans `UpdateReport::years`) ; `--date` (avec
  `--update` ou seul) ne fait que ça, sans visuel (`covers::update_years`).
  Affichage : « Sorti en 1998 » **sous le titre** (information du jeu), le
  temps de jeu restant en dessous (information du joueur) — les mettre sur la
  même ligne faisait bizarre (demandé le 20/11).
  La conversion horodatage → année est une petite boucle depuis 1970
  (`year_from_unix`, testée aux réveillons et au 29 février) ; une date `0`
  vaut « inconnue », pas 1970.
- **Filtre d'année** : ligne « Année » du menu « Tri » (`T`/Carré), qui ouvre
  le menu « Année » — une ligne par année **connue**, avec son nombre de jeux,
  plus « Toutes les années ». Le filtre se combine avec le tri, les favoris et
  les filtres d'état (`apply_filter` → `filtre::matches`), se retient dans
  `state.txt` (`annee=1998`) et s'affiche dans la pastille de tri
  (« TRI A→Z · 1998 »). Il ne peut porter que sur les jeux dont l'année est
  connue : leur nombre grandit avec les pages ouvertes et les `--update`.
- **Portée de la bibliothèque** (ligne « Bibliothèque » du même menu « Tri ») :
  `Tous les jeux` → `Dossiers choisis` → `Disques scannés` → retour, à chaque
  `Croix` **sans refermer le menu** (on voit la valeur changer). Le filtre
  porte sur le **chemin** du paquet : `Dossiers choisis` = sous un
  `game_dirs`, `Disques scannés` = sous une racine de `extra_dirs` **et pas**
  sous un dossier choisi (un dossier de `config.toml` posé sur un disque
  externe reste « choisi »). Répond à « où est ce jeu ? » quand un disque
  branché ajoute 600 paquets à trois. Se retient dans `state.txt`
  (`portee=disques`) et se lit dans la pastille (« TRI A→Z · disques »).
  Couper `scan_disks` ramène la portée à `Tous` : « disques scannés » sans
  disque scanné n'a plus de sens.
- **Filtres d'état : couvertures et identification (29/12/2026)** — lignes du
  menu « Tri » (`SortMenuEntry::Cover`, `Identification`), cycle sur place à
  chaque `Croix`/Entrée sans refermer le menu, comme la portée, et cumulables
  avec année, portée, recherche, favoris, tri :
  - **Couvertures** (`CoverFilter`) : `toutes` (défaut) → `avec cover` → `sans
    cover` → retour. **Cover = visuel Grid présent** (`game.cover.is_some()`,
    fichier de `assets/grids/` chargé dans `Game`), pas la miniature dérivée
    ni le héros/logo/icône ; le sous-titre du menu et la pastille le disent
    (« avec/sans cover »). On ne sonde jamais SteamGridDB pour l'état : seule
    la table en mémoire est lue.
  - **Identification** (`IdentFilter`) : `tous` (défaut) → `non identifiés` →
    `identifiés` → `à la main` → retour. `non identifiés` = **aucune entrée
    retenue dans `assets/identities.txt`** pour le slug — les jeux marqués
    `absent` (`absents.txt`) ou `.miss` (par type de visuel) en font partie
    puisqu'ils n'ont pas d'identité ; `identifiés` = entrée présente (auto ou
    manuelle) ; `à la main` = présence dans `assets/manuals.txt`. Aucune
    requête SGDB n'est déclenchée par le filtre : les tables sont déjà
    chargées au démarrage et tenues à jour par les événements existants.
  - **Combinaison pure** : `apply_filter` construit `GameFacts` (nom, chemin,
    `has_cover`, année, `identified`, `manual`, favori) et `FilterCriteria`
    (recherche, année, portée, cover, identification, favoris, dossiers
    choisis/disques/partages/point de partage), puis appelle
    `filtre::matches` — la même fonction est testée seule sur toutes les
    combinaisons. La sélection passe par `filtre::selection_apres_filtre` :
    le jeu courant reste sélectionné s'il est encore visible, sinon le
    premier jeu visible (index 0, même liste vide) ; le total du pied de page
    compte `self.games`, donc grille, liste et mosaïque suivent toutes le même
    filtre.
  - **État et effacement** : `cover_filter`/`ident_filter` vivent dans `App`
    (mémoire de la session, **jamais** dans `state.txt`) et survivent aux
    changements de vue, de tri et de navigation ; la pastille TRI les affiche
    (« TRI A→Z · sans cover · non identifiés »). Dès qu'un filtre est actif
    (`filtres_actifs`), une ligne conditionnelle **« Effacer les filtres »**
    apparaît sous « Filtres » : elle remet année, cover, identification,
    recherche et portée à zéro (et sort d'un partage monté), referme le menu et
    annonce « filtres effacés ». Liste vide par filtre d'état :
    `filter_empty` renvoie vers cette ligne.
  - Une cover arrivée en fond ou une identification apprise réapplique le
    filtre si la liste est visible (`reapply_filtres_etat`) ; depuis une page
    ouverte, la réapplication attend sa fermeture (`PageStep::Close`).
- **Menu « Tri » construit sur une liste de lignes** (`SortMenuEntry` :
  `Sort`, `Year`, `Cover`, `Identification`, `Scope`, `ClearFilters`, `Clear`,
  `sort_menu_entries(historique_vide, filtres_actifs)`) et non sur des indices
  calculés : l'ancienne arithmétique (`SortBy::ALL.len()` + 1 pour
  « Effacer les derniers lancés ») se décalait dès qu'une ligne conditionnelle
  apparaissait. Les sections restent contiguës : Ordre (tris), Filtres
  (année, cover, identification, portée, effacement conditionnel), Historique
  (effacement des derniers lancés, conditionnel).
- **Page d'un jeu : moitié basse dimensionnée par l'écran.** La cover prend
  **72 % de la hauteur restante** sous la bande héros (bornée 300 à 520 px), et
  tout le bloc (logo, nom, temps de jeu, pastilles, marges, aide) suit
  le même facteur (`ech = cover_h / 308`, 1 à 1,7). Avant, ces dimensions
  étaient des pixels figés (205×308) : « encore trop petit » en 1080p (retour
  19/11). Sans héros, la bande ne réserve rien et le bloc se centre sur toute la
  page.
- **Description française sur la page d'un jeu** (27/12/2026) : récupérée
  **à la première ouverture** de la page (fil de fond, jamais l'UI bloquée),
  et aussi dès qu'un jeu est **identifié** ou qu'une cover arrive en fond
  (`Message::Identified`, `Message::Art` grid, `apply_identity`,
  `ResetAutoResult` → `request_description_for`), ainsi que par `--update`
  (`descriptions::update_all` après les visuels/années) et `--art`
  (`descriptions::ensure_game`) ; la description vit dans
  `assets/descriptions.txt` (partagé
  par Syncthing, même clé que `years.txt` ; les entrées promotionnelles sont
  ignorées à la lecture). **Panneau centré à la demande (29/12/2026)** :
  plus de carte latérale sur la page (cover et bloc titre/pastilles restent
  centrés et symétriques, cover jusqu'à 540 px, pastilles à taille pleine).
  La pastille **`Description`** (ajoutée à `page_actions` / `actions_page`
  seulement si une description française existe, donc jamais vide), le
  raccourci clavier `D` ou le bouton manette **Triangle/Y** (`PageAction::
  Description`, `Message::DescriptionOpen`) ouvrent `description_view` :
  voile sombre léger, carte centrée de largeur bornée par
  `description_geometrie` (~70 % de l'écran, max 880 px, hauteur max 75 %,
  coins arrondis `desc_card_style`), en-tête nom du jeu + « Description » +
  bouton `Fermer`, texte 15,5 px interligne 1,5 en colonne ~65-75 caractères
  (620 px max). Apparition et sortie en **fondu** par le mécanisme existant
  (`overlay_fade` / `FONDU_MENUS`, 0,18 s ; `Sortie::Description` et
  `sortie_fade` pour la fermeture, la carte monte de `DESCRIPTION_MONTEE` 12 px
  pendant le fondu) ; aucun recalcul par image une fois ouvert. Défilement :
  flèches/stick (`DESCRIPTION_PAS` 72 px), Page haut/bas ou L1/R1
  (`description_pas_page`), molette/glisser, scrollbar masquée
  (`Scrollbar::hidden()`) ; si le texte déborde, il **défile tout seul**
  (pause en haut, descente lente, pause en bas, retour en haut avec easing
  cubique — `desc_auto_offset`, `DescScrolled { offset, max }`) et un
  défilement manuel met l'auto en pause (`desc_auto_pause`) jusqu'à la
  réouverture. Fermeture : `Échap`, `B/Rond`, clic hors de la carte ou bouton
  `Fermer` (`Message::DescriptionClose`), la page garde sa sélection et son
  état. Sans description, aucune pastille et rien ne change. Banc :
  `GLAUNCHER_PAGE_DEMO=<n>` + `GLAUNCHER_DESCRIPTION_DEMO=1`. Tests purs :
  `page_actions_description_conditionnelle`,
  `description_geometrie_et_defilement_bornes`. Une description existante se
  refait par **Options ▸ Rafraîchir la description**.
  **`glauncher --descriptions`** amorce tout
  le cache sans ouvrir chaque page : `descriptions::update_all` saute les clés
  déjà décrites (dédupliquées par clé de jeu), interroge Steam/Wikipédia avec
  4 workers parallèles, et le fil principal écrit `descriptions.txt` en fusion
  et complète `years.txt` quand Steam donne une année encore inconnue. Les
  requêtes passent par `get_json` avec un **pacing par hôte** (`STEAM` 300 ms,
  `WIKIPEDIA` 1500 ms) et **retry/backoff exponentiel** (5 essais, 0,5→8 s) sur
  429/5xx/réponse vide ; un 429 **Wikipédia** active le disjoncteur
  `WIKIPEDIA_KO` (plus aucune requête wiki pendant le run, 60 s de pause) et
  un 429 Steam met l'hôte en pause pour tous les workers (5 s × essai).
  `--descriptions-steam` ne fait que la passe Steam (sans Wikipédia) pour
  amorcer sans se faire limiter ; Steam accepte aussi les éditions du même
  titre (`suffixe_edition` : GOTY, Deluxe, Remastered…), jamais un titre
  différent qui commence pareil. `storesearch` est interrogé en **anglais**
  d'abord (les titres SteamGridDB sont anglais ; en français Steam renvoie le
  titre localisé, ex. « LEGO® Batman™ : L'Héritage du Chevalier Noir ») puis en
  français en repli ; `appdetails` reste en français. Un titre ajouté à
  `identities.txt` après la fabrication d'une liste de dummies n'est pas
  traité par une passe sur cette liste : refaire la liste avec toutes les
  clés courantes.
- **Jeu en cours publié pour l'overlay manette** : tant qu'un jeu tourne,
  `<cache>/running.txt` porte `slug=`, `nom=` (nom affiché du paquet), `pids=`,
  puis `logo=` et `icone=` — chemins absolus, **seulement s'ils existent**
  (`assets/logos/<clé>.png` ; icône : `assets/icons/<clé>.png` d'abord —
  c'est là qu'arrive une icône choisie, et `assets/` est partagé par Syncthing
  entre postes —, puis l'icône extraite du paquet, en PNG). C'est ce que lit `gpad` pour afficher le logo du jeu
  au-dessus de l'en-tête et remplacer le nom/icône de la fenêtre : le lien est
  le **PID** de la fenêtre active, jamais sa classe (détail →
  `src/gablue-pad/gpad/AGENTS.md`). Le fichier est réécrit quand la liste des
  PID change (Wine forke), en écriture atomique, et retiré à la fin du jeu s'il
  est encore le nôtre.
- **Une seule partie à la fois en session console** (07/12/2026) : avant de
  lancer, `launch::autre_partie` relit ce même `running.txt` et refuse si un
  **autre** slug a encore un PID vivant — deux jeux ouverts se disputent la
  manette et le son, et l'overlay ne suit qu'un jeu. Le refus est un message
  dans le pied de page (jamais un échec muet), et un fichier dont les PID sont
  morts (lanceur planté) ne bloque rien. **Au bureau, aucune garde** : y lancer
  un jeu en fenêtre pendant qu'un autre tourne est un usage légitime. Les jeux
  **Steam** y participent par `gablue-steam-run` (`/usr/bin`, à poser dans les
  options de lancement Steam : `gablue-steam-run --nom "Titre" -- %command%`),
  qui écrit le même fichier avec `slug=steam-<nom>` — préfixe volontaire, pour
  qu'une copie Steam et un `.wgp` du même titre ne se confondent pas.
- **Poids du cache `assets/` : tout visuel est réécrit à une taille cible**
  (`covers::cible`, appliquée par `save` et par `--art`). SteamGridDB sert les
  héros en **3840×1240** (jusqu'à 12 Mo) et les grilles en 1024×1536 : cibles =
  héros **1920 px de large en JPEG q88**, grilles **600×900 en JPEG**, logos
  **1000 px en PNG**, icônes **256 px en PNG** (PNG obligatoire pour les deux
  derniers : l'overlay `gpad` ne décode que le PNG, et il faut l'alpha). Mesuré
  le 19/11 sur un cache réel : **438 Mo → 110 Mo** (411 fichiers réécrits,
  405 Mo → 77 Mo), en 15 s. Un fichier déjà au format et à la taille cibles
  n'est **jamais** réécrit (un JPEG ré-encodé perdrait de la qualité à chaque
  passe) — les dimensions se lisent dans l'en-tête (`ImageReader::into_dimensions`),
  pas en décodant l'image. `--shrink` applique la même règle au cache existant
  et supprime la vignette des grilles converties (elle est refaite).
- **`--update` télécharge en parallèle (27/12/2026)** : `covers::update_all`
  résout d'abord identifications et années dans le fil principal, puis lance
  **`UPDATE_WORKERS` = 3** workers (chacun sa session visiteur SGDB, `THROTTLE`
  de 250 ms après chaque visuel), dédupliqués par `(type, clé)` pour qu'un jeu
  partagé par deux paquets ne soit écrit qu'une fois ; les événements
  (téléchargé / introuvable / échec) reviennent au fil principal qui tient le
  rapport et les compteurs. Les écritures restent atomiques (`save`).
- **`--art <paquet>` : les visuels d'un SEUL paquet, pour gwine/lgplaunch.**
  Lancé en fond par les deux lanceurs quand un `.wgp`/`.lgp` n'est pas passé par
  le launcher, il écrit dans le cache le logo et l'icône **manquants**
  (`covers::fetch_game`) : icône du paquet (`.icon.png` du squashfs) avant celle
  de SteamGridDB, un visuel déjà là n'est jamais redemandé, un `.miss` récent
  n'est pas réessayé, et tout est **ré-encodé en PNG** — `gpad` ne décode que le
  PNG, un logo en JPEG du cache serait invisible. Pas de fenêtre, pas d'index,
  pas de scan : deux requêtes au plus. `gpad` relit le cache une fois par
  seconde, donc le logo apparaît tout seul après le téléchargement. Comme
  `--update`, il **retient l'identification** qu'il résout (fichier partagé,
  visuels déjà là renommés vers la clé du jeu) : c'est ce qui fait converger un
  cache existant, lancé depuis `gwine`/`lgplaunch` sans passer par le launcher.
- **Page d'un jeu** : un clic sur une vignette déjà sélectionnée, ou Entrée/A,
  l'ouvre : héros en bande (largeur **explicite**, `ContentFit::Cover`), logo,
  cover, nom, **année de sortie** (sous le titre) et temps de jeu, puis les
  pastilles `Jouer`, `☆ Favori`, `Options ▸` (renommée le 20/11 : le menu ne
  contient plus seulement des images), **`Description`** quand le jeu a une
  description française (raccourci `D` au clavier, Triangle/Y à la manette,
  glyphe et pastille de touche affichés ; panneau centré, voir *Description
  française*) et **`Galerie`** quand le jeu a au moins une capture ou une
  vidéo (voir *Galerie*). Les actions sont **dynamiques**
  (`App::page_actions` → `actions_page`) : `PageNav`, `PageChoose` et les
  flèches bornent sur cette liste, jamais sur les trois actions de base —
  sinon la manette n'atteignait pas « Galerie » (signalé le 24/11). **Ni chemin du paquet, ni état des visuels** (`Grid ✓ · Héros …`) :
  retiré le 20/11, la page doit rester une affiche, pas une fiche technique.
  Échap/B referme et rend la liste avec la
  sélection et le défilement intacts. **Sans héros, aucune bande n'est
  réservée** : le bloc du bas se centre sur la page (une bande grise vide
  faisait pauvre, retour 18/11). La page vient **par-dessus la liste** dans une
  couche de profondeur **constante** (voir « Couche d'affichage »).
- **Options réunies** : `Options ▸` ouvre un menu — Grid, Héros, Logo, Icône
  (`✓` = déjà là), `Identifier le jeu…` (ou `Revérifier sur SteamGridDB` quand
  la marque « introuvable » est fraîche, suivi de `Revenir à l'identification
  auto` **seulement** si le jeu est identifié à la main), `Date de sortie…`
  (année connue en bout de ligne), `Mettre à jour les visuels` **seulement si
  le jeu est déjà identifié**, `Rafraîchir la description`, et `Copier le
  jeu…` pour un jeu hors des dossiers choisis seulement (voir *Copier un
  paquet*) — **suivies des options de lancement du jeu** (voir ci-dessous).
  **Mettre à jour les visuels** : une seule confirmation pour les quatre types
  (si des visuels existent), puis oublie les fichiers/marqueurs et redemande à
  SteamGridDB le **premier** de chaque liste (`Query::Auto` → `client.top` :
  cover, héros, logo, icône) ; l'icône SteamGridDB remplace celle du paquet
  (`picked`). Une ligne mène au menu d'images du
  type choisi. **Raccourci `O`** (29/12/2026) : depuis la bibliothèque il ouvre la page du
  jeu sélectionné puis ce menu directement ; depuis la page d'un jeu il ouvre
  le menu par-dessus, sans perdre la page. Le menu des vues propose aussi une
  ligne « Options du jeu… » avec le rappel `O` (et « Réglages… » avec `F2`).
  À la manette, le chemin reste le bouton `Options ▸` de la page (les mêmes
  entrées, y compris « Options du jeu… » dans le menu des vues). Le menu est
  **groupé par thème** avec en-têtes non sélectionnables (`art_menu_section` :
  Visuels, Identification, Fiche et données, Copie, Lancement) et séparateurs ;
  les indices de navigation restent ceux des seules entrées réelles. Le menu
  d'image
  propose **tous** les candidats SGDB **dans l'ordre du site** (`score_desc`,
  toutes pages confondues, sans plafond — la 1re proposition est la 1re image
  de la page steamgriddb.com du jeu), vignettes aux proportions
  du type (grid 148×222, héros/logo 208×117, icône 120×120) ; Entrée/A
  enregistre **et referme le menu tout de suite** (le téléchargement continue en
  fond, pied de page « application de l'image… » ; `picked` garde la trace du
  choix pour le remplacement d'icône). Les vignettes se téléchargent une à une
  sur le fil de fond ; fermer le menu ou choisir une image incrémente
  `covers::cancel_choices` pour couper la file restante (des centaines
  d'assets ne doivent pas retarder le choix urgent). Un **clic** sur une vignette vaut ce
  choix immédiatement (`Message::PickerChoose` → `PickerPick`) : avant, il ne
  faisait que mettre la case en évidence et le menu restait ouvert, alors que le
  reste de l'interface valide au premier clic (signalé 19/11). Le menu s'ouvre **tout de suite** : la
  liste des propositions arrive vide de vignettes (`CoverEvent::Choices`) et une
  case de la bonne taille est dessinée pour chacune ; chaque vignette
  téléchargée la remplit aussitôt (`CoverEvent::Choice`, identifiée par son
  `url`). Avant, le worker téléchargeait toutes les vignettes **avant** d'émettre
  quoi que ce soit : plusieurs secondes devant un menu vide (signalé 19/11).
  Les vignettes sont décodées **une seule fois** (`Picker::thumbs`, un
  `Option<Handle>` par proposition) : un `Handle::from_bytes` construit dans la
  vue faisait redécoder les 24 PNG à chaque rendu — menu poussif et images qui
  clignotent (constaté 18/11). **Grilles : portrait seulement** (`candidates(assets, kind)` écarte
  les carrés et les formats larges) — le type `grid` de l'API publique mélange
  600×900, 512×512, 1024×1024 et 920×430, d'où l'impression de « pas que des
  grilles » dans le menu (constaté 18/11) ; si rien ne reste en portrait, tout
  est rendu plutôt que d'afficher un menu vide. L'image choisie est écrite dans `assets/<type>/<clé>`, un
  `<slug>.choice` garde l'URL ; comme un visuel présent n'est plus redemandé,
  **le choix est permanent**. Une image choisie et le marqueur vivent dans deux
  dossiers différents : le **fichier** dans `assets/` (partagé entre postes, donc
  un choix fait ailleurs gagne, y compris pour les icônes puisque
  `assets/icons/` passe avant `pack-icons/`), le marqueur `.choice` dans
  `marks/` (propre à la machine : `.miss` ne doit jamais être synchronisé). Pour les icônes, l'icône du paquet est proposée
  **en tête** du menu (`file://`), donc sélectionnable même après un choix
  distant.
- **Image perso** : « Choisir un fichier… » (bouton du menu d'images, `F` au
  clavier ou Carré/X à la manette) ouvre le sélecteur maison en mode fichier
  filtré sur les images (`src/chooser.rs`, voir la section dédiée ; disponible
  aussi en session console) et prend une image locale à la place de
  SteamGridDB. Elle est
  **adaptée au type** avant écriture (`covers::adapter`, pas `normaliser`) :
  recadrée au centre et remplie exactement — grid 600×900, héros 1920×620,
  icône 256×256 — parce qu'une photo 16:9 posée en cover laisserait deux bandes
  dans la vignette. Le **logo** n'est jamais recadré (un logo rogné perd son
  texte) : seulement réduit à 1000 px de large, ratio conservé. L'image écrite
  reçoit un marqueur `.choice` avec son `file://` : elle fait foi et n'est
  jamais remplacée automatiquement. Formats acceptés : ceux que le décodeur
  connaît (png, jpg, webp) ; une image illisible est annoncée en pied de page
  et ne touche pas au visuel en place.
- **Identification d'un jeu** : « Identifier le jeu… » (menu `Options ▸`, ou
  le bouton du même nom dans le menu d'images) ouvre un prompt pré-rempli
  **et présélectionné** avec l'identification courante ou le nom du paquet.
  Entrée cherche, puis une **liste** des jeux que SteamGridDB propose (nom et
  année) s'ouvre : Entrée/A retient le jeu, `R` corrige le nom, Échap annule.
  La liste **défile avec la sélection** (flèches/manette) par `snap_to`
  (`IDENTIFY_SCROLL`), même mécanique que le menu d'images : sur une longue
  liste, la sélection ne sort plus du panneau (signalé le 27/12/2026).
  C'est la réponse au jeu mal reconnu : « Marsupilami 2 Salsa Palombia » tombait
  sur « Marsupilami: Hoobadventure », d'où une cover, une icône et une date
  d'un autre jeu (constaté 20/11). Le choix est écrit dans
  **`assets/identities.txt`** (`slug=<id>TAB<nom>`, fusion à l'écriture,
  temporaire + renommage) : c'est le dossier **partagé par Syncthing**, donc
  les copains et les autres postes téléchargent les visuels du MÊME jeu — et
  c'est cette identification qui **nomme** les fichiers (`<id>-<nom>`, voir
  *Nom des visuels*). Le slug est aussi noté dans **`assets/manuals.txt`**
  (`covers::mark_manual`, un slug par ligne, fusion + écriture atomique) :
  c'est ce marqueur qui fait remplacer le nom du paquet par le nom SteamGridDB
  à l'écran, y compris au démarrage et via Syncthing, sans renommer les
  identifications automatiques. `oublier_disparus` le nettoie comme
  `identities.txt`.
  **Retour à l'auto (transactionnel)** : la ligne conditionnelle
  `Revenir à l'identification auto` ouvre une confirmation « Annuler » par
  défaut ; « Remettre en auto » envoie `Query::ResetAuto` (recherche du
  premier résultat de l'autocomplete sur le **nom du paquet**, sans toucher
  aux fichiers). Si aucun jeu n'est trouvé ou erreur réseau : rien n'est
  modifié (identification manuelle, nom SteamGridDB et visuels conservés,
  message dans le pied de page). Si un jeu est trouvé : retrait de
  `manuals.txt`, remplacement de l'identité dans `identities.txt` par ce jeu,
  nom d'affichage restauré au nom du paquet (`renommer_jeu`), puis
  `replace_art` efface les visuels de l'ancienne clé et redemande les quatre
  types automatiques (si l'auto retombe sur le même id, les visuels sont
  conservés). `reset_auto_attente` ignore une réponse arrivée après un autre
  choix manuel entre-temps. Les
  requêtes `Auto`/`Choices`/`Year` portent alors l'`id` et court-circuitent la
  recherche par nom (y compris `--update`, `--date` et `--art`). Choisir une
  identification **oublie les visuels de l'ancien jeu** (`covers::forget` :
  fichiers des quatre types **sous l'ancienne clé**, `.choice` et `.miss` de
  la machine, handles en mémoire, miniature) puis redemande les quatre en fond
  sous la nouvelle clé ; l'icône du paquet,
  correcte par définition, est relue du cache. **Mais si le paquet a déjà des
  visuels, on demande d'abord** (`covers::has_art` → question « Remplacer les
  visuels ? », « Non, garder » sélectionné par défaut) : les écraser d'office
  jetait des images choisies à la main (demandé le 20/11). « Oui » appelle
  `replace_art` (l'oubli + la redemande ci-dessus) ; « Non » garde tout et
  l'identification est quand même retenue. Le prompt est un champ de saisie :
  en session console `clavier_console` ouvre le clavier virtuel de l'overlay
  (`gpad-clavier`) ; au bureau, la manette ne peut qu'annuler. La recherche
  par nom, elle, ouvrable à la manette par `Start ▸ Rechercher…`, utilise son
  clavier virtuel intégré (`clavier_virtuel_view`).
  **Liste vide** : quand la recherche ne rend aucun jeu, A/Croix (ou un clic
  sur « Corriger le nom ») rouvre le prompt au lieu de ne rien faire — `R`
  reste le raccourci clavier, mais n'existe pas à la manette. Ouvrir le prompt
  depuis le menu d'images referme ce menu et annule ses vignettes
  (`covers::cancel_choices`) : la recherche d'identification est urgente et ne
  doit pas attendre des centaines de vignettes.
  **Jeu absent de SteamGridDB** : une recherche qui ne rend aucun jeu écrit une
  marque **datée** dans `assets/absents.txt`
  (`slug<TAB>verifie=AAAA-MM-JJ<TAB>requete=nom`). Ce n'est pas une affirmation
  sur le monde mais sur le dernier essai : la marque **expire au bout de 30
  jours** (`absent_frais`, date **locale** du poste : comparer à UTC faisait
  expirer une marque du jour entre 23 h et minuit, constaté au banc le 23/11),
  se lève dès qu'une identification, une recherche fructueuse ou une image
  choisie à la main la contredit, et s'affiche dans
  `Options` (« Introuvable sur SteamGridDB · vérifié le … »). `Croix` sur la
  ligne (alors libellée **Revérifier sur SteamGridDB**) lève la marque, oublie
  les `.miss` du jeu et relance la recherche **immédiatement** ; une marque
  fraîche évite simplement de redemander à chaque démarrage. Le filet de
  sécurité pour ces jeux est l'identification manuelle (autre nom SteamGridDB)
  ou une image perso ; les anciens marqueurs `.alias` restent respectés
  (`covers::est_alias`) mais la liste d'alias a été retirée du menu Options.
- **Favoris** : `F` sur la page (ou View/Share) bascule l'étoile. Les slugs sont
  écrits dans `<cache>/favorites.txt` (trié, un par ligne, écriture
  temporaire + rename) — c'est la seule mémoire, un jeu momentanément absent
  garde son étoile. La vignette porte une étoile (PNG embarqué
  `assets/star.png`, source `assets/star.svg` : le caractère `★` tombait sur un
  glyphe de repli minuscule). C'est une étoile **jaune façon Mario**, deux yeux
  noirs, contour sombre pour rester lisible sur une cover claire — dessinée pour
  être affichée en **14 à 16 px**, donc formes épaisses : les yeux se réduisent à
  une tache sombre à cette taille, c'est le contour et le jaune qui portent la
  lecture. Les favoris sont un **tri** (`T`/Carré, menu « Tri » → Favoris) :
  la même grille, filtrée, en-tête « N favoris » et liste vide expliquée.
  Ce n'est plus une vue (retirée du menu des vues le 20/11).
- **Animations** : fondu au noir de 0,9 s avant le lancement (le jeu démarre
  quand l'écran est noir), retour en fondu à la fin du jeu ; défilement animé
  vers la sélection. Tout est piloté au temps (dt), pas par image, et
  l'abonnement `window::frames()` n'existe que pendant une animation.
- **Typographie des titres de grille (29/12/2026)** : lisibilité demandée —
  les titres sous les vignettes étaient à 17/15,5 px en `MUTED` (0,48) et se
  lisaient mal sur `BG`. Taille désormais **proportionnelle à la case**
  (`card_title_size(cell)` = `cell × 0,095`, bornée 18 à 30 px : ~21,5 px en
  720p avec 5-6 colonnes, ~27,7 px en 1080p), donc elle suit le zoom et les
  trois crans de la vue liste restent intacts (15/18/21 px). Graisse **Bold**
  (`TITLE_FONT`, `font::Weight::Bold`) partagée grille/liste ; couleurs
  `TITLE_IDLE` (0,80, 0,84, 0,93 — bien plus clair que `MUTED`) et
  `TITLE_SELECTED` (0,98, 0,99, 1,0) : la sélection reste distincte (blanc plus
  pur + cadre + fond teinté) sans jamais devenir moins lisible. La hauteur
  réservée sous la cover suit la police (`card_caption(cell)` = `TITLE_GAP`
  6 px + `ceil(taille × 1,3)`), utilisée par `row_height`, `rects_in`,
  `caption_middle` (respiration/zoom/cadre canvas) et les `Pose` de la carte :
  aucun débordement sur la rangée suivante, aucun saut au zoom/survol. Les
  noms longs restent sur une ligne : le jeu sélectionné défile (`Marquee`,
  `Wrapping::None`), les autres sont tronqués avec ellipse par `short` sur un
  budget `title_budget` à 0,64 em par caractère (gras) ; le sous-titre du
  sample sans cover garde son nom au-dessus de la vignette. La vue liste
  applique les mêmes couleurs et la même graisse (sans refonte), la mosaïque
  n'a toujours pas de titre. Vérifié sur captures réelles headless (gamescope
  + `test-reel.py`, 1280×720 et 1920×1080, avec cover, icône et placeholder,
  avant/après) ; test pur `titres_grille_proportionnels_et_hauteur_reservee`.
- **Titre trop long = défilement continu** : la vignette sélectionnée affiche
  le nom **entier** et le fait défiler quand il ne tient pas. Une pause de
  1,2 s (on lit le début), puis défilement **sans fin** vers la gauche à
  34 px/s : la fin sort, un blanc de `GAP` (48 px) passe, et le **début revient
  par la droite** — le texte ne remonte jamais en arrière (demandé le 22/11 ;
  l'ancien aller-retour avec pause à chaque bout est abandonné). Deux
  exemplaires du nom sont dessinés, espacés de `largeur + GAP` (`travel` donne
  l'avance modulo cette période ; le second n'est dessiné que s'il touche la
  bande). Les autres vignettes restent tronquées avec une ellipse (`short`) :
  animer toute la grille coûterait une mise en forme de texte par vignette et
  par image. Le widget `Marquee` (`src/marquee.rs`) met le texte en page à sa
  largeur **naturelle** (limite infinie) puis le recadre (`with_layer`) : un
  titre long ne peut ni élargir la vignette ni empiéter sur la voisine.
  **Piège mesuré le 22/11** : `with_layer(bande)` + `with_transformation(dx)`
  applique `dx` une **seconde** fois au cadrage du texte (iced multiplie le
  `viewport` reçu par la transformation courante, `iced_wgpu::text`) — la bande
  rétrécissait à mesure que le texte défilait, d'où « du vide à la place de la
  fin du nom ». On passe donc au contenu une bande décalée de `−dx` : le
  cadrage effectif reste la bande. L'horloge (`title_elapsed`) vient de
  `App::tick` et repart à zéro quand la sélection change ; elle ne tourne que si
  le nom dépasse le budget de caractères de la vignette (`App::title_budget`,
  volontairement pessimiste), donc aucune image demandée au repos.
- **Deux roues de chargement libellées** : `src/spinner.rs`, neuf points sur
  un cercle dans le **coin bas droit**, à gauche des icônes d'état (aucun
  contrôle n'y vit, grille comme page ; elles étaient en haut à droite jusqu'au
  24/11, où le coin bas droit a été demandé pour tout regrouper). Deux
  indicateurs côte à côte, chacun avec son libellé à droite de sa roue :
  **« Visuels »** pendant un téléchargement SteamGridDB
  (`covers::busy()`), **« Scan »** pendant une réindexation (`refreshing`,
  scan des dossiers ou d'un disque branché). Éteint, un indicateur ne dessine
  rien mais garde sa place (forme d'arbre constante) ; les deux tournent sur
  la même horloge (`App::spin`, un demi-tour de décalage pour la seconde).
  Trois pièges, tous constatés le 20/11 :
  - **emplacement permanent** dans la pile racine de `view` : un enfant
    conditionnel y recrée le sous-arbre, donc la zone défilante, et la liste
    remonte en haut à chaque téléchargement. Le canvas est toujours là,
    `visible` ne décide que du dessin ;
  - **coordonnées RELATIVES** dans un `canvas` : `Canvas::draw` translate déjà
    le renderer de `bounds.x/y` avant d'appeler `Program::draw`. Dessiner à
    `bounds.center()` (position absolue) place la figure deux fois trop loin,
    donc hors de l'écran — la roue ne s'affichait jamais pour cette raison
    (constaté 20/11). Utiliser `bounds.width/height * 0.5`, comme
    `sparkles` ;
  - **réveil explicite** : le worker de visuels appelle `covers::wake_with` au
    DÉBUT de chaque requête (`Message::Activity`), sinon l'interface ne se
    redessine qu'à la fin du téléchargement et la roue n'apparaît jamais —
    `covers::busy()` (compteur de requêtes + fenêtre de 700 ms après la
    dernière) ne suffit pas à lui seul, faute de message pour relancer la vue.
  `animating()` la prend en compte : sans ça, plus aucune image ne serait
  demandée et la roue resterait figée. La roue ne reflète que ce qu'on regarde :
  **la file de fond est en pause tant qu'une page est ouverte** (`OpenPage` →
  `queue.pause(true)`, fermeture → `resume_covers`), sinon elle tournait pour
  les covers de la liste qu'on ne voyait plus (constaté 20/11). Les visuels de
  la page passent par la file `urgent`, que la pause ne touche pas.
  `resume_covers` rend demandables les clés jetées par la pause (`visible_covers`
  → `art_requested`), sinon ces jeux restaient marqués « demandés » pour toute
  la session (le même piège existait en refermant le menu d'images).
- **Poussière d'étoiles** (`sparkles = true`, défaut) : `src/sparkles.rs`, un
  `canvas` transparent posé **au-dessus de la liste**. La page d'un jeu est
  opaque : elle a sa **propre copie** des particules (`page_dust`, au-dessus de
  la page et sous le voile/menus, demandé le 20/11 — les étoiles bougent sur la
  page comme dans la liste). Une seule des deux copies est dessinée à la fois.
  Les particules sont des **fonctions pures du temps** (graine par numéro, aucun
  état stocké, aucune allocation par image) : poussière fine, étoiles
  moyennes, grands halos pâles, dérive + scintillement `sin³`, parallaxe au
  défilement (10-18 %). **Coût = la fréquence** : dans iced tout message
  provoque une reconstruction de la vue *et* une image complète (pas de
  redessin partiel), donc un minuteur propre à **20 Hz** (`FRAME_MS`) envoyé
  par le bus, et **coupé** (`sparkles::set_running`, recalculé à chaque
  `subscription()`) dès que la scène ne peut pas être vue : fenêtre sans
  focus, menu, prompt, écran noir (`fade >= 0.999`), et pendant un
  lancement (`to_launch`). La page ouverte ne coupe plus le minuteur (c'est un
  écran regardé). Ne jamais le brancher sur `window::frames()` :
  60 Hz inutiles **pour la poussière** (la respiration, elle, en a besoin :
  voir sa puce — une seule horloge tourne à la fois). Réglages sans recompiler :
  `GLAUNCHER_FX_MS` (16-200, intervalle) et `GLAUNCHER_FX_DEBUG=1` (ms par
  image) ; `sparkles = false` coupe tout (aucun fil lancé).
  **Sonde de fluidité** `GLAUNCHER_ANIM_DEBUG=1` : `App::tick` journalise
  l'intervalle RÉEL entre deux images pendant un fondu (`image 8 ms (fade …)`)
  — c'est ce qui distingue « l'animation rame » de « le compositeur/l'échelle
  fait scintiller le texte » (22/11 : 8-9 ms constants à 120 Hz, donc rien à
  corriger dans la boucle).
- **Hyperespace au lancement** : pendant le voile noir (0,9 s), chaque
  particule est poussée vers l'extérieur depuis le centre (`fade²`, traînée
  `95 px`, opacité `1 + 2.8 × fade`) et le même calcul joué à l'envers les
  ramène au retour du jeu. Il est **piloté par `fade` seul**, donc il avance à
  la cadence du fondu (`window::frames`, 60 Hz) sans le minuteur des
  particules. On lance les jeux depuis leur **page** (« Jouer ») : la page est
  opaque au-dessus de la poussière, d'où la couche `page_dust` — une seconde
  copie des particules **au-dessus de la page et sous le voile**, qui porte
  aussi les étoiles au repos et les fait filer pendant le fondu. Sans elle
  l'effet ne se voyait jamais (constaté 20/11).
- **Plongée de la page au lancement** : en plus de l'hyperespace, la page
  ouverte **grossit** de 6 % (`PAGE_DIVE`) pendant que le voile monte, comme si
  on entrait dans l'écran. `Pose` (`src/pose.rs`) applique une vraie
  `Transformation` au rendu (texte ré-rasterisé à la taille voulue), sans
  toucher à la mise en page ; à l'échelle 1 le widget se dessine normalement.
  Un **agrandissement** et non un recul : un contenu qui rétrécit laissait voir
  son bord au milieu du noir (jugé moche le 20/11). Échelle **continue** :
  une quantification à 0,5 % donnait 12 paliers, donc des à-coups de quelques
  pixels (jugé saccadé le 20/11). Le texte y est re-rasterisé à chaque taille
  (la cadence, elle, est régulière : 8-9 ms par image, mesuré à 120 Hz) — un
  léger tremblement assumé le 22/11, gardé tel quel ; la respiration, elle, ne
  transforme plus son titre (voir sa puce). Ne pas l'étendre à d'autres
  éléments.
- **Retour d'un jeu** : chaque vignette revient **de son côté de l'écran**,
  en dézoomant, titre compris (`App::comeback` + `Pose` par carte).
  `RETURN_SPREAD` règle la distance parcourue (55 % de la largeur),
  `RETURN_ZOOM` le grossissement de départ (10 %), `RETURN_STAGGER` le retard
  des vignettes du centre (45 %) : les bords partent de plus loin et se posent
  les derniers. `RETURN_END` (15 %) les fait se poser **avant** la fin du fondu :
  sans ça, l'ultime image où la carte cesse d'être transformée sautait de
  quelques pixels. Armé par `Message::Launched`, désarmé à `fade = 0` — jamais au
  démarrage du launcher. Pendant le retour, le canvas **s'efface**
  (`breathing()` rend `None`) : la carte revient déjà transformée, un cadre
  resté à la position de repos suivrait mal.
- **Forme de l'arbre constante à la racine** : ne JAMAIS ajouter ni retirer un
  enfant conditionnel de la pile racine (`view`) pendant l'usage. Un changement
  de forme (même un `stack![…, extra]` ajouté par-dessus) fait RECRÉER le
  sous-arbre, donc la zone défilante : la liste remonte tout en haut, et la
  première interaction restaure la position (`scroll_to`), ce qui se lit comme
  un saut puis un retour (constaté 20/11 avec une roue de chargement affichée
  pendant les téléchargements — retirée pour ça). La page, elle, entre et sort
  de l'arbre à dessein, mais **seulement au sommet du fondu** (`pending_page`),
  quand aucun état de défilement ne compte plus.
- **`Pose`, pas `iced::widget::float`** : `float` transforme son contenu mais le
  dessine en **surcouche**, donc au-dessus de toute la pile — voile noir
  compris : les vignettes seraient visibles pendant l'écran noir et la page
  resterait affichée par-dessus le fondu (constaté à la lecture d'`iced_runtime`,
  20/11). `Pose` est le même enrobage (mêmes dimensions, même `layout`) mais
  applique la transformation **dans l'arbre**, avec `Renderer::with_transformation` :
  ordre des couches conservé et découpage de la zone défilante respecté.
  `Pose::pivot(Point)` choisit le point fixe en coordonnées locales (par défaut
  le centre du contenu) : deux `Pose` qui doivent grossir autour du même point
  de l'écran le reçoivent chacun dans les siennes.
- **Respiration de la sélection** : le **fond** de la vignette (case teintée,
  bordure, ombre) et son **visuel** (cover, tranche, étoile) sont grossis de 0 à
  **5 %** (période 4 s) via `Pose`, autour du **centre du titre** — et le titre,
  lui, n'est **jamais transformé** (mesuré 22/11, retour « le texte zoomé n'est
  pas top ») : iced re-rasterise un texte à chaque changement de taille
  (`text.size × transformation.scale_factor()`, `iced_wgpu::layer::draw_text`),
  donc un titre qui suit l'échelle par pas de 1 px scintille et saute pendant
  que la cover glisse en sub-pixel (constaté : lignes du texte qui
  apparaissent/disparaissent). Le texte est donc posé **hors de toute `Pose`**
  et la vignette monte au-dessus de son nom : 300 images de mesure, titre
  immobile au pixel. La carte est une pile `[fond, contenu]` — le fond
  (case+ombre) est transformé, le contenu porte la cover transformée **et** le
  titre intact. `Pose::pivot` donne le point fixe en coordonnées locales : le
  fond et la cover le reçoivent chacun dans les siennes, pour un même point de
  l'écran (le centre du titre, sous la cover : `caption_middle`).
  La glissade d'un changement de taille passe par le même pivot
  (`zoom_transform(old, card, art, pivot, e)`) : la cover arrive exactement
  dans sa case, l'ancienne géométrie (pivot = centre de la case) restant un cas
  particulier. Le canvas (`sparkles::draw_breath`) ne peint que le **cadre
  d'accent** autour de la cover, à la même échelle, autour du même
  `Breath::pivot` et avec le même facteur (`App::breath_factor`, calculé une
  fois par image, partagé par la carte et le canvas) — c'est ce qui garde le
  cadre au-dessus de l'image et collé à elle. Le fond restait figé tant que
  seul le canvas bougeait (constaté 20/11), et la cover réapparaissait d'un coup
  au minimum quand deux peintres se relayaient.
  Conséquences : la carte peint **tout** son visuel (plus de `owns_art`, plus
  de cover/tranche/étoile rejouées par le canvas, plus de vignette sans cover à
  traiter à part) et le canvas n'a plus qu'**une géométrie** — le cadre étant
  un tracé, il passe sous les particules (images), ordre voulu. Le cadre
  entoure la cover seule, pas le titre (demandé le 20/11). **Confinement en
  bord de zone (29/12/2026)** : la respiration s'arrête hors de la zone
  visible ou sous le voile du lancement (`VEIL_CLEAR`), et son facteur est
  borné par `breath_borne(base, card, pivot, breath_bounds())` pour que la
  **carte entière** (fond teinté/ombre, cover, tranche, étoile ; le cadre
  d'accent du canvas est à l'intérieur) grossie autour du centre du titre reste
  dans `breath_bounds` = `[PAGE_PADDING_X, largeur - PAGE_PADDING_X_RIGHT]` ×
  `[list_top, hauteur - FOOTER_BAND]` sur les **quatre bords** : marges de
  page, en-tête de partage et bannière de recherche compris (`list_top`), et
  pied de page en bas. Comme le bord s'éloigne de `(facteur - 1) × distance au
  pivot`, chaque côté impose son rapport `marge / distance` ; on prend le plus
  petit, jamais sous `1,0` (une carte déjà hors zone ne respire pas plutôt que
  d'être rognée). En première rangée, l'amplitude pleine de 5 % est donc
  réduite (~2,9 % max en 720p, ~2,2 % en 1080p à 6 colonnes, moins encore avec
  une grande cover/3 colonnes) sans jamais désactiver le zoom ni sortir de la
  zone. `breath_pulses` n'anime que si la carte entière tient dans
  `breath_bounds` (hors zone/défilement : arrêt, aucune image à 60 Hz inutile).
  Aucune mise en page par image : même `Pose` + canvas, même cadence. Test pur
  `respiration_bornee_a_la_zone_visible` (haut avec bannière, bas, gauche,
  hors zone) ; captures headless 1280×720 avec bannière de recherche
  (`/tmp/opencode/tk14-confine-720/apres.png`) et 1920×1080 3 colonnes
  (`/tmp/opencode/tk14-confine-1080-3col/apres.png`) : cadre et fond contenus
  sous la bannière.
  **Cadence : 60 Hz, pas le minuteur de particules** (retour du 22/11 : « pas
  assez fluide »). `App::breath_pulses` alimente `animating`, donc
  `window::frames` redessine à la fréquence de l'écran pendant que la sélection
  respire, et le minuteur à 20 Hz s'arrête (`sparkles::set_running(false)`) :
  une seule horloge à la fois. C'est `App::tick` qui avance le temps du pas
  RÉEL (`Sparkles::advance_by(dt)`) quand le minuteur est arrêté ; quand il
  tourne, `Message::Sparkle` avance d'un pas fixe comme avant — jamais les
  deux, sinon le temps courrait 1,3× trop vite. Le temps n'avance que pendant
  les images : une pause (menu, page, fenêtre sans focus) fige la phase et la
  respiration reprend où elle s'était arrêtée.
  **Pas de gerbe d'étincelles** au changement de jeu : essayée puis retirée le
  20/11 (jugée « nulle » à l'usage) — ne pas la réintroduire sans demande.
- **Coins arrondis de la cover** : `ART_RADIUS` (5 px), appliqué à l'image
  (`border_radius`) et aux coins gauches de la tranche (sinon son angle carré
  dépasserait du visuel) : la cover se lit comme une boîte posée.
- **Ordre des tracés et des images dans le canvas** : iced dessine, **dans
  une même géométrie, tous les tracés (fills, strokes) avant toutes les
  images**. Le canvas ne porte que le cadre (tracé) et les particules
  (images) : les particules passent donc devant le cadre, ce qui est l'ordre
  voulu. Un élément à poser **sur** une image du canvas doit rester en tracé.
  (Quand le canvas redessinait la cover, il fallait deux géométries ; ce n'est
  plus le cas depuis que la carte respire elle-même.)
- **Tranche et ombre du boîtier** : toute vignette de grille (favoris compris)
  porte une bande sombre au bord gauche de sa cover (`sparkles::SPINE_FILL`,
  `spine_width`) plus une arête claire, et une ombre portée (`card_style`) :
  la cover se lit comme un boîtier posé, pas comme une image plate. Superposées
  en `stack`, donc aucune mise en page modifiée, et respirent avec la carte
  (elles sont dedans). Mosaïque exclue (covers collées) et liste exclue
  (vignette trop petite).
- **Espacement** : `GAP` (20 px) règle à la fois l'écart entre colonnes et
  entre rangées ; en mosaïque il vaut 0.
- **Idées d'ambiance** (halo, aurore, parallaxe, teintes, ce qui est écarté
  et pourquoi) : `src/IDEES.md`.
- **Manette** : lecture directe de `/dev/input/event*` (permissions uaccess de
  logind, comme Steam), jamais de grab — le jeu garde sa manette. Lecture
  non bloquante (8 ms) pour pouvoir RÉPÉTER pendant qu'un stick est maintenu.
  Croix ET stick gauche naviguent : seuil ~40 % avec hystérésis (relâchement
  25 %), 1er pas puis répétition toutes les 130 ms. **Le seuil est une fraction
  de la course réelle lue dans `absinfo`** : selon le pilote la manette expose
  `-32768..32767` ou `0..255` centré sur 128 (DualSense en Bluetooth, constaté
  sur 054c:09cc) — un seuil en valeur absolue ne se déclenche jamais dans le
  second cas. `--pads` affiche axes et bornes, `GLAUNCHER_PAD_DEBUG=1` trace
  chaque axe lu. L2/R2 (`BTN_TL2`/`BTN_TR2`) règlent la taille des vignettes.
  `BTN_SOUTH` lance, `BTN_EAST` (B/rond) **quitte au DEUXIÈME appui** dans les
  1,5 s (`QUIT_WINDOW`) : le premier affiche « appuie encore sur retour pour
  quitter » et n'agit pas, une autre action annule l'invite — pas d'éjection
  sur une pression malheureuse en jouant ; dans le menu d'image il annule.
  **`BTN_START` ouvre le menu** (titre « Menu » : les trois types de liste,
  `Réglages…`, `Galerie…`, `Partages réseau…`) — le cycle rapide grille →
  liste → mosaïque reste au clavier (`V`/Tab, `Message::ToggleView`) ; le
  menu s'appelait « Type de liste » alors qu'il porte aussi les réglages et la
  galerie (signalé le 01/12/2026). `BTN_NORTH` (Y/Triangle)
  ouvre le menu du tri — Start et Triangle ont été **échangés** le 22/11
  (Start est le geste fréquent, et son glyphe est explicite). `BTN_WEST`
  (X/Carré) ouvre aussi le tri. **Le bouton qui a ouvert un menu le referme**
  (Start sur les vues, Triangle/Carré sur le tri, `T` au clavier) : appuyer
  deux fois ne laisse pas un menu ouvert. Le menu des vues porte désormais
  aussi « Options du jeu… » (rappel `O`) ; au clavier, `O` ouvre le menu
  Options depuis la liste comme depuis la page, `F2` les Réglages depuis les
  deux (`raccourci_commun`/`message_raccourci`, testés). À la manette, sur la
  page seuls la croix gauche/droite, A et B agissent (« Options ▸ » est une
  pastille comme les autres) et le menu des vues reste le chemin par boutons.
  Dans les menus qui suivent (images, identification,
  « remplacer les visuels ? »), A valide le choix courant et B l'annule —
  « Choisir un fichier… » s'ouvre au clavier (`F`) ou avec Carré/X et mène au
  sélecteur maison, pilotable à la manette. Glyphes Xbox ou PlayStation selon
  le vendor (`0x045e` / `0x054c`).
- **Roulette de la souris** : tout défilement reçu devient la **cible**
  (`scroll_target = offset`) et arrête l'animation. Nos propres défilements
  n'entrent pas dans cette branche : `tick()` pose `self.scroll` avant de
  demander `scroll_to`, donc l'offset reçu vaut déjà `self.scroll` — un écart
  est forcément un geste de l'utilisateur. Comparer les SENS (pour « laisser
  l'animation continuer si elle va dans le même sens ») mangeait des crans de
  molette et produisait des remontées saccadées (constaté 18/11).
- **Défilement borné par iced — placer avec `scroll_drawn()`** : le
  `scrollable` d'iced borne l'offset demandé à `content - viewport`, donc viser
  au-delà ne dessine rien de plus. `Message::Scrolled` porte les deux valeurs
  (`offset` dessiné et `max` autorisé) ; `scroll_max` les retient et `tick()`
  borne `scroll`/`scroll_target` dessus. Toute position à l'écran (vignettes,
  cadre d'accent du canvas, plage de covers visibles, parallaxe des particules)
  se calcule depuis **`scroll_drawn()`** (le `scroll` cible borné), jamais
  depuis `scroll` seul : le centrage de la **dernière rangée** vise au-delà du
  maximum, et le cadre tombait alors **une demi-rangée au-dessus de la
  vignette** — visible au retour d'un jeu, quand `returning` cesse de masquer
  le cadre (constaté 20/11 : « la sélection est entre deux jeux »). Le défaut
  durait parce qu'iced ne réémet `Scrolled` que si l'offset change : borné au
  maximum avant ET après le lancement, il n'émettait rien et `scroll` restait
  en avance pour toute la session.
- **Couche d'affichage de profondeur constante** : `stack![liste, poussière,
  page, hyperespace, voile, menus]` **toujours** six enfants (un `Row` vide
  tient la place d'une couche fermée ou inutile). iced apparie les états des
  enfants d'un `stack` par
  position : ajouter la page au milieu de la pile recréait la zone défilante,
  et le retour depuis une page ramenait la grille tout en haut, le moindre
  déplacement la re-situant sur le jeu sélectionné (mesuré 18/11 : offset 0 à
  l'ouverture de la page). La page est enveloppée d'un `mouse_area` qui avale
  clic et molette, sinon ils atteignent les vignettes restées dessous.
- **Vue et tri retenus** : le dernier type de vue et le dernier ordre de tri
  sont écrits dans `<cache>/state.txt` (`vue=grille|liste|mosaique`,
  `tri=nom|recents|favoris`, `.part` + renommage) à chaque changement — `V`,
  menu « Menu » et menu « Tri » compris. `view` de `config.toml` ne sert plus que de
  valeur par défaut au tout premier lancement. Le launcher n'écrit dans
  `config.toml` que `game_dirs`, `music`, `music_volume` et `sounds` (ses
  quatre réglages) ; tout le reste du fichier appartient à `gablue-manager`.
- **Rien à rafraîchir à la main** : le veilleur inotify met la liste à jour,
  donc plus de touche `R` ni de bouton Start/Menu « Rafraîchir » (retour 18/11).
- **Pied de page** : l'aide des touches est **centrée**, et **à gauche la
  pastille de tri puis le total de la bibliothèque** (le nombre de favoris
  quand le tri est Favoris : c'est la liste affichée) — le compte a été
  rapproché du tri le 24/11, les deux se lisant d'un coup ; le **message
  d'état** suit, et la place libre à droite revient au **coin bas droit**
  (réseau, manettes, roues). Le nom du jeu
  n'y est **pas** répété (la vignette sélectionnée le porte déjà ; demandé le
  20/11). Le tri est une **pastille** (bordure d'accent, « TRI » + libellé
  en 15 px) parce qu'une ligne grise se perdait dans le pied de page — et
  **changer de tri remet en début de liste** (sélection 0, défilement 0 posé et
  non animé) : sans ça on triait sans jamais voir le nouvel ordre, la liste
  restant là où elle était. `T` (ou Carré/X) ouvre le **menu « Tri »** — A→Z,
  Récents, Favoris — construit comme le menu des vues (`sort_menu_view`, tri
  courant coché). Deux couches superposées (`stack![côtés, aides centrées]`)
  parce qu'une `Row` ne sait pas centrer dans la fenêtre quand les blocs des
  côtés n'ont pas la même largeur ; un `Stack` prenant sa hauteur sur son
  PREMIER enfant, c'est la rangée des côtés (pastille de tri, plus haute que le
  texte d'aide au clavier) qui la donne — l'aide est centrée verticalement
  (`center_y(Fill)`). Dans l'autre ordre, la pastille dépassait sous sa bordure
  en mode clavier (constaté 20/11). La **seule** statistique est le total de la
  bibliothèque (demandé le 20/11 en bas à droite) ; la progression des covers
  (« covers 12/540 ») était du bruit, retirée le 20/11. L'aide est en
  **Lato embarquée** (`app::HELP_FONT`, `assets/fonts/Lato-Regular.ttf`, OFL) :
  la sans-serif système change d'un poste à l'autre. Le titre « glauncher » a
  disparu de son côté (l'en-tête n'existe plus). Le libellé de tri est
  « **Récents** » (majuscule, demandé le 20/11). L'aide au clavier rappelle
  `O options` et `F2 réglages` (absent des variantes manette, où le chemin
  reste les boutons/menus). Le menu des vues porte aussi « Rechercher… »
  (rappel `/`, accès manette au clavier virtuel de la recherche).
- **Menus — langage visuel commun** (29/12/2026) : tous les menus (vues, Tri,
  Année, Partages réseau, Options d'un jeu, menu d'image `picker`, Copie,
  Identification) passent par les mêmes helpers : `menu_overlay` (voile +
  centrage), `menu_panel` (largeur fixe, marges régulières, `picker_panel_style`
  à bord d'accent discret, coins 16 px et ombre portée), `menu_title` (barre
  d'accent + titre + sous-titre), `menu_section` (en-têtes de groupe non
  sélectionnables), `menu_separator`, `menu_row`/`menu_row_style` (ligne en
  carte arrondie 10 px, accent sur la sélection, noir sur accent), `menu_check`
  (`✓` accentué, case réservée pour aligner les lignes), `menu_glyph` et
  `menu_key` (capuchon clavier identique à `key_hint`). Le Tri est découpé en
  Ordre / Filtres / Historique (`sort_menu_section`), l'Année en « Toutes les
  années » / années connues, les Partages en bibliothèque / postes. Aucune
  mise en page par image : seuls les fondus existants (`overlay_fade`,
  `FONDU_MENUS` 0,18 s) animent l'ouverture, et la navigation clavier/manette
  (`Nav`/`Choose`/`Pick`) reste complète. Le menu Options dépasse un écran
  720p une fois groupé : il est **défilant** (hauteurs fixes `MENU_ROW_HEIGHT`/
  `MENU_SECTION_HEIGHT`/`MENU_SEPARATOR_HEIGHT`, `art_menu_layout`,
  `art_menu_scroll_task` recentre la sélection à chaque déplacement ; hauteur
  bornée par `viewport.1 - 260`, `ART_MENU_SCROLL`). Preuve : tests purs
  `options_groupees_par_theme`, `tri_groupe_en_sections_contigues` et
  `raccourcis_communs_liste_et_page`.
- **Touches MAINTENUES ignorées au clavier** : le noyau répète `KeyPressed`
  (auto-repeat X11/Wayland) ; sans garde, un `T` un peu long basculait le tri
  deux fois (constaté 20/11). La navigation clavier n'a jamais été répétée, donc
  `repeat: true` est simplement ignoré (`on_key`).
- **Manette : répétition des boutons** maintenus (croix et L1/R1) — délai
  350 ms puis toutes les 130 ms, exactement comme le stick (`repeats`). Sans
  ça, maintenir R1 ne faisait qu'une page. Valider/retour/menu ne se répètent
  jamais (le double appui de « retour » se déclencherait seul).
- **Fenêtre active** : clavier ET manette sont ignorés quand la fenêtre n'a pas
  le focus (`window::Event::Focused/Unfocused`). La manette est lue sur
  `/dev/input` directement : sans cette garde, un appui pendant qu'on joue ou
  qu'on travaille ailleurs pilotait le launcher.
- **Pointeur caché au repos** (demandé le 20/11) : `src/cursor.rs` enveloppe
  toute la vue (`cursor::Idle`, au-dessus du `mouse_area` du clic droit, donc
  au-dessus de toutes les couches) et rend `mouse::Interaction::Hidden` quand la
  souris n'a pas servi depuis `IDLE` (2 s) — c'est le **seul** chemin de iced
  pour cacher le pointeur : `iced_winit::Window::update_mouse` traduit `Hidden`
  en `set_cursor_visible(false)` et **rétablit le curseur du thème** (avec la
  bonne forme : main sur une pastille, etc.) dès qu'une autre interaction est
  rendue. Le pointeur est **caché dès l'ouverture** (`last: Option<Instant>`,
  `None` au départ) : une fenêtre qui apparaît sous un pointeur immobile ne doit
  pas montrer de flèche, d'où `CursorEntered` volontairement **ignoré** —
  seuls un déplacement (position différente de la dernière vue), un clic ou un
  cran de molette le réveillent. Trois pièges (constatés à la lecture puis
  mesurés le 20/11) :
  (1) l'interaction n'est calculée que pendant une **passe de mise à jour**,
  jamais au repos : sans message l'horloge ne tourne pas, d'où la relève
  `cursor::TICK` (250 ms, fil endormi + `Message::Nothing`, **aucune image**
  demandée) armée par `App::subscription` seulement si la fenêtre a le focus et
  que ni animation ni poussière d'étoiles ne redessinent déjà ;
  (2) `set_cursor_visible` n'est appelé que quand l'interaction **change** :
  l'horodatage doit repasser par une interaction visible au moindre mouvement,
  sinon le pointeur resterait caché après une sortie/ré-entrée de la souris
  (winit réapplique l'état caché à l'entrée, `reload_cursor_style`) ;
  (3) **KWin envoie un mouvement synthétique** quand une surface apparaît sous
  le pointeur (`CursorMoved` à +66 ms à l'ouverture d'un plein écran, mesuré
  par la trace) : le compter comme un geste rallumait la flèche 2 s à chaque
  ouverture — « je vois le curseur 2 secondes avant qu'il disparaisse ». La
  **première** position vue depuis une entrée n'est donc qu'une référence,
  seul un **changement** de position (ou un clic/molette) réveille.
  `GLAUNCHER_CURSOR_DEBUG=1` trace chaque évènement et chaque bascule,
  horodatés : c'est ainsi que le piège (3) a été trouvé, et le moyen de
  revérifier ce que le compositeur envoie sans deviner.
  Vérifié à l'écran (captures `include_cursor`) : pas de flèche à l'ouverture
  sous le pointeur (ni pendant les 2 s qui suivent), flèche de retour au
  premier vrai déplacement, disparue ~2 s après.
- **Langage visuel commun avec l'overlay** : le launcher et `gpad` sont un
  **écosystème**, pas deux applications. Les options (`Réglages`, sélecteur de
  fichiers/dossiers, galerie) utilisent les **mêmes contrôles** que l'overlay — ligne
  sélectionnée en pastille d'accent, **interrupteur** (pilule + bouton) pour un
  état on/off, **barre de réglage** (piste arrondie + remplissage d'accent) pour
  un pourcentage, aide du bas en **glyphes de manette** — et non du texte
  (« Croix = … ») quand c'est la manette qui pilote (`App::aide_menu`).
  **Casse alignée** : le libellé est capitalisé par `majuscule()` (« naviguer »
  → « Naviguer »), comme les glyphes de manette (« Ouvrir », « Tri ») — les
  deux aides commencent en minuscule/majuscule différemment sinon, et se lisent
  comme deux applications (signalé le 24/11). La capitalisation ne touche que
  la **première lettre** (accents préservés) et s'applique à tous les appels de
  `key_hint`, donc partout d'un coup.
  L'interrupteur et la barre s'inversent sur la ligne sélectionnée (piste
  sombre, remplissage noir) pour rester lisibles sur l'accent.
- **Aucun message d'état pour un réglage** qui se voit déjà sur sa ligne
  (musique, volume) : « musique de fond : 60 % » dans le pied de page était du
  bruit (demandé le 22/11). Seule une **erreur d'écriture** s'affiche.
- **Aides dynamiques** : les glyphes du pied de page et des menus suivent le
  **dernier périphérique utilisé** (`Input::Keyboard` / `Input::Pad`), pas la
  simple présence d'une manette : reprendre le clavier fait réapparaître les
  touches, un appui manette (ou son branchement) remet les glyphes.
- **Réseau** : toutes les requêtes SteamGridDB passent par un `ureq::Agent`
  partagé avec délais (30 s global, 10 s de connexion). Sans timeout, une
  connexion qui cale bloquait le worker indéfiniment : menu d'image figé sur
  « recherche… » et covers de fond suspendues (constaté 18/11).
- **Veilleur** : inotify récursif ; si la pose récursive échoue (préfixe Wine
  avec lien cassé, `z:` → `/boot`) on se rabat sur le 1er niveau et on le dit
  dans le journal — sinon le dossier n'était pas surveillé du tout.
- **Lancement réel testable** : `GLAUNCHER_LAUNCH_CMD` remplace la commande
  (utile pour vérifier le chemin de lancement sans démarrer un jeu).

## Décisions techniques

- **iced 0.14 + wgpu**, pas GTK4 : Kinoite n'a pas les en-têtes gtk4 et on ne
  peut pas les installer ; iced est 100 % Rust, Wayland natif, et se distribue
  en un seul binaire.
- **evdev**, pas gilrs/SDL : gilrs tire `libudev-sys` (en-tête absent sur
  Kinoite). evdev lit les évènements sans dépendance système.
- **Bus interne** (`UnboundedSender<Message>`) plutôt que `Task::perform` pour
  les évènements longs : la manette et l'attente de fin de jeu arrivent par
  `post()`, l'UI ne bloque jamais.

## À peaufiner (ordre pressenti)

1. ~~Extraire l'icône du paquet lui-même~~ → fait (`.icon.png` via `unsquashfs
   -cat`) ; reste le repli icône d'`.exe` pour les `.wgp` sans `.icon.png`
   (squashfuse + `exeiconextract.py`, comme `create-game-shortcut.sh`).
2. Filtrer/rechercher, dernier jeu lancé (les favoris sont faits).
3. Empêcher la mise en veille pendant un jeu (le pointeur, lui, est masqué au
   repos dans le launcher ; pendant une partie c'est le jeu qui gère le sien).
