# Gshine — proto de jeu local streamé dans un navigateur

Projet Gablue : sources dans `src/gshine/` (migré depuis `~/Projets/gshine`
le 24/12/2026). Les anciens noms techniques (variables d'environnement et
hooks de test) restent acceptés en alias de compatibilité, voir plus bas.

**But** : lancer un jeu local (`.lgp`/`.wgp` via `lgplaunch`/`gwine`, ou une
commande libre) dans un **gamescope headless** (aucune fenêtre sur l'hôte),
l'afficher/écouter dans un navigateur en **WebSocket binaire + WebCodecs**
(WebRTC retiré du serveur et du client) et renvoyer la manette du navigateur
vers une manette virtuelle `uinput` Xbox 360.

Statut : **workspace Rust** — Gshine (`Cargo.toml`, `src/*.rs`) : transport
unique WS+WebCodecs (H.264 VAAPI + Opus), capture PipeWire/PulseAudio,
manettes uinput/FF, XTest, tunnel Cloudflare sur demande, icône de
notification (`ksni`) avec menu de copie des adresses ; **cœur partagé**
`core/` (`gshine-core`) : capture/encodage/qualité/transport utilisés aussi
par **gremote** (bureau distant, `remote/` : `gremote-streamd` et
`gremote-client`). `server.py` n'est plus qu'un lanceur mince qui exécute le
binaire Rust (`GSHINE_BIN`, sinon release/debug dans
`~/.cache/opencode/cargo-target`, sinon `cargo build --release`).

## Layout

```
Cargo.toml             workspace (membres ".", "core", "remote") + dépendances Gshine
src/main.rs            CLI, auth, TLS, serveur HTTP/WS, tunnel sur demande, tray, boucle de surveillance
src/server.rs          routes /auth /api/* /ws, sessions WS binaires, qualité adaptative, chat, launch/settings/stop
src/manager.rs         lancement gamescope headless, capture, arrêt arbre, XTest, routage audio, réglages
src/media.rs           réexport de gshine-core::media (cœur partagé)
src/settings.rs        réexport de gshine-core::settings
src/gamepad.rs         manettes virtuelles uinput Xbox 360, force feedback, GamepadSet multi-postes
src/input.rs,keycodes.rs  XTest clavier/souris + mapping touches physiques
src/auth.rs,gamelist.rs,tunnel.rs,tray.rs,util.rs
core/src/media.rs      capture PipeWire/Pulse, encodeur H.264 VAAPI direct (helper GStreamer), splitter, Opus, LiveSource
core/src/gst_helper.py helper GStreamer persistant (key/bitrate/scale/fps à chaud + plafond max-fps PTS)
core/src/stream.rs     file vidéo bornée, fenêtre en vol acquittée, SessionQuality, session encodeur par spectateur, audio Opus
core/src/settings.rs   réglages et courbes de qualité ; core/src/auth.rs constant_eq/token_from_query ; core/src/util.rs
remote/src/bin/streamd.rs  gremote-streamd : screencast KWin + fake_input + WS /ws?token= + audio/bureau + presse-papiers (+ --assistance : consentement local, page web, jeton à usage unique)
remote/src/bin/client/     gremote-client : main.rs, proto.rs (WS), decoder.rs (GStreamer), audio.rs (Opus→pacat), render.rs, transfer.rs (envoi/téléchargement HTTP), wl_dnd.rs (dépôt Wayland wl_data_device)
remote/src/{kwin,output,keymap,clipboard,transfer}.rs  pont KWin Wayland, kscreen-doctor, mapping DOM→evdev, wl-clipboard/uri-list, assainissement/limites/URI de transfert
server.py              lanceur mince -> binaire Rust (mêmes arguments, alias d'env)
web/index.html,app.js,adaptive.js  client WS+WebCodecs + Gamepad API -> WebSocket
web/assistance.html    page du mode assistance à la demande (embarquée dans gremote-streamd par include_str!)
tests/fake_game.py     cible X11 de test : image animée + état de la manette virtuelle
tests/rust_common.py   harnais Python d'intégration (démarre le binaire Rust sur port libre)
tests/                 harnais Python/Node headless (python3 système : websockets, evdev, PIL/Xlib, Playwright)
```

## Cœur partagé et gremote (bureau distant)

- **Un seul cœur** (`core/`) : `media.rs` (capture/encodage VAAPI, Opus,
  `annexb_to_avcc`), `stream.rs` (file bornée, fenêtre d'octets en vol
  acquittée, `SessionQuality`, session d'encodage par spectateur, audio Opus),
  `settings.rs`, `auth.rs` (jeton/`constant_eq`), `util.rs`. Gshine ne
  duplique rien : `src/media.rs`/`src/settings.rs` sont de simples réexports.
- **`gremote-streamd`** (serveur, lancé par `gremote --serve` derrière SSH) :
  capture KWin par `zkde_screencast_unstable_v1.stream_output` de la sortie
  **primaire** (`priority == 1` de `kscreen-doctor -j` ; l'ordre du registre
  Wayland n'est pas celui des priorités — repli première sortie non virtuelle,
  puis `stream_virtual_output` si aucune sortie), entrée par
  `org_kde_kwin_fake_input`, WS axum `/ws?token=` lié à `127.0.0.1` seulement
  (auth jeton éphémère en temps constant), audio Opus capturé sur le moniteur
  du puits par défaut, presse-papiers texte bidirectionnel `wl-paste`/`wl-copy`
  (plafonné 256 Ko, actif seulement pendant la session), resize virtuel par
  `kscreen-doctor`. `--quality 0-100` → débit plafond `qualité × 16000/100`
  kbit/s borné 1,5–16 Mbit/s (75 par défaut → 12 Mbit/s, inchangé). gremote
  reste en **CBR** comme avant (`rate-control=cbr`), avec `max-qp=30` gremote
  seulement (`EncoderConfig.max_qp`/`SessionQuality.encoder_max_qp`, TK-25) :
  premier images moins floues sans changer le débit ni la qualité réelle
  (banc texte 720p60 : PSNR 1re image 32,1 → 38,9 dB, 2e 33,4 → 43,2, 3e
  37,1 → 46,0 ; mouvement 53,6 dB inchangé). **VBR écarté après test réel
  utilisateur** : sur bureau gen1 il sous-alimente (797 kbit/s contre 1225 en
  CBR, P-frames ~2,5 Ko contre ~5 Ko) et la qualité perçue baisse malgré une
  meilleure 1re clé. **Changement sec** (TK-25) : `gst_helper.py` échantillonne la
  luminance NV12 sur une grille 32×18 dans la sonde de pad existante
  (`argv[7]=1` fourni par gremote seulement ; Gshine/auto reste en CBR sans
  détection) et, si l'écart moyen à l'image précédente ≥ 15 (seuil 0,25 s),
  envoie immédiatement `force-key-unit` upstream depuis la sonde : la trame de
  la coupure devient IDR (plein écran 1080p : 20 Ko mesuré sur gen1 ; banc
  coupe texte→bruit : 2e image 30,1 → 34,0 dB, 5e 30,8 → 38,0, 20e 33,3 →
  41,4). Gshine garde le CBR adaptatif et son mode Auto. Défaut **60 i/s max**
  (`fps_cap`, sonde temporelle PTS de `gst_helper.py` : plafonne aussi un
  écran 120/144 Hz). Handshake `GREMOTE-STREAM-READY <port> <kind> <L>x<H>`
  sur stdout (journal inclus), `hello`/`kind`/`resize_ack` en JSON, paquets
  binaires de `ws_packet`.
- **`gremote-client`** (client natif, fenêtre winit 0.30 + softbuffer) :
  rendu BGRx bilinéaire/letterbox, décodeur GStreamer `avdec_h264
  max-threads=1 thread-type=slice` par défaut (1 image de retard, contre 3
  pour `vah264dec` ; surcharge `GREMOTE_H264_DECODER`), préfixe AUD obligatoire
  dans chaque AU et redemande d'image clé toutes les 500 ms jusqu'à la première
  image décodée (bureau statique = une seule clé). Entrée DOM code/abs/wheel/
  boutons, **F11** bascule le plein écran local (bordure `Borderless`, jamais envoyé au distant ; `--fullscreen` au démarrage), `ws_ack`/`ws_ping`, resize virtuel débouncé 250 ms, audio Opus →
  `pacat` (repli `pw-cat`), presse-papiers local, `--token-stdin` (jeton hors
  argv), `--stats`, `--exit-after` (banc). Sortie 0 = fenêtre fermée ; incident
  réseau/serveur = code non nul. La fenêtre initiale vient de `gremote`
  (`window_size_for` : ratio distant réduit à 80 % de l'écran local).
  **Curseur local (TK-24)** : le screencast KWin demande `Pointer::Metadata`
  (`kwin.rs`, jamais `Embedded`). **Piège mesuré sur gen1** : un second
  consommateur PipeWire du nœud KWin (flux Rust ou GStreamer) reçoit toutes
  les images mais affame le pipeline d'encodage après la première image —
  KWin n'a qu'un consommateur utile, contrairement à ce que laissait penser
  RustDesk #16098 ; ne pas recréer de second flux. La forme
  `SPA_META_Cursor` (bitmap RGBA prémultiplié + hotspot, max 384×384) est
  donc lue **dans le pipeline d'encodage existant** : `pipewiresrc`
  (PipeWire) demande déjà `SPA_META_Cursor` ; le crochet C
  `remote/cursor_hook.c` est chargé par `LD_PRELOAD` dans `gst_helper.py`
  (seulement quand gremote fournit `cursor_sink`), intercepte
  `pw_stream_dequeue_buffer` (dlsym `RTLD_NEXT` puis repli
  `dlopen("libpipewire-0.3.so.0")`, libgstpipewire étant en RTLD_LOCAL), lit
  la métadonnée et écrit chaque forme sur le descripteur `GREMOTE_CURSOR_FD`
  (tube UnixStream, `{"width","height","hotx","hoty","rgba"}` RGBA
  prémultiplié base64 ou `{"hidden":true}`). `cursor.rs` dés-prémultiplie,
  calcule l'empreinte FNV-1a bitmap + géométrie + hotspot (`id` hex, jamais
  `spa_meta_cursor.id` fixé à 1 par KWin), déduplique (`CursorTracker` dans
  `CursorShared`, plusieurs encodeurs possibles) et diffuse
  `{t:"cursor", id, width, height, hotx, hoty, rgba}` (RGBA droit base64) au
  **seul changement de forme**, rejoué à une nouvelle connexion WS ;
  `spa_meta_cursor.id == 0` = curseur distant invisible →
  `{t:"cursor",hidden:true}` ; `bitmap_offset == 0` = position seule, le
  crochet garde la dernière bitmap en cache (retour caché→visible).
  Client natif : X11 applique `CustomCursor::from_rgba` ; Wayland greffe un
  `wl_pointer` sur la connexion `wl_display` de winit (`client/wl_cursor.rs`,
  comme `wl_dnd.rs`) — serial du dernier `enter`, surface `wl_shm` ARGB8888
  prémultiplié, `set_cursor(serial, surface, hotx, hoty)` — car winit
  0.30.13 n'applique pas `CustomCursor` côté Wayland. Sur `hidden:true`, le
  client retire la forme et masque le pointeur local (`set_cursor_visible(false)`,
  Wayland `set_cursor(serial, NULL, 0, 0)`), la page met `canvas.style.cursor
  = "none"` ; `visible` le rétablit. Page `web/assistance.html` : même
  message → `canvas.style.cursor = url(data:image/png) hotx hoty`. Le curseur
  local reste visible et net par défaut (aucun curseur distant incrusté dans
  la vidéo) ; les options `--hide-local-cursor` / `--local-cursor` restent
  valables. Crochet installé par `gshine-build` →
  `/usr/lib64/gremote-cursor-hook.so` (surcharge locale
  `GREMOTE_CURSOR_HOOK`), sans lien avec libpipewire (dlsym/dlopen).
- **Bascule physique → virtuelle** : si l'écran physique disparaît, KWin
  ferme le flux (`SourceClosed`) ; `gremote-streamd` crée une sortie virtuelle
  à la taille courante et diffuse `{t:"kind",kind:"virtual",…}` au client, qui
  reprend le resize de la sortie virtuelle. Le serveur `gremote` nettoie
  ensuite les entrées `Virtual-*` de `kwinoutputconfig.json`
  (`forget_virtual_outputs`).
- **Redimensionnement KWin** : changer les caps de `scalecaps` à chaud fige
  `pipewiresrc` de KWin après quelques images (mesuré 29/12/2026 : 0 i/s
  après `scale`) ; `SessionQuality.restart_on_scale` fait donc recréer le
  pipeline d'encodage par `stream.rs` (même nœud PipeWire du screencast, qui
  survit). Gshine garde le changement à chaud (`restart_on_scale=false`,
  `scale` au helper) car gamescope 3.17.2 crashe sur une reconnexion PipeWire
  pendant la peinture. `gst_helper.py` accepte aussi un `max-fps` optionnel
  (argv[6], 0 = aucun) qui plafonne par sonde temporelle sur les PTS
  (algorithme à échéance, ~60 i/s moyen de 60 à 240 Hz source).
- **Mode assistance à la demande (TK-17)** : `gremote-streamd --assistance`
  (lancé par `gremote --serve --assistance` depuis Gablue Manager, jamais par
  SSH) ne démarre **aucune** capture KWin/PipeWire ni pipeline encodé avant
  l'acceptation locale : `start_kwin_session()` n'est appelé que dans
  `POST /api/assistance/decision?action=accept`. Jeton de lien (stdin) à usage
  unique, expirant après 45 min (`GREMOTE_ASSISTANCE_TTL_SECS` pour les bancs),
  demande en attente unique avec délai 45 s
  (`GREMOTE_ASSISTANCE_CONSENT_SECS`) ; lien refusé/expiré/consommé invalidé
  (`410`), jamais rejoué. Jeton d'administration local (variable
  `GREMOTE_ASSISTANCE_ADMIN`, en-tête `X-Assist-Admin`) pour
  `GET /api/assistance/local-status` et `POST /api/assistance/decision` ;
  `GREMOTE_ASSISTANCE_BIND` permet le repli Tailscale/LAN (défaut
  `127.0.0.1`). Routes : `/` sert `web/assistance.html` (aucune info sensible
  avant acceptation), `POST /api/assistance/request?token=` passe
  `waiting → pending`, `GET /api/assistance/status?token=` rend `pending` puis
  remet **une fois** un `grant` à l'acceptation (`accepted`) et répond ensuite
  `410` (jeton consommé) ; `POST /api/assistance/decision?action=refuse|accept`
  (admin) mène à `refused`/`accepted` et démarre la capture seulement pour
  `accept`. Le WebSocket exige le `grant` (usage unique, une seule connexion à
  la fois ; deuxième connexion `409`/`401`), ajoute `peer` (nom d'hôte) au
  `hello` seulement après acceptation, puis la déconnexion de l'utilisateur distant envoie
  `InputEvent::Reset` (`fake_input`) et arrête le serveur (`ended`, nettoyage
  habituel). Aucun jeton complet dans les journaux (`…abcd` seulement dans le
  statut admin pour la boîte locale). La page `assistance.html` décode le
  H.264 WebCodecs (AVCC/Annex B), l'Opus si le serveur en envoie, envoie les
  mêmes messages `key`/`mouse`/`ws_ack` que le client de référence, propose le
  presse-papiers texte par boutons « Copier ici »/« Coller ici » + interrupteur
  (plafond 256 Ko, jamais silencieux) et affiche « Tu contrôles le poste de X »
  d'après le `hello`. Elle est embarquée dans le binaire par `include_str!`
  (`src/gshine/web/assistance.html`) ; le mode classique (sans `--assistance`)
  garde la capture immédiate et l'auth `token`. **Contexte sécurisé
  (30/12/2026)** : `VideoDecoder` (WebCodecs) n'existe qu'en HTTPS ou sur
  `localhost` — vérifié dans Zen 1.28b/Firefox 162 : `http://<IP>` donne
  `isSecureContext=false` et `VideoDecoder` `undefined` (même chose sur
  Chromium 159), donc le message « Chromium requis » était faux. Les liens
  directs LAN/Tailscale sont servis en **HTTPS auto-signé** (`--tls` ou
  `GREMOTE_ASSISTANCE_TLS=1` sur `gremote-streamd`, certificat par IP dans
  `~/.cache/opencode/gshine/assist-{cert,key}-<ip>.pem`, SAN IP du bind +
  localhost, avertissement navigateur à accepter) ; la page vérifie
  `isSecureContext`/`VideoDecoder` avant `POST /api/assistance/request` et
  affiche « Lien non sécurisé : WebCodecs exige HTTPS (ou localhost). » ou
  « Ce navigateur n'expose pas WebCodecs (VideoDecoder). » ; `app.js` et la
  page disent la même chose au lieu de « Chromium requis ».
- **Transfert de fichiers (TK-19)** : canal **HTTP séparé** du WebSocket
  vidéo/entrée (jamais de gel du flux) : `GET /api/files/check?path=`,
  `POST /api/files/upload?path=&overwrite=`, `GET /api/files/download?path=`,
  `POST /api/files/clipboard` (JSON `paths` → `text/uri-list` distant via
  `wl-copy --type text/uri-list`, collage Dolphin), authentifiés par le jeton
  `xfer` remis seulement dans `hello` (après auth WS/acceptation assistance ;
  en-tête `X-Gremote-Xfer`). `remote/src/transfer.rs` (partagé, testé :
  assainissement des noms/chemins contre `..` et chemins absolus, `file://`
  encodé, `text/uri-list` CRLF, destination `~/Téléchargements` sinon
  `~/Downloads` sinon `$XDG_RUNTIME_DIR/gremote-files`, plafonds 2 Gio/fichier
  et 4 Gio/session) ; dépôt serveur atomique (`.gremote-part-*` supprimé par
  garde si annulation/erreur), conflit `409` sans `overwrite=1`, liens
  symboliques distants refusés, aucun fichier exécuté/ouvert. `gremote-client`
  (Wayland natif) : dépôt de fichiers/dossiers sur la fenêtre via un
  `wl_data_device` greffé sur la connexion `wl_display` de winit dans un fil
  dédié (`client/wl_dnd.rs` ; winit 0.30 n'implémente pas le DnD Wayland ;
  backend X11 garde `DroppedFile`), dossiers parcourus récursivement,
  progression en barre + titre, `Échap` annule, confirmation d'écrasement
  `kdialog` (repli `zenity`, sinon refus), `notify-send` à la fin ;
  téléchargement inverse par `Ctrl+Maj+D` sur un `file://`/chemin absolu du
  presse-papiers distant (destination `--download-dir`/`GREMOTE_DOWNLOAD_DIR`,
  défaut `~/Téléchargements`, `.part` nettoyé, confirmation avant écrasement).
  Page web d'assistance : dépôt de fichiers sur la page (XHR + progression +
  Annuler + `window.confirm` avant écrasement), bouton **Télécharger…**
  (chemin prérempli depuis le presse-papiers distant, flux Blob/`download`,
  annulation), mêmes plafonds ; hooks de banc
  `GREMOTE_CLIENT_TEST_DROP`/`GREMOTE_CLIENT_TEST_DOWNLOAD`.
- **Intégration gremote** : `files/system/all/usr/bin/gremote` garde la
  machinerie de session (`gremote-session@`, drop-in KWin `--virtual`,
  polkit) et lance `gremote-streamd` avec `GREMOTE_STREAMD_BIN` /
  `GREMOTE_REMOTE_BIN` surchargeables pour les bancs ; `gremote-client` est
  surchargeable par `GREMOTE_CLIENT_BIN`. `build-gshine` compile tout le
  workspace et installe `/usr/bin/gremote-streamd` et `/usr/bin/gremote-client`.
  Contrat détaillé côté poste → `files/system/AGENTS.md` (§ gremote).

## Lancer

```bash
# installation Gablue : entrée .desktop « Gshine » ou /usr/bin/gshine
gshine --bind 0.0.0.0 --tls

# développement depuis le dépôt Gablue
python3 server.py --game "/chemin/jeu.lgp"          # ou .wgp
python3 server.py --cmd '/usr/bin/python3 tests/fake_game.py'  # test
# équivalent direct : binaire Rust dans ~/.cache/opencode/cargo-target/release/gshine
# client local : http://127.0.0.1:8090/
# LAN / distant : --bind 0.0.0.0 --tls   puis accepter le certificat auto-signé
#   (la Gamepad API exige un contexte sécurisé : HTTPS ou localhost)
# RÈGLE : toute relance du serveur Gshine de l'utilisateur se fait avec
#   --bind 0.0.0.0 --tls (tout en HTTPS : local + LAN 192.168.1.109 +
#   Tailscale 100.64.0.45 ; WebCodecs/Gamepad exigent un contexte sécurisé).
```

Options : `--size 1920x1080`, `--max-size 1920x1080`, `--fps 60`, `--quality auto`, `--port 8090`, `--bind 127.0.0.1`,
`--no-audio`, `--tls` (certificat auto-signé dans
`~/.cache/opencode/gshine/`), `--tls-cert/--tls-key`, `--timeout 30`,
`--idle-stop 300`, `--no-tunnel`, `--tunnel-bin`, `--password`/`--password-file`
(ou `GSHINE_PASSWORD`/`LGPWEB_PASSWORD`). `--transport ws` est accepté ;
toute autre valeur est refusée (WebRTC supprimé).

## Pipeline

```
lgplaunch/gwine (ou --cmd)
  └─ gamescope --backend headless -W … -H … -r FPS -o FPS -- …
       ├─ sortie PipeWire du gamescope → pipewiresrc target-object=<node>
       │    → par session (helper GStreamer persistant) : videoscale → NV12
       │    → vah264enc (CBR, 300 images/clé) → multipartmux → AccessUnits
       │         → /ws binaire (en-tête <BIdB, type 1 vidéo) + video_init
       └─ jeu sur sink nul dédié (PULSE_SINK + redirection PipeWire) → pulsesrc <sink>.monitor
            → S16LE 48 kHz stéréo 10 ms → OpusEncoder (libopus.so.0, 96 kbit/s)
                 → /ws binaire (type 2 audio) + audio_init
Navigateur Jetons WS ← {t:"quality"} + {t:"adaptive"} → SessionQuality par session
Navigateur VideoDecoder → <canvas id="wsCanvas"> ; AudioDecoder → Web Audio
Navigateur Gamepad API → WebSocket /ws {t:"pad"} → VirtualGamepad uinput Xbox 360
Navigateur clavier/souris → WS {t:"key"}/{t:"mouse"} → XTest sur le Xwayland du jeu
Tray ksni (D-Bus) : icône + menu Copier Cloudflare/local/Tailscale (IP rafraîchies 5 s)
```

- **Transport unique WS+WebCodecs (plus de WebRTC)** : le serveur n'ouvre
  aucune `RTCPeerConnection` (dépendance aiortc absente de Cargo.toml) et
  `web/app.js` n'en crée plus. Chaque session WS encode sa vidéo via
  `spawn_video_encoder_direct` (`core/src/gst_helper.py` : `pipewiresrc
  target-object=… → videoconvert/videoscale → capsfilter NV12 → vah264enc
  rate-control=cbr key-int-max=1024 b-frames=0 ref-frames=1 target-usage=1
  constrained-baseline → h264parse config-interval=-1 → multipartmux → fdsink` ;
  Gshine/adaptatif en CBR par défaut, gremote en CBR + `max-qp=30` via
  `h264_encoder_params`/`EncoderConfig.max_qp`/`SessionQuality.encoder_max_qp` ;
  détection de changement sec gremote dans la sonde de pad, `force-key-unit`
  upstream immédiat),
  commandes `key/bitrate/scale/fps` sur stdin sans reconnexion PipeWire) ; un paquet
  binaire = `ws_packet(kind=1|2, seq, sent_ms, flags clé) + H.264 Annex B/Opus`,
  précédé de `{t:"video_init", codec, width, height, sps, pps}` et
  `{t:"audio_init", codec:"opus", sampleRate, channels, frameMs}`. La page
  décode sans MSE avec `VideoDecoder` -> `<canvas id="wsCanvas">` et
  `AudioDecoder` -> Web Audio ; `#transportBadge` masqué en UI (TK-45, état
  dans `__gshineTransport().mode`), `__gshineRequestKeyframe()` envoie
  `{t:"keyframe"}`, `{t:"ws_ping"}/{t:"ws_pong"}` alimentent le RTT adaptatif.
  Qualité/adaptatif, arrêt/relance (nouveau `video_init`), multi-spectateurs
  et reconnexion WS réutilisent l'existant ; file vidéo serveur bornée par
  spectateur (`VideoBacklog`, 6 images : une image clé remplace la file, les
  deltas en retard sont abandonnés et une image clé est demandée, l'audio/texte
  restent prioritaires à l'écriture), file décodeur client bornée
  (`WS_DECODE_QUEUE_HIGH_WATER=6`, resync + attente image clé ; les trames
  attendant la clé ne comptent pas comme congestion décodeur), présentation
  immédiate à la sortie du décodeur, et audio WS borné
  (`WS_AUDIO_MAX_AHEAD_S=0.15`) ; côté serveur le writer abandonne aussi les
  paquets audio de plus de 250 ms (`WS_AUDIO_MAX_AGE_MS`, `stale_audio_packet`)
  pour ne pas envoyer une rafale périmée après un gel réseau/tunnel. Preuve headless :
  `python3 tests/ws_transport_headless.py` (fake_game, canvas animé
  + audio Opus décodé, clé, 2e spectateur WS simultané, arrêt/relance) et
  tests Rust `cargo test` (H264Splitter, ws_packet, fan-out audio, qualité).

- **Accès extérieur HTTPS/WSS (TK-27, tunnel sur demande)** : sans TURN ni
  ouverture de port sur la box, **aucune demande n'est faite au démarrage par
  défaut** : `TunnelManager::init()` laisse l'état `idle` (aucun
  `cloudflared`/SSH), sauf si l'option persistante **Tunnel Cloudflare au
  démarrage (reconnexion auto)** est active (`<cache>/tunnel-autostart`,
  case `#tunnelAutostart` de la page, `POST /api/tunnel/autostart?enabled=1|0&confirm=1`
  local/Tailscale, refusé en 403 depuis le tunnel public) : `init()` demande
  alors Cloudflare immédiatement. L'option activée lance le tunnel tout de
  suite s'il ne tourne pas ; la désactiver l'arrête et le retire du
  démarrage. Cloudflare démarre aussi sur demande explicite (tray, page
  locale/Tailscale ou `POST /api/tunnel/provider?provider=cloudflare&confirm=1`
  local/Tailscale), via un
  `AutoTunnel` (`tunnel.sh --port … --bin …`, `--https` si TLS) qui lit la sortie de
  `cloudflared` (stdout ET stderr fusionnés : cloudflared logue l'URL sur
  stderr), attend la **publication DNS publique** (`wait_for_public_dns`) :
  pour `*.trycloudflare.com`, requêtes UDP directes aux NS autoritaires
  (`kevin`/`marjory.ns.cloudflare.com`, `query_authoritative_a`) toutes les
  250 ms pour éviter le cache négatif DoH (SOA min 60 s, cause des attentes
  de ~60 s), avec repli DoH (`doh_lookup_a` sur
  `cloudflare-dns.com/dns-query`) si UDP/53 bloqué et sans interroger le
  résolveur local pour ne pas y mettre un `NXDOMAIN` en cache ; max 600 s
  par défaut (incident Cloudflare #1835 : publication DNS des quick tunnels
  retardée de 5–15 min ; ne pas recréer un tunnel pendant l'attente, chaque
  nouveau nom repart à zéro), `GSHINE_TUNNEL_DNS_WAIT_SECS`, `0` désactive ;
  repli immédiat si DNS indisponible ou délai expiré),
  puis logue `TUNNEL: lien Cloudflare : <url>` (avec `#token=…` si mot de
  passe actif, fragment non envoyé au serveur), copie le lien au
  presse-papiers (`wl-copy`/`xclip`/`xsel`, `GSHINE_NO_CLIPBOARD=1` coupe) et
  redémarre le tunnel s'il meurt (`url` invalidée puis remise à jour). Même
  attente DoH avant annonce pour Pinggy/tunnl.gg.
  Le quick tunnel est lancé avec **`--protocol http2`** (surchargeable
  `GSHINE_TUNNEL_PROTOCOL`, 26/12/2026). En QUIC (`auto`), le flux 16 Mbit/s
  subissait des rafales de 76–212 ms toutes les 5–10 s (`STUTTER` client
  `age ≈ trou`, serveur régulier, TCP client sans perte) ; une sonde isolée
  en http2 mesurait max 26 ms, mais en partie réelle à 16 Mbit/s http2 s'est
  montré **pire** (28 STUTTER/90 s dont 11 à ~200 ms avec `pression=1` et
  fenêtre de flux serveur pleine, contre 20/160 s surtout 66–88 ms en QUIC).
  Mesure à réglage fixe **Haute 12 Mbit/s** en http2 : 4 STUTTER/60 s
  (84–114 ms), aucun 200 ms. D'où le plafond Auto **12 Mbit/s en accès
  distant** (`isRemoteAccess()` dans `app.js` : hôte non privé/non
  localhost/Tailscale → `maxBitrate=12 Mbit/s`, cran Très haute, échelle 1,0) ;
  LAN/local/Tailscale gardent 16 Mbit/s, le cran fixe Très haute reste 16.
  `tunnel.sh` ajoute `--protocol http2` aux deux variantes quick tunnel (HTTP
  et HTTPS local).
  `--no-tunnel` / `GSHINE_NO_TUNNEL=1` désactivent ; `--tunnel-bin` /
  `GSHINE_CLOUDFLARED_BIN` / `CLOUDFLARED_BIN` ou chemins usuels surchargent
  le binaire. Le lien public est vérifié périodiquement (`probe_tunnel_url`
  via `curl -fsS`, toutes les 60 s par défaut, surchargeable via
  `GSHINE_TUNNEL_CHECK_SECS`) : après deux échecs consécutifs, le tunnel est
  recréé automatiquement (ancien cloudflared arrêté/récupéré, URL invalidée,
  nouveau lien loggé/copié). Un échec de **création** (« status 429 » /
  « 1015 », DNS public non publié après l'attente, ou erreur cloudflared)
  laisse l'état `failed`/`rate_limited` sans URL ni copie : sans l'option de
  démarrage automatique il **s'arrête : aucune relance automatique** (jamais
  de rafale de requêtes Cloudflare), l'utilisateur redemande depuis le tray
  (ou l'API locale) — possible même pendant `starting` (« Relancer la demande
  Cloudflare »), ce qui tue l'ancien `cloudflared` et en lance un nouveau.
  **Avec l'option Tunnel Cloudflare au démarrage active** (`autostart`), les
  échecs de création sont retentés automatiquement avec backoff croissant
  (base `GSHINE_TUNNEL_RETRY_SECS`, défaut 5 s ; DNS non publié ×3, 429 ×12
  plafonné à 900 s) et la perte d'un tunnel actif (processus mort ou deux
  échecs de `probe_tunnel_url`) le recrée après ~2 s. Cause
  connue du DNS non publié : issue `cloudflare/cloudflared#1835` (en cours,
  contournement recommandé = tunnel nommé ; ou Pinggy/tunnl.gg).
  Ne jamais relancer les tests réels de quick tunnel (`tunnel_auto_headless.py`,
  essais manuels cloudflared) en boucle : les tests unitaires/intégration
  utilisent des faux binaires ; un essai réel au maximum, espacé. `curl`
  absent = vérification ignorée sans boucle.
  Le sous-processus est dans sa propre session et tué au groupe
  (SIGTERM puis SIGKILL) au `stop()` du serveur. `tunnel.sh --named` garde le
  jeton dans l'env `TUNNEL_TOKEN` jamais dans argv. Preuves :
  `tests/test_tunnel.py` (intégration binaire avec faux cloudflared et
  presse-papiers simulé), `tests/tunnel_auto_headless.py` (vrai quick tunnel,
  presse-papiers, HTTPS public, nettoyage), tests Rust `tunnel::tests`.
- **Relais de secours Pinggy / tunnl.gg (confirmation explicite)** :
  `TunnelManager` reste en `idle` au lancement (aucune requête réseau) et ne
  démarre Cloudflare ou un relais que sur demande explicite. Pinggy
  (`ssh -p 443 -R0:localhost:<port> ... free.pinggy.io`, option
  `x:localServerTls` si `--tls`, gratuit ~60 min) et tunnl.gg
  (`ssh -n -T -R 80:localhost:<port> ... proxy.tunnl.gg output=json`, gratuit
  5 Go/jour, 24 h max, page d'avertissement navigateur 1×/jour) sont lancés en
  SSH (binaire `GSHINE_SSH_BIN` sinon PATH, clés d'hôte dans
  `<cache>/ssh_known_hosts`) ; URL parsée (Pinggy `.pinggy.link`/`.pinggy-free.link`/`.pinggy.net`,
  tunnl JSON `event=tunnel`) puis santé/vérification/recréation/backoff comme
  Cloudflare, `#token=` et presse-papiers conservés. Bascule uniquement via
  `POST /api/tunnel/provider?provider=pinggy|tunnl|cloudflare&confirm=1`
  (sans `confirm=1` : 400 + log refus ; `--no-tunnel` refuse aussi) ou clic
  sur une entrée tray « Basculer vers … » / « Revenir à Cloudflare » (le clic
  tray vaut action explicite, sans suffixe « (confirmer) ») ; l'ancien
  processus est arrêté/tué avant le nouveau. Pendant une demande Cloudflare
  (`starting`), `fallback_suggested` vaut vrai et le tray propose
  Pinggy/tunnl.gg : basculer annule la demande Cloudflare en cours et tue le
  `cloudflared` en attente. **Pilotage depuis la page web (clients
  locaux/Tailscale, 27/12/2026)** : la section « Options » de
  `#settingsSubmenu` contient `#tunnelOptions` (masqué si accès public/tunnel ;
  avec `--no-tunnel` : statut « désactivé », case grisée et bouton masqué)
  avec case `#tunnelAutostart` « Tunnel Cloudflare au démarrage (reconnexion
  auto) », statut `#tunnelStatus`, lien `#tunnelUrlLink`
  quand actif et bouton `#tunnelRestartBtn` « Créer un tunnel » /
  « Recréer le tunnel » / « Redemander un tunnel » (désactivé pendant
  `starting` pour ne pas relancer la demande DNS en boucle) qui appelle
  `POST /api/tunnel/restart?confirm=1` (relance le relais courant avec une
  nouvelle URL via `TunnelManager::restart_current(true)`, couvre création
  depuis `idle` et recréation depuis `active`). L'API
  `POST /api/tunnel/provider`, `POST /api/tunnel/restart` et
  `POST /api/tunnel/autostart?enabled=1|0&confirm=1` sont autorisées
  pour les clients locaux, LAN et Tailscale (`tunnel_control_allowed` :
  boucle locale sans en-têtes de proxy type `cf-connecting-ip`/
  `x-forwarded-for` et sans hôte public trycloudflare/tunnl/pinggy ; IP
  privées/link-local/`100.64.0.0/10`/`fc00::/7`, IPv4 mappée) et **refusées
  en 403 depuis le tunnel public** (Cloudflare/Pinggy/tunnl.gg ou Internet).
  `/api/status.tunnel` expose `provider`, `state`, `url`, `detail`,
  `fallback_active`, `fallback_suggested`, `autostart`,
  `needs_confirmation` et
  `control_allowed` (calculé par requête, vrai pour un accès direct
  local/LAN/Tailscale y compris MagicDNS `.ts.net`, faux via un relais
  public) ; la page n'affiche les options tunnel que si `control_allowed`.
  Hook `__gshineTunnelState()` (expose aussi `autostart`/`autostartChecked`).
  Preuves `tests/test_tunnel.py`
  (`test_ui_tunnel_options_et_api_locale_tailscale`,
  `test_restart_depuis_page_et_refus_relais_public`,
  `test_autostart_demarrage_persistant_et_arret`,
  `test_autostart_retente_apres_echec`), tests Rust
  `commande_tunnel_locale_ou_tailscale`,
  `autostart_persistance_fichier`,
  `autostart_demarre_au_init_et_s_arrete`. Le tray
  propose aussi « Relancer un nouveau tunnel »
  (`TunnelManager::restart_current(true)`) : arrête le relais courant et en
  démarre un nouveau avec une nouvelle URL (désactivé en `starting`/`--no-tunnel`).
  Preuve `tests/test_tunnel.py` (intégration faux ssh/cloudflared : refus sans
  confirmation, bascule Pinggy puis tunnl.gg puis Cloudflare, anciens PID
  tués, args SSH vérifiés) et tests Rust `tunnel::tests` (dont
  `relance_nouveau_tunnel_simulee`).
- **Icône de notification (tray, ksni/D-Bus)** : `spawn_tray` crée une icône
  Gshine visible tant que le serveur tourne ; icône **rubis bleu brillant
  style Zelda (rupee)** définie en vectoriel dans `assets/gshine-ruby.svg`
  (PNG transparents `assets/gshine-ruby-{32,48,64,128,256}.png` et
  `gshine-ruby.png` 512 pour réutilisation comme icône `.desktop`), embarquée
  au tray via `assets/gshine-ruby-64.rgba` (RGBA 64×64 converti en ARGB32
  dans `make_icon()`). KDE privilégiant `IconName` à la pixmap,
  `icon_name()` vaut `gshine` et l'icône est fournie dans hicolor de l'image
  Gablue (`files/system/all/usr/share/icons/hicolor/{32..512,scalable}/apps/gshine.*`,
  copiée depuis `assets/icons/hicolor` à la migration) pour le tray comme
  pour `Icon=gshine` dans `.desktop` ; **clic gauche** (`activate`) :
  `open_in_browser` (`xdg-open`, repli `gio open`) ouvre le lien Cloudflare
  courant s'il existe (avec `#token=`), sinon l'adresse locale déduite de
  `bind` (`127.0.0.1` si `0.0.0.0`/`::`). Menu (clic droit) :
  « Copier le lien <relais> » (Cloudflare/Pinggy/tunnl.gg, relit toujours
  `state.tunnel_url` courant, avec `#token=` si auth ; **désactivé** et
  libellé générique « Copier le lien (indisponible) » quand aucun service
  n'est choisi ou `tunnel_url` est vide), ligne d'état non
  cliquable « Tunnel <relais> : actif/démarrage/échec — <raison> », entrées
  de bascule de secours quand Cloudflare est `rate_limited`/`failed` ou qu'un
  relais est actif, à l'état `idle` les trois demandes directes avec
  **Cloudflare en première entrée** puis Pinggy/tunnl.gg (la page locale/
  Tailscale ne propose que créer/recréer le tunnel courant), « Relancer la
  demande Cloudflare » pendant
  `starting`, « Redemander un tunnel Cloudflare » en échec ou
  « Relancer un nouveau tunnel » (sans suffixe « (confirmer) » : le clic tray est l'action
  explicite ; relais courant relancé avec une nouvelle URL ; l'échec est
  aussi visible dans le tooltip avec `Détail : …`, le titre et l'état KSNI
  `NeedsAttention`), notifications desktop brèves (4 s, `notify-send`
  `-a Gshine -i gshine`, repli `kdialog --passivepopup`,
  `GSHINE_NO_NOTIFY=1` coupe) à chaque transition du tunnel : demande en
  cours, actif avec lien copié, échec/limite 429, relais actif/indisponible
  (`tunnel_notification`, aucun lien/token dans le corps), « Définir/Changer
  le mot de passe… » (dialogue
  `kdialog --password`, repli zenity/yad ; `AuthManager::set_password` à
  chaud, sessions invalidées, persistance `CACHE_DIR/auth-config.json` 0600
  prioritaire sur CLI/env au démarrage suivant), « Retirer le mot de passe »
  (accès libre immédiat, persistance du retrait), séparateur, « Copier
  l'adresse locale (<ip>) », « Copier l'adresse
  Tailscale (<ip>) » si disponible, séparateur, « Quitter Gshine »
  (`state.shutdown.notify_one()` → même nettoyage propre que SIGTERM : jeu,
  tunnel, sessions WS, manette). Tooltip tray (`title()` + `tool_tip()`) :
  « Gshine — prêt (aucun jeu) » / « Gshine — en jeu : <jeu> » + état
  tunnel/mot de passe/spectateurs, rafraîchi par `tray_state_key`.
  `local_ip`/`tailscale_ip` sont rafraîchis
  toutes les 5 s par `handle.update(...)`. Vérifié en réel via D-Bus (menu,
  copies locale/Tailscale, clic gauche, Quitter ; cf. `tray.rs`).
- **Plein écran PC (TK-40)** : le bouton `#fsBtn` appelle
  `document.documentElement.requestFullscreen()` (repli visuel si l'API est
  refusée) et `fullscreenchange` bascule `body.fs-mode` ; sur PC
  (`!isMobileLayout()`), `body.fs-hide-ui` masque `header`, `#gamesPanel`,
  `#chatPanel`, `#touchPad`, `#mobileGameTools` et `#toasts`
  (`display:none !important`), `.layout`/`main`/`.videoWrap` occupent
  `100vw × 100vh` (ou `100dvh`), la vidéo/canvas plein écran sans arrondi ni
  ombre. Sur mobile, le plein écran ne pose pas `fs-hide-ui` : la manette
  tactile, les outils mobiles et l'en-tête restent disponibles (correction
  signalée 22/12/2026 : « en mode fullscreen sur Android y a pas la manette
  virtuelle »). Échap (ou clic à nouveau) sort du plein écran et restaure
  l'interface + l'état antérieur (`hidden`/localStorage inchangés) ;
  l'état est exposé par `__gshineFullscreenState()` et
  `__gshinePanelsState().fullscreenMode`. Preuve headless `tests/ui_headless.py`
  (desktop : panneaux jeux+chat ouverts avant, tous masqués en plein écran
  avec en-tête display none, main/vidéo = viewport, capture
  `tk40-fullscreen.png`, Échap → en-tête et panneaux restaurés) et
  `tests/mobile_ui_headless.py` (mobile : plein écran garde manette + outils).
- **En-tête mobile complet, options directes et masquage auto (23/12/2026)** :
  en portrait mobile l'en-tête fait **deux rangées centrées** (88 px +
  safe-area) : sur la première, `.brandRow` (logo, qualité, compteurs
  connectés/manettes) dans sa propre colonne de grille à gauche et ▶ ■ ⛶ 🔊 ⚙
  (`#headerPrimary`) à droite ; sur la seconde, jeux (☰), manette tactile
  (🎮), chat (💬, badge `#mobileChatBadge`), clavier (⌨) et rotation (⟳)
  (`#mobileHeaderTools`). Correction 24/12/2026 : `.brandRow` n'est plus en
  position absolue (les compteurs qualité/connectés/manettes chevauchaient les
  boutons sur Android portrait) ; la grille `"brand primary" / "tools tools"`
  est réappliquée en plein écran mobile par
  `body.fs-mode:not(.fs-hide-ui) header { display: grid; }` (la règle
  `display: flex` du plein écran écrasait la grille portrait). Sous 380 px la
  qualité et le titre sont masqués pour garder les deux compteurs lisibles
  (vérifié 360–430 px, plein écran inclus, aucun chevauchement). `#touchPadFloatBtn` est
  dans cet en-tête (plus d'outil flottant sur la vidéo, `#mobileGameTools`
  supprimé). `#mobileGameBtn` bascule la liste des jeux : si `#gamesPanel`
  est déjà ouvert, un second clic le referme. `#fsBtn` est **de nouveau
  visible sur mobile** (pas de plein écran automatique au premier toucher :
  le déclenchement initial a été retiré car il échouait/bloquait sur Android) ;
  plein écran via ⛶ ou via ⟳ (qui entre en plein écran pour verrouiller
  l'orientation). Le bouton ⚙ (`#mobileMenuBtn`, dans `#headerPrimary`) ouvre
  le tiroir avec les options affichées directement (plus de sous-menu replié :
  `#settingsSubmenuBtn` masqué, `#settingsSubmenuBody` ouvert par
  `setMobileSheetOpen`, la croix du panneau ferme le tiroir ; `#chatDock`
  masqué sur mobile, chat via `#mobileChatBtn`). Le tiroir laisse toujours
  au moins 56 px sous lui (`max-height: calc(100dvh - header - 56px)`) avec un
  voile `body.mobile-settings-open::after` ; toucher ailleurs que le tiroir
  ou ⚙ (`pointerdown`/`touchstart` en capture) le referme, y compris sur la
  manette tactile ou la vidéo.
  En jeu (`videoState === "playing"`), l'en-tête se masque après 6 s sans
  interaction (`body.mobile-header-hidden`, annulé si panneau/chat/clavier/
  pseudo ouvert) ; un onglet ⌄ (`#mobileHeaderRevealBtn`, 72×28 en portrait,
  réduit à 40×18 semi-transparent en paysage) ou un toucher dans les 32 px du
  haut le réaffiche (au `pointerup` pour ne pas cliquer un bouton qui
  apparaît). Hook `__gshineMobileUiState()` enrichi (`headerHidden`,
  `headerVisible`, `headerRevealVisible`, `chatBtnVisible`). Vérifié headless
  390×844, 360×640 et 844×390 (pas de débordement, options directes, bascule
  jeux, badges/chat, masquage puis réaffichage, rangées centrées).
- **Poignée de manette mobile (23/12/2026)** : `.pad-handle` du roster est
  borné (`min-width:0; max-width:28px; overflow:hidden`) pour ne plus déborder
  sur `.pad-info`/`.pad-name` (mesure : poignée 28 px, texte à x=54, aucun
  chevauchement).
- **Réveil audio anticipé à l'arrivée sur un jeu en cours (24/12/2026)** :
  `resumeWsAudio()` (appelé par `playVideo()` au chargement/relance et par
  `loadStatus` quand un jeu tourne déjà) crée et tente de réveiller
  l'`AudioContext` immédiatement (`ensureWsAudioUnlocked`) au lieu d'attendre
  la première trame audio : quand le navigateur autorise l'autoplay (origine
  engagée/MEI desktop, geste propagé depuis la connexion), le son démarre sans
  clic et la première trame n'est pas perdue. En cas de blocage (nouvelle
  origine/onglet neuf sans geste), la politique du navigateur reste
  incontournable : l'invite « Cliquez pour activer le son » et
  `markUserGesture` restent en repli (pas de PWA : une adresse Cloudflare
  éphémère change d'origine à chaque tunnel). Garde `audioUnlockGestureAt > 0` :
  un clic sur 🔊 dans les 700 ms suivant le chargement ne reste plus bloqué
  par le délai de déblocage autoplay (`audioUnlockGestureAt` valait 0).
- **Son au premier toucher mobile + invite autoplay (23–24/12/2026)** :
  `markUserGesture` crée/réveille l'`AudioContext` `interactive` dès
  `pointerdown`/`touchstart`/`touchend`/`click`/`keydown` (plus seulement la
  première fois), et `onWsAudioData` réessaie `resume()` (au plus toutes les
  500 ms) tant que l'état n'est pas `running`. Les navigateurs (Zen/Firefox,
  Chrome, Safari) bloquent l'audio sans aucune interaction : la page affiche
  donc `#audioBlockedHint` « 🔊 Cliquez pour activer le son » (et
  `#audioBtn.audioBlocked`) dès que des trames audio arrivent avec un
  `AudioContext` encore suspendu ; le premier geste n'importe où débloque le
  son, et un clic sur 🔊 pendant ce blocage débloque sans couper
  (`audioUnlockGestureAt`, un second clic mute). Hooks
  `__gshineAudioState()` : `audioBlockedByAutoplay`,
  `audioBlockedHintVisible`, `audioBlockedHintText`. Preuve
  `tests/multiview_headless.py` (AudioContext simulé bloqué : invite visible,
  clic 🔊 → `running`, `enabled` reste vrai, invite masquée).
- **Un seul bouton manette sur mobile (23/12/2026)** : `#touchPadBtn` de
  l'en-tête est masqué dans la media query mobile ; seul `#touchPadFloatBtn`
  (dans `#mobileHeaderTools`, visible aussi manette cachée) la bascule.
  Desktop garde `#touchPadBtn`.
- **Clavier tactile en portrait et paysage (23/12/2026)** : en portrait
  `.mobileKeyboard` est ancré dans la bande noire sous la vidéo
  (`bottom: 8px + safe-area`, touches 30 px, 25 px sous 620 px de haut) et
  `#touchPad.keyboard-open` masque la manette tant que le clavier est ouvert
  (classe posée par `setMobileKeyboardOpen`). En paysage mobile il est collé en
  bas (`bottom: 4px + safe-area`) avec fond `rgba(12,18,30,.58)` et touches
  `rgba(40,54,80,.66)` pour laisser voir le jeu derrière.
- **Manette tactile et layout mobile portrait (refonte 26/12/2026, inspirée
  Xbox TAK / Moonlight Duo-nxnative / Steam Link)** : en portrait la vidéo
  n'est plus pleine largeur ni collée en haut : elle est encadrée et centrée
  (`width: min(100%, max(300px, 40vh))`, `aspect-ratio: 16/9`, coins arrondis,
  `--video-top-gap: 8px` / 32 px en-tête masqué ; `--mobile-video-w` sert à
  l'overlay vidéo, à l'invite son et au décalage de `#streamStatsOverlay`),
  et le deck manette occupe toute la zone restante en dessous, fond sombre
  dégradé et séparateur, façon GameBoy/PS Remote Play. Structure HTML/CSS :
  deux `#touchPad .tpSide[data-tp-zone=left|right]` en grille
  `auto 1fr auto` (gâchettes en haut à gauche/droite, clavier central
  `.tpCenter > .tpSmall` Select/Start, croix `.tpDpad` au centre-gauche et
  stick droit au centre-droite, grands stick gauche 144 px / boutons A/B/X/Y
  56 px en losange dans les coins bas) ; tailles en variables CSS
  `--tp-*` avec `clamp()` en portrait et valeurs compactes en paysage
  (`@media (orientation: landscape) and (max-height: 380px)` pour les petits
  écrans). La croix directionnelle est **toujours visible** (plus de bouton
  ＋ ni de `#touchPad.tp-full`). Interactions : **joysticks flottants**
  relatifs sur toute la moitié d'écran (`data-tp-zone`) — un appui sur la
  base garde le centre fixe, un appui ailleurs dans la moitié fait apparaître
  la base sous le pouce (`stick.style.transform`) et l'origine est le premier
  contact ; rayon de course = `baseR - knob/2 - 2`, deadzone radiale 0,08
  remappée linéairement, retour à la base au relâchement ; **croix 8
  directions** tactile sur toute la surface `.tpDpad` (seuils 0,2 / composante
  0,16, diagonales si le ratio des axes ≥ 0,45, glissement fluide, boutons
  visuels synchronisés) ; **glissement du doigt entre A/B/X/Y** (transfert du
  pointeur vers le bouton sous le doigt dans la même `.tpFace`) ; boutons
  tactiles ≥ 48 px en portrait, gâchettes ~50×39, Select/Start ~46×36
  espacés de ~24 px (écart élargi le 26/12 pour éviter d'ouvrir le menu par
  erreur et les éloigner des gâchettes) ; styles
  verre sombre sobres (palette unie A/B/X/Y, pressions bleu accent, halo sur
  le stick actif). Vérifié headless 390×844, 360×740 et paysage 844×390
  (`tests/touchpad_headless.py` : souris, multi-touch, croix diagonale,
  glissement bas, stick flottant testé avec base déplacée et axes > 0,4 ;
  `tests/mobile_tools_headless.py`, `tests/mobile_ui_headless.py` : aucun
  chevauchement, cibles 38×36 min paysage, canvas 32 px sous le ⌄ en en-tête
  masqué, plein écran/rotation conservés). `tests/mobile_ui_headless.py`
  force `GSHINE_WEB_DIR` sur `web/` du dépôt (sinon `find_web_dir` testait la
  copie installée) et ignore les contrôles `display:none` dans la mesure des
  cibles.
- **En-tête mobile masqué par appui hors de l'en-tête (25/12/2026)** :
  `onMobileHeaderPointerUp` masque `mobile-header-hidden` immédiatement au
  `pointerup` quand l'appui est hors `header` (vidéo, zone noire, manette) et
  que le jeu est en cours — avant, chaque appui sur la manette relançait le
  minuteur de 6 s (`onMobileHeaderActivity`), donc l'en-tête ne se masquait
  jamais tant qu'on jouait. Masquage différé au relâchement pour ne pas
  décaler les contrôles sous le doigt pendant l'appui ; les gestes de
  réouverture (⌄) et de fermeture du tiroir réglages (`mobileSheetDismissClickGuardUntil`)
  sont exclus. Vérifié headless : appui sur le canvas en jeu → `headerHidden=true`,
  ⌄ visible, canvas y=32 ; bouton ⌄ réaffiche l'en-tête (y=98).
- **Android : artefacts couleur GPU et écran maintenu allumé (25/12/2026)** :
  - le canvas WebCodecs passait `desynchronized: true` ; sur Android/GPU
    Exynos cela faisait clignoter des pixels multicolores même sur une image
    statique, absents d'un `screenrecord` (donc artefact de composition GPU,
    pas du flux décodé) → `WS_CANVAS_DESYNC` désactive desynchronized sur
    mobile (`isMobileDevice() || isMobileLayout()`), conservé sur desktop.
  - **Screen Wake Lock** : pendant une partie (`playing`, `launching`,
    `waiting` et onglet visible), `syncWakeLock()` demande
    `navigator.wakeLock.request("screen")`, libère le verrou à l'arrêt/fin de
    jeu et quand l'onglet est caché, le redemande au retour visible ; API
    absente ou refus ignorés sans erreur (`wakeLockError`). Hook
    `__gshineWakeLockState()` (`supported`, `wanted`, `active`,
    `requesting`, `acquiredCount`, `error`). Preuve
    `python3 tests/wakelock_headless.py` (mock wakeLock, mobile simulé :
    demande en attente/jeu, un seul verrou, libération à l'arrêt/onglet caché,
    redemande au retour visible, API absente sans erreur).
  - **Coupures / grésillements de son (Android, 25/12/2026)** : trois causes
    corrigées — `audio_session_task` (serveur) rattrapait un retard
    réseau/charge en envoyant jusqu'à 300 ms de trames Opus collées (boucle
    `next_time += 10ms` sans recaler `next_time = now` quand en retard
    >20 ms ; aussi sur `RecvError::Lagged`), la page réagissait à la file
    WebAudio >150 ms en coupant tous les buffers planifiés
    (`stopWsAudioNodes` + reset, silence audible : 86 resyncs / 1958 trames
    abandonnées en ~80 s mesurés sur Android), et surtout
    `ensureWsAudioUnlocked()` remettait `wsAudioNextTime = 0` à **chaque**
    `pointerdown`/`touchstart` (via `markUserGesture`) : sur Android chaque
    appui sur la manette tactile re-planifiait la trame suivante par-dessus
    les buffers en cours (~5 ms de chevauchement = grésillement à chaque
    touche, rare sur PC où l'on clique peu). Désormais le serveur repart de
    `now` dès qu'il est en retard de plus d'une trame (pas de rafale), la
    page abandonne seulement la trame entrante quand la file dépasse
    `WS_AUDIO_MAX_AHEAD_S` sans arrêter les buffers en cours (continuité du
    son, saut de contenu borné), et `ensureWsAudioUnlocked()` ne remet
    `wsAudioNextTime` à zéro que si le contexte audio était suspendu/venait
    d'être créé (pas quand il tourne déjà). Délai audio Android > PC normal :
    latence de sortie du téléphone (`outputLatency` ~24 ms) + Wi-Fi/tunnel,
    d'où un `WS_AUDIO_LEAD_S` conservé à 20 ms pour ne pas l'aggraver.
    Preuve `GSHINE_WEB_DIR=web python3 tests/ws_audio_headless.py` (rafale :
    26 trames entrantes abandonnées, `stops=0`, maxAhead 0,150 s ; temps
    réel : 0 resync/0 perte ; geste tactile : starts 0,020/0,030/0,040 sans
    chevauchement, 0 resync/0 perte) et `ws_congestion_headless.py`.
  - **Menu mobile : plus de clic sur Arrêter (25/12/2026)** : le réaffichage de
    l'en-tête au `pointerup` du bord haut / appui sur ⌄ laissait passer le
    `click` synthétique sur le bouton ■ Arrêter apparu sous le doigt (centre
    en portrait) ; `armMobileHeaderClickGuard()` (450 ms, listener `click`
    en capture) avale ce click unique dans `onMobileHeaderStripReveal` (le
    gestionnaire du bouton ⌄ garde `stopPropagation`). Vérifié headless
    mobile : tap (195,12) après masquage auto → en-tête réaffiché, `#stopBtn`
    0 clic, état reste `playing`.
  - **Menu mobile : fermeture par appui hors du tiroir (25/12/2026)** : le
    pseudo-élément `body.mobile-settings-open::after` est remplacé par un
    vrai voile `#mobileSheetBackdrop` (`z-index: 44`, sous `#headerSheet` à
    45) qui reçoit les taps hors panneau ; `closeMobileSheetOnOutsideTouch`
    (capture `pointerdown`/`touchstart`) et les listeners du voile ferment le
    tiroir, et un garde `click` (450 ms) avale le click synthétique pour ne
    pas actionner un bouton de la manette découvert sous le doigt (hors
    en-tête ; un bouton d'en-tête reste actionnable). Vérifié headless :
    tiroir ouvert puis tap tactile sur le bouton A masqué par le voile →
    `headerSheetOpen=false`, `#touchPad` buttons[0]=0.
- **Outils mobiles (TK-41)** : dans `.videoWrap`, `#mobileGameTools`
  (mobile uniquement) contient deux boutons flottants 40×40 :
  `#rotateBtn` « Passer en paysage/portrait » (demande
  `documentElement.requestFullscreen()` si nécessaire puis
  `screen.orientation.lock('landscape'|'portrait')` ; toast si API
  indisponible, `updateMobileGameToolsUi()` suit resize/orientationchange ;
  `__gshineToggleOrientation()` pour les tests) et `#touchPadFloatBtn` qui
  masque/affiche la manette tactile via `setTouchPadVisible(...)` (même état
  que `#touchPadBtn`, `aria-expanded`, `off`, libération des pointeurs et
  roster ; le bouton reste visible manette cachée pour la réafficher). Hooks
  `__gshineMobileUiState()` (`portrait`, `orientationTarget`,
  `orientationLocked`, `orientationError`, `touchPadVisible`,
  `floatBtnExpanded`, `toolsDisplay`, `fullscreenMode`, `hideUi`) et
  `__gshineTouchPadState().floatBtnExpanded`. Preuve headless :
  `tests/mobile_ui_headless.py` (outils visibles en portrait, clic masque
  puis réaffiche la manette, rotation demande `landscape`, viewport
  844×390 → layout paysage sans débordement avec en-tête/manette/outils,
  retour `portrait`, plein écran mobile conserve manette + outils ; captures
  `mobile-pad-hidden.png`, `mobile-rotate-landscape.png`,
  `mobile-fullscreen.png`).
- **Mobile jeu en cours + manette (TK-47)** : `#mobileHeaderTools` contient le
  bouton `#mobileGameBtn` (span `#mobileGameBtnLabel`) qui affiche le
  nom du jeu courant (`currentGame.name`) ou « Jeux » sans partie, `aria-label`
  « Afficher le jeu en cours : … » / « Afficher la liste des jeux »,
  `aria-expanded` synchronisé par `updateMobileGameButton()` (appelé dans
  `setGamesOpen`, `updateLaunchUi`, `updateMobileGameToolsUi`) ; clic → ferme
  tiroir/chat, ouvre `#gamesPanel` en surimpression et scroll vers la ligne
  sélectionnée/jeu courant. `__gshineMobileUiState()` expose
  `mobileGameLabel`/`mobileGameExpanded`. Manette tactile `#touchPad` restylée :
  voile dégradé bas, boutons en verre sombre à coins arrondis, sticks avec
  anneau radial, gâchettes en capsules, A/B/X/Y ronds avec **palette unie
  sobre** (pas d'arc-en-ciel — précision utilisateur 22/12), pressions bleu
  accent (géométrie remplacée par la refonte du 26/12 ci-dessus ; aucun
  débordement portrait/paysage/petit écran, messages pad inchangés). Preuve
  sans jeu
  `tests/mobile_tools_headless.py` (17 OK : bouton jeu ouvre/ferme panneau,
  label Jeux sans partie, styles manette vérifiés) ; `mobile_ui_headless`
  vérifie le label = nom du jeu courant quand un jeu tourne.
- **Badge technique masqué (TK-45)** : `#transportBadge` reste dans le DOM
  (pour le hook `__gshineTransport().badge = {hidden:true, text:""}` et les
  tests) mais n'est jamais affiché ; `updateTransportSurface()` le force
  `hidden=true`/texte vide. Les textes visibles « WS+WebCodecs » de
  l'overlay/statut sont simplifiés (« Connexion au flux… », « connecté,
  attente de l'image… », « média reçu »). L'info technique reste dans
  `__gshineTransport().mode`/`videoCodec`/`audioCodec`. Tests adaptés :
  `ws_transport_headless.mjs` et `mobile_ui_headless.py` attendent badge
  masqué/texte vide, `test_ws_transport.py` vérifie `transportBadgeEl.hidden
  = true` ; badges qualité Auto et chat (#chatBadge) intacts.
- **Mode souris réel Pointer Lock (TK-63)** : bouton `#mouseGrabBtn` (🖱,
  aria-pressed, désactivé hors WS) dans l'en-tête → `requestPointerLock({unadjustedMovement:true})`
  sur la surface active (repli silencieux sur `requestPointerLock()` si le
  navigateur ne gère pas la souris brute sans accélération) ; en capture, `mousemove` envoie
  `{t:"mouse", kind:"move", rel:[dx,dy]}` (plus d'abs), boutons/molette
  conservés ; sortie sur Échap/pointerlockchange, clic bouton (exitPointerLock),
  erreur pointerlockerror (toast), blur/visibilitychange/fermeture WS, ou
  mouvement de manette physique (axes > 0.12 / bouton) ou tactile
  (`touchPadActive()`) ; côté serveur `XTestInput::flush()` utilise **XFlush**
  (asynchrone) et non plus `XSync` (aller-retour bloquant par événement qui
  créait un backlog en capture souris haute fréquence) ; filtre anti-sauts
  (24/12/2026) : sous Pointer Lock, le clic sur un bouton supplémentaire (clic
  droit maintenu en visée puis clic gauche, ex. GoldenEye Project Midas) peut
  délivrer un pointermove/pointerrawupdate avec un movementX/Y aberrant qui
  envoyait le curseur de visée du jeu en haut à gauche ;
  `pointerLockMovementIsSpike` ignore le mouvement des événements qui changent
  `ev.buttons` (état suivi `pointerLockButtons`) et les sauts invraisemblables
  (> max(200 px, 1/4 de la fenêtre)), consomme l'événement pour ne pas laisser
  le mousemove apparié le renvoyer, et expose le compteur
  `pointerLockSpikesDropped` dans `__gshineInputState()`. **Toast d'erreur
  transitoire supprimé (26/12/2026)** : quand `requestPointerLock({unadjustedMovement:true})`
  échoue puis que le repli standard réussit, le navigateur émet quand même
  `pointerlockerror` ; `pointerLockIgnoreErrorUntil` (800 ms, armé à chaque
  tentative/repli) ignore ce toast intermédiaire « Impossible de capturer la
  souris. » alors que la capture fonctionne, les vrais échecs restant
  signalés par `fail()`/le toast. **Mode souris non
  réel restauré au comportement d'origine (26/12/2026)** : les évolutions
  24–25/12 qui envoyaient les mouvements absolus en deltas relatifs
  (`last_abs` + `XTestFakeRelativeMotionEvent`) puis recalage `XQueryPointer`
  pour que les jeux en souris relative réagissent au clic droit hors Pointer
  Lock ont été retirées à la demande ; `XTestInput::apply_mouse` (abs) fait de
  nouveau uniquement `XWarpPointer` + `XFlush` (pas de XI_RawMotion hors
  capture). Le mode souris réel (Pointer Lock) garde le relatif et le filtre
  anti-sauts. Hooks `__gshineInputState()` enrichi
  (`pointerLock`, `pointerLockElement`, `pointerLockError`,
  `pointerLockSpikesDropped`, `button`), `__gshineTogglePointerLock`,
  `__gshineReleasePointerLock` ; `tests/test_input.py` couvre
  `pointerLockIgnoreErrorUntil`.
- **Manette tactile masquée par défaut sur PC (TK-84)** : `touchPadAutoVisible()`
  exige `isMobileLayout() || isMobileDevice()` en plus de l'absence de manette
  physique ; sur PC la manette tactile n'est plus affichée automatiquement et
  reste disponible via le bouton 🎮 (choix manuel persisté `gshine.touchPad`),
  sur mobile elle reste auto-affichée sans manette physique. Preuves adaptées
  `tests/touchpad_headless.py` (masquée PC par défaut, clic → visible, retour
  auto) et `tests/pads_headless.py`.
- **Texte d'attente du lancement (TK-85)** : l'overlay « Jeu lancé : <nom> —
  la première image arrive… » devient « Jeu lancé : <nom> » /
  « Démarrage de l'affichage… ».
- **Vibrations manette tactile mobile (TK-69)** : en jeu tactile, les
  messages `rumble` du slot tactile local appellent `navigator.vibrate()`
  avec une **impulsion unique plafonnée à 300 ms**
  (`TOUCH_VIBRATION_MAX_MS`) : le navigateur ne module pas l'amplitude et le
  serveur envoie 60 s pour un effet FF continu, d'où des vibrations de
  plusieurs secondes auparavant ; vibrations **désactivées par défaut sur
  mobile** (`rumbleEnabled = !(isMobileDevice() || isMobileLayout())`,
  activables dans Réglages → Manettes et persistées `gshine.rumble`) ;
  `vibrate(0)` au stop/désactivation ;
  `#rumbleToggle` coupe réellement ; API absente (iOS/Safari) ignorée
  proprement ; `__gshineRumbleState()` ajoute `touchSupported`, `touchActive`,
  `touchVibrations`, `lastTouchPattern`. Preuve mobile
  `tests/touch_vibration_headless.py` (vibrate 300, coupé quand option off,
  stop vibrate(0)).
- **Transparence manette tactile mobile (23/12/2026)** : boutons/sticks
  légèrement moins opaques partout ; en paysage mobile le fond de
  `.touchPad`, les boutons (`tpBtn`, gâchettes, petits boutons, croix,
  A/B/X/Y) et les sticks deviennent nettement plus transparents (alpha
  ~0,3–0,6) pour laisser voir le jeu derrière.
- **Animation des sous-menus (TK-75)** : `submenuDropIn` (0,22 s, glissement
  du haut + dévoilement) sur `#gamesPanel:not([hidden])`,
  `aside#chatPanel:not([hidden])` et `.submenuBody:not([hidden])` ;
  `prefers-reduced-motion` coupe.
- **Réglages/options dans le cache client (TK-72)** : `gshine.settings`
  (localStorage) sauvegarde FPS/résolution/qualité/MangoHud via
  `saveClientSettings`/`sendSettingsPatch`, restauré au chargement
  (`applySettings(saved)`, prioritaire sur défauts serveur et preset mobile),
  resynchronisé au serveur à l'ouverture WS ; hook
  `__gshineClientSettingsState()`. Preuve sans jeu
  `tests/client_settings_headless.py`.
- **Réglages partagés entre origines (tunnel/local/Tailscale) (TK-81)** : le
  serveur persiste les réglages choisis dans `CACHE_DIR/client-settings.json`
  (`GameManager.settings_file`, `load_persisted_settings` au démarrage de
  `main_async`, `save_persisted_settings` atomique à chaque `apply_settings`
  changé) et expose `settings_persisted` dans `/api/status`. Côté page, si
  `settings_persisted` est vrai le cache serveur prime et remplit
  `localStorage gshine.settings` ; à l'ouverture WS le cache local n'est
  envoyé que s'il diffère de `serverSettingsSnapshot`. Une nouvelle origine
  (nouveau nom Cloudflare, 127.0.0.1, IP Tailscale) retrouve donc
  FPS/résolution/qualité/MangoHud sans localStorage partagé. Preuve
  `tests/client_settings_headless.py` (nouveau contexte vierge → réglages
  restaurés depuis le serveur).
- **Titres uniformes et croix des 4 sous-menus (TK-82)** : `.panelHeadRow`
  partagé par Liste des jeux, Chat, Réglages & options et Manettes (même
  hauteur 44 px, mêmes polices/padding/bordure, bouton croix
  `.panelCloseBtn` 30×28) ; titres de panneau sans emoji ; `#settingsCloseBtn`
  et `#padsCloseBtn` referment leur sous-menu et persistent l'état ;
  `#mouseGrabBtn` masqué sur mobile (évite le chevauchement avec le tiroir ⚙).
  Preuve `tests/menu_submenus_headless.mjs` (styles/hauteurs, croix).
- **Titres Réglages/Manettes réellement alignés (TK-86)** : les wrappers
  `#settingsSubmenu`/`#padsPanel` reçoivent `.submenuClosed` quand leur corps
  est replié (plus de créneau de gap fantôme) ; en desktop leurs corps
  passent en panneau pleine largeur (`calc(100% + 20px)`, marges négatives,
  `padding: 1px 10px 10px`, fond `var(--panel)`) et `.submenuHead` partage
  `.panelHeadRow` (titre exactement à la même y que Chat/Liste des jeux,
  x=12, 44 px, bordure pleine largeur `var(--border)` bien visible ; TK-89 a
  corrigé le padding-top de 25 à 1 px : y mesurée 263,6 px pour les 4).
  Preuve
  `tests/menu_submenus_headless.mjs` + mesure géométrique headless (4 titres
  44 px, x=12, bordure pleine largeur).
- **Auth auto sur nouveau lien tunnel + sessions persistantes (TK-87)** :
  `AuthManager` génère/charge `CACHE_DIR/auth-link-token` (0600) et persiste
  `CACHE_DIR/auth-sessions.json` ; `public_tunnel_url(..., auth_token)` ajoute
  `#token=…` (fragment non envoyé au serveur/Cloudflare), `AutoTunnel` le
  reçoit quand l'auth est active ; `GET /auth` accepte `X-Token`
  (`check_link_token`, `hmac.compare_digest`) en plus de `X-Password` ;
  `web/login.html` lit `location.hash` (`URLSearchParams`) et authentifie
  automatiquement avant d'effacer le fragment. Une nouvelle adresse
  Cloudflare ne redemande donc pas le mot de passe ; les sessions survivent
  aussi à un redémarrage sur la même origine. Tests `tests/test_auth.py`
  (jeton lien, sessions persistantes, endpoint X-Token) et
  `tests/test_tunnel.py` (#token=).
- **Pseudo/station restaurés du profil serveur (TK-88)** :
  `GET /api/client-profile?key=<empreinte>&[station_id&pc_name]` stocke dans
  `CACHE_DIR/client-profiles.json` (max 200, atomique) le pseudo et la station
  par empreinte d'appareil (`clientDeviceKey()` : UA/platform/langue/écran/
  fuseau/cœurs/tactile, cyrb53, stable entre origines) ; `initPcState()` est
  asynchrone, restaure pseudo + `clientStationId` depuis le serveur si le
  localStorage manque, sinon affiche la demande de pseudo ; `setPcName`/
  `change`/blur enregistrent (debounce 250 ms, flush sur validation).
  Preuve `tests/pseudo_prompt_headless.mjs` (nouvelle origine : pseudo et
  station restaurés, pas de nouvelle demande).
- **Liste des manettes : icônes et flèches (TK-83)** : icône 🎮 sur toutes
  les lignes (poignée locale `.pad-handle.pad-grip` 16 px, spacers y compris
  manette distante), flèches ↑/↓ jamais `disabled` (clair même au bord,
  `aria-disabled` seulement, `reorderPads` garde les bornes), appariement de
  repli d'une entrée locale du roster par nom/index libre si la clé a changé ;
  glisser-déposer et flèches testés par `pad_reorder_two_headless.py` et
  `pads_headless.py`.
- **Titres des sous-menus + ordre Chat (TK-74, complété TK-82)** : titres
  de panneau « Liste des jeux », « Réglages & options », « Manettes »,
  « Chat » (même style `.panelHeadRow`, sans emoji) ; bouton 💬 Chat au-dessus
  de ☰ Liste des jeux dans `#submenuTabs`.
- **Souris au survol sans clic (23/12/2026)** : le mouvement souris, la
  molette et le blocage du menu contextuel sur `#wsCanvas`/`#video` ne
  dépendent plus de `inputCapturing()` (focus) : dès que le pointeur survole la
  surface de jeu, les coordonnées absolues `{t:"mouse", kind:"move", abs}`
  sont envoyées (le clic reste nécessaire pour le clavier et le focus ;
  `mousedown`/`click` focalisent toujours la surface).
- **Masquage auto du curseur sur la vidéo (24/12/2026)** : en lecture
  (`videoState === "playing"`), quand le pointeur est sur `.videoWrap` hors
  contrôles interactifs (`#touchPad`, boutons, liens, champs), le curseur est
  masqué (`cursor: none`, classe `.cursor-hidden`) après
  `GAME_CURSOR_HIDE_IDLE_MS = 2000` sans mouvement ; il réapparaît
  immédiatement au `pointermove`/`pointerdown`/`wheel` et reste visible sur
  l'interface, en attente/arrêt, en pointer lock (déjà masqué nativement) ou
  si l'onglet est caché. Hook `__gshineCursorState()` (`hidden`,
  `hideDelayMs`, `overGameArea`, `classActive`, `cursor`, `videoCursor`) et
  `__gshineInputState().cursorHidden`. Preuve sans jeu :
  `python3 tests/cursor_autohide_headless.py` (visible au mouvement, masqué
  après 2 s sur la vidéo, réaffiché au mouvement, jamais masqué sur
  l'interface, réaffiché hors lecture).
- **Clavier/souris toujours actif (TK-73)** : l'option `#inputToggle`
  (case Clavier/souris) et la persistance `gshine.input` sont supprimées ;
  `inputEnabled = true` par défaut, clic vidéo → capture clavier/souris
  (pointeur libre) inchangée ; au lancement et à la première image (playing),
  `focusGameSurfaceForInput()` donne le focus au canvas si l'élément actif est
  `body` ou le bouton de lancement (jamais un champ texte/select) pour que le
  clavier fonctionne sans clic préalable sur la vidéo ;
  `__gshineSetInput(bool)` reste un hook de test
  (coupe/réactive et libère les entrées). Docs/tests test_input/input_headless
  adaptés.
- **Chat en sous-menu du menu de gauche (TK-71)** : `#chatBtn` (💬 Chat +
  badge) est dans `#submenuTabs` avec le style `.submenuBtn` ; en desktop
  `#chatPanel` est **visible par défaut** et reste affiché en bas de la barre
  gauche (~40% de la hauteur restante sous le menu, la liste des jeux occupe
  ~60% au-dessus ; si la liste est masquée le chat prend la place) sans être
  fermé par les autres sous-menus (`isDesktopSidebarLayout()`,
  `body.chat-closed`/`body.games-closed`, grille 3 rangées
  `auto 3fr 2fr`). Poignée `#chatResizer` en haut du chat : glisser
  (ou flèches ↑/↓) étire/réduit le chat, ratio mémorisé
  `gshine.chatRatio`, double-clic = 40%. Sur mobile il reste exclusif/overlay dans le tiroir ⚙
  (`closeOtherSubmenus` ferme `chatPanel`, `setChatOpen` ferme les autres ;
  `__gshineMenuState().chatOpen`). En plein écran PC il suit le menu
  escamotable à gauche (mêmes animations fsMenuIn/fsMenuOut).
- **Qualité près du logo + compteurs connectés/manettes (TK-66)** :
  `#qualityEffective` est dans `.brandRow` à côté de `<h1>Gshine</h1>` (avec
  `#onlineCount` 👥 N et `#padCount` 🎮 N, `aria-label`/tooltip « Utilisateurs
  connectés : N » / « Manettes connectées : N ») ; le sélecteur
  `#qualitySelect` reste dans Réglages (`[data-settings-group="live"]`) ;
  `#qualityEffective[hidden]` masque réellement hors Auto et après l'arrêt ou
  la fin du jeu (`videoState` `stopped`/`ended`, l'indicateur ne montre plus
  la dernière qualité du flux disparu) ; l'en-tête PC
  affiche `#currentGame` sous le titre ; mobile compact (currentGame masqué,
  compteurs réduits, `#padCount` ajouté, `#qualityEffective` masqué en
  portrait ≤380 px pour laisser la place aux deux compteurs) ;
  `refreshOnlineCount()` interroge `/api/status` toutes les 1,5 s (+
  visibilitychange), met à jour `#onlineCount` (`d.viewers`) et `#padCount`
  (`d.pad_roster.length`, manettes actives de tous les postes + tactiles
  actives) ; les messages WS `roster`/`pad_removed` mettent `#padCount` à
  jour immédiatement ; `__gshineOnlineState()` expose (`count`, `text`,
  `label`, `visible`, `inBrandRow`, `pads`, `padText`, `padLabel`,
  `padTitle`, `padVisible`, `padInBrandRow`). Preuve sans jeu
  `tests/online_quality_headless.py` (desktop+mobile+360 px+plein écran,
  2 clients → 👥 2 puis 1, 1 manette simulée → 🎮 1 puis 0) ;
  non-régression settings_groups, mobile_tools, ui_headless, visual_theme,
  menu_submenus vertes.
- **Focus vidéo sans cadre bleu (TK-70)** : `#video`/`#wsCanvas` retirent
  l'outline (`:focus`/`:focus-visible` → `outline:none!important`), les
  focus visibles des boutons/selects/inputs restent. Preuve
  `tests/ui_headless.py` (`videoFocus.outlineStyle == "none"`).
- **Plein écran PC : chat escamotable avec le menu (TK-67)** : en
  `fs-mode`/`fs-hide-ui`, quand `#chatPanel` n'est pas `hidden`, il apparaît
  en overlay fixe à droite (300 px, z-index 60) avec `fs-reveal-menu` et
  l'animation `fsChatIn` (0,22 s, glissement depuis la droite), puis sort avec
  `fs-reveal-closing`/`fsChatOut` (0,2 s) avant `display:none` ; s'il est
  fermé il reste fermé ; `prefers-reduced-motion` coupe l'animation ; hors
  plein écran le chat reste en colonne. Preuve `tests/ui_headless.py`
  (`chatVisible`, `chatRect.w=300`, animations fsChatIn, chat masqué avec le
  menu).
- **Saisie du pseudo au clavier (TK-80)** : l'écouteur `input` de
  `#pcNameInput` transmet `fromInput: true` à `setPcName` qui ne réécrit plus
  le champ pendant la frappe ; sans ça chaque espace tapé était immédiatement
  trimmé (« Jean Pierre » impossible) et vider le champ réaffichait le pseudo
  par défaut. La normalisation (espaces multiples, trim, max 32) reste
  appliquée à la valeur stockée/diffusée et au `change`/blur ; le pseudo
  garde ses espaces internes. Preuve `tests/pseudo_prompt_headless.mjs`
  (frappe réelle « Jean Pierre », champ vidé resté vide).
- **Pseudo éditable dans le chat (TK-68)** : `#pcNameInput` déplacé de
  `#padsPanel` vers `#chatPanel` (`.chatPseudoRow` sous l'en-tête du chat) ;
  même comportement (saisie immédiate, persistance `gshine.pcName`,
  propagation chat/manettes/roster, max 32, sanitize) ; la fenêtre de chat doit
  être ouverte pour le modifier ; `#pseudoModal` de première connexion
  inchangé ; section Manettes sans champ pseudo. Docs README/AGENTS ;
  tests pseudo_prompt/pads/pad_remove adaptés (ouvrent le chat avant
  `page.fill('#pcNameInput')`).
- **Liste des manettes lisible (TK-65)** : lignes `.pad-row` en cartes
  (fond/bordure arrondis, `flex-wrap`) avec première ligne
  poignée/pastille/actions et `.pad-info` en pleine largeur en dessous
  (`order:10`) ; `.pad-name`/`.pad-pc` ne tronquent plus (retour à la ligne,
  `overflow-wrap:anywhere`, plus d'ellipsis) ; `#padStatus` masqué
  (`display:none !important`) mais conservé/mis à jour pour hooks/tests.
  Preuve `tests/visual_theme_headless.py` (pseudo long non coupé, status
  masqué) + non-régression pads*.
- **Sous-menus exclusifs, boutons masqués à l'ouverture, Manettes dans
  Réglages (23/12/2026)** : la liste des jeux (`#gamesPanel` /
  `#toggleGamesBtn`) et les Réglages & options (`#settingsSubmenu` /
  `#settingsSubmenuBtn`) sont **exclusifs** : ouvrir l'un referme l'autre
  (`closeOtherSubmenus` + `setGamesOpen`/`initSubmenu`, persistance séparée
  `gshine.panels.games`, `gshine.submenu.settings` ; au démarrage Réglages
  prioritaire si les deux prefs sont ouvertes). Le bouton d'un menu **disparaît
  quand celui-ci est ouvert** (`btn.hidden = open` ; croix du panneau pour
  refermer) et réapparaît à la fermeture. Le sous-menu séparé Manettes est
  supprimé (`#padsSubmenuBtn` / `#padsCloseBtn` retirés) : `#padsPanel` /
  `#padsList` / `#padStatus` sont une section dans `#settingsSubmenuBody`. La
  hiérarchie est explicite : le titre de panneau « Réglages & options » reste
  seul gros titre, et les sections `Flux`, `Jeu`, `Options`, `Manettes` sont
  des sous-titres discrets `.settingsSectionTitle` (10 px, majuscules, dim ;
  Manettes n'est plus un second titre de panneau). L'option « Vibrations »
  (`#rumbleToggle`) est dans la section Manettes ; le bouton notifications
  `#notifyToggleBtn` est textuel (« Désactiver/Activer les notifications »),
  plus un emoji 🔔. Le chat desktop
  (`aside#chatPanel`, bas de la barre gauche, `#chatCloseBtn`) masque son
  bouton à l'ouverture ; fermé, un bouton de réouverture `#chatBtn` est ancré
  **en bas de la barre gauche** (`#chatDock` fixed, 300 px,
  `body.chat-closed`, `padding-bottom` de `#gamesPanel` pour ne pas masquer la
  liste) ; sur mobile ce bouton est en bas du tiroir ⚙ ouvert. Hooks
  `__gshineMenuState()` (`gamesBtnHidden`, `settingsBtnHidden`,
  `chatBtnHidden`, `padsOpen` = état Réglages). Preuve
  `tests/menu_submenus_headless.py` (exclusivité jeux/réglages, sous-titres,
  boutons masqués/rouverts, chat en bas, persistance, notifications) ; tests
  pads/pad_reorder/pad_remove/visual_theme ouvrent Réglages
  (`#settingsSubmenuBtn`) pour la liste des manettes ; scripts à jeu ouvrent
  Réglages avant interaction.
- **Refonte visuelle sobre, couleurs slots et qualité (TK-48)** : palette
  sombre sobre (pas d'arc-en-ciel) avec variables `--slot-1..4` (bleu
  #6ea4ff, turquoise #7fd1c1, violet #c1a8ff, ambre #f2c879) et
  `--quality-low/medium/high` ; chaque ligne manette (`data-slot-color`
  1..4/removed) a une pastille `.pad-slot::before` et une pilule colorées
  par joueur, `#padStatus` porte `data-slots`/`data-slot-list` avec pastille,
  la manette tactile `#touchPad[data-slot-color]` teinte sobrement ses
  bordures par slot. `#qualitySelect` porte `data-quality` (cran choisi) et
  `data-effective`/`data-health` en Auto, teinté par cran (Basse/Moyenne/
  Haute/Auto) ; `#qualityEffective` expose `data-health` (`ok`/`congested`
  ambre/`decode` violet) et `data-reasons` ; `__gshineAdaptiveState()` ajoute
  `uiHealth`, `uiReasons`, `selectQuality`, `selectEffective`, `selectHealth`.
  Le bouton liste des jeux `#toggleGamesBtn` est désormais dans
  `#headerSheet` avec la même apparence `.submenuBtn` (☰ Liste des jeux,
  chevron ▾) que ⚙ Réglages & options et 🎮 Manettes ; la section
  `#padsPanel` est déplacée dans le menu `headerSheet` (plus dans la liste
  des jeux) et reste accessible sur mobile via le tiroir ⚙ ; en-tête PC
  `max-height: 85vh`. Preuve sans jeu `tests/visual_theme_headless.py`
  (desktop + mobile : 4 couleurs/pastilles, bouton jeux identique aux
  sous-menus, Manettes dans le menu, couleurs qualité, Auto medium/low et
  état réseau ok/congested, sans débordement mobile) ; non-régression
  ui/mobile/pads/pad_reorder/menu/pseudo/settings/chat/audio headless.
- **Menu épuré, sous-menus repliables et notifications (TK-52)** :
  `#headerSheet` (desktop et tiroir mobile) enveloppe réglages et options
  dans `#settingsSubmenu` (`#settingsSubmenuBtn` ⚙, `aria-expanded`,
  `#settingsSubmenuBody`), et `#padsPanel` dans `#padsSubmenu` (`#padsSubmenuBtn`
  🎮 / `#padsSubmenuBody`) ; ouverture par défaut, état mémorisé
  `localStorage gshine.submenu.settings`/`gshine.submenu.pads`
  (`initSubmenu`). Bouton `#notifyToggleBtn` 🔔/🔕 (`aria-pressed`,
  persistance `gshine.notifications`) coupe réellement `notifyToast` (retourne
  `null`) et affiche un toast à la réactivation ; état exposé par
  `__gshineMenuState()` (`settingsOpen`, `padsOpen`, `notificationsEnabled`,
  `notifyButton`). Les connexions/déconnexions de manettes déclenchent un
  toast temporaire (`Manette connectée`/`Manette déconnectée`, suivi
  `padToastKeys`/`padToastNames` dans `syncPadOrder`, respecte le réglage
  notifications) ; `#padStatus` reste dans la section Manettes. Preuve sans
  jeu `tests/menu_submenus_headless.py` (14 OK : sous-menus repliés/
  persistés, bouton notifications + notifyToast coupé, reload, toasts
  manettes). Docs README/AGENTS ; non-régression ui/mobile/pads/chat/audio/
  pseudo/settings headless vertes.
- **Contrôles tactiles Android sans menu/appui long (24/12/2026)** : les
  boutons de manette tactile et du clavier virtuel ont
  `-webkit-appearance:none`, `-webkit-tap-highlight-color:transparent`,
  `-webkit-touch-callout:none` et `user-select:none` (aussi sur `button` en
  général) ; `touchstart` non passif annulé sur `[data-tp-btn]`,
  `[data-tp-stick]` et `.kbKey` + `contextmenu` annulé sur `button`/`.tpStick`
  pour empêcher le menu contextuel Android et sa vibration haptique quand on
  maintient une touche. `:focus`/`:focus-visible` sans outline sur ces
  contrôles, et `.tpFace .tpBtn.pressed` garde explicitement
  `border-radius:50%` (les boutons ronds A/B/X/Y restent ronds à l'appui,
  sans surbrillance carrée). Vérifié en émulation tactile CDP 900 ms :
  bouton maintenu `pressed`, rayon 50 %, aucun `contextmenu`, relâchement OK.
- **Clavier tactile mobile (TK-53)** : bouton `#keyboardBtn` (⌨) dans
  `#mobileGameTools` (`aria-expanded`) → clavier virtuel `#mobileKeyboard`
  en surimpression (5 rangées AZERTY + flèches/Espace/Entrée/Échap/Tab/
  Maj/Ctrl/Retour, 41 touches `.kbKey[data-code]`, cibles 34 px, au-dessus de
  la manette) ; pointerdown/up/cancel/lostpointercapture envoient
  `{t:"key", code, down}` (codes physiques KeyboardEvent.code) avec
  multi-touches ; fermeture/blur/visibilitychange relâchent les touches
  tenues (`releaseVirtualKeys`). Hooks `__gshineMobileKeyboardState()`,
  `__gshineToggleKeyboard(show)`. Preuve sans jeu `tests/mobile_tools_headless.py`
  (41 touches, ouverture sans débordement, multi-touches ArrowLeft+Space →
  key down, fermeture → key up).
- **Pseudo à la première connexion (TK-49, révisé 23/12/2026)** : plus de
  dialogue `#pseudoModal` au premier login ; si aucun pseudo n'est dans
  `localStorage gshine.pcName` ni dans le profil serveur, `initPcState()`
  attribue automatiquement un pseudo aléatoire `Joueur xxxxxx` (suffixe du
  `stationId`), le persiste (`gshine.pcName` + profil serveur) et le propage
  au chat/manettes/roster ; modifiable ensuite via `#pcNameInput` dans le chat.
- **Plein écran : animation du menu escamotable (TK-62)** : `fs-reveal-menu`
  joue `fsMenuIn` (0.22 s, glissement -100% + fondu) sur `header`/`#gamesPanel` ;
  à la fermeture `fs-reveal-closing` (205 ms) joue `fsMenuOut` (0.2 s) avant
  retrait des classes (`setFsMenuRevealed` gère `fsMenuCloseTimer`) ;
  `__gshineFullscreenState().menuClosing` ; `prefers-reduced-motion` coupe les
  animations. Preuve `tests/ui_headless.py` (animationName fsMenuIn/fsMenuOut,
  fermeture animée puis display none).
- **Liste des jeux en sous-menu refermable (TK-61, revu PC 23/12/2026)** :
  sur mobile le panneau s'ouvre par `#mobileGameBtn` et se referme par un
  second clic ou `#gamesCloseBtn`. Sur PC, la liste `#gamesPanel` est
  **toujours visible** : `#toggleGamesBtn` et `#gamesCloseBtn` sont masqués,
  `setGamesOpen` force l'ouverture en desktop et ignore `gshine.panels.games`,
  ouvrir Réglages ou le chat ne la referme plus.
- **PC : Réglages dans le menu (23/12/2026)** : `#settingsSubmenuBtn` est une
  icône ⚙ dans `.headerGroup.headerPrimary` avec les autres boutons, sans
  `#submenuTabs`. Un clic pose `body.desktop-settings-open` : les **boutons du
  haut restent visibles**, la **liste des jeux et le chat sont masqués**, et
  `#headerSheet` affiche « Réglages & options » **dans le menu de gauche**
  (colonne 300 px, pleine hauteur, scroll si besoin), jamais en surimpression
  sur la vidéo. L'icône ⚙ reste visible et bascule ouverture/fermeture ;
  Échap ou la croix `#settingsCloseBtn` referment aussi. Pas de panneau ouvert
  au chargement en desktop.
- **Qualité Auto en indicateur visuel (TK-60)** : `#qualityEffective` affiche
  3 barres `.qBar` graduées (remplies selon low/medium/high, teintes bleu
  sobre `data-level`, pas d'arc-en-ciel) au lieu du texte « Auto : … » ;
  `aria-label`/`title` portent le libellé complet (« Auto : Moyenne ·
  2,5 Mbit/s »), `textContent` vide ; `__gshineAdaptiveState()` expose
  `uiText` (fallback aria-label), `uiLevel`, `uiBarsOn`. Preuve sans jeu
  `tests/settings_groups_headless.py` (3 barres, 2 allumées en medium,
  aria-label Auto : Moyenne · 2,5 Mbit/s, texte vide, hooks cohérents).
- **Menu épuré : Déconnexion et statut texte retirés (TK-59)** : `#logoutBtn`
  supprimé du HTML/app.js (route serveur `/logout` conservée) ; `#status`
  reste dans le DOM mais `display:none !important` (les hooks/tests qui lisent
  `textContent` continuent de fonctionner, l'utilisateur ne voit que les
  toasts overlay). Docs/tests `test_auth.py`, `ui_headless.py` adaptés.
- **Réordonnancement manettes fiable (TK-58)** : causes corrigées dans
  `web/app.js` : `refreshPadOrderKey()` met à jour `padOrderKey` après
  `reorderPads`/`applyPadDrop` (évite un faux changement au prochain
  `syncPadOrder` 500 ms), `optimisticReorderRoster()` complète les clés
  manquantes au lieu d'abandonner, et `renderPads()` trie les manettes du
  poste local selon `padOrder` (réordonnancement immédiat même si le roster
  serveur n'a pas encore répondu ; les autres postes restent triés par slot).
  Preuve sans jeu `tests/pad_reorder_two_headless.py` : deux manettes
  identiques, flèche ↑ → [1,0], roster serveur slot 1=#2, ordre tenu après
  sync 500 ms, glisser-déposer → [0,1], localStorage et rechargement
  conservent l'ordre.
- **Boutons en icônes (TK-57)** : les boutons importants de l'en-tête sont
  en icônes sobres 40×40 avec `aria-label`/`title` conservés et texte masqué
  (`font-size:0` + `::before`) : ☰ panneau, ▶ Démarrer, ■ Arrêter, ⛶ Plein
  écran, 🎮 Manette tactile, 💬 Chat (badge en coin), 🔊/🔇 Son ; en PC la
  barre d'actions du menu gauche est une rangée flexible d'icônes (plus de
  « ☰ Jeux » textuel). Géométrie/tests UI et mobile inchangés. Le ▶ de
  l'en-tête (`#connectBtn`) lance le jeu sélectionné s'il y en a un
  (`updateLaunchUi` l'active et met `aria-label` « Lancer <jeu> ») ; sans jeu
  sélectionné il connecte le flux (chat/manettes/spectateur) mais affiche
  l'overlay « Aucun jeu sélectionné » + toast au lieu d'un spinner sans fin
  (`connect(showWaiting)`).
- **Plein écran PC : menu au survol du bord gauche (TK-56)** : en plein écran
  PC (`fs-mode` + `fs-hide-ui`), `pointermove` sur les 14 px du bord gauche
  pose `body.fs-reveal-menu` : `header` (colonne gauche en haut) et
  `#gamesPanel` (en bas de la même colonne, 300 px) réapparaissent en overlay
  au-dessus de la vidéo (main fixed z-index 40, menu z-index 60,
  `.layout { display:contents }`). Quand le pointeur quitte la zone (x > 310)
  le masquage est programmé après 350 ms (`scheduleFsMenuHide`) ; `pointerleave`
  fenêtre/blur aussi. Quitter le plein écran (Échap/bouton) retire la classe.
  Hook `__gshineFullscreenState().menuRevealed`. Preuve `tests/ui_headless.py` :
  bord gauche → header 300×440 + jeux 300×360 visibles, souris à x=900 →
  menu masqué (display none) sans quitter le plein écran ; capture
  `tests/2026-12-22/tk56-fullscreen-menu.png`.
- **PC sans barre d'en-tête, menu à gauche (TK-44)** : en desktop (media
  query `(min-width: 721px) and (min-height: 521px), (min-width: 951px)`),
  `body` est une grille `300px minmax(0,1fr) auto` × `auto minmax(0,1fr)`,
  `.layout { display: contents }` place `header` dans la colonne gauche
  au-dessus de `#gamesPanel` (menu vertical : `header` flex column, actions
  en grille 2 colonnes, réglages empilés, max-height 62vh + scroll),
  `main` à droite sur les deux lignes, `#chatPanel` en 3e colonne. Quand le
  panneau jeux est refermé, `body.games-closed` (`setGamesOpen` le pose)
  réduit la colonne à 0, masque le menu et garde `#toggleGamesBtn` en bouton
  flottant « ☰ Jeux » en haut à gauche par-dessus la vidéo (z-index 20,
  accessible au rechargement état refermé) ; la vidéo prend toute la largeur.
  Mobile (même requête que `isMobileLayout()`) inchangé : en-tête compact et
  tiroir. Plein écran PC toujours masqué (`body.fs-hide-ui { display:block }`
  + reset grille). Preuve `tests/ui_headless.py` : header 300×478 à x=0,y=0,
  jeux x=0,y=478 w=300, main x=300 w=980 ; refermé main x=0 w=1280 et bouton
  flottant (8,8,60×34) ; `tests/mobile_tools_headless.py` vert (mobile non
  régressé).
- **Retard audio Android WS (TK-42)** : côté client, `AudioContext` créé avec
  `{ latencyHint: "interactive" }`, file de planification bornée
  (`WS_AUDIO_MAX_AHEAD_S = 0.15`, `WS_AUDIO_LEAD_S = 0.02`) : quand
  `wsAudioNextTime - currentTime` dépasse 150 ms (rafale tunnel/TCP ou
  décodeur qui rattrape), la trame entrante est abandonnée sans couper les
  `AudioBufferSourceNode` déjà planifiés (`wsAudioResyncs`/`wsAudioDropped`
  comptent), puis la trame suivante repart sous la borne ; `onended` retire
  les nœuds joués. Les trames reçues hors contexte `running` sont abandonnées
  (`wsAudioDropped`). **Régulation de dérive** : l'avance planifiée
  (`wsAudioNextTime - currentTime`), qui ne redescendait jamais après une
  rafale et dérivait avec l'horloge de sortie jusqu'au plafond de 150 ms, est
  lissée (`wsAudioAheadSmoothS`, EMA 0,9/0,1) et une accélération douce
  (`node.playbackRate`) est appliquée seulement au-delà de
  `WS_AUDIO_TARGET_AHEAD_S + WS_AUDIO_AHEAD_DEADBAND_S` (30 + 6 ms), bornée à
  `WS_AUDIO_RATE_MAX = 0.002` (+0,2 %, ~3,5 cents, inaudible) avec gain
  `WS_AUDIO_RATE_GAIN = 0.08` et lissage `wsAudioRate` ; `wsAudioNextTime`
  avance de `buf.duration / wsAudioRate`. Jamais de ralentissement sous
  `WS_AUDIO_LEAD_S` ; uniquement le chemin audio (aucun effet sur la
  vidéo/les entrées). `__gshineTransport()` expose `audioResyncs`,
  `audioDropped`, `audioAheadS`, `audioAheadSmoothS`, `audioRate`,
  `audioMaxAheadS`, `audioBaseLatency`, `audioOutputLatency`,
  `audioDecoderQueue` ; `android_4g.mjs` les reporte aussi. Hook de test
  `__gshineTestAudioChunk()`. Preuve headless (sans gamescope) :
  `python3 tests/ws_audio_headless.py` (AudioContext simulé horloge figée :
  rafale bornée sans `stop`, maxAhead 0,150 s ; temps réel 30 trames →
  0 resync, maxAhead 0,020 s ; dérive : 8 trames d'avance ~0,09 s → file
  vidée progressivement vers ~0,05 s en 20 s, taux max ≤ 1,002, 0 resync/0
  perte ; `latencyHint` interactive). Non-régression audio WS :
  `ws_transport_headless.py`.
- **Tunnel Cloudflare sur demande (TK-38)** : au démarrage, `main_async`
  appelle `TunnelManager::init()` — état `idle`, **aucune requête réseau ni
  `cloudflared`** ; ce n'est que sur demande explicite (tray/page ou
  `POST /api/tunnel/provider?provider=cloudflare&confirm=1`) que le
  `TunnelManager` lance un `AutoTunnel` en tâche de fond (n'attend pas pour
  servir local/LAN/Tailscale) qui exécute `tunnel.sh --port <port> --bin
  <cloudflared>` (ajoute `--https` si `--tls`), lit la sortie jusqu'à l'URL
  `https://…trycloudflare.com`, puis loggue `TUNNEL: lien Cloudflare : <url>`
  et copie ce lien dans le presse-papiers (`wl-copy` si `WAYLAND_DISPLAY`,
  sinon `xclip`/`xsel` si `DISPLAY`, timeout 2 s ; log simple si absent sans
  échec). Le transport étant unique WS+WebCodecs, le lien est l'URL racine
  (plus de `?transport=ws`) et porte `#token=…` si l'authentification est
  active. `cloudflared` est cherché via `--tunnel-bin`, env
  `GSHINE_CLOUDFLARED_BIN`/`CLOUDFLARED_BIN`, `~/.cache/opencode/cloudflared-
  linux-amd64`, `~/.local/bin/cloudflared` puis PATH ; introuvable ou échec
  = avertissement, serveur inchangé. Le sous-processus est dans sa propre
  session et `AutoTunnel.stop()` fait SIGTERM au groupe (puis SIGKILL après
  5 s) dans le `finally` du serveur, sans orphelin ; le drain stdout évite
  de bloquer cloudflared. Désactivation : `--no-tunnel`, env
  `GSHINE_NO_TUNNEL=1` (ou `LGPWEB_NO_TUNNEL`, `GSHINE_TUNNEL=0`) ; env
  `GSHINE_NO_CLIPBOARD=1` pour les tests. Tous les harnais de tests
  headless/bench passent `GSHINE_NO_TUNNEL=1` pour ne pas ouvrir de vrais
  tunnels. Preuve headless réelle :
  `python3 tests/tunnel_auto_headless.py` (aucune demande au
  démarrage, demande Cloudflare explicite via l'API, faux `wl-copy` dans
  PATH, vrai quick tunnel, DNS DoH, curl HTTPS avec `ssl_verify_result=0` et
  HTTP 200, presse-papiers = lien, SIGTERM serveur → 0 cloudflared orphelin,
  `GSHINE_NO_TUNNEL=1` désactive). Unités :
  `tests/test_tunnel.py` (parsing URL, `#token=`, CLI `--no-tunnel`/
  `--tunnel-bin`, `--https`, copie presse-papiers simulée, cycle de vie
  `AutoTunnel` avec binaire simulé).
- **Couche low_latency_layer et crash GPU RDNA4 (23/12/2026)** : `LOW_LATENCY_LAYER=1`
  (exporté par `/etc/profile.d/vulkan-low-latency.sh` sur cette image) charge
  `VK_LAYER_KORTHOS_low_latency` et provoque avec vkd3d-proton des timeouts du
  ring compute (`ring comp_1.1.0 timeout`, thread `vkd3d_queue`, `device
  wedged`) sur RX 9060 XT/RDNA4, par ex. Marsupilami 2 ; `gwine` ne transmet
  pas `DISABLE_LOW_LATENCY_LAYER` dans son sandbox bwrap. `GameManager::start`
  retire donc `LOW_LATENCY_LAYER` et pose `DISABLE_LOW_LATENCY_LAYER=1` sur le
  processus gamescope (hérité par gwine/le jeu), ce qui désactive la couche
  pour tous les lancements Gshine sans toucher à l'environnement de l'hôte.
- **Piège vidéo** : ne pas mettre `videorate` dans le pipeline de capture du
  flux gamescope (framerate annoncé `0/1`) — il bloque après la 1re image
  (constaté 16/12/2026). `GameVideoTrack` envoie chaque nouvelle image dès sa
  capture (`wait_video_after(seq)`), sans pacing fixe (TK-10).
- **`pipewiresrc`** : utiliser `target-object=<node id>` ; `path=` est obsolète
  et peut répondre « target not found » sur le nœud gamescope.
- **Pourquoi pas de pacing sur les images** : `GameVideoTrack` envoie chaque
  nouvelle image dès sa capture ; le lissage est fait au niveau des paquets
  RTP par `PacedVideoTransport` (sinon rafales et pertes réseau). Le crédit du
  seau à jetons s'accumule jusqu'à ~40 ms de débit (`BURST_WINDOW_S = 0.04`,
  facteur 3) pour qu'une image ordinaire ou en mouvement parte immédiatement,
  sans laisser passer une image clé entière en rafale (TK-25/19-12).
- **Audio (TK-25)** : découpage et encodage Opus en trames de **10 ms** (480
  échantillons = 1920 octets ; `GshineOpusEncoder`, `frame_duration=10`) au
  lieu de 20 ms ; `pulsesrc buffer-time=10000 latency-time=5000` sur le
  moniteur du sink nul ; file fan-out bornée à 16 chunks (160 ms, même marge
  qu'avant avec 8 × 20 ms) pour que plusieurs spectateurs lisent chacun leur
  curseur sans retard accumulé. Un sink nul PipeWire délivre du silence en
  continu quand le jeu est muet (pas besoin de flux de maintien ici).
- **Manette** : format message `{t:"pad", a:[lx,ly,rx,ry], b:[17], tr:[lt,rt]}`,
  `b` en 0/1 (gâchettes : valeurs 0..1), dpad standard aux index 12-15.
  Deadzone 0,08 et mapping Xbox 360 (SONY=SOUTH/A, etc.) ; identité
  `045e:028e` obligatoire pour SDL/Wine. `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT`
  est posé pour ne laisser que la virtuelle au jeu.
- **Lancement navigateur (TK-2/TK-12)** : le serveur vit sans jeu ; la page
  liste `/api/games` avec choix du tri `#gamesSort` (« Modification récente »
  par défaut, du paquet `.lgp`/`.wgp` le plus récent au plus ancien, ou
  « Nom (A → Z) », préférence `gshine.gamesSort` en localStorage) ; le serveur
  expose `Game.mtime` (epoch s) et trie par mtime décroissant, le client
  applique le choix et affiche la date en infobulle. Sélection d'une ligne
  (surlignée, `#selectedGame`, ou bouton d'action de ligne `.game-launch-btn` :
  ▶ Lancer, ⟳ Remplacer, ■ Arrêter) envoie `{t:"launch", path}` sur le WS ;
  `#currentGame` affiche le jeu en cours. Le bouton principal `#launchBtn`
  reste dans le DOM (masqué, lu par les hooks `__gshineLaunchUi()`/tests) avec
  le même état. `GameManager` lance `lgplaunch` (`.lgp`) ou `gwine` sans
  `--xbox` (`.wgp`), gamescope headless + sink nul + capture ; `LiveSource`
  garde la session WS vivante.
  Un seul jeu à la fois, mais **un nouveau lancement remplace le jeu en cours
  sans cliquer sur Arrêter** : `GameManager.launching` (`_launching`) refuse
  seulement un `launch` concurrent pendant qu'un lancement est déjà en cours
  (« un lancement est déjà en cours — patienter… ») ; si un jeu tourne,
  `_start_locked` arrête proprement l'ancien (`_stop_locked`) puis démarre le
  nouveau et le WS diffuse à tous `{t:"game", state:"starting", replace:true,
  game}` puis `{t:"game", state:"running", replace:true, ...}` (sans
  `stopped`/fermeture des sessions WS ; manette remise à zéro, qualité
  réappliquée à toutes les sessions). Côté page (TK-37) : le bouton principal
  `#launchBtn` s'adapte à la sélection (`launchButtonAction()` →
  `launch`/`replace`/`stop`, exposé par `__gshineLaunchUi().launchAction` et
  `data-action`) : sans jeu « Lancer » ; jeu en cours et jeu sélectionné = jeu
  en cours → « Arrêter » (même action que `#stopBtn` via `requestStopGame()` :
  `{t:"stop"}`, écran noir immédiat) ; autre jeu sélectionné → « Remplacer »
  (remplacement direct sans `stopped`). Pendant un lancement : « Lancement… »
  désactivé ; après arrêt/fin naturelle : « Lancer » avec sélection conservée.
  Le hook `__gshineLaunch(path)` reste un lancement direct (utilisé par les
  preuves de relance), distinct du clic sur `#launchBtn`. Overlay « Lancement
  de … — fermeture du jeu en cours », pause vidéo pendant la bascule puis
  reprise ; échec de remplacement
  alors que l'ancien jeu tourne encore (chemin invalide) : ancien jeu conservé
  et vidéo reprise (`replacePreviousGame`), échec après arrêt : état vidé
  (`msg.replace`). Arrêter (TK-3) remet l'UI prête en conservant la sélection.
  `GET /api/status` donne l'état courant. Si un jeu tourne déjà à l'arrivée
  sur la page, `loadStatus()` connecte automatiquement le stream WS+WebCodecs
  sans clic sur Démarrer. Entrée de test
  `GSHINE_TEST_LAUNCH_CMD` (remplace la commande navigateur ; ancien nom
  `LGPWEB_TEST_LAUNCH_CMD` accepté en alias). `--game`/`--cmd` restent
  acceptés au démarrage. Preuves headless :
  `python3 tests/launch_headless.py` (bouton Arrêter sur le jeu
  sélectionné en cours, clic = arrêt, retour Lancer) et
  `python3 tests/replace_headless.py` (Alpha lancé → bouton Arrêter ;
  sélection Beta → Remplacer ; Beta lancé → Arrêter ; bascule de sélection
  Alpha/Beta ; ancien PID mort, nouveau PID vivant, même WS, flux repris,
  capture `~/.cache/opencode/replace-beta.png`).
- **Interface et panneaux repliables (TK-13)** : refonte CSS sombre douce
  (variables `--panel`/`--accent`, focus-visible, hover/disabled, responsive
  < 720 px en colonne) ; en-tête avec boutons `#toggleGamesBtn` (☰ Jeux,
  `aria-expanded`) et `#chatBtn` (Chat + badge), panneaux `#gamesPanel` /
  `#chatPanel` masqués par `hidden` (la zone `main`/vidéo `flex:1` récupère la
  place) ; état mémorisé dans `localStorage` (`gshine.panels.games`,
  `gshine.panels.chat`), croix `#chatCloseBtn` dans le chat. Le serveur expose
  `started_at` (epoch s) dans `GET /api/status` et dans le message WS
  `{t:"game", state:"running"}` ; la page affiche `En cours : <jeu> · mm:ss`
  (mis à jour chaque seconde, effacé à l'arrêt, reset dans `_stop_locked`).
  Hooks `__gshinePanelsState()` (alias `__lgpWebstreamPanelsState`),
  `__gshineLaunchUi()` expose `gameStartedAtMs`/`elapsedSeconds`. Preuve
  headless : `python3 tests/ui_headless.py` (captures
  `~/.cache/opencode/tk13-ui-*.png`) et `tests/launch_headless.py` (temps écoulé).
- **Overlay vidéo et fin de jeu (TK-15)** : `#videoOverlay` (spinner
  `.spinner`, `#videoOverlayTitle`/`#videoOverlayDetail`) couvre uniquement la
  zone `.videoWrap` (opaque noir, `pointer-events:none`) ; états JS
  `idle`/`launching`/`waiting`/`playing`/`stopped`/`ended` via `setVideoUi`.
  L'overlay reste visible jusqu'à la première image réellement rendue
  (`video.requestVideoFrameCallback` + repli `getVideoPlaybackQuality().totalVideoFrames`
  > baseline et `videoWidth>0`, `readyState>=2`) puis est caché (`playing`).
  Clic **Arrêter** : `clearVideoFrame()` immédiat (`pause`, `srcObject=null`,
  `removeAttribute("src")`, `load()`) + overlay « Arrêté » avant la réponse
  serveur ; flux interrompu → overlay « Flux interrompu » + reconnexion.
  Fin naturelle/crash : `GameManager._watch_proc` détecte la sortie de
  gamescope, `_stop_locked`, puis `on_stopped("process_exit", code)` câblé dans
  `main_async` → `broadcast_json({t:"game", state:"stopped", reason:"process_exit",
  returncode})` + `close_sessions` ; l'UI affiche « Jeu terminé », vide la
  vidéo, réactive Lancer et garde la sélection. Arrêt manuel : `reason:"stopped"`.
  Hooks `__gshineVideoUi()` (alias `__lgpWebstreamVideoUi`). Preuve headless :
  `python3 tests/loading_headless.py` (captures
  `~/.cache/opencode/tk15-*.png`, kill du PID du run sans clic Arrêter).
- **Bascule de remplacement sans image figée (TK-34)** : dès le clic
  Lancer/Remplacer ou la réception `{t:"game", state:"starting", replace:true}`,
  `prepareReplaceSurface()` vide la surface affichée avant l'overlay opaque
  « Lancement de … — fermeture du jeu en cours ». En WS+WebCodecs :
  `blackenWsCanvas()` + `wsSuppressRender=true` + `wsDecodedFrames=0` ; le
  décodeur n'est pas fermé pour pouvoir reprendre l'ancien flux si le
  remplacement échoue avant arrêt ; les frames de l'ancien jeu sont ignorées,
  le nouveau `video_init` réactive le rendu et l'overlay ne se masque qu'à la
  première frame du nouveau flux (`wsDecodedFrames > videoFramesBaseline`).
  Si le remplacement échoue sans arrêt de l'ancien jeu (chemin invalide,
  `replacePreviousGame`), `resetReplaceSurfaceState()` réactive le rendu et
  affiche `showVideoWaiting` jusqu'à la prochaine frame de l'ancien jeu ; si
  l'ancien jeu a été arrêté, la
  surface reste noire et l'état passe à `stopped`. Hooks
  `__gshineVideoUi()` enrichis (`replaceSurfaceCleared`, `wsSuppressed`,
  `canvasNonBlack`). Preuves headless :
  `python3 tests/replace_ws_headless.py` (WS+WebCodecs Alpha→Beta :
  canvas noir/frames 0 dès le clic et pendant `starting/replace`, Beta visible
  à sa première frame, échec chemin invalide → même PID Beta et flux animé
  repris ; captures `tests/2026-12-22/tk34-{alpha,bascule-ws,beta}.png`) et
  `tests/replace_headless.py` (surface vidée dès le clic, flux Beta animé,
  échec chemin invalide → reprise Beta, capture
  `tk34-bascule-ws-replace.png`).
- **Latence vieux Android / file VideoDecoder (TK-35, corrigé 23/12/2026)** :
  en WS+WebCodecs, `handleWsBinary` borne la file du décodeur
  (`WS_DECODE_QUEUE_HIGH_WATER = 6`, cooldown de resynchronisation 250 ms) :
  au-delà, les trames en file sont abandonnées, le décodeur est
  `reset()`+reconfiguré (`wsVideoConfig`) et le client attend une image clé en
  ignorant les deltas (`wsAwaitKeyframe`, demande `keyframe` avec relance
  toutes les 1500 ms), puis reprend sur la clé ; les sorties antérieures au
  reset sont ignorées (`wsMinRenderTs`). Les trames ignorées en attente de
  clé ne sont **plus** comptées dans `wsSkippedFrames` (avant, un seul reset
  entretenait la raison `decodeur` et faisait cascader l'Auto jusqu'à
  400 kbit/s en boucle, même sur Wi-Fi ; observé dans `server.log` le
  23/12/2026 : deux spectateurs bloqués en low 400–625 kbit/s). Un
  `video_init` à configuration identique (redémarrage d'encodeur pour image
  clé) conserve le décodeur existant au lieu de le recréer ; une erreur de
  configuration du décodeur utilise `requestWsKeyframe()` avec backoff (pas
  de tempête de redémarrages). L'audio Opus et les décodeurs ne sont pas
  touchés, et les frames de l'ancien flux ignorées pendant un remplacement
  restent gérées par TK-34. Présentation immédiate à la sortie du décodeur
  (`presentWsPendingFrame` appelé directement dans `onWsVideoFrame`, sans
  `requestAnimationFrame`) depuis le 24/12/2026 : la présentation par rAF
  ajoutait ~6–9 ms (banc 720p60 high : médiane 46 → ~37–40 ms, p95 ~47–52 ms,
  `ws_congestion_headless` sans frame noire ni resync). Le contrôleur
  `web/adaptive.js` reçoit `decodeQueueSize`/`framesDropped` ; côté page,
  surcharge : `jitterThreshold=0.12` (rafales Wi-Fi), `decodeQueueThreshold=6`,
  `decodeCongestionPersistMs=1200` ; baisse ×0,5 et plafond `decodeCeiling`
  sous le cran saturé, désormais re-sondé par paliers (1 min par cran) et un
  abandon isolé de démarrage n'est plus mémorisé ; un plafond « appareil »
  basé sur le retard du timer adaptatif (`loopLagMs`) limite Auto à High
  (11 999 999) sur mobile chargé, sans toucher les PC (détail 26/12/2026
  ci-dessous ; seuils réseau ×0,7/2 s inchangés). Qualité
  fixe : l'utilisateur garde son cran, seule la file est bornée. Profil
  mobile : `isMobileDevice()` (UA Android/iOS/mobile, `userAgentData.mobile`
  ou pointeur grossier + largeur ≤ 950) ; `maybeApplyMobilePreset` ne touche
  plus aux réglages partagés (jeu/qualité). Le plafond de flux mobile forcé
  720p (`stream_size: "1280x720"`) a été retiré le 24/12/2026 (artefacts
  couleur Android : changements d'échelle/décodeur en auto) : le profil mobile
  laisse désormais `stream_size: "auto"` (adaptatif par spectateur), sauf choix
  local explicite `gshine.streamSize`. Hooks `__gshineTransport()` enrichis (`queuePeak`,
  `resyncs`, `skippedFrames`, `awaitKeyframe`), `__gshineClientProfile()`,
  `__gshineStreamSettings()`, `__gshineWsQueueGuard(bool)` (test). H.264
  constrained-baseline reste le défaut (encodage VAAPI matériel) ; VP8
  WebCodecs fonctionne en alternative (`GSHINE_VIDEO_CODEC=vp8
  tests/ws_transport_headless.py` vert) mais n'est pas préféré : le goulot
  observé est le débit de décodage/la file, pas le codec, et VP8 est
  généralement décodé en logiciel sur vieux Android. Preuves headless :
  `python3 tests/ws_slow_decoder_headless.py` (VideoDecoder simulé
  lent, coût proportionnel aux pixels, 24 ns/pixel) : 1920x1080@60 Auto →
  file max 10, âge méd ~72 ms / p95 ~237 ms, resyncs et baisse Auto vers
  Basse 1 399 999 bit/s échelle 0,5 (plafond décodeur) ; les scénarios
  1280x720@60 Haute fixe et 640x360@30 Auto restent couverts par le harnais
  (qualité fixe = seule la file est bornée, 480p/30 stable).
  `python3 tests/mobile_preset_headless.py` (mobile : jeu 1080p60
  Auto inchangé + flux Auto, desktop 1080p60 Auto flux Auto).
  Non-régression : `adaptive_headless.py`, `ws_transport_headless.py` (H264
  et VP8), `replace_ws_headless.py`, `loading_headless.py`, `./check.sh` vert.
- **Résolution de flux par spectateur (23/12/2026)** : le sélecteur
  `#sizeSelect` est renommé « Résolution max du jeu » (gamescope,
  `size`/`max_size`, commun, relance) ; un nouveau sélecteur **Résolution
  flux** (`#streamSizeSelect`, groupe « Réglage immédiat ») règle un plafond
  de résolution **propre à chaque spectateur** (Auto/480p/720p/1080p/1440p/
  2160p, persisté `localStorage gshine.streamSize`, appliqué à chaud sans
  redémarrer le jeu ni toucher les autres spectateurs : un PC en 1080p et un
  mobile en 720p regardent le même jeu 1080p simultanément). Côté serveur,
  `SessionQuality.stream_cap` (`set_stream_cap`, message WS
  `{t:"stream_size", size}`, ack `quality.stream_size`), appliqué par session
  avant l'échelle de qualité : `base = cap_output_size(src, cap)` puis
  `out_dims_for_scale(base, scale)` (ex. source 1920x1080, cap 1280x720,
  medium 0.75 → 960x540 ; high → 1280x720 ; low → 640x360). Le mobile pose
  `1280x720` par défaut sans modifier jeu/qualité. Vérifié : test Rust
  `server::tests::plafond_resolution_par_spectateur` et essai WS réel deux
  spectateurs (1440x810 vs 960x540 en medium).
- **Liste des jeux dynamique (23/12/2026)** : `loadGames()` compare une
  signature (chemin/mtime/nom/type) et ne re-rend `renderGames()` que si la
  liste a changé ; rafraîchissement automatique toutes les 5 s quand l'onglet
  est visible, au retour de focus et sur `visibilitychange` (filtre et tri
  conservés ; une sélection dont le jeu a disparu est effacée). Vérifié
  headless : ajout puis suppression d'un `.lgp` → liste mise à jour sans F5
  (2 lignes puis 1, sélection retirée).
- **Overlay de statistiques du flux (23/12/2026)** : coche `#streamStatsToggle`
  « Afficher les stats du flux » dans le groupe Flux (`#settingsSubmenu`,
  désactivée par défaut, préférence `localStorage gshine.streamStats` +
  profil serveur par appareil `GET/POST /api/client-profile?key=…&stream_stats=0|1`
  pour survivre à un changement d'origine/tunnel).
  Affiche `#streamStatsOverlay` en haut à droite de `.videoWrap` (pointer-events
  none, visible seulement pendant un flux actif) : qualité, résolution + codec,
  images/s, débit, latence `ws_ping`/`ws_pong`, file décodeur, images ignorées
  + resyncs, rafraîchi toutes les 500 ms (`pollStreamStats`) sans toucher aux
  réglages serveur. Hooks `__gshineStreamStatsState()` et
  `__gshineSetStreamStats(bool)`. Vérifié headless avec `fake_game` : décochée
  par défaut/overlay masqué, cochée → valeurs réelles (30,0 images/s, 258
  kbit/s, 320×180 H.264), décochée → masqué, rechargement conserve le choix.
- **FPS de flux par spectateur (23/12/2026)** : le sélecteur `#fpsSelect`
  devient « FPS max du jeu » (30/60, gamescope `-r`/`-o`, commun, relance) ;
  nouveau sélecteur **FPS flux** (`#streamFpsSelect`, groupe immédiat :
  Auto/30/60, persisté `gshine.streamFps`) réglé par spectateur via
  `{t:"stream_fps", fps}` (ack `quality.stream_fps`). Côté serveur,
  `SessionQuality.stream_fps` (`set_stream_fps`) et
  `effective_stream_fps(src.fps, cap)` : si la cadence demandée est sous celle
  du jeu, `run_encoder_for_source` décime les images (intervalle `cap_ts`
  ≥ 0,85/cadence) avant l'encodeur et relance l'encodeur avec
  `EncoderConfig.fps = eff_fps` (changement à chaud, sans toucher au jeu ni
  aux autres spectateurs ; le jeu garde 60 fps, un mobile peut choisir 30).
  Auto = cadence du jeu. Vérifié : test Rust
  `server::tests::fps_flux_par_spectateur` et essai WS réel 60 fps source
  (paquets vidéo 1779 en Auto vs 890 en FPS flux 30 sur la même fenêtre).
- **Arrêt navigateur (TK-3)** : bouton **Arrêter** → WS `{t:"stop"}` →
  `GameManager.stop()` qui suit le kill de l'overlay Gablue (`stop_game_run`) :
  `.wgp` = `SIGKILL` immédiat de tout l'arbre (descendants Wine/bwrap/gwine
  d'abord puis racine, comme `fermer_fenetre` de l'overlay gpad) sans attendre
  le trap `gwine` (arrêt instantané) ;
  `.lgp` = `SIGKILL` des descendants de `lgplaunch` sauf `squashfuse` puis
  attente de sa sortie ; `--cmd` = arbre complet descendants puis racine ; dans
  tous les cas `winedbg` orphelins tués, pipelines arrêtés, sink nul déchargé,
  manette remise à zéro et sessions stream fermées — le serveur web reste
  vivant.
- **Réglages navigateur (TK-4)** : sélecteurs FPS (30/60, défaut 60),
  résolution jeu gamescope (480p 854x480, 720p 1280x720, 1080p 1920x1080,
  défaut 1080p) et qualité (Basse/Moyenne/Haute/Auto, défaut Auto), transmis
  dans WS `{t:"launch", path, fps, size, max_size, quality}` ; défauts CLI
  `--fps`/`--size`/`--max-size`/`--quality` (`DEFAULT_FPS=60`,
  `DEFAULT_SIZE=1920x1080`, `DEFAULT_QUALITY="auto"`,
  `FALLBACK_FIXED_QUALITY="medium"` pour les presets requis) ; `/api/status`
  expose `settings`.
  Qualité = échelle de résolution d'encodage (`encode_size`, 0.5/0.75/1.0) +
  débit cible VP8 (800 k / 2,5 / 6 Mbit/s). `GshineVp8Encoder` remplace
  l'encodeur aiortc (plafond 1,5 Mbit/s, `noise-sensitivity=4` trop mou) :
  plafond 12 Mbit/s, `noise-sensitivity=0`, `cpu-used=-5`, toujours
  `deadline=realtime`/`lag-in-frames=0`. Capture directe en I420 (YUV 4:2:0)
  dès GStreamer (`videoconvert n-threads=4`, ~2 ms au lieu de ~4 ms pour la
  conversion 1080p) : plus de double conversion RGB puis YUV par image,
  padding de lignes (largeurs non multiples de 4) compacté par `pack_i420` ;
  l'échelle de qualité par session (`video_scale`) est appliquée dans
  `GshineVp8Encoder.encode` (thread d'encodage), jamais sur la boucle asyncio.
- **Option MangoHud (TK-16, bascule à chaud 26/12)** : case
  `#mangoHudToggle` libellée « Afficher les perfs du jeu (MangoHud) » (pour
  ne pas la confondre avec « Afficher les stats du flux ») dans le groupe
  « à chaud », décochée par défaut, incluse
  dans `currentSettings()` (`mangohud: bool`) et transmise au WS `launch`
  (`raw_settings` accepte `mangohud`) ; `GET /api/status` l'expose dans
  `settings` ; CLI `--mangohud` (défaut faux) alimente
  `GameManager.default_settings`. `normalize_settings` valide `mangohud`
  strictement booléen. `build_gamescope_command` n'ajoute **pas**
  `--mangoapp` : l'overlay passe uniquement par la couche du jeu. Un
  `--mangoapp` en plus provoquait un **double overlay** sur les `.wgp` (gwine
  voit `MANGOHUD=1` et enveloppe Wine avec `mangohud` en plus du MangoApp de
  gamescope). **MangoHud est toujours préchargé** (`MANGOHUD=1` +
  `GSHINE_MANGOHUD=1`) afin de pouvoir basculer sans relancer : une couche
  Vulkan/OpenGL ne peut plus être ajoutée après le démarrage du processus.
  `MANGOHUD_CONFIG` reçoit `read_cfg,no_display=0|1` (concaténé après
  l'éventuel `MANGOHUD_CONFIG` hérité) : `read_cfg` est **obligatoire** pour
  que `~/.config/MangoHud/MangoHud.conf` (config unique de gpad/Gablue
  Manager : `horizontal`, `fps_limit`, couleurs, `toggle_hud=Shift_R+F12`…)
  reste lu ; les clés passées dans `MANGOHUD_CONFIG` sont réappliquées après
  le fichier et gagnent. `MANGOHUD_CONFIGFILE` est aussi posé au chemin absolu
  du fichier du joueur s'il existe et si l'environnement ne l'a pas déjà fixé
  (MangoHud 0.8.4 ne revient pas sur `$HOME/.config` dès que
  `XDG_CONFIG_HOME` est posé, et un script de jeu peut le rediriger ;
  `mangohud_configfile_path` testé par `cargo test`). **Gshine ne modifie jamais `MangoHud.conf`** ; seule
  la visibilité (`no_display`) est surchargée le temps du processus Gshine,
  donc pendant un flux la case Gshine décide de l'affichage même si gpad a
  coché « Masqué » globalement (le reste de la config gpad s'applique). Limite
  connue : des clés legacy `mangohud_layout`/`fps_limit` restantes dans les
  options gwine/LGP réécriraient `MANGOHUD_CONFIG` sans `no_display`.
  Pendant un jeu, changer `mangohud` dans `apply_settings` ne met plus en
  attente : `GameManager.toggle_mangohud_hot()` injecte `Shift_R+F12` par une
  connexion `XTestInput` dédiée (maintenu ~220 ms, `check_keybinds` de
  MangoHud lit toutes les 100 ms), `active_settings.mangohud` est mis à jour,
  log `MANGOHUD: stats en jeu affichées|masquées à chaud (sans relance)`.
  Preuve headless : `python3 tests/mangohud_headless.py` (vkcube, un seul
  lancement, captures `tk16-off.png` / `tk16-on.png` / `tk16-off2.png`, zone
  haut-gauche sans pixels clairs puis activée puis masquée, même PID, logs
  sans `--mangoapp`).
- **Mode qualité auto (TK-17)** : option `"auto"` acceptée par
  `normalize_settings`/CLI (`--quality auto`) ; `auto` est désormais le défaut
  (`DEFAULT_QUALITY`), le preset fixe de repli reste `medium`.
  Contrôleur client `web/adaptive.js` (UMD `GshineAdaptive`, testable sous Node)
  inspire RTT/MACCA : départ 2,5 Mbit/s (Moyenne, échelle 0,75), plafond
  16 Mbit/s (cran fixe Très haute, échelle 1,0), plancher 400 kbit/s
  (Basse, 0,5), seuils de
  cran effectif 1,4 Mbit/s (Moyenne), 6,0 Mbit/s (Haute — auparavant 3,9 : le
  passage 0,75→1,0 y baissait le débit par pixel sous celui de la Moyenne,
  d'où une image High parfois moins bonne) et 12,0 Mbit/s (Très haute) ;
  4 crans dans le sélecteur (`low`, `medium`, `high`, `veryhigh` « Très
  haute » 16 Mbit/s, plus `auto`), indicateur Auto à 4 barres ; baisse ×0,7 après
  ~2 s de congestion persistante (pertes > 4 %, RTT > 250 ms, jitter > 0,05,
  jitter buffer > 180 ms), hausse progressive type CUBIC après ~1 s stable,
  au plus un changement par seconde. L'horloge CUBIC part de `lastDecreaseAt`
  s'il existe, sinon du début de session (`startedAt`) : sans baisse préalable
  le gain restait bloqué au minimum 5 %/s (≈29 s pour High) ; désormais High
  en ~6 s et plafond 16 Mbit/s (Très haute) en ~10–11 s (toujours +25 %/s max, test
  `adaptive_controller_test.cjs::testMonteeAutoRapideSansBaissePrealable`).
  **Démarrage sans détour par Basse** : la page marque les échantillons des
  7 premières secondes après la première image (`wsPlaybackStartedAt`,
  `metrics.startup`) ; le contrôleur ignore alors les raisons de cadence
  (`gel`, `jitter`, `jitter_buffer`, `pic`) dues au chargement du jeu, tout en
  gardant `rtt`, `pertes`, `serveur` et `decodeur`. Au lancement, Auto passe
  donc directement de Moyenne à Haute sans chute en Basse ni remontée de
  20 s (`testDemarrageIgnoreCadence`). La pression de file serveur
  (`serverPressure`/`pressure_ms`) et les trous de présentation avec âge
  (`stutterMaxMs`/`stutterAgeMs`) restent des **télémétries** : un premier
  essai de baisse douce dessus (26/12 18h) a été retiré après mesure (tunnel
  avec hoquets ~100 ms même à 8 Mbit/s alors que le client direct local était
  fluide à 16 Mbit/s — c'est la gigue du tunnel, pas le débit ; Auto restait
  bloqué en Haute/Moyenne). Seule une vraie perte serveur
  (`serverDropped`) baisse encore, avec baisse ×0,75, plafond
  `rateCeiling` tenu 60 s puis re-sondé +3 %/min. `availableIncomingBitrate` est
  volontairement **ignoré** (19/12/2026) : selon le navigateur il reflète le
  débit réellement reçu et chute sur une scène calme/statique ou un
  chargement, ce qui déclenchait une cascade jusqu'à 400 kbit/s (image très
  floue) sans aucune perte ; le serveur journalise désormais les raisons
  (`QUALITE: ... auto débit=... (pertes, rtt)`). La page
  échantillonne le contrôleur toutes les **250 ms**
  (`ADAPTIVE_SAMPLE_INTERVAL_MS`, au lieu de 500 ms : détection congestion/
  décodeur 250 ms plus tôt, seuils de persistance et min 1 s inchangés) et
  envoie WS
  `{t:"adaptive", bitrate, reasons}` seulement en mode auto et affiche
  `#qualityEffective` (« Auto : Moyenne · 2,5 Mbit/s ») ; serveur : borne le
  débit, calcule le cran/échelle par session (`ViewerSession.quality_mode`,
  `effective_quality`, `video_bitrate`, `video_scale`), l'encodeur de la
  session applique l'échelle (`video_scale` propagé par `ViewerSession`), acquitte `{t:"quality", mode:
  "auto", effective, bitrate, scale}` et journalise `QUALITE` ; en cran fixe,
  les messages adaptatifs sont ignorés. `AppState.apply_run_quality` configure
  toutes les sessions au lancement. Hooks `__gshineAdaptiveState/Feed/Pause/
  Reset` (alias `__lgpWebstream*`). Preuve headless :
  `python3 tests/adaptive_headless.py` (fake_game, congestion
  simulée puis récupération jusqu'à 16 Mbit/s, capture
  `~/.cache/opencode/tk17-auto.png`).
- **Couper le son arrête l’envoi audio serveur (23/12/2026)** : le client
  envoie `{t:"audio", enabled:bool}` à l'ouverture WS et à chaque bascule 🔊/🔇 ;
  côté serveur `VideoCtl.audio_enabled` fait que `audio_session_task` draine
  les chunks sans encoder ni envoyer d'Opus (0 paquet pour cette session, pas
  seulement ignoré côté navigateur) ; à la réactivation l'envoi reprend au
  chunk suivant. Le client ignore aussi le décodage des paquets audio reçus
  quand `audioEnabled` est faux. Test Rust
  `server::tests::audio_coupee_arret_envoi_opus`.
- **PC : bouton ▶/■ fusionné sur une ligne (23/12/2026)** : en desktop,
  `#connectBtn` et `#stopBtn` alternent dans le même emplacement (jeu en cours
  → ■ `#stopBtn` visible, sinon ▶ `#connectBtn`), ce qui laisse 6 boutons de
  40 px sur une seule ligne dans les 300 px du menu ; mobile garde les deux
  boutons visibles dans son en-tête.
- **Son activé par défaut + bouton couper (TK-50)** : `audioEnabled` vaut
  `true` par défaut (préférence `localStorage gshine.audio` = `"0"` pour coupé),
  bouton `#audioBtn` dans l'en-tête (🔊/🔇, `aria-pressed`, label
  « Couper/Activer le son », 40×40 mobile) ; `setAudioEnabled` persiste,
  `updateAudioUi` applique `video.muted = !audioEnabled || audioMutedByPolicy`
  et suspend/skip la planification WS (`wsAudioDropped++`, reset
  `wsAudioNextTime` à la réactivation) ; le repli autoplay muet
  (`audioMutedByPolicy`) ne réactive le son au geste que si `audioEnabled` ;
  hook `__gshineAudioState()` (`enabled`, `videoMuted`, `audioMutedByPolicy`,
  `wsAudioCtxState`, `wsAudioDropped`, `button`). Preuve headless sans jeu :
  `tests/audio_toggle_headless.py` (activé par défaut, clic coupe + mute vidéo
  + localStorage 0, rechargement conserve coupé, second clic réactive, bouton
  mobile 40×40, 0 pageerror).
- **Emojis du chat (TK-54)** : les emojis Unicode s'affichent nativement dans
  les messages et toasts (textContent, pas d'innerHTML/img). Sur PC uniquement
  (masqué en media query mobile), bouton `#emojiBtn` 🙂 dans `#chatForm` +
  palette `#emojiPalette` (30 emojis générés par `CHAT_EMOJIS`, boutons
  `data-emoji`, grille scrollable) ; clic insère à la position du curseur dans
  `#chatInput` (max 500), referme la palette et rend le focus ; fermeture par
  Échap, clic extérieur ou fermeture du chat. Hook
  `__gshineChatEmojiState()` (`open`, `count`, `buttonVisible`,
  `paletteVisible`, `expanded`, `inputValue`). Preuve headless sans jeu :
  `tests/chat_emoji_headless.py` (PC : palette/insertion 😀/message envoyé
  affiché/Échap/clic extérieur ; mobile : bouton et palette masqués).
- **Notifications toast (TK-19)** : conteneur fixe `#toasts` en haut à droite
  (`aria-live="polite"`, `pointer-events:none` ; chaque toast
  `role="status"`, `textContent` uniquement), empilement max 3 (éviction
  immédiate de la plus ancienne), animation CSS `toastIn`/`toastOut`
  (glissement + fondu, coupée sous `prefers-reduced-motion: reduce`),
  auto-effacement 4,5 s ou clic. `notifyToast(text, {title, kind, duration})` /
  `dismissToast`/`clearToasts` ; câblé sur jeu lancé (succès), arrêté/terminé
  (info), erreur ou refus d'un lancement déjà en cours (erreur, titre
  « Lancement refusé »), perte/reconnexion WS (`scheduleReconnect` +
  `recoveredAfterDrop`, garde `ws === socket` contre les fermetures périmées),
  permutation de manettes et vibration désactivée. Hooks
  `__gshineNotify/ToastsState/ClearToasts` (alias `__lgpWebstream*`). Preuve
  headless : `python3 tests/notifications_headless.py` (fake_game,
  capture `~/.cache/opencode/tk19-toast-launch.png`).
  **Coupure de tunnel (26/12)** : sur un accès tunnel public
  (`isTunneledAccess()` : `*.trycloudflare.com`, `*.tunnl.gg`, `*.pinggy.*`
  ou accès distant hors LAN/Tailscale), une fermeture WS affiche « Tunnel
  interrompu — tentative de reconnexion » **une seule fois** puis, après
  `TUNNEL_RECONNECT_MAX_ATTEMPTS = 2` échecs (≈3 s), passe en état terminal
  « Tunnel terminé » (overlay + toast, `tunnelEnded=true`) et **arrête la
  boucle de reconnexion** (le quick tunnel mort ne revient jamais sans
  nouvelle URL) ; le bouton ▶ ou un lancement réinitialise l'état
  (`resetReconnectState()`). En local/LAN/Tailscale la reconnexion continue
  sans re-spammer de toast (un seul « Connexion perdue », puis « Connexion
  rétablie »). Preuve manuelle : serveur jetable + `MAP
  dead.trycloudflare.com 127.0.0.1`, arrêt serveur → overlay « Tunnel
  terminé », aucun toast répété.
- **Manettes multi-PC, noms et glisser-déposer (TK-20)** : identité de poste
  serveur stable persistée dans `CACHE_DIR/station.json` (`station_identity()` :
  `id` `pc-…`, `hostname`, `default_name` = nom d'hôte court, surcharge
  `GSHINE_STATION_ID`), exposée dans `/api/status.station` ; côté page,
  `gshine.stationId` (`cli-…`, localStorage) + pseudo éditable
  `#pcNameInput` (libellé **Pseudo**) persisté `gshine.pcName` ; défaut propre
  au client `Joueur <6 derniers caractères du stationId>`
  (`defaultPcNameFromStation`), le `default_name` serveur (nom de l'hôte URL)
  n'écrase jamais le pseudo client (sinon tous les joueurs s'appellent comme
  la machine qui streame).
  La page envoie `{t:"pads", station_id, pc_name, pads:[{key,name}]}` à
  l'ouverture et à chaque changement (clé courte hachée `padKeyBase` +
  occurrence `#n`, nom `cleanPadName` sans préfixe `054c-09cc-` ni suffixes
  `STANDARD GAMEPAD`/`(Gshine)`), puis `{t:"pad", station_id, key, …}` ;
  `GamepadSet.update_roster` attribue un slot global distinct par couple
  (poste, clé) sans voler ceux des autres postes (réattribution intra-poste
  lors d'un réordonnancement), tient `bindings`/`meta`/`known_stations` et
  diffuse `{t:"roster", pads:[{slot, station_id, pc_name, key, name}]}` à
  tous ; `apply_station_pad` ignore les clés retirées d'un poste connu, et
  un message portant `station_id` sans clé/route valide est ignoré (jamais de
  repli sur l'ancien routage par `slot` local, sinon le slot 1 d'un 2e PC
  écraserait le joueur 1) ; `reset_station`/`remove_station` ciblent le poste,
  `pad_reset` côté page porte `station_id` ; l'indicateur `#padStatus` utilise
  le slot global du roster pour les manettes locales. Une manette virtuelle
  d'un poste est fermée/retirée de `pads` quand son slot est libéré (voir
  tactile auto/`_drop_pad`) ; les slots legacy sans roster restent. UI :
  lignes `Joueur N` + nom nettoyé + `Pseudo : <pseudo>`, `#pcNameInput` est
  le **seul** champ pseudo (panneau Manettes), le renommage se propage au
  Chat et aux manettes ; aucun second champ pseudo dans l'en-tête du chat ;
  glisser-déposer
  Pointer Events sur `.pad-handle` (`startPadDrag`/`padDropTargetAt`/
  `applyPadDrop`, classes `.pad-dragging`, `.pad-drop-before/after` avec
  lignes visuelles `::before/::after`), écoute `document` pour survivre aux
  re-rendus, focus conservé au clavier (flèches ↑/↓ sur la poignée) et
  boutons ↑/↓ conservés ; ordre persisté `gshine.padOrder` (clés, restauré
  même si les index Gamepad changent), mise à jour optimiste du roster local,
  vibration routée vers la manette locale du bon slot via le roster.
  Hooks `__gshinePadUiState/CleanPadName/PcName/SetPcName/PadDragState`
  (alias `__lgpWebstream*`). Réordonnancement **global** (corrigé 23/12/2026) :
  toutes les lignes assignées (locales, distantes et manette tactile) ont une
  poignée et des flèches ↑/↓ ; le client envoie `{t:"pad_reorder",
  order:[{station_id,key}...]}` et `GamepadSet.reorder_roster` réassigne les
  slots occupés dans le nouvel ordre (reset des pads concernés, bindings/meta
  reconstruits, roster diffusé) ; côté page `applyRosterOrder` met à jour
  optimistement `serverRoster`/`padOrder`/`gshine.padOrder` (tactile incluse),
  `localRosterPayload` respecte cet ordre (ne réécrit plus la tactile en fin),
  `syncLocalOrderFromRoster` synchronise à la réception du roster. Interface
  « cartes de joueurs » : lignes `.pad-row` en cartes colorées par slot avec
  grosse poignée ⋮⋮, fantôme `#padDragGhost` pendant le glissement (`Wireless
  Controller → Joueur N`), dépôt sur une carte = place la manette sur ce
  numéro ; flèches ↑/↓ côte à côte et masquées (`hidden`) quand elles ne
  servent à rien ; pas d'overlay joueurs sur la vidéo. Avant toute connexion
  WS (aucun jeu lancé), l'ordre local manettes + tactile est éditable via
  `localOrderTokens`/`setLocalOrderTokens` (`savedPadOrder` avec `"touchpad"`)
  puis envoyé au serveur à la connexion. Preuve
  `tests/pad_reorder_touchpad_headless.py` (Gab manette + tactile, Pote
  manette distante : tactile J2→J1 par flèche, distante déplaçable, tactile
  J3 par glisser-déposer, `pad_reorder` envoyés, 2 pages + serveur d'accord).
  Preuve headless :
  `python3 tests/pads_headless.py` (capture
  `~/.cache/opencode/tk20-drag.png` : drag, noms/pseudos, défaut client propre +
  pseudo de chat = pseudo puis suit le renommage, deux postes Gen1/Gigafed
  avec slots 1/2 distincts, indicateurs Joueur 1/Joueur 2 et messages WS
  isolés).
- **Retrait/réattribution d'une manette (TK-33)** : chaque ligne assignée de
  `#padsList` a un bouton `.pad-remove-btn` « Retirer » (`aria-label`
  « Retirer <nom> (Joueur N) »). Clic → WS `{t:"pad_remove", station_id, key}`
  → `GamepadSet.remove_pad` libère le binding/meta du poste/clé, remet la
  manette à zéro et ferme sa virtuelle uinput (`_drop_pad`), sans toucher aux
  autres postes ; le poste reste dans `known_stations` (les messages tardifs
  de la clé retirée ne ressuscitent pas de slot), le serveur diffuse
  `{t:"roster"}` puis `{t:"pad_removed", station_id, key, slot}`. Le client
  cible ajoute la clé à `removedPadKeys` (filtre `localRosterPayload`,
  `syncPadOrder`, `pollGamepad`), retire l'index de `padOrder` et le persiste
  sans la clé retirée (`gshine.padOrder`), met à jour `#padStatus` ; la
  tactile retirée passe en manuel `off` (`touchPadRemoved`). Les manettes
  retirées (physiques toujours branchées ou tactile) restent listées en ligne
  `.pad-removed-row` « Retirée » avec un bouton `.pad-readd-btn`
  « Réattribuer » : clic → réintègre `padOrder`/retire la suppression (ou
  réaffiche la tactile) et renvoie le roster `pads` ; le serveur attribue le
  plus petit slot libre (1 en priorité). Hooks
  `__gshinePadUiState()` enrichis (`removedKeys`, `removedPads`,
  `touchPadRemoved`, `removeButtons`, `readdButtons`, lignes `Retirée`),
  `__gshineTouchPadState().removed`. Preuve headless :
  `python3 tests/pad_remove_headless.py` (deux postes Gen1 J1 /
  Gigafed J2, retrait distant du J1 → uinput slot 1 supprimé et messages
  ignorés, Réattribuer → J1, retrait local → nouveau poste Pote récupère J1,
  tactile slot 3 retirée/réattribuée ; captures `tests/2026-12-22/tk33-*.png`).
- **Lancement .wgp sans ds2xbox (TK-36, renforcé 23/12/2026)** :
  `game_command_for_path` lance `.wgp` avec `gwine <paquet>` (jamais
  `--xbox`), car Gshine crée déjà ses propres manettes virtuelles uinput Xbox
  360 (`045e:028e`). Avec `gwine --xbox`, `ds2xbox` lit la manette Sony
  physique de l'hôte et crée un second Xbox virtuel en plus de celui de
  Gshine : le jeu privilégie cette manette physique non réordonnable, même
  quand la tactile est placée Joueur 1 dans le roster (constaté sur
  Marsupilami 2 `.wgp` les 22–23/12/2026 ; symptôme « la tactile ne marche
  pas, c'est toujours la manette physique »). `_game_env` conserve
  `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT=0x045e/0x028e` (seules les
  manettes Gshine sont exposées au jeu via la sandbox gwine).
  Un pack `.wgp` avec marqueur `.xbox` (Marsupilami 2 = `all`) ou
  `xbox_default=on` réactivait ds2xbox malgré l'absence de `--xbox` :
  `GameManager::start` prépare désormais dans le cache une copie patchée de
  `/usr/bin/gwine` (`gwine-sans-ds2xbox/gwine`, régénérée si la source change)
  qui retourne immédiatement de `read_wgp_xbox_config` quand
  `GSHINE_NO_DS2XBOX=1` (posé sur gamescope/gwine), et l'utilise pour les
  `.wgp`. Le script système et la config gwine ne sont pas modifiés ; repli
  sur `gwine` si le patch échoue. Tests : `tests/test_launch.py`,
  `tests/test_stop.py`, `manager::tests::gwine_sans_ds2xbox_ignore_le_marqueur_xbox`.
- **Réglages en temps réel (TK-21, révisé)** : les sélecteurs FPS/résolution/
  qualité et MangoHud envoient `{t:"settings", <clé>: valeur}` (patch) ; le
  serveur normalise avec `desired_settings()` et `GameManager.apply_settings` :
  valeur identique → ack `changed:false` ; **qualité et MangoHud seuls** → mise
  à jour à chaud (`quality` : `self.settings`, `_sync_source_quality`,
  `apply_run_quality` sur toutes les sessions, `broadcast_quality_states` ;
  `mangohud` : `toggle_mangohud_hot()` XTest `Shift_R+F12` + réglage actif
  mis à jour), aucun redémarrage ; **FPS/résolution pendant un jeu ne
  relancent plus** : ils sont mémorisés dans `pending_settings` (`pending:true`,
  `settings` = choisis, `active_settings` = run courant) et `/api/status`
  expose `pending_restart`.
  Côté page : bandeau `#pendingSettings` « En attente : … » + bouton
  `#applyRestartBtn` **Relancer** qui envoie `{t:"restart"}` ; le serveur
  (`restart_pending`) relance le même jeu via `_start_locked` (même chemin
  unique, `_launching`, ancien run arrêté proprement) et diffuse
  `{t:"game", state:"starting", restart:true, settings}` puis
  `{t:"game", state:"running", restart:true, pid, started_at, settings}` et
  `{t:"settings", changed:true, pending:false, restart:true}` ; les
  spectateurs reçoivent `settings`/`active_settings`/`pending`. Côté page :
  `sendSettingsPatch` sur `change`, `applySettings(settings, true)` sans boucle,
  overlay « Relance de … » + pause/reprise vidéo, toast « Réglages en
  attente » ou « Réglages appliqués — relance », erreur → « Réglages
  refusés », hooks `__gshinePendingSettings()` ; `lastServerQuality` couvre
  tous les modes. **Groupes visuels (TK-46, déplacé 26/12)** : deux blocs
  `.settings` sans libellé technique visible — `data-settings-group="live"`
  (Qualité + `#qualityEffective` + case `#mangoHudToggle`,
  `aria-label="Réglage immédiat"`) et `data-settings-group="restart"` (FPS,
  Résolution, `#pendingSettings`, `#applyRestartBtn`, bordure/fond ambrés +
  liseré, `aria-label="Réglage après relance"`). La case MangoHud a un
  listener `change` → `sendSettingsPatch({mangohud})` : pendant un jeu le
  serveur bascule l'overlay à chaud (aucune relance, `pending:false`) et le
  reflète dans `active_settings` ; sans jeu, règle le prochain lancement.
  `pendingSummary(settings, active)` n'affiche que les champs réellement
  différents (FPS/résolution ; la comparaison MangoHud reste en filet pour un
  serveur plus ancien). Le toast « Réglages appliqués » n'affiche plus que les
  champs du patch (`msg.patch` diffusé par le serveur, repli
  `lastSettingsPatch` côté page) : MangoHud seul → titre « MangoHud » /
  « Perfs du jeu affichées|masquées » sans rappeler résolution/qualité ;
  qualité seule → « qualité Basse » ; FPS/résolution → leurs valeurs seules.
  Preuves :
  `tests/settings_groups_headless.py` (sans jeu : groupes distincts sans
  libellés, MangoHud dans le groupe à chaud → WS settings + `/api/status`,
  desktop/mobile) et `python3 tests/live_settings_headless.py` (qualité low à
  chaud PID inchangé, résolution/FPS en attente SANS relance puis clic
  Relancer, MangoHud à chaud PID inchangé, 3 lancements, spectateur
  rejoint/rechargé ; à relancer quand aucun jeu utilisateur n'est actif).
- **Résolution max du jeu et plafond gamescope (TK-22, renommé 23/12/2026)** :
  UI un sélecteur `#sizeSelect` « Résolution max du jeu »
  (480p/720p/1080p/1440p/2160p, défaut 1080p) qui envoie `{size, max_size}`
  égaux (rendu du jeu et capture gamescope, commun à tous les spectateurs) ;
  la résolution du flux de chaque spectateur est réglée séparément par
  `#streamSizeSelect` / `stream_size` (voir « Résolution de flux par
  spectateur ») et le FPS du flux par `#streamFpsSelect` / `stream_fps`
  (voir « FPS de flux par spectateur »). Côté serveur, `size` = rendu interne (`-w/-h`),
  `max_size` (WxH, défaut `1920x1080`, CLI `--max-size`, optionnel) = plafond
  de sortie `-W/-H` = `min(size, max_size)` par dimension (`cap_output_size`) :
  la sortie ne dépasse jamais le plafond et un jeu plus petit n'est jamais
  agrandi (presets exacts ; pas de `--max-scale`) ; la capture et le flux
  WS+WebCodecs prennent la taille de sortie. Défauts globaux : 60 fps, 1080p
  jeu/max, qualité Auto. Validé/normalisé, exposé dans
  `/api/status.settings`, transmis dans `{t:"launch"}` et `{t:"settings"}` ;
  en cours de jeu, un changement passe en attente puis bouton **Relancer**
  (comme TK-21 révisé). Preuve headless : `python3
  tests/max_size_headless.py` (sélecteur unique, 480p en attente puis Relancer
  → `-W 854 -H 480 -w 854 -h 480` et flux 854x480, retour 720p → flux
  1280x720, 3 lancements, captures `~/.cache/opencode/tk22-max480.png` et
  `~/.cache/opencode/tk22-after-raise.png`).
- **Home/Guide neutralisé (TK-23)** : `gpad-trigger` de Gablue scanne
  `/sys/class/input` et prend toute manette nommée Xbox/controller, y compris
  notre virtuelle ; un `BTN_MODE` émis ouvrait l'overlay gpad de l'hôte.
  `BTN_MODE` (bouton 16) est donc retiré de `BUTTON_CODES` et `BTN_INDEX` :
  Home côté client est ignoré, les autres boutons/sticks/gâchettes, identité
  `045e:028e`, vibration et multi-manettes restent intacts. Test :
  `tests/test_home_button.py`.
- **Anti-saccades / stabilité réseau** : cause majeure trouvée = aiortc
  appliquait les REMB du navigateur directement à l'encodeur, en conflit avec
  notre débit adaptatif/cran (oscillation et recréations d'image clé en
  boucle, logs `débit cible=…` répétés) → `GshineRTCRtpSender` ignore les
  REMB (`RTCP_PSFB_APP`), c'est Gshine qui pilote le débit. `PacedVideoTransport`
  lisse les paquets RTP vidéo au débit cible (seau à jetons, facteur 3,
  crédit ~40 ms, RTCP non retardé) pour éviter les rafales tout en ne
  retardant pas les images VBR d'une caméra qui tourne vite. `GshineVp8Encoder` :
  images clés toutes les 300 images (~5 s à 60 fps) + PLI sur perte,
  `max-intra-rate=100`, `error-resilient=1`, `qmax=63` (contient les images
  en mouvement rapide), tampon de débit court
  (`bufsize = max(10_000, target_bitrate * 0.025)` ≈ 25 ms) et
  `auto-alt-ref=0`/`rc_lookahead=0`/`arnr-maxframes=0`, recréation seulement
  si débit change >50 % (les paliers adaptatifs de -30 % ne recréent plus
  l'encodeur à chaque baisse), `frame.pts` pris sur l'horodatage de capture
  (`latest_video_ts`/`get_video_with_ts`) et non sur le réveil asyncio.
  Côté
  page : `playoutDelayHint=0` + `jitterBufferTarget=0` + `contentHint="motion"`
  sur la piste **vidéo** reçue uniquement (jamais sur l'audio : un buffer nul
  affame le décodeur Opus et coupe le son par intermittence, constaté sur
  gen1/Zen le 20/12/2026 ; l'audio garde le jitter buffer adaptatif du
  navigateur), et le délai du jitter buffer est calculé par intervalle
  (`GshineAdaptive.intervalJitterBufferMs`, delta de `jitterBufferDelay` /
  `jitterBufferEmittedCount`) au lieu de la moyenne cumulée qui déclenchait des
  baisses en boucle. Tests : `tests/test_stutter.py`,
  `tests/adaptive_controller_test.cjs`.
- **Accès (TK-5)** : sans mot de passe = accès libre (défaut) ; sinon
  `--password`, `--password-file` ou `GSHINE_PASSWORD` (alias
  `LGPWEB_PASSWORD`) → page `login.html`,
  `GET /auth` avec en-tête `X-Password` (comparaison `hmac.compare_digest`),
  cookie de session aléatoire `HttpOnly; SameSite=Lax` (+ `Secure` en TLS)
  stocké en mémoire, `/api/*` et `/ws` en 401 sans session, `/logout` révoque ;
  mot de passe jamais loggé, seul l'état actif/inactif est journalisé.
  Vérifié : sur HTTP LAN non sécurisé (`http://192.168.1.109:...`,
  `isSecureContext=false`), Chromium et Firefox exposent `getGamepads` mais
  renvoient `[]` (contexte non sécurisé) ; `localhost`/`127.0.0.1` en HTTP
  est considéré secure, et un client distant exige HTTPS/TLS pour la manette.
- **Multi-manettes (TK-6)** : `GamepadSet` crée jusqu'à 4 manettes
  virtuelles `uinput` Xbox 360 à la demande (`slots 1..4`) ; messages WS
  `{t:"pad", slot:1..4, a, b, tr}` (slot absent = 1) et `{t:"pad_reset", slot?}` ;
  la page liste les manettes (`#padsList`, « Joueur 1, 2… », boutons ↑/↓) et
  envoie `pad_reset` à chaque changement d'ordre/disponibilité ; `/api/status`
  expose `pads` (slot → chemin `/dev/input`). Une seule manette = slot 1 comme
  avant. Les manettes virtuelles sont nommées `Xbox 360 Controller (Gshine)` et
  ignorées par la page (sinon la Gamepad API les relit et recrée des joueurs en
  boucle) ; le miroir `ds2xbox` (`045e-028e-Xbox 360 Controller`) est aussi
  masqué côté page quand une manette Sony `054c-*` est présente.
- **Multi-spectateurs + chat (TK-7)** : chaque connexion WS a sa propre
  session (encodeur vidéo H264 VAAPI dédié par session, audio Opus en fan-out
  borné 16 × 10 ms par séquence depuis la même `LiveSource` ; la vidéo lit la
  dernière image capturée) — le détail d'implémentation initial WebRTC a été
  remplacé par les sessions WS binaires. Chat en mémoire seulement (`AppState.chat_history`,
  `deque(maxlen=50)`), message WS `{t:"chat", ...}` distinct de `pad`/signaling :
  serveur → `{t:"chat", kind:"welcome", id, you, history}` à la connexion puis
  `{t:"chat", kind:"message", id, user, text, ts, system?}` diffusé à tous ;
  client → `{t:"chat", text, user}` (32/500 caractères max, texte rendu par
  `textContent`) ; pseudo unique = pseudo du poste (`#pcNameInput`, défaut
  `Joueur <suffixe station>`) : pas de champ pseudo séparé dans le chat,
  `__gshineChatState().you` renvoie `pcDisplayName()`, le message chat envoie
  `user: pcDisplayName()`, et le serveur force `chat_user = pc_name` à chaque
  message de poste. Panneau `#chatPanel` masqué
  par défaut, bouton `#chatBtn` + badge `#chatBadge` des non-lus même panneau
  fermé, remis à zéro à l'ouverture ; message système au départ d'un spectateur.
  **Toasts de chat (TK-43)** : quand un message d'un autre joueur arrive alors
  que `#chatPanel` est caché, `notifyToast(msg.text, {title: msg.user, kind:
  "info", duration: 6000})` affiche pseudo + message (texte échappé via
  `textContent`, même pile max 3 que les autres toasts) ; ni message propre
  (`msg.sender === myChatId`) ni message système ne produisent de toast, et
  chat ouvert rien ne s'affiche en toast (le message est dans le panneau).
  Badge non-lus inchangé. Preuve headless sans jeu : `tests/chat_toast_headless.py`
  (Alice/Bob : chat caché → toast Bob échappé + badge 1, message propre et
  message système sans toast, chat ouvert sans toast et badge à zéro).
  Hooks `__gshineChatState/ChatOpen` (alias `__lgpWebstream*` conservés). Un
  seul spectateur = comportement précédent.
- **Manette tactile et statut (TK-14, simplifié TK-51)** : plus d'indicateur
  séparé `#padIndicator`/`#padStatus`/`#padDot` dans l'en-tête ni de bouton
  `#padIndicatorToggle` (redondants avec la section Manettes, retirés) ;
  `#padStatus` est désormais une ligne discrète `.padsStatus` dans
  `#padsPanel` (mise à jour par `updatePadIndicator()`) qui affiche
  « manette : aucune » / « manette : Joueur <slot global roster> · <id> » /
  « manettes : N · … » suivi de « tactile : active (Joueur N) » ou
  « tactile : masquée » (le slot affiché vient du roster par poste, pas de la
  position locale). Plus de persistance `gshine.padIndicator` ni de
  `setPadIndicatorVisible` ; hooks `__gshineTouchPadState()` gardent
  `indicatorText` (sans indicatorHidden/indicatorBtnExpanded).
  Manette tactile `#touchPad` en surimpression de `.videoWrap` (z-index 2,
  conteneur `pointer-events:none`, contrôles `pointer-events:auto` et
  `touch-action:none`) : sticks gauche/droit (`data-tp-stick`), D-pad
  (b[12..15]), A/B/X/Y (b[0..3]), LB/RB (b[4]/b[5]), LT/RT (b[6]/b[7] +
  `tr[0..1]`), Select/Start (b[8]/b[9]) via Pointer Events multi-touch
  (`pointerId` par contrôle, capture, `pointercancel`/`lostpointercapture`).
  Messages WS identiques à la Gamepad API (`{t:"pad", slot, a, b, tr}`,
  deadzone 0,08) ; slot tactile = premier slot libre 1..4 (slot 2 si une
  manette physique occupe le slot 1). Visibilité : choix manuel `gshine.touchPad`
  = `on`/`off` sinon auto (visible si aucune manette physique détectée par
  `pollGamepad`/`syncPadOrder`, masquée dès qu'une manette physique arrive) ;
  bouton `#touchPadBtn` (`aria-expanded`) ; ligne « Manette tactile » ajoutée à
  `#padsList`. Blur/visibilitychange/arrêt/déconnexion relâchent les pointeurs
  (`releaseTouchPadPointers` → message neutre). Hooks
  `__gshineTouchPadState()`/`__gshineTouchPadSet(visible)` (alias
  `__lgpWebstreamTouchPad*`). Preuve headless :
  `python3 tests/touchpad_headless.py` (souris, multi-touch
  synthétique, manette physique simulée, persistance, vue mobile, captures
  `~/.cache/opencode/tk14-*.png`).
- **Vibration (TK-8, corrigée TK-24)** : la manette virtuelle annonce
  `EV_FF`/`FF_RUMBLE` ; une boucle lit le fd uinput (`EV_UINPUT`/`UI_FF_UPLOAD`/
  `UI_FF_ERASE` + `EV_FF` play/stop/gain), garde les effets en mémoire et
  appelle `on_rumble(slot, strong, weak, duration)` → broadcast WS
  `{t:"rumble", slot, strong, weak, duration}` (0..1, ms ; stop =
  `strong=0, weak=0, duration=0`). Effet FF de durée 0 = continu → durée
  longue 60000 ms côté serveur. **Bug réel corrigé** : Chromium rejette
  `playEffect` si `startDelay + duration > 5000 ms` (`invalid-parameter`), et
  l'ancien client passait 60000 ms en avalant le rejet → aucune vibration. Le
  client joue par tranches `RUMBLE_CHUNK_MS = 4000` et renouvelle avant
  expiration (`playRumbleChunk`), choisit `dual-rumble` selon
  `actuator.effects` (repli `trigger-rumble`), mappe `slot` → manette locale
  via le roster (`rumbleTargetForSlot`) et pose `reset()`/zéro au stop. Case
  `#rumbleToggle` (activée par défaut, persistée en localStorage) coupe et
  relâche tout ; changement d'ordre/`pad_reset`/arrêt du jeu relâchent.
  Diagnostic : `__gshineRumbleState()` expose `diag` (`lastSlot`, `lastEffect`,
  `lastParams`, `lastResult`, `lastError`, `padError`), et le serveur journalise
  `PAD: FF slot …: effet … uploadé` puis `lecture strong=… weak=… durée=…`
  (throttlé). Côté Linux/Chromium, l'haptique exige un gamepad évdev avec
  `FF_RUMBLE` ouvert `O_RDWR` (ou hidraw pour DualShock/DualSense) ; un
  navigateur sans `vibrationActuator` est signalé dans `diag.padError` (toast
  unique conseillant Chromium). **Firefox/Zen** : Zen 1.26b (Firefox 162)
  n'expose pas `Gamepad.vibrationActuator`/`playEffect`, seulement l'ancienne
  API `Gamepad.hapticActuators[].pulse()`, dont le backend Linux est encore un
  stub sans sortie physique dans cette version ; le client tente ce repli
  (`pulse(value, duration)`, arrêt `pulse(0, 1)`) et affiche un toast unique
  « Firefox/Zen n'émet pas encore de vibrations sur Linux : ouvrir Gshine dans
  Chromium pour vibrer ». Seuls Chromium et les navigateurs avec `playEffect`
  vibrent réellement ; sur gen1, Chromium flatpak exige
  `flatpak override --user --filesystem=/run/udev:ro io.github.ungoogled_software.ungoogled_chromium`
  pour que le watcher udev voie la manette.
  Hook de test WS `{t:"test_rumble", slot, strong, weak, duration}` uniquement
  si `GSHINE_TEST_HOOKS=1` (alias `LGPWEB_TEST_HOOKS`) ;
  hooks `__gshineTestRumble/SetRumble/RumbleState` (alias `__lgpWebstream*`).
  Preuves : `tests/test_rumble.py` (dont `TestFFReelUinput`, upload/play FF
  réel par un client evdev séparé, skip si `/dev/uinput` inaccessible) et
  `tests/rumble_headless.py` (trois manettes simulées : deux `playEffect` +
  une legacy `pulse`, bon actuator, durée bornée, renouvellement, stop,
  diagnostic).
- **Latence vidéo/manette (TK-10)** : réglages retenus —
  `GameVideoTrack` sans pacing (`wait_video_after`, envoi immédiat de chaque
  nouvelle image capturée), polling Gamepad navigateur à **~1 ms** depuis le
  23/12/2026 (`setTimeout(1)` reprogrammé depuis un événement `MessageChannel`
  pour contourner le clamp Chromium à 4 ms des `setInterval`/`setTimeout`
  imbriqués, même dans un Worker ; seulement quand au moins une manette est
  détectée, sinon scan toutes les 200 ms pour ne pas réveiller le thread
  principal 1000 fois/s sans manette),
  écriture `uinput`
  groupée en un seul `os.write` (`_write_events` : événements + SYN),
  `TCP_NODELAY` sur la socket WS acceptée. Mesurés sans gain puis retirés :
  `pipewiresrc max-buffers=1`, mise à l'échelle GStreamer à la place du
  `frame.reformat` PyAV, `gamescope --immediate-flips` (dans le bruit).
  Banc reproductible : `python3 tests/bench_latency.py [--json-out …]`
  (cible `tests/latency_game.py` qui encode l'horloge ms en 32 blocs 16×2,
  client `tests/bench_latency.mjs` Playwright + fausse manette, journal
  `BTN_SOUTH` sur la manette virtuelle `uinput`). Chiffres 960×540@30 qualité
  moyenne, 3 exécutions, avant → après : vidéo médiane **74,5–87,0 → 71,0–73,0
  ms** (moyenne 75,1–87,0 → 71,0–72,8 ; p95 93–106 → 89–90) ; manette
  état client→`uinput` médiane **16,5–17,1 → 4,4–4,7 ms** (p95 16,8–17,3 →
  4,6–5,5) ; envoi WS→`uinput` médiane 0,54–1,14 → 0,42–0,74 ms. Stats
  navigateur : jitter buffer ~8–11 ms/image, décodage ~0,3 ms, audio reçu
  (~587 paquets) ; encodage VP8 serveur ~1,5 ms. Le reste de la latence vidéo
  vient de gamescope/PipeWire/playout navigateur.
- **Vblank gamescope 480 Hz pour la capture (24/12/2026)** : gamescope est
  lancé avec `-r/-o gamescope_refresh_for_fps(fps)` (multiple exact de la
  cadence demandée, ≤ 480 Hz : 60→480, 30→480, 45→450, 144→432) et
  `--framerate-limit fps` (`GAMESCOPE_VBLANK_TARGET_HZ = 480`). La capture
  PipeWire n'a lieu qu'aux vblanks : le rafraîchissement élevé réduit la phase
  d'attente d'une image (latence brute du nœud PipeWire, cible 60 fps :
  médiane ~30 → ~15 ms, p95 ~38 → ~22 ms). Le limiteur garde la cadence de jeu
  demandée sans doubler le flux (60/30 fps effectifs ; vkcube, glxgears,
  fake_game et cible libre restent à 60 fps). Banc complet 1280×720 high :
  60 fps médiane 40–41 → 27,5 ms (p95 51–52 → 37–38 ms) ; 30 fps médiane
  64 → 37,5 ms (p95 79 → 53 ms), même nombre d'images/débit. Preuve
  `tests/bench_latency.py --fps 60|30 --size 1280x720 --quality high`.
- **Réduction de latence vidéo/souris et encodage direct (23/12/2026,
  renforcée 24/12/2026)** :
  côté client, `onWsVideoFrame` peint immédiatement la frame décodée (plus
  d'attente du prochain `requestAnimationFrame` : rAF essayé le 24/12 pour la
  fluidité puis retiré car la rafale des images clés est bornée par la
  fenêtre clé prioritaire ; banc 720p60 high médiane 46 → ~37–40 ms, p95 ~47–52 ms).
  Mouvements souris : écoute `pointerrawupdate` (événements non coalescés au
  rAF, ~8–16 ms de moins qu'un `mousemove` aligné frame ; repli `mousemove`
  si absent, contexte sécurisé requis) + throttle
  `MOUSE_MOVE_MIN_INTERVAL_MS = 1` ms. Piège Firefox/Zen (bug Mozilla
  1987671) : `pointerrawupdate` peut avoir `movementX/Y = 0` en pointer lock ;
  le handler renvoie alors `false` et `mousemove` fournit le mouvement
  (sinon la souris capturée est figée). Le rectangle du canvas est mis en
  cache (`surfaceBoxRect`, invalidé par ResizeObserver/resize/scroll/
  fullscreen) pour ne pas faire de `getBoundingClientRect` à chaque
  événement brut jusqu'à 1000 Hz. `TCP_NODELAY` posé aussi sur les
  connexions TLS (`NoDelayAcceptor` dans l'accepteur rustls : sans lui Nagle
  retarde les petites trames WS et les fins de paquets vidéo en HTTPS).
  Décomposition mesurée (banc 720p60 high, stats client actives) : âge total
  image→canvas ~38–40 ms ; image→arrivée `pipewiresrc`/entrée encodeur
  29 ms (dont rendu de la cible 2,2 ms ; gamescope/Xwayland/PipeWire) ;
  sortie encodeur→canvas ~2,7 ms dont serveur `sent_ms`→affichage 1,6 ms
  (encode+Rust ~1,1 ms) ; ~8 ms restants = phase d'échantillonnage
  (lecture entre deux images). Pistes testées sans gain : `min-buffers=1
  max-buffers=1` PipeWire (médiane 39,0 = base), suppression du `queue leaky`
  (39,0 vs 40,0), `PIPEWIRE_LATENCY=1/60` ou `1/120`, `GAMESCOPE_LOW_LATENCY=1`
  + `GAMESCOPE_DISABLE_ASYNC_FLIPS=1`. La latence restante est gamescope/
  Xwayland/PipeWire (une cible X11 non synchronisée attend ~2 vblanks) ; la
  chaîne Gshine après PipeWire est déjà ~2,7 ms. Compléments : le probe
  Python de décimation GStreamer n'est attaché que si `target < source`
  (sinon un aller-retour C→Python/GIL par image ; bascule 60→30→auto vérifiée
  60,0→30,0→59,7 fps) ; côté client copie canvas 1:1 `drawImage(frame,0,0)` et
  bookkeeping de latence/`presentWait` désactivé quand l'overlay stats est
  éteint (`sent_ms`→affichage 1,2–1,6 ms). **Débit CBR réel corrigé** :
  sans framerate dans les caps de `scalecaps` (en ajouter un fait échouer la
  négociation avec `pipewiresrc`), `vah264enc` suppose 30 i/s et répartit
  `bitrate/30` par image ; à 60 i/s un ciblage 10 Mbit/s émettait en
  réalité ~20 Mbit/s (frames 41 667 o), saturant le tunnel et causant des
  micro-saccades. `core/src/gst_helper.py` compense désormais la propriété bitrate
  par `×30/cadence réelle` (`fps_state["target"]`, 30 i/s après décimation) :
  Haute 12 Mbit/s à 60 i/s = frames ~25 000 o (Très haute 16 Mbit/s =
  ~33 333 o), bascule `stream_fps` 60→30→auto vérifiée 60,0→30,0→60,0
  fps. Sondes tunnel (10 Mbit/s) : p95 des intervalles 19,9 ms, p99 21,3 ms,
  quelques rares pics >30 ms au lieu d'un à-coup ~31 ms toutes les ~300 ms à
  20 Mbit/s. Le poll client `/api/games` (5 s, ~100 Ko + scan serveur) est
  suspendu pendant `videoState==="playing"` pour ne plus traverser le tunnel
  avec le flux (micro-saccade périodique de 5 s). Capture X11 directe testée dans le
  Xwayland de gamescope : fenêtre X11 simple ~11 ms (`XGetImage` 0,83 ms à
  960×540) mais **écran noir** sur une fenêtre Vulkan `vkcube` (DRI3) → piste
  écartée, PipeWire reste la seule source fiable pour tous les jeux.
  Côté serveur, chaque session encode
  directement depuis PipeWire (`spawn_video_encoder_direct`,
  `pipewiresrc target-object=… ! queue leaky … ! vah264enc …`) au lieu de
  passer par la capture raw centrale (`CaptureSource::start(..., false)` :
  plus de stdout/stdin raw ni de `pack_i420` par frame) ; `stream_fps` utilise
  `videorate max-rate=N` avec `do-timestamp=true` (les buffers gamescope ont
  un timestamp 0, sinon `videorate` bloque après la 1re image) et un
  `videoconvert`/caps NV12 avant lui. Pour les flux redimensionnés,
  `videoscale` sort directement en NV12 (un seul `videoconvert`, plus de
  passage I420 intermédiaire). Reste : redémarrage de l'encodeur sur image
  clé/réglages via boucle de surveillance 10 ms. Banc `bench_latency.py`
  (médiane vidéo, 40 échantillons) : 960x540@30 medium **103 → 94,5 ms**
  (client) → 95,5 ms (direct) → 93,5 ms (single convert) → **60,5 ms**
  (multipart) ; 1280x720@60 high **63 → 57 ms** → 56 ms → 55,5 ms →
  **38,5 ms** (multipart) ; manette inchangée ~4,2–4,8 ms. Le gain
  multipart : la sortie de l'encodeur est encadrée par `multipartmux
  boundary=GSTFRAME` (un `Content-Length` par access unit) et Rust
  (`MultipartAuFramer`/`H264AuParser`) émet chaque AU dès sa réception
  complète au lieu d'attendre le début de l'image suivante comme le faisait
  `H264Splitter` (~1 image de latence en moins, 16,7 ms à 60 fps / 33 ms à
  30 fps). `target-usage=7` testé sur cette machine : aucun gain (même
  légèrement plus lent), `target-usage=1` conservé. Autres pistes mesurées et
  écartées (pas de gain) : `vapostproc` GPU, caps NV12 précoces sans
  `videoconvert`, `use-bufferpool=false`/`max-buffers=2`, suppression de
  `h264parse`, `cpb-size`. Côté client, le canvas WS demande un contexte 2D
  `desynchronized: true` (moins d'attente du compositeur sous Chromium).
  Stats du flux clarifiées 26/12 (libellés explicites, unités) :
  **Image totale** = médiane de l'âge de l'image entre son envoi serveur
  (`sent_ms` de l'en-tête WS) et sa peinture canvas, horloge serveur calée via
  `ts` de `ws_pong` (~1–2 ms en loopback ; hors rendu du jeu et synchro
  écran, donc plus bas que la mesure glass-to-glass du banc), décomposée en
  **Réseau image** = envoi serveur → réception WS, **Décodage** = réception →
  sortie du décodeur, **Affichage** = sortie décodeur → dessin canvas ;
  **Réseau A/R** = ping WebSocket (à ne pas confondre avec la latence image ni
  une mesure de latence des entrées jusqu'au jeu) ; **Audio** = avance de
  lecture planifiée (`wsAudioAheadS`) + `baseLatency`/`outputLatency` du
  `AudioContext` (hors capture/encodage) ; **Entrées** = sonde `input_ack`
  (une par seconde maxi, glissée dans un vrai message clavier/souris/manette
  uniquement quand les stats sont affichées) : réseau aller (`ts` serveur −
  `t0` − décalage d'horloge) + durée d'injection XTest/uinput côté serveur ;
  hors moteur du jeu et affichage. **File décodeur (img)** affiche la file
  courante et son pic sur 0,5 s (`0 · pic 2`) ; **Affichage** affiche `<1 ms`
  car la peinture est immédiate (même callback WebCodecs, médiane sous la
  milliseconde) ; **Images ignorées** en images. Un mini-graphique canvas
  196×48 (`#streamStatsGraph`) montre les 30 dernières secondes (60 points à
  0,5 s) : courbe bleue de l'image totale, bâtonnets rouges des saccades
  (trous anormaux ≥ 80 ms **et** ≥ 1,8× la cadence réelle du jeu, hauteur
  selon le trou) et traits oranges des resynchronisations décodeur ; dessiné
  seulement à chaque poll quand l'overlay est visible (aucun rAF/timer dédié).
  **Détection adaptée aux jeux à faible cadence (26/12/2026)** : un écran
  titre à 13 fps (~77 ms/image, normal pour le jeu) ne doit pas être rouge ni
  journalisé `STUTTER`. La cadence source est estimée par la médiane des 16
  derniers écarts entre `sent_ms` serveur des images présentées
  (`wsRecentSentGaps`/`wsLastPresentSentMs`, indépendante de la gigue réseau,
  réinitialisée à la fermeture/remplacement du flux) : seuil événement
  `max(80 ms, base × 1,8)`, seuil log `max(60 ms, base × 1,5)`
  (`wsStutterThresholds()`), donc inchangés à 60/30 fps (80/60 ms), ~139/116 ms
  à 13 fps, ~180/150 ms à 10 fps ; la moyenne/le jitter réseau restent mesurés
  séparément. `__gshineStreamStatsState()` expose `stutterBaselineMs`,
  `stutterEventThresholdMs`, `stutterLogThresholdMs`. **Ressources** : stats
  désactivées par défaut (`streamStatsEnabled=false`, préférence
  `localStorage gshine.streamStats` + profil serveur `stream_stats`) ; hors
  overlay aucun échantillon de latence, aucune carte
  `wsFrameSentMs/wsFrameDecodeAt/wsVideoArrivedAt`, aucun timer 50 ms de loop
  lag (`startWsLoopLagMonitor`/`stopWsLoopLagMonitor`), aucun message
  `STUTTER` ni log serveur de tailles de trames. La page envoie
  `{t:"stream_stats",enabled}` à l'ouverture/au toggle ; côté serveur
  `VideoCtl.stream_stats` (par spectateur) autorise `VIDEO: tailles 5s`,
  `trame non clé volumineuse` et `STUTTER` seulement s'il est actif. Hooks
  `__gshineStreamStatsState()` (`latency`, `transport`, `decode`, `present`,
  `audio`, `input`, `latencyMedianMs`, `transportMedianMs`,
  `decodeMedianMs`, `presentWaitMedianMs`, `audioLatencyMs`,
  `inputLatencyMs`, `historyPoints`, `graphStutterPoints`, `latencyMaxMs`,
  `clockOffsetMs`) et `__gshineTransport()` (`latencyMs`,
  `latencyMedianMs`). Les toasts
  (`#toasts`) sont décalés sous l'overlay quand les stats sont visibles
  (`body.stream-stats-visible`, variable `--toasts-top-stats` calculée depuis
  `rect.bottom + 8` dans `syncStatsToastOffset()` appelée par la boucle,
  `notifyToast` et `resize`) pour ne jamais recouvrir les mesures.
  **Décomposition 23/12/2026** : la lecture brute du nœud PipeWire de gamescope
  (sans encodeur ni client) donne déjà ~31 ms d'âge médian à 1280x720@60 et
  ~48 ms à 960x540@30 (cible de test qui se rend à 60 fps libre, phase
  différente du vblank gamescope) : l'essentiel du glass-to-glass restant est
  dans gamescope/Xwayland/PipeWire, pas dans Gshine (encodage + WS + décodage
  + canvas ≈ 7 ms). Pistes testées sans gain puis écartées : `num-slices=4`,
  suppression du `queue leaky`, propriété X11 `GAMESCOPE_LOW_LATENCY`,
  `--force-composition`, `--immediate-flips`.
  **Entrées 23/12/2026** : `XTestInput::active_window_rect()` met en cache
  500 ms la géométrie de la fenêtre active (au lieu de 3 requêtes X
  synchrones QueryTree/GetWindowAttributes/Translate par mouvement souris ;
  mesure WS→X11 MotionNotify : médiane 2,0 → 1,5 ms) ; le polling manette
  1 ms via `MessageChannel` fait passer state→uinput de **4,33 → 0,82 ms**
  médiane (moyenne 4,39 → 0,72 ; max 5,19 → 1,94 ; 70 essais, 640x360@30 low)
  et send→uinput reste ~0,6 ms.
  **Anti-resyncs 23/12/2026** : le garde-fou décodeur n'abandonne plus la file
  dès `decodeQueueSize >= 6` : il faut que la file reste haute **80 ms**
  (une rafale tunnel se vide sans resync), avec cooldown **300 ms** entre
  resets pour borner la file en cas de vrai décodeur lent (preuve 1080p60
  décodeur 24 ns/px : file max 8, âge méd 52 ms / p95 166 ms, Auto baisse à
  Basse 1 399 999 bit/s échelle 0,5). `adaptive.js` garde en mémoire un
  abandon décodeur 4 s (`decodeDropWindowMs`) **uniquement quand des trames
  sont réellement abandonnées (`framesDropped`)** — un pic transitoire de
  `decodeQueueSize` sur une seule mesure n'est pas mémorisé et ne déclenche
  ni baisse ni plafond décodeur (une file soutenue reste détectée par
  `decodeCongestionPersistMs`) — pour qu'un resync isolé baisse quand même
  l'Auto au lieu de le laisser remonter à 10 Mbit/s, mais ce drop est
  consommé par une seule baisse (pas de cascade pour un même resync).
  **Plafonds décodeur/appareil et faux blocage Basse (26/12/2026)** : sur
  Android 4G, un unique resync 2 s après la connexion (chargement du jeu) a
  déclenché `decodeur` pendant `startup`, posé `decodeCeiling = 1 399 999`
  (seuil Medium - 1) et bloqué Auto en Basse pour toute la session ; puis un
  passage manuel High/Medium/Auto réinitialisait le contrôleur et le laissait
  monter à 12 Mbit/s (Très haute, livré 12 Mbit/s, `loop_lag` 20–100 ms en
  continu côté Android). Correctifs (client uniquement, aucun effet sur les
  autres spectateurs) :
  - abandon isolé (`framesDropped`) pendant `startup` non mémorisé et retiré
    des raisons ; une file décodeur haute soutenue reste traitée ;
  - changement de résolution/échelle en cours de flux (`video_init` avec
    dimensions différentes) : grâce de 3 s (`wsDecoderGraceUntil`, exposée
    via `startup` à l'échantillon adaptatif) pour que le resync/IDR de la
    transition ne déclenche ni baisse ni plafond ; sans cela Auto rebaissait
    à chaque montée de cran (constaté 26/12 sur Android : Medium 540p →
    High 720p → resync transitoire → Low 60 s → re-sondage → boucle) ;
  - `decodeCeiling` re-sondé par paliers d'un cran par minute
    (`retryDecodeCeiling` : Low → max Medium 5 999 999, puis max High
    11 999 999, puis maxBitrate) au lieu d'être figé à vie (une croissance
    +3 %/min mettait ~48 min à repasser Medium) ; `rateCeiling` (pertes
    serveur) garde son +3 %/min ;
  - plafond `deviceCeiling` : la page mesure le retard du timer adaptatif
    250 ms (`loopLagMs`, dérive du thread principal = décodage/rendu JS
    saturé, sans timer dédié), le contrôleur en fait une moyenne sur 12
    échantillons (3 s) ; si elle reste ≥ 30 ms pendant 2 s alors que le débit
    est en Très haute (≥ 12 Mbit/s), il plafonne à High (`VERYHIGH_THRESHOLD
    - 1` = 11 999 999) et redescend la cible immédiatement (`reason=appareil`),
    avec re-sondage très lent (5 min). Un PC (loop lag ~0–10 ms) n'est jamais
    plafonné ; l'onglet masqué ou un saut > 1 s est ignoré ;
  - `syncBitrate` (message `quality` serveur) est borné par les plafonds
    locaux et renvoie la cible bornée au serveur ;
  - `__gshineAdaptiveState().controller` expose `deviceCeiling`,
    `deviceLagSince`, `loopLagAvg`, `decodeCeilingRelaxAt`. Tests Node
    `testAbandonIsoleDemarrageIgnore`, `testPlafondAppareilLoopLag`,
    `testSyncBitrateRespectePlafond` + re-sondage dans
    `testDecodeurFileEtPlafond`.
  **Helper GStreamer persistant, plus aucune reconnexion PipeWire à chaud**
  (23/12/2026) : cause du crash en jeu constaté = gamescope 3.17.2 SIGSEGV
  dans `paint_pipewire`/`vulkan_screenshot`/`destroy_buffer` quand `pipewiresrc`
  se déconnecte/reconnecte (redémarrage encodeur sur changement d'échelle ou
  de débit >50 %) ; la mort de Xwayland tuait ensuite le serveur Gshine via
  Xlib (`X connection to :2 broken`). Correctifs :
  - le flux direct est piloté toute la session par `core/src/gst_helper.py`
    (Python GI + `Gst.parse_launch`, même pipeline, `h264parse ... name=parse`)
    qui lit sur stdin : `key` (événement upstream `force-key-unit` → IDR sans
    redémarrer), `bitrate <kbps>` (propriété `vah264enc`), `scale <w> <h>`
    (caps du `capsfilter name=scalecaps` après videoscale → nouvelle SPS/IDR),
    `fps <n>` (sonde de pad qui décime les buffers avant l'encodeur, sans
    renégociation : changer `videorate`/caps framerate avec `pipewiresrc`
    donne `not-negotiated`/gel). `run_encoder_for_source` ne crée le pipeline
    qu'une fois par source (`child.is_none()`), puis envoie ces commandes ;
    il ne le relance que si le helper meurt ; `video_init` est déduit des
    dimensions réelles de la SPS (`media::sps_dimensions`) donc suit `scale`.
  - `manager::stop_locked` arrête gamescope/le jeu **avant** `live.detach()` /
    `source.stop()` (aucune déconnexion PipeWire pendant que gamescope peint).
  - `input.rs` installe `XSetIOErrorHandler` + `guarded_xcall` (`_setjmp`/
    `longjmp`) : une erreur d'E/S X (Xwayland mort) marque seulement la
    connexion XTest morte, ne tue plus le processus serveur. Preuve réelle
    headless 1920p60 : `adaptive` medium→high→low, 4 `keyframe`, `stream_fps`
    30→auto, `stream_size` 1280x720 → inits 1440x810/1920x1080/960x540/640x360,
    mêmes PID helper et gamescope, 60 fps (30 fps en FPS flux 30) ; `SIGKILL`
    de gamescope → serveur vivant, `/api/status running:false`.
  - Banc 720p60 high : 38,0 ms médiane (39,0 avant, dans le bruit),
    `ws_transport_headless.py` vert. Boucle de surveillance de l'encodeur
    passée de 10 ms à `ENCODER_POLL_INTERVAL = 2 ms` : demande d'image clé
    WS mesurée à **14,5 ms** médiane (640x360@60), réglages qualité/cadence
    appliqués en ≤ 2 ms. Non-régression mesurée après ces changements :
    décodeur lent 1080p60 auto file max 8, âge méd 47 ms / p95 137 ms,
    4 resyncs, Auto low 1 399 999 ; banc 1080p60 high médiane **43 ms**
    (p95 56 ms, file max 1, 0 erreur), images clés ~40 Ko (pas de pic).
  File décodeur client resserrée : `WS_DECODE_QUEUE_HIGH_WATER = 6` (~100 ms
  à 60 fps) et `decodeQueueThreshold = 6` ; décodeur lent simulé 1080p60 auto
  (45 échantillons) : âge méd **70 → 68 ms**, p95 **234 → 221 ms**, max
  **334 → 271 ms**, resyncs 4 → 6, trames abandonnées 44 → 42, qualité Auto
  finale low inchangée. Vérifié : `ws_transport_headless.py` (clé,
  2e spectateur, arrêt/relance, audio), passage 60→30→60 fps testé,
  `ws_slow_decoder_headless.py`, `cargo test` 72 verts.
- **Latence TK-25 (comparaison Sunshine, 18/12/2026)** : le banc accepte
  maintenant `--fps/--size/--quality/--no-audio` et collecte les stats audio
  (`jitterBufferDelay`/`jitterBufferEmittedCount`, `jitterBufferTargetDelay`).
  Modifications retenues : Opus 10 ms + `pulsesrc` 10 ms (`AUDIO_QUEUE_CHUNKS`
  16), polling manette 2 ms, crédit de pacing accumulé ~16 ms. Mesures loopback
  (mêmes conditions avant → après) : 960×540@30 : vidéo médiane 73,0 → 70,5 ms,
  manette état→uinput 5,17 → 5,00 ms (WS→uinput 1,17 → 1,00 ms), audio 588 →
  1172 paquets sur ~11,7 s (10 ms), jitter buffer audio cible 22,5 ms / moyen
  38 ms ; 720p60 haute : vidéo 49,5 → 50,0 ms (dans le bruit), manette 4,89 →
  4,51 ms. Décomposition mesurée à 720p60 : âge à la capture serveur ~23 ms
  (gamescope headless + PipeWire), navigateur ~12–25 ms (jitter buffer vidéo
  ~7 ms, décodage ~1 ms, présentation/canvas une période 60 Hz). Limite
  matérielle restante : latence de sortie audio du client (Bluetooth
  150–300 ms) et gamescope headless (~1 frame) ; côté client
  `playoutDelayHint=0`/`jitterBufferTarget=0` déjà posés.
- **Saccades réelles corrigées (19/12/2026)** : reproduit depuis gen1 (LAN
  direct, RTT 3 ms) sur Bomberman 1080p60 ; capture/serveur réguliers
  (16,7 ms), 0 perte RTT 2 ms. Cause : avec `bufsize = target_bitrate`
  (tampon ~1 s), libvpx émettait une image P de **200–225 Ko juste après
  chaque image clé** de 5 s (et jusqu'à 100 Ko aux changements de scène) ; le
  pacing à 6,9 Mbit/s l'étalait sur ~250 ms → gel rVFC/freeze WebRTC de
  250 ms à chaque clé ; l'adaptatif voyait `jitterBufferMs > 180 ms` et
  baissait ×0,7 (30 % > seuil 25 %) → recréation encodeur + nouvelle clé →
  nouvelle rafale → cascade jusqu'à 400 kbit/s (journal 16:05). Correctifs :
  `bufsize` ~25 ms, `FACTOR=1.5`, seuil de réinit >50 %, timestamps de
  capture, `auto-alt-ref=0`. Après (gen1, titre Bomberman, auto 20 s) :
  gel max rVFC **250 → ≤83–100 ms**, freezes WebRTC **0**, jitter buffer
  vidéo moyen **28 → 19,6 ms**, débit auto monte jusqu'à 6 Mbit/s sans
  aucune baisse ; reste ~8 % d'intervalles 33 ms (cadence headless/VSync à
  confirmer sur navigateur réel).
- **MTU Tailscale et manette (19/12/2026)** : le client gen1 se connecte via
  `100.64.0.29` → interface `tailscale0` **MTU 1280** ; les paquets RTP VP8
  aiortc (payload 1300 o + en-têtes) étaient fragmentés IP (ping 1300 DF
  échoue, 1200 passe). `aiortc_vpx.PACKET_MAX = 1150` (total < 1280) évite la
  fragmentation (même `PACKET_MAX = 1150` pour H264) ; `PacedVideoTransport`
  (facteur 3, fenêtre 0,04 s) absorbe les pics d'images en mouvement sans
  retarder chaque image ; `qmax=63` et un log `ENC: 300 images … Ko moy …
  Mbit/s … ms max` (toutes les 5 s) aident à diagnostiquer la charge
  d'encodage. Côté MTU Tailscale : 1280 par défaut (pas de flag `tailscale up`,
  surchargable via env `TS_DEBUG_MTU`/MTU des deux interfaces ; path LAN gen1
  Wi-Fi accepte 1500) mais ouvrir l'IP LAN `192.168.1.109` évite Tailscale. Côté page, `pollGamepad` (~1 ms avec manette) ne refait plus
  `syncPadOrder` (scan/roster/rendu) qu'au changement de manettes (événements
  `gamepadconnected`/`disconnected` + rescan 500 ms) et compare un état
  compact de 4 axes + 17 boutons + 2 gâchettes sans `JSON.stringify` tant que
  rien ne change : moins de charge sur le thread principal Zen/Firefox et
  envoi WS immédiat au changement.
- **Encodage matériel H264 VAAPI (19/12/2026)** : nouvel encodeur par défaut
  `GshineH264VaapiEncoder` (GStreamer `appsrc → videoconvert/videoscale
  n-threads=4 → NV12 → vah264enc constrained-baseline, CBR, sans B-frames,
  `key-int-max=300`, `h264parse config-interval=-1`), choisi par
  `configure_video_codec()` après sonde `vaapi_h264_available()` ; l'offre
  SDP met H264 constrained-baseline en tête (`profile-level-id=42e01f`,
  level-asymmetry-allowed=1 ; le SPS réel est niveau 4.2 en 1080p60) avec
  repli VP8 si le navigateur ou VAAPI refuse (`GSHINE_VIDEO_CODEC=vp8` force
  l'ancien mode). `aiortc_h264.PACKET_MAX = 1150` comme VP8 (MTU Tailscale),
  force_keyframe/PLI recrée le pipeline (IDR), la mise à l'échelle de session
  se fait dans `videoscale` GStreamer et le débit à chaud via la propriété
  `bitrate` de `vah264enc`. Mesures `bench_latency.py` 1080p60 haute :
  décodage Chromium **2,3–2,4 → 0,8–0,9 ms/image**, médiane globale ~2 ms de
  moins (bruit ±2 ms ; dernier run médiane 52 ms, p95 64 ms), 60 fps sans
  perte ; test Playwright **Firefox 162 + OpenH264 2.6** (même moteur/plugin
  que Zen) : H264 1080p60 décodé, 238 images/4 s, décodage ~0,9 ms, jitter
  ~0,9 ms. `mangohud_headless.py` (vkcube Vulkan) et `multiview_headless.py`
  passent avec H264 ; unité `test_encodeur_h264_vaapi` (clé/saut d'échelle/
  débit) dans `test_latency.py`.
- **Capture I420 et latence (19/12/2026)** : après `qmax=63`/pacing ×3
  (saccades disparues), retour utilisateur d'un input lag un peu plus grand ;
  mesures loopback `bench_latency.py` inchangées (1080p60 haute médiane
  ~53–54 ms, jitter buffer vidéo ~7 ms, décodage ~2,2 ms ; le bench et la
  latence manette n'ont pas régressé). Optimisation réelle : GStreamer sort
  l'I420 au lieu du RGB et l'encodeur n'a plus à convertir RGB→YUV (~2,7 ms
  par image 1080p économisés dans le chemin critique), et le redimensionnement
  des crans medium/low se fait dans le thread d'encodage au lieu de bloquer la
  boucle asyncio (manette/audio). Preuves : `check.sh` (149 tests), bench
  1080p60 haute ~53–54 ms, crans medium 1440×810 et `mangohud_headless.py`
  (vkcube Vulkan) toujours verts. Rapport couleur vérifié hors ligne : la
  conversion GStreamer BGRx→I420 et PyAV RGB→YUV donnent les mêmes valeurs à
  ±1 LSB (pas de dérive verte). Rappel : le ressenti dépend aussi de la sortie
  audio du client et de la charge du navigateur.
- **Multi-PC : lancement visible partout et autoplay (19/12/2026)** : une page
  restée oisive (aucun jeu) interroge `/api/status` toutes les 1 s
  (`idleStatusPoll`, aussi sur `visibilitychange`) et se connecte seule dès
  qu'un jeu est lancé depuis un autre PC — sans le relancer (`sendLaunch` n'a
  lieu que si `pendingLaunch` existe). `playVideo()` tente la lecture avec son
  puis, si le navigateur la refuse (`NotAllowedError`, page ouverte sans
  interaction), relance en muet (`audioMutedByPolicy`) avec toast « Son
  coupé » ; le premier `pointerdown`/`keydown` (`markUserGesture`) réactive le
  son. Depuis le 24/12/2026, tant que l'`AudioContext` reste suspendu par la
  politique d'autoplay, l'invite `#audioBlockedHint` « 🔊 Cliquez pour activer
  le son » est affichée et un clic sur 🔊 débloque sans muter. Preuve
  headless : `python3 tests/multiview_headless.py`
  (spectatrice oisive → lancement sur un 2e PC → WS unique, frames qui
  avancent, AudioContext bloqué simulé puis invite visible, clic 🔊 qui
  débloque sans couper, un seul gamescope lancé).
- **Tactile auto sans slot et manettes virtuelles fantômes (19/12/2026)** :
  la manette tactile auto-affichée (aucune manette physique) n'est **pas**
  dans le roster et ne réserve aucun slot tant qu'elle n'est pas réellement
  touchée ou activée manuellement (`touchPadRosterActive` = `manual ===
  "on" || touchPadClaimed`) ; un onglet spectateur ouvert ailleurs (ex. le PC
  serveur) ne vole donc plus le Joueur 1. Au premier appui, le client envoie
  d'abord `{t:"pads"}` avec la tactile puis les messages `pad` ; une manette
  physique qui arrive et masque la tactile auto reprend le slot 1
  (`syncTouchPadAuto` avant l'envoi du roster). Côté serveur,
  `GamepadSet._drop_pad` ferme et retire la manette uinput dès qu'un slot de
  poste est retiré (`update_roster`/`remove_station`) : plus de second
  périphérique Xbox fantôme vu par SDL/Wine quand la tactile se masque ou
  qu'un poste se déconnecte. Preuves : `tests/touchpad_headless.py`,
  `tests/pads_headless.py`, `tests/test_padreorder.py`.
- **Arrêt automatique sans navigateur** : quand tous les navigateurs sont
  fermés (aucune session WS) alors qu'un jeu tourne, le serveur l'arrête
  après **5 min** (`DEFAULT_IDLE_STOP_SECONDS = 300`, surchargable
  `--idle-stop N` ou `GSHINE_IDLE_STOP_SECONDS`, `0` désactive) ; une
  reconnexion annule le compte à rebours, un nouveau départ le réamorce, et
  la fin de jeu l'annule. Log `GAME: aucun navigateur connecté depuis 300 s
  — arrêt du jeu` ; `manager.stop()` + remise à zéro manette. Test :
  `tests/test_idle_stop.py`.
- **Clavier/souris (TK-11)** : option `#inputToggle` (cochée par défaut,
  persistée en localStorage) ; clic sur la vidéo (`tabindex="0"`) donne le
  focus et active la capture clavier/souris avec un **pointeur libre** (pas de
  pointer lock ; la souris est envoyée en coordonnées absolues normalisées ;
  le curseur reste utilisable hors vidéo et réapparaît au moindre mouvement
  sur la vidéo, où il ne se masque qu'après 2 s d'inactivité — cf. masquage
  auto du curseur). Envoi WS dédié :
  `{t:"key", code, down}` avec `KeyboardEvent.code` physique (AZERTY
  préservé : touche A = code `KeyQ` → evdev `KEY_Q` → keycode X11 24), répétition
  ignorée (`ev.repeat` + état maintenu serveur) ; `{t:"mouse", kind:"move",
  abs:[x,y]}` normalisé 0..1 (zone vidéo `object-fit: contain`, clic compris),
  `kind:"button", button:0..4, down` (gauche/milieu/droit/portable),
  `kind:"wheel", dx, dy` (dy>0 = bas) ; le serveur accepte aussi
  `kind:"move", rel:[dx,dy]` (`detail=1`) pour compatibilité/tests mais la
  page n'envoie que `abs`. `{t:"input_reset"}` et relâchement automatique de
  toutes les touches/boutons au blur, `visibilitychange`, déconnexion WS et
  arrêt du jeu. Les champs texte (chat, pseudo, etc.) ne capturent pas le
  clavier. Côté serveur, `XTestInput` injecte via **XTest** dans le Xwayland du
  run courant (`GameManager.display`) : `EV_KEY` traduit en
  `X.KeyPress/Release`, souris absolue via `XWarpPointer` (normalisé ×
  résolution gamescope ; `XTestFakeMotionEvent` absolu est ignoré par Wine
  quand le pointeur est confiné au jeu — constaté sur 3DMark/Wine), relative
  en `detail=1`, boutons 1/2/3/8/9, molette
  boutons 4/5/6/7. Pourquoi XTest et pas uinput clavier/souris : gamescope
  headless ne consomme pas les nouveaux périphériques uinput (essai : aucun
  événement reçu par le client X11), alors que XTest atteint directement le
  jeu ; aucune lecture ni grab des périphériques physiques de l'hôte, seul
  l'affichage X du run est visé (injecteur fermé et touches relâchées dans
  `_stop_locked`). Hooks page
  `__gshineInputState/SendKey/SendMouse/SetInput/InputReset` (alias
  `__lgpWebstream*`). Preuve headless :
  `python3 tests/input_headless.py` (cible `tests/input_game.py` qui
  journalise les événements X11 reçus, client Playwright
  `tests/input_headless.mjs`) : clic vidéo → mouvement/ButtonPress aux coords
  gamescope, déplacement libre du pointeur vers une autre position, KeyW/KeyQ
  codes physiques, répétition, blur, boutons droit/milieu, molette, option
  décochée, KeyE relâchée à l'arrêt.
- **Faux « son très faible » = boucle musique du jeu (20/12/2026)** : sur
  Croc 2 (`.wgp`), les passages de ~5 s où le son devient presque inaudible
  sont la musique du jeu elle-même, pas Gshine. Preuves : le PCM brut du
  moniteur du sink nul se répète **à l'identique** (corrélation 1,000) tous
  les **260,63 s** (fin de piste en fondu jusqu'à ~-60 dB puis reprise), gen1
  suit exactement le moniteur serveur (simple décalage constant dû au volume
  du flux Firefox à 76 %), une tonalité 440 Hz de contrôle sur un autre sink
  nul reste plate pendant un fondu, et aucun événement volume/mute/cork
  PipeWire n'a lieu. Le vrai correctif audio reste `129414d` (hints basse
  latence sur la piste vidéo uniquement).
- **Audio vers le sink nul (TK-18)** : `PULSE_SINK` ne suffit pas pour les
  clients PipeWire natifs (SDL3/miniaudio, ex. `BM64Recompiled`) qui jouent sur
  la sortie par défaut de l'hôte et laissent le stream muet (le son restait
  audible sur l'hôte après fermeture du navigateur). `GameManager._route_audio`
  lance toutes les 0,3 s `route_game_audio()` : `pw-dump` repère les nœuds
  `Stream/Output/Audio` dont le client a un `application.process.id` dans
  l'arbre du run (PID gamescope + descendants), vérifie les liens vers le sink
  nul (`node.name == sink_name`) et déplace les flux non liés via
  `pactl move-sink-input <serial_flux> <serial_sink>`. Journalisé
  `AUDIO: flux du jeu redirigé vers …` ; tâche annulée dans `_stop_locked`,
  désactivée par `--no-audio`. Preuve réelle : `python3
  tests/audio_route_headless.py` (lance `pw-play` sur silence, sink nul
  temporaire, vérifie le déplacement et le lien) ; unités
  `tests/test_audio_route.py`.
- **Banc comparatif double architecture (TK-28, WS uniquement)** : `tests/bench_latency.py`
  accepte `--transport ws`, `--tunnel` (quick tunnel Cloudflare via
  `tunnel.sh`, résolution DoH du sous-domaine éphémère avec attente jusqu'à
  60 s car le DNS public met ~6 s à publier, 2 tentatives), `--late-joiner`
  (2e page en cours de route) et `--relaunch` (bascule FPS → réglage en attente
  → clic Relancer, vérifie nouveau PID + flux repris). `tests/bench_compare.py`
  enchaîne 960x540@30 medium et 1280x720@60 high × {WS local, WS tunnel}
  et écrit JSON + captures PNG (archive comparative avant retrait WebRTC :
  `tests/2026-12-21/`,
  `bench_compare.json`) ; `web/app.js` expose `queueMax` dans
  `__gshineTransport()`. Résultats (médiane vidéo / p95 / manette
  état→uinput, 0 erreur, file de décodage max 4) : 960x540@30 WebRTC local
  73,5/93 ms · 4,7 ms, WS local 63,5/80 ms · 4,3 ms, WS tunnel 79,5/95 ms ·
  22,2 ms ; 1280x720@60 WebRTC local 52,0/66 ms · 4,6 ms, WS local
  42,0/55 ms · 5,2 ms, WS tunnel 60,0/71 ms · 14,9 ms. Écarts : WS local
  gagne ~8–10 ms sur WebRTC (pas de jitter buffer/SRTP/BWE WebRTC, même H264
  VAAPI) ; le tunnel Cloudflare ajoute ~15–20 ms au trajet (vidéo et manette)
  et le WS tunnel reste proche du WebRTC local ; client tardif et relance OK
  dans les 6 cas (aucune erreur page/WS, audio Opus/WebRTC reçu). Les fichiers
  de `tests/` utilisent désormais `~/.cache/opencode` par défaut (module
  Playwright `pw`, captures, temporaires) au lieu de `/tmp/opencode`.
- **Test réel Android 4G (TK-29)** : `tests/android_4g.py` démarre le serveur
  WS+WebCodecs avec mot de passe derrière un quick tunnel (`tunnel.sh`), expose
  Chrome Android via `adb forward tcp:9222 localabstract:chrome_devtools_remote`
  et pilote `tests/android_4g.mjs` avec Playwright `connectOverCDP`. Le client
  corrige l'horloge téléphone par `ws_ping`/`ws_pong` (petit hook WebSocket +
  wrapper `VideoDecoder`) pour mesurer l'âge image (blocs timestamp de
  `latency_game.py`), la cadence/sortie décodeur, `decodeQueueSize` et les
  erreurs ; nettoyage serveur/tunnel/forward/force-stop Chrome. Mesures réelles
  Samsung SM-A536B Android 14 / Chrome 117 / 4G Swisscom / tunnel : 960x540@30
  medium (encodé 720x404) âge méd. 110,1 ms, p95 125,6 ms, 30,01 fps, file max
  8 puis 0, 0 erreur, audio Opus OK (aucune accumulation) ; 1280x720@60 high
  (encodé 1280x720, ~6 Mbit/s) âge méd. 432,6/849,0 ms sur 2 runs, p95
  1086,6/1308,0 ms, max 1119,6/1357,0 ms, sortie décodeur ~51,3 fps, file qui
  monte à 60/75 et reste pleine (accumulation reproductible, pas de gel dur) :
  720p60 high non tenable sur ce téléphone en 4G+tunnel (décodeur/rendu Android
  ~51 fps + gigue/TCP HOL 4G), préférer 960x540@30 medium. Résultats et captures
  dans `tests/2026-12-22/` (`resume.txt`, JSON + PNG). Chrome Android doit être
  activé temporairement (`pm enable --user 0 com.android.chrome`) puis restauré
  (`pm disable-user`) ; Firefox Android 162 n'expose pas WebCodecs.
- **Interface mobile (TK-32)** : media query mobile commune
  `(max-width: 720px), (max-width: 950px) and (max-height: 520px)`
  (`isMobileLayout()` dans `app.js`) avec `viewport-fit=cover` et
  `env(safe-area-inset-*)`. En-tête compact 52px/44px paysage : `#headerSheet`
  (réglages FPS/résolution/qualité, toggles, indicateur, statut, déconnexion)
  est un tiroir fermé par défaut ouvert via `#mobileMenuBtn` (Échap ou clic
  hors tiroir), tandis que les actions essentielles restent des boutons
  icônes 40px au pouce (Jeux, flux, Arrêter, plein écran, manette tactile,
  chat). Sur mobile, `body` est en `100dvh` sans scroll, `main`/`.videoWrap`
  prennent tout l'espace restant (vidéo/canvas plein cadre), les panneaux
  Jeux/Chat sont des surimpressions `fixed` sous l'en-tête (fermeture par
  bouton/croix), les jeux sont fermés au chargement et un lancement depuis le
  navigateur referme tiroir/panneaux. La manette tactile utilise des cibles
  adaptées (34x30 min portrait, 40x32 paysage, sticks 70/86, safe areas) sans
  débordement (portrait 390x844, paysage 844x390, 360x740). Preuve headless :
  `MOBILE_UI_SHOT_DIR=tests/2026-12-22 python3
  tests/mobile_ui_headless.py --json-out tests/2026-12-22/mobile_ui.json`
  (captures `tests/2026-12-22/mobile-*.png`, rapport `tk32-mobile.txt` :
  en-tête 52/44 px, canvas WS 480x270 avec flux, bouton tactile A -> pad 1/0,
  tiroir/panneaux testés, desktop `ui/touchpad/launch/pads/replace_headless.py`
  verts). Hooks `__gshinePanelsState()` exposent `headerSheetOpen`,
  `headerSheetBtnExpanded`, `mobileLayout`.
- **Nettoyage** : SIGTERM/SIGINT ou fin de gamescope → fermeture des sessions
  WS, pipelines GStreamer NULL, kill du groupe gamescope + descendants vérifiés,
  déchargement du module `module-null-sink`, fermeture uinput, sockets
  gamescope/Xwayland apparus pendant le run retirés. Vérifié : 0 processus,
  0 module null-sink, plus de socket X2.

- **Audio découplé de la vidéo, contrôle de flux et baisse Auto rapide (24/12/2026)** :
  cause des coupures de son de plusieurs secondes = tête de file TCP sur la WS
  unique : une rafale/saturation vidéo remplissait le socket et l'audio
  derrière était jeté (>250 ms) ou livré en rafale puis abandonné par la
  planification WebAudio (mesuré sur flux 10 Mbit/s étranglé 4 s à 200 Ko/s :
  96 paquets audio manquants, ~0,96 s de silence). Correctifs :
  - **WS audio dédiée** : la page ouvre `/ws?audio=1&sid=<sid>` (welcome
    principal contient `"audio":"split"`) ; `handle_ws_audio` n'envoie que
    `audio_init` + Opus, sur son propre socket TCP, sans compter comme
    spectateur (`SessionEntry.audio_only`, filtré de `count`/broadcast/
    qualité, fermé par `close_audio_for(sid)` à la fin de la session
    principale). La WS principale ne lance plus `audio_session_task` en mode
    split ; un `/ws` brut (tests, anciens clients) garde l'audio inline
    (`"audio":"inline"`). Les compteurs de test `wsCount` ignorent la WS
    `?audio=1` (seule la WS principale compte, propriété « pas de
    reconnexion » conservée).
  - **Contrôle de flux vidéo par fenêtre acquittée** : la page envoie
    `{t:"ws_ack", v:<octets vidéo reçus>, rtt:<ms>}` toutes les 10 ms (ou
    8 Ko, min 6 ms entre deux envois) ; le serveur borne la vidéo en vol à
    `débit cible × (RTT + 80 ms)` borné [16 Ko, 384 Ko]
    (`video_inflight_window`) et envoie l'audio avant chaque trame. Une image
    clé (`VideoItem.key`) passe même fenêtre pleine
    (`video_can_send`), mais les deltas suivants attendent la fenêtre de base :
    ne PAS élargir la fenêtre en permanence de la taille de la clé (essayé :
    fenêtre +50–200 Ko pendant ~5 s, plus de données en vol et micro-saccades
    à 10 Mbit/s). La file de backlog garde jusqu'à 30 images ou 300 ms d'âge
    (`VIDEO_BACKLOG_MAX_AGE_MS`) : une image clé 1080p (50–250 Ko) dépasse la
    fenêtre de base le temps de son acquittement ; avec l'ancien seuil de
    6 images / 100 ms, chaque keyframe purgeait la file et déclenchait
    `{t:"video_drop", count, pressure}` (« spectateur en retard (7 trames
    ignorées) » toutes les ~60 s sur tunnel, baisse Auto ×0,5 `serveur` en
    boucle, constaté 24/12/2026). La pression seule (`serverPressure`, fenêtre
    pleine pendant une image clé) n'est plus une raison de congestion dans
    `adaptive.js` : seuls les vrais deltas jetés (`serverDropped`) comptent. Si
    le lien ne suit pas, le backlog jette des deltas, demande une image clé et
    envoie `{t:"video_drop", count, pressure}` (au plus toutes les 100 ms). Le
    socket TCP n'est plus jamais rempli de vidéo : l'audio n'attend plus
    derrière elle, la latence de file est bornée et le RTT de base ne bride
    pas les liens tunnel/4G. Le `video_init` non encore envoyé est conservé
    lors d'une purge de file. **Changement de résolution sans frame noire** :
    `handleWsVideoInit` ne redimensionne plus le canvas (cela l'effaçait avant
    la première image du nouveau flux) ; le redimensionnement se fait dans
    `presentWsPendingFrame` juste avant `drawImage` (même tâche JS), l'ancienne
    image reste affichée pendant la bascule.
  - **Micro-saccades vidéo (24/12/2026)** : constatées avec la qualité Auto
    restée haute (bonne) ; sonde WS locale sur le flux 1080p60 de Castle of
    Illusion : image clé toutes les 5,0 s (`key-int-max=300`) de 46–67 Ko
    contre des deltas ~10 Ko (max 14 Ko), soit ~50–100 ms de gel d'arrivée à
    chaque clé sur tunnel, et la fenêtre élargie en permanence ajoutait
    ~50–200 Ko en vol. Correctifs : `H264_KEY_INT_MAX = 1024` (~17 s à 60 fps,
    max `vah264enc`) — les clés à la volée restent immédiates via `force_key`
    (resync/erreur/spectateur) et le WS/TCP ne perd pas de paquets — et
    fenêtre de base seule avec clé prioritaire transitoire. Puis (même jour,
    micro-saccades persistantes à haut débit) : présentation des images calée
    sur `requestAnimationFrame` (`onWsVideoFrame` → `scheduleWsFramePresent`,
    première image immédiate, une image par rafraîchissement, la plus récente)
    au lieu de peindre hors vsync ; acquittements deux fois plus fins (10 ms /
    8 Ko) puis fenêtre élargie 26/12 (marge 80 ms, plafond 384 Ko) contre les
    arrêts-relances tunnel à 16 Mbit/s (l'ancienne 35 ms/128 Ko laissait la
    fenêtre se vider pendant la gigue d'acquittements : `pression_ms` 50–116 et
    STUTTERs 100–200 ms répétés en Très haute) ; pour réduire les
    rafales réseau quand le débit cible est au maximum. Coût mesuré : latence
    d'affichage 720p60 médiane 38,5 → 50 ms (`ws_slow_decoder_headless.py`,
    p95 61 ms, 0 resync) — échange fluidité/latence assumé, puis présentation
    repassée en peinture immédiate le 24/12/2026 pour la latence (médiane
    46 → 37 ms, p95 47 ms). Vérifié sonde
    locale 720p60 : clés espacées de 17,06 s, 1131 images, 60,07 fps, écart
    max 17,5 ms (p95 17,1 ms) ; `cargo test` 85 verts, `./check.sh` 155 verts,
    `ws_transport_headless.py`, `multiview_headless.py` (autoplay audio
    simulé) et `ws_congestion_headless.py` verts (0 resync audio, 0 buffer
    abandonné, 0 frame noire).
  - **Auto plus réactif** (`web/adaptive.js`) : en plus de la persistance
    2 s existante (inchangée), signaux sévères = RTT ≥ 800 ms (âge du plus
    ancien `ws_ping` en vol, plusieurs pings possibles, plus de cécité
    pendant un gel), gel de réception ≥ 800 ms, jitter ≥ 0,25 s, perte
    serveur (`serverDropped`, mémorisé 2 s ; `serverPressure` seul ignoré) →
    baisse ×0,5 après 0,4 s, pic consommé une fois, puis aucune remontée
    pendant 6 s (`severeHoldMs`). `pingAgeMs`/`serverDropped`/`stallMs`
    exposés dans l'échantillon ; logs `QUALITE` avec raisons
    (`serveur`, `rtt`, `gel`, `pic`).
  - **AVCC côté serveur** : `annexb_to_avcc` convertit les access units H.264
    (SPS/PPS/AUD retirés) et pose `WS_FLAG_AVCC` (bit 2 de l'en-tête) ; le
    client décode directement sans parcours/allocation JS par image (fallback
    Annex B conservé).
  Preuves : `tests/ws_congestion_headless.py` (navigateur + proxy TCP 200 Ko/s
  4 s sur flux 960x540@60 Auto : audio 0 resync/0 buffer abandonné, écart
  audio max ~100 ms, Auto 10 Mbit/s → ~700 kbit/s en ~4 s, 800+ images
  décodées, `canvasStats.clearsWithoutDraw === 0` au changement de
  résolution/qualité) ; sonde WS ralentie : 0 paquet audio manquant (contre
  96 avant) ;
  `tests/adaptive_controller_test.cjs` (pics sévères, gel, drops serveur,
  prudence) ; `cargo test` 85 verts (dont fenêtre en vol, acquittements,
  `annexb_to_avcc`, canal audio hors spectateurs) ; `./check.sh` 155 tests
  verts ; `ws_transport_headless.py`, `ws_slow_decoder_headless.py` 720p60
  (méd 38,5 ms, 0 resync) et 1080p60 décodeur lent (méd 52 ms, p95 146 ms,
  resyncs 4) verts.
- **Fluidité tunnel : convergence Auto sous la capacité (25/12/2026)** :
  constat dans `server.log` (tunnel Cloudflare, Auto monté à 16 Mbit/s) :
  purge récurrente de 19–20 trames (~300 ms de gel + image clé) toutes les
  40–60 s, baisse sévère ×0,5, prudence 6 s puis remontée — la saturation du
  lien fait vieillir la file serveur jusqu'à `VIDEO_BACKLOG_MAX_AGE_MS`.
  Correctifs :
  - serveur (`server.rs`) : `video_drop` porte `pressure_ms` = âge (ms) de la
    plus ancienne trame en attente, émis toutes les 50 ms dès qu'il atteint
    `PRESSURE_MIN_AGE_MS = 100` (seuil relevé le 25/12 soir : à 50 ms la
    gigue TCP/QUIC du tunnel déclenchait des baisses inutiles, chacune
    produisant une image clé IDR de l'encodeur ; une image clé en vol est
    ignorée via `key_guard_bytes` jusqu'à son acquittement) ; le message part
    sur la WS audio dédiée quand elle existe (`SessionHub::send_audio_for`,
    sinon repli WS vidéo) pour ne pas attendre derrière les octets vidéo
    (HOL TCP) ;
  - page (`web/app.js`) : `handleVideoDropMessage` traite `video_drop` reçu
    sur la WS principale OU la WS audio, déclenche un échantillon adaptatif
    immédiat dès `pressure_ms >= 100`, et lisse le débit reçu sur ≥250 ms
    (`wsThroughputPrev`, moyenne exponentielle) car un échantillon de 50 ms
    tombe entre deux rafales TCP ;
  - `web/adaptive.js` : raison `pression` (ignorée pendant le démarrage 7 s
    `startup` — vrai aussi avant la première image du flux courant, lancé ou
    remplacé, avec remise à zéro de `wsPlaybackStartedAt` dans
    `prepareReplaceSurface`/`handleWsVideoInit` : un lancement de jeu ne
    déclenche plus de baisse de pression prématurée qui bloquait Auto en
    Moyenne pour toute la partie (constaté GoldenEye 12:49) — et si
    `pressure_ms < pressurePersistMs = 100`) — baisse
    `min(×0,85, 0,85 × débit reçu lissé)` avec cooldown 250 ms (même après
    une montée récente), prudence 3 s, plafond mémorisé
    `pressureCeiling` fixé exactement au débit retenu (aucune remontée juste
    après la baisse, même quand le facteur ×0,85 domine l'estimation),
    relevé de 3 % après 60 s stables sans pression pour re-sonder. **Une seule baisse par épisode**
    (`pressureConsumed`, réarmé après `pressureRearmMs = 1,5 s` sans
    pression) : la file déjà en attente met des centaines de ms à se vider et
    déclenchait sinon une cascade (`12:34 13,2→10,5→9,2→8,1→7,1→6,4 Mbit/s`
    observée en tunnel réel). **Rattrapage si la saturation persiste** :
    `pressureRetryMs = 2 s` réarme `pressureConsumed` même sans retour au
    calme, sinon une cible encore trop haute restait bloquée avec une file à
    100–300 ms en continu (saccades Mario Kart 12:53 à 9,2 Mbit/s après
    16→13→9). La simple `serverPressure` reste hors
    `congestionReasons` (test existant) et une pression courte sans perte ne
    baisse toujours pas.
  - **Saccades en mouvement corrigées (26/12/2026, 17h)** : relance depuis le
    dépôt servait en réalité le web installé de l'image
    (`/usr/share/gshine/web`, ancien contrôleur qui baissait sur `pression` et
    purgait la file) au lieu de `web/` du git : `find_web_dir()` essaie
    désormais `CARGO_MANIFEST_DIR/web` **avant** `/usr/share/gshine/web` et
    `server.py` pose `GSHINE_WEB_DIR=<dépôt>/web` s'il est absent. Serveur :
    une image clé respecte la fenêtre en vol comme un delta
    (`video_can_send(ack_seen, inflight, window)` : plus d'empilement clé
    100–265 Ko + deltas jusqu'à 649 Ko → trous 170–215 ms), plus de purge
    préalable des deltas au changement de débit (l'IDR vidait déjà la file :
    −80 ms au 17:04:03), commandes montantes espacées à ≥ 3 s et ≥ 10 %
    (montée Auto en ~4 IDR au lieu de ~10). Adaptatif : sur une vraie perte
    serveur (`serverDropped`), baisse ×0,75 bornée par 0,9 × débit livré lissé
    et plafond `rateCeiling` tenu 60 s puis re-sondé +5 %/min (fini la boucle
    16→8→16 en mouvement sur tunnel) ; le journal STUTTER ajoute
    `transport=<n> ms` (âge WS→décodage de la frame présentée) pour séparer
    réseau et décodage. **Creusage 18h** : le log STUTTER descend à 60 ms et
    porte `age=<n> ms` (envoi serveur → affichage, via sent_ms + horloge
    calibrée) et `livré=<n> kbit/s` (débit reçu lissé) ; `VIDEO` journalise un
    résumé `tailles 5s` (nb, moyenne, max, kbit/s) et les trames non clés
    >= 48 Ko (au plus 1/s). Mesure pendant une partie réelle : hoquets de
    74–166 ms sur tunnel Cloudflare à 16 puis 8 Mbit/s, avec `age ≈ trou`
    (trame en retard dans le chemin) et parfois `age` faible sur grosse trame
    P (gel du jeu/encodeur) ; un client direct local Playwright sur le même
    flux 16 Mbit/s n'avait aucun trou >60 ms (max 24,8 ms, 61 fps) → la
    gigue est celle du tunnel. Pression/saccades sont donc restées
    **télémétrie seule** dans `adaptive.js` (retour utilisateur : Auto tombait
    et restait en Haute/Moyenne sans améliorer la fluidité).
    Preuves : `node tests/adaptive_controller_test.cjs`
    (`testPressionEtSaccadesTelemetrieIgnoree`), `cargo test` (88).
    **Mangohud → Auto bloqué à 2,5 Mbit/s (26/12 17:54)** : décocher/recocher
    mangohud en jeu envoyait `settings` → `apply_run_quality("auto")` →
    `SessionQuality::configure("auto")` remettait *toutes* les sessions à
    `AUTO_START_BITRATE` (2,5 Mbit/s) alors que le contrôleur de la page
    restait figé sur 16 Mbit/s (affichage « Auto Très haute »). Corrigé :
    `configure("auto")` conserve le débit Auto courant si le mode était déjà
    `auto` (seul un vrai changement de mode réinitialise) et `adaptive.js`
    expose `syncBitrate()` ; le message serveur `quality` en auto recale le
    contrôleur (`app.js`) pour ne plus jamais diverger de l'encodeur, sans
    jamais dépasser les plafonds locaux (décodeur/appareil/pertes serveur) ;
    si le serveur est plus haut, la cible bornée lui est renvoyée en
    `adaptive`. Tests
    `session_fixe_et_adaptative` (Rust) et
    `testSyncBitrateRecaleSansCascade` (Node). Le log `STUTTER` porte aussi
    `event_lag`, `loop_lag` et `rtt` (diagnostic thread principal vs
    navigateur vs réseau ; miroir temporaire retiré).
  - **micro-coupure au changement de qualité auto (25/12/2026, mesurée)** :
    un `enc.set_property("bitrate", …)` sur `vah264enc` (gst_helper) fait
    émettre à l'encodeur une **image clé IDR transitoire** (NAL 9,7,8,5
    vérifiés : 37–44 Ko à 640×360, 68 Ko à 1080p pour ~11 Ko de trame
    normale ; testé aussi en VBR/QVBR/CQP/`cpb-size` : tous les changements
    de propriété RC forcent l'IDR) ; sur tunnel cette rafale de ~100 ms se
    transmet en file et se ressent comme ~0,2 s de ralenti. Conséquence :
    garder les changements de débit rares (seuil de pression 100 ms, une
    seule baisse par épisode, plafond = cible) et les espacer. Côté serveur, `bitrate_command_due`
    (server.rs) laisse les **baisses immédiates** (sécurité/pression), mais
    espace les **hausses** à ≥ 3 s (`BITRATE_UP_MIN_INTERVAL`) et ignore les
    hausses < 10 % (`BITRATE_UP_MIN_RATIO`) ; côté page, `pressureCeiling == cible`
    évite le petit changement de remontée +6 % après chaque baisse. Le
    décrochage du cran `high/veryhigh` ne changeait pas l'échelle (1,0) ; les
    vrais changements de résolution (`scale`) restent réservés aux seuils
    1,4/6 Mbit/s.
  - **Télémétrie des micro-coupures (25/12/2026, seuils adaptatifs 26/12)** :
    le client mesure l'intervalle entre images présentées et envoie
    `{t:"stutter", gap, queue, pressure, pressure_ms, bitrate, resyncs}`
    (WS principale, au plus une fois par seconde) quand un trou dépasse le
    seuil adaptatif `max(60 ms, cadence source × 1,5)` (et événement/rouge
    graphique `max(80 ms, cadence source × 1,8)`) hors démarrage/remplacement ;
    le serveur le journalise `STUTTER: trou client … ms`, et journalise aussi
    `VIDEO: image clé seq=… … octets` et `QUALITE: encodeur débit=… kbit/s`
    pour corréler une saccade avec une image clé (GOP `key-int-max=1024`
    vérifié : `key-int-max=0` force en réalité une image clé toutes les 60
    images ; 1024 donne bien une clé à 0/1024/2048) ou une commande de débit.
  Preuves : `tests/adaptive_controller_test.cjs` (pression soutenue → 6,8 M
  sur lien 8 M, plafond 6,8 M, stabilité sans remontée, re-sondage +3 % à
  60 s, une seule baisse par épisode + réarmement, pression
  courte/startup ignorées, baisse malgré montée récente), test Rust
  `commandes_bitrate_espacees_et_seuil` (87 tests), banc local
  `/tmp/opencode/test_bitrate.py` (rafale au set_property),
  `tests/ws_congestion_headless.py --rate-bps 1000000` (proxy 8 Mbit/s : 0
  trame serveur ignorée/purge, contre 38–77 avant),
  `ws_congestion_headless.py` par défaut (fort étranglement 1,6 Mbit/s :
  audio intact, baisse pression/sévère), `./check.sh` (155) et `cargo test`.
  `tests/rust_common.py` pose
  `GSHINE_WEB_DIR=<repo>/web` par défaut : sans ça les harnais testaient la
  copie installée `/usr/share/gshine/web` (prioritaire dans `find_web_dir`)
  au lieu du client du dépôt.
- **Auto = Très haute sur tunnel, pression ignorée, pertes réelles seules (26/12/2026)** :
  constats successifs dans `server.log` (tunnel Cloudflare) : l'ancien
  contrôleur baissait le débit sur la pression de file serveur
  (`serverPressure`/`pressure_ms`, trames en attente derrière la fenêtre
  d'acquittement) en prenant 0,85 × le débit livré pendant la gigue : en
  quelques secondes Auto tombait de 12 Mbit/s à 9,2 puis 5,7 Mbit/s (Moyenne),
  alors que le **cran fixe Très haute 16 Mbit/s tenait sans aucune saccade**
  (16 s consécutives sans STUTTER, bascule manuelle 05:23:47→05:24:03).
  Autre bug : au retour Auto après un cran fixe, `resetAdaptiveController`
  ne remettait pas `wsAdaptivePrev` à zéro ; le premier échantillon relisait
  les compteurs cumulés `serverDropped` et déclenchait une baisse sévère
  immédiate vers Basse/Moyenne. Et `resync_for_bitrate_drop` (purge des deltas
  en file lors d'une baisse) incrémentait `dropped_frames` via l'état
  `dropping`, ce qui relançait une baisse « serveur » en cascade.
  État final : plafond Auto = **16 Mbit/s** (`AUTO_MAX_BITRATE`,
  `QUALITY_BITRATES.veryhigh`) ; la pression de fenêtre est **ignorée** par
  `web/adaptive.js` (télémétrie seule, `video_drop`/`pressure_ms` restent
  journalisés) ; seules les vraies pertes serveur (`serverDropped`, purge de
  file `spectateur en retard` loguée), le décodeur, le RTT/jitter/gel persistants
  ou un pic sévère font baisser ; après une perte serveur la baisse sévère ×0,5
  garde 6 s de prudence puis remonte (plus de plafond `pressureCeiling` ni de
  re-sondage +3 %/60 s qui bloquaient Auto en Haute) ; `resetAdaptiveController`
  remet `wsAdaptivePrev=null` et le premier échantillon repart à
  `serverDropped=0` ; `VideoBacklog.resync_silent` distingue les abandons de
  resync de baisse (silencieux, non comptés) des pertes de congestion réelles.
  Preuves : `node tests/adaptive_controller_test.cjs` (pression ignorée,
  pertes serveur → baisse puis remontée à 16 Mbit/s), `cargo test` (89),
  `./check.sh`, `tests/adaptive_headless.py` (plafond 16 Mbit/s),
  `tests/ws_congestion_headless.py`.
- **Icônes des jeux dans la liste (TK-78)** : chaque ligne `.game-row`
  affiche l'icône du paquet `.lgp`/`.wgp` (`.icon.png` à la racine du squashfs)
  extraite comme Gablue/glauncher par `unsquashfs -no-progress -cat <paquet>
  .icon.png`, avec repli sur `<cache_dir>/pack-icons/<slug>.png` déjà extrait
  par glauncher (`slugify` miroir de `library.rs`) ; cache propre par
  (chemin, mtime_ns) sous `$XDG_CACHE_HOME/opencode/gshine/game-icons` +
  marqueur `.miss` si le paquet n'a pas d'icône. Serveur : `GET
  /api/game-icon?path=…` renvoie `image/png` (404 sinon, cache HTTP 1 h).
  Page : `<img class="game-icon" loading="lazy">` dans `.game-icon-wrap`
  (repli 🎮 discret si absente/échec). Preuve : `tests/test_gamelist.py`
  (4 cas : slugify, repli glauncher, extraction simulée + `.miss`, endpoint
  200/404) et capture `tests/2026-12-22/tk78-game-icons.png` (655 jeux,
  icônes réelles affichées).
- **Applis dans la liste (26/12/2026)** : `GET /api/games` renvoie aussi
  `apps` (liste fixe serveur, `gamelist::list_apps`) : **Jellyfin**
  (`app:jellyfin` → `flatpak run org.jellyfin.JellyfinDesktop --tv
  --fullscreen`), **Gablue TV** (`app:gablue-tv` → `/usr/bin/tvqt
  --fullscreen`), **YouTube** (`app:youtube` → `flatpak run
  rocks.shy.VacuumTube --fullscreen`, VacuumTube). Le client n'envoie jamais
  de commande : `{t:"launch", path:"app:…"}` est résolu par
  `gamelist::app_command` (liste blanche, pas de `GABLUE_ES_LAUNCH` pour que
  `killthemall` d'ES-DE ne tue pas une appli Gshine) puis lancé comme un jeu
  (gamescope headless, sink nul, manette virtuelle). Icônes statiques
  `web/apps/{jellyfin,gablue-tv,youtube}.svg` (Jellyfin et VacuumTube reprises
  des exports flatpak installés, Gablue TV dessinée), servies par
  `serve_static` avec MIME `image/svg+xml`. Page : section « Applis » en tête
  de `#gamesList` (`.app-row`, badge `appli`, icône `img.game-icon`), puis
  section « Jeux » (`.game-row`) ; la recherche, la sélection et la
  navigation clavier (`selectRowAt`, flèches, Entrée, double-clic) couvrent
  les deux types ; le compteur et `__gshineGames().total` restent les jeux
  (les tests headless comptent `.game-row`, les applis sont `.app-row`).
  Tests : `tests/test_gamelist.py` (`test_applis_dans_la_liste`, icônes SVG
  servies) + test Rust `applis_listees_et_commandes`.
  **Libellés appli/jeu (27/12/2026)** : quand l'élément courant a `kind ===
  "app"`, la page dit « Appli » (lancée, en cours, terminée, arrêtée et
  `describeExit` → « L'appli s'est terminée… ») au lieu de « Jeu » ; les jeux
  gardent « Jeu » (chaînes littérales conservées pour les tests statiques). Nécessite le binaire
  Rust reconstruit et un redémarrage du serveur (le web seul sert les icônes
  mais l'ancien serveur n'a ni `apps` ni `app_command`).
  **Manette tactile avec les applis** : `touchPadAutoVisible()` renvoie faux
  (sur mobile, hors manette physique) quand `currentGame.kind === "app"` —
  Jellyfin/Gablue TV/YouTube gèrent la manette nativement, le pad tactile
  reste masqué par défaut et s'active au besoin via le bouton 🎮
  (`touchPadManual = "on"`). `updateLaunchUi()` appelle `syncTouchPadAuto()`
  pour suivre les changements de jeu/appli.
  **Crash serveur au lancement de Gablue TV (26/12/2026)** : tvqt crée/détruit
  des fenêtres au démarrage ; `active_window_rect()` faisait `QueryTree` puis
  `XGetWindowAttributes` sur une fenêtre disparue entre-temps, et le handler
  d'erreur X par défaut de Xlib faisait `exit(1)` (BadWindow, tout le serveur
  Gshine mourait). `src/input.rs` installe désormais aussi un `XSetErrorHandler`
  silencieux (`x_error_handler` renvoie 0) en plus du `XSetIOErrorHandler` :
  l'appel fautif renvoie 0 et la fenêtre est ignorée. Test statique dans
  `tests/test_latency.py`.
  **Son des applis flatpak (VacuumTube/Jellyfin)** : la redirection
  automatique vers le sink nul (`route_game_audio`/`parse_game_audio_streams`)
  lit `pipewire.sec.pid` puis `application.process.id` ; pour les clients
  PulseAudio flatpak (Chromium/Jellyfin), `pipewire.sec.pid` est le démon
  `pipewire-pulse` et `application.process.id` est le PID sandbox : ces flux
  sont déjà liés au sink par `PULSE_SINK` (`target.object`), et on les
  identifie par `window.x11.display` (affichage Xwayland de gamescope) pour le
  démute. Test Rust `audio_flatpak_utilise_le_pid_hote_pipewire`.
  **Démute auto des applis** : au lancement d'une appli, chaque flux audio
  Stream/Output/Audio de son affichage X est examiné ; s'il démarre muet
  (ex. VacuumTube qui persiste son bouton muet), `wpctl set-mute <node> 0`
  l'active une seule fois (`unmute_app_streams_from_dump`, flux mémorisé dès
  la première observation pour ne pas annuler un mute volontaire ensuite).
  Test Rust `demute_flux_appli_une_seule_fois` ; log
  `AUDIO: flux muet de … démute (nœud …)`.
  **Pas de MangoHud pour les applis** : `kind == "app"` retire `MANGOHUD`,
  `MANGOHUD_CONFIG` et `GSHINE_MANGOHUD` (l'overlay n'y sert pas ; la couche
  Vulkan MangoHud faisait planter tvqt/libmpv en SEGV dans `vkCreateDevice`
  au premier clic qui démarre le décodage vidéo). Les jeux le gardent.
  **Instances d'appli déjà lancées** : avant d'ouvrir `app:*`,
  `kill_existing_app_instances` tue l'appli hors Gshine (ou les restes
  orphelins d'un gamescope précédent : tvqt/Jellyfin mono-instance
  quitteraient aussitôt). Correspondance par **arguments exacts/basename**
  (`gamelist::app_process_patterns`), jamais par sous-chaîne (un shell dont
  l'argv mentionne le nom de l'appli était tué). Arrêt en deux temps :
  SIGTERM au processus principal seul (pas aux wrappers flatpak/bwrap ni aux
  enfants `--type=`), attente 1,5 s, puis reste/gamescope. Dans
  `stop_locked()`, une appli est arrêtée de la même façon **avant**
  gamescope : tuer Xwayland sous QtWebEngine/Jellyfin provoque un SIGTRAP
  (rapport de crash KDE) ; les enfants QtWebEngine tués en même temps aussi.
  Log `APP: processus arrêtés avant gamescope pour app:…`.
  **Image statique des applis** : Qt/Electron ne redessinent que sur
  événement ; gamescope n'émet alors plus de frame PipeWire, le nouvel
  arrivant reste sur « Démarrage de l'affichage » et l'Auto voit un « gel »
  (chute en Basse 400 kbit/s). Pour `kind == "app"`, `spawn_repaint_pump`
  (`src/input.rs`) envoie un `XClearArea` 1×1 avec Expose toutes les 300 ms
  aux fenêtres mappées ≥ 640×360 de l'affichage du jeu (invisible, force un
  repaint) ; arrêté par `stop_locked` avant de couper gamescope.
  **Handler IO X** : hors `guarded_xcall` (ex. `XCloseDisplay`), sortie du
  thread par `SYS_exit` — `pthread_exit` déclenchait un unwind à travers les
  frames Rust (« FATAL: exception not rethrown » + SIGABRT du serveur) quand
  la pompe perdait sa connexion X à la fermeture naturelle d'une appli.
  **Double manette VacuumTube** : dans gamescope, VacuumTube (Chromium) voit
  la manette physique du PC et la manette virtuelle Gshine (le navigateur
  local relaie la physique) et traite tous les gamepads — sauf s'il trouve un
  gamepad Steam Input `28de:11ff`, qu'il utilise seul. À son lancement
  (`launch` de `app:youtube`), `GamepadSet::set_steam_profile(true)` recrée
  les manettes virtuelles dans leur slot avec cette identité (log
  `PAD: identité des manettes virtuelles : Steam Input 28de:11ff`), puis
  repasse en Xbox 360 `045e:028e` pour les autres jeux/applis (identité
  obligatoire pour SDL/Wine et `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT`).

## Intégration Gablue (état 24/12/2026)

Gshine vit dans `src/gshine/` du dépôt Gablue et est construit/installé par
l'image :

- **Build jetable** : étape `gshine-build` du `Containerfile-gablue` +
  `files/scripts/build-gshine` (installe `cargo rust gcc cmake perl
  pipewire-devel pkgconf-pkg-config` dans l'étape — en-têtes SPA/PipeWire pour
  `remote/cursor_hook.c` —, `cargo build --release --locked --workspace`,
  compile le crochet `gcc -shared` en `/out/libgremote-cursor-hook.so`, copie
  `Cargo.toml`, `Cargo.lock`, `src/`, `core/`, `remote/`, `assets/` et `web/`
  — l'icône du tray est embarquée par `include_bytes!` et
  `web/assistance.html` par `include_str!("../../../web/assistance.html")` de
  `gremote-streamd`, donc un `web/` absent de `/build` casse le build). Trois
  binaires + le crochet partent en `/out/` : `/out/gshine`,
  `/out/gremote-streamd`, `/out/gremote-client`,
  `/out/libgremote-cursor-hook.so` puis
  `COPY --from=gshine-build` vers `/usr/bin/` et
  `/usr/lib64/gremote-cursor-hook.so`.
- **Assets installés** : `web/` → `/usr/share/gshine/web`, `tunnel.sh` →
  `/usr/share/gshine/tunnel.sh` (755). `find_web_dir()` essaie
  `GSHINE_WEB_DIR`, autour de l'exécutable, puis `CARGO_MANIFEST_DIR/web`
  (dépôt de build, s'il existe : un binaire local sert toujours `web/` du
  git), puis `/usr/share/gshine/web`, le répertoire courant et `web` ;
  `server.py` pose `GSHINE_WEB_DIR=<dépôt>/web` par défaut. `tunnel_script()`
  cherche d'abord à côté de l'exécutable, puis `./tunnel.sh` et le manifeste
  du dépôt, et seulement ensuite `/usr/share/gshine/tunnel.sh` (sans ça une
  modif locale de `tunnel.sh`, ex. `--protocol http2`, était ignorée au profit
  de la copie installée — même piège que `find_web_dir()`, corrigé 26/12).
  En développement dans le dépôt, les chemins locaux continuent de marcher
  sans installation.
- **Service utilisateur au démarrage sans session (27/12/2026)** :
  `files/system/all/usr/lib/systemd/user/gshine.service`
  (`ExecStart=/usr/bin/gshine --bind 0.0.0.0 --tls`, `Restart=on-failure`,
  `WantedBy=default.target`, `Wants=pipewire.service pipewire-pulse.service
  wireplumber.service`), livré **désactivé** (opt-in).
  `/usr/bin/gablue-gshine enable|disable|status` : `enable` ajoute le compte
  au groupe `input` via `/usr/libexec/gablue-gshine input` (helper root,
  NOPASSWD exact, ajoute `SUDO_USER` — sans session logind active l'ACL
  uaccess de `/dev/uinput` et `/dev/input/event*` disparaît ; effet au
  redémarrage), active `loginctl enable-linger`, arrête un Gshine lancé hors
  service (SIGTERM puis SIGKILL si nécessaire, sinon le port 8090 ferait
  échouer/relancer l'unité en boucle) puis `systemctl --user enable --now
  gshine.service` puis vérifie `is-active` ; `disable` fait `disable --now`
  sans toucher au linger ; `status` sort 0 si l'unité est activée, **en
  cours** et le linger actif (activé = lancé ; un service activé arrêté
  repasse désactivé et le prochain `enable` le relance). Exposé par
  `ujust gshine-enable` / `ujust gshine-disable` et par la case **Gshine**
  du dialogue « Services et pilotes » de Gablue Manager
  (`local.gshine_available`/`gshine_enabled`, étape `Gshine` de
  `system_apply_script`, grisée si helper absent). Preuves :
  `src/gablue-manager/tests/test_pure.py::test_gshine_script_et_etat`,
  `bash -n` des deux helpers, recettes listées par `just --list`.
- **Bureau** : `files/system/all/usr/share/applications/gshine.desktop`
  (`Exec=gshine --bind 0.0.0.0 --tls`, `Icon=gshine`, catégorie `Game`) et
  icônes hicolor `files/system/all/usr/share/icons/hicolor/{32..512,scalable}/apps/gshine.{png,svg}`
  (copiées depuis `assets/icons/hicolor` lors de la migration). L'icône du
  tray `gshine-ruby-64.rgba` reste embarquée dans `src/tray.rs`.
- **Runtime** : `files/scripts/rpm` installe explicitement `gstreamer1`,
  `gstreamer1-plugins-base`, `gstreamer1-plugins-good`,
  `gstreamer1-plugins-bad-free`, `gstreamer1-plugin-libav` (décodage client
  `avdec_h264`), `pipewire-gstreamer`, `pipewire-utils` (`pw-dump`),
  `pulseaudio-utils` (`pactl`/`pacat`), `wayland-utils` (`wayland-info`),
  `opus`, `openssl` et `python3-gobject` (helper GStreamer embarqué
  `core/src/gst_helper.py` exécuté par `/usr/bin/python3`). `gamescope`,
  `lgplaunch`, `gwine`, `wl-clipboard` et `python3-evdev` sont déjà dans
  l'image Gablue. `krdp`/`krdp-libs` et `freerdp`/`freerdp-libs` sont retirés
  de l'image (gremote n'utilise plus RDP).
- **Intégration Gablue** : Gshine lit la même configuration que Glauncher
  (`~/.config/glauncher/config.toml`) et réutilise ses icônes de packs ;
  cache propre `~/.cache/opencode/gshine` (certs TLS, auth, sessions,
  profils, réglages partagés) et identité de poste `$XDG_RUNTIME_DIR/gablue/`
  pour les conventions Gablue. Le contournement `gwine-sans-ds2xbox` reste
  dans Gshine.
- **`gablue-rec` (même dépôt, `src/gablue-rec/gpad-rec.c`)** capture le
  **scanout réel** KMS/DRM + VAAPI (file cap `cap_sys_admin+p`) ; il ne voit
  pas le gamescope headless (sortie PipeWire, pas CRTC). Gshine conserve donc
  la capture PipeWire du gamescope (aucun `CAP_SYS_ADMIN`, uinput et PipeWire
  en session) et encode en **H.264 VAAPI** via GStreamer (`vah264enc`) avec
  audio Opus (`libopus`) ; plus de WebRTC/aiortc.
- **Limites du proto** : transport unique WS+WebCodecs (LAN direct ou tunnel
  Cloudflare/reverse proxy TLS, pas de STUN/TURN), un seul jeu à la fois (un
  nouveau lancement remplace le précédent), encodage H.264 VAAPI sans repli
  logiciel VP8 ; `.lgp`/`.wgp` réels lancés par gwine/lgplaunch (testé sur
  cibles de test) ; clavier/souris mobile et clavier virtuel mobile couverts
  par les harnais UI (TK-53/TK-63).

## Tester

```bash
# porte complète (tests Python + tests unitaires Rust via test_rust_unit + node --check)
./check.sh

# tests unitaires Rust seuls (workspace : Gshine + cœur + gremote)
cargo test --quiet --workspace

# intégration Python serveur Rust (tests/test_*.py utilisent tests/rust_common.py)
python3 -m unittest discover -s tests -p 'test_*.py'

# preuve headless WS+WebCodecs (fake_game dans gamescope headless via le binaire Rust)
python3 tests/ws_transport_headless.py
```

Hooks de test exposés par `app.js` : `__gshineState()`, `__gshinePcInfo()`,
`__gshineStats()` (async), `__gshineSendPad({a,b,tr})`, etc. Les anciens hooks
`__lgpWebstream*` restent des alias pointant vers les mêmes fonctions.

Preuves récentes (22/12/2026) : `./check.sh` vert (145 tests Python dont
`test_rust_unit` qui lance 62 tests Rust), `tests/ws_transport_headless.py`
vert en réel sur le binaire Rust (H.264 `avc1.42C00D` 320x180, audio Opus,
2e spectateur WS, clé, arrêt/relance, 0 pageerror), `tests/audio_route_headless.py`
vert (pw-play natif redirigé vers le sink nul du run), tray vérifié via D-Bus
(menu Cloudflare/local/Tailscale), FF uinput réel validé dans `test_rumble.py`.

## Pièges rencontrés

- `pipewiresrc` + `videorate` = 1 image puis blocage (voir ci-dessus).
- Ne jamais lancer un second `gamescope --backend headless` pendant qu'un run
  tourne (même pour un essai de diagnostic) : le flux PipeWire du run en cours
  casse (`pipewiresrc: stream error: target not found`) et la vidéo gèle pour
  tous les spectateurs. Attendre que le jeu soit arrêté (ou utiliser le run de
  test sans jeu concurrent).
- Chromium **flatpak** headless sur ce poste ne voit pas correctement
  l'interface réseau ; utiliser le Chromium de Playwright (installé dans
  `~/.cache/opencode/ms-playwright`) pour les tests navigateur (WebCodecs).
- Ancien Chromium flatpak laissé ouvert qui se reconnecte et vole la session
  unique : tuer les processus par PID (jamais `pkill -f` depuis un shell dont
  la ligne contient le motif).
- Message WS : accepter `type` ou `t` (`typ = msg.get("type") or msg.get("t")`).
- Force feedback uinput : les requêtes `EV_UINPUT`/`UI_FF_UPLOAD` arrivent sur
  le fd `/dev/uinput` (pas sur `/dev/input/eventX`) ; constantes ioctl
  `UI_END_FF_UPLOAD = 0x406855c9`, `UI_END_FF_ERASE = 0x400c55cb` (une erreur
  ici bloque l'upload FF). Tester avec un client `evdev` séparé
  (`tests/test_rumble.py`).
- `cloudflared` écrit l'URL du quick tunnel sur **stderr** (pas stdout) :
  `AutoTunnel` fusionne stdout+stderr ; un binaire simulé qui écrit sur stdout
  marche aussi.
- Le binaire Rust (debug/release) est dans `~/.cache/opencode/cargo-target`
  (`~/.cargo/config.toml`) : ne pas chercher `target/` dans le dépôt ; le
  lanceur `server.py` préfère `release` puis `debug`, `GSHINE_BIN` force.
- `gpad-trigger` (Gablue) lit sans grab `BTN_MODE` sur toute manette nommée
  Xbox/controller : ne jamais réémettre `BTN_MODE` depuis la manette virtuelle
  Gshine, sinon l'overlay de l'hôte s'ouvre.
- Haptique navigateur : Chromium valide `startDelay + duration <= 5000 ms`
  (au-delà `playEffect` renvoie `invalid-parameter`) ; toujours découper les
  effets longs/continus (serveur envoie 60000 ms pour un FF continu). Vérifier
  `vibrationActuator`/`effects` et ne pas avaler silencieusement les rejets :
  `__gshineRumbleState().diag` doit rester exploitable.
