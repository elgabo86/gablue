# Gshine (proto)

Joue un jeu local (`.lgp`/`.wgp` ou commande libre) dans un **gamescope
headless** et streame-le dans un navigateur, manette du navigateur comprise via
une manette virtuelle Xbox 360 (`uinput`), ainsi que le clavier et la souris
(injectés via XTest dans l'affichage du jeu).

## Démarrage rapide

Serveur en **Rust** (`src/*.rs`, `Cargo.toml`) : transport unique WebSocket
binaire + WebCodecs côté navigateur, capture PipeWire/PulseAudio, encodage
H.264 VAAPI (`gst-launch-1.0`/`vah264enc`), audio Opus (`libopus.so.0`),
manettes virtuelles `uinput`, clavier/souris XTest, tunnel Cloudflare et icône
de notification (`ksni`).

Dépendances déjà installées sur Gablue : Rust/cargo, GStreamer
(`pipewiresrc`, `pulsesrc`, `vah264enc`), PipeWire/PulseAudio, `gamescope`,
`lgplaunch`, `gwine`, `libopus`. Le venv local `.venv` ne sert qu'aux tests
headless (Playwright, `websockets`, `evdev`, PIL/Xlib).

```bash
cd gablue/src/gshine

# Installation Gablue : entrée .desktop « Gshine » ou /usr/bin/gshine --bind 0.0.0.0 --tls
# Démarrage permanent même sans session ouverte : ujust gshine-enable
# (ou case Gshine dans Gablue Manager ▸ Services et pilotes) ; ujust gshine-disable

# Développement : serveur sans jeu (liste des jeux et lancement depuis le navigateur)
python3 server.py --size 1920x1080 --fps 60
# (server.py est un lanceur mince qui exécute le binaire Rust ; équivalent direct :)
~/.cache/opencode/cargo-target/release/gshine --size 1920x1080 --fps 60

# Ou lancer un paquet au démarrage (gamescope headless, aucune fenêtre sur l'hôte)
python3 server.py --game "/home/gab/Games/Win/Mon Jeu.wgp" --size 1920x1080 --fps 60

# Ou une commande libre / la cible de test
python3 server.py --cmd '/usr/bin/python3 tests/fake_game.py' --size 960x540 --fps 60
```

Ouvrir `http://127.0.0.1:8090/`, cliquer un jeu dans la liste (ligne surlignée)
pour la sélectionner puis utiliser le bouton d'action de la ligne (▶ Lancer ;
pendant qu'un jeu tourne : ⟳ Remplacer pour un autre jeu — arrête proprement
l'ancien et lance le nouveau sans couper la session — ou ■ Arrêter sur le jeu
en cours). Un bouton principal masqué dans l'en-tête garde le même état pour
les hooks/tests. Si un jeu tourne déjà, la page s'y connecte
automatiquement à l'arrivée. Le jeu en cours et le temps écoulé depuis son lancement sont
affichés (`En cours : … · 00:12`). Les panneaux **Jeux** (☰) et **Chat** se
masquent/affichent depuis l'en-tête (état mémorisé dans le navigateur), la
vidéo occupant alors tout l'espace libéré. Les sélecteurs règlent les **FPS
max du jeu** (24/25/30/40/48/50/60/72/75/90/100/120/144, défaut 60 — gamescope, communs à tous les spectateurs ; les valeurs > 60 ne sont utiles que si le jeu et l'écran suivent),
la **résolution max du jeu** (480p/720p/1080p/1440p/2160p,
défaut 1080p — appliquée au jeu et à la capture gamescope, commune à tous les
spectateurs ; `--max-size` côté serveur reste un plafond optionnel), la
**résolution flux** (Auto/480p/720p/1080p/1440p/2160p, **propre à chaque
spectateur**, appliquée à chaud sans changer la résolution du jeu : un PC peut
regarder en 1080p pendant qu'un mobile regarde en 720p ; préférence locale
`gshine.streamSize`, le mobile propose par défaut 720p sans toucher aux
réglages partagés), les **FPS flux** (Auto/24/25/30/40/48/50/60/72/75/90/100/120/144, **propres à chaque
spectateur**, appliqués à chaud par décimation d'images sans changer le FPS du
jeu ; préférence locale `gshine.streamFps`) et la **qualité**
(Basse/Moyenne/Haute/**Auto**, défaut Auto) : qualité, résolution flux et FPS
flux s'appliquent à chaud pendant un jeu (sans couper le flux) ; changer FPS
max du jeu, résolution max du jeu ou MangoHud pendant un
jeu ne relance plus automatiquement : le réglage est affiché « en attente »
dans l'en-tête avec un bouton **Relancer** qui applique le tout (overlay de
chargement, sélection conservée, tous les spectateurs prévenus). En Auto, le
débit s'adapte au réseau (pertes/RTT/jitter, gel, pertes signalées par le
serveur) et à la charge du décodeur WS+WebCodecs
(`decodeQueueSize`/`framesDropped`, baisse plus rapide et plafond mémorisé
sous le cran saturé) ; un pic sévère (RTT/gel ≥ 800 ms, saturation) déclenche
une baisse ×0,5 en 0,4 s suivie de 6 s de prudence avant remontée, et le cran
effectif s'affiche (« Auto : Moyenne · 2,5 Mbit/s ») ; Auto plafonne à
16 Mbit/s (même niveau que le cran fixe « Très haute », résolution 1,0). La
pression de file serveur reste une télémétrie et ne fait plus baisser le débit
(seules les vraies pertes serveur/décodeur/RTT/gel le font). Le serveur borne la
file vidéo de chaque spectateur (6 images en attente : les deltas en retard
sont abandonnés et une image clé remplace la file) et la **vidéo en vol** par
une fenêtre acquittée par la page (`ws_ack` + RTT, ~RTT+50 ms du débit cible,
[16 Ko, 192 Ko]) ; l'audio part sur une **WebSocket dédiée** (canal `audio=1`,
hors des spectateurs comptés) pour ne jamais attendre derrière la vidéo : une
saturation réseau ne coupe plus le son. La conversion Annex B → AVCC se fait
côté serveur et le client ne garde que la dernière image décodée. **Arrêter** tue proprement le jeu et le flux sans arrêter le
serveur. `.lgp` est lancé par `lgplaunch`, `.wgp` par `gwine` **sans**
`--xbox` (Gshine fournit déjà ses manettes virtuelles ; ds2xbox doublerait une
manette Sony de l'hôte — voir `AGENTS.md` pour la limite `.xbox` /
`xbox_default=on`). Sur le même réseau (LAN), ajouter
`--bind 0.0.0.0 --tls` et ouvrir `https://<ip-de-la-machine>:8090/` en
acceptant le certificat auto-signé (la Gamepad API exige HTTPS ou localhost).
Le transport est **unique** : WebSocket binaire + WebCodecs (vidéo H.264
VAAPI et audio Opus, décodés par le navigateur ; la page utilise une seconde
WebSocket dédiée à l'audio pour qu'une saturation vidéo ne bloque jamais le
son ; WebRTC a été retiré du serveur et du client). Il fonctionne en LAN et à
travers le tunnel Cloudflare HTTPS/WSS sans TURN ni ouverture de port.

### Accès extérieur avec le tunnel HTTPS/WSS (sans TURN)

Au démarrage, le serveur **ne crée aucun tunnel par défaut** : le lien public
est créé sur demande explicite depuis le tray, depuis la page web ouverte en
local/LAN/Tailscale (section « Options » : bouton **Créer un tunnel** /
**Recréer le tunnel**, statut et lien courant) ou un script local
(`POST /api/tunnel/provider?provider=…&confirm=1` ou
`POST /api/tunnel/restart?confirm=1`, refusés en 403 depuis le tunnel public
ou Internet). La case **Tunnel Cloudflare au démarrage (reconnexion auto)** de
la page (option persistée dans `<cache>/tunnel-autostart`, API
`POST /api/tunnel/autostart?enabled=1|0&confirm=1` réservée aux clients
locaux/LAN/Tailscale) demande un tunnel Cloudflare dès le démarrage du
serveur, le lance immédiatement à l'activation et l'arrête à la
désactivation. Une fois Cloudflare
demandé, le serveur génère un lien quick tunnel `trycloudflare.com`, le logge
et le copie dans le presse-papiers (`wl-copy` sous Wayland, sinon
`xclip`/`xsel`). Avec un mot de passe actif, le lien contient `#token=…` pour
authentifier automatiquement le navigateur sans ressaisie.

Une **icône de notification (tray)** est visible tant que le serveur tourne ;
son menu (clic droit) propose :
- **Copier le lien <relais>** (Cloudflare, Pinggy ou tunnl.gg : toujours le
  lien courant, mis à jour si le tunnel redémarre, avec `#token=` si l'auth
  est active ; désactivé quand aucun lien n'est disponible) ;
- **Demander un tunnel Cloudflare / Pinggy / tunnl.gg** à l'état inactif
  (Cloudflare en première entrée ; demande directe du relais choisi),
  **Relancer la demande Cloudflare** pendant une demande en cours (annule
  l'ancienne), **Redemander un tunnel Cloudflare** ou
  **Relancer un nouveau tunnel** : lance ou relance le relais courant avec
  une nouvelle URL, loggée et copiée dans le presse-papiers ;
- **Basculer vers Pinggy / tunnl.gg** ou **Revenir à Cloudflare** quand
  Cloudflare est en cours de demande, indisponible ou qu'un relais est actif
  (pendant une demande Cloudflare, basculer vers Pinggy/tunnl.gg annule la
  demande en cours et tue l'ancien `cloudflared`) ;
- **Copier l'adresse locale** (`http(s)://<ip-locale>:<port>/`) ;
- **Copier l'adresse Tailscale** (`http(s)://<ip-tailscale>:<port>/`) quand
  Tailscale est disponible ;
- **Quitter Gshine** (arrête proprement le serveur, le jeu en cours et le
  tunnel).

Une notification desktop brève (~4 s) indique chaque changement d'état du
tunnel (demande en cours, actif/lien copié, échec ou limite 429, relais de
secours actif/indisponible) ; `GSHINE_NO_NOTIFY=1` la coupe.
Un **clic gauche** sur l'icône ouvre le navigateur sur le lien Cloudflare
courant (avec `#token=` si l'auth est active), ou sur l'adresse locale si aucun
lien n'est disponible. Les adresses locales/Tailscale sont rafraîchies toutes
les 5 s.
Le lien Cloudflare est vérifié périodiquement (toutes les 60 s par défaut,
surchargeable via `GSHINE_TUNNEL_CHECK_SECS`) : s'il ne répond plus deux fois
de suite, le tunnel est recréé automatiquement avec une nouvelle URL, loggée
et copiée dans le presse-papiers. En cas d'échec de création (429 Cloudflare,
DNS non publié, erreur cloudflared), le serveur **ne relance rien
automatiquement par défaut** : l'état passe en échec et l'utilisateur redemande
depuis le tray ou la page locale/Tailscale (bouton **Redemander un tunnel**).
Avec l'option **Tunnel Cloudflare au démarrage (reconnexion auto)** active,
les échecs de création sont retentés avec un délai croissant (base
`GSHINE_TUNNEL_RETRY_SECS`, 5 s par défaut ; 429 plafonné à 900 s) jusqu'au
retour du tunnel. Pendant
une demande Cloudflare en cours, **Relancer la demande Cloudflare** est
disponible dans le tray (annule l'ancienne requête et tue l'ancien
`cloudflared` ; côté page le bouton reste désactivé le temps de la demande).
Ne pas relancer de tests réels de quick tunnel en
boucle.

**Relais de secours (Pinggy / tunnl.gg)** : le menu tray propose **Pinggy**
(SSH `free.pinggy.io`, gratuit ~60 min) ou **tunnl.gg** (SSH
`proxy.tunnl.gg output=json`, gratuit 5 Go/jour, 24 h max, page
d'avertissement navigateur 1×/jour), y compris pour annuler une demande
Cloudflare en cours. Aucun relais n'est activé automatiquement ; la page
web locale/Tailscale ne propose que créer/recréer le tunnel courant (pas de
bascule de relais, réservée au tray). L'API exige
`POST /api/tunnel/provider?provider=pinggy|tunnl|cloudflare&confirm=1` ou
`POST /api/tunnel/restart?confirm=1` (sans `confirm=1` : 400 ; depuis le
tunnel public ou Internet : 403). Le lien public change
à chaque bascule ; l'ancien
processus est arrêté proprement, le nouveau lien est copié dans le
presse-papiers et recréé automatiquement s'il meurt ou si sa vérification
échoue. Le relais actif est exposé dans `/api/status.tunnel` (`provider`,
`state`, `url`, `fallback_suggested`, …). `ssh` est cherché dans le PATH (ou
`GSHINE_SSH_BIN`) et les clés d'hôte sont acceptées à la première connexion
dans `<cache>/ssh_known_hosts`. `--no-tunnel` désactive toute demande de
tunnel.

```bash
# Gshine écoute locale, mot de passe conseillé (le tunnel rend le serveur public)
python3 server.py --bind 127.0.0.1 --port 8090 --password secret
# logs attendus :
#   TUNNEL: lien Cloudflare : https://…trycloudflare.com/#token=…
#   TUNNEL: lien copié dans le presse-papiers (wl-copy)
```

Le tunnel demandé démarre en tâche de fond, ne bloque pas le démarrage local
et est arrêté proprement avec le serveur (SIGINT/SIGTERM). `--no-tunnel` (ou
`GSHINE_NO_TUNNEL=1`) désactive toute demande ; `--tunnel-bin` /
`CLOUDFLARED_BIN` surchargent le binaire `cloudflared` (cherché aussi dans
`~/.cache/opencode/cloudflared-linux-amd64`, `~/.local/bin` puis PATH) ;
`GSHINE_NO_CLIPBOARD=1` coupe la copie. S'il est absent, le serveur continue
et le LAN/Tailscale local restent inchangés.

`tunnel.sh` reste utilisable à la main (et pour les tunnels nommés) :

```bash
./tunnel.sh --port 8090            # quick tunnel
./tunnel.sh --named gshine         # tunnel nommé (jeton CLOUDFLARE_TUNNEL_TOKEN ou ~/.cloudflared)
./tunnel.sh --port 8090 --https    # origine locale --tls (certificat auto-signé accepté)
```

Ouvrir l'URL `https://…trycloudflare.com` sur le client distant : le tunnel
fournit HTTPS/WSS (contexte sécurisé requis par la Gamepad API), la page et
les médias WS+WebCodecs passent dans le WebSocket ; aucun port à ouvrir sur la
box et aucun TURN. Limites du gratuit : pas de SLA ni de débit garanti,
conditions Cloudflare sur la vidéo continue à valider en usage réel ;
alternative contrôlée : petit VPS avec reverse proxy HTTPS (Caddy/nginx) +
frp/rathole ou tunnel nommé. Preuves headless :
`python3 tests/tunnel_auto_headless.py` (aucune demande au démarrage,
demande Cloudflare explicite, presse-papiers simulé, HTTPS public vérifié,
nettoyage) et
`python3 tests/tunnel_headless.py` (accès client complet via tunnel).
Accès libre par défaut ; pour protéger l'accès : `--password secret`,
`--password-file <fichier>` ou la variable `GSHINE_PASSWORD` (le mot de passe
n'est jamais journalisé).

## Limites du proto

- Transport unique **WS binaire + WebCodecs** (plus de WebRTC/STUN/TURN) :
  LAN direct ou accès extérieur via tunnel Cloudflare HTTPS/WSS / reverse
  proxy TLS ; le navigateur doit supporter WebCodecs en contexte sécurisé (HTTPS ou localhost : Chromium, Firefox/Zen).
- Encodage **H.264 matériel VAAPI** (`vah264enc` via GStreamer, jusqu'à
  10 Mbit/s en qualité Haute/Auto, `target-usage=1` pour privilégier la
  qualité à débit égal, 30/60 fps, image clé toutes les 5 s, CBR sans
  B-frames) ; pas de repli logiciel VP8 dans le port Rust. Charge de décodage
  bornée côté serveur (6 images en file par spectateur, image clé prioritaire)
  et côté client (file WebCodecs, resynchronisation sur image clé).
- L'audio du jeu est routé vers le sink nul du run : rien ne sort sur les
  haut-parleurs de l'hôte, tout passe par le navigateur (le son s'arrête donc
  avec le stream).
- Plusieurs spectateurs simultanés et petit chat en mémoire (bouton **Chat**,
  badge des messages non lus même panneau fermé, pseudo unique modifiable
  dans le panneau Chat (champ Pseudo),
  historique des ~50 derniers messages pour les nouveaux arrivants, pas de
  stockage disque).
- Plusieurs manettes : liste dans le panneau « Manettes » avec noms nettoyés
  (sans IDs techniques `054c-09cc-`, `STANDARD GAMEPAD`, ni `(Gshine)`),
  « Joueur N », pseudo éditable et mémorisé (champ **Pseudo** ; par défaut un
  pseudo propre au navigateur client, ex. `Joueur 290d33`, affiché « Pseudo :
  … » sur chaque manette et repris dans le chat), et réordonnancement global
  par glisser-déposer (poignée ⋮⋮, ligne cible au-dessus/en dessous) ou
  boutons ↑/↓ / flèches clavier en secours : toutes les lignes de manettes
  (locales, distantes et manette tactile) sont déplaçables et l'ordre est
  persisté → manettes virtuelles `uinput` par slot. Les manettes sont
  présentées en cartes colorées par joueur (poignée ⋮⋮, glisser sur une autre
  carte pour prendre son numéro), réordonnables même sans jeu lancé. Le chat
  reste visible par défaut en bas de la barre gauche (environ 40% de la
  hauteur disponible sous le menu). Plusieurs PC connectés
  reçoivent chacun leurs slots distincts (roster partagé, poste identifié de façon stable, indicateur
  au slot global, aucun repli sur le slot local d'un autre poste). Chaque
  manette assignée peut être retirée (« Retirer » : slot et manette virtuelle
  libérés, manette remise à zéro) puis réattribuée (« Réattribuer » sur la
  ligne « Retirée » : le plus petit slot libre, Joueur 1 en priorité) ; même
  chose pour la manette tactile. Un jeu `.wgp` ne voit que les manettes
  virtuelles Gshine (gwine lancé sans `--xbox`, pas de ds2xbox en double). Le bouton
  Home/Guide est neutralisé (pas de `BTN_MODE` émis) pour ne pas ouvrir
  l'overlay gpad de Gablue sur l'hôte. Vibration (force feedback du jeu →
  manette du navigateur) avec case **Vibration** activée par défaut : effets
  longs/continus joués par tranches < 5 s (limite Chromium), diagnostic exposé
  par `__gshineRumbleState()` (actuator absent, slot non mappé, erreur
  `playEffect`) et journal serveur `PAD: FF …`.
- Indicateur de manette dans l'en-tête (manette physique nommée/slot, état
  tactile), masquable via **Indicateur**. **Manette tactile** en surimpression
  de la vidéo (sticks, A/B/X/Y, LB/RB, LT/RT, Select/Start, croix) utilisable
  au doigt ou à la souris, multi-touch, masquable via **Manette tactile** ;
  sur PC elle est masquée par défaut (bouton 🎮 pour l'afficher), sur mobile
  elle s'affiche automatiquement tant qu'aucune manette physique n'est
  branchée ;
  affichée par défaut sans manette physique, masquée automatiquement dès
  qu'une manette physique est détectée (sauf activation manuelle). États
  mémorisés dans le navigateur.
- Clavier/souris : case **Clavier/souris** (activée par défaut) ; cliquer dans
  la vidéo pour capturer clavier et souris avec un pointeur libre (le curseur
  reste visible et utilisable hors vidéo, pas de pointer lock ; plein écran via
  bouton ; touches/boutons relâchés à la perte de focus ou à l'arrêt). Les
  codes physiques du clavier sont préservés (AZERTY) ; les champs texte du chat
  ne capturent pas les touches.
- Réglages répartis en deux blocs visuels : Qualité à part (appliquée
  immédiatement) et FPS/Résolution/MangoHud dans un bloc distinct (appliqués
  après relance pendant un jeu, avec bandeau des valeurs en attente et bouton
  **Relancer**).
- Option **Afficher les stats du flux** (dans Flux, décochée par défaut) :
  petit overlay temps réel dans la vidéo (qualité, résolution/codec, images/s,
  débit, latence, file décodeur, images ignorées), préférence mémorisée dans
  le navigateur, sans effet sur le jeu ni les autres spectateurs.
- Option **Afficher les stats** (décochée par défaut, techniquement MangoHud) :
  affiche l'overlay de performance (FPS, CPU/GPU) dans le flux vidéo
  (couche MangoHud du jeu via `MANGOHUD=1`, sans `--mangoapp` pour éviter
  un double overlay avec gwine/Wine) ;
  sans l'option, `MANGOHUD=0` est imposé pour qu'aucun réglage global n'affiche
  MangoHud dans le flux. Équivalent CLI : `--mangohud`.
- Chat : les emojis s'affichent dans les messages ; sur PC un bouton 🙂 en bas
  du chat ouvre une palette d'emojis à insérer (masqué sur mobile).
- Son activé par défaut ; le bouton 🔊/🔇 de l'en-tête coupe ou réactive le
  son (choix mémorisé dans le navigateur). Si le navigateur bloque l'audio
  tant qu'aucune interaction n'a eu lieu (page ouverte sur un jeu déjà
  lancé), une invite « 🔊 Cliquez pour activer le son » s'affiche et le
  premier clic n'importe où (ou sur 🔊, sans couper) débloque le son.
- Le badge technique de transport (WS+WebCodecs) n'est pas affiché au joueur ;
  le mode reste interrogeable par les hooks techniques.
- Bureau (PC) : pas de barre d'en-tête horizontale ; le menu (actions,
  sous-menus repliables ☰ Liste des jeux, ⚙ Réglages & options, 🎮 Manettes et 💬 Chat)
  est regroupé à gauche, la liste des jeux dessous, la vidéo occupe tout
  l'espace restant. Les manettes ne sont plus dans la liste des jeux mais dans
  le menu (tiroir ⚙ sur mobile). Chaque jeu affiche l'icône de son paquet `.lgp`/`.wgp` (`.icon.png` extraite
comme Glauncher, repli sur les icônes déjà extraites par Gablue) ou une
manette 🎮 à défaut. La liste des jeux se referme par son bouton
  ☰ ou la croix ✕ du panneau ; le menu gauche reste visible quand elle est
  refermée. Les trois boutons de sous-menus restent groupés en haut du menu et
  ouvrir l'un referme les autres (façon accordéon). Couleurs sobres : pastille par joueur (bleu/turquoise/violet/
  ambre) sur les manettes et la manette tactile, sélecteur de qualité teinté
  par cran, indicateur Auto à barres avec teinte d'état réseau (ambre si
  congestion, violet si décodeur).
  L'état replié/déplié des sous-menus est mémorisé dans le navigateur. Un
  bouton 🔔/🔕 coupe ou réactive les notifications toast (persisté). À la
  première connexion, un dialogue compact demande le pseudo du joueur (mémorisé
  côté serveur par appareil pour ne pas le redemander sur un nouveau lien
  Cloudflare/local/Tailscale)
  (modifiable ensuite dans la fenêtre de chat, champ Pseudo).
- Plein écran PC : le bouton **Plein écran** masque toute l'interface Gshine
  (en-tête, panneaux Jeux/Chat, manette tactile, toasts) et affiche le flux
  jeu seul sur tout l'écran ; amener la souris sur le bord gauche fait
  réapparaître le menu (actions + liste des jeux) par-dessus la vidéo, il
  disparaît quand la souris s'en éloigne (le chat ouvert suit le même mouvement :
  il apparaît à droite avec le menu et repart avec lui) ; **Échap** (ou le bouton) restaure
  l'interface et l'état des panneaux. Sur mobile, le plein écran conserve la manette tactile,
  l'en-tête et les outils flottants.
- Outils mobiles : quatre boutons flottants sur la vidéo — celui du jeu
  (label = nom du jeu en cours, ouvre la liste en surimpression, refermée par
  sa croix ✕), ⌨ pour afficher/masquer le clavier tactile AZERTY (envoie les
  codes clavier physiques au jeu, multi-touches), ⟳ pour basculer
  portrait/paysage pendant le jeu (verrouillage d'orientation plein écran) et
  🎮 pour masquer/afficher la manette tactile (le bouton reste accessible
  manette cachée). Manette tactile restylée : sticks et boutons en verre
  sombre arrondis, palette sobre unie (pas de multicolore).
- Retour visuel vidéo : overlay de chargement animé (« Lancement de … »,
  « En attente de l'image… ») qui disparaît dès la première image rendue ;
  après **Arrêter** l'image est immédiatement effacée (« Arrêté »), et si le
  jeu se termine seul (fin, crash) l'interface affiche « Jeu terminé », vide la
  vidéo et réactive **Lancer** sans perdre la sélection.
- Notifications toast dans le coin supérieur droit (3 max, glissement + fondu,
  effacement automatique ou au clic, `prefers-reduced-motion` respecté) pour
  jeu lancé/arrêté/terminé, erreur ou refus de lancement, perte/reconnexion,
  permutation des manettes, vibration désactivée et connexion/déconnexion de
  manette (temporaire) ; les messages de chat des
  autres joueurs s'affichent aussi en toast (pseudo + message) quand le panneau
  chat est caché ; texte échappé (`textContent`), `aria-live="polite"` et
  `role="status"`.
- `lgplaunch`/`gwine` réels pas encore testés ici ; les cibles
  `tests/fake_game.py` / `tests/input_game.py` valident la chaîne
  vidéo/audio/manette/clavier-souris/nettoyage.

Banc de latence headless (Playwright requis) :
`python3 tests/bench_latency.py [--size 1280x720 --fps 60 --quality high --no-audio]`
(`--transport ws`, `--tunnel`, `--late-joiner`, `--relaunch`) ; banc
comparatif WS local / WS tunnel :
`python3 tests/bench_compare.py` (sortie JSON + captures). Preuve clavier/souris headless :
`python3 tests/input_headless.py` ; preuve lancement/arrêt/relance,
sélection unique et temps écoulé : `python3 tests/launch_headless.py` ;
preuve interface/panneaux repliables + plein écran PC + captures :
`python3 tests/ui_headless.py` ;
preuve overlay/chargement/arrêt/fin naturelle : `python3 tests/loading_headless.py` ;
preuve indicateur/manette tactile : `python3 tests/touchpad_headless.py` ;
test réel Android 4G (Chrome Android + adb/CDP + tunnel, prérequis téléphone) :
`python3 tests/android_4g.py --size 960x540 --fps 30 --quality medium` ;
preuve interface mobile portrait/paysage + captures :
`python3 tests/mobile_ui_headless.py` ;
preuve emojis du chat (sans jeu) : `python3 tests/chat_emoji_headless.py` ; preuve bouton son (sans jeu) : `python3 tests/audio_toggle_headless.py` ; preuve groupes de réglages (sans jeu) :
`python3 tests/settings_groups_headless.py` ; preuve MangoHud
absent/visible : `python3 tests/mangohud_headless.py` ;
preuve vibration (deux manettes simulées, bon actuator, durée bornée,
renouvellement, diagnostic) : `python3 tests/rumble_headless.py` ;
preuve congestion réseau / continuité audio en Auto (proxy TCP 200 Ko/s,
navigateur) : `python3 tests/ws_congestion_headless.py` ;
preuve qualité Auto (adaptation, WS, logs serveur) :
`python3 tests/adaptive_headless.py` ; preuve file de décodage bornée
et qualité adaptée sur décodeur lent simulé (WS+WebCodecs) :
`python3 tests/ws_slow_decoder_headless.py --expect-overload` (et
`--expect-guard-only` / défaut) ; preuve profil mobile (plafond de flux 720p
par spectateur, jeu et desktop inchangés) :
`python3 tests/mobile_preset_headless.py` ;
preuve tunnel Cloudflare automatique (lien loggé+copié, HTTPS public,
nettoyage) : `python3 tests/tunnel_auto_headless.py` ; preuve
planification audio WS bornée (sans gamescope, AudioContext simulé) :
`python3 tests/ws_audio_headless.py` ; preuve toasts de chat (sans
jeu) : `python3 tests/chat_toast_headless.py` ; preuve notifications
toast : `python3 tests/notifications_headless.py` ; preuve manettes
(noms/pseudos, glisser-déposer, deux postes) :
`python3 tests/pads_headless.py` ; retrait/réattribution d'une manette
(UI + roster/uinput) : `python3 tests/pad_remove_headless.py` ; preuve remplacement direct d'un
jeu : `python3 tests/replace_headless.py` ; preuve bascule sans image
figée en WS+WebCodecs (canvas noir + overlay + reprise, échec chemin invalide) :
`python3 tests/replace_ws_headless.py` ; preuve résolution unique :
`python3 tests/max_size_headless.py` ; preuve réglages en temps réel :
`python3 tests/live_settings_headless.py`.

Détail technique, pièges et notes d'intégration Gablue : `AGENTS.md`.
