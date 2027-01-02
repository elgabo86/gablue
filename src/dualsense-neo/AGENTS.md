# dualsense-neo — audio DualSense en Bluetooth

Driver audio en espace utilisateur (Rust, workspace `dualsense-neo` amont
v0.1.0, MIT/Apache-2.0, provenance et patchs → `NOTICE`) : quand la manette
`054C:0CE6` est connectée en Bluetooth, expose dans PipeWire :

| Nœud | Usage |
|---|---|
| `DualSense (Bluetooth)` (Audio/Sink) | haut-parleur interne, ou jack 3.5 mm suivi automatiquement |
| `DualSense Internal Microphone (Bluetooth)` (Audio/Source, `ds-mic`) | micro interne, toujours présent ; ne diffuse que si un client capture et que le micro n'est pas muet |
| `DualSense Headset Microphone (Bluetooth)` (Audio/Source, `ds-mic-headset`) | micro du casque, ajouté/retiré à chaud selon le bit `status.mic` (détection micro casque) ; anneau PCM dédié, alimenté en même temps que l'interne quand les deux sont capturés |

Chaque source a son anneau PCM : le lecteur pousse le même flux Opus décodé
dans ceux des sources actives. La **route micro matérielle** voyage dans
`AudioControl` bits 0-1 (0 auto, 1 interne, 2 casque, 3 désactivé) de chaque
rapport `0x31` : `routing_audio(seq, target, volume, pre_gain, mic_select)`.
Le writer choisit 1 si seule la source interne est capturée, 2 si seule la
source casque l'est, 0 au repos (dernière route si les deux) et réémet le
routage dès que la sélection change. Ajout/retrait de la source casque dans
`graph::run` via un canal `pipewire::channel` lecteur → boucle (sans couper le
sink audio) ; validé en réel 01/01/2027 (deux sources présentes casque micro
branché, noms à chaud, reconnaissance vocale `dstest` sur la source interne).

Le service `dualsense-neo.service` (utilisateur) est déclenché au branchement
par la règle udev `99-gablue-controller-audio.rules`
(`ENV{HID_ID}=="0005:0000054C:00000CE6"` → `SYSTEMD_USER_WANTS+=dualsense-neo.service`)
et, si la manette est déjà là au login, par le **path unit**
`dualsense-neo.path` (activé globalement,
`PathExistsGlob=/sys/bus/hid/devices/0005:054C:0CE6.*`, uhid Bluetooth
seulement). Le path unit seul **ne déclenche pas un branchement en cours de
session** : systemd surveille par inotify et sysfs/kernfs n'émet aucun
événement à la création du nœud HID (vécu 31/12/2026). Le service lance
`dualsense-neo daemon --target auto --no-haptics --buffer-ms 50
--exit-on-disconnect` (haptique non exposé : seuls haut-parleur + micro) et
s'arrête seul à la déconnexion. Sans manette, **aucun processus résident**.

**MAC du contrôleur sur les nœuds PipeWire (02/01/2027)** : tous les nœuds
(`dualsense-neo`, `ds-mic`, `ds-mic-headset`, `ds-haptics`) reçoivent la
propriété `gablue.controller.mac` = `HID_UNIQ` en minuscules
(`Device::uniq()`, `device.rs`, transmis à `graph::run`). Le script WirePlumber
`gablue-hide-usb-when-bt.lua` compare cette MAC à `device.serial` de la carte
USB (MAC exposée par la règle udev `99-gablue-controller-audio.rules` +
`/usr/libexec/gablue-usb-mac` depuis le HID Sony USB frère) pour ne masquer que
la carte USB de la même manette ; deux DualSense, une BT + une USB, gardent
leur carte USB visible. Sans cette propriété, le script retombe sur l'ancien
masquage global par type.

**Veille du flux (`--idle-ms`, défaut 2000)** : quand l'anneau audio et
l'anneau haptique sont vides et qu'aucune capture micro n'est active depuis
`idle_ms`, le writer **cesse tout rapport `0x35`** — plus aucun trafic
Bluetooth pour un sink que rien n'utilise (le sink reste enregistré dans
PipeWire). Il sonde toutes les 5 ms (le callback RT ne peut pas réveiller un
condvar) ; au premier son, à la première trame haptique ou la première
capture micro, il renvoie le routage `0x31`, repasse en prébuffer et reprend
(le fade-in/déclick existant évite le clic). Un changement de jack pendant la
pause envoie quand même le `0x31` de routage. `--idle-ms 0` désactive la
pause (ancien comportement : silence continu à ~31 Ko/s).

Ressources mesurées (30/12/2026, manette BT connectée, RTKit actif) :
- daemon superviseur : ~4,9 Mo RSS, 2 threads, ~0 % CPU (sondage 500 ms) ;
- processus sink : ~11–12 Mo RSS, 6 threads, ~0,5–0,6 % CPU en lecture comme
  au repos (writer cadencé à 93,75 Hz ; Opus encode/décode) ;
- micro : décodé et remonté seulement quand un client capture ET que le micro
  n'est pas muet ; haptique désactivé (`--no-haptics`, pas de ring dédié).
Sans manette, seuls le path unit systemd (aucun processus) et le module
kernel patché (~30 Ko de code en plus du driver in-tree remplacé) restent.

## USB vs Bluetooth

- **USB** : rien à faire côté driver, le kernel expose une carte son UAC1
  (`DualSense wireless controller (PS5)`) avec les profils UCM2. La règle
  WirePlumber `files/system/all/usr/share/wireplumber/wireplumber.conf.d/60-dualsense.conf`
  sélectionne `Default (Mic, Speaker)` (ou Headphones) au lieu du profil
  `Direct` 4 canaux, priorité 2000 par défaut dans alsa-ucm-conf. Le script
  `gablue-dualsense-jack.lua` (`62-gablue-dualsense-jack.conf`) bascule
  automatiquement sur le profil `Headphones` quand un casque est branché dans
  la manette (sinon le profil mémorisé mono `Mic, Speaker` restait actif : son
  canal droit seul → une seule oreille) et revient au haut-parleur au retrait.
  L'override UCM `DualSense-PS5-HiFi.conf` met le mixer `PCM Playback Volume` à
  100 à chaque activation du profil (défaut carte à 78/100 → casque très faible
  même à 100 % dans PipeWire). Le réglage WirePlumber
  `linking.pause-playback = false` (63-…) evite que la recréation du sink coupe
  les lecteurs MPRIS (Audacious) au changement de profil. Détail →
  `files/system/AGENTS.md` § WirePlumber.
- **Bluetooth + câble USB (charge)** : le sink/source BT porte
  `priority.session=1500`, au-dessus de la carte USB UCM (1100) → PipeWire
  garde le Bluetooth par défaut ; le câble ne sert qu'à charger. La carte USB
  reste visible dans la liste KDE (choix explicite possible).
- **Micro USB** : le bouton mute physique est géré par `hid-playstation`
  (bouton → `POWER_SAVE_CONTROL.MIC_MUTE` + LED) ; la capture USB passe par
  ALSA, le bouton coupe réellement le micro (vérifié 30/12/2026 : bit mute à 1
  → RMS 0, retour à 0 → son). **Gablue inverse la LED** (patch kernel,
  `src/hid-playstation-kmod/NOTICE`) : LED allumée = micro actif, LED éteinte =
  micro muet ; état initial à la connexion : LED éteinte, micro muet. Vaut
  aussi pour le micro Bluetooth (le bit `MIC_MUTE` du rapport `0x31` reste
  cohérent : 1 = muet = LED éteinte).

## Haut-parleur interne mono : mix des deux canaux (31/12/2026)

Le flux Opus est stéréo, mais le chemin de sortie du **haut-parleur interne**
est `3 = X-X-R` (le contrôleur ne route que le canal **droit** vers le
transducteur ; le jack reste `0 = L-R-X`, stéréo). Sans traitement, tout
contenu panné à gauche était donc perdu sur le haut-parleur (constaté en direct
sur VacuumTube : moniteur stéréo RMS L≈3176 / R≈3005, seul R jouait).
`ReportStream::produce` (`sink.rs`) applique `downmix_stereo_to_mono` —
`(L+R)/2` dupliqué sur les deux canaux — **uniquement quand la cible est
`Target::Speaker`** ; le jack n'est pas touché. Test unitaire
`speaker_downmix_keeps_left_only_content_on_right_channel`. Le haut-parleur
USB est déjà un sink mono (downmix PipeWire / UCM), rien à faire côté daemon.

## Micro Bluetooth et dépendance kernel OBLIGATOIRE

Le micro BT voyage dans le **même rapport HID `0x31`** que la manette (bit 1
de l'octet 1). Le `hid-playstation` in-tree ne distingue pas cette variante et
parse les trames micro comme un état manette → **entrées fantômes** (~100/s)
qui déclenchent les combos gpad/Steam, et clignotement du mute à ~50 Hz.
D'où le module patché `src/hid-playstation-kmod/` (installé en
`/lib/modules/<ver>/extra/hid-playstation.ko`, voir son `NOTICE` et
`files/scripts/AGENTS.md`). Ne jamais exposer/activer le micro BT sans ce
module : constaté sur cette machine le 30/12/2026 (applications lancées en
rafale, test arrêté).

Trame micro : le rapport `0x31` fait 78 octets mais la trame Opus utile est
**exactement 71 octets à l'offset 3** (3 d'en-tête + 71 Opus + 4 octets de
queue à ignorer) ; passer les 75 octets restants au décodeur transforme la
voix en souffle (décoder `inbuf[3..3 + 71]`).

Côté driver, le mute/LED micro restent au kernel : `control::routing_audio()`
ne touche ni `POWER_SAVE_CONTROL` ni `MIC_MUTE_LED` ; le writer lit
`Status.mic_muted` (status[1] bit 2 du rapport `0x31` BT) et n'émet le masque
micro `0xFF` (bit 0 de la sous-trame `0x11`) que si une application capture et
que le bouton n'est pas muet.

**Exemption du gate pendant le menu (31/12/2026)** : le gate BPF de
`gablue-pad` coupe les lectures `hidraw` des manettes pendant l'overlay ; il
exempte le processus de `comm` `dualsense-neo` **et le thread lecteur de
`comm` `ds-reader`** (`est_audio_manette()` dans
`src/gablue-pad/gate/gpad-gate.bpf.c` — `bpf_get_current_comm()` voit le
`comm` du thread appelant, pas celui du processus ; le nom `ds-reader` est posé
dans `sink.rs` et `source.rs`). Sans l'exemption de `ds-reader`, le reader
prenait `EAGAIN` → le sink quittait → plus de son et sink absent de la page
`OPTIONS AUDIO` (constaté le 02/01/2027 : le son coupait toujours malgré
l'exemption de `dualsense-neo` seul). Ne pas renommer le binaire/service ni les
threads `ds-reader` sans mettre à jour le gate.

**Lecture hidraw du reader (`sink.rs`, 31/12/2026)** : ne jamais quitter le
`reader_loop` en silence sur une erreur de lecture — une seule erreur (EINTR
ou hoquet BT) tuait le décodeur Opus micro pour de bon : sink et capture
actifs, trames micro reçues, mais source `ds-mic` à zéro jusqu'au redémarrage
du service (symptôme : micro mort aussi dans l'applet KDE). EINTR est retenté,
EOF et toute autre erreur sont journalisés puis propagés (`reader thread
error`) avec `request_shutdown()` : le daemon relance le sink. Test unitaire
`interrupted_hidraw_read_is_retried_not_fatal`.

## Applet son KDE et latence

- **Volume meters PlasmaPA-VolumeMeter (KDE 6.8+)** : ouvrir l'applet crée des
  captures `stream.monitor=true` à `node.rate=1/25` sur toutes les sources,
  moniteurs de sinks compris. Sans protection, PipeWire rattache notre graphe
  virtuel (sans driver matériel) au premier driver actif (HDMI/ALSA) : le sink
  n'est plus ordonnancé, le son coupe et VacuumTube s'arrête tant que l'applet
  est ouvert. Fix : `node.group="pipewire.dummy"` sur le sink et la source
  (`graph.rs`) → notre graphe reste sur Dummy-Driver avec son quantum 480.
  Ne pas retirer : testé 30/12/2026, toutes captures 25 Hz confondues
  (0 underrun).
- **Latence** : deux étages, ne pas en oublier un.
  - côté hôte, `--buffer-ms` (défaut amont 150 ms) réglé à **50 ms** dans le
    service et le script de test ; 50 ms tient sans underrun avec RTKit
    (40 ms = 1 underrun en 10 s). Le journal dualsense-neo affiche
    `ring-underruns`/`rebuffers`/`stalls` ;
  - côté manette, `control::AUDIO_BUFFER_DEPTH` (octet 9 du sous-paquet `0x11`)
    = **`0x40`** (~50–75 ms). La valeur upstream `0xFF` tamponnait **~200 ms**
    dans le firmware (mesures ds5-native, firmware 06.30) ; `0x10` (~28 ms) et
    `0x20` (~40 ms) donnent des sacades constantes sur le lien de cette
    machine. Validé à l'oreille le 30/12/2026 (comparaison DS4 BT).

## Build et installation (image Gablue)

- Étape jetée `dualsense-neo-build` (Containerfile) → `build-dualsense-neo` :
  `cargo build --release --locked`, binaire `/out/dualsense-neo` copié en
  `/usr/bin/dualsense-neo`. Dépendances de build : `clang18-devel` +
  `LIBCLANG_PATH=/usr/lib64/llvm18/lib` (bindgen 0.69.5 casse avec clang 23 de
  f45, `spa_pod_builder` opaque), `pipewire-devel`, `opus-devel`, `cmake`.
  Runtime : `pipewire-libs` et `opus` déjà dans l'image.
- Unité utilisateur : `files/system/all/usr/lib/systemd/user/dualsense-neo.service`,
  activée par `systemctl --global enable` dans `files/scripts/systemd`.
- Accès hidraw : règle udev existante `ublue-os-udev-rules`
  (`71-sony-controllers.rules`, `KERNELS=="*054C:0CE6*"`, `TAG+="uaccess"`)
  — pas de règle Gablue en double.

## Tests (banc)

Bip 440 Hz à faible amplitude (amplitude 2000, sink à 30 % pour rester
discret), capture micro BT en parallèle (`parecord` sur la source `ds-mic`
pendant que `dualsense-neo sink` tourne), avec le module patché chargé :

- boucle haut-parleur → micro : le micro capte le bip, RMS continue ;
- bouton mute (BT, vérifié 30/12/2026) : bit `MIC_MUTE` du rapport `0x31`
  (octet status bit 2) à 1 → capture en pause, WAV muet (RMS 0) ; second
  appui → bit 0 → capture reprise. Avec l'inversion Gablue du kernel, la LED
  du bouton allumée = micro actif (bit 0) et LED éteinte = micro muet (bit 1) ;
- module patché : aucune entrée fantôme, status stable (plus de clignotement
  à ~50 Hz), micro continu.

Limites : DualSense `054C:0CE6` seulement (Edge `0DF2` non testée) ; haptiques
désactivées dans le service ; le haut-parleur est mono et petit (le jack 3.5 mm
est la voie Hi-Fi).
