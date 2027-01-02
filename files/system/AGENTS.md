# Fichiers système (files/system/) — gablue

> Sous-document du AGENTS.md racine. Couvre files/system/ : configs /etc,
> binfmt, scripts et binaires /usr/bin, widget plasmoid, tuned, recettes ujust.
> Architecture interne : src/gablue-pad/AGENTS.md (overlay manette, déclencheur,
> gate BPF), src/gwine-launcher/AGENTS.md (gwine), src/tvqt/AGENTS.md (tvqt),
> src/gablue-apk-installer/AGENTS.md (apk), src/lgplaunch/AGENTS.md (lgplaunch).
> Même règle que la racine : à jour avant tout commit touchant files/system/
> (les générateurs — ex. post-install — sont dans files/scripts/AGENTS.md).

## Configurations système (/etc)

- **distrobox/distrobox.conf** : Configuration Distrobox
- **firewalld/zones/nm-shared.xml** : Zone firewall partagée
- **xdg/autostart/gablue-manager-tray.desktop** : lance `gablue-manager --tray` à l'ouverture de session — icône de barre d'état seule, la fenêtre n'est chargée qu'au clic. `NoDisplay=true`, `OnlyShowIn=KDE;`, `X-KDE-autostart-after=panel`. Le mode tray relit `~/.config/gablue/preferences.json` et sort si l'utilisateur a coupé l'icône dans Gablue Manager : l'autostart n'est jamais modifié
- **profile.d/customperso.sh** : Alias et personnalisations shell
- **xdg/QtProject/qtlogging.ini** : règles Qt (debug off, avertissements xcb/svg off), hors des chemins possédés par `qt5-qtbase`/`qt6-qtbase` — les anciens overrides dans `/usr/share/qt5` et `/usr/share/qt6` écrasaient un fichier de paquet (vu modifié par rpm) et cassaient l'overlay de paquets comme `klassy` (Bazzite `eb196550`)
- **kde-settings (usr/share/kde-settings/kde-profile/default/xdg/)** : `kdeglobals` restreint les KCM (`kcm_plymouth.desktop=false`, `kcm_gamecontroller=false` — Bazzite `2d4476b6`, le KCM manettes peut réactiver/configurer les manettes en conflit avec Steam/gablue-pad ; `kwinrc` coupe déjà le plugin KWin `gamecontrollerEnabled=false`)
- **security/limits.d/memlock.conf** : Limites mémoire
- **skel/.config/gtk-4.0/** : Configuration GTK par défaut — `gtk.css` importe `colors.css` et `kde_window_geometry.css`, ce dernier alignant les coins des fenêtres GTK4 sur Plasma (**7px**, Bazzite `e0d6aae2` : en 4px les apps GTK4 tranchaient avec le reste du bureau)
- **sudoers.d/10-pwfeedback** : `Defaults pwfeedback` — retour visuel (étoiles) à la saisie du mot de passe sudo (Aurora `4ba71bfc`)
- **sudoers.d/nopasswd** : Sudo sans mot de passe pour `%wheel` — `ryzenadj`, `cpupower`, `efibootmgr --bootnext|--bootorder *`, `bootc upgrade`, `flatpak update --system -y` (arguments **exacts**, aucun joker sur flatpak : ni install, ni remote, ni app id) et les helpers `/usr/libexec/gablue-kargs`, `gablue-cpuid-emu` (`on|off|status`), `gablue-tailscale` (`on --login-server …|off`), `gablue-service` (unités `displaylink.service` et `docker.service` seulement, `on|off`), `gablue-low-latency` (`on|off`), `gablue-broadcom-wl` (`on|off`), `gablue-wifi-powersave` (`on|off|status`), `gablue-rebase` (les cinq variantes publiées seulement), `gablue-auto-update` (`status`, `image on|off`, `flatpak on|off`, `brew on|off`, `schedule daily|weekly` — neuf formes exactes, aucun joker), `gablue-update` (mise à jour bootc avec progression JSONL, **aucun argument**) `gablue-avahi` (`on|off|status`, annonce `_ssh._tcp`), `gablue-clean` (`flatpak`), `gablue-btrfs-compress` (`zstd|none <montage>` — le helper revérifie que le chemin est un montage Btrfs de `findmnt`) `gablue-nvme-thermal` (`status` ; `set <dev> <t1> <t2>` ; `off <dev>` — bornes revérifiées côté root) `gablue-grub` (`status` ; `set 0|1|2` ; `unset` — `menu_auto_hide` dans grubenv, `/boot` remonté en écriture seulement le temps de l'écriture) `gablue-bootnext` (`list` ; `boot <id>` — `id` 4 hexadécimaux ou `esp:/dev/sdX1`, revérifié côté root ; disque du système principal refusé ; entrée NVRAM créée pour une ESP inconnue puis retirée du BootOrder ; `BootNext` une seule fois puis redémarrage) `gablue-secureboot` (`status` ; `enroll` — demande MOK des deux certificats Gablue, mot de passe public `gablue`) et `gablue-ryzenadj` (`status` ; `set <45-110>` ; `off` — limite Tctl dans `/etc/gablue/ryzenadj.conf`, bornes revérifiées côté root, réappliquée au démarrage par `gablue-ryzenadj.service`) `gablue-login` (`status` ; `pad on|off` ; `dark on|off` — réglages de l'écran de connexion, relus par le greeter à son démarrage) `gablue-gshine` (`input` — ajoute au groupe input l'utilisateur appelant SUDO_USER, manettes virtuelles sans session active) `gablue-pad-usb` (`on|off|status` — option « Appairer les manettes au branchement USB », écrit `/etc/gablue/pad-usb.conf` relu par le BlueZ patché Gablue) — plus trois commandes systemd aux arguments exacts, `enable|disable sshd.service --now` (pastille « Serveur SSH » de Gablue Manager), `reboot|poweroff` (actions distantes, équivalentes au polkit qu'un membre de wheel peut déjà déclencher en session locale) et `reboot --firmware-setup` (menu « Redémarrer dans le BIOS ») — jamais `rpm-ostree kargs` ni une référence d'image libre en direct, un kargs libre en NOPASSWD permettrait `init=/bin/sh` sur le prochain démarrage et un rebase libre permettrait de démarrer n'importe quelle image en root
- **gablue/pad-usb.conf** : créé à la demande par `/usr/libexec/gablue-pad/gablue-pad-usb on|off` (`enabled=on|off`, 0644, absent = activé) — interrupteur du cable pairing Bluetooth USB relu par le plugin `sixaxis` du BlueZ patché Gablue (détail → `src/gablue-pad/AGENTS.md`)
- **systemd/** : Timeouts et configuration systemd
- **yum.repos.d/docker-ce.repo** : Dépôt Docker

## Firmwares MediaTek MT7922 (/usr/share/ublue-os/gablue/firmware/mediatek)

- **WIFI_MT7922_patch_mcu_1_1_hdr.bin.xz**, **WIFI_RAM_CODE_MT7922_1.bin.xz** : blobs Wi-Fi 20261027 de `linux-firmware 20261124-1.fc45`, sources hors chemin de paquet. `post-install` les installe dans `/usr/lib/firmware/mediatek/` après tous les dnf et `finalize` vérifie par `cmp` qu'ils n'ont pas été écrasés. Motif : les firmwares Wi-Fi de `linux-firmware 20261224-1.fc45` (builds 20261202) font décrocher le HIDP de la DualSense Bluetooth ~12 s après le début du flux audio (`bluetoothd: hidp_send_message() BT socket write error: Resource temporarily unavailable (11)` puis `dualsense-neo: hidraw read ... Input/output error`), sur deux manettes et quel que soit le binaire `dualsense-neo` ; les Wi-Fi 20261027 tiennent avec le nouveau firmware BT 20261202 (validé 02/01/2027). Override temporaire à retirer quand MediaTek/`linux-firmware` livrera un blob corrigé — suivi ticket TK-26.

## WirePlumber (/usr/share/wireplumber)

- **wireplumber.conf.d/51-disable-suspension.conf** : garde éveillées **uniquement** les sorties HDMI/DP (`~alsa_output\..*([Hh][Dd][Mm][Ii]).*`, `session.suspend-timeout-seconds = 0`) — les codecs internes/USB gardent le timeout par défaut pour que les laptops puissent les endormir sur batterie ; les receivers AV ne perdent plus le début du son au réveil (Bazzite `8d41621c`, fix #6316/#6383)
- **wireplumber.conf.d/60-dualsense.conf** : `device.profile.priority.rules` sur `device.name = "~alsa_card\\.usb-.*DualSense.*"` pour choisir le profil UCM `Default (Headphones, Headset)` / `Default (Headphones, Mic)` / `Default (Mic, Speaker)` au lieu du profil `Direct` 4 canaux (priorité 2000 contre 200 dans alsa-ucm-conf) — sans lui, la DualSense USB n'expose pas de vrai Speaker/Microphone dans KDE ; + `monitor.alsa.rules` renommant les nœuds USB en `DualSense (USB)` / `DualSense Headset Microphone (USB)` (nœud UCM `Default__Headset__source`) / `DualSense Internal Microphone (USB)` (nœud UCM `Default__Mic__source`) — profils UCM exclusifs, jamais les deux sources UCM à la fois — et `DualShock 4 (USB)` pour la DS4 (`node.description` + `node.nick`) ; la source micro DS4 USB est renommée `DualShock 4 Microphone (USB)` (même règle `alsa_input\.usb-(.*DualShock.*|Sony_Interactive_Entertainment_Wireless_Controller.*)`, validé jack branché 01/01/2027 : port actif `analog-input-headset-mic`). **DS4 USB v2 (054c:09cc) / adaptateur (0ba0)** : la règle DS4 matche désormais `alsa_output\.usb-(.*DualShock.*|Sony_Interactive_Entertainment_Wireless_Controller.*)` (l'ancien `.*DualShock.*` ne matchait pas le `node.name` ALSA qui contient `Wireless_Controller`, donc le libellé n'était jamais appliqué — constaté 01/01/2027) ; `api.alsa.soft-mixer = true` sur `device.name` de la carte DS4 USB (le mixer UAC « PCM » est ignoré par le haut-parleur DS4) ; le sink ALSA natif est marqué `node.virtual = true` + `priority.session = 0` et décrit `DualShock 4 (USB) [natif]` : il reste le master du sink remap de `gablue-ds4usb` mais n'apparaît pas en double dans l'applet. Priorité BT vs USB (câble de charge) portée par le driver (`priority.session=1500` sur le sink/source Bluetooth, contre 1100 pour la carte USB UCM) → `src/dualsense-neo/AGENTS.md`
- **wireplumber.conf.d/62-gablue-dualsense-jack.conf** + `scripts/gablue-dualsense-jack.lua` : bascule **automatique** du profil UCM DualSense USB au branchement/débranchement du casque dans la manette. Le noyau `hid-playstation` route déjà L/R vers le jack, mais WirePlumber gardait le profil mémorisé `Default (Mic, Speaker)` (mono, envoyé sur le seul canal droit de la carte) car `find-stored-profile` passe avant les priorités — un casque branché ne jouait que d'un côté (constaté 31/12/2026). Le script pose `Default (Headphones, Headset)` (ou `Headphones, Mic` sans micro casque) quand `[Out] Headphones` est disponible, revient sur `Default (Headset, Speaker)`/`Default (Mic, Speaker)` au retrait, en `save=false` (le profil mémorisé par l'utilisateur n'est pas écrasé) ; il laisse `Direct`, `pro-audio` et `off` (masquage BT) intacts. Un changement de profil recrée le nœud PipeWire du sink : les lecteurs qui ne survivent pas à la disparition de leur sink (Audacious) s'arrêtent, c'est la conséquence du profil UCM distinct.
- **alsa-ucm2/USB-Audio/Sony/DualSense-PS5-HiFi.conf** (override de `alsa-ucm`) : ajoute `EnableSequence [ cset "name='PCM Playback Volume' 100" ]` aux sections `Speaker` et `Headphones`. Le mixer matériel de la carte revient sinon à **78/100** (~−22 dB) à chaque reconnexion, et le casque reste très faible même à 100 % dans PipeWire (constaté 31/12/2026 : 100 au mixer → volume normal). Recopié en fin de build dans le `Containerfile` après `/ctx/rpm`, qui met à jour `alsa-ucm` et écraserait le fichier déposé par `files/system/all`.
- **wireplumber.conf.d/63-gablue-no-pause-on-sink-removal.conf** : `wireplumber.settings = { linking.pause-playback = false }`. Par défaut WirePlumber envoie une pause MPRIS aux lecteurs liés à un sink retiré ; comme le changement de profil UCM DualSense (casque branché/débranché) détruit et recrée le sink, Audacious et les autres lecteurs s'arrêtaient à chaque bascule (contrepartie : débrancher un casque ne met plus la musique en pause, elle suit la sortie par défaut via `linking.follow-default-target=true`).
- **wireplumber.conf.d/61-gablue-hide-usb-when-bt.conf** + `scripts/gablue-hide-usb-when-bt.lua` : masque la **carte audio USB** d'une manette Sony quand l'audio Bluetooth de **cette même manette** est actif dans PipeWire — DualSense (`dualsense-neo`/`ds-mic`/`ds-mic-headset` → carte USB `054c:0ce6`/`0df2`) et DualShock 4 (`ds4_headphones` → carte USB `054c:05c4`/`09cc`), carte mise sur le profil `off` (sink + micro USB disparaissent des listes KDE/applis). Association par **MAC** : les nœuds BT portent `gablue.controller.mac` (`HID_UNIQ`, posé par `dualsense-neo` et `gablue-ds4bt`) et la carte USB porte la même MAC dans `device.serial` (règle udev `99-gablue-controller-audio.rules` + `/usr/libexec/gablue-usb-mac`, qui lit `HID_UNIQ` du HID Sony USB frère et remplace `ID_SERIAL` ; attend le HID frère jusqu'à 2 s car l'interface audio 1.0 peut être sondée avant la 1.3 ; `ID_ID`/`device.name` inchangés). Deux manettes, une BT + une USB : seule la carte USB de la manette dont l'audio BT est actif est masquée, l'autre carte reste visible avec ses sources. Nœud BT sans MAC ou carte USB sans MAC (ancien device) : ancien comportement global par type. À la disparition des nœuds BT, le script rejoue `select-profile` : le profil préféré revient (`Default (Headphones…)` si jack, sinon `Default (Mic, Speaker)` ; meilleur profil DS4). `save=false` : le profil `off` n'est pas mémorisé dans le state WirePlumber. Manette BT sans service audio actif (option Gablue Manager décochée ou service arrêté) → pas de nœud BT → carte USB visible. Testé 31/12/2026 en drop-in utilisateur (BT actif = `off`, arrêt = profil restauré) et 02/01/2027 en réel avec deux DualSense : 58:10 en BT + D0:BC en USB → carte USB visible avec source `DualSense Internal Microphone (USB)` ; MAC USB forcée à 58:10 → carte `off` masquée.

## tmpfiles.d (/usr/lib/tmpfiles.d)

- **btrfs-reclaim.conf** : `w /sys/fs/btrfs/*/allocation/data/{dynamic,periodic}_reclaim - - - - 1` (Bazzite `06732aa5`, 11/2026) — sans réclamation dynamique, btrfs peut refuser une écriture avec `ENOSPC` alors qu'il reste de l'espace libre. Posé en `tmpfiles.d` et non par une unité : systemd-tmpfiles l'applique à chaque démarrage, quel que soit l'ordre de montage. À retirer quand le kernel active le reclaim par défaut

## Unités systemd système (/usr/lib/systemd/system)

- **bootc-update-ca-trust.service** et **bootc-update-crypto-policies.service** : oneshot `Before=sysinit.target`, `ConditionPathIsMountPoint=/sysroot`, régénèrent le trust store (`update-ca-trust extract`) et le backend crypto (`update-crypto-policies --set "$policy"`) que le merge trois voies de `/etc` peut laisser périmés après une mise à jour d'image (incident eMudhra). Activées explicitement dans `files/scripts/systemd` — les presets ne sont pas évalués au déploiement bootc/ostree. Aligné Aurora `481bdfe7` / bootc base-images MR #663
- **cec-poweroff-tv.service.d/10-timeout.conf** et **cec-active-source.service.d/10-timeout.conf** : les unités `cec-*` viennent de `libcec` sans borne ; drop-ins `TimeoutStartSec` (45 s poweroff, 180 s activation) + `timeout -k 5 30` autour de `cec-client` (Bazzite `f17e16c8`) — un client CEC bloqué ne laisse plus l'unité en `activating` ni l'extinction en attente
- **plymouth-{halt,kexec,poweroff,reboot}.service.d/10-wait-for-sessions.conf** : `After=systemd-user-sessions.service` — la session utilisateur (KWin) libère l'affichage avant que Plymouth ne démarre, sinon le splash d'arrêt ne s'affiche pas (Bazzite `3c1e7667`)

## Configuration d'installation bootc (/usr/lib/bootc)

- **usr/lib/bootc/install/20-gablue.toml** : `root-fs-type = "btrfs"` + `enforce-container-sigpolicy = true` — lus par `bootc install` et la commande kickstart `bootc` d'Anaconda (VMs de test, install depuis l'ISO) ; sans `enforce-container-sigpolicy`, le système installé ne vérifie plus la signature de l'image aux mises à jour (les images Gablue sont signées cosign). Même fix upstream Bazzite (#6084, `20-bazzite.toml`) ; la base Kinoite n'a aucun fichier dans ce dossier (créé par ce COPY)
- **usr/lib/bootc/kargs.d/10-gablue-plymouth.toml** : `kargs = ["quiet rhgb"]` — garantit le splash Plymouth silencieux sur les installations/rebase bootc (Bazzite `aea8385d`, Aurora `571bbd68` ; les ISO Gablue passent déjà les kargs mais pas forcément tout bootc install)

## Exécution des binaires Windows (binfmt_misc)

- **usr/lib/binfmt.d/gablue-windows.conf** : règle binfmt_misc (magic `MZ` → `/usr/bin/gwine`), chargée au boot par `systemd-binfmt.service` (statique, présence du fichier suffit)
- Permet `./jeu.exe` en terminal et le bouton « Exécuter » de Dolphin/KIO pour les `.exe` avec bit `+x` (copies NTFS/exFAT, archives)
- Complément du patch runner `no_exe_executable_bit.mypatch` (dépôt `elgabo86/gwine`) : le wineserver gwine ne pose plus `+x` sur les `.exe`/`.com` créés par les installateurs → KIO les ouvre nativement via Windows.desktop → gwine (icônes + « Ouvrir avec » intacts). KIO ne traite un `.exe` comme binaire natif QUE s'il a `+x` (hardcodé, sans option)

## Session graphique console (/usr/share/wayland-sessions)

- **gablue-gaming.desktop** : la session « Gablue Gaming », choisie dans
  plasmalogin. `Exec` = le même enrobage que Plasma
  (`plasma-dbus-run-session-if-needed`) puis
  `/usr/libexec/gablue-gaming-session`. **`DesktopNames=GablueGaming;KDE`** :
  le premier nom devient `XDG_SESSION_DESKTOP` (c'est ce que lit
  `glauncher::mode` pour savoir qu'il est en console) et la liste complète
  devient `XDG_CURRENT_DESKTOP`, où **« KDE » doit rester** — c'est lui qui
  fait choisir le backend KDE à `xdg-desktop-portal`, donc sans lui plus de
  partage d'écran dans les jeux. `desktop-file-validate` râle sur
  `DesktopNames` (« clé non standard ») : c'est une clé SDDM, Plasma utilise
  la même, l'avertissement est attendu.
- **gablue-gaming-session** : KWin **nu** (`--drm --xwayland`), sans
  plasmashell — ni panneaux, ni notifications, ni Discover. Il **pose le
  drapeau `$XDG_RUNTIME_DIR/gablue/session-console`** : `session-start.sh`, au
  retour vers Plasma, en déduit qu'il faut réarmer l'audio HDMI par un cycle
  `kscreen-doctor --dpms off/on` — en quittant, la console rend l'écran et le
  moniteur perd sa poignée de main audio, le son ne revenant sinon qu'après une
  extinction/rallumage de l'écran (mesuré le 13/12/2026 sur gen1 + AOC 24G2WG3 ;
  mécanique et étendue du correctif → `src/gablue-pad/AGENTS.md`). Garantit
  lui-même les trois variables `XDG_*` (utile lancé depuis un VT, sans
  greeter), démarre `plasma-powerdevil.service` (sans lui, logind applique son
  défaut `HandlePowerKey=poweroff` : le bouton power ÉTEINT la machine au lieu
  de la mettre en veille) **et fait disparaître le pointeur au repos** —
  effet KWin `hidecursor` chargé à chaud (`loadEffect` par D-Bus) **plus**
  `InactivityDuration=3` dans `kwinrc`, posé **avant** le démarrage de KWin.
  Le seul chargement ne suffit pas : l'effet vaut 0 par défaut et lit sa
  config à sa construction, donc il ne masquait qu'à la frappe et un jeu où
  l'on ne touche à rien gardait le pointeur (constaté le 06/12/2026 sur
  dotheroes, Wayland natif — c'est le compositeur qui tient le curseur, pas le
  launcher qui masque le sien depuis `src/cursor.rs`). La valeur d'origine (ou
  l'absence de clé) est rétablie **dès que l'effet est chargé** — la valeur vit
  en mémoire du compositeur — donc `kwinrc` n'est jamais laissé modifié, même
  si la session est tuée au SIGKILL (MODE BUREAU, plantage) : rien ne fuit
  dans la session bureau. Piège vérifié : `org.kde.KWin.reconfigure()` ne
  relit aucune config d'effet, seul `reconfigureEffect` le fait.
  **La veille est désactivée dans tous les cas** (23/11/2026)
  par deux inhibiteurs tenus tant que la session vit : logind
  `idle:handle-lid-switch` (aucune action d'inactivité, rien à la fermeture du
  capot) et `org.freedesktop.ScreenSaver` via `gpad-inhibit` en mode
  `GPAD_INHIBIT_TOUJOURS=1` (ni extinction d'écran, ni verrouillage, ni veille
  automatique côté PowerDevil). On n'inhibe **pas** `sleep` : l'entrée « MISE
  EN VEILLE » du menu Home (`systemctl suspend`) doit rester possible. Il démarre aussi **`gablue-pad.service`** — l'overlay
  manette est `WantedBy=graphical-session.target`, cible que Plasma démarre et
  qu'une session KWin nue ne démarre PAS : sans ça, aucune manette, donc aucun
  menu Home et **aucune sortie propre** de la session. Deux précautions : KWin
  reçoit un **socket au nom fixe** (`--socket gablue-gaming`) et
  l'environnement (`WAYLAND_DISPLAY`, `XDG_*`) est copié dans le gestionnaire
  utilisateur par `systemctl --user set-environment`, sinon l'unité se
  connecterait à un compositeur inexistant (elle n'hérite pas du shell). Le
  démarrage de l'unité attend le socket (30 s au plus, en fond). Il lance
  ensuite KWin avec `--exit-with-session /usr/libexec/gablue-gaming-launcher`,
  **sans `exec`** : le shell survit à KWin pour couvrir la fenêtre entre
  l'écriture de la clé du curseur et le chargement de l'effet (pièges
  HUP/INT/TERM compris, `restaurer_curseur` idempotent) puis relaie son code
  de sortie.
  Le drapeau `$XDG_RUNTIME_DIR/gablue/session-console` posé ici sert aussi à
  `gpad-trigger` pour reconnaître le **mode jeu** : sans manette evdev, il
  lance le scan/appairage Bluetooth automatique (20 s de scan + 5 s de pause,
  overlay `gpad --attente` affichant « Recherche de manette… » → succès) et
  coupe tout dès qu'une manette est connectée ; hors session console (bureau
  Plasma, drapeau absent) aucun scan automatique. Détail et arrêt →
  `src/gablue-pad/AGENTS.md`.
  Jamais `set -e` : un service absent n'est pas une panne de session.
- ~~**gablue-gaming-removable**~~ : **retiré le 24/11/2026**. Ce helper lancé
  par `gablue-gaming-launcher` montait les disques en écriture (contre la
  décision du 23/11 : lecture seule) et, surtout, restait dans le scope de la
  session console après la sortie du launcher : la session ne finissait jamais
  de se fermer (`closing`), le gestionnaire utilisateur survivait avec son
  `WAYLAND_DISPLAY=gablue-gaming`, et l'overlay du bureau pointait sur un
  socket mort. `gablue-disk-automount.service` (unité utilisateur) couvre le
  besoin, en lecture seule.
- **gablue-display** : préférence d'**écran du jeu**, appliquée au démarrage de
  la session console (par `gablue-gaming-launcher`, qui tourne dans KWin donc
  a un compositeur à qui parler). `plasma` (défaut) ne touche à rien : KWin
  applique la disposition enregistrée par Plasma, étendue ou clonée ;
  `clone` réplique l'écran principal sur les autres (`output.<autre>.mirror.<principal>`),
  `primary` éteint les autres (`disable`). Une **seule** invocation atomique de
  `kscreen-doctor` (deux appels laisseraient un état intermédiaire, écran noir
  compris). Principal = priorité la plus basse (1 = principal, 0 = non
  renseignée), sinon premier allumé. Préférence dans
  `~/.config/gablue/gaming.conf` (`display=`), réglée depuis la page Réglages
  du launcher ; `--dry-run` affiche la commande sans rien appliquer.
- **gablue-gaming-launcher** : boucle du launcher. Contrat de sortie : code
  **0 = fin voulue** (KWin s'arrête, retour au greeter), **≠ 0 = plantage** →
  relance après 1 s. En session console le launcher n'expose aucune sortie
  (retour/Échap inertes) : la sortie passe par le menu système de `gpad`
  (Home maintenu). Il honore aussi **une** entrée d'autostart XDG — celle de
  Syncthing — parce qu'une session sans plasmashell ne lance aucun autostart
  et que la synchronisation de dossiers n'a rien à voir avec l'interface : il
  relit `Exec=` telle quelle (une entrée `flatpak run`, cas de SyncThingy,
  démarre donc l'application flatpak sans code spécial), respecte
  `Hidden`/`X-GNOME-Autostart-enabled`/`OnlyShowIn`, retire les codes de champ
  et ne double pas une instance déjà lancée (`flatpak ps`). Il applique aussi
  la préférence d'écran du jeu (`gablue-display`). C'est le bon endroit et non
  `gablue-gaming-session` : ce script tourne **dans** KWin, donc
  `WAYLAND_DISPLAY`, le bus utilisateur et le compositeur existent déjà.
- **gablue-session-mode** : session graphique, **deux niveaux** (27/11/2026).
  La **session par défaut** vit dans `/etc/gablue/session.conf`
  (`[Session] Default=console|bureau|greeter`, `User=`) et ne se règle que par
  `defaut` — c'est ce qu'écrit le dialogue « Session graphique » de Gablue
  Manager. Une **bascule** (`console`, `bureau`, `greeter`, demandée par le
  menu Home de `gpad` ou par `FERMER LA SESSION`) est **ponctuelle** : elle
  change la session maintenant et ne touche pas au défaut ;
  `gablue-session-reset.service` réécrit l'autologin effectif depuis le défaut
  au démarrage suivant (avant plasmalogin). Sans ça, un « mode jeu » d'une
  soirée restait le démarrage de tous les suivants. L'ancien état est **adopté**
  au premier démarrage de cette image (le défaut est repris de l'autologin en
  place), donc personne ne change de session par surprise. `status` (lisible,
  sans privilège), `etat` (`session=`, `autologin=`, `defaut=`,
  `autologin_defaut=` — sortie stable du dialogue, les deux premiers décrivent
  le **prochain** démarrage et peuvent donc montrer une bascule en cours, les
  deux derniers le réglage persistant), `defaut` sans argument (le défaut seul),
  `reset` (root, démarrage). Root via pkexec, autorisé sans mot de passe par
  `60-gablue-session-mode.rules` (groupe wheel, session locale, programme
  exact). Le fichier lu par plasmalogin est
  `/etc/plasmalogin.conf.d/zz-gablue-session.conf` ; le défaut vit **hors** de
  ce dossier et porte `Default=` — deux fichiers `[Autologin]` y seraient lus
  tous les deux. **Aucun autre autologin ne doit exister** —
  `plasma-setup.service` (assistant de premier démarrage de KDE) écrit
  `User=plasma-setup` dans `99-plasma-setup.conf` : en mode « écran de
  connexion » le `zz-` est donc écrit avec `User=` **vide mais présent**, qui
  écrase cette clé. Le retirer (ancien comportement) laissait le wizard
  s'autologiner à la place du greeter (constaté le 25/11/2026). Le paquet et le
  wizard sont **conservés** (premier démarrage d'une installation) : c'est
  `gablue-session-mode` qui impose l'écran de connexion, pas un drapeau posé au
  build (voir `files/scripts/AGENTS.md`). Trois précautions,
  toutes mesurées le 23/11/2026 :
  (1) **redémarrer plasmalogin** plutôt que se déconnecter — il lit
  `[Autologin] Session=` à son démarrage et le garde en mémoire (bug KDE
  522181), donc une déconnexion relance la session précédente ;
  (1bis) **arrêter plasmalogin AVANT que la session ne se termine**, le
  relancer à la fin — jamais `restart` : le plasmalogin vivant réagit à la fin
  de session. Avec `Relogin=true` (valeur d'origine du fichier) il relançait
  aussitôt la session qu'il avait EN MÉMOIRE (bug KDE 522181) : le bureau
  Plasma réapparaissait une seconde avant la session jeu (mesuré le
  25/11/2026 — session créée avec `startplasma-wayland` juste après la fin de
  la précédente, puis tuée par la bascule). Avec `Relogin=false`, il ouvre
  l'**écran de connexion**, dont le serveur d'affichage ne peut pas reprendre
  `/dev/tty1` (sddm#1844) : il sort en 23, systemd le relance en rafale et il
  meurt sur `start-limit-hit`, la bascule finissant **sans aucune session**
  (mesuré le même jour, 14:33). D'où l'ordre du script : `stop` en tête,
  sessions arrêtées, fichier d'autologin écrit, puis `reset-failed` + `start`
  (le compteur de démarrages d'une unité déjà en échec ferait sinon refuser le
  démarrage). `Relogin=false` reste obligatoire : c'est lui qui empêche le
  rejeu de la session mémorisée.
  (2) **arrêter la session sortante avant** — `plasma-kwin_wayland.service` et
  `plasma-plasmashell.service` vivent dans le gestionnaire UTILISATEUR, pas
  dans le scope de session : ils survivent, gardent `org.kde.KWin`, le siège
  DRM et le grab de la manette, et la session suivante se fige (image figée,
  overlay accroché à un compositeur mort, puis session Plasma sans compositeur) ;
  KWin ignore SIGTERM, d'où le SIGKILL explicite ;
  (3) **se détacher** dans une unité transitoire (`systemd-run --collect`) :
  la bascule tue la session qui l'a demandée, un script resté dedans
  s'arrêterait au milieu du chemin ;
  (4) **l'utilisateur demandeur** vient de `PKEXEC_UID` **ou** `SUDO_UID`,
  jamais de `id -u` : lancé par sudo, le script prenait root et écrivait un
  autologin pour root — deux sessions graphiques sur le même siège, et root
  connecté à la place de l'utilisateur ;
  (5) **la sortie se juge sur les processus et leur cgroup**, pas sur l'état de
  l'unité : `MainPID` ne désigne que `kwin_wayland_wrapper` (le compositeur est
  son enfant), `cgroup.procs` est un pseudo-fichier de taille 0 (donc `-s` est
  toujours faux) et « deactivating » n'est pas « arrêté ». Et une session
  laissée en « closing » par `loginctl terminate-session` part au
  `loginctl kill-session -s SIGKILL`.
  Piège transverse, celui qui a rendu la bascule lente puis silencieusement
  inopérante : **aucun préfixe arithmétique dans un chemin** —
  `UID_NUM=10#$(id -u …)` donne la chaîne `10#1000`, donc `/run/user/10#1000`,
  et toutes les commandes `systemctl --user` échouent sans un mot.
  Et **le fichier doit être exécutable** : livré en 644 (comme tous les helpers
  de `files/system/`), il n'était pas dans la liste `chmod +x` de
  `post-install` — `pkexec` répondait `Error executing … Permission denied`
  dans le journal de la session et `MODE JEU` / `MODE BUREAU` **ne faisait
  rien**, en silence (constaté le 25/11/2026, deux appuis tracés dans
  `journalctl`) : tout helper lancé par `pkexec` ou directement doit figurer
  dans cette liste.
  (6) **l'autologin est rattrapé par `gablue-login-guard`** : plasmalogin
  démarre son écran de connexion, puis demande sa fin pour ouvrir la session
  autologin — le serveur d'affichage du greeter (`kwin_wayland`, compte
  `plasmalogin`) ne sort pas quand sa session logind se termine et garde
  `/dev/tty1` : `plasmalogin-helper` boucle alors sur « Failed to take control
  of "/dev/tty1" ("root"): Operation not permitted », écran noir, **aucune
  session** (constaté le 25/11/2026, ~25 tentatives/s, après bascule comme au
  démarrage). C'est le bug amont **sddm#1844** (PR sddm#1969 « if autologin is
  used, avoid starting a display server for the greeter »), non repris par le
  fork : le helper démarre donc le garde en fin de bascule, et le garde achève
  le greeter resté en vie avant de laisser le démon réessayer.
  `FERMER LA SESSION` de `gpad` l'appelle en mode `greeter` **quand un
  autologin est armé**, sinon il garde la déconnexion polie de Plasma.
- **Pas encore là** (lots suivants) : la session « choix » avec compte à
  rebours (autologin retardé sans passer par le greeter), les réglages
  `session`/`autologin`/`delay` de `/etc/gablue/login.conf` et la barre de mise
  à jour du launcher.

## Unités systemd utilisateur (/usr/lib/systemd/user)

Drop-ins dans `*.service.d/`, appliqués à l'échelle du système (priorité plus faible que `~/.config/systemd/user/`, donc un drop-in utilisateur de même nom écrase le nôtre — laisser le même nom de fichier pour que le retrait côté utilisateur soit transparent).

- **plasma-dolphin.service.d/gablue-composefs-fix.conf** : réinjecte `LD_PRELOAD` du composefs-fix quand Dolphin est lancé par activation D-Bus (voir § composefs de `files/scripts/AGENTS.md`)
- **xdg-user-dirs.service.d/10-keep-user-dirs.conf** : `ConditionPathExists=!%h/.config/user-dirs.dirs` — une fois le fichier créé, `xdg-user-dirs-update` ne le réécrit plus. Sans ça, un dossier XDG pointant sur un disque `nofail` monté après la session (`/var/ssdtemp/dl` le 04/12/2026) est vu absent et réaffecté à `$HOME/`
- **gablue-share.service** : démon de partage en **mode permanent** (opt-in, livré désactivé ; réglé depuis Gablue Share ou gablue-manager). Démarre avec la session : pour un poste sans session graphique, `loginctl enable-linger` serait nécessaire — hors périmètre. Contrat → `src/gablue-share/AGENTS.md`
- **dualsense-neo.service** + **dualsense-neo.path** : driver audio DualSense **Bluetooth** (`/usr/bin/dualsense-neo daemon --target auto --no-haptics --buffer-ms 50 --exit-on-disconnect`) — sink `DualSense (Bluetooth)` (haut-parleur interne / jack suivi) et sources `DualSense Internal Microphone (Bluetooth)` (`ds-mic`, toujours présente) + `DualSense Headset Microphone (Bluetooth)` (`ds-mic-headset`, ajoutée/retirée à chaud selon `status.mic` ; anneau PCM par source, source recréée dans la boucle PipeWire sans couper le sink) dans PipeWire ; route micro matérielle `AudioControl` bits 0-1 pilotée par la source capturée (1 interne, 2 casque, 0 auto ; dernier choix si les deux) — `routing_audio(..., mic_select)` ; validé 01/01/2027 (deux sources + noms à chaud). Le service est démarré au branchement par la règle udev `99-gablue-controller-audio.rules` (`SYSTEMD_USER_WANTS` sur `HID_ID=0005:0000054C:00000CE6`) et, si la manette est déjà là au login, par le **path unit** (activé `--global` par `files/scripts/systemd`, `PathExistsGlob=/sys/bus/hid/devices/0005:054C:0CE6.*`, BT uhid seulement — jamais sur un branchement en cours de session : sysfs n'émet pas d'événement inotify, vécu 31/12/2026) ; le service s'arrête seul à la déconnexion (`--exit-on-disconnect`), donc **aucun processus résident sans manette** (`hidraw 0005:054C:0CE6`, règle udev `71-sony-controllers.rules` existante). `--buffer-ms 50` : latence hôte réduite (défaut amont 150), remonter si craquements ; côté manette `AUDIO_BUFFER_DEPTH = 0x40` (~50–75 ms, l'amont `0xFF` tamponnait ~200 ms ; `0x10`/`0x20` sacadaient sur ce lien). Le micro n'est activé que si une application capture et que le bouton mute matériel n'est pas muet (LED du bouton inversée Gablue : allumée = micro actif, éteinte = micro muet) ; le micro BT exige le module kernel patché `hid-playstation` (voir `files/scripts/AGENTS.md` § hid-playstation-kmod) sous peine d'entrées fantômes. Le sink/source sont dans `node.group="pipewire.dummy"` pour que l'applet son de KDE (volume meters 25 Hz) ne détourne pas leur graphe. **Veille Bluetooth** (`--idle-ms`, défaut 2000) : après 2 s sans audio dans le sink, sans haptique et sans capture micro active, le writer cesse tout rapport `0x35` (zéro trafic radio pour un sink inutilisé) ; le sink reste enregistré dans PipeWire et le premier son (ou capture micro) réarme le routage `0x31` et relance le prébuffer. Désactivable depuis Gablue Manager (`~/.config/gablue/dualsense-bt.off`, lu par `ConditionPathExists=!` dans `.path` et `.service`). **Carte USB masquée quand le BT de la même manette est actif** (MAC `gablue.controller.mac` des nœuds BT comparée à `device.serial` de la carte USB) : script WirePlumber `gablue-hide-usb-when-bt.lua` (profil `off` sur `alsa_card.usb-…DualSense…`, source + sink USB retirés des listes), restaure le profil préféré à la disparition des nœuds BT → voir § WirePlumber. Contrat → `src/dualsense-neo/AGENTS.md`
- **ds4bt.service** + **ds4bt.path** : audio **Bluetooth** du DualShock 4 vers son **haut-parleur interne ou son jack 3,5 mm**, suivi à chaud (`/usr/libexec/gablue-ds4bt --exit-on-disconnect`, Python 3 + `libsbc`/`pactl`) — crée le sink `ds4_headphones` décrit **« DualShock 4 (Bluetooth) »** à 32 kHz s16le via le module serveur `module-pipe-sink` de pipewire-pulse (`pactl load-module module-pipe-sink sink_name=ds4_headphones file=/run/user/<uid>/gablue-ds4bt-<uid>.fifo format=s16le rate=32000 channels=2 sink_properties='device.description="DualShock 4 (Bluetooth)" node.virtual="false" device.icon_name="audio-headphones" gablue.controller.mac="<mac>"'` (`node.virtual="false"` : sinon `module-pipe-sink` laisse `node.virtual=true` et l'applet KDE masque le sink quand « Afficher les périphériques virtuels » est décoché, constaté 01/01/2027) — les guillemets simples/doubles imbriqués sont obligatoires sinon le parseur Pulse coupe aux espaces ; remplacé le 01/01/2027 : `parec` apparaissait comme application de capture « parec »/`DualShock 4 (Bluetooth)` dans l'applet KDE, ce sink serveur n'expose **aucun flux client** ; le FIFO est lu en non-bloquant avec select 0,5 s pour surveiller le hidraw au repos ; **`ds4bt.service` a `ReadWritePaths=%t`** car `ProtectHome=read-only` rend aussi `/run/user/<uid>` en lecture seule → sinon `os.unlink`/`os.open` du FIFO échouent en EROFS et le service boucle en `start-limit-hit`, sink absent de l'applet, constaté 01/01/2027), encode en SBC 32 kHz 109 B (joint stereo SNR bitpool 48) et écrit sur le hidraw BT les rapports `0x11` (armement `0xA0`/`0xF3`, LED sysfs préservée, volumes casque bytes 21/22 **ou** haut-parleur byte 24, l'autre sortie muette par volume) et `0x17` (4 trames/16 ms, cible `0x02` haut-parleur ou `0x24` jack). Une seconde poignée hidraw non bloquante lit le statut (rapport `0x11`, octet 32, bit 5 = casque branché) : sans casque → haut-parleur interne avec mix `(L+R)/2` dupliqué sur L/R (le transducteur DS4 ne joue qu'une voie d'un flux stéréo) ; casque → jack stéréo. `.stream` journalise la sortie choisie ; le micro n'est pas géré. Le module est déchargé à la fermeture ; un reste de module ou de nœud `pw-cli` laissé par un daemon tué net est nettoyé au démarrage. Le FIFO ne reçoit rien quand le sink est au repos (timeout 0,5 s : désarmement après `--idle-ms`, surveillance du hidraw) ; il reçoit en direct le mix du sink avec son volume. Constat 01/01/2027 : la capture `parec` précédente avait raté sa cible au démarrage (WirePlumber n'exposait pas encore le moniteur) et captait le moniteur HDMI → son HDMI rejoué sur la DS4, son sortant des deux côtés. Démarré au branchement par la règle udev `99-gablue-controller-audio.rules` (`SYSTEMD_USER_WANTS`) et au login par le path unit activé `--global` (`PathExistsGlob=/sys/bus/hid/devices/0005:054C:05C4.*` et `...09CC.*` ; jamais sur un branchement en cours de session, sysfs sans inotify), service arrêté à la déconnexion ; marqueur `~/.config/gablue/ds4-bt.off` pour la case Gablue Manager. **Veille Bluetooth** (`--idle-ms`, défaut 2000) : après 2 s de silence numérique, envoie un `0x11` de désarmement (`0x00`/`0xF0`, volumes 0) puis **aucune** trame `0x17` tant que le sink est inutilisé (vérifie aussi la disparition du hidraw pendant la pause) ; au premier son non silencieux, réarme (`0xA0`), applique un fondu d'entrée de 8 ms et reprend. `--idle-ms 0` désactive la veille. Pas de micro ; le daemon publie son état audio (`mode` 0xA0/0x00 + volumes casque/haut-parleur) sur le périphérique `/dev/gablue-ds4-audio-<mac>` (misc device 0666 du module `hid-playstation` patché ; l'attribut sysfs initial était root-only 0644 et n'a jamais pu être écrit par le daemon utilisateur — constaté 01/01/2027), que le module réinjecte dans ses propres rapports `0x11` (rumble/LED) avec la cadence 4 ms (`0xC4`) : sinon un rapport kernel au rumble (mode/volumes absents) coupe le flux SBC 0x17 pendant la vibration (constaté 31/12/2026), et sans patch le son disparaît au premier rumble/LED. Volume par défaut du daemon **100 %** (byte 0x4F, plafond matériel du haut-parleur ; le service tournait à 70 %). **USB DS4 v2 (09CC) / adaptateur (0BA0)** : traité par `ds4usb.service` (voir ci-dessous) ; la v1 (05C4) n'a pas d'audio USB. **Carte USB masquée quand l'audio BT DS4 de la même manette est actif** (`ds4_headphones` présent avec `gablue.controller.mac=<mac>` dans `sink_properties`) par le script WirePlumber `gablue-hide-usb-when-bt.lua` ; restaurée quand le sink BT disparaît → voir § WirePlumber. Le processus prend le nom `comm` `gablue-ds4bt` via `prctl(PR_SET_NAME)` (`_set_process_name`) pour être exempté par le gate BPF de `gablue-pad` (comme `dualsense-neo`) pendant que l'overlay coupe les lectures hidraw des manettes (→ `src/gablue-pad/gate/AGENTS.md`). **Conflit SDL2/3 HIDAPI PS4** : SDL ouvre `/dev/hidraw` et envoie ses propres rapports `0x11` de rumble avec `audio_control=0x00`, `valid_flag0=0x03` et volumes à 0, ce qui **désarme le plan audio et coupe le son DS4 BT pendant la vibration** (mesuré 01/01/2027 avec ProjectMidas/GoldenEye .lgp : buffer DS4 à 0 pendant le rumble alors que le daemon écrit toujours toutes les 16 ms ; rapport construit par `HIDAPI_DriverPS4_SendJoystickEffect`). Corrigé globalement par `SDL_JOYSTICK_HIDAPI_PS4=0` dans `/etc/environment.d/99-gablue-controller-audio.conf` : SDL passe par evdev et le rumble passe par `hid-playstation` patché (qui réinjecte l'état audio) ; la variable d'environnement SDL prime sur `SDL_SetHint` du jeu (priorité `SDL_HINT_NORMAL`). La DualSense n'est pas concernée (hint PS5 intact).
- **ds4usb.service** + **ds4usb.path** : audio **USB** du DualShock 4 v2 (054c:09cc) et de l'adaptateur sans fil Sony (054c:0ba0), via `/usr/libexec/gablue-ds4usb --exit-on-disconnect` (Python 3 + `pactl`, aucun build). La carte `snd-usb-audio` DS4 démarre sur la route USB 0 = **jack casque seul** (muette sans casque) et le haut-parleur interne ne joue que le **canal droit** du flux USB ; le mixer UAC `PCM` est ignoré par le haut-parleur (volume = byte 22 du rapport HID `0x05`). Le daemon envoie le feature report HID `0xE0 0x00 0x03` (route haut-parleur ; `0x00` si casque, suivi par le bit 5 de l'octet 30 du rapport d'entrée USB `0x01`) et le rapport USB `0x05` (`valid_flag0=0xB0` = volumes casque gauche/droit + haut-parleur valides, bytes 19/20/22 `0x4F`, byte 23 config `0x85`) ; il expose un sink `module-remap-sink` `ds4_usb` décrit **« DualShock 4 (USB) »** (`node.virtual="false"`, `priority.session=1600`) : `channels=1` `channel_map=mono` `master_channel_map=front-right` sans casque (mix mono du flux stéréo envoyé au canal droit), stéréo FL/FR avec casque ; le volume est logiciel (l'applet KDE agit sur ce sink) et le flux de sortie du remap (`output.ds4_usb`) est démuté au démarrage (stream-restore a pu le mémoriser mute). Suivi du jack validé en réel (01/01/2027) : jack branché → rapport d'entrée lu `status[30]` bit 5 levé, route `0x00` envoyée, sink remap rechargé en stéréo 2 canaux FL/FR, source micro active `analog-input-headset-mic` ; jack débranché → route `0x03`, remap mono canal droit. Bascule jack/haut-parleur et volume KDE validés à l'oreille. Le daemon force le master natif à 100 % et le mixer ALSA `PCM` à 0 dB (`set_full_volume`, car `api.alsa.soft-mixer=true` applique le volume du natif en logiciel et le mixer UAC restait à 49 % / -16 dB → casque et haut-parleur très faibles) ; il ne déplace jamais son propre flux interne `output.ds4_usb` (sinon le remap sort vers lui-même et WirePlumber le relance sur la carte Ryzen → silence total, corrigé 01/01/2027). Le daemon bascule le défaut du sink natif vers `ds4_usb` et déplace les flux ; il unload le module remap à la fermeture et nettoie un `module-remap-sink` ds4_usb resté d'un daemon tué net. Le sink ALSA natif est masqué par `60-dualsense.conf` (`node.virtual=true`, `DualShock 4 (USB) [natif]`). Déclenché au branchement par la règle udev `99-gablue-controller-audio.rules` (`HID_ID=0003:0000054C:000009CC`/`00000BA0`, `SYSTEMD_USER_WANTS`) et au login par `ds4usb.path` activé `--global` (`PathExistsGlob=/sys/bus/hid/devices/0003:054C:09CC.*` et `0BA0.*`) ; service arrêté à la déconnexion. `comm` `gablue-ds4usb` exempté du gate BPF de `gablue-pad` (→ `src/gablue-pad/gate/AGENTS.md`). Constat 01/01/2027 : sans route `0xE0`, aucun son sur le haut-parleur USB ; le nom « DualShock 4 (USB) » n'était pas appliqué (règle WirePlumber qui ne matchait pas `Wireless_Controller`) ; en natif le curseur KDE n'agissait pas (mixer UAC ignoré) et le canal gauche manquait.
- **ds5usb.service** + **ds5usb.path** : micros **USB** de la DualSense (054c:0ce6/0df2), via `/usr/libexec/gablue-ds5usb --exit-on-disconnect` (Python 3 + `pactl`, aucun build). Le profil UCM `Default (Headphones, Headset)` n'expose qu'une source brute « DualSense Headset Microphone (USB) » ; quand le casque micro est détecté (source UCM `Default__Headset__source` présente), le daemon crée en plus une source `module-remap-source` `dualsense_usb_internal_mic` décrite **« DualSense Internal Microphone (USB) »** (mono, master = source ALSA brute, canal gauche) : les deux micros sont alors sélectionnables dans Plasma. Il surveille la source par défaut (`pactl get-default-source`) et les captures actives (`pactl list source-outputs`, flux interne du remap exclu par son Owner Module) puis envoie le rapport HID de sortie **0x02** : **48 octets** en fil pour la DualSense (payload 47 o ; 64 o pour l'Edge DF2), `valid_flag0=0xC0` (`AllowAudioControl|AllowMicVolume`), `mic_volume=0x40` (64 = 100 %), `audio_control` = chemin de sortie courant (0x00 casque, 0x30 haut-parleur, d'après le profil UCM actif) | route micro (**1 interne**, **2 casque**, 0 auto, **3 désactivé**). Le canal hidraw est validé par un effet visible (lightbar rouge) et la route par enregistrement alterné 3 s interne/casque (01/01/2027 : alternance nette sur le micro interne). **Bouton micro** : le daemon lit le rapport d'entrée USB `0x01` (64 o : octet brut 54 = `status[1]`, bit 2 `0x04` = micro muet) ; LED éteinte → route **désactivé (3)** + `mic_volume=0` (coupe aussi le micro du casque), LED allumée → route choisie + volume 64 (validé 01/01/2027 : logs `interne`, `désactivé [bouton micro éteint]`, retour `interne`). Les deux sources restent deux vues du même flux ALSA : les deux vu-mètres de Plasma réagissent au micro actif (seule la route matérielle change le micro capté). Le daemon décharge le remap au retrait du casque micro ou à la déconnexion et remet la route auto. Déclenché au branchement par la règle udev `99-gablue-controller-audio.rules` (`HID_ID=0003:0000054C:00000CE6`/`00000DF2`, `SYSTEMD_USER_WANTS`) et au login par `ds5usb.path` activé `--global` (`PathExistsGlob=/sys/bus/hid/devices/0003:054C:0CE6.*` et `0DF2.*`) ; `comm` `gablue-ds5usb` exempté du gate BPF (→ `src/gablue-pad/gate/AGENTS.md`). Sans micro casque, le daemon réévalue aussi le chemin de sortie toutes les 1 s (`RESEND_S`) et renvoie `AudioControl` quand le profil UCM change (carte masquée `off` → `Speaker`) : un `audio_control=0x03` (chemin casque) envoyé pendant que la carte était masquée laissait sinon le haut-parleur USB muet après restauration (constaté 02/01/2027).
- **gablue-pad-gate.service** (système) : démon du **gate BPF** de l'overlay manette, lancé en root au boot (`/usr/libexec/gablue-pad/gpad-gate --socket /run/gablue-pad/gate.sock --timeout 0`, `RuntimeDirectory=gablue-pad`). Le programme BPF est chargé une fois et **attaché seulement entre `open` et `close`** : hors menu, aucun hook dans le noyau. Les cibles (`target`/`clear`) sont posées par l'utilisateur à chaque ouverture, donc un démon qui vit depuis le boot ne garde aucun `dev_t` périmé après une reconnexion. Contrat → `src/gablue-pad/gate/AGENTS.md`
- **gablue-pad-usb.service** (système, oneshot, aussi activé au boot `WantedBy=multi-user.target` après `bluetooth.service`) + **gablue-pad-usb.timer** (30 s) + règle `99-gablue-pad-usb.rules` : re-probe le HID USB d'une manette Sony resté **sans driver** après un refus « Duplicate device » (même MAC déjà en Bluetooth), qui sinon ne revient jamais — même câble rebranché — sans redémarrage. Au boot, rejoue aussi **une fois par démarrage** (marqueur `/run/gablue-pad/udev-rejoue`) l'événement udev des hidraw Sony USB pour le cable pairing d'une manette branchée avant le démarrage (dont l'`add` est passé avant que `bluetoothd` n'écoute le moniteur `sixaxis`), dès que `bluetoothctl list` voit un adaptateur. Ne touche jamais à une manette Bluetooth (le câble ne fait que charger dans ce cas). Le même helper porte l'option système `on|off|status` « Appairer les manettes au branchement USB » (`/etc/gablue/pad-usb.conf`, via `sudo -n`), qui pilote le cable pairing DualSense/DS4 du **BlueZ patché Gablue** (`/usr/libexec/bluetooth/bluetoothd` remplacé par l'étape `bluez-build`, sans redémarrage de `bluetooth.service`, autorisation sans agent KDE). Aucun démon. Contrat et vécu → `src/gablue-pad/AGENTS.md` ; build du BlueZ patché → `files/scripts/AGENTS.md`
- **gablue-pad.service** : overlay manette de la session (`ExecStart=/usr/bin/gpad-trigger /usr/bin/gpad`, `Restart=always`/`RestartSec=1`, `After=` + `PartOf=graphical-session.target`, `StartLimitIntervalSec=0`) ; l'unité exporte tous les chemins (`RECORDER`, `SCRIPTS`, `KWIN_SCRIPTS`, `GPAD_GATE`…), le banc les déduit du binaire. **Activée pour tous les comptes** (`systemctl --global enable` dans `files/scripts/systemd`) ; `gablue-pad off` la neutralise par **masque utilisateur** et les trois options (`menu`, `shortcuts`, `inhibit`) se coupent séparément, à chaud (SIGHUP). **Mode jeu** : sans manette, `gpad-trigger` lance le scan Bluetooth automatique (`gpad --bt-scan --auto` + `gpad --attente`, scans de 20 s / pause 5 s, arrêt dès qu'une manette revient) ; en bureau aucun scan auto (seul le menu système `RECHERCHER UNE MANETTE` ou l'écran Manettes de glauncher le déclenche). Contrat → `src/gablue-pad/AGENTS.md`.
  **Au login Plasma**, `etc/xdg/autostart/gablue-pad.desktop` →
  `/usr/libexec/gablue-pad/session-start.sh` la **redémarre** (attente du socket Wayland importé dans le gestionnaire, puis `restart` — jamais `start` : revenue de la session console, elle est déjà active avec l'ancien `WAYLAND_DISPLAY`). Contrat → `src/gablue-pad/AGENTS.md`
- **gablue-login-guard.service** (système, oneshot, `After=plasmalogin.service`,
  `WantedBy=graphical.target`, `TimeoutStartSec=240`) : `/usr/libexec/gablue-login-guard`
  au démarrage **et** depuis `gablue-session-mode` après chaque redémarrage du
  gestionnaire de connexion. Sans autologin armé il ne fait **rien** ; avec, il
  attend la session du compte visé et, si elle ne vient pas, achève l'écran de
  connexion resté en vie (**SIGKILL du seul compte `plasmalogin`**, jamais
  celui de l'utilisateur) puis laisse plasmalogin réessayer, avec un
  redémarrage du démon en dernier recours. Raison et vécu : bug amont
  **sddm#1844**, bullets `gablue-session-mode` ci-dessus.
- **gablue-session-reset.service** (système, oneshot, `DefaultDependencies=no`,
  `After=local-fs.target`, `Before=plasmalogin.service`,
  `WantedBy=multi-user.target`) : `gablue-session-mode reset` — réécrit
  l'autologin effectif depuis `/etc/gablue/session.conf` **avant** que
  plasmalogin ne le lise, donc une bascule (`MODE JEU` / `MODE BUREAU`,
  `FERMER LA SESSION`) ne survit pas au redémarrage. Ne bascule rien, ne
  redémarre rien. `DefaultDependencies=no` sert uniquement à passer avant
  plasmalogin, qui n'est pas un service d'early boot.
- **gablue-pad-wake.service** (système, oneshot) : déclare les manettes
  Bluetooth appariées comme sources de réveil (`bluetoothctl wake <mac> on`),
  filtrées sur `Icon: input-gaming` — un téléphone ou un casque apparié ne doit
  pas sortir la machine de veille. Jouée au boot **et** relancée par la règle
  udev à chaque manette qui se connecte (`ENV{ID_INPUT_JOYSTICK}=="1"`, donc
  toutes les manettes : DualShock/DualSense, Xbox, Switch Pro), ce qui couvre
  un appairage fait en session. BlueZ garde `WakeAllowed=true` dans l'info de
  l'appareil, donc le réglage survit au redémarrage mais pas à un nouvel
  appairage, d'où les deux points de passage.
- **Réveil par Home** (`/usr/lib/udev/rules.d/99-bt-wake.rules`) : deux moitiés,
  mesurées le 23/11/2026 sur un ASUS USB-BT500 (`0bda:b85b`).
  (1) `ATTR{power/wakeup}="enabled"` sur la clé (classe USB `e0`, donc toute
  clé Bluetooth) : sans ça la connexion entrante de la manette s'arrête au
  contrôleur et la machine ne bouge pas, même avec `WakeAllowed` posé ;
  (2) la règle `input` qui déclenche l'unité. Vérifié : DS4 appariée, réveil
  **6 s** après `rtcwake` avec le récepteur Logitech mis hors réveil — seule la
  manette pouvait réveiller, et elle se reconnecte ensuite toute seule (plus
  besoin de la rallumer après une veille). Contrepartie assumée : tout appareil
  Bluetooth apparié qui se reconnecte peut réveiller la machine (le réveil USB
  part avant le filtrage de BlueZ), donc retirer de BlueZ les appareils non
  voulus. BlueZ journalise `Controller resume with wake event 0x0` (« source
  non Bluetooth ») **même quand c'est la manette** — le dongle ne remonte pas
  d'événement HCI de réveil, ne pas s'y fier pour diagnostiquer.
- **gablue-disk-automount.service** : montage **lecture seule** des disques
  externes de la session jeu (`/usr/libexec/gablue-disk-automount`, démarré par
  `gablue-gaming-session` avec `restart`, jamais activé par défaut). En console
  il n'y a pas de plasmashell, donc personne ne demande à udisks de monter un
  disque branché : le service le fait pour l'utilisateur, ce qui donne **le même
  point de montage que Plasma** (`/run/media/<utilisateur>/<libellé>`) et les
  mêmes droits ; un disque que Plasma a déjà monté (bascule de session) n'est
  pas touché, et il n'est jamais démonté par nous. Filtre bus : `ID_USB_DRIVER`
  ou `ID_BUS=usb|mmc` — `ID_BUS` seul ne suffit pas, un boîtier USB-SATA (le T5,
  constaté le 23/11/2026) présente ses disques en `ata`. Deux garde-fous sur le
  chemin, qui est écrit dans `config.toml` : après un montage le point obtenu
  est comparé à celui que Plasma aurait pris (écart journalisé), et après un
  retrait le service vérifie qu'aucun montage mort ne reste dans `/run/media`
  (périphérique disparu = montage mort, udisks le démonte ; sinon le disque
  reprendrait un autre nom au rebranchement, donc un autre chemin). **Démontage
  en quittant la session** : `gablue-session-mode` arrête le service avant de
  tuer la session (le disque ne doit pas rester en lecture seule dans la
  session bureau), et le service s'arrête seul si la session « jeu » disparaît
  (`loginctl`). `udevadm monitor` tourne dans un **tube nommé** (pas un
  `| while`) : la boucle reste dans le shell principal et le moniteur est tué à
  la sortie — un `udevadm` orphelin garde le tube ouvert et fige l'appelant
  (constaté au banc). Testé au banc le 23/11/2026 (montage/parcours d'un
  évènement udev factice/démontage, guetteur de session) ; le branchement réel
  en session console reste à vérifier.
- **Nettoyage des montages morts** (`/usr/lib/udev/rules.d/99-gablue-stale-media.rules`
  + `gablue-clean-stale-media.service` + `/usr/libexec/gablue-clean-stale-media`) :
  sur `remove` de tout périphérique bloc et sur `add` d'un système de fichiers,
  la règle udev lance `RUN+="/usr/bin/systemctl start gablue-clean-stale-media.service"`
  (synchrone), dont le helper root parcourt `/run/media/*/*` et, si la source
  est `missing disk` ou un `/dev/...` absent, fait `umount -l` puis `rmdir` du
  dossier vide avec quelques essais (jamais de `rm -rf`). Sans lui, un montage
  encore occupé (processus dont le cwd ou un fichier ouvert vit dessus) survit
  à l'arrachage du disque — udisks ne peut pas le démonter et l'utilisateur non
  plus — puis le même disque revient avec un nom suffixé (`t51` au lieu de
  `t5`, constaté le 22/12/2026 sur le T5 au câble abîmé), donc un autre chemin
  que celui de `config.toml`. Deux pièges vécus, ne pas les refaire :
  (1) **jamais le helper en `RUN+=` direct** — systemd-udevd a
  `PrivateMounts=yes`, donc `umount -l` s'exécute dans un namespace privé et ne
  détache rien de l'hôte (première version du 22/12/2026 : « démontage
  impossible » en boucle, constaté le 27/12/2026) ; passer par `systemctl`
  (PID1) fait tourner le service dans le namespace de l'hôte ;
  (2) **jamais `SYSTEMD_WANTS` pour le `remove`** — systemd n'applique les
  Wants d'un périphérique qu'à son activation, donc le service ne démarre
  jamais quand on arrache le disque (constaté le 29/12/2026 : arrachage à
  17:53 sans service, `t5` resté mort ; rebranchement à 22:53 déclenché par
  `add`, service lancé trop tard en parallèle d'udisks → montage en `t51`, et
  `rmdir` EBUSY dans la même milliseconde → désormais quelques essais, et
  `DefaultDependencies=no` pour ne pas bloquer udev sur `basic.target` au
  démarrage). Complète `gablue-disk-automount` (session jeu, où `udisksctl
  unmount` ne peut rien contre une source disparue) et `clean-media` (manuel,
  dossiers vides). Testé au banc le 22/12/2026 dans un namespace de montage
  (bind mount `/dev/sdc1` sain laissé intact, puis source masquée → montage
  détaché et dossier retiré) et le 27/12/2026 en service système transient
  (`systemd-run`, namespace de l'hôte) sur le vrai montage mort `t5` — le
  déclenchement udev réel au débranchement reste à vérifier.
- **gshine.service** : streaming de jeux local dans le navigateur (`ExecStart=/usr/bin/gshine --bind 0.0.0.0 --tls`, `Restart=on-failure`, `WantedBy=default.target`, `Wants=pipewire.service pipewire-pulse.service wireplumber.service`). **Livré désactivé** (opt-in) ; activé par `/usr/bin/gablue-gshine enable` (`ujust gshine-enable/disable` ou case Gshine de Gablue Manager) qui ajoute le compte au groupe `input` (via `/usr/libexec/gablue-gshine input` en NOPASSWD, effectif au redémarrage), active `loginctl enable-linger` et fait `systemctl --user enable --now gshine.service` ; un Gshine lancé à la main est arrêté proprement avant. `disable` fait `disable --now` et laisse le linger (d'autres services utilisateur peuvent en dépendre). `status` sort 0 si l'unité est activée, **en cours** et le linger actif (pas d'état « activé mais arrêté » : `enable` lance toujours, `disable` arrête, et un service activé arrêté est relancé par le prochain `enable`). Contrat → `src/gshine/AGENTS.md`
- **opencode.service** : serveur de fond OpenCode (sessions et automatisations). **Livré désactivé** (opt-in) ; `ExecStart=/usr/bin/gablue-opencode serve`, `Restart=on-failure`, `RestartPreventExitStatus=SIGTERM`, `WantedBy=default.target` — le serveur de fond porte toutes les sessions CLI/desktop, donc activé au boot par `/usr/bin/gablue-opencode enable` (`ujust opencode-enable/disable` ou case OpenCode de Gablue Manager) avec `loginctl enable-linger` + `systemctl --user enable`, lancé seulement si aucun serveur ne tourne déjà (`opencode service status`) ; une instance détachée (TUI/CLI) n'est jamais tuée par un `enable`. `serve` s'arrête proprement (code 0) si un serveur compatible tourne déjà, sinon `exec opencode serve --service` ; `RestartPreventExitStatus=SIGTERM` empêche la relance quand `opencode service stop` ou un remplacement de service l'arrête (sinon boucle sur le port). `disable` désactive l'unité **sans** couper la session en cours (arrêt au reboot ou par `opencode service stop`) ; `status` sort 0 si l'unité est activée et le linger actif. `opencode2-install` redémarre par `systemctl --user restart opencode.service` quand l'unité est active (sinon `opencode service restart`). `gablue-manager` affiche l'état dans le récap « Services » de « Matériel et système »
- **gablue-login-theme.service** et **gablue-login-greeter.service** (utilisateur, greeter seulement) : l'écran de connexion — `login-bridge.sh theme` écrit le `kdeglobals` du compte `plasmalogin` **avant** `plasma-login-kwin_wayland.service` (qui le lit à son démarrage), puis `login-bridge.sh pad` ouvre le pointeur manette et le clavier visuel **au premier mouvement** d'une manette (jamais au simple branchement). Les deux sont `WantedBy=plasma-login-wayland.target` (cible qui n'existe que dans la session de `plasmalogin`), réglées par `/etc/gablue/login.conf` (`pad`, `dark`), écrites par `/usr/libexec/gablue-login` et exposées par le dialogue « Écran de connexion… » de Gablue Manager. Contrat → `src/gablue-pad/AGENTS.md`

## Scripts utilisateur (/usr/bin)

- `gablue-apk-installer` : installateur APK par glisser-déposer — le code vit dans `src/gablue-apk-installer/` (paquet `gablue_apk_installer`, installé en `/usr/lib/gablue-apk-installer/` par `files/scripts/build-apk-installer`) ; contrat complet → `src/gablue-apk-installer/AGENTS.md`
- `retroplayer` : GUI Rust (egui, Wayland natif) — lecteur de bandes-son console,
  binaire et `libretrozxtune.so` copiés depuis l'image OCI
  `ghcr.io/elgabo86/retroplayer` (dépôt séparé `elgabo86/retroplayer`, digest
  épinglé dans `Containerfile-gablue`) ; `.desktop` + icône
  `hicolor/scalable/apps/retroplayer.svg` (app_id et `StartupWMClass` doivent
  rester `retroplayer`, sinon KWin affiche l'icône générique)
- `gshine` : serveur Rust de streaming de jeux local dans le navigateur
  (gamescope headless + PipeWire/H.264 VAAPI/Opus + WebSocket/WebCodecs,
  manettes virtuelles uinput, tunnel Cloudflare à la demande, tray ksni),
  compilé depuis `src/gshine/` (étape `gshine-build`) ; assets web et
  `tunnel.sh` dans `/usr/share/gshine/`, icône embarquée dans le binaire et
  icônes hicolor `apps/gshine.*`. `.desktop`
  `usr/share/applications/gshine.desktop` : `Exec=gshine --bind 0.0.0.0 --tls`
  (tout en HTTPS : local + LAN + Tailscale ; le tray ouvre le lien courant).
  Contrat → `src/gshine/AGENTS.md`
- Scripts gaming : `azahar-install`, `eden-install`, `esde-install`, `lichii-install`, `xenia-install` — **sauf `esde-install`, ce sont des coquilles** de `/usr/libexec/gablue-apps` (voir « Moteur d'installation des AppImages »)
- Scripts utilitaires : `dlv`, `dlcover`, `tvqt`, `ventoy`, `wallpaper-import`, `clean-media`
- `ssh-key-add` : ajoute la clé publique à un serveur (crée `~/.ssh/id_ed25519` ed25519 sans passphrase si absente, `ssh-copy-id`, vérifie la connexion sans mot de passe). Port custom : `-p/--port N`, `user@hôte:N`, IPv6 `[adresse]:N` (sans crochets dans la cible finale) ; `-p` + `:port` = erreur ; sans argument → invite la cible. Script stocké 644, `+x` posé par post-install (convention repo)
- `gremote` : bureau Plasma distant d'un poste Gablue, **flux WebSocket tunnelisé en SSH** — sans RDP (KRdp/sdl-freerdp retirés le 29/12/2026 ; historique détaillé RDP/KRdp dans `git log -p` avant ce commit). Serveur `gremote-streamd` (screencast KWin `zkde_screencast_unstable_v1.stream_output`, repli `stream_virtual_output`, entrée `org_kde_kwin_fake_input`, H.264 VAAPI + Opus sur `/ws?token=` lié à `127.0.0.1`, jeton éphémère en temps constant, audio du moniteur du sink par défaut, presse-papiers texte bidirectionnel `wl-paste`/`wl-copy` plafonné 256 Ko, resize virtuel `kscreen-doctor`) + client natif `gremote-client` (winit/softbuffer, décodage GStreamer `avdec_h264` par défaut, audio Opus→`pacat`/`pw-cat`, clavier/souris, resize de la sortie virtuelle) ; cœur de streaming partagé avec Gshine (`src/gshine/core`, détail → `src/gshine/AGENTS.md`). **Port SSH** : `-p/--port N` ou suffixe `hôte:port` (`[ipv6]:port`), comme `ssh-key-add` ; un port explicite n'est transmis à `ssh` que s'il a été fourni — un `-p 22` écraserait un `Port` de `~/.ssh/config` ; cible sans `@` → utilisateur local. **Ports** : le serveur écoute sur `127.0.0.1` au port dérivé du nom de compte (`3400 + hash % 200`, même calcul des deux côtés, surcharge `GREMOTE_STREAM_REMOTE_PORT`) ; le client prend le premier port local libre à partir de 13389 (`--tunnel-port`) et ne fait qu'un `ssh -L 127.0.0.1:LOCAL:127.0.0.1:DISTANT`, jeton de session tiré au hasard sur stdin (jamais en argv, transmis à `gremote-streamd --token-stdin` et à `gremote-client --token-stdin`). Poignée de main : le serveur écrit `GREMOTE-STREAM-READY <port> <physical|virtual> <L>x<H>` sur stdout quand le screencast est prêt et le WS lié ; le client attend cette ligne (un `-L` accepte la connexion TCP locale même quand le distant refuse, un test de port ne prouve rien). **Type de session** : VIRTUELLE = session hors écran créée par gremote, reconnue à sa sortie KWin `Virtual-N` (le socket `gremote-session` de l'ancienne conception reste accepté pour un hôte antérieur) ; PHYSIQUE = tout le reste ; aucune sortie du tout (moniteur éteint/débranché) → `--force-virtual` (taille de `remembered_geometry` dans `kwinoutputconfig.json`, 1920x1080 pour une session virtuelle sans écran physique). Session virtuelle : la sortie suit la fenêtre (resize client débouncé 250 ms → `kscreen-doctor`, le serveur recrée le pipeline d'encodage car changer les caps de `scalecaps` fige `pipewiresrc` de KWin) ; physique : résolution fixe, mise à l'échelle par le client (letterbox). Écran physique disparu en cours de session : KWin ferme le flux, `gremote-streamd` crée une sortie virtuelle à la taille courante et envoie `{t:"kind",kind:"virtual"}`, le client reprend le resize ; au nettoyage, `gremote` retire les entrées `Virtual-*` de `kwinoutputconfig.json` (`forget_virtual_outputs`, attente bornée ~1 s). **Vidéo** : 60 i/s max par défaut même sur écran 120/144 Hz (`fps_cap` + sonde temporelle PTS de `gst_helper.py`) ; `--quality N` 0-100 (défaut 75 → 12 Mbit/s, inchangé) ; gremote reste en **CBR** inchangé (VBR écarté après test réel gen1 : 797 vs 1225 kbit/s et qualité perçue moindre ; `max-qp` écarté aussi : sous CBR il fait osciller le quantizer et scintiller le fond statique après fermeture de fenêtre, YAVG 13,3/15,1 mesuré sur 3 images) et force une image clé IDR immédiate sur changement sec détecté dans la sonde de luminance de `gst_helper.py` (`argv[7]=1`, gremote seulement ; Gshine/mode Auto garde son CBR adaptatif). **Curseur distant (TK-24)** : screencast KWin en `Pointer::Metadata` (jamais `Embedded`) ; KWin n'ayant qu'un consommateur utile du nœud screencast (un second flux affame la vidéo), la métadonnée `SPA_META_Cursor` (bitmap RGBA + hotspot, max 384×384) est lue dans le pipeline `pipewiresrc` par le crochet LD_PRELOAD `libgremote-cursor-hook.so` (`/usr/lib64/`, construit par `gshine-build`) et transmis par tube Unix ; diffusion `{t:"cursor", id, width, height, hotx, hoty, rgba}` au seul changement de forme (empreinte du bitmap ; `spa_meta_cursor.id` KWin constant = 1 inutilisé), `{t:"cursor",hidden:true}` si curseur invisible (`id=0`) ; client natif (X11 `CustomCursor`, Wayland greffe `wl_pointer`/`wl_shm` sur la connexion winit) et page d'assistance (`canvas.style.cursor`, `"none"` si caché) appliquent la forme, curseur local conservé/net par défaut (`--local-cursor`/`--hide-local-cursor` inchangés). **Audio** : Opus dans le même WebSocket (plus de tunnel Pulse `-R` ni de puits `gremote-*` créés par gremote ; les puits tunnel orphelins d'une ancienne session sont retirés au démarrage du serveur) ; `--no-audio` coupe capture et envoi, le poste distant joue en local ; `--no-clipboard` coupe la synchro presse-papiers. **Sortie** : fermer la fenêtre du client sort en 0 ; incident réseau/serveur → code non nul (journal du serveur en queue). Un second `gremote` sur le même compte remplace le serveur précédent (tue `gremote-streamd` du compte, ouverture volontairement exclusive). Si la session SSH meurt (reparentage PID 1, `ssh_session_gone`), le `--serve` se nettoie tout seul. `GREMOTE_REMOTE_BIN`, `GREMOTE_STREAMD_BIN`, `GREMOTE_CLIENT_BIN` surchargent les binaires pour les bancs avant déploiement de l'image. **Assistance à la demande (TK-17)** : `gablue-manager --assistance` (menu **Configuration ▸ Lancer l'assistance à distance…** du poste local et entrée `.desktop` `gablue-assistance.desktop` ; plus d'entrée dans le tray) ouvre directement la fenêtre d'assistance (choix du relais, sans popup d'avertissement) et lance `gremote --serve --assistance` sur `127.0.0.1` (ou l'adresse Tailscale/LAN en repli) et un tunnel Cloudflare quick éphémère si `cloudflared` est présent (mêmes recherches que Gshine : `CLOUDFLARED_BIN`, `~/.cache/opencode/cloudflared-linux-amd64`, `~/.local/bin/cloudflared`, PATH ; aucun service permanent, rien ne tourne avant l'action ni après l'arrêt). Le lien `https://<aléatoire>.trycloudflare.com/?token=<jeton à usage unique>` (liens directs LAN/Tailscale en `https://<ip>:<port>/?token=…` avec certificat auto-signé, `GREMOTE_ASSISTANCE_TLS=1` / `--tls` : WebCodecs exige un contexte sécurisé, HTTPS ou localhost, sinon Zen/Firefox et Chromium masquent `VideoDecoder`) mène à la page Gshine d'assistance servie par `gremote-streamd --assistance` : aucune capture PipeWire/KWin ni aucun flux avant **Accepter** dans la boîte modale locale (heure, tronçon du jeton, mention Cloudflare, refus par défaut à 45 s ; une seule demande en attente ; refus/expiration invalident le lien et l'utilisateur distant voit « Demande refusée » ; jeton consommé à l'acceptation, reconnexion refusée). Notifications KDE (urgence critique avec son et action **Arrêter** pour demande/acceptation, refus/expiration/fin aussi), bandeau permanent « Assistance en cours — écran contrôlé » + bouton **Arrêter** sur chaque sortie, arrêt d'urgence physique **Ctrl+Alt+Shift+Fin** lu sur l'evdev réel (`/dev/input/event*`, combo jamais transmis via le navigateur), perte de l'utilisateur distant → fin immédiate ; arrêt (bouton, tray, notification, combo, fermeture, expiration 45 min) tue serveur/tunnel/session virtuelle et retire l'état partagé (`sessions.py`, kind `assistance`, role `entrant`) ; événements journalisés dans `$XDG_STATE_HOME/gablue-manager/assistance.log` (0600) sans jeton en clair. Mode **bureau Plasma** : sans affichage `--assistance` refuse de démarrer (pas de bandeau ni tray en session console/jeu sans Plasma). Page et protocole détaillés → `src/gshine/AGENTS.md`, contrôleur/UI → `src/gablue-manager/AGENTS.md`. **Transfert de fichiers (TK-19)** : `gremote-streamd` expose un canal HTTP séparé du WebSocket (`/api/files/check`, `/api/files/upload`, `/api/files/download`, `/api/files/clipboard`, en-tête `X-Gremote-Xfer` avec le jeton remis dans `hello`) : dépôt distant dans `~/Téléchargements` (sinon `~/Downloads`, sinon `$XDG_RUNTIME_DIR/gremote-files`), noms/chemins assainis (aucune traversée, aucun lien symbolique écrasé), plafonds 2 Gio par fichier / 4 Gio par session, fichier temporaire supprimé si annulation, écrasement seulement après confirmation (`overwrite=1`), chemins collés dans le presse-papiers distant en `text/uri-list` (collage Dolphin) ; côté client natif Wayland, dépôt de fichiers/dossiers sur la fenêtre via `wl_data_device` greffé sur la connexion de winit (pas de forçage X11 ; X11 garde `DroppedFile`), barre de progression, `Échap` pour annuler, `Ctrl+Maj+D` pour télécharger un `file://`/chemin copié dans le presse-papiers distant, notification `notify-send`, confirmation d'écrasement `kdialog` ; la page d'assistance accepte le dépôt de fichiers et un bouton **Télécharger…** avec progression/annulation. **Machinerie de session conservée** (ne pas la remplacer) : `--serve` démarre `gremote-session@<utilisateur>.service` s'il n'y a aucune session graphique pour le compte (unité système, `PAMName=login`, KWin `--virtual --no-lockscreen`, drop-in `~/.config/systemd/user/plasma-kwin_wayland.service.d/10-gremote-virtual.conf` posé en `ExecStartPre` et retiré en `ExecStopPost`, nettoyage des KWin/`startplasma-wayland` orphelins en `ExecStartPre`/`ExecStopPost`) ; règle `50-gremote-session.rules` (chacun peut démarrer/arrêter uniquement `gremote-session@<son compte>.service`, jamais sudo), `60/70-gremote-seatless.rules` et `71-gremote-wheel-flatpak.rules` pour les sessions sans siège. Règle de choix sans exception : session graphique déjà présente (locale ou distante) → on s'y attache et on la partage ; aucune → session virtuelle (sauf `--no-start`/`GREMOTE_NO_START=1`). Le drop-in est retiré à l'arrêt, sinon les sessions locales suivantes du compte naîtraient hors écran ; pour tester KWin en banc, dépouiller `WAYLAND_DISPLAY`/`DISPLAY` et utiliser un `XDG_RUNTIME_DIR` isolé (sinon KWin choisit le backend Wayland imbriqué et `--virtual` est ignoré). **Banc d'essai : jamais sur un compte réel connecté sans accord** — le serveur tue le `gremote-streamd` du compte et coupe la session en cours ; mesurer sur une session déjà ouverte par son titulaire, un compte de test, ou deux KWin virtuels isolés (serveur/client sur des `XDG_RUNTIME_DIR`/bus/PipeWire distincts ; sur le même KWin, client et serveur se battent pour les dimensions de fenêtre). Script stocké 644, `+x` posé par post-install ; binaires `/usr/bin/gremote-streamd` et `/usr/bin/gremote-client` construits par l'étape `gshine-build` (`cargo build --release --locked --workspace`).
- `gablue-atuin` : intégration historique ble.sh + atuin (ex-`ujust atuin-setup`, sans recette de retrait). **S'exécute en utilisateur** (aucun sudo) : `on` installe ble.sh dans `~/.local/share` et ajoute un bloc balisé dans `~/.bashrc`, les lignes héritées d'ujust étant fondues dedans pour ne pas charger deux fois ; `off` retire le bloc, le garde-fou `/run/.containerenv` qui l'entoure et ble.sh, après instantané `~/.bashrc.gablue-atuin.bak`. **Ne supprime jamais** `~/.local/share/atuin` (historique) ni `~/.config/atuin`. `status` sort 0 si l'intégration est présente. Appelé par Gablue Manager ; script stocké 644, `+x` posé par post-install
- `gablue-gshine` : activer/désactiver Gshine au démarrage sans session ouverte (`enable|disable|status`). `enable` appelle `/usr/libexec/gablue-gshine input` en `sudo -n` si le compte n'est pas dans `input`, active le linger, arrête un Gshine hors service (sinon le port 8090 ferait échouer/relancer l'unité en boucle) puis `systemctl --user enable --now gshine.service` et vérifie `is-active` ; `disable` fait `disable --now` sans toucher au linger ; `status` sort 0 si l'unité est activée, en cours et le linger actif (activé = lancé). Appelé par `ujust gshine-enable/disable` et par la case Gshine de Gablue Manager. Script stocké 644, `+x` posé par post-install ; le helper root `/usr/libexec/gablue-gshine` (même règle) n'accepte que `input` et n'ajoute que `SUDO_USER`
- `gablue-opencode` : activer/désactiver le démarrage automatique du serveur de fond OpenCode (`enable|disable|status`, plus `serve` interne appelé par l'unité `opencode.service`). `enable` exige le binaire OpenCode (sinon renvoie vers Applications → OpenCode 2), active le linger et l'unité, ne (re)démarre le serveur que si aucun ne tourne déjà ; `disable` fait `systemctl --user disable` sans `--now` (ne coupe pas la session en cours) et laisse le linger ; `status` sort 0 si l'unité est activée et le linger actif. `serve` résout le binaire (symlink `~/.local/bin/opencode`, préfixe Homebrew de l'image, puis PATH), s'arrête (code 0) si un serveur tourne déjà, sinon `exec opencode serve --service`. Appelé par `ujust opencode-enable/disable`, la case OpenCode de Gablue Manager et l'unité `opencode.service`. Script stocké 644, `+x` posé par post-install (aucun privilège)
- `gablue-pad` : options du pad Gablue (service **utilisateur** `gablue-pad.service`, aucun sudo). `on|off|status` coupe ou relance tout (masque systemd, `stop`, démarre) ; `menu|shortcuts|inhibit on|off|status` règlent les trois fonctions séparément en écrivant `~/.config/gablue/gpad-options` puis en envoyant SIGHUP au service (relu à chaud, aucune reconnexion). **Migration one-shot** : un masque posé sur l'ancien `gablue-gamepadshortcuts` coupe le nouveau et écrit les trois options à `off`. Appelé par les trois cases de Gablue Manager. Script stocké 644, `+x` posé par post-install. Le helper voisin `/usr/libexec/gablue-pad/gablue-pad-usb` porte aussi l'option système/root `on|off|status` « Appairer les manettes au branchement USB » (`/etc/gablue/pad-usb.conf`, `sudo -n`, règle NOPASSWD dédiée) — contrat → `src/gablue-pad/AGENTS.md`
- `gablue-steam-run` : déclare un jeu Steam à la session gaming — options de lancement Steam `gablue-steam-run --nom "Titre" -- %command%`. Écrit le même `running.txt` que glauncher (`slug=steam-<nom>`, `pids=$$`, `logo=`/`icone=` facultatifs) puis exécute la commande en avant-plan, et retire le fichier s'il porte encore ses PID. Sans lui, l'overlay n'a ni nom ni logo, `gpad-rec` n'étiquette pas les clips et la règle « une partie à la fois » de glauncher est aveugle aux jeux Steam. N'écrase **jamais** la publication d'une autre partie vivante (le lancement continue, sans étiquette). Script stocké 644, `+x` posé par post-install
- `gablue-dualsense` : firmware des manettes DualSense / Edge en USB (`status`, `check`, `update`, `--target`). **Aucun privilège** : hidraw est déjà en `uaccess` (`ublue-os-udev-rules` + `steam-devices`) ; le flash passe par `gablue-dualsense-ctl` (C, hidapi, `src/gablue-dualsense/`), le script détecte la famille de firmware (0004/000B/000E/0044), télécharge l'image Sony et vérifie. Protocole, pièges (le START accepte une mauvaise famille, refus de la même version) et maintenance de la table des versions → `src/gablue-dualsense/AGENTS.md`. Script stocké 644, `+x` posé par post-install
- `gablue-manager` : lanceur (4 lignes) de « Gablue Manager » ; le code vit dans `src/gablue-manager/` et s'installe en `/usr/lib/gablue-manager/` — GUI unique pour les postes SSH (état + latence, `gremote`, Dolphin sftp, terminal, WoL, arrêt/redémarrage/maj, Avahi, import `~/.ssh/config`, ajout + copie de clé) **et pour la machine courante** (serveur SSH, annonce mDNS, mises à jour Gablue/Flatpaks/gwine, options avancées — ex-`gablue-config`, supprimé) ; remplace aussi `gablue-update` (script Python + `.desktop`, supprimés) ; ex-`gablue-ssh` (détail → `src/gablue-manager/AGENTS.md`)
- Gestion Wine/Proton : `gwine` (assemblé depuis `src/gwine-launcher/`), `scrap-win`
- `konsole-run` : wrapper « Lancer dans Konsole » (détail → § konsole-run ci-dessous)

### opencode2-install

Installe/met à jour OpenCode 2 (`@opencode/cli` npm global, symlink `~/.local/bin/opencode`), l'app OpenCode Desktop, les entrées Dolphin « Ouvrir avec » et le MCP Lightpanda (remplace les anciens scripts standalone, supprimés ; chrome-devtools retiré 10/2026 : ~490 Mo + 155 Mo RAM au repos pour un cas rare — lightpanda couvre lecture/extraction/interaction, Cloudflare actif → renoncer).

- **allow-scripts persistante additive** (`ensure_allow_scripts`, 10/2026) : tarball npm = stub 229 o, vrai binaire fabriqué par le `postinstall` — npm ≥ 11.19 bloque sans allowlist. L'updater interne (`opencode upgrade`) réinstalle SANS `--allow-scripts` → sans allowlist persistante, MAJ silencieusement cassée (stub jamais remplacé). `npm config set allow-scripts=X` REMPLACE la valeur entière (entrées écrasées mutuellement, constaté) → sed sur la ligne `allow-scripts=` de `~/.npmrc` (pas `npm config get`, un .npmrc projet prioritaire au cwd fausserait) + ajout, idempotent ; appelé dans tous les cas (même skip MAJ)
- **Désinstallation V1 = nom npm `opencode-ai`** (fix 10/2026, EEXIST constaté sur megafed) : le paquet V1 s'appelle `opencode-ai` — `@opencode-ai/opencode` n'existe PAS (404 registre) → l'étape 1 ne matchait jamais, la V1 restait en place et son bin-link `opencode` (préfixe npm Homebrew, possédé par l'autre paquet) faisait échouer `npm install -g @opencode/cli` avec `EEXIST: file already exists ... bin/opencode`
- **Fix TLS node sans privilège** (10/2026, constaté ideapad7) : brew node ≥ 26.11 lié à openssl@4.0.3 ignore le magasin de certificats intégré — TOUTE vérification TLS node échoue (`UNABLE_TO_GET_ISSUER_CERT_LOCALLY`) alors que curl/openssl système passent, le moteur est sain et `rootCertificates` est rempli ; node 26.10 lié à openssl@3 non affecté. Sonde https vers registry.npmjs.org → si cassée : `NODE_EXTRA_CA_CERTS=<bundle système>` exporté pour le script et persisté dans .bashrc/.profile, + `npm config set cafile` en ceinture de sécurité (survit hors shell interactif : services, cron). Idempotent, sans privilège, sans effet quand brew corrige (CAs additionnels redondants mais inoffensifs)
- **Spec `@latest` explicite sur tous les npm install** (10/2026) : sans spec, npm réifie l'existant sans monter de version (« changed N packages » trompeur)
- **Skip MAJ (étape 2bis)** : CLI + Desktop + Lightpanda à jour ET artefacts en place (symlink, AppImage, .desktop patché, entrées Dolphin, binaire Lightpanda, entrée lightpanda dans opencode.json, allowlist complète) → sortie immédiate. Réseau/version amont indéterminable → poursuite complète (fail-safe : répare ce qui manque) ; artefact absent/manquant → poursuite. Étape 4 : skip `npm install -g` si CLI déjà à jour ; étape 6 : skip download Desktop (préexistant). `--force` : bypass de tous les skips, argument inconnu refusé (usage)
- **Desktop via GearLever** (pattern `eden-install`) : `~/AppImages/opencode.appimage` + `.desktop`. Source `https://opencode.ai/download/stable/linux-x64-appimage` (redirection → assets v2 sur opencode.ai ; releases GitHub restent v1.18.x). Versions appariées npm (ex. 2.0.16 des deux côtés) : cible extraite de la redirection (fallback `npm view`), installée lue dans `X-AppImage-Version` — skip si identiques ; sinon curl fail-fast AVANT tout retrait, `gearlever --remove` (+ fallback manuel), réintégration, patch `.desktop` : `Name=OpenCode` sans suffixe + `--no-sandbox` (chrome-sandbox SUID absent sur Kinoite, comme lmstudio). Icône `$HOME/AppImages/.icons/opencode`
  - **Re-détection .desktop APRÈS intégration** (fix 25/09) : détection avant intégration → `DESKTOP_ENTRY` vide → patch jamais appliqué à la 1re install. Détection par grep après `gearlever --integrate`, patch dans `patch_desktop_entry` (idempotent), aussi appliqué quand déjà à jour (répare les installs non patchées)
- **Lightpanda** (étape 5bis) : `@lightpanda/browser` npm global = wrapper JS seul — depuis la 1.6.0 (10/2026, « Do not download binary on installation ») plus de postinstall : binaire nightly (~180 Mo) téléchargé via le CLI du paquet (`$(npm prefix -g)/bin/lightpanda install`, chemin explicite indépendant du PATH, checksum vérifié) vers `~/.cache/lightpanda-node/lightpanda` ; partiel non exécutable d'un téléchargement interrompu purgé avant (ETIMEDOUT constaté) ; warning EBADENGINE (node 22 requis vs node 26) non bloquant ; **fix manuel du binaire → `opencode service restart` obligatoire** : le statut « failed » (NotFound: ChildProcess.spawn) est porté par le serveur de fond et les sessions créées avant le fix, redémarrer le TUI ne suffit pas (clients se reconnectent au même serveur) — le script le gère via MCP_UPDATED ; restart transparent même depuis une session opencode active : les conversations reprennent automatiquement après le restart (vécu 10/2026) ; si l'unité utilisateur `opencode.service` est active (démarrage automatique activé), le redémarrage passe par `systemctl --user restart opencode.service` pour ne pas laisser une instance détachée hors unité ; allow-scripts/ensure_allow_scripts conservés (sans effet depuis la fin du postinstall, défense si upstream re-modélise) ; skip si version npm = dernière ET binaire exécutable ; maj ponctuelle : npm update + `lightpanda upgrade` (binaire nightly seul)
- **Activation config** (étape 5ter) : entrée `mcp.servers.lightpanda` dans `~/.config/opencode/opencode.json` si absente (python stdlib, merge idempotent — serveurs/flags préservés, entrée `disabled` = no-op). JSONC illisible → warning + poursuite (binaires installés, non branchés). Présence = condition de sortie 2bis (réparée au run suivant si retirée à la main). Coût ~180 Mo + ~21 Mo RAM. **`opencode.json` peut être un symlink** (config partagée : `install.sh` du dépôt Opencode lie `config/*`, seul `cli.json` reste local) → l'écriture passe par un temporaire dans le dossier de la cible RÉSOLUE puis `os.replace` sur le chemin réel ; écrire en place (ou remplacer le lien) cassait la config synchronisée (vécu 17/10 : tous les MCP invisibles, `opencode mcp list` muet ; réparé par `install.sh`)
- **`MCP_UPDATED`** : 1 si Lightpanda installé/maj OU entrée créée → étend la condition de redémarrage du service de fond ; échecs install non fatals (warning + poursuite) ; `--force` réinstalle aussi Lightpanda

### opencode2-remove — désinstallation sans perte

Désinstalle OpenCode 2 en conservant **configuration et données** : `~/.config/opencode/`, `~/.config/ai.opencode.desktop/` (`drafts.sqlite`, Local Storage, sessions du desktop), `~/.local/share/opencode/` (historique) et `~/.npmrc` (allow-scripts, cafile) ne sont jamais touchés — `opencode2-install` retrouve tout tel quel.

- Ordre : arrêt du **serveur de fond** (`opencode service stop`, il porte toutes les sessions CLI et desktop) puis de l'app Desktop (SIGTERM au processus principal seulement — tuer l'arbre démonte le squashfs `/tmp/.mount_*` sous les enfants → SIGBUS, même piège que `opencode-open`), retrait GearLever + AppImage + `.desktop` + icônes, entrées Dolphin `gablue-opencode*.desktop`, **lignes `inode/directory=` de `mimeapps.list` retirées une par une** (celles de `[Added Associations]` ; les autres associations restent, section vidée supprimée) — le défaut `[Default Applications] inode/directory=org.kde.dolphin.desktop` posé par l'installateur reste, c'est le bon défaut système, `npm uninstall -g @opencode/cli` puis `@lightpanda/browser` (+ `~/.cache/lightpanda-node`), symlink `~/.local/bin/opencode` **seulement s'il s'agit d'un lien** et wrapper `opencode-open`
- Idempotent, chaque étape best-effort, sans dialogue : appelé par la ligne « Supprimer » de la section Applications de `gablue-manager`. L'entrée `mcp.servers.lightpanda` d'`opencode.json` reste en place (config non modifiée) — réinstaller la remet en service. Script stocké 644, `+x` posé par post-install

### opencode-open (« Ouvrir avec » → GUI)

Wrapper qui ouvre le dossier directement dans OpenCode Desktop. Mécanisme rétro-ingénierié du bundle 2.0.16, validé en test réel :

- **Route de démarrage = localStorage Electron** (pas le store SQLite) : clé `opencode.desktop.window.<uuid>.last-active-url` dans `~/.config/ai.opencode.desktop/Local Storage/leveldb/` — route ≠ `/` imposée au boot, fallback Home → projet le plus récent
- **Format LevelDB** : blocs 32 Ko, records `[crc32c masqué(4) len(2) type(1)]` + payload — types Full=1/First=2/Middle=3/Last=4, un record ne chevauche jamais deux blocs (batch long fragmenté) ; batch `[seq(8) count(4)]` + entries `[type=1][varint klen][key][varint vlen][value]` ; CRC32C Castagnoli masqué `((c>>15 | c<<17) + 0xa282ead8)`
  - **Bug corrigé 25/09** : count lu en offset 4-8 (poids fort du seq, toujours 0) au lieu de 8-12 → « WriteBatch has wrong count » → batch jeté par leveldb → route perdue, switch aléatoire. Depuis : scan par bloc + réassemblage, réparation des batchs (count réécrit + CRC recalculé), route en NOUVEAU batch final (`seq = max(seq+count)+1`, aucun batch de l'app modifié, dernier batch appliqué = gagnant) ; log actif = `*.log` au numéro max (compaction → patcheur crée un nouveau log ; la récupération rejoue tout log plus récent que le manifeste). Résidu assumé : un batch historique clobberé est jeté à chaque boot (1 ligne « Ignoring error », sans effet — le réparer réappliquerait des valeurs potentiellement corrompues). App obligatoirement arrêtée (LevelDB verrouillé + buffer mémoire)
- **Séquence** : (1) dossier canonique (`cd` + `pwd -P`, fichier → parent) ; (2) app ouverte ET dossier déjà actif (store `tabs.info`/`tabs.recent` — clé session OU `draft:<uuid>` avec directory dans le tab) → focus deep-link, fin ; (3) cible SPEC (« session:<sid> » ou « draft:<uuid> ») décidée en UN point unique (les 2 patchers consomment la même valeur) : sessions → réutilise la dernière racine non archivée (`GET /api/session?directory=<encodé>&order=desc&limit=10`, filtre `parentID`/`time.archived`) via PATCH title="" (bump `time.updated` session + `time.active` projet → rang 0) ; vierge → DRAFT client-side zéro serveur (tab draft + route `/new-session?draftId=<uuid>`, promu au 1er prompt ; draftID réutilisé) ; fallback : session connue de tabs.info → réutilisation, sinon draft local ; auth Basic `~/.config/opencode/service.json`, URL via `opencode service status` ; (4) arrêt : SIGTERM au process principal SEULEMENT (tuer l'arbre démonte le squashfs `/tmp/.mount_*` sous les enfants → SIGBUS cascade, coredumps), attente arbre complet (zygote/gpu/renderer/crashpad) 20 s, SIGKILL last resort ; (5) patch SQLite `drafts.sqlite` (table `state`, PK `(name,key)`, `updated_at` epoch ms obligatoire) : `projects.local` + `lastProject` + `home.selection` + `tabs`/`tabs.recent` — 3 tentatives avec relecture (verrou WAL de l'app qui s'arrête) ; (6) patch LevelDB ; (7) relance deep-link `opencode://open-project?directory=<encodé>`
- **Sessions jamais perdues** : serveur de fond partagé, la GUI n'est qu'un client (restart ~2-3 s)
- **Alias symlink = projet vide en double** (fix 26/09) : sur ostree `/home` → `/var/home`, un chemin `/home/...` créait une entrée `projects.local` distincte (GUI déduplique par chaîne exacte, les symlinks ne sont pas résolus) → projet sans aucune session. Fix triple : `pwd -P` partout, patcher SQLite dédoublonne par `os.path.realpath` (fusionne vers le canonique), patcher tourne à chaque ouverture (répare au fil de l'eau). Échec silencieux du patcher (verrou WAL transitoire, 3 tentatives) = store inchangé sans trace → test verbeux pour diagnostiquer
- **Auto-rename natif préservé** : titre généré seulement si `title === undefined` ou défaut « New session - <date> » — un titre explicite bloque le renommage pour toujours → wrapper ne pose jamais de titre (nouveaux dossiers = drafts, promus sans titre au 1er prompt)
- **Pas de switch sans fermeture en 2.0.16** (confirmé exhaustivement : 965 chunks scannés, zéro listener deep-link ; le plumbing upstream existe — `layout.tsx` handleDeepLinks, PRs anomalyco/opencode#15479/#45103) → dès qu'une version le livre, le deep-link fera le switch live, script inchangé
- **Entrées .desktop** : `gablue-opencode.desktop` (GUI, `NoDisplay=true`, défaut) + `gablue-opencode-cli.desktop` (`Terminal=true`, `Exec=... --cli` → TUI dans le terminal système, fallback `~/.local/bin/opencode` explicite — PATH de session Dolphin incomplet)
- **Ordre « Ouvrir avec »** : position dans `[Added Associations]` de `~/.config/mimeapps.list` (1er listé = en haut ; `InitialPreference` 10 GUI/5 CLI = repli). Installateur écrit `inode/directory=gablue-opencode.desktop;gablue-opencode-cli.desktop;` en tête de section (idempotent, sections dupliquées/vides purgées) **et épingle `[Default Applications] inode/directory=org.kde.dolphin.desktop`** si aucun défaut n'existe (défaut utilisateur — Krusader, Thunar — respecté). Le défaut est indispensable : sans lui KDE prend le **premier de la liste fusionnée**, donc notre entrée Added, et *tous* les dossiers (double-clic Dolphin, dialogues d'ouverture des autres applis) s'ouvraient dans OpenCode (constaté 08/11/2026). Piège de diagnostic : `xdg-mime query default inode/directory` répondait quand même `org.kde.dolphin.desktop` (GLib ordonne autrement) ; seul le comportement réel de KDE suit la liste fusionnée

### Scripts gaming et utilitaires

- `esde-install` : ES-DE (AppImage **Forgejo** + GearLever ; l'amont a quitté GitLab, dont le projet n'expose plus aucune release — `git.es-de.org/api/v1/repos/application/es-de-frontend/releases/latest` donne le tag et `ES-DE_x64.AppImage` vers `packages.es-de.org`, constaté le 02/12/2026 ; le catalogue suit le même dépôt), copie `custom_systems` → `~/ES-DE/`, lanceurs Tools (Gablue TV fullscreen, Jellyfin Desktop mode TV, YouTube VacuumTube) dans `<ROMPATH>/tools/` (ROMPath lu dans `es_settings.xml`, défaut `~/Roms` ; lanceurs existants non écrasés). Réinstallation refusée → fichiers Gablue copiés QUAND MÊME (fonction partagée). Nouvelle AppImage téléchargée et vérifiée AVANT suppression de l'ancienne. Sources : `/usr/share/ublue-os/gablue/esde/tools/`. Deux options pour Gablue Manager : `--yes` (aucune boîte kdialog, le journal de la tâche fait office de retour) et `--config-only` (recopie `custom_systems` + lanceurs Tools sans vérifier ni télécharger l'AppImage : ni jq, ni GearLever, ni `update-desktop-database` requis). Le manager lit le script avant de l'appeler : sur une image antérieure à ces options il fait la copie lui-même, sinon le script ignorerait l'argument inconnu et relancerait l'installation interactive
- `azahar-install` / `xenia-install` : **coquilles** — résolution de la release, téléchargement et intégration GearLever vivent dans le moteur `gablue-apps` (voir plus bas). Le moteur lit le flux Atom du dépôt sans `api.github.com` (quota anonyme 60 req/h par IP, partagé par tout le réseau) pour le tag (des hachages de commit chez Xenia), puis la page `expanded_assets/<tag>` pour le nom exact de l'asset (celui d'AzaharPlus porte la version : `azaharplus-2126.2-A-linux.AppImage`, impossible à construire d'avance ; chez Eden le `.zsync` porte le même préfixe, d'où un motif ancré en fin de nom). **Un amont qui glisse la version dans le nom de son asset ne casse que le motif du catalogue** (Xenia Edge : `xenia_edge_20261127.1_linux.AppImage`, constaté le 28/11/2026 ; le `probe` nomme l'asset absent, et Gablue Manager signalait l'application non vérifiée au lieu de « à jour ») : corriger `asset_regex`, pas le moteur. **Une release sans binaire ne casse rien** : le moteur redescend le flux (5 releases au plus, `ATOM_LOOKBACK`) jusqu'à la première qui publie l'asset attendu — Xenia a poussé `20261202.1` sans aucun asset (constaté le 02/12/2026), et s'arrêter au tag le plus récent rendait le domaine « Applications » impossible alors que `20261202.0` restait installable. `jq` n'est plus requis
- `lichii-install` : **coquille** (Lichii, émulateur Switch moderne, fork d'Eglantine, en **build PGO** — la seule installée, c'est la recommandée par l'amont). Le moteur prend le tag par la **redirection** de `/releases/latest` **avec `Cache-Control: no-store`** — le flux Atom porte des releases sans préfixe (`build-121`) et des pré-releases que `/releases/latest` écarte, et sans cet en-tête GitHub a servi un 504 mis en cache (09/11/2026) ; asset `lichii-linux-<arch>-pgo.AppImage` (`uname -m`). GearLever nomme l'entrée « Lichii (build-125-cbb512e) » → `.desktop` repatché en `Name=Lichii` (même règle pour Azahar et Xenia Edge, `X-AppImage-Version` retirée, et renommage `eden.desktop` pour Eden : champs `desktop_name`/`desktop_file`/`desktop_drop` du catalogue)
- `eden-install` : **coquille** — Eden publie sur sa propre instance Gitea (`releases/latest`, assets `Eden-Linux-<version>-amd64-clang-pgo.AppImage`), pas sur GitHub : le moteur gère les deux
- `wgpadd` / `lgpadd` : ajout en masse de packs ES-DE. `wgpadd` : `.wgp` → `--windows` défaut (lanceur `.sh` dans `.es-wgp` + lien `~/Roms/windows`), `--xbox360` (lien direct, système natif) ; `lgpadd` : `--desktop` défaut / `--switch` (lien direct, natif). Sans argument = tous les packs du dossier, avec fichiers = uniquement ceux-là ; cover téléchargée si absente
- `openpackdir.sh` : ouvre le dossier de sauvegardes ou d'extras/cache d'un pack `.wgp`/`.lgp` (actions « Ouvrir le dossier de sauvegardes » / « Ouvrir le dossier des extras/cache » d'`EditWGP.desktop`/`EditLGP.desktop`). Lit `.savepath`/`.extrapath` par `unsquashfs -cat` (aucun montage) et ouvre le dossier RÉEL du lanceur — WGP : `~/Windows/UserData/$USER/LocalSavesWGP/<nom>` et `~/.cache/wgp-extra/<nom>` (gwine) ; LGP : `~/.local/share/lgp-saves/<nom>` et `~/.cache/lgp-extra/<nom>` (lgplaunch) — créé s'il n'existe pas (jeu jamais lancé) ; nom interne lu dans `.gamename` (repli basename) ; marqueur absent du pack → kdialog informatif, rien n'ouvre ; ouverture `setsid dolphin` (repli `xdg-open`, repli message si pas de GUI)
- `lgplaunch` : lancement `.lgp` (squashfs squashfuse, saves/extras/temp via symlinks `/tmp/lgp-*` + overlays kernel dans `unshare -U -m`) et exécutables Linux directs ; modules Bash dans `src/lgplaunch/` (`lib/*.sh` assemblés en `/usr/bin/lgplaunch` par `files/scripts/build-lgplaunch`). Contrat complet (montage, amorçage, `--exe`, overlays) → `src/lgplaunch/AGENTS.md`
- `limitw` : limites TDP CPU/APU AMD via ryzenadj (bash, sudoers nopasswd). `--temp` temp max, `--save`/`--reset` persistance autostart, `--info` (non lisible sur certains desktop — Raphael/Dragon Range, pas de chemin PM table)
- `dlv` : téléchargeur YouTube unifié (playlist : `--mp3`, `--mp4`, `--mkv`, `--mkv-1080`). Remplace `dlv-mp*`/`ytdl` ; completion bash `/usr/share/bash-completion/completions/dlv`

### konsole-run — action « Lancer dans Konsole » (Dolphin)

Wrapper `usr/bin/konsole-run` + service menu qui REMPLACE celui du paquet konsole (MimeType étendu à `application/x-shellscript` — l'original ne couvre que `x-executable`). Sa source vit **hors** des chemins possédés par un paquet (`usr/share/ublue-os/gablue/kio/konsolerun.desktop`) et `post-install` la repose en `/usr/share/kio/servicemenus/` : posée au `COPY files/system/all`, elle était écrasée par rpm, le `dnf5 upgrade` de `files/scripts/rpm` tournant **après** ce COPY (vécu 15/11/2026 : konsole 26.08.3 a réinstallé sa version, l'action retombait sur le `--hold` natif — ni en-tête, ni shell final) :

- Affiche chemin + nom au lancement, exécution DIRECTE (shebang respecté), shell interactif à la fin (`exec bash`) — le `--hold` natif laissait une session morte non saisissable
- Script sans +x : `+x` ajouté le temps de l'exécution puis permissions restaurées à l'identique (trap EXIT/INT/TERM/HUP — survit à Ctrl+C/fermeture de fenêtre ; bits spéciaux inclus via `stat -c %a`) ; chmod impossible → erreur claire, rien n'est exécuté
- chmod +x posé par post-install (convention repo) ; `finalize` revérifie que l'override n'a pas été re-écrasé (`cmp` source ↔ cible, build en échec sinon)
- **Double-clic NON couvert** : KIO (`OpenUrlJob::handleScripts`, ex-KRun) exécute les +x en direct sans consulter l'association MIME ; 3 issues codées en dur (`kiorc` `[Executable scripts] behaviourOnLaunch` = execute/alwaysAsk/open) — aucune ne lance Konsole. Vérifié test bac à sable + code KIO 10/2026
- Validé local 10/2026 (perms 644 → 755 pendant → 644 après, interruption restaurée) avant intégration

### Règle udev ThinkPad (`/usr/lib/udev/rules.d/99-thinkpad-thresholds-udev.rules`)

Même mécanisme d'override que § konsole-run : source en `usr/share/ublue-os/gablue/udev/`, reposée par `post-install`, revérifiée par `finalize`. Elle garde les `chmod` des seuils de charge derrière `ENV{POWER_CHARGE_*_THRESHOLD}!=""` (commit `36678410`, « fix battery error for non compatible thresholds ») : sans ces gardes, un portable dont le firmware n'expose pas ces attributs déclenche des `RUN+=chmod` en erreur. Le fichier appartient au paquet `ublue-os-udev-rules` → réinstallé par le `dnf5 install` des paquets ublue (0.10 le 15/11/2026), d'où la repose.

### Binaire manette (gpad, gpad-trigger, /usr/bin)

L'ancien `gamepadshortcuts` (et son `kbdnav`) est **supprimé** : remplacé par le
projet `src/gablue-pad/` — overlay Wayland `gpad`, déclencheur `gpad-trigger`,
gate BPF, plus `gpad-mouse` (Home+R3), le clavier virtuel de l'overlay
(Home+carré, table dérivée du keymap X11 — plus de presets
`/etc/xdg/plasmakeyboardrc`), `gpad-inhibit`
et `gpad-rumble`, `gpad-shot` (capture d'écran directe par KWin, sans
Spectacle). Gestes, options, services et architecture →
`src/gablue-pad/AGENTS.md` et ses sous-docs.

### Binaire gablue-isomount (/usr/bin)

Monteur d'images disque en C natif (~2,7 Mo RAM), remplace le plugin dolphin-plugins mountisoaction (bug KDE #471487) :
- Monte ISO/IMG/EFI via UDisks2 DBus (LoopSetup + Filesystem.Mount) ; ouvre une fenêtre Dolphin (panneau Devices à jour)
- Réinjecte le LD_PRELOAD composefs-fix avant son `execlp("dolphin")` (ne passe pas par le .desktop patché — voir files/scripts/AGENTS.md § composefs)
- Démontage auto quand toutes les instances Dolphin sont fermées ; device occupé → attend sa libération ; déjà montée → nouvelle fenêtre sans remonter
- Service menu « Monter » + app par défaut MIME ISO/IMG/EFI ; log `/tmp/gablue-isomount.log`
- Règle polkit `usr/share/polkit-1/rules.d/49-gablue-isomount.rules` : autorise `loop-setup` et `loop-delete-others` (session locale active + wheel). `loop-setup` : udisks2 2.12.0 (mis à jour 27/12/2026) évalue toujours `org.freedesktop.udisks2.loop-setup` (`auth_admin_keep`), même sur siège actif — sans la règle, monter une image demande le mot de passe (vécu 29/12/2026). `loop-delete-others` : udisks perd le suivi du propriétaire d'un loop quand le fichier image est supprimé pendant le montage (backing file marqué « (deleted) » par le noyau) → le Loop.Delete d'auto-nettoyage exigeait `auth_admin_keep` = prompt mot de passe à la fermeture de Dolphin (vécu 18-19/10, Kirby + Tails .lgp) ; l'unmount reste silencieux, seul le Loop.Delete était touché

### Interface tvqt (/usr/bin)

TV Gablue en Python (PySide6 + libmpv) : chaînes HLS, navigation manette
D-pad, lecteur intégré (`libmpv` + `QOpenGLWidget`), logos en cache, filtre par
pays, guide TV virtualisé. Le code vit dans `src/tvqt/` (paquet `gablue_tv`,
installé en `/usr/lib/tvqt/` par `files/scripts/build-tvqt`) ; le binaire
`/usr/bin/tvqt` ne change pas (menu, `gablue-tv.desktop`, ES-DE, `killthemall`).

Contrat complet (paquet, vues, manettes, EPG) → `src/tvqt/AGENTS.md`.

### Gablue Manager (`/usr/bin/gablue-manager`)

Lanceur de l'application « Gablue Manager » : le code vit dans
`src/gablue-manager/` (paquet `gablue_manager`, installé en
`/usr/lib/gablue-manager/` par `files/scripts/build-manager`). Entrée de menu
`usr/share/applications/gablue-manager.desktop` en catégorie **Système**, icône
`usr/share/icons/hicolor/scalable/apps/gablue-manager.svg` (carré bleu Gablue,
anneau en engrenage à 8 dents formant un G : ouverture en haut à droite et barre
horizontale, sans rupture de silhouette) ; `QIcon.fromTheme("gablue-manager")` avec repli `network-server`
quand l'icône n'est pas encore installée (lancement depuis le dépôt) ; et
`gablue-manager-alert.svg` (même icône + disque rouge `#e01b24` sur anneau blanc
à 34 % du côté) pour la **pastille d'alerte** de la barre d'état : l'icône Rust
change de nom d'icône (`gablue-manager-alert`), elle ne repeint rien ; et
`gablue-remote.svg` (tuile violette, écran + flèche) pour une **session
distante active** (`gablue-remote`, distincte de la pastille d'enregistrement
rouge `gablue-record`) et pour l'entrée de menu **`gablue-assistance.desktop`**
(`Exec=gablue-manager --assistance`, « Assistance à distance »).

Contrat complet (paquet, dialogues, privilèges, comportement) →
`src/gablue-manager/AGENTS.md`.

### Gablue Share (`/usr/bin/gablue-share` + `/usr/libexec/gablue-shared`)

GUI de partage de dossiers sur le LAN et le tailnet : le code vit dans
`src/gablue-share/` (paquet `gablue_share` installé en `/usr/lib/gablue-share/`
par `files/scripts/build-share`), le démon Rust `gablue-shared` (~3 Mo de RSS)
est compilé par l'étape `share-build` du Containerfile et posé en
`/usr/libexec/`. Entrée de menu `usr/share/applications/gablue-share.desktop`
(catégorie **Network**) et icône
`usr/share/icons/hicolor/scalable/apps/gablue-share.svg` (carré bleu Gablue,
dossier dont le contenu part : flèche montante). Motif choisi pour la **masse
pleine** : la même icône sert de pastille de barre d'état (`tray.rs`) et
d'icône de notification, donc elle doit se lire à 22 px à côté de l'applet
réseau — un motif d'ondes ou de glyphe « partage » s'y confond avec le wifi ou
devient illisible, mesuré au rendu 16/22/32 px avant de trancher.

Trois fichiers accompagnent l'application, tous chargés de la même vérité :

- `usr/lib/systemd/user/gablue-share.service` : mode **permanent** (le partage
  survit à la fermeture de l'app, redémarre avec la session). Livré **non
  activé** : c'est un opt-in depuis la GUI ou depuis gablue-manager, et
  `systemctl --user is-enabled` reste la seule vérité (jamais un champ JSON).
- `usr/lib/firewalld/services/gablue-share.xml` : ouverture de `47823/tcp` ;
  l'ajout à la zone par défaut est fait par `post-install`
  (`firewall-offline-cmd`, voir `files/scripts/AGENTS.md`). Le tailnet n'en a
  pas besoin : `tailscale0` est en zone `trusted`.
- `usr/share/applications/gablue-share.desktop` : lance le seul binaire
  `gablue-share`, qui démarre le démon s'il n'y en a pas.

Contrat complet (protocole, découverte, file de téléchargement, invariants) →
`src/gablue-share/AGENTS.md`.

### Widget panel synthetic-quota (/usr/share/plasma/plasmoids)

`org.gablue.synthetic.quota` (Plasma 6) — quota Synthetic dans le panel, équivalent du plugin TUI OpenCode :
- 10/2026 : l'API `v2/quotas` ne renvoie plus `rollingFiveHourLimit` — un seul pourcentage (`weeklyTokenLimit.percentRemaining`), fallback `subscription` (limit/requests). L'ancien second quota « REQ » (requêtes 5 h, badge limite, `nextTickAt`, config `showReq`) est supprimé du helper, du QML et de main.xml (le plugin TUI `synthetic-quota/tui.tsx` adapté en miroir)
- 04/11/2026 : champ RENOMMÉ encore par l'API — `planWeeklyLimit.percentRemaining`, plus de `weeklyTokenLimit` (la réponse contient aussi `search.hourly`, non affiché) : le helper lisait l'ancien champ, ratait `percentRemaining` et retombait sur le fallback `subscription` (`requests: 0`) → widget figé à `TOK 100.00%` en permanence. Correctif : `planWeeklyLimit` lu en priorité, ancien nom gardé en fallback (miroir du plugin TUI). 2ᵉ rename du champ en un mois — s'attendre à une 3ᵉ maj et re-tester le JSON brut en cas de blocage
- Compact : `TOK 96.52%` (code couleur Kirigami : positif > 50 %, neutre > 20 %, négatif ≤ 20 %) ; panel vertical = % seul ; étendu (clic) : barre tokens hebdo, crédits, dates régénération/renouvellement
- Helper Python `contents/code/gablue-synthetic-quota-helper` : lit `~/.local/share/opencode/opencode.db` (table `credential`, `integration_id='synthetic'`, SQLite read-only WAL-friendly) puis `https://api.synthetic.new/v2/quotas` — pas de dépendance au serveur OpenCode, rotation de clé ramassée au poll suivant. PAS de filtre `active = 1` : le serveur OpenCode récent stocke `active = NULL` (lignes legacy) et le filtre strict faisait afficher « no key » au widget (18/10/2026) — ordre `ORDER BY (active = 1) DESC, time_created DESC` (actif d'abord, legacy lisible), même logique que le plugin TUI `synthetic-quota/tui.tsx`
- Cache `~/.cache/gablue/synthetic-quota.json` (tmp+rename) : échec réseau → dernières valeurs `stale=true` ; `no-key` → `TOK ?` + tooltip
- Data engine `P5Support.DataSource` (`executable`), poll 60 s (`main.xml` : `refreshInterval`, `decimals`) ; clé jamais en clair hors la db OpenCode
- **Plasma 6.7** : `PlasmaCore.Theme` n'existe plus (→ `Kirigami.Theme.defaultFont`) ; signal `newData` = `(sourceName, data)` (2 paramètres, pas 3) ; `Component` top-level interdits en QML (inline components dans le `PlasmoidItem`)
- Essai local : symlink `~/.local/share/plasma/plasmoids/org.gablue.synthetic.quota` → répertoire du repo + restart `plasma-plasmashell.service`

### Scripts partagés gardés (`/usr/share/ublue-os/gablue/scripts`)

L'ancien dossier `scripts/gamepadshortcuts/` est **supprimé** ; trois scripts qui
servent ailleurs dans Gablue remontent d'un cran et gardent leur chemin d'appel :

- `killthemall` : bouton `KillEmu.desktop` **et** menu système du pad
  (`TOUT FERMER`, `Home+SELECT`). Tue les émulateurs de la session, plus tvqt,
  Jellyfin (flatpak) et VacuumTube/YouTube (flatpak) uniquement s'ils ont été
  lancés depuis ES-DE (`GABLUE_ES_LAUNCH=1`). Pièges : Jellyfin — le wrapper
  `flatpak run` disparaît et l'env est filtrée des bwrap → détection
  `pgrep jellyfin-desktop` puis `flatpak kill` + pkill des bwrap restants ;
  VacuumTube — variable visible seulement dans le wrapper `startvacuumtube` →
  `timeout 10 flatpak kill rocks.shy.VacuumTube` ; jamais de kill direct des
  processus du sandbox avant `flatpak kill` ; LGP — double ancre
  (`pgrep -f /tmp/lgpackmount` **et** balayage `/proc/<pid>/exe`, un binaire
  lancé en chemin relatif perd le mount dans sa cmdline) puis
  `fusermount -uz /tmp/lgpackmount-*` (détail et vécus : `git log` sur le script).
  **`winedbg`** : sa ligne de commande (`winedbg --auto …`) ne contient ni
  `.exe` ni `.bat`, donc la boucle des processus Windows ne le voyait pas ; il
  survit à un jeu planté et maintient le wineserver en vie, si bien que le
  lancement suivant part en « joiner » d'une session morte (vécu 05/12/2026,
  Rayman Legends Retold refusait de démarrer). Un `pgrep -f
  '(^|/)winedbg( |$)'` + `kill -9` le règle ; sans lui, `winedevice.exe` est
  recréé au lancement suivant. Inutile d'ajouter `wineserver -k` : une fois
  tous ses clients morts, le serveur sort seul et le lock maître est libéré.
- `killflatpak.sh` : tue les applications Flatpak en cours (`bwrap`), sauf SyncThingy et les proxys D-Bus — bouton `KillFlatpak.desktop` (Exec d'un `.desktop` ne sait pas porter de pipes).
- `changefps` : alias `changefps` de `/etc/profile.d/customperso.sh` (cycle
  60 → 90 → 120 → 165 → illimité). Le menu du pad ne l'utilise plus :
  `mangohud.sh fps` fait le même travail avec plus de crans.
- `showhidemango` : même raison, conservé pour l'alias.

Tout le reste (menus, captures, enregistrement, sons) appartient au projet
`src/gablue-pad/` et s'installe dans `/usr/libexec/gablue-pad/`.

### Configuration tuned (/usr/lib/tuned)

Profils Gablue : `balanced-gablue`, `balanced-battery-gablue`, `throughput-performance-gablue`, `powersave-gablue`, `powersave-battery-gablue`

### Moteur d'installation des AppImages (`/usr/libexec/gablue-apps`)

Source de vérité unique pour les applications AppImage : **catalogue déclaratif
`/usr/share/ublue-os/gablue/apps.toml`** (groupes, noms, motifs, dépôts, règles
de version, hooks `.desktop`), lu par le moteur **et** par Gablue Manager
(`src/gablue-manager/gablue_manager/apps.py`) — une application nouvelle se
décrit à un seul endroit. Le moteur fait : résolution de la dernière release
(flux Atom GitHub/GitLab, redirection de `/releases/latest`, API Gitea, registre
npm ; **jamais `api.github.com`**), téléchargement avec **reprise** (cache par
tag : `~/.cache/<clé>/<tag>/<asset>` + `.part`), **tentatives** et **anti-cale**
(abandon sous 200 Kio/s pendant 30 s, lecture muette > 20 s), contrôle ELF,
retrait de l'ancienne AppImage (GearLever, repli manuel), intégration GearLever,
patch `.desktop`, nettoyage du cache, `kbuildsycoca6`.

- CLI : `gablue-apps list` ; `probe <clé> [--json]` (dernière version publiée —
  c'est ce que le manager appelle, il ne recalcule plus les versions) ;
  `install <clé> [--dry-run] [--yes]` (`--dry-run` : télécharge et vérifie sans
  toucher à GearLever ; `--yes` accepté pour compatibilité, le moteur ne pose
  jamais de question).
- `azahar-install`, `eden-install`, `lichii-install`, `xenia-install` sont des
  coquilles de 3 lignes ; `esde-install` et `opencode2-install` gardent leur
  logique (ES-DE copie `custom_systems`, OpenCode touche npm/Dolphin) mais
  téléchargent par `gablue-fetch`.
- **Progression** : hors terminal, le moteur écrit `::gablue:busy`,
  `::gablue:percent <0-100> <libellé>` (~2/s pendant le transfert) et
  `::gablue:done` ; `local.parse_gablue_progress` en tire la barre du dialogue,
  avec un **pourcentage réel** — ce que `curl` ne savait pas donner (fenêtres
  figées à « 0 % » constatées le 08/11 et le 09/11/2026). Sur un terminal, aucun
  marqueur : une jauge `\r` lisible.
- `gablue-fetch <url> <dest> [libellé]` : même politique réseau en bash pour les
  scripts restés tels quels ; **sans reprise** (destination au nom fixe, une
  reprise collerait deux builds) — la reprise n'existe que dans le moteur, grâce
  au dossier de cache par tag. Les appelants l'invoquent par **chemin absolu**
  `/usr/libexec/gablue-fetch` : `/usr/libexec` n'est pas dans le `PATH` de
  l'utilisateur (vécu 10/11/2026 : « gablue-fetch: commande introuvable » cassait
  `opencode2-install` et `esde-install`).
- Vécu 09/11/2026 : la même URL d'asset GitHub a été servie à 1,1 s (38 Mio/s)
  puis à 59,7 s (2,3 Mio/s) selon la connexion, et une connexion morte ne
  rendait plus rien — `curl` sans borne attend indéfiniment. Le moteur rend la
  main en 4 essais et garde le partiel pour la fois suivante.

### Helpers privilégiés (/usr/libexec)

Tous appelés en `sudo -n` par Gablue Manager (règles NOPASSWD exactes) et fermés sur une liste :
`gablue-kargs` (kargs connus seulement), `gablue-cpuid-emu on|off|status`, `gablue-tailscale`,
`gablue-service <displaylink.service|docker.service> on|off|status`, `gablue-low-latency on|off`
(écrit `/etc/profile.d/vulkan-low-latency.sh`), `gablue-avahi on|off|status` (écrit ou retire
`/etc/avahi/services/ssh.service`, aucun chemin en argument), `gablue-broadcom-wl on|off` (écrit ou retire
`/etc/modprobe.d/wl-enable.conf` : `install wl` + blacklist `b43`/`bcma`/`brcmfmac`, redémarrage
requis), `gablue-wifi-powersave on|off|status` (drop-in
`/etc/NetworkManager/conf.d/99-gablue-wifi-powersave.conf` : `wifi.powersave` 2/3, appliqué à chaud par
`iw` et à chaque activation par NM — la veille radio Wi-Fi faisait des pics RTT à 197 ms et 40 ms de gigue
sur gen1, mesuré 13/11/2026 : 2,2 ms de moyenne une fois coupée, c'est ce qui faisait saccader le son de
gremote), `gablue-rebase <variante>` (`rpm-ostree rebase` vers
`ostree-image-signed:docker://ghcr.io/elgabo86/gablue-<variante>:latest`, variantes publiées
seulement, effet au redémarrage) et `gablue-auto-update` (`status` ;
`image|flatpak|brew on|off` ; `schedule image|flatpak|brew daily|weekly` (fréquence propre à chaque domaine) — timers
`rpm-ostreed-automatic.timer`, `flatpak-system-update.timer` et les deux de brew,
livrés **désactivés** par l'image : les mises à jour automatiques sont un opt-in
depuis Gablue Manager ; le timer Flatpak de la session reste à l'utilisateur, le
manager le bascule sans privilège et lui écrit son calendrier), plus `gablue-update` (aucun argument) : il lance `bootc upgrade
--progress-fd 3` avec le fd 3 sur `/run/gablue/update-progress.fifo` (FIFO 0644 créé par le
helper), parce que sudo ferme les fd ≥ 3 — l'app ne peut donc pas lui passer un descripteur, et
Gablue Manager lit le FIFO sans privilège pour sa barre de progression (bootc exige un tube :
son écriture passe par epoll, un fichier ordinaire est refusé ; le FIFO fait 64 Kio, donc un
lecteur doit suivre, et le helper le retire à sa sortie (`trap EXIT`) pour qu'une mise à jour
annulée ne laisse pas un tube mort que la suivante relirait ; bootc tourne en arrière-plan et
`TERM`/`INT`/`HUP` le tuent lui-même (TERM puis KILL) — sinon « Annuler » ne coupait que sudo
et le helper quand sudo isole la commande dans son propre pty, et le téléchargement continuait
(vécu 08/11/2026). `gablue-hwinfo` (aucun argument)
rend en JSON les barrettes mémoire (`dmidecode -t memory`, root) **et** la température des
disques SATA (`smartctl -n standby,3 -d sat -j -H -A`, root — la température **et** le verdict
SMART `smart_status.passed`, une seule commande ATA) pour le résumé matériel du manager —
emplacements vides écartés, erreur de lecture → liste vide, jamais d'échec visible. Les disques
sont rendus **tous**, y compris ceux en veille (`celsius: null`) : c'est ce qui garde la
numérotation stable d'une lecture à l'autre. `-n standby` fait sortir smartctl **avant** toute
lecture SMART sur un disque endormi (seul `CHECK POWER MODE` est envoyé, sans plateaux en
rotation) et `-d sat` coupe l'autodétection de type, dont le manuel de smartctl prévient qu'elle
peut réveiller le disque — **jamais** de `drivetemp` pour ça : ce pilote lit le SMART sans
regarder le mode d'alimentation. La température est lue dans `raw.string` (« 25 (0 17 0 0 0) »),
pas dans `raw.value` qui vaut l'entier 48 bits complet sur certains disques (ST4000VN008). `gablue-clean` traite une
sous-commande (`flatpak` : Flatpaks système inutilisés).
`gablue-btrfs-compress` pose ou retire le drapeau `compression=zstd` sur un montage Btrfs
(chemin revérifié contre `findmnt -t btrfs`) : il vaut pour les fichiers créés ensuite.
`gablue-nvme-thermal` lit et écrit HCTM (`set-feature -f 0x10 -s`) : `status` rend un JSON
(modèle, `mntmt`, seuils courants), `set`/`off` valident bornes et plages avant d'écrire ;
lecture comme écriture exigent root sur nvme-cli. `gablue-grub` expose `status`, `set 0|1|2`
et `unset` : `grubenv` est en 0700 root (même la lecture passe par root), et le helper
remonte `/boot` en écriture puis restaure son état (`mount`/`findmnt`). `gablue-bootnext` expose `list` (options `id<TAB>libellé<TAB>détail`, système principal exclu par le disque de `/boot/efi` ; les ESP sans entrée EFI sont montées en lecture seule pour trouver un chargeur shim/Windows/BOOTX64) et `boot <id>` : il revérifie l'identifiant (4 hexadécimaux existants, ou partition typée ESP), refuse le disque courant, crée au besoin l'entrée NVRAM puis restaure le BootOrder, arme `BootNext` et redémarre — le firmware le consomme une fois. UEFI uniquement : un démarrage hérité (MBR/CSM) n'est jamais proposé.
`gablue-secureboot`
expose `status` (JSON : EFI, Secure Boot, état de chaque certificat) et `enroll` : il pose la
demande MOK (`mokutil --timeout -1` puis `--import` des deux `.der` de
`/etc/pki/akmods/certs`, dossier 0700 root) avec le mot de passe public `gablue` de l'ISO ;
l'effet est au démarrage suivant, dans MokManager. `gablue-ryzenadj` expose `status` (JSON :
support, limite, état de l'unité), `set <n>` (45…110 °C : écrit la configuration puis active
l'unité) et `off` (retire la configuration et l'unité) ; `apply` n'est appelé que par
`gablue-ryzenadj.service` (oneshot, `ConditionPathExists=/etc/gablue/ryzenadj.conf`, démarré
par `enable --now` à la première pose) — ryzenadj perd sa limite au reboot, l'unité la
réapplique avant toute session, ce que l'autostart de `limitw --save` ne garantit pas.
Le CPU est reconnu au **fabricant** (`AuthenticAMD`), pas au mot « Ryzen » : l'échantillon
d'ingénierie de gen1 annonce « AMD Eng Sample » et refusait la limite (constaté 15/11/2026,
`ryzenadj -i` y lit pourtant la table du SMU) ; un `-f` refusé par le matériel remonte dans le
journal de la tâche, jamais masqué.
Aucun de ces helpers n'accepte d'argument
libre sans revérification : c'est la contrepartie du NOPASSWD. Scripts stockés 644, `+x` posé
par post-install.

### Just commands (/usr/share/ublue-os/just/)

- **Système** : `configure-grub`, `kernel-setup`, `mitigations-on/off`
- **Réseau** : `tailscale-up`, `ssh-on/off`, `toggle-wol`
- **GPU** : `toggle-i915-sleep-fix`, `configure-amd-hdmi21` (karg `amdgpu.dcfeaturemask=0x402` — HDMI 2.1 ; Bazzite `f92d411`, renommé de `configure-amd-vrr` par Bazzite `150cf40e`)
- **Gaming** : `scx-enable/disable`, `cpuid-fix-on/off`, `cpuid-emu-on/off` (persistant via `/etc/modprobe.d` + `/etc/modules-load.d`, blacklist kvm_amd)
- **Virtualisation** : `docker-enable/disable`, `dx-group`, `setup-kvmfr`, `libvirt-reset-cache` (cache capabilities libvirt, corrige « video model 'virtio' unsupported » dans virt-manager)
- **Gshine** : `gshine-enable/disable` (relaient `/usr/bin/gablue-gshine`, service utilisateur + linger pour tourner au boot sans session ouverte)
- **OpenCode** : `opencode-enable/disable` (relaient `/usr/bin/gablue-opencode`, unité utilisateur `opencode.service` + linger pour le serveur de fond et les automatisations au boot sans session ouverte ; `disable` ne coupe pas la session en cours)
- **Maintenance** : `brew-reset`, `pyenv-remove`, `snapshots-enable/disable`, `btrfs-compress`, `btrfs-compress-defrag`, `ssd-thermal-limit` (HCTM NVMe, interactif, persistant), `toggle-updates-all` (système + flatpaks + brew — contrairement à `toggle-updates` upstream sans brew), `fix-user-home` (corrige `/home/<user>` en `/var/home/<user>` dans `/etc/passwd` pour les installations antérieures au fix installateur `5bbde0a0` ; n'utilise pas `usermod` qui refuse tant que l'utilisateur a des processus, écrit en place sous `lckpwdf` sans déplacer de fichiers, exige `/home` -> `/var/home`, idempotent, reconnexion nécessaire pour `HOME`)
- **Affichage** : `kwin-display-reset` (met de côté avec horodatage `~/.config/kwinoutputconfig.json` + `/var/lib/plasmalogin/.config/kwinoutputconfig.json` — dépannage écran noir / hors portée au login). Règles VRR par application : livrées dans `/etc/xdg/kwinrulesrc`, appliquées seules par KWin 6.8 qui complète `[General] Order` avec tous les groupes présents (défauts système inclus, lus même en `NoGlobals`). L'ex-`vrr-fix` est retiré : il écrivait la clé legacy `[General] rules`, que KWin 6.8 traite comme liste exclusive et qui supprime donc les règles de fenêtre de l'utilisateur ; le nécessaire sur Plasma 6.7 (qui n'énumérait que par `rules`) est couvert par la montée en 6.8. **`wmclass` = ce que KWin voit réellement**, pas le nom du paquet Flatpak : une app Wayland native donne son *app id* (`org.kde.dolphin`), une app XWayland son *WM_CLASS* (`vlc` — le VLC 3 flatpak tourne sous X11, d'où un scintillement plein écran resté des mois avec une règle visant `org.videolan.VLC`, mesuré 21/11/2026 ; règle `vlc` posée + second groupe `vlc-wayland-vrr` pour un futur VLC 4). Vérification avant d'ajouter une app, deux mesures et pas de devinette : `WAYLAND_DEBUG=1 <app> 2>&1 | grep set_app_id` pour une app Wayland, `xprop -id <fenêtre> WM_CLASS` (fenêtre listée dans `_NET_CLIENT_LIST`) si elle tourne sous XWayland — une app qui n'émet aucun `set_app_id` est XWayland. Audit du 21/11/2026 sur cette base : `vlc`→`vlc`, `vacuumtube`→`rocks.shy.VacuumTube`, `qemu-system-`→`qemu` (app id du display GTK), `cool-retro-term` retirée (app absente) ; mesurées correctes déjà : `mpv`, `org.kde.dolphin`, `org.kde.konsole`, `gwenview`, `app.zen_browser.zen`, `org.telegram.desktop`, `io.freetubeapp.FreeTube`, `org.jellyfin.JellyfinDesktop`, `virt-manager`, `virt-viewer`, `gablue-tv` (`tvqt`), `com.moonlight_stream.Moonlight`, `gremote-client` (app id/WM_CLASS forcé dans le client pour la règle `gremote-vrr`). La source de vérité est **ce que KWin résout**, jamais le seul côté client : `glauncher` envoie `set_app_id("")` et KWin le voit pourtant en `resourceClass=glauncher` (dump KWin 21/11/2026, fenêtre plein écran mesurée) — sa règle marche, une trace `WAYLAND_DEBUG` seule aurait fait conclure l'inverse. Une app douteuse se tranche donc par un dump des fenêtres vues par KWin (script `workspace.windowList()` → `resourceClass`, dépose du résultat sur un service D-Bus jetable ou dans le presse-papier via `org.kde.klipper`), `xprop` ne valant que pour XWayland.
- **Rebase** : `gablue-rebase-*` pour changer de variante (le manager le fait par `/usr/libexec/gablue-rebase`, sans passer par ujust)

### Justfile (60-custom.just) — conventions d'écriture

**Format** :
```just
# Description de la commande
command-name:
    #!/usr/bin/bash
    echo "Hello World"
```

**Conventions** : kebab-case, shebang obligatoire, description sur une ligne avant la commande, indentation 4 espaces

**Gestion des subvolumes BTRFS** :
- `btrfs filesystem defrag -r` ne traverse pas les limites de subvolumes → `findmnt -t btrfs` filtré par UUID pour lister les points de montage individuels
- Fallback (disques externes, subvolumes non montés séparément) : `sudo btrfs subvolume list` + reconstruction des chemins
- Exclusions communes : `.beeshome` (BEES), `root*` (ostree système, reflinks), `*.snapshots` (snapper, reflinks)
- `btrfs-compress-defrag` exclut en plus `/var` et `var*` (risque reflinks Docker/Podman) — `btrfs-compress` (property set, safe) ne les exclut pas
- Filesystems par label (`findmnt -o TARGET,UUID,LABEL`) quand disponible ; parsing compression via `cut -d= -f2` (`btrfs property get` renvoie `compression=valeur`) ; `mapfile -t` pour lire les subvolumes

**Complétion bash** :
- `files/system/all/usr/share/bash-completion/completions/ujust` : surcharge la complétion buggy du paquet `ublue-os-just` (n'enregistrait jamais la complétion pour `ujust`) ; génère la liste via `ujust --summary`
