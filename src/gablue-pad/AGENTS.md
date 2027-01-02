# gablue-pad — overlay manette façon Steam Deck

**But** : remplacer `gamepadshortcuts` et ses scripts par un overlay unique,
piloté à la manette, qui coupe réellement les manettes pendant le menu. Le
service tourne en permanence (lecture evdev, sans grabbe), l'overlay est
**lancé une fois puis résident** (`--resident --ipc`, ouverture par socket) et
le gate BPF n'attache son hook que pendant le menu.

Home est perçu **instantanément** parce que la surface reste mappée,
transparente et hors écran entre deux ouvertures : plus d'`exec`, plus
d'animation KWin à attendre. Mesuré : premier tampon 6 ms, panneau en place
~206 ms (contre ~470 ms par ouverture avec exec). Détail →
`gpad/AGENTS.md` (mode résident) et `trigger/AGENTS.md` (IPC).

**Deux binaires visibles** : `gpad` (l'overlay, Rust + layer-shell) et
`gpad-trigger` (le déclencheur, C). Tout le reste vit dans
`/usr/libexec/gablue-pad/` ou `/usr/bin/gpad-*`.

## Composants

| Chemin | Rôle | Installé en |
|---|---|---|
| `gpad/` | overlay (Rust, wayland-client brut + layer-shell + shm) : panneau latéral droit, menu système, réglages intégrés, **clavier virtuel** (Home+carré), deux habillages RETRO / MODERNE | `/usr/bin/gpad` |
| `gpad/assets/` | embarqués dans le binaire : `NotoSans-Regular.ttf`, `glyphes/{ps,xbox}/` | — (dans le binaire) |
| `trigger/` | déclencheur : Home → overlay, combos, menu système, rescan des manettes, scan Bluetooth auto du mode jeu, inhibition d'écran | `/usr/bin/gpad-trigger` |
| `gate/` | démon root + programme BPF LSM qui coupe les lectures `hidraw`/`js` pendant le menu, et `padnodes.sh` (inventaire js/hidraw par périphérique physique) | `/usr/libexec/gablue-pad/gpad-gate` (+ `.bpf.o`, `gate/padnodes.sh`) |
| `mouse/` | mode souris/clavier (Home+R3) : **grabbe** le node evdev de la manette et **coupe** ses nodes js/hidraw par le gate, pour que le jeu ne la reçoive plus pendant qu'on pointe | `/usr/bin/gpad-mouse` |
| `login/` | écran de connexion : pointeur manette (`gpad-login`) et pont du greeter (`login-bridge.sh` : thème sombre, clavier visuel ouvert **au premier mouvement** d'une manette, jamais à son simple branchement) | `/usr/bin/gpad-login`, `/usr/libexec/gablue-pad/login-bridge.sh` |
| `usb/` | `gablue-pad-usb` : re-probe le HID USB d'une manette Sony resté sans driver (refus « Duplicate device »), dès que plus aucun HID Bluetooth ne tient le MAC ; `on|off|status` pour l'interrupteur système « Appairer les manettes au branchement USB » | `/usr/libexec/gablue-pad/gablue-pad-usb` |
| `inhibit/` | inhibition de l'écran tant qu'une manette est connectée ; en session console, tenue en permanence (`GPAD_INHIBIT_TOUJOURS=1`, lancée par `gablue-gaming-session`) | `/usr/bin/gpad-inhibit` |
| `rumble/` | impulsion FF_RUMBLE (confirmation de sauvegarde de replay) | `/usr/bin/gpad-rumble` |
| `shot/` | capture d'écran par appel direct à KWin (`ScreenShot2`, sans pointeur, ~40 ms) | `/usr/bin/gpad-shot` |
| `clavier/` | `gpad-clavier` : ouvre le clavier virtuel du **résident** à la demande (le prompt d'identification du launcher n'a pas de clavier en session console) | `/usr/bin/gpad-clavier` |
| `kwin/` | scripts KWin poussés à chaud (`wininfo.js`, `lister.js`, `fullscreen.js` ; le cyclage L2/R2 est **généré**) | `/usr/libexec/gablue-pad/kwin` |
| `scripts/` | lancements du menu Applications (`toggle-glauncher`, `toggle-es`, `toggle-steam`, `toggle-yt`, `toggle-tv`, `toggle-jellyfin`) + `fermer-applis`, `openes` | `/usr/libexec/gablue-pad/scripts` |
| `sounds/` | `beep.wav` (départ enregistrement/replay, **sauté** avec `GPAD_SANS_BIP=1` : `grec`, `.desktop`, replay automatique), `shot.wav` (capture), `clic.wav`/`noclic.wav` (mode souris) | idem |
| `recorder.sh`, `replay.sh`, `screenshot.sh`, `vrr.sh`, `mangohud.sh`, `booster.sh` | outils appelés par l'overlay et le déclencheur (`recorder.sh`/`replay.sh` sont de purs **clients de la socket** de `gpad-rec` : plus aucun `pgrep`/`killall`/fichier d'état, l'état vient de `status`) (`screenshot.sh` : son d'abord puis `gpad-shot`, repli spectacle — voir « Capture d'écran » ; `booster.sh` : « optimiser au premier plan », ligne `PRIORITE ACTIVE` des réglages ; `mangohud.sh` : **unique** réglage MangoHud du poste, partagé avec le dialogue « MangoHud… » de Gablue Manager) | idem |
| `evgrab/` | bancs : `vpad` (manette virtuelle + signaux), `rdr`, `hidrev` | **non installé** |

`killthemall` n'est **pas** ici : il est partagé (bouton `KillEmu.desktop`) et vit
dans `/usr/share/ublue-os/gablue/scripts/killthemall`, exporté au service par
`KILLTHEMALL`.

## Services

- `gablue-pad-gate.service` (**système**, root) : charge le programme BPF une
  fois, socket `/run/gablue-pad/gate.sock`, `--timeout 0` (démon de session).
  Le hook n'est attaché qu'entre `open` et `close` : hors menu, coût nul.
- `gablue-pad-usb.service` (**système**, oneshot) + `gablue-pad-usb.timer`
  (30 s) + udev `99-gablue-pad-usb.rules` : re-probe le HID USB d'une manette
  Sony resté sans driver après un refus « Duplicate device » (voir « Transport
  manette » plus bas) et rejoue une fois au boot l'événement udev des manettes
  branchées avant le démarrage pour le cable pairing (voir « Appairage
  Bluetooth au branchement USB »). Le service est activé au boot
  (`WantedBy=multi-user.target`, `After=bluetooth.service`) en plus de son
  timer. Aucun démon, quelques lectures sysfs.
- `gablue-pad.service` (**utilisateur**, session) : `gpad-trigger /usr/bin/gpad`,
  environne tout le reste (chemins, sons, gate, kwin). Le déclencheur lance
  l'overlay **une fois** en résident et l'ouvre par le socket
  `$XDG_RUNTIME_DIR/gablue/gpad-<pid>.sock`. Activé pour tous les comptes par
  l'image (`systemctl --global enable`).
- **Socket Wayland vérifié au démarrage** : `gpad-trigger` teste la connexion
  au `WAYLAND_DISPLAY` hérité ; s'il est mort, il adopte un `wayland-*` du
  dossier runtime qui accepte la connexion et l'exporte (overlay,
  `kscreen-doctor`, captures en héritent à l'`exec`). Indispensable parce que
  la session console écrit `gablue-gaming` dans le gestionnaire utilisateur
  **partagé** : un service relancé avant que Plasma ne réécrive cet
  environnement gardait le socket mort — overlay invisible et `kscreen-doctor`
  qui plante à chaque Home (constaté le 24/11/2026). Vérifié le même jour avec
  un `WAYLAND_DISPLAY=gablue-gaming` mort : « adopté wayland-1 », overlay
  résident mappé et menu visible ; avec un environnement valide, aucune
  adoption (rien n'est touché). **Ce test ne vaut qu'au démarrage** : un
  résident déjà connecté au compositeur de la session console survit à la
  bascule et reste aveugle (Home répond par l'IPC, le panneau se dessine sur un
  compositeur mort, puis se referme après 10 s — constaté le 27/11/2026 sur
  gen1, avec en prime un kscreen-doctor lancé par le script VRR qui héritait du
  vieil environnement, tombait sur le greffon Qt « xcb » absent et laissait une
  notification de crash drkonqi). D'où
  `etc/xdg/autostart/gablue-pad.desktop` → `session-start.sh` : à chaque login
  Plasma, il attend que `WAYLAND_DISPLAY` du gestionnaire désigne un socket
  existant puis **`systemctl --user restart`** l'unité (jamais `start` : une
  unité déjà active garde l'environnement de la session précédente). Le script
  ne fait rien si l'unité est masquée (`gablue-pad off`). L'aller desktop →
  console était déjà couvert par `gablue-gaming-session` (même `restart`).
  **Il réarme aussi l'audio HDMI** au retour de la session console (13/12/2026,
  gen1 + AOC 24G2WG3) : en quittant, la console rend l'écran et le moniteur
  perd sa poignée de main audio — plus aucun son par l'écran alors que tout est
  sain côté logiciel (PCM ALSA `RUNNING` 48 kHz, codec HDA programmé, ELD
  valide, volumes à 100 %, aucun flux muet) et qu'un modeset ne change rien ;
  seule une extinction/rallumage de l'écran rendait le son. Le script consomme
  donc le drapeau `$XDG_RUNTIME_DIR/gablue/session-console` posé par
  `gablue-gaming-session` (dans `/run/user`, donc jamais périmé après un
  redémarrage) et, **seulement si le défaut audio est une sortie `hdmi`**, fait
  un cycle `kscreen-doctor --dpms off`, 2 s, `--dpms on` — l'équivalent
  logiciel du cycle d'alimentation de l'écran. Le bloc passe **avant** le
  coupe-circuit `gablue-pad off` : l'audio ne dépend pas de l'option manette.
  Validé par un aller-retour réel le 13/12/2026 (console puis retour bureau, le
  script voit le drapeau, cycle DPMS au login, bip de contrôle entendu sur la
  sortie de l'écran — le son manquait auparavant dans exactement ce scénario).
- **Écran du panneau** : en double écran, le résident vise l'écran **qui a le
  focus** (`org.kde.KWin.activeOutputName`) et ne recrée sa surface que si
  l'écran change — layer-shell fige l'écran à la création, donc un résident
  mappé une fois restait à côté du jeu (détail et mesures → `gpad/AGENTS.md`).
- `gablue-login-theme.service` (**utilisateur**, greeter, `Type=oneshot`) :
  `login-bridge.sh theme`, **`Before=plasma-login-kwin_wayland.service`** — le
  KWin du greeter lit le `kdeglobals` de `plasmalogin` à son démarrage, donc le
  thème doit être écrit avant lui (aucun `pkill plasma-keyboard` : rien ne
  garantit que KWin relance l'input method, la seule voie sûre est d'écrire
  avant). `WantedBy=plasma-login-wayland.target`, `RemainAfterExit=yes`.
- `gablue-login-greeter.service` (**utilisateur**, greeter, après KWin) :
  `login-bridge.sh pad`, `WantedBy=plasma-login-wayland.target`, donc les deux
  unités ne démarrent **jamais** dans une session utilisateur. Le pont lit
  `/etc/gablue/login.conf` (`pad=on|off`, `dark=on|off`) et n'ouvre le clavier
  visuel qu'**au premier vrai mouvement d'une manette** — jamais au simple
  branchement, qui affichait le clavier à l'arrivée sur l'écran de connexion
  (demande de l'utilisateur, 21/11/2026). Deux mécanismes distincts : la
  présence (evdev `ID_INPUT_JOYSTICK=1`, sondée 1×/s) ne sert qu'à lancer
  `gpad-login` ; le **mouvement** vient de `gpad-login` lui-même, seul lecteur
  des événements, qui envoie **SIGUSR1** au pont à chaque activité (appui de
  touche, stick hors zone morte, pointeur qui avance), avec un débit limité à
  2 signaux/s — un stick maintenu déplacerait sinon le pointeur sans nouvel
  événement evdev. Le pont exporte son PID (`GPAD_LOGIN_NOTIFY_PID`) et
  `gpad-login` ne signale que si ce PID est bien celui de son parent : lancé à
  la main, il ne signale personne, et un orphelin ne peut pas tuer un processus
  qui aurait récupéré le numéro. Signal plutôt que FIFO : aucun objet nouveau à
  créer dans le domaine SELinux du greeter (`mkfifo` = classe `fifo`, pas
  couverte par une règle `file`), et pas de sémantique EOF à gérer.
  **Clavier refermé après 10 s sans mouvement** (`OSK_IDLE`, compteur
  `$SECONDS`) et rouvert au geste suivant — sinon il restait affiché en
  permanence. Déclencheurs d'ouverture : appui de
  touche (`EV_KEY` valeur 1), stick **hors zone morte** (un état relu à
  l'ouverture, manette au repos, ne suffit donc pas), D-pad (`ABS_HAT0*` ≠ 0).
  Ouverture `mode 2` + `forceActivate`, fermeture **`1` puis `0`** quand la
  manette part. Les deux crans sont nécessaires, et l'ordre compte (mesuré sur
  KWin 6.8.3 le 24/11/2026) : `0` **seul ne referme pas** un panneau déjà
  mappé (le clavier restait affiché), `1` le referme, et **finir sur `0`**
  empêche KWin de le rouvrir tout seul sur un évènement tactile — le pavé
  tactile d'une DualSense branchée en USB en émet un à l'énumération, d'où le
  clavier qui s'affichait au simple branchement (signalé le 24/11/2026).
  L'ancien ordre (`0` puis `1`) refermait bien mais laissait le mode qui
  rouvre. Le `1` intermédiaire est immédiat : aucune fenêtre utile pour qu'un
  toucher le rouvre.
  `gpad-login` ignore en plus les 0,6 s qui suivent l'ouverture du node
  (`NOTIFY_SETTLE`) : certaines manettes y renvoient leur état complet (axes
  hors zone morte, pavé tactile, boutons), ce qui n'est pas un geste de
  l'utilisateur. Aucun privilège : tout se passe dans la session du greeter, ce
  qui évite les franchissements SELinux. Un verrou
  `flock` (dans `$XDG_RUNTIME_DIR`) empêche deux ponts de tourner ensemble —
  deux `gpad-login` donneraient deux pointeurs virtuels, donc un mouvement
  doublé.
- Pointeur (`gpad-login`) : stick gauche **ou** droit (le plus écarté gagne),
  **même courbe que `gpad-mouse`** (zone morte 0,08, 2 → 12, accumulateur
  sub-pixel, 120 Hz), X/Croix ou R1 = clic gauche, Carré = Retour arrière,
  Start = Entrée ; la manette n'est pas grabée et le périphérique virtuel est
  détruit à la sortie (`SIGTERM`/`SIGINT`).

Validé sur gen1 le 19/11/2026 (plasma-login-manager 6.8.3, Plasma 6.8) :
`theme` **finit** avant que `plasma-login-kwin_wayland.service` ne démarre
(journal : `Finished gablue-login-theme` puis `Starting …kwin_wayland`),
`VirtualKeyboardMode` finit à `0` (Never) après fermeture depuis le 24/11
(il restait à `1` auparavant, ce qui laissait la réouverture automatique),
aucun AVC SELinux, aucun
processus laissé derrière au logout. À revérifier après une montée de version
de plasmalogin (le mécanisme `Before=` + `kdeglobals` n'est pas un contrat
public).

Le déclenchement du clavier visuel par le **premier mouvement** (21/11/2026) a
d'abord été validé au banc — `gpad-login` et le pont réels, manette virtuelle
`vpad`, `busctl`/`udevadm` en stubs : rien au repos ni au branchement, SIGUSR1
au stick comme à l'appui de touche, aucun signal sans `GPAD_LOGIN_NOTIFY_PID`,
`mode i 2` + `forceActivate`, maintien pendant une activité régulière,
**fermeture à 10 s sans mouvement puis réouverture au geste suivant**,
`1` puis `0` au débranchement, `gpad-login` arrêté à la sortie. La fermeture a
été **mesurée sur un KWin réel** (banc uinput + `spectacle`, 24/11/2026) :
`0` seul laisse le panneau affiché, `1` le referme, `1` puis `0` le referme et
laisse le mode sûr. **Validé sur l'écran de connexion réel** (gen1,
24/11/2026, DualSense en USB), journal à l'appui : manette vue et rebranchée
sans aucun clavier, `mouvement manette → clavier visuel affiché` (`i 2`) avec
un appui réel, puis `10 s sans mouvement → clavier visuel fermé`. Mesure
complémentaire au banc : **0 signal** pendant l'énumération USB (l'état complet
relu à l'`open` est ignoré par `NOTIFY_SETTLE`), **1** au geste suivant — donc
l'ouverture ne dépend que d'un vrai mouvement.

Le démon ne garde aucune cible périmée : l'overlay envoie `clear` puis `target`
pour chaque node js/hidraw à chaque ouverture (les `dev_t` changent à la
reconnexion d'une manette, et un démon de session épuiserait ses 8 emplacements).

## Transport manette : jamais deux instances (05/12/2026)

`hid-playstation` identifie une manette par son **adresse MAC** et refuse la
seconde instance. Mesuré sur une DualShock 4 (054C:09CC), câble branché alors
que la même manette est en Bluetooth :

- le HID USB est rejeté (`Duplicate device found for MAC address … probe
  failed with error -17`) et **reste SANS DRIVER pour toujours**, même après la
  disparition du Bluetooth : plus aucun `event*`/`js*`, la manette est morte
  jusqu'au redémarrage (un `bind` manuel l'a réparée sur le poste) ;
- dans cet état double, une session Bluetooth peut se taire plusieurs minutes
  (BlueZ `Connected: yes`, 0 rapport hidraw) et le câble ne suffit pas à la
  réveiller : il faut un appui PS, qui refait une session HID.

Décisions, dans cet ordre :

- **on ne touche jamais à une manette Bluetooth** : le câble ne fait que
  charger tant que la manette tient le MAC (elle continue de jouer en BT, usage
  demandé). Forcer le filaire au branchement marchait, mais obligeait un appui
  PS au débranchement — refusé par l'utilisateur (05/12/2026) ;
- **re-probe passif** : `gablue-pad-usb` (oneshot + timer 30 s + udev) relie le
  HID USB resté sans driver dès qu'aucun HID Bluetooth ne bloque plus le MAC.
  C'est ce qui répare « câble rebranché et toujours rien » sans redémarrage ;
- **pas de chien de garde par silence** : une manette Bluetooth saine mais au
  repos n'émet aucun rapport hidraw (faux positif mesuré, 0 rapport sur 3 s) —
  impossible à distinguer d'une session figée. Seul un appui PS relance une
  session muette.

## Appairage Bluetooth au branchement USB (cable pairing, 29/12/2026)

Une manette Sony branchée en USB (DualSense `054c:0ce6`, DualSense Edge
`054c:0df2`, DualShock 4 v1 `054c:05c4` et v2 `054c:09cc`, clones couverts par
ces PID) est préparée pour le Bluetooth **sans redémarrage de
`bluetooth.service`** — un
restart couperait les autres appareils Bluetooth déjà connectés (clavier,
casque, manette en cours). Au débranchement puis un appui PS, elle se connecte
directement, HID complet (sticks + pavé tactile), **sans agent KDE ni prompt** :
le branchement USB vaut autorisation, y compris en session jeu `gablue-gaming`
où aucun agent BlueZ n'existe.

Mécanique (patch `src/bluez/bluez.patch`, compilé dans le `bluetoothd` de
l'image par l'étape `bluez-build` — voir `files/scripts/AGENTS.md`) :

- le plugin `sixaxis` écoute les événements udev `hidraw` ; il lit l'adresse de
  la manette et l'adresse d'hôte qu'elle stocke (`0x09` DualSense, `0x12` DS4) ;
- **décision par l'adresse stockée dans la manette**, pas par BlueZ seul :
  - déjà liée à cet adaptateur et entrée BlueZ saine (`HID_UUID` + trusted ou
    connectée) → rien à faire ;
  - sinon (entrée BlueZ absente, incomplète, ou manette liée à un autre hôte)
    → entrée BlueZ périmée retirée (`btd_adapter_remove_device`), device
    recréé avec nom/PnP, `temporary=false`, `CablePairing=true`,
    `Trusted=true` ; une **vraie clé de liaison** est générée
    (`getrandom`), écrite dans la manette avec l'adresse de l'adaptateur
    (`0x0A` DualSense, `0x13` DS4), stockée dans `info` et chargée dans le
    noyau avec toutes les clés déjà stockées (`MGMT_OP_LOAD_LINK_KEYS`, via
    `btd_adapter_load_link_key`, pour ne pas couper les autres appareils) ;
    l'appareil est marqué `Paired/Bonded` dans BlueZ. **Ne pas envoyer
    `0x08=1`** (« pair over Bluetooth ») : il remet la DualSense en mode
    appairage au débranchement au lieu de la reconnecter d'un appui PS (vécu
    30/12/2026 ; `0x08=2` = unpair). La première connexion au débranchement +
    **un seul appui PS** utilise la clé préchargée, comme l'Option A validée ;
- côté BlueZ : `process_auth_queue` accepte sans agent un device
  `CablePairing` et `device_confirm_passkey` confirme automatiquement ; le
  serveur input abaisse son niveau de sécurité comme pour le cable pairing
  DS4 stock ; `server_set_cable_pairing` est appelé sans redémarrage ;
  `Adapter1.Connectable` est forcé à `true` au démarrage de l'adaptateur
  (sinon BlueZ 5.88 avec contrôle de connexion côté noyau laisse le page scan
  éteint après boot et un appui PS ne reconnecte pas — constaté 30/12/2026) ;
- la manette reste **jouable en USB** pendant la préparation (lecture/écriture
  de feature reports hidraw, sans toucher au pilote `hid-playstation`) ;
- **toutes les versions DS4** gardent le flux stock `sixaxis` (table `05c4` et
  `09cc` + clones de même PID) ; après `0x13`, le commit `0x14 02` est envoyé
  en best-effort (exigé par certains clones, ignoré par une vraie DS4) ;
- **manette branchée avant le boot** : son événement udev `add` est émis
  pendant la phase sysinit, avant que `bluetoothd` n'écoute le moniteur hidraw
  du plugin : il est perdu et la manette n'est jamais préparée, même après le
  login graphique. `gablue-pad-usb` (lancé au boot par le service, sans
  attendre le timer) rejoue une fois par démarrage `udevadm trigger --action=add`
  sur les hidraw Sony USB (`/run/gablue-pad/udev-rejoue` marque le passage),
  dès que `bluetoothctl list` voit un adaptateur — `bluetoothd` charge ses
  plugins avant d'enregistrer l'adaptateur, un rejeu trop tôt serait ignoré.
  Adaptateur absent = le timer de 30 s réessaie ; option `off` = rien, comme
  au branchement. Le marqueur `/run/gablue-pad/udev-rejoue` garantit un seul
  rejeu par démarrage : une entrée fraîchement créée n'a pas encore `HID_UUID`
  avant la première connexion BT, un rejeu répété la recréerait avec une
  nouvelle clé (constaté au test réel 02/01/2027) ; une fois liée saine
  (`HID_UUID` + trusted/connectée), le plugin la saute.

Option **« Appairer les manettes au branchement USB »** (Gablue Manager, page
Services, activée par défaut) : `/etc/gablue/pad-usb.conf` (`enabled=on|off`,
fichier absent = activé), écrit par `/usr/libexec/gablue-pad/gablue-pad-usb
on|off|status` en `sudo -n` (règle sudoers exacte). Le plugin relit ce fichier
à chaque branchement et **avant tout `open()` hidraw** : désactivée, aucune
lecture/écriture de la manette, aucun agent BlueZ, aucun prompt ; les manettes
déjà appairées ne sont pas touchées. Réactivée, le helper rejoue l'événement
udev des hidraw Sony déjà branchés (préparation immédiate sans rebrancher).

Limites et maintenance :

- BlueZ stock ne sait pas préparer une DualSense sans restart (HID refusé
  « unknown device » : `sixaxis.h` ne connaît pas `054c:0ce6`/`0df2`, le
  profil input n'est pas créé avant SDP) ; le patch upstream retenu est adapté
  de `5bc17a3` + `99b6f0c` à BlueZ 5.88 ;
- l'étape de build suit **toujours la version BlueZ de Fedora courante** et
  échoue (build rouge) si le patch ne s'applique/compile plus ou si la version
  compilée ne correspond pas au paquet `bluez` final — jamais de BlueZ périmé
  livré en silence ;
- réversible : retirer l'étape `bluez-build`/`bluez-install` du Containerfile
  (et le patch) revient au BlueZ stock Fedora.

## Ordre des manettes : NON (décision utilisateur, 23/11/2026)

Attribuer un **numéro de joueur** (manette 1, 2…) n'est pas fait et ne sera pas
fait : il faudrait soit réécrire les événements vers des manettes **virtuelles**
(uinput), soit s'appuyer sur l'ordre d'énumération du noyau, qui n'est pas
stable d'un démarrage ni d'une reconnexion à l'autre. Les essais menés n'ont
rien donné de fiable et l'utilisateur refuse explicitement les manettes
virtuelles. Les manettes sont donc prises **telles que le noyau les présente**
(`nf` nodes evdev), sans tri : ne pas reproposer ce réglage sans un moyen
matériel ou noyau qui le rende déterministe.

## Options utilisateur (Gablue Manager)

`/usr/bin/gablue-pad` écrit `~/.config/gablue/gpad-options` (`clé=valeur`,
absente = on) et envoie SIGHUP au service, qui relit à chaud :

| Clé | Effet |
|---|---|
| `menu` | Home ouvre le panneau et le menu système (Home maintenu) |
| `shortcuts` | combos Home+bouton et Home+D-pad |
| `inhibit` | pas de verrouillage d'écran tant qu'une manette est connectée |

`gablue-pad off` reste le coupe-circuit complet (masque systemd utilisateur, il
l'emporte sur l'activation de l'image) ; un masque posé sur l'ancien service
`gablue-gamepadshortcuts` est migré une fois.

L'option **système/root** « Appairer les manettes au branchement USB » est
distincte des options utilisateur ci-dessus : `/usr/libexec/gablue-pad/
gablue-pad-usb on|off|status` et `/etc/gablue/pad-usb.conf` (page Services de
Gablue Manager, local et distant ; voir « Appairage Bluetooth au branchement
USB »).

## Gestes

| Geste | Effet |
|---|---|
| Home (appui court) | ouvre le panneau **au relâchement** ; le jeu a reçu l'appui |
| Home maintenu ~1,2 s | **menu système** centré (Mise en veille / Mode bureau\|jeu / Tout fermer / Déconnecter la manette / Fermer la session / Redémarrer / Éteindre) |
| Home + gauche | bascule l'**enregistrement** (indépendant du replay) |
| Home + droite | capture d'écran |
| Home + haut | **replay** : démarre le buffer, ou **sauvegarde** s'il tourne |
| Home + bas | **arrête** le replay ; buffer arrêté → ouvre le panneau sur la ligne FPS |
| Home + L3 | **Home laissé au jeu** : ni panneau, ni menu système — pour les jeux dont le menu Home se superpose au nôtre |
| Home + SELECT / START / carré / R3 | `killthemall` / `openes` / clavier virtuel / mode souris |
| Home + **toute autre touche** (Croix, Rond, Triangle, L1, R1…) | rien : ni panneau, ni menu système — Home seul part au jeu. `shortcuts=off` : Home+touche vaut Home seul |
| **L2 / R2** | fenêtre active précédente / suivante (ordre d'écran, ancré sur l'UUID) |
| **L1 / R1** | page précédente / suivante (contenu qui glisse, en-tête fixe) |

Pas de Home+triangle (retiré) : YouTube s'ouvre par la page Applications.
Détail des gestes et des pages : `gpad/AGENTS.md`.

**Mode souris (Home+R3)** : pendant le mode, la manette **n'appartient qu'au
pointeur**. Deux verrous, les mêmes que l'overlay quand son panneau est ouvert :
`EVIOCGRAB` sur le node evdev (les jeux SDL/Wine ne voient plus stick ni
boutons) et le **gate BPF** sur les nodes `js`/`hidraw` (le trou que le grab ne
ferme pas), que `gpad-trigger` transmet au binaire (`--gate <socket>
--gate-target <node>`, nodes de `padnodes.sh` recalculés à chaud). Sans eux, le
jeu continuait de recevoir la manette : déplacer le pointeur faisait aussi
marcher le personnage (signalé le 24/11/2026). Le binaire n'envoie **jamais**
`clear` au démon (il viderait les cibles de l'overlay) : `target` s'accumule,
le démon est idempotent, et un `open` attache le hook. À la sortie — Home+R3, `SIGTERM`/`SIGINT`/`SIGHUP`, ou manette débranchée — il
envoie **`close`** puis relâche le grab : sans ça la manette resterait coupée
pour tout le monde jusqu'au prochain `close`. Le grab est **retenté toutes les
0,5 s** tant qu'il ne l'a pas : lancé depuis le panneau, le premier essai
échoue (l'overlay le tient) et sans ce retry le mode souris restait sans grab
après la fermeture du panneau (vécu 25/11/2026 : Home ne revenait plus, le
déclencheur ne voyant plus la manette). **Home**, quand le pointeur tient le
grab, ne quitte pas le mode : il prête la manette (relâche le grab) et demande
`open` au résident via `--ipc`, puis la reprend à la fermeture du panneau. La boucle attend en `nanosleep` (interruptible par
un signal), pas en `usleep`, pour que l'arrêt soit immédiat.

**Mapping du mode souris** (remanié le 26/11/2026). Le clic est sur **Croix**,
sous le pouce **droit** : le pointeur ne peut donc pas être le stick droit
(le pouce qui vise lâcherait pour cliquer). Pointeur = **stick gauche**, et le
stick droit se libère pour la **molette** :

| Entrée | Rôle |
|---|---|
| Stick gauche | pointeur (courbe 2 → 12 px/frame, zone morte 0,08) |
| Stick droit | molette proportionnelle : Y = verticale, X = horizontale (`REL_WHEEL`/`REL_HWHEEL`, accumulateur de crans — une valeur fractionnaire est perdue) |
| Croix / Rond / R3 | clic gauche / droit / milieu (tenir Croix + stick gauche = glisser-déposer) |
| Carré / Triangle | Retour arrière / Espace |
| D-pad | flèches |
| L1 / R1 | Alt / Super (à tenir) |
| L2 / R2 | Ctrl / Maj (à tenir) → Ctrl+stick gauche = zoom, Maj+molette = horizontale |
| L3 / Select / Start | Échap / Tab / Entrée |

Contrairement au **login** (`gpad-login`, stick gauche **ou** droit, le plus
écarté gagne), le mode souris n'a qu'un stick pour le pointeur : ici la molette
occupe l'autre, un choix « au plus écarté » serait indécidable. Un réglage
d'échange des sticks n'aurait pas de sens non plus — les boutons sont à droite
quelle que soit la main dominante. Si la manette n'a pas de stick gauche, le
binaire retombe sur l'ancien comportement (pointeur au stick droit, pas de
molette) et le dit sur la sortie d'erreur. À la sortie il relâche aussi les
boutons encore enfoncés, pour qu'un clic ou un modificateur ne survive pas au
périphérique virtuel.

**Changement de session** (`MODE JEU` sur le bureau, `MODE BUREAU` en console) :
la ligne vit dans SYSTEME, entre la veille et les sorties — elle passe par
`/usr/libexec/gablue-session-mode` (root via pkexec, règle polkit wheel), qui
arrête la session sortante, écrit l'autologin de plasmalogin puis redémarre le
gestionnaire de connexion. La bascule est **ponctuelle** (27/11/2026) : elle ne
touche pas à la session **par défaut** (`/etc/gablue/session.conf`, réglée par
Gablue Manager), et `gablue-session-reset.service` rétablit ce défaut au
démarrage suivant — un « mode jeu » d'une soirée ne reste donc plus le
démarrage du poste (vécu le 27/11/2026 : bascule en jeu, extinction, et le
reboot ne rendait pas le bureau). `FERMER LA SESSION` prend le même chemin
**quand un autologin est armé** (une déconnexion simple relancerait la même
session, plasmalogin garde `Session=` en mémoire, bug KDE 522181) ; « armé » se
juge sur un `User=` **renseigné** dans `zz-gablue-session.conf`, jamais sur la
présence du fichier — il existe presque toujours, et l'écran de connexion voulu
s'écrit avec `User=` vide (`autologin_arme_dans`). Détail et pièges →
`files/system/AGENTS.md`.

**Bascule jeu ⇄ application compagne** (`BASCULER`, accueil et L2/R2 panneau
ouvert) :
elle ne se contente pas d'activer la fenêtre. Celle du jeu est **plein écran**,
donc dans une couche au-dessus des fenêtres normales — l'app restait derrière
et l'écran semblait revenir au jeu (constaté le 23/11/2026 avec Gablue TV et
Jellyfin). Le jeu est **minimisé** et son plein écran retiré en allant vers
l'app, les deux remis en revenant (`script_bascule`, testé — minimiser est
indispensable : un jeu Wine/XWayland reprenait le focus aussitôt et l'app
n'était vue qu'une fraction de seconde, 25/11/2026), `keepAbove` levé au
passage, et
l'activation part dans le **même** script KWin (deux chargements se
marcheraient dessus). Un seul jeu à la fois : c'est le modèle du launcher
(`running: Option<String>`), il n'y a donc jamais de choix entre deux jeux.

**Le son suit la fenêtre** : en allant vers l'app, les flux du jeu passent en
**sourdine** (`pactl set-sink-input-mute`, ceux du PID de la fenêtre ou d'un
descendant, **et** ceux rattachés au paquet par l'environnement — un jeu Wine
reparente son processus audio). C'est aussi ce qui se passe quand une appli est
ouverte depuis la page APPLIS (demandé le 29/11/2026 : le son du jeu ne se
coupait pas) ; au retour ils sont rendus et les deux s'entendent.
Muet et pas volume à 0 : le jeu garde son réglage. Les applications compagnes
sont exclues du filtre par leur nom (`est_compagne`) — leur son ne doit jamais
être coupé par la bascule, même si leur flux est lancé par un enfant du jeu. Si
l'app est fermée alors que le jeu est en sourdine, `refresh_bascule` rend le son
sans attendre un geste : sans ça le jeu restait muet, le sélecteur n'existant
que tant qu'une app est ouverte.

**La bascule ne ferme plus le panneau** (29/11/2026) : L2/R2 comme la ligne
laissent l'overlay ouvert, on enchaîne jeu ⇄ app sans repayer un Home. Le
libellé de la ligne nomme sa **cible** — `BASCULER SUR L'APPLICATION` quand le
jeu est devant, `BASCULER SUR LE JEU` quand l'app a le focus. Elle existe dès
qu'une **app compagne** est ouverte : jeu ET app, ou **app seule**. **Sans jeu**,
la ligne va et vient entre l'app et **glauncher** : `BASCULER SUR GLAUNCHER`
quand l'app est devant (bibliothèque ouverte), `BASCULER SUR L'APPLICATION` au
retour — et quand glauncher n'est pas ouvert, le libellé ne promet jamais une
cible absente (`libelle_bascule_pour`, 01/12 puis 06/12/2026). Les deux libellés
longs (27 et 23 caractères) descendent à l'échelle 2, ils ne tiennent pas à 3.
**Sans jeu et avec une app**, L2/R2 dans le panneau suivent la même cible : il
ne faisait rien auparavant (`basculer` exigeait un jeu, 29/11/2026), puis
réactivait l'app déjà devant — plus aucun chemin vers glauncher depuis le
panneau (signalé le 06/12/2026).

**Home+L2 / Home+R2 hors panneau** (déclencheur → `bascule <sens>` sur l'IPC du
résident) : même bascule sans ouvrir le menu — R2 vers l'app, L2 vers le jeu.
Au bureau (aucun jeu publié) les deux cyclent **toutes** les fenêtres dans
l'ordre de la pile, R2 en avant, L2 en arrière (`CYCLE_JS`, même ancre que le
cyclage du panneau). **En console pendant une partie, glauncher n'est pas une
cible du cyclage** (écran noir derrière le jeu) : L2/R2 l'écartent comme le
panneau ouvert. Deux pièges trouvés en le testant le 23/11/2026 :
(1) pas de garde « déjà sur la cible » — une app lancée pendant une partie est
*active* sous la fenêtre plein écran, donc la garde refusait la bascule qui
sert justement à révéler l'app ; la direction s'applique toujours, rejouée elle
est idempotente ; (2) la fenêtre du jeu se cherche parmi **tous** les jeux
publiés (`running.txt`), pas via `jeu_actif()` qui ne désigne que le jeu de la
fenêtre active — app au premier plan = aucun jeu reconnu, et la bascule cyclait
les fenêtres au lieu de passer à l'app.

**Bascule : mode jeu uniquement** : quand un jeu tourne **et** qu'une app
compagne est ouverte, `BASCULER` suit `FERMER LE JEU` (le libellé de fermeture
dit sa cible depuis le 29/11/2026 : `FERMER LE JEU` si la fenêtre active est un
jeu publié, `FERMER L'APPLICATION` sinon — et **aucune ligne de fermeture** si
la fenêtre active est un lanceur de jeux, glauncher ou ES-DE : fermer notre
propre bibliothèque n'est pas une action de partie, 01/12/2026). **Partie
publiée sans fenêtre de jeu** (`running.txt` avec PID vivant, fenêtre absente
ou lanceur devant) : la ligne devient `FORCER LA FERMETURE DU JEU`
(`forcer_fermeture`) — la fermeture de fenêtre n'a alors aucune cible, et
attendre la mort du processus peut durer : Goat Sim 3 met 10-15 s à sortir
après la destruction de sa fenêtre (retries du SDK Epic/EOS), demandé le
06/12/2026. **Ce jeu seul, jamais `killthemall`** (qui emporterait les autres
jeux et émulateurs) : SIGTERM au lanceur `gwine`, dont le trap tue l'arbre
Wine, les processus reparentés à systemd et démonte le `.wgp` ; pour
`lgplaunch` (aucun trap TERM) ses enfants sont tués et il démonte en sortant ;
sans lanceur dans la liste (`glauncher` ne publie que le jeu), arbre des PID
publiés. Elle précède les volumes en **console** (25/11/2026).
Au **bureau la ligne n'existe pas** (retirée le
27/11/2026, déjà demandé — elle revenait dès qu'une app compagne tournait) :
KWin fait Alt-Tab, et le geste reste accessible sans panneau par Home+L2/R2 —
il n'y a plus de pages `JEU` / `FENETRES` : la ligne vit dans
`accueil_items(dispo)` et `refresh_bascule` est relu après la première image
(à l'ouverture), jamais avant : `lister.js` prend jusqu'à 400 ms. Sans jeu
mais avec une app compagne, le combo va et vient entre l'app et
**glauncher** — pas de cyclage de fenêtres au hasard (valable au bureau, où
la ligne du panneau n'est plus proposée) ; la liste des fenêtres est relue à
cet instant, `self.fenetres` n'étant remplie que par la page FENETRES (sinon
glauncher n'y était jamais et la bascule cyclait, 29/11/2026).

**Mode jeu : `RELANCER LE JEU` et fermeture de l'app compagne** (31/12/2026) :
quand un jeu tourne, l'accueil console propose `RELANCER LE JEU` sous
`FERMER LE JEU` / `FORCER LA FERMETURE DU JEU` (confirmation armée) : ferme le
jeu puis relance le même paquet via `glauncher --launch <paquet>` (ou la même
cmdline gwine/lgplaunch/gablue-steam-run), après la mort des anciens processus
(script `scripts/relancer-jeu`, portée `systemd-run --user`). Une app compagne
ouverte derrière la partie (YOUTUBE, GABLUE TV, JELLYFIN) ajoute
`FERMER YOUTUBE` / `FERMER GABLUE TV` / `FERMER JELLYFIN` (ou nomme la ligne
`FERMER L'APPLICATION` quand l'app est active), ferme son arbre de PID sans
toucher au jeu. La fermeture de l'app compagne n'existe qu'en console (mode
jeu). **Au bureau**, `RELANCER LE JEU` est proposé dans la page `FENETRE`
(A sur l'en-tête), juste sous `FERMER`, quand la fenêtre active est un jeu
publié `.wgp`/`.lgp` (gwine/lgplaunch) : même confirmation armée et même
relance ; la relance ne vise que les publications du jeu actif (`meme_jeu`).

**Captures d'écran : format et qualité** (page CAPTURE, `FORMAT PHOTO` /
`QUALITE PHOTO`) sont écrits dans `~/.config/gablue/recorder.conf`
(`shot_format` = `jpeg|png`, `shot_qualite` = `basse|moyenne|haute`) et lus par
`gpad-shot` (C) : `jpeg` → 92/82/72 avec sous-échantillonnage 4:2:0, `png` →
compression 9/6/3. Défaut **JPEG / haute** : une capture PNG 1440p pesait
plusieurs Mo (signalé le 23/11/2026), le JPEG la ramène à quelques centaines de
Ko sans perte visible. Le même fichier alimente le dialogue de Gablue Manager,
aucune seconde source.

**Réveil par Home** : une manette Bluetooth éteinte avec la machine en veille
la rallume. C'est du système, pas de l'overlay — clé Bluetooth en réveil USB
plus `WakeAllowed` posé sur les manettes appariées par
`gablue-pad-wake.service` (détail et mesures → `files/system/AGENTS.md`). La
manette se reconnecte ensuite seule, sans redémarrage : l'overlay retrouve son
événement evdev au même titre qu'une manette rebranchée.

Le changement de session fait aussi **redémarrer** `gablue-pad.service` côté
console : l'unité vit dans le gestionnaire utilisateur, partagée entre
sessions ; un `start` sur une unité déjà `active` ne rafraîchit pas son
`WAYLAND_DISPLAY` et l'overlay resterait sur un compositeur mort (constaté le
23/11/2026).

## Enregistreur et replay

L'overlay est un **client de la socket** de `gpad-rec` (`capture::etat()`) : il
n'imagine jamais l'état, il lit `recording`/`replay`/`pending` au moment de
dessiner. Le démon peut être **sorti** (il quitte après 10 min de repos, cf.
`../gablue-rec/AGENTS.md` § « Démon au repos ») : l'overlay affiche alors
simplement inactif et ne le démarre jamais lui-même — c'est `recorder.sh` /
`replay.sh` qui le relancent, au moment du geste. Les gestes (accueil, donc à
un appui d'ouverture) et les réglages (catégorie `CAPTURE`) :

| Page | Ligne | Effet |
|---|---|---|
| ACCUEIL | `ENREGISTRER UNE VIDEO` | `recorder.sh start`/`stop` (bascule, même ligne quand ça tourne) |
| ACCUEIL | `ACTIVER LE REPLAY` / `ARRETER LE REPLAY` | interrupteur du buffer (`replay.sh start`/`stop`), usable pendant une capture ; le libellé suit l'état |
| ACCUEIL | `SAUVER REPLAY` | `replay.sh save` ; la ligne **n'existe pas** quand le buffer est arrêté (elle apparaît dès qu'il tourne) |
| CAPTURE | `QUALITE`, `CODEC`, `RESOLUTION`, `FPS REC`, `CURSEUR`, `FORMAT PHOTO`, `QUALITE PHOTO` | les réglages de l'enregistreur et des captures d'écran |
| CAPTURE | `DUREE REPLAY`, `REPLAY AUTO` | profondeur du buffer et son démarrage automatique |

- **Une demande sans fichier s'annule** : `recorder.sh stop` ne garde le
  garde-fou « moins de 2 s » (double appui) que si un mp4 est **ouvert**
  (`file` non vide). Sans ça, une capture jamais démarrée (scanout refusé,
  démon sans image) laissait `t` à 0 et l'arrêt était refusé à l'infini :
  Home+gauche et la ligne STOP ne faisaient plus rien, alors que l'overlay
  affichait `STOP ENREGISTRER 00:00` (vécu 06/12/2026 ; seul le clic sur le
  tray, qui envoie `record.stop` en direct, coupait).
- **Défauts choisis pour que le fichier s'ouvre partout** : H.264 (compatibilité
  seule), résolution `SOURCE` (natif), qualité 3, 60 fps, curseur masqué —
  même si H.265 pèse 28 % de moins. `720P`/`1080P`/`1440P` sont des crans
  explicites pour un envoi léger (détail et barème →
  `../gablue-rec/AGENTS.md`).
- **Pas de bouton « Partager »** : Home+haut sauve le replay quand le buffer
  tourne (sinon il le démarre), ou la ligne `SAUVER REPLAY` du panneau. Pas de
  notification à la sauvegarde (elle entrerait dans le clip suivant), le rumble
  suffit.
- **Pas de bip** quand le replay démarre tout seul (`GPAD_SANS_BIP=1` posé par
  `grec`/le lancement automatique) : le son ne confirme qu'un geste manette.
- **Lignes compactes + défilement** : la catégorie `CAPTURE` porte neuf lignes
  hautes (les actions sont sur l'accueil depuis le 24/11/2026) ; `hauteur()` les
  resserre et `reg_top` fait défiler avec une barre de position quand ça dépasse
  (~sous 1100 px de haut, vu avec `GPAD_TEST_BUDGET`). La sélection reste
  visible en défilant. L'accueil lui-même tient en 1080p (mesuré le 24/11/2026,
  1920×1080 : seize lignes, pied de page visible, aucun défilement ; quatorze
  depuis le retrait de `FERMER` et `PLEIN ECRAN`, le 25/11/2026).
- **Ordre de l'accueil** (27/11/2026) : fenêtre active (bureau) ou
  `FERMER LE JEU`/`FERMER L'APPLICATION` — `FORCER LA FERMETURE DU JEU` quand
  la partie tourne sans fenêtre — + `BASCULER SUR …` (console), volumes,
  `CAPTURE ECRAN`,
  `ENREGISTRER UNE VIDEO`, `SAUVER REPLAY` (si le buffer tourne) **puis**
  l'interrupteur du replay — la sauvegarde d'abord : c'est elle qu'on vient
  chercher buffer en marche —, dont le **libellé suit l'état** :
  `ACTIVER LE REPLAY` à l'arrêt, `ARRETER LE REPLAY` quand le buffer tourne
  (il mentait jusqu'au 27/11/2026) —,
  et **seulement ensuite** `MODE SOURIS` / `CLAVIER VIRTUEL` — les
  gestes de jeu passent avant les outils ponctuels —, puis les deux
  sous-menus de réglages.

## Clavier virtuel à la demande (`gpad-clavier`)

Le lanceur de jeux demande parfois une saisie (nom du jeu chez SteamGridDB,
date de sortie) ; en session console il n'y a pas de clavier physique. Le
launcher lance `gpad-clavier`, qui **n'ouvre pas un second overlay** : il envoie
`kbd <node>` au résident déjà lancé par `gpad-trigger` (socket
`$XDG_RUNTIME_DIR/gablue/gpad-<pid>.sock`, le plus récent). Le clavier tape par
uinput dans la fenêtre qui a le focus — donc dans le champ de saisie. Node
trouvé comme `padnodes.sh` (bloc de `/proc/bus/input/devices` avec un handler
`jsN`), `PAD_NODE` prioritaire. Aucun socket (service arrêté) : repli
`gpad --clavier <node>` du déclencheur. `connect` borné à 500 ms, comme le
déclencheur : un résident bloqué ne fige pas le launcher.

## Capture d'écran (`gpad-shot`)

Home + droite → `screenshot.sh` → `gpad-shot` : appel direct à
`org.kde.KWin.ScreenShot2` + écriture PNG, sans Spectacle. Mesuré sur cette
machine (2560×1440, Plasma 6.8.3) : **~40 ms** (`dbus 4-10`, transfert `4`,
PNG `18`) contre **~350 ms** pour `spectacle -f -b -n -o` (client Qt + son
unité systemd + deflate plus coûteux). Aucun paquet nouveau au runtime :
`libdbus` (déjà là pour `gpad-inhibit`) et `zlib` (`zlib-devel` au build).

- **Le pointeur n'est jamais dans l'image** : `include-cursor: false` est
  envoyé explicitement. Vérifié en A/B sur deux captures consécutives : la
  seule différence entre `true` et `false` est un blob de **14×21 px** au
  pointeur (1,6·10⁻⁵ des pixels), tout le reste est identique au bit près.
- **Un écran, pas le bureau** : `CaptureActiveScreen` (celui de la fenêtre
  active, donc du jeu), repli `CaptureWorkspace` quand il n'y a aucune fenêtre
  active. `native-resolution: true`, comme Spectacle — la résolution physique
  est conservée sur un écran HiDPI.
- **Parité mesurée** avec Spectacle sur captures quasi simultanées :
  **PSNR 55,6 dB** (écarts = horloge et animations), fichiers comparables
  (1,0-1,3 Mo contre 0,99-1,4 Mo : filtre 0 + deflate niveau 1, ~4× plus
  rapide à encoder pour ~30 % de volume en plus).
- **Le son part avant la capture** (`setsid ffplay … &` puis capture) : le
  déclencheur est entendu en ~60 ms. Avant, il arrivait après la capture et le
  démarrage de `ffplay` (~0,4 s en tout).
- **Repli** : `gpad-shot` absent ou en échec (compositeur non-KWin, interface
  disparue) → `spectacle -f -b -n -o`, vérifié au banc avec
  `GPAD_SHOT=/bin/false`. `GPAD_SHOT` est exporté par l'unité, prioritaire ;
  au banc le binaire est trouvé à côté du script.
- **Dossier de sortie** : `dossier_screenshot` de
  `~/.config/gablue/recorder.conf` (même fichier que l'enregistreur),
  réglable depuis les Réglages du launcher et Gablue Manager ; clé absente ou
  vide = `~/Images/Screenshots`. `SCREENSHOT_DIR` reste prioritaire (bancs).
- **Nom du jeu et logo, DANS l'image** (27/11) : `screenshot.sh` passe
  `--titre=<nom>` et `--logo=<chemin>` (`GPAD_SHOT_TITRE` / `GPAD_SHOT_LOGO`
  acceptées) → `gpad-shot` écrit `Title` et `Logo` **dans le fichier**, jamais
  dans les pixels ni à côté : iTXt (UTF-8, pas `tEXt` Latin-1) pour un PNG,
  commentaire `Title=`/`Logo=` (une ligne par clé) pour un JPEG — le format
  par défaut. Aucun sidecar n'est posé pour une capture : une image seule reste
  étiquetée, et la galerie du launcher y lit de quoi proposer « copie avec le
  logo ». Un JPEG n'a pas de morceau de texte, d'où COM ; les captures d'avant
  le 27/11 n'y mettaient que le titre nu, encore reconnu. Les **clips**
  (`recorder.sh` / `replay.sh`) n'ont **plus de fichier à côté** depuis le
  05/12/2026 : c'est `gpad-rec` qui grave `title` (nom du jeu) et
  `logo=<chemin>` (commentaire) sur l'entête du mp4 — au remux pour un replay,
  qui écrit son entête à la sauvegarde. Les tags doivent être connus **avant**
  `avformat_write_header` (le moov est écrit là, `+faststart` le déplace
  ensuite) : c'est pourquoi la lecture de `running.txt` a migré dans le démon
  (`jeu_etiquette`), avec la même garde par les PID. Conséquence assumée : un
  enregistrement démarré **hors jeu** (menu, `grec`) n'a pas d'étiquette, même
  si un jeu démarre ensuite — l'ajouter exigerait un remux complet.
  La galerie du launcher s'en sert pour la légende et la copie avec logo ; les
  clips d'avant le 05/12/2026 restent lus par leur sidecar `.jeu`.
- **Étiquette seulement si le jeu est DEVANT** (29/11/2026) : un jeu peut
  tourner pendant qu'on regarde une appli (Gablue TV…). `screenshot.sh`
  interroge le résident (`etiquette` sur son socket : `jeu` / `autre` /
  `inconnu`) et **jette titre et logo** si la dernière vraie fenêtre active
  n'est pas celle du jeu (lien `jeu_de_liens` sans la session, comme la
  bascule — en console, glauncher partage la session du jeu). `inconnu`
  (résident absent, KWin muet) garde l'ancien comportement : l'étiquette est
  posée.

Trois pièges payés, à ne pas réintroduire :

- **interblocage du tube** : KWin écrit la frame **entière** dans le tube
  *avant* de répondre ; le tube fait 64 Kio, donc sans lecteur concurrent les
  deux côtés se bloquent (constaté : appel muet, aucun message) ;
- **l'EOF du tube n'est pas fiable** (la bibliothèque D-Bus garde une extrémité
  ouverte : sous Gio, `read` bloquait à vie après les 14,7 Mo) → on s'arrête sur
  `stride × height` annoncés dans la réponse, avec un délai de garde (5 s pour
  l'appel D-Bus, 10 s pour la frame) ;
- **`format` est un `QImage::Format`** : 16 = `RGBX8888` (octets R,V,B,X),
  4/5 = ARGB32/BGRA, 13 = RGB888. Traiter 16 comme du BGRA échange rouge et
  bleu — et une frame tronquée doit faire échouer la commande, jamais produire
  un PNG partiel (un prototype Python sans contrôle de taille l'a fait).

## Build

- **Tout répertoire compilé par le `Makefile` doit avoir son `COPY` dans le
  `Containerfile-gablue`** (copies explicites composant par composant : `gpad/`
  arrive par `COPY --from=gpad-build`, `evgrab/` ne doit jamais entrer).
  Deux builds ont cassé sur cet oubli : `kbd/` supprimé sans retirer son `COPY`
  (21/11/2026), puis `shot/` ajouté sans `COPY` — `make: *** No rule to make
  target 'shot/gpad-shot.c'`, cinq images rouges. Dans `build-c`, ce message
  signifie une source absente de la couche, jamais un défaut du `Makefile`.
- Binaires C : `make` dans ce dossier (`gpad-trigger`, `gpad-mouse`,
  `gpad-inhibit`, `gpad-rumble`, `gpad-login`, `gpad-shot`) ; `make install DESTDIR=…` pose aussi
  l'arborescence de données dans `/usr/libexec/gablue-pad` (les scripts y
  résolvent `sounds/`, `scripts/` et `kwin/` par rapport à leur propre dossier).
- Overlay Rust : étape `gpad-build` du `Containerfile-gablue`
  (`files/scripts/build-gpad`, qui installe `libxkbcommon-devel` pour la crate
  `xkbcommon` du clavier), binaire récupéré par `COPY --from`.
- Gate BPF : étape `gpad-gate-build` (`files/scripts/build-gpad-gate`),
  `vmlinux.h` **épinglé** dans `gate/` (dump BTF du noyau OGC : ne jamais le
  régénérer depuis la machine de build, le layout d'inode différerait).
- Côté image : `files/scripts/build-c` compile et installe (et vérifie la
  présence de `/usr/libexec/gablue-pad/gablue-pad-usb`), `files/scripts/systemd`
  active les deux unités, `files/scripts/post-install` pose les `+x`.
- BlueZ patché : étape `bluez-build` (`files/scripts/bluez` +
  `src/bluez/bluez.patch`), binaire recopié dans l'image finale par
  `files/scripts/bluez-install` après contrôle de version exacte du paquet
  `bluez` ; détail et maintenance → `files/scripts/AGENTS.md`.

## Banc (hors image)

`./run-gpad.sh` monte la chaîne complète (gate en `pkexec`, `gpad-trigger`,
overlay) avec les mêmes variables d'environnement que le service ; `vpad` sert
de manette virtuelle (signaux : `evgrab/AGENTS.md`). Le banc garde les chemins
relatifs au binaire, l'image passe les chemins absolus par l'environnement.
`./test-logo.sh` est le banc du **logo du jeu** : il publie un `running.txt`
factice dans le cache de glauncher (fenêtre du terminal + un logo du cache, ou
`--pid` d'un vrai jeu), ou suit la publication réelle (`--jeu`) — celle de
glauncher **ou** celle de gwine/lgplaunch, qui écrivent `nom=` / `paquet=` /
`pids=` dans `$XDG_RUNTIME_DIR/gablue/running.txt`. Il ouvre l'overlay **sans
grab** pendant 12 s (`--duree`) avec
`KWIN_SCRIPTS` — sans cette variable `chemin_kwin` ne trouve pas `wininfo.js`
depuis le binaire du cache cargo, donc aucune fenêtre active — et remet le
fichier d'origine à la sortie, jamais celui d'un jeu en cours (`--force` seul
l'autorise). `--reel` compile les deux binaires et donne la marche à suivre
avec un vrai jeu.

## Documentation par domaine

| Domaine | Document |
|---|---|
| Overlay : pages, réglages, rendu/styles, fenêtre active, CLI, fade | `gpad/AGENTS.md` |
| Déclencheur : Home, combos, menu système, BT, options, gate | `trigger/AGENTS.md` |
| Gate BPF : hook LSM, protocole du démon, cibles, pistes écartées | `gate/AGENTS.md` |
| Retour haptique | `rumble/AGENTS.md` |
| Bancs et invariants de test | `evgrab/AGENTS.md` |


## Scan Bluetooth et appairage automatique des manettes

- **Mode jeu seulement** : en session console (`gablue-gaming`, drapeau
  `$XDG_RUNTIME_DIR/gablue/session-console` ; `GPAD_MODE=console|desktop` au
  banc), quand **aucune manette evdev** n'est présente, `gpad-trigger` lance
  automatiquement le helper `gpad --bt-scan --auto` et l'overlay
  `gpad --attente` (état clair à l'écran : « Recherche de manette… », nom
  trouvé, appairage, connexion, succès). Dès qu'une manette est présente, le
  scan radio et l'overlay sont coupés ; le helper laisse 5 s à une manette
  evdev pour apparaître avant de retenter. En session bureau Plasma : **aucun
  scan automatique** (seule la page `MANETTES BLUETOOTH` de l'overlay, sur
  l'accueil, le déclenche à la demande ; le menu système ne porte plus ni
  manettes ni réseau depuis le 30/12/2026).
- **Délais et arrêt** : auto = scans bornés de **20 s** + pause **5 s**
  (`GPAD_BT_SCAN_SECS`/`GPAD_BT_PAUSE_SECS` au banc), relance après 5 s si le
  helper meurt ; manuel (page `MANETTES BLUETOOTH`) = helper `--manual`
  **continu** : associe chaque manette trouvée (appairage + `trust` +
  connexion, reconnexion prioritaire des appairées) **sans s'arrêter à la
  première** (`Session::associes`), jusqu'à `ARRETER LA RECHERCHE` ou la
  fermeture de la page/overlay ; un échec relance un cycle après cooldown
  (30 s). Le chemin historique de scan continu depuis le menu système
  (`RECHERCHER UNE MANETTE`, menu bloqué jusqu'à `ARRETER LE SCAN`) reste dans
  le code mais n'est plus exposé. Sortie de session/service : les helpers et
  `bluetoothctl` portent `PR_SET_PDEATHSIG`, aucun processus ne reste.
- **Filtrage strict** : jamais de téléphone, casque, souris ou clavier —
  seules les manettes passent (icône BlueZ `input-gaming`, classe/apparence
  joystick/gamepad, vendor de manette + HID, ou famille connue
  DualSense/DualShock/Xbox/Switch/8BitDo…). Chaque appareil refusé est
  journalisé **une fois** (`IGNORE mac (nom) : raison`). Une manette déjà
  appairée est reconnectée sans re-pairing et passe avant les inconnues
  (grâce 1 s). BlueZ/`bluetoothctl` seulement, pas de démon supplémentaire :
  le helper est le binaire `gpad` lui-même (`--bt-scan`), état dans
  `$XDG_RUNTIME_DIR/gablue/gpad-btscan.state` (verrou `flock` associé),
  surcharges de banc `BLUETOOTHCTL`, `GPAD_BT_STATE`, `GPAD_BT_SCAN`,
  `GPAD_ATTENTE`, `GPAD_BT_GRACE_MS`.
- Détail du déclencheur, du menu bloquant et du banc → `trigger/AGENTS.md`
  (« Scan Bluetooth et appairage automatique ») et `gpad/AGENTS.md`
  (« Scan Bluetooth : menu système et overlay d'attente »). Vérifié au banc
  stub `bluetoothctl` + `vpad` + gamescope headless ; à confirmer sur manette
  réelle.

## Logique BlueZ partagée (`src/gablue-pads`)

- **Un seul code BlueZ** pour `gpad` (`gpad/src/btscan.rs` + page `MANETTES`
  de l'overlay) : le crate `src/gablue-pads` (Rust, dép `libc`) porte le
  parsing `devices`/`devices Paired|Connected`/`info`/lignes
  `[NEW]`/`[CHG]`, le filtre strict des manettes, la famille, l'inventaire, le
  scan borné (`--timeout N scan on`) et les actions `Synchroniser` (pair
  `--agent NoInputNoOutput --timeout 25` → `trust` → connect `--timeout 15`),
  `Déconnecter`, `Oublier` (`remove`) — `action_pour` rend `Aucune` pour une
  manette déjà appairée déconnectée (reconnexion seule au bouton PS, demandé
  le 30/12/2026 ; plus de `Connecter` dans l'UI). Glauncher ne gère plus les
  manettes Bluetooth (écran retiré le 30/12/2026) et n'utilise plus le crate ;
  ne jamais réintroduire un parsing ou un filtre BlueZ local dans `gpad`.
- **Annulation et propreté** : `inventaire_async`, `scanner_async` (banc) et
  les actions asynchrones rendent des poignées `Travail`/`Scan` dont
  `arreter()` envoie SIGTERM au `bluetoothctl` courant (fini `ANNULE`, jamais
  affiché comme erreur BlueZ) ; toutes les commandes portent `LC_ALL=C`,
  pipes et `PR_SET_PDEATHSIG(SIGTERM)` : un gpad tué net (`SIGKILL`) ne laisse
  aucun `bluetoothctl` ni appairage orphelin. Erreurs lisibles remontées :
  outil absent (`verifier_outil`), `Failed…`/`org.bluez.Error…` même si
  `bluetoothctl` sort en 0, `No default controller`, `already exists`
  toléré au pair.
- **Coordination des scans** : la page `MANETTES` de l'overlay lance le
  helper `gpad --bt-scan --manual`, seul propriétaire du verrou `flock` sur
  `$XDG_RUNTIME_DIR/gablue/gpad-btscan.state.lock` ; il coupe un scan auto
  vivant avant de le prendre, et la page le tue à l'arrêt/fermeture. Jamais
  deux scans radio simultanés (TK-15, page Manettes, TK-20).
- Tests : `cargo test --manifest-path src/gablue-pads/Cargo.toml` (parsing,
  filtre, familles, actions, verdicts BlueZ ; `inventaire_bluez_reel` ignoré
  par défaut pour le poste réel). Vérifié au banc headless `vpad` + gamescope
  + stub `BLUETOOTHCTL` : voir rapport TK-22.

## Page `OPTIONS AUDIO` (sorties, entrées, applications)

- **Entrée et page** : `OPTIONS AUDIO` sur l'accueil (juste avant
  `OPTIONS RESEAU`, chevron `>`), absente du menu système ; page dédiée du
  même langage que `MANETTES BLUETOOTH` et `OPTIONS RESEAU` (`--focus audio`
  pour le banc). Trois sections : `SORTIES` (sorties par défaut, `A` =
  `set-default-sink`), `ENTRÉES` (entrées hors monitors, `A` =
  `set-default-source`), `APPLICATIONS` (flux regroupés par
  `application.name` ; `A` ouvre la page `SORTIE` pour choisir la destination
  d'une appli, `move-sink-input` sur tous ses flux puis retour). Chaque
  ligne a une tuile d'icône (haut-parleur, écran HDMI, micro, note, ou
  **manette** pour une DS4/DualSense, jack ou haut-parleur interne confondus)
  et une pastille (`Définir`/`Choisir` ou badge `Défaut`/`Actuelle`).
- **HDMI multiples** : libellé toujours numéroté `HDMI 1 - <moniteur>`,
  `HDMI 2 - <moniteur>`… (profil ALSA `hdmi-stereo`/`-extraN` et port actif
  `hdmi-output-N`, jamais la seule `Description` qui peut être identique).
- **Effet** : changer la sortie par défaut déplace les flux qui étaient sur
  l'ancienne (un flux routé à la main reste sur sa sortie) ; changement
  d'entrée déplace les `source-outputs`. Aucun démon : `pactl` en lecture C,
  surcharge `PACTL` pour les stubs, rafraîchi à l'entrée, après action et 1×/s
  tant que la page est visible ; parsing et regroupement purs dans
  `gpad/src/audio.rs` (tests unitaires dédiés, `instantane_audio_reel` ignoré
  par défaut). Détail et journal → `gpad/AGENTS.md` (« Page OPTIONS AUDIO »).
