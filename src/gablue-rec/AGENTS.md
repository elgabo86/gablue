# gablue-rec — enregistreur / replay maison (remplace gpu-screen-recorder)

**But** : capture de l'écran par KMS/DRM + encodage matériel VAAPI, dans **un
seul processus** qui sert à la fois l'enregistrement et le buffer de replay, avec
une **socket d'état** pour l'overlay. Il remplace le flatpak
`com.dec05eba.gpu_screen_recorder` et ses conséquences : `pgrep`/`killall` pour
deviner l'état, `SIGINT` sur le mauvais PID, interdiction d'écrire dans `/tmp`,
deux binaires exclusifs à arbitrer à la main.

**Statut** (21/11/2026) : **v1 en place** (commits `74f14d12` puis `25f4a2b5`,
build `[all]`). Cœur validé au banc —
enregistrement à froid et à chaud, replay (anneau + sauvegarde), H.264/H.265/10
bits, audio du monitor, 120/144/240 fps, socket complète, sortie propre, fichiers
décodés de bout en bout (vidéo **et** audio) sans une erreur. Branché : étape
d'image `gablue-rec-build` (`files/scripts/build-rec`), `setcap` posé par
`post-install`, service utilisateur `gpad-rec.service` activé globalement,
réglages dans l'overlay (`CAPTURE`, `REPLAY AUTO`) et dans Gablue Manager, icône
rouge d'enregistrement dans le tray, commande `grec` + `.desktop`. Reste : le
portail fenêtre (v2), les variantes NVIDIA.

## Pourquoi pas ffmpeg + `kmsgrab`

Mesuré le 20/11/2026 sur ce poste (ffmpeg 9.0.2 negativo17, Navi 44) :

- le scanout de KWin est en **`AR30`** (`DRM_FORMAT_ARGB2101010`, 10 bits, même
  HDR désactivé) ; `kmsgrab` **refuse** ce fourcc (`Framebuffer pixel format
  30335241 is not a known supported format`), et son option `-format` n'est
  qu'une **assertion**, pas un contournement (lu dans `libavdevice/kmsgrab.c`) ;
- `libavutil/hwcontext_vaapi.c` a la même lacune : `vaapi_drm_format_map` ne
  contient que `XRGB2101010`, pas `ARGB2101010`.

**Contournement retenu, bit-exact** : un scanout est **opaque**, `ARGB2101010` et
`XRGB2101010` ont le même layout mémoire (les 2 bits hauts sont alpha `0b11` dans
l'un, padding dans l'autre). On déclare donc `XR30` au descripteur dmabuf ; la
table VAAPI l'accepte et le GPU reçoit une surface `RGB32_10`. Vérifié par A/B :
PSNR direct **26,1 dB** contre **16,1 dB** avec rouge/bleu permutés → couleurs
justes.

Conséquence : la capture est **la nôtre** (`drmModeGetFB2` + `drmPrimeHandleToFD`
→ `AVDRMFrameDescriptor`), pas celle de ffmpeg. Le reste (conversion, encodage,
muxage) reste sur **libav**, donc aucun nouveau paquet runtime : `libdrm`,
`libav*`, `libva` sont déjà dans l'image.

## Privilèges

`drmModeGetFB2` exige `CAP_SYS_ADMIN` sur un FB qu'on n'a pas créé. Motif
**Sunshine** (`src/platform/linux/kmsgrab.cpp`), repris tel quel :

- file cap `cap_sys_admin+p` **sur ce binaire seulement** (jamais sur `ffmpeg`,
  jamais root, jamais de démon privilégié) ;
- le drapeau est monté en **EFFECTIVE** juste autour de l'appel, puis retiré ;
  les capacités étant **par thread**, l'implémentation définitive isole les
  appels dans un thread dédié — un reste du processus ne peut pas hériter du
  privilège ;
- `drmPrimeHandleToFD`, l'import VAAPI et l'encodage ne demandent **aucune**
  capacité.

`/usr/bin/gpad-rec` avec une file cap : à vérifier côté SELinux en image
(`user_home_t` en banc passe sans alerte, `bin_t` non testé).

## Architecture

```
poll plane.fb_id (500 µs)                       ← pas de minuteur : la vérité est le flip
  └─ fb_id changé ?  → GetFB2 (cap) → dmabuf → AVFrame(DRM_PRIME, XR30)
       │                                        (scanout AB30 : import EGL → passe GL
       │                                         → GBM BO XRGB2101010 linéaire, voir
       │                                         § ABGR2101010)
       └─ hwmap(derive vaapi) → scale_vaapi (RGB10→NV12/P010 + resize, GPU)
            └─ hevc_vaapi / h264_vaapi
                 ├─ enregistrement : mp4 (+ audio AAC du monitor du sink)
                 └─ replay : anneau de segments MPEG-TS de ~1 s, sauvegarde = remux `-c copy`
```

- **Écran capturé : la sortie PRIMAIRE du bureau** (choix KDE/KScreen), pas la
  première plane active dans l'ordre du registre DRM — avec deux écrans
  allumés, cet ordre n'a rien à voir avec l'écran principal. `kscreen-doctor -j`
  donne la sortie de `priority == 1` (sorties actives, clone écarté), mappée au
  connecteur DRM par nom (`DP-1`, `HDMI-A-1`… via `connecteur_type_id`), à son
  CRTC (propriété atomique `CRTC_ID`, repli `encoder_id`), puis à la plane
  `DRM_PLANE_TYPE_PRIMARY` active de ce CRTC. Le CRTC retenu sert aussi à la
  plane du curseur. Repli si KScreen est indisponible (console, gamescope) :
  première plane PRIMAIRE active, puis première plane active. `kscreen-doctor`
  est borné par `timeout 2s` pour ne jamais figer le démon.
- **Un seul pipeline**, deux sorties. Enregistrement et replay ne sont **plus
  exclusifs** : l'anneau tourne et le fichier s'ouvre/ferme à côté.
- **`fps=AUTO` (défaut) = `flips`** : une frame par changement de scanout, la
  cadence réelle de l'écran (mesuré 165,0 fps sur un 165 Hz), aucune image
  dupliquée. Les valeurs fixes (`60`, `120`, `144`) bornent la cadence : la
  boucle émet alors sur une **grille fixe** (échéance absolue, `clock_nanosleep`
  `TIMER_ABSTIME`) et ré-encode la dernière image si l'écran n'a pas bougé —
  une frame identique en trop coûte un P-frame quasi vide, une frame sautée se
  voit. Le mode borné donne des fichiers ~3× plus légers.
- **Trois pièges de cadence**, mesurés le 21/11/2026 (1440p comme 720p — donc
  ni le GPU ni la résolution) :
  1. `FB_ID` **n'est pas un compteur de frames** : le compositeur recycle 2-3
     buffers, l'id revient sur une frame pourtant neuve. S'en servir comme
     « l'écran a changé » faisait attendre le flip suivant (55 fps au lieu de
     60).
  2. Échéance **absolue sur grille fixe**, pas « dernière émission + période » :
     le coût d'une frame (capture, filtre, encodage) s'ajoutait à chaque
     période (59,4 fps au lieu de 60).
  3. Le **PTS vient de la grille**, pas de l'horloge : `n x 1 s / fps` donne
     16666 puis 16667 us. Un PTS pris à l'heure réelle (même au bon endroit)
     laissait chaque réveil tardif creuser un trou de 5 ms — 59,97 fps sur 13 s.
     Corollaire : l'origine du fichier (`rec_off_us`) se prend sur la première
     frame clé **écrite**, sinon celle-ci tombe avant l'origine calculée à
     l'horloge et se fait jeter.
  4. Le mp4 ne doit **pas** être ouvert avant que l'avcC/hvcC soit connu (il
     vient du premier IDR, l'encodeur VAAPI émet SPS/PPS in-band) : ouvrir plus
     tôt écrit une entête VIDE (`avcC` de 8 octets) et le fichier est illisible
     (« missing picture in access unit »).
- Mesuré après correction : **60,000 fps** sur 20 s (deltas PTS uniquement
  16666/16667 us, zéro outlier), 30,000 en plafond 30, 120,000 en plafond 120,
  165,0 en `flips`. CPU 3-5 %, le plafond n'est ni le GPU ni le CPU.
- **Le curseur n'est pas dans le scanout** (plane séparée) : masqué par défaut.
  « Afficher » lit la plane `DRM_PLANE_TYPE_CURSOR` et mélange son ARGB dans la
  surface NV12 que l'encodeur va lire (`vaDeriveImage` + écriture du seul
  rectangle, ~64×64). Trois pièges, tous mesurés le 21/11/2026 :
  1. `overlay_vaapi` ne convient pas — il n'évalue `x`/`y` qu'à la configuration
     de son entrée, un curseur qui bouge ne suit pas ;
  2. en mode atomique `drmModeGetPlane` renvoie `crtc_x/y = 0` : la position vit
     dans les propriétés `CRTC_X`/`CRTC_Y`, **et libdrm ne les rend pas sans
     `DRM_CLIENT_CAP_ATOMIC`** (d'où un curseur collé en 0,0 puis invisible) ;
  3. `vaGetImage`+`vaPutImage` sur le rectangle corrompt **toute** la frame
     (blit NV12 sur surface tuilée) ; `vaDeriveImage` + `vaMapBuffer` écrit
     directement au bon pitch/offset.
  L'alpha est celui du framebuffer ARGB (0 = transparent) ; un `XRGB8888` est
  opaque. Coût négligeable (curseur 64×64, pas de copie plein écran).
  Attention : il y a **quatre** planes de type CURSOR et KWin change de plane
  (et la détache quand l'écran est inactif) — garder une plane inactive en
  cache fait lire une position périmée (curseur absent ou au mauvais endroit) :
  on la ré-résout dès que son `FB_ID` retombe à 0, borné à 4 fois par seconde.
- Audio : **monitor du sink** seulement (pas d'audio par application), capturé
  par **`parec`** (un processus par session, tube lu avec `poll`) et non par le
  décodeur `pulse` d'FFmpeg — cf. pièges. Un flux de **lecture muet** maintient
  le sink réveillé pendant la session : sans lui le monitor ne délivre plus rien
  dès que rien ne joue et la piste s'arrête au milieu du clip.

## Défauts : pensés pour que le fichier s'ouvre chez les autres

**Deux défauts, deux raisons distinctes.** Le codec par défaut est **H.264**,
pas HEVC — choix de compatibilité, pas de poids : un PC Windows sans l'extension
« HEVC Video Extensions » affiche un écran noir avec du son, et le lecteur
embarqué de Discord (Chromium) ne prévisualise pas le HEVC de façon fiable.
Expliquer les codecs aux amis n'est pas une fonctionnalité. Le HEVC reste
**disponible** (≈28 % de moins), jamais par défaut.

La résolution par défaut est **celle de l'écran** (`source`), pas 1080p : le
downscale est **bilinéaire** (Mesa n'expose pas de lanczos) et le texte fin du
HUD y perd ; garder le natif ne coûte que du disque. `720p`, `1080p` et `1440p`
restent des crans explicites pour qui veut un fichier léger, ou un envoi qui
passe sous les 10 Mo de Discord gratuit.

Conséquence assumée : en qualité constante (niveau 3 = QP 25), à 1440p natif et
`fps=flips`, 30 s pèsent **~190 Mo** (≈ 22 Go/h) sur une scène chargée, contre
~50 Mo en 1080p à 60 fps. Le poids est le seul prix — la compatibilité ne dépend
que du codec. Qui veut l'ordre de grandeur de gpu-screen-recorder doit garder
son `fps` à 60 : le QP est identique, il y a simplement ~2,75× moins d'images.

**Un seul geste pour sauver un replay** — Home+haut quand le buffer tourne
(sinon il le démarre), ou la ligne `SAUVER REPLAY` du panneau, présente
seulement quand le buffer tourne. Pas de bouton « Partager », pas de
destination à choisir : la sauvegarde écrit un clip prêt à envoyer. Le mp4 est
écrit avec `+faststart` (moov en tête) pour que Discord/WhatsApp l'affichent
sans attendre la fin du téléchargement.

**Étiquette du jeu DANS le fichier** (05/12/2026, comme les captures d'écran) :
à l'ouverture du mp4 — et au remux d'un replay, qui écrit son entête à la
sauvegarde — le démon lit `running.txt` (cache du launcher pour `nom=`/`logo=`,
session gwine/lgplaunch pour `titre=`, garde par les PID, `jeu_etiquette`) et
pose `title` + `comment: logo=<chemin>` sur le muxeur **avant**
`avformat_write_header`. Plus aucun sidecar `.jeu` à côté d'un clip : la
galerie du launcher lit `moov/udta/meta/ilst` (`©nam`/`©cmt`). Corollaire :
les tags doivent être connus à l'**ouverture** — les ajouter après coup exige
un remux complet (`+faststart` réécrit le moov) — donc un enregistrement
démarré hors jeu reste anonyme.

**Sons de fin.** L'arrêt d'un enregistrement joue `stop.wav` **après** la
finalisation du mp4, et l'arrêt du replay le joue **après** `replay.stop` : dans
les deux cas le son ne peut pas entrer dans ce qu'on vient d'arrêter. La
vibration reste le signe de la sauvegarde d'un replay, jamais un arrêt (demandé
le 21/11/2026 : elle prêtait à confusion). Le pipeline étant unique, deux
muxeurs, le replay **peut démarrer pendant un enregistrement** : plus aucun
script ne refuse (`replay.sh start` le faisait encore, reste de l'exclusivité
héritée de gpu-screen-recorder).

**Silencieux quand personne n'a appuyé sur un bouton.** Le replay automatique
(ouverture d'un `.lgp`/`.wgp`), `grec` et le `.desktop` ne font **aucun bruit**
(`GPAD_SANS_BIP=1`, posé par `grec` et par le lancement automatique) : le bip ne
confirme qu'un geste manette. Et **aucune notification à la sauvegarde** — elle
apparaîtrait dans le clip suivant. La confirmation est le rumble, et le fichier
dans le dossier.

**Replay automatique** (`auto_replay=1`, désactivé par défaut) : le démon lit
`$XDG_RUNTIME_DIR/gablue/running.txt` (écrit par glauncher, gwine et lgplaunch)
et n'agit que sur les **transitions** — `paquet=` finissant en `.lgp`/`.wgp`
démarre le replay, sa disparition l'arrête. Un `replay.stop` manuel coupe
l'automatisme pour la session en cours (`auto_lance`) : un replay arrêté pendant
la partie ne redémarre pas tout seul.

L'encodeur n'a **plus de plafond de débit** (CQP, comme gpu-screen-recorder) :
pour viser un poids, on joue sur la résolution, le cran et la durée, pas sur un
débit nominal. Ordres de grandeur pour un envoi :

| Destination | Réglage réaliste | 30 s pèsent |
|---|---|---|
| Discord sans Nitro | cran 1, 1080p, 60 fps (ou couper à 15 s) | ~11 Mo |
| Discord Nitro | cran 2-3, 1080p, 60 fps | ~25-52 Mo |
| WhatsApp | 720p, cran 1 (re-encodé côté serveur) | ~6 Mo |
| Telegram (document) | aucune limite pratique | — |
| YouTube (lien privé) | cran 3-4, 1440p (meilleure source pour son VP9/AV1) | ~90-130 Mo |

- Coût mesuré d'une conversion vers le partage sur cette machine (VAAPI,
  1440p HEVC → 1080p H.264, `+faststart`) : **0,73 s pour 5,9 s de clip**, soit
  ~8× le temps réel — 30 s se convertissent en ~4 s. C'est le prix d'un bouton
  « Partager » qui ne touche pas à l'archive.

## Pièges à ne pas réintroduire

- **`fb_id` identique = pas de nouvelle image** : en mode plafonné on n'émet
  rien (le lecteur tient l'image précédente) ; ne jamais ré-encoder la même
  frame pour « remplir » un débit fixe.
- **pts réels** (`av_gettime` au flip), jamais un index de frame : un horodatage
  inventé casse la synchronisation audio et le replay.
- **mp4 non finalisé = fichier inutilisable** : tout arrêt passe par un chemin
  propre (vidange encodeur + `av_write_trailer`). Le `SIGINT` sur un `flatpak
  run` ne finalisait rien — c'est le bug qu'on supprime.
- **Le buffer de replay vit en RAM** (`/dev/shm` ou memfd), jamais dans `/tmp`
  sur disque ni dans `$HOME` : en CQP, 30 s à 1440p pèsent **~190 Mo** au
  niveau 3 (~50 Mbit/s) et jusqu'à ~375 Mo au niveau 5 (~100 Mbit/s) sur une
  scène chargée — rien ne doit toucher le disque tant que le joueur ne demande
  pas la sauvegarde.
- **Un seul écrivain par fichier** : sauvegarde en `.part` + `rename` atomique,
  sinon une sauvegarde interrompue laisse un mp4 tronqué à la place du nom final.
- **`AR30` → `XR30`** : ne pas « corriger » ce mapping, c'est ce qui rend la
  capture possible ; le vérifier si KWin change de format (le log dit le fourcc).
  `AB30` (ABGR2101010), lui, n'est **pas** capturable — voir la section
  suivante.
- Le format du scanout peut changer en cours de route (HDR activé, changement de
  mode, **fermeture du jeu**) : `capture_frame` rend `-1`, et le thread vidéo
  **finalise le clip en cours, arrête l'enregistrement puis réouvre la capture**
  au nouveau format (`capture_reouvre`, 2 s d'essais espacés de 100 ms — la
  plane est parfois détachée pendant la bascule). Rien n'est encodé au mauvais
  format : la frame est jetée avant le muxeur. Conséquence voulue : le clip
  s'arrête à la sortie du jeu — le retour au menu n'a pas à finir dans la vidéo
  — mais il est **complet, finalisé et nommé**, et le démon (socket, buffer de
  replay) survit. Avant le 27/11/2026, `-1` posait `arret` : le démon entier
  sortait, la socket et le replay disparaissaient, et le clip restait anonyme —
  vécu en session jeu (« le record s'arrête tout seul », clip absent de la
  galerie). **Constaté sur gen1 le 29/11/2026** : un même jeu alterne `AR30` et
  `XR30` en cours de partie, ce qui compte comme un changement de format et
  remet l'anneau à zéro à chaque alternance (même layout mémoire → un simple
  réajustement de `cap.fourcc` suffirait ; idée, pas fait). Les valeurs réelles
  sont `AR30`/`AB30` (0x30335241/0x30334241) : l'`AB30` passe par la conversion
  EGL, cf. ci-dessous.
- **`ABGR2101010` (AB30) : capturé par une conversion EGL** (06/12/2026). Le
  scanout de cette sortie 10 bpc est souvent en `AB30`, et VAAPI ne sait pas
  l'importer : `vaapi_drm_format_map` (ffmpeg 9.0) ne contient que
  `XRGB2101010` en 10 bits et libva n'expose **aucun** fourcc 10 bits BGR (seul
  `VA_FOURCC_X2R10G10B10`), donc le déclarer en `XBGR2101010` faisait rejeter
  **chaque** frame (`DRM format not supported by VAAPI`). La solution retenue
  ne touche pas au reste du pipeline :

  ```
  scanout AB30 + DCC --eglCreateImage(tous les plans)--> texture GL
    --passe GL plein écran--> GBM BO XRGB2101010 LINÉAIRE
    --> AVFrame(DRM_PRIME, X2RGB10LE) --> hwmap derive VAAPI (inchangé)
  ```

  Validé sur cette machine (Mesa 26.3.1, Radeon 780M) : banc synthétique AB30 +
  modificateur DCC du scanout (`0x0200000010467b04`, 3 plans) importé par EGL,
  couleurs justes **au niveau de la mémoire du BO** (rouge `0xc00003ff` en
  entrée, `0x3ff00000` en sortie) ; puis, dans le **vrai démon** forcé sur cette
  voie (`GPAD_EGL=1`, scanout AR30 du moment), clip 10 s à 59,7 fps,
  **32,8 dB** contre une capture KWin (moyenne et écart-type identiques, aucun
  retournement, pas d'échange R/B), replay sauvegardé et décodé proprement.
  Coût : **+0,8 % de CPU** (5,4 % contre 4,6 % pour la voie directe, 60 fps).
  Si EGL refuse, on retombe sur le refus propre ci-dessous (le démon survit, la
  demande est retirée, la capture repart au changement de format).

  Cinq pièges, tous mesurés le 06/12/2026 — les cinq donnent une image noire ou
  un échec silencieux, pas une erreur :
  1. **tous les plans** du framebuffer dans `eglCreateImageKHR` : un
     modificateur DCC en déclare 3 (base + DCC + retile) ; n'en donner qu'un
     rend `EGL_BAD_MATCH` (bug identique à Sunshine #5663 et au chemin de GPU
     Screen Recorder) ;
  2. **GL de bureau** (core 3.3), pas GLES : en GLES 3, un FBO 10 bits n'est pas
     un format « renderable » (`GL_FRAMEBUFFER_INCOMPLETE_ATTACHMENT`) ;
  3. la destination doit être **linéaire** : le même BO en DCC est accepté par
     EGL puis refusé par VAAPI (« Failed to map DRM object to memory ») ;
  4. l'`EGLImage` source **ne duplique pas** le fd du dma-buf : le fermer après
     `glEGLImageTargetTexture2DOES` donne des frames **noires** (on garde
     l'image et ses fds jusqu'à la frame suivante) ;
  5. la texture source doit avoir `MIN_FILTER`/`MAG_FILTER` explicites, sinon
     elle est incomplète (mipmaps) et l'échantillonnage rend du noir.

  Deux autres contraintes d'intégration : le fd de la carte doit **rester
  ouvert** tant que le `gbm_device` vit (`gbm_create_device` n'en prend pas
  possession — fermé trop tôt, `eglInitialize` échoue en `0x3000` sans message),
  et le drapeau `CAP_SYS_ADMIN` doit être **EFFECTIVE** pendant l'init
  (`amdgpu_query_info(ACCEL_WORKING)` rend `EACCES`, `eglInitialize` `0x3001`) ;
  le contexte EGL est ensuite **détaché** du thread principal, celui qui rend
  étant le thread vidéo (`EGL_BAD_ACCESS` sinon).
  Levier de banc : `GPAD_EGL=1` force la conversion même sur `AR30` (seul moyen
  de tester cette voie sans redémarrer KWin). Le démon garde 4 BO de
  destination (8 Mo chacun en 1080p) tant que la capture est ouverte.
- **Plage colorimétrique : `scale_vaapi` sort en FULL range BT.709 par défaut**
  (mesuré 15/12/2026 : rouge `(255,0,0)` → `Y=55 U=98 V=255`), et sans tag VUI
  (`video_signal_type_present_flag=0`) les lecteurs supposent limited → vidéo
  plus sombre et fade (noirs écrasés, blancs/couleurs saturés ; luminance
  moyenne 21,5 au lieu de 33,7 sur une frame de jeu). Le graphe force donc
  `out_range=limited:out_color_matrix=bt709` et l'encodeur pose
  `AVCOL_RANGE_MPEG` + BT.709 (primaires/transfert/matrice), recopiés dans les
  `codecpar` mp4 et TS — même espace que `rgb_vers_yuv` du curseur. Les vieux
  clips (full-range non tagués) ne sont pas retagés.
- **Voie Vulkan mesurée puis écartée (06/12/2026)** : le banc complet a été
  écrit et exécuté sur le vrai scanout. Ce qui **marche** : RADV importe le
  buffer AB30+DCC de KWin (liste de modificateurs ; la création « explicit »
  est refusée par RADV qui exige l'offset de la plane DCC), la conversion
  plein écran donne **35,3 dB** contre une capture KWin (échange R/B par le
  fragment shader, la première image est noire : le DCC se décompresse à la
  deuxième soumission), et `av_hwframe_map` **accepte** un XR30 tuilé avec son
  modificateur. Ce qui **bloque** : RADV **n'écrit pas** dans une image
  `VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT` — passe de rendu *et* copie
  depuis une image OPTIMAL rendent des pixels nuls (vérifié sur les
  modificateurs DCC, sans DCC et linéaire ; seul `vkCmdClearColorImage` passe).
  Sans image exportable correcte, VAAPI n'a rien à importer. C'est donc
  **OpenGL/EGL** qui a servi (radeonsi écrit très bien dans ces buffers), pas
  Vulkan — ne pas rouvrir ce chantier sans une raison neuve.
- **Levier côté KWin (fragile, inutile depuis la conversion EGL)** :
  `maxBitsPerColor` par sortie dans `~/.config/kwinoutputconfig.json` (vrai
  réglage KWin, MR upstream !7250) fait ré-appliquer le pipeline, et le scanout
  est alors passé d'**AB30** à **AR30** — enregistrement du bureau vérifié
  (5,9 s, 161 images, h264+aac, décodage propre). Mais le choix AB30/AR30 se
  joue sur un tri **instable** entre deux formats 10 bits équivalents, et
  KScreen réécrit la clé : ne pas compter dessus comme d'un correctif.
  `KWIN_DRM_PREFER_COLOR_DEPTH=24` ne change que le bpc du lien, pas le format
  du buffer (mesuré).
- **Une demande sans mp4 doit pouvoir s'annuler** : `recorder.sh stop` ne
  garde le garde-fou « moins de 2 s » que si un fichier est **ouvert**
  (`file` non vide). Un `t` resté à 0 (capture jamais démarrée) le rendait
  sinon éternel : manette et overlay ne pouvaient plus couper (vécu
  06/12/2026), seul le tray (qui envoie `record.stop` en direct) s'en sortait.
- **Un enregistrement lancé DANS un jeu s'arrête quand ce jeu disparaît**
  (27/11/2026, demandé) : `record.start` retient les `pids=` de `running.txt`
  (cache du launcher — `GLAUNCHER_CACHE`, puis `~/.local/share/glauncher` — ou
  `$XDG_RUNTIME_DIR/gablue/running.txt` pour gwine/lgplaunch), et `thread_auto`
  (500 ms) coupe dès qu'aucun n'est vivant : `enregistrement arrêté (fin du
  jeu)`, clip finalisé normalement. Le scanout ne peut pas servir de signal —
  un jeu à la résolution du bureau ne change rien à l'écran au retour — et un
  oubli d'arrêt produisait des minutes de menu dans le fichier. Deux gardes :
  un `running.txt` orphelin (PID morts) n'arme rien, et un démarrage depuis le
  menu n'arme rien non plus (aucun PID à surveiller, l'enregistrement continue).
- **`gpad-rec.service` n'est PAS `PartOf=graphical-session.target`** (retiré le
  27/11/2026) : un passage bureau ⇄ console arrête les cibles plasma, donc le
  démon avec elles, et la session console ne redémarre jamais la cible — le
  service restait mort (`inactive (dead)` constaté sur gen1 à 14:32, toutes les
  captures suivantes servies par un démon jetable lancé par `recorder.sh`). La
  capture est du KMS : elle ne dépend pas du compositeur.
- **La rotation de l'anneau suit les images clés, pas l'horloge** : le muxeur
  `segment` ne coupe qu'à un IDR, et en VFR (`fps=flips`) un GOP de `fps_enc`
  IMAGES dure ce que dure l'activité de l'écran. Sur un bureau presque figé la
  liste CSV restait vide et `replay.save` répondait **« anneau vide »** —
  constaté le 24/11/2026 : premier segment clos à 4,2 s (bureau à 28 img/s,
  écran 120 Hz), jusqu'à **46 s** sur un écran immobile, alors que le buffer
  affichait « actif » depuis longtemps. Un IDR est donc **forcé par seconde de
  contenu** quand le replay tourne (`RING_SEGMENT_SEC`) : rotation à l'heure,
  indépendante de la cadence réelle. Mesuré après correctif : premier segment
  clos à 1,1 s, sauvegarde à 2 s acceptée (avant : refusée), fichier décodé.
- **`liste.csv` n'est jamais réécrit, et la purge ne doit pas vider l'anneau** :
  une ligne du CSV peut désigner un segment déjà purgé (la compter faisait
  refuser la sauvegarde, « segments disparus »), et un segment plus long que
  `replay_sec` (écran figé) est TOUT le buffer (le supprimer laissait l'anneau
  vide). Les lignes sans fichier sont ignorées ; le **dernier** segment n'est
  jamais purgé.

### Pièges payés au banc (20/11/2026, à ne pas réintroduire)

- **L'extradata HEVC/AVC n'existe pas à l'ouverture de l'encodeur VAAPI** : les
  VPS/SPS/PPS partent *in-band* avec le premier IDR. Un mp4 ouvert en cours de
  route écrit donc un `stsd` sans `hvcC` → `No start code is found`, fichier
  illisible. L'extradata est reconstruite depuis le premier IDR
  (`memoire_extradata`) puis attachée au `codecpar` avant l'entête.
- **`av_interleaved_write_frame` prend possession du paquet** : écrire le même
  `AVPacket` dans deux muxeurs donne `size 0` au second (TS corrompus,
  `startcode missing`). Il faut `av_packet_ref` par sortie (`ecrit_ref`).
- **Ouvrir une sortie ne suffit pas** : l'encodeur a quelques frames de retard,
  donc des paquets antérieurs s'y glissent et référencent des images absentes
  (`Could not find ref with POC N`). On force un IDR (`forced_idr=1` +
  `pict_type=I`) **et** on jette tout jusqu'au premier keyframe
  (`attendre_idr`).
- **La première frame doit être encodée avant d'ouvrir les sorties** : c'est
  elle qui produit l'extradata et l'IDR. Séquence : `send_frame` → vider dans
  `premiers[]` → ouvrir mp4/anneau → écrire `premiers[]`.
- **CSV du muxeur `segment`** : `nom,début,fin` (durées **cumulées**), chemins
  **relatifs** au motif. Un parseur `nom,durée` lit du vent (liste vide →
  sauvegarde impossible).
- **`ffmpeg -f null` n'est pas un validateur** : sur du VFR il invente des
  avertissements « non monotonically increasing dts ». Valider un fichier avec
  `ffmpeg -v error -i f -map 0:v -f rawvideo -y /dev/null` (et idem `-map 0:a`
  en `s16le`).

### Pièges audio (payés le 20/11/2026)

- **Un encodeur AAC ne se réutilise pas d'une session à l'autre.** Après
  `avcodec_send_frame(NULL)` (drain) puis `avcodec_flush_buffers`, l'état n'est
  pas garanti propre (ffmpeg-devel, « avcodec/nvenc: fix flushing for
  encoder-reuse ») : mesuré ici, la 2e session sortait des paquets à **pts
  invalide** puis `EOF` définitif → tous les clips après le premier étaient
  **muets**, avec 248 « écriture: échec » dans le journal. Correctif : un
  encodeur **neuf par session** (`audio_encodeur_neuf`), libéré au repos ; les
  paramètres du flux (extradata compris) sont copiés **une fois** dans
  `e->audio_par` pour les muxeurs. Coût : quelques ms par clip.
- **Le décodeur `pulse` d'FFmpeg bloque à vie** une fois le sink endormi :
  `libavdevice/pulse_audio_dec.c` attend dans `pa_threaded_mainloop_wait` sans
  aucun crochet d'interruption (lu dans la source). C'est pour ça que la capture
  passe par `parec` dans un tube lu avec `poll(100 ms)` : la boucle garde la main
  sur l'état de la session et peut la fermer à tout moment.
- **Le monitor ne délivre rien quand rien ne joue.** Un flux de **lecture muet**
  (`pa_simple`, 100 ms de zéros en boucle) garde le sink réveillé ; il est ouvert
  **par le thread de surveillance**, jamais par le thread audio — ce dernier est
  justement celui qui peut être en attente, le faire fermer serait un
  interblocage. Fermé après ~3 s de repos.
- **L'horodatage audio est par session** : l'origine du clip est `t0`, on jette
  le son capturé avant (marge 100 ms) et `audio_off` aligne le premier
  échantillon sur l'image. « maintenant − t0 » au moment de la lecture est un
  piège : le thread peut découvrir la session en retard, la piste commençait
  alors à la fin du clip.

## Configuration

`~/.config/gablue/recorder.conf`, `clé=valeur`, absente = défaut. Écrite par
`gpad` (réglages intégrés) ou `gablue-manager`.

**Le démon surveille le `mtime` du fichier** (poll 500 ms) : aucun écrivain n'a
besoin de connaître la socket ni d'envoyer `reload` — écrire le fichier suffit.
Le rechargement est **différé** tant qu'un mp4 est ouvert (changer de codec
finaliserait l'enregistrement en cours) ; `status` expose `pending` pour que
l'overlay le dise. `reload` et SIGHUP forcent la même relecture.

- **Un `reload` ne doit pas perdre la résolution de l'écran** : `resolution=source`
  laisse 0x0 dans la config, et la taille réelle n'était posée qu'au démarrage.
  Après la première relecture de `recorder.conf` (le moindre réglage écrit par
  `gpad`/Gablue Manager), `scale_vaapi` recevait `0x0` : graphe refusé, capture
  perdue. `config_res_source` repose la taille de la capture après chaque reload
  **et** après une réouverture de capture. Le même trou, du temps du barème VBR,
  encodait dix fois trop léger (replay à 0,86 Mbit/s, « cible 2 Mbit/s » dans le
  journal, constaté sur gen1 le 29/11/2026) : ce symptôme-là a disparu avec le
  CQP, l'invariant sur la taille reste.

Les variables d'environnement (`RECORD_DIR`, `RECORD_RES`, `RECORD_FPS`,
`RECORD_AUDIO`, `REPLAY_SEC`) restent prioritaires pour le banc.

| Clé | Défaut | Effet |
|---|---|---|
| `codec` | `h264` | `h264` (High, compatible partout) ou `h265` (HEVC Main) |
| `qualite` | `3` | 1-5 = QP 35/30/25/22/20 (qualité constante, presets de gpu-screen-recorder, voir table ci-dessous) |
| `fps` | `flips` | `flips` = AUTO, une frame par changement de scanout (défaut) ; `60`, `120`, `144`… = cadence fixe bornée |
| `replay_sec` | `30` | profondeur du buffer |
| `curseur` | `masque` | `masque` ou `affiche` (mélangé dans la surface, cf. plus haut) |
| `dix_bits` | `0` | `1` = HEVC Main10 (P010), inutile en H.264 |
| `resolution` | `source` | `source` (natif), ou une taille en `LxH` : `1280x720`, `1920x1080`, `2560x1440` — seul levier de poids avec le cran et les fps |
| `audio` | `default_output` | `default_output` ou `none` |
| `auto_replay` | `0` | `1` = replay automatique dès qu'un `.lgp`/`.wgp` tourne |
| `quitter_apres` | `600` | secondes de repos avant que le démon **sorte** (0 = jamais) — voir « Démon au repos » |
| `dossier` | `~/Vidéos/Captures` | sortie des fichiers ; **vide = défaut** (un outil qui « remet par défaut » retire juste la valeur) |

Niveaux de qualité — **qualité constante (CQP)**, le modèle de
gpu-screen-recorder sur AMD/VAAPI : les quatre premiers crans reprennent
**exactement** ses presets (`medium` 35, `high` 30, `very_high` 25, `ultra` 22,
lus dans son source `recorder/video_codec.c`), le cinquième pousse à QP 20. La
même échelle vaut en H.264 et en HEVC, comme chez lui. Aucun plafond de débit :
la taille suit le contenu (gpu-screen-recorder ne plafonne pas non plus).

| Niveau | Nom | QP | base mesurée 1080p60 H.264 | 30 s en 1080p60 |
|---|---|---|---|---|
| 1 | Économique | 35 | ~3 Mbit/s | ~11 Mo |
| 2 | Normale | 30 | ~6,8 Mbit/s | ~25 Mo |
| 3 | Haute (défaut) | 25 (= `very_high`, le défaut de gsr) | ~14 Mbit/s | ~52 Mo |
| 4 | Très haute | 22 (= `ultra`) | ~18,5 Mbit/s | ~69 Mo |
| 5 | Maximale | 20 | ~21 Mbit/s | ~79 Mo |

La colonne « base » est un **ordre de grandeur** (mesuré sur `testsrc2` 1440p60,
converti en bits/pixel), pas une cible : en CQP, c'est le contenu qui décide.
Mesuré ici :

- `testsrc2` 1440p60 : QP 35 → 5,3 Mbit/s, QP 30 → 12,1, QP 25 → 24,5,
  QP 22 → 33,0, QP 20 → 37,6.
- Zelda OoT (Ship of Harkinian, décor chargé) 1440p à ~107 img/s réelles :
  QP 30 → 31,5 Mbit/s, QP 23 → 36, QP 20 → **99,6 Mbit/s** (≈ 45 Go/h). Une
  scène calme pèse dix fois moins ; du grain ou des particules peuvent monter
  bien au-dessus.

**Pourquoi plus de VBR** (07/12/2026) : le barème VBR donnait au contrôle de
débit un budget *par image* dérivé de la cadence DÉCLARÉE. En `fps=flips` on
déclare le rafraîchissement (165 Hz) alors qu'un jeu n'émet que ~107 images/s :
le débit réel plafonnait à ~2/3 de la cible (31 Mbit/s pour 48 visés) et le QP
ne descendait jamais vraiment — **QP 30 constant** sur tous les clips, donc du
flou et des blocs dans les dégradés (ciel, nuages). Un VBR qui monte à 40 Mbit/s
descend bien à QP 24 (mesuré), mais on ne l'atteignait jamais. En CQP, la
cadence déclarée ne touche plus la qualité : elle ne fixe que la cadence
d'émission et le GOP.

**La taille suit le contenu et la résolution.** À QP égal, réduire `resolution`
réduit le volume proportionnellement aux pixels : c'est le seul levier de poids
qui reste. Le downscale est gratuit (VPP côté GPU) mais **bilinéaire** (Mesa
n'expose pas de lanczos) : le texte fin du HUD y perd. Pour un envoi léger :
cran 1 en 1080p60 (~11 Mo/30 s) plutôt que 1440p en `flips`.

## Démon au repos : il sort seul

Mesuré le 02/12/2026 sur ce poste (Navi 44) : au repos le démon ne sert qu'une
socket et garde **`VmRSS = VmHWM = 68 296 ko`**, identique 391 ms après le
démarrage et 33 min plus tard. Répartition : `RssAnon` **12,5 Mo** (tas) et
`RssFile` **55,7 Mo**, c'est-à-dire les pages de `libav*`/`libva` **simplement
mappées et relogées**. Preuve du diagnostic : un python vide qui se contente de
`dlopen` libavutil → libavcodec → libavformat → libavfilter → libavdevice, sans
rien initialiser, passe de 11 à 76 Mo de RSS. Autrement dit, différer l'init
(DRM, VAAPI, AAC) ne gagnerait presque rien : **c'est d'avoir libav chargé qui
coûte**, et tout démon capable de capturer l'a chargé.

D'où la sortie au repos (`quitter_apres`, défaut **600 s**, `0` = jamais) :
`thread_auto` pose `arret` après ce temps sans `rec_demande` ni `replay_demande`.

- **Sortie propre (code 0)** : `Restart=on-failure` ne relance pas — ne pas
  « corriger » en `Restart=always`, ce serait 68 Mo éternels. Elle retire aussi
  le dossier tampon `/dev/shm/gpad-rec-<pid>` (`rmdir`, jamais `rm -rf` : un
  segment encore dedans n'est pas touché) — sans ça chaque session laissait un
  dossier vide dans `/dev/shm`.
- Entre-temps la socket n'existe plus : `recorder.sh status` répond **« inactif
  (démon arrêté) »** (`replay.sh` idem) et l'overlay affiche simplement inactif.
  `recorder.sh`/`replay.sh` le **relancent** à la première demande
  (`assure_daemon`, 391 ms mesurés jusqu'à la socket disponible).
- **Seule exemption : `auto_replay=1`**, qui suppose un démon vivant pour guetter
  l'apparition d'un jeu — c'est le seul réglage qui garde les ~68 Mo au repos.
- Banc : `--quitter-apres 5` ou `QUITTER_APRES=5` (la variable d'environnement
  passe après l'argument, comme les autres `RECORD_*`).

## Protocole de la socket

`$XDG_RUNTIME_DIR/gablue/gpad-rec.sock`, une ligne JSON par message, réponse
synchrone. Remplace **tout** `pgrep`/`killall`/fichier d'état.

```jsonc
// client → serveur
{"cmd":"status"}            {"cmd":"record.start","curseur":"masque"}
{"cmd":"record.stop"}
{"cmd":"replay.start"}      {"cmd":"replay.save"}    {"cmd":"replay.stop"}
{"cmd":"reload"}            {"cmd":"quit"}

// serveur → client
{"ok":true,"recording":false,"replay":true,"replay_sec":30,"ring":18,
 "file":"…/Video_2026-11-20_22-31-04.mp4","t":12.3,"pending":false,
 "curseur":"masque","frames":40,"err":null}
```

`record.start` accepte `curseur` : c'est un réglage **de session**, jamais
écrit dans `recorder.conf`, qui retombe au fichier à `record.stop` — `grec
--nomouse` s'en sert. Le client qui veut du permanent écrit `recorder.conf`
(mtime surveillé) et le démon le fait suivre.

Règles : `record.start`/`replay.start` sont **idempotents** (déjà actif = `ok`
avec l'état courant) ; `record.stop` est **synchrone** (répond après la
finalisation du mp4) ; `replay.save` répond avec le chemin **final** (après
rename) pour que l'overlay n'ait plus à lire un journal ; `pending` dit qu'un
`recorder.conf` modifié attend la fermeture du fichier courant ; `quit` arrête
proprement (finalise l'enregistrement, libère DRM et VAAPI). Le démon peut
**avoir disparu** (sortie au repos, cf. « Démon au repos ») : aucun client ne
suppose la socket présente — `recorder.sh`/`replay.sh` le relancent, `status`
répond « inactif (démon arrêté) ».

`err` porte le **message** de la dernière erreur (chaîne échappée) ou `null` :
il était inversé jusqu'au 06/12/2026 (`""` quand une erreur existait). Le démon
peut **annuler une demande** qu'il ne peut pas honorer (scanout non importable,
capture rejetée) : `recording` retombe alors à `false` **sans** qu'un
`record.stop` ait été envoyé, et `err` dit pourquoi — un client ne doit pas
prendre `recording` pour une promesse éternelle.

`grec` est le client de cette socket pour le clavier et le `.desktop` :

- **`grec` seul = au premier plan** : il démarre (ou rejoint l'enregistrement en
  cours), affiche `REC 00:12 — Ctrl-C pour arrêter` quand la sortie est un
  terminal, et **Ctrl-C arrête en finalisant le mp4** (le `stop` de la socket ne
  rend la main qu'après le moov ; un second Ctrl-C ne coupe pas la
  finalisation). Code de sortie 130.
- `grec toggle` = démarrage/arrêt sans rester attaché : c'est ce que lance
  l'entrée de menu (`Exec=grec --mouse toggle`, sans terminal) — le menu force
  donc le curseur affiché pour la session, quel que soit `recorder.conf`.
- `start`, `stop`, `status`, `save`, `replay start|stop|status`, `dir`.
- `grec --nomouse` / `grec --mouse` = curseur de **cet** enregistrement : le
  drapeau part dans `record.start` (`"curseur":"masque"|"affiche"`, transmis par
  `GPAD_REC_CURSEUR` à `recorder.sh`) et le démon le garde dans
  `curseur_session` — `recorder.conf` n'est **jamais écrit**, et le réglage
  retombe sur le fichier à `record.stop`. Le réglage **permanent** reste
  l'interrupteur de l'overlay / Gablue Manager, qui écrit `recorder.conf`.

Il est **silencieux** (`GPAD_SANS_BIP=1`) et suit `GPAD_REC_SOCK`/`GPAD_REC`
pour le banc.

## Build et banc

Local (Kinoite immuable = pas de `-devel` sur l'hôte) : conteneur `fedora:45`
avec le dépôt **fedora-multimedia** pour `ffmpeg-devel` 9.0.2, c'est-à-dire
**exactement** les sonames de l'image (`libavcodec.so.63`, `libavfilter.so.12`) :

```bash
podman run -d --name gablue-rec-build -v ~/.cache/opencode/gablue-rec-bench:/w:z \
    -w /w registry.fedoraproject.org/fedora:45 sleep infinity
podman exec gablue-rec-build dnf5 -y install gcc make pkgconf-pkg-config \
    libdrm-devel libcap-devel pulseaudio-libs-devel libva-devel \
    mesa-libgbm-devel libglvnd-devel
podman exec gablue-rec-build dnf5 -y config-manager addrepo \
    --from-repofile=https://negativo17.org/repos/fedora-multimedia.repo
podman exec gablue-rec-build dnf5 -y install --enable-repo='*fedora-multimedia*' \
    --allowerasing ffmpeg-devel
# puis : make  (dans une copie montée dans /w)
```

Le `Makefile` lie `libpulse-simple` et `libva` : sans leurs `-devel`, `pkg-config`
échoue et `pulse/error.h` coupe la compilation (constaté 29/11/2026) — mêmes
paquets que `files/scripts/build-rec`, à garder alignés. La conversion EGL
ajoute `gbm`, `egl` et `gl` (d'où `mesa-libgbm-devel` et `libglvnd-devel`) : les
bibliothèques d'exécution (`libgbm`, `libEGL`, `libGL`) sont déjà là, Plasma ne
démarre pas sans elles.

En image : étape dédiée `gablue-rec-build` (`files/scripts/build-rec`),
`COPY --from` de `gpad-rec` et `grec` — l'étape finale n'a **pas** les `-devel`
ffmpeg/libdrm/libcap. La file cap est posée par `files/scripts/post-install`
(`setcap cap_sys_admin+p /usr/bin/gpad-rec`) — **vérifier SELinux** à ce
moment-là (`bin_t` + `cap_sys_admin` n'est pas testé en image).

Banc qualité à lancer avant de juger : `./test-qualite.sh` (4 profils,
sauvegarde/restauration de `recorder.conf`, mesure durée/débit/Go-h/décodage).
Audio compris : chaque clip doit avoir `durée audio ≈ durée vidéo` (`ffprobe
-show_entries stream=codec_type,start_time,duration`).

Banc : `pkexec setcap cap_sys_admin+p ./gpad-rec` une fois par compilation, puis
exécution en utilisateur normal. Scénario complet avec `banc/client.py` :

```bash
./gpad-rec --daemon --replay-sec 6 --socket /tmp/opencode/grec.sock \
    --tampon /dev/shm/grec &
python3 banc/client.py /tmp/opencode/grec.sock     # status, replay, record, quit
```

Mesures de référence à reproduire (1440p, DP-1 à 165 Hz) :

| Ce qui est mesuré | Valeur du banc |
|---|---|
| 60/120/144/240 fps tenus (HEVC, 1440p natif) | 60,1 / 120,1 / 144,1 / 240,1 |
| CPU (boucle complète, 1440p60) | 0,15 s par 5 s ≈ **3 %** |
| Couleurs (PSNR direct vs rouge/bleu permutés) | 26,1 dB contre 16,1 dB |
| Anneau 6 s (1080p HEVC ~6 Mbit/s) | 4,9 Mo en `/dev/shm` |
| Sauvegarde d'un replay de 6 s (remux copie) | ~0,2 s |


## Écarté (et pourquoi)

- **Portail ScreenCast** (capture d'une fenêtre, exclusion de l'overlay) :
  gardé pour la v2, mais le *restore token* est lié à une **fenêtre** — chaque
  relance de jeu rouvre le sélecteur, mur infranchissable à la manette.
- **`ScreenShot2` par frame** : mesuré ~40 ms par capture, compositeur
  verrouillé → 1080p30 au mieux, seulement en repli.
- **`hwdownload` + encodage CPU** : copie 8-33 Mo par frame, aucun intérêt.
- **Lier les fps à `fps_limit` de MangoHud** : c'est un plafond du jeu, pas ce
  que KWin présente, et ça n'existe pas sans MangoHud.
