# trigger — `gpad-trigger` : déclencheur Home, combos, menu système

Petit démon C : lit les manettes evdev **sans grabbe**, ouvre l'overlay sur Home,
transforme Home+direction en combo, rescanne les manettes (2 s) et retire le
panneau si la manette disparaît. Il tient aussi l'inhibition d'écran. Lance
l'overlay avec `--console` pour le menu système.

## Home : le jeu le reçoit aussi, et c'est assumé

`gpad-trigger` lit la manette **sans grabbe**, et evdev livre chaque événement à
**tous** les lecteurs en même temps : quand Home ouvre le panneau, le jeu a déjà
reçu l'appui. Rien ne permet de le retirer. Comportement actuel, voulu :
**Home ouvre le panneau ET le jeu le voit**. De même Home referme le panneau
(`CLOSE (Home)`).

Un « double appui = Home pour le jeu, pas de menu » a été implémenté puis
**retiré** (16/11/2026) : le menu doit s'ouvrir à chaque appui.

**Home+L3 = Home laissé au jeu, rien chez nous** (24/11/2026) : certains jeux
ouvrent leur propre menu (ou l'overlay Steam) sur Home, et l'appui ouvrait donc
les deux. **L3** (`BTN_THUMBL`) tenu pendant Home marque le combo et supprime
**notre seule réaction** : aucun panneau au relâchement, aucun menu système au
maintien. Rien n'est filtré — Home et L3 partent au jeu comme avant (lecture
sans grab, aucun grab n'est pris). Sous l'option `shortcuts`, comme les autres
combos Home+bouton : `shortcuts=off` rend Home+L3 identique à Home seul. Depuis
le 29/11/2026 la règle vaut pour **toute** autre touche, pas seulement L3 — voir
« Home accompagné d'une autre touche : rien ».

Les mesures qui ferment le sujet « que le jeu ne voie rien sur un appui
simple » (16/11/2026, à revérifier si le noyau évolue) :

- **le grab est par périphérique** (`EVIOCGRAB`) : aucun moyen de retenir un seul
  bouton ; c'est pour ça que le panneau peut couper *toutes* les touches, mais
  pas seulement Home ;
- **réémettre dans le même nœud est hors de prix** : un cycle grab/ungrab coûte
  **14 ms** (`synchronize_rcu()` de `evdev_ungrab`) → 176 % de CPU à 125 Hz.
  L'injection dans le nœud n'est possible que grab relâché ;
- rester grabbé en permanence impose donc un **périphérique virtuel** (clone
  UHID, cf. Steam Input / inputtino) — écarté pour l'instant : pont
  bidirectionnel fragile (rapport BT `0x31` + CRC32, gâchettes adaptatives,
  vibration) ;
- `vpad` du banc d'essai **ne sait pas** vibrer et un nœud uinput naît en
  `root:root 0600` : ne pas compter dessus pour tester l'injection ou la manette.

Piège (résolu par l'intégration) : un second démon qui lit la manette en
continue tenait le nœud et `EVIOCGRAB` renvoyait `EBUSY` — le panneau n'isolait
plus rien, sans autre trace que `grab: EVIOCGRAB … Busy`. Il n'y a plus qu'un
seul lecteur : `gablue-pad.service` (l'ancien service manette est supprimé).

## Chemins installés

Le banc résout tout par rapport au binaire (`../recorder.sh`,
`../gate/padnodes.sh`…). Dans l'image, l'unité utilisateur exporte des chemins
absolus et le déclencheur les prend en priorité (`chemins_env()`) :
`RECORDER`, `SCREENSHOT`, `SCRIPTS`, `INHIBIT`, `MOUSE`, `REPLAY`, `PADNODES`,
`GPAD_GATE`, `KILLTHEMALL` (script partagé hors du dossier du service).

## Overlay résident : Home instantané

`gpad-trigger` lance l'overlay **une fois** au démarrage (si `menu` est actif),
en `--resident --ipc <socket>` ; les ouvertures passent ensuite par ce socket
Unix, plus par un `exec` :

- socket `$XDG_RUNTIME_DIR/gablue/gpad-<pid du trigger>.sock` (repli
  `/tmp/gablue-<uid>`) : **un par déclencheur**, le banc peut cohabiter avec le
  service ;
- `kbd <node>` : ouvre le clavier virtuel sur ce node (Home+carré) — c'est le
  **même** résident et le **même** grab, aucun transfert ; sans résident
  joignable, le déclencheur lance un overlay dédié `--clavier <node>` qui sort
  à la fermeture (sinon chaque appui laisserait un processus et sa surface) ;
- `open <node> <cibles js/hidraw…>` : node à grabber **et** cibles du gate,
  reposées à chaque ouverture — les `dev_t` changent à la reconnexion d'une
  manette, un résident les garderait périmées (le démon du gate est idempotent) ;
- le résident est prêt quand son socket apparaît ; le déclencheur l'attend
  (pas de 10 ms, plafond 3 s) avant sa boucle, pour que le premier Home soit
  déjà instantané ;
- résident mort (`SIGCHLD` le récolte) ou socket injoignable : `launch()`
  classique (exec), comportement d'avant, aucun trou de service ;
- **relance différée** : un résident mort (Wayland pas encore prêt au démarrage
  du service, par ex.) est retenté **une fois par minute** — un échec bloque le
  déclencheur jusqu'à 3 s, inutile de marteler ;
- **`PR_SET_PDEATHSIG(SIGTERM)`** dans l'enfant : le résident ne survit pas au
  déclencheur, sinon chaque redémarrage du service (`Restart=always`) laisserait
  un `gpad` fantôme avec sa surface Wayland et son socket ;
- menu système (`--console`) et vues `--focus` restent des overlays jetables :
  ils ne passent pas par le résident.

Mesuré de bout en bout au banc (vpad → trigger → IPC → tampon) : Home relâché →
`IPC open` traité en **0,4 ms**, premier tampon Wayland **11,5 ms** plus tard,
panneau en place ~200 ms (glissement 200 ms, inchangé), au lieu de ~470 ms avec
l'exec.

## Options (Gablue Manager)

`~/.config/gablue/gpad-options`, une ligne `clé=valeur`, **absente = on** :
`menu` (Home ouvre le panneau et le menu système), `shortcuts` (combos),
`inhibit` (pas de verrouillage d'écran). Le helper `/usr/bin/gablue-pad` écrit
le fichier puis envoie **SIGHUP** : le déclencheur relit et applique sans
redémarrage. `menu=off` laisse Home au jeu ; `shortcuts=off` n'empêche pas
Home seul d'ouvrir le panneau (les deux fonctions sont indépendantes).

## Gate

Si le socket existe (`GPAD_GATE`, sinon `/run/gablue-pad/gate.sock`), le
déclencheur calcule les nodes js/hidraw avec `padnodes.sh` **au démarrage et à
chaque changement de manettes** (jamais à chaque appui : le script coûte des
dizaines de ms) et les passe à l'overlay en `--gate` / `--gate-target`. Démon
absent : l'overlay reste utilisable, il n'isole simplement pas la manette.

## Home accompagné d'une autre touche : rien (29/11/2026)

Décision utilisateur : une touche pressée avec Home ne doit **jamais** ouvrir le
panneau ni le menu système. Avant, tout bouton sans combo — Croix, Rond,
Triangle, L1, R1 — retombait sur « Home seul » et le panneau s'ouvrait au
relâchement : un geste qui ne veut pas dire « menu » faisait un menu, une fois
sur deux selon l'ordre des appuis.

- **Deux sens couverts**, l'ordre des appuis n'étant pas garanti : touche
  pressée **pendant** que Home est tenu (branche fourre-tout, en fin de chaîne
  `else if`), et touche **déjà tenue** quand Home arrive
  (`autre_touche_tenue()` au `value 1` de `BTN_MODE`).
- **Horodatage obligatoire** (`TOUCHE_FRAICHE_MS` = 3 s) : quand l'overlay ou
  `gpad-mouse` tient le grab, le relâchement d'une touche ne nous parvient pas ;
  elle resterait « tenue » à vie et Home ne marcherait plus jamais. Une touche
  vue il y a plus de 3 s ne compte donc plus comme tenue.
- **Pavé tactile et stylets ignorés** (`BTN_TOUCH`, `BTN_TOOL_*`, `BTN_STYLUS…`) :
  une DualSense en émet à l'énumération (vécu au clavier visuel,
  `NOTIFY_SETTLE`) ; ils ne doivent pas annuler un Home.
- **`shortcuts=off` rend Home+touche identique à Home** (panneau au
  relâchement), comme Home+L3 : l'option coupe la règle avec les autres combos.
- Journalisé (`COMBO Home+touche 0x130 -> pas de panneau`) : c'est la trace qui
  rend la règle vérifiable au banc. Le tableau des touches tenues est remis à
  zéro à chaque changement de manettes (`oublier_touches`).

Banc : `run-home-muet-test.sh`, 7 scénarios, vpad + **faux résident Python** qui
journalise ce qu'il reçoit sur son socket (aucune fenêtre, aucun Wayland, HOME
et `XDG_RUNTIME_DIR` isolés) : Home seul → `IPC open` (témoin) ; Home+Croix
pressée pendant ; Croix tenue avant Home ; Home+Croix maintenu 1,6 s (ni
panneau ni `--console`) ; Home+L3 ; `shortcuts=off` → panneau ; Home+gauche →
l'enregistreur est bien appelé (la branche fourre-tout n'avale pas les combos
mappés). **Piège du banc** (29/11/2026) : `vpad` se retrouve dans `/sys` par son
nom, donc un vpad resté vivant d'un run précédent faisait lire SON node —
nom **unique par lancement** (`banc muet $$`) et vérification qu'aucun
processus du bac à sable ne survit (le banc sort en échec sinon).

## Combos Home + D-pad

Tous ne partent que si **Home est tenu** et qu'aucun panneau n'est ouvert
(`child < 0`) : un combo posé sur un appui simple n'a pas de sens, et Home seul
ouvre le panneau **au relâchement**.

**Ce qui n'ouvre JAMAIS le panneau** (26/11/2026) — quatre gardes dans la boucle,
toutes payées par le même vécu en session jeu (« un menu en plus du menu
système », et le panneau qui revient au relâchement d'un maintien) :

- un `value 1` alors que Home est **déjà tenu** est un rapport dupliqué du
  pilote (`HOME_DOUBLON_MS` = 1 s ; au-delà, c'est un appui neuf dont le
  relâchement nous a échappé). Il ne réarme **ni** le minuteur **ni**
  `combo_done` : réarmé, il remettait `console_done` à zéro (le menu système se
  relançait pendant le même maintien) et rouvrait le droit au panneau ;
- un **relâchement sans appui vu** est ignoré : l'overlay ou la console tenait
  le grab et a déjà consommé l'appui — c'est ce relâchement qui rouvrait le
  panneau ;
- l'ouverture au relâchement exige une durée **< `HOME_LONG_MS`** : au-delà
  c'est le menu système, et lui seul, même si un relâchement a été manqué ;
- l'appui est oublié quand l'overlay jetable sort (`on_chld`) ou quand la
  manette disparaît (rescan) — un appui dont le relâchement est parti au grab
  ne doit pas rester « tenu » à vie ;
- **Home accompagné d'une autre touche ne fait rien** (29/11/2026, ci-dessous).

Banc (`run-home-test.sh` pour le cycle Home→overlay→retour,
`run-home-muet-test.sh` pour la règle ci-dessous) : vpad sans manette physique
et sans Wayland.

**Deux lecteurs, un seul exécutant** : quand le panneau est ouvert, le résident
tient le grab et voit le combo le premier ; il le relâche, et ce déclencheur
relit les **mêmes** appuis — l'action partait donc deux fois (double bip au
démarrage du replay, bascule d'enregistrement annulée dans la seconde,
constaté le 21/11/2026 : deux `replay.sh start` à la même seconde). Chaque combo
prend d'abord un **jeton** (`$XDG_RUNTIME_DIR/gablue/gpad-combo`, créé en
`O_EXCL`, fenêtre 400 ms) : le premier qui le pose agit, l'autre se tait. Avant
d'agir, `panneau_ferme()` interroge le résident (`state` → `open`/`closed`),
envoie `close` si besoin et attend que la surface soit retirée — le panneau ne
se filme jamais dans le clip.

| Combo | Effet |
|---|---|
| Home + gauche | bascule l'**enregistrement** (`recorder.sh toggle`) — le buffer de replay est indépendant, il continue de tourner |
| Home + droite | capture d'écran (`screenshot.sh` → `gpad-shot`, son joué d'abord : ~40 ms de capture) |
| Home + haut | **replay** : démarre le buffer s'il est arrêté, **sauvegarde** s'il tourne (`replay.sh start`/`save`) — en arrière-plan, le bip + 0,35 s de silence + démarrage prennent ~1,2 s et le déclencheur doit rester à l'écoute du retour de Home |
| Home + bas | **arrête** le replay s'il tourne (`replay.sh stop`) ; sinon ouvre le panneau sur la ligne **FPS** (geste d'origine, aucune fonction perdue) |
| Home + R2 | **bascule jeu ⇄ application compagne** sans ouvrir le panneau (vers l'app) ; au bureau, fenêtre **suivante** de la pile |
| Home + L2 | même bascule en sens inverse (vers le jeu) ; au bureau, fenêtre **précédente** |
| Home + L3 | **rien de notre côté** : Home part au jeu (menu/overlay du jeu), le panneau ne s'ouvre pas et le maintien n'ouvre pas le menu système |
| Home + **toute autre touche** | **rien** (ni panneau, ni menu système) — Croix, Rond, Triangle, L1, R1… Voir « Home accompagné » |

Les deux gâchettes lisent `BTN_TR2`/`BTN_TL2` — le bouton **numérique** que le
noyau émet au seuil, pas `ABS_RZ`/`ABS_Z` : aucun seuil à choisir, et les
manettes qui n'exposent que le bouton (Xbox filaire) marchent pareil. Il n'y a **qu'une décision** : `do_bascule` envoie `bascule
<sens>` au résident, qui connaît les fenêtres, le canal KWin et la sourdine du
jeu (détail → `../AGENTS.md`). S'il n'y a pas encore de résident, il le démarre
(≤ 3 s une fois par session) puis la commande part ; le panneau ne s'ouvre
jamais.

`PAD_NODE` est transmis pour que la vibration parte sur la bonne manette.

**Sons** : départ = `beep.wav` (enregistrement et replay), arrêt =
`stop.wav` (enregistrement finalisé, ou buffer de replay déjà coupé — le son
n'entre donc ni dans le mp4 ni dans l'anneau). La **vibration** reste réservée à
la sauvegarde d'un replay : l'utiliser aussi pour l'arrêt d'un enregistrement
était ambigu (demandé le 21/11/2026). `GPAD_SANS_BIP=1` (commande `grec`, entrée
de menu, replay automatique) coupe les deux sons.

L'état du buffer est lu **sur la socket du démon** (`rec_etat` : un
`{"cmd":"status"}` d'une ligne, ~1 ms), pas avec `replay.sh status | grep
actif` : « **inactif** » contient « actif », donc ce test était toujours vrai et
Home+gauche sauvegardait au lieu d'enregistrer.

## Menu système (Home maintenu ~1,2 s)

Comme une vraie console : garder **Home** appuyé ouvre un **petit panneau
centré** (520×360) qui ne contient que des actions définitives.

| Ligne | Effet (après confirmation) |
|---|---|
| `TOUT FERMER` | `scripts/killthemall` (jeux Windows/Wine, émulateurs, LGP/AppImage montés) **puis** `scripts/fermer-applis` (les applis du menu Applications : ES-DE **avec l'émulateur qu'il a lancé**, VacuumTube, Gablue TV, Jellyfin) — contrairement à Home+SELECT qui ne fait que `killthemall` |
| `MANETTES BLUETOOTH` | ouvre la page `MANETTES` de l'overlay (appairage **manuel** : inventaire, scan à la demande borné, Synchroniser/Connecter/Déconnecter, oublier avec confirmation) — le menu système n'est plus bloquant, la page a son propre cycle (`gpad/AGENTS.md`) |
| `RECHERCHER UNE MANETTE` | lance le **scan Bluetooth manuel** + appairage automatique (même parcours que le mode jeu, sans timeout ni backoff) ; le menu se bloque sur son état jusqu'à `ARRETER LE SCAN` ou la connexion d'une manette |
| `DECONNECTER LA MANETTE` | seulement si la manette qui pilote est en **Bluetooth** |
| `FERMER LA SESSION` | `qdbus6 org.kde.Shutdown /Shutdown org.kde.Shutdown.logout` (fermeture propre des applications) ; repli `loginctl terminate-session $XDG_SESSION_ID` |
| `REDEMARRER` | `systemctl reboot` |
| `ETEINDRE` | `systemctl poweroff` |

- **Toutes demandent deux appuis** (armement rouge + `?`, navigation désarme).
- **Le menu se ferme avant d'agir** (`combo_apres`), comme le replay : le
  panneau ne doit ni rester à l'écran pendant l'extinction, ni se filmer.
  `DECONNECTER LA MANETTE` est la seule commande **lancée tout de suite**
  (détachée) en même temps que la fermeture : `gpad-trigger` tue le résident dès
  que la manette part, une action différée serait perdue.
- **Déconnexion Bluetooth non bloquante** (22/11/2026) : `bluetoothctl
  disconnect` était lancé avec `.output()` — le menu restait affiché jusqu'à la
  disparition effective de la manette (jusqu'à plusieurs secondes). Il part
  maintenant en `spawn()` détaché, le menu se retire immédiatement. Mesuré au
  banc avec un stub dormant 3 s : sortie du menu en **504 ms**, stub terminé
  3 s plus tard.
- **`FERMER LA SESSION` est différée** (`Apres::DeconnecterSession`, lancée
  après destruction de la surface) : le menu ne doit pas rester dessus pendant
  que les applications se ferment. Mesuré : sortie en **503 ms** puis
  `SYSTEME logout (<stub>)`.
- **Maintien alors que le panneau latéral est OUVERT** : `gpad-trigger` ne peut pas
  le voir — c'est l'overlay qui tient `EVIOCGRAB`, donc lui seul lit la manette.
  L'overlay vérifie le maintien **à chaque tour de boucle** (`surveiller_home`,
  seuil `HOME_LONG_MS` = 1,2 s, identique à `gpad-trigger`) ; au seuil il envoie
  **SIGUSR1** au pid de `gpad-trigger` (reçu en `GPAD_TRIGGER_PID`), affiche
  `HOME MAINTENU -> menu systeme`, puis **se ferme**. En **résident**, le
  signal part de `cacher()` **après** la fermeture (grab rendu) : le
  déclencheur n'a plus à attendre de sortie de processus. En jetable,
  `gpad-trigger` reçoit le signal, **attend sa sortie** (pad rendu) et lance
  `--console`. Mesuré :
  `HOME MAINTENU -> menu systeme` + `[gpad-trigger] demande de menu systeme
  (overlay)` + `SIGNAL -> fermeture` + `CONSOLE items=4`.
- **Bug de boucle corrigé (17/11/2026)** : `gpad-trigger` faisait
  `if (poll(...) <= 0) continue;`. Or `poll` renvoie **0** à chaque délai (50 ms)
  et **-1/EINTR** à chaque signal (SIGCHLD, SIGUSR1) : le bas de boucle — où
  vivent le maintien de Home et la demande de menu système — n'était donc
  jamais atteint sans événement manette. Le test est maintenant
  `if (r < 0 && errno != EINTR) continue;`.
- Bascule : **un maintien n'ouvre rien d'autre que le menu système**. Le panneau
  latéral n'est lancé qu'au **relâchement** d'un appui court ; à 1,2 s
  (`HOME_LONG_MS`) `gpad-trigger` lance directement `--console`. Sans ça, le
  panneau latéral apparaissait à 300 ms puis disparaissait quand le menu système
  prenait sa place (constaté à l'usage) — la « grâce de 300 ms » a été
  supprimée, un combo n'ayant plus de course avec le panneau.
- Si un panneau latéral est **déjà** ouvert (Home appuyé une seconde fois),
  `gpad-trigger` l'arrête (`SIGTERM`, fermeture propre : pad rendu + gate refermé),
  **attend sa sortie** puis lance le menu système. Une seule instance peut grabber la
  manette : relancer avant que l'ancienne ait rendu le pad donne `EBUSY`.
- Côté overlay, `--console` (drapeau interne, journaux `CONSOLE …`) = surface
  plein écran + cadre centré, **pas de KWin**, pas de nom de menu, pas d'en-tête de
  fenêtre, et **aucun titre** : quatre ou cinq lignes et l'aide (**centrée**).
  Le panneau latéral non plus n'a plus de titre `OVERLAY MANETTE` : le **nom du
  menu courant** s'affiche en bas (`nom_menu`, centré), plus de `L1 < PAGE > R1`
  en haut.
- Banc : `POWEROFF` / `REBOOT` / `LOGOUT` remplacent `systemctl` / la fermeture
  de session (le banc **ne doit jamais éteindre ni déconnecter la machine**),
  `KILLTHEMALL` et `BLUETOOTHCTL` comme d'habitude.

Mesuré (banc vpad, 22/11/2026) : Home tenu → `HOME maintenu -> menu systeme` +
`SIGNAL -> fermeture` + `CONSOLE items=4` (5 avec une manette Bluetooth) ;
`ARME TOUT FERMER` → `CONSOLE killthemall` + `GPAD_DOWN` + stub appelé ;
`ARME DECONNECTER LA MANETTE` → `BT DISCONNECT aa:bb:…` + sortie du menu en
**504 ms** (stub `bluetoothctl` dormant 3 s) ; `ARME FERMER LA SESSION` →
`CONSOLE fermeture de session` + `FENETRE RETIREE -> action differee` +
`SYSTEME logout (<stub>)` en **503 ms** ; `ARME REDEMARRER` → `SYSTEME reboot`
(stub).

## Manette Bluetooth : déconnexion depuis le menu système

L'entrée `DECONNECTER LA MANETTE` n'existe **que** dans le menu système, et
seulement si la manette qui pilote est en **Bluetooth** (jamais pour une manette
USB/filaire/virtuelle). Il n'y a **pas** d'entrée « quitter » : **B** ferme le
panneau, c'est tout.

- Détection : `/sys/class/input/eventN/device` (résolu) contient
  `/virtual/misc/uhid/` → Bluetooth ; l'adresse vient de `uniq`. Même règle que
  `padnodes.sh` (`transport=bt`). Vérifié sur la vraie DualSense :
  `BT 84:30:95:42:25:35`.
- Action : `bluetoothctl disconnect <mac>` (sans root), **lancé détaché**
  (`spawn`, jamais `output`) : la commande peut mettre une seconde à rendre la
  main, et l'attendre laissait le menu affiché jusqu'à la disparition effective
  de la manette (constaté le 22/11/2026). Le menu se retire d'abord, puis
  `gpad-trigger` enlève le panneau et le gate se referme, donc l'overlay ne peut
  pas rester avec une manette coupée.
- Hooks de banc : `PAD_BT_MAC=a4:ae:…` force la détection (manette virtuelle),
  `BLUETOOTHCTL=/chemin/stub` remplace l'outil. **Ne jamais déconnecter la
  vraie manette en test** : vérifier la détection et le stub suffisent.

## Écran : pas de verrouillage tant qu'une manette est connectée

`gpad-trigger` tient une inhibition `org.freedesktop.ScreenSaver.Inhibit` **tant
qu'au moins une manette est connectée** (comportement de l'ancien
`gamepadshortcuts`). Le helper `gpad-inhibit` garde la connexion D-Bus
ouverte — un `gdbus call` ponctuel rendrait le cookie mort à la sortie du
processus — et relâche (`UnInhibit`) sur EOF de son stdin, que `gpad-trigger` ferme
quand plus aucune manette n'est vue.

Mesuré (`dbus-monitor`) : même connexion émettrice, `Inhibit` → cookie 14118,
puis `UnInhibit uint32 14118` à la disparition de la manette ; helper à 0
processus ensuite.

Deux pièges payés, tous les deux dans `gpad-trigger` :

- **`FD_CLOEXEC` sur le tube** : sans lui, l'overlay (et chaque script forké)
  hérite du tube ; fermer notre copie ne produit **aucun EOF** et l'écran reste
  inhibé à vie (mesuré : `INHIBIT` sans jamais d'`UNINHIBIT`).
- **`poll(0 fd)` + `continue`** : quand la dernière manette partait, `poll`
  rendait 0 immédiatement et le `continue` sautait l'évaluation de
  l'inhibition. Elle est maintenant évaluée **avant** le `poll`, et le délai
  passe à 1 s sans manette (fini le spam « aucune manette »).

## Mesuré

| Mesure | Valeur |
|---|---|
| détection BT | `BT 84:30:95:42:25:35` sur la vraie DualSense ; rien sur une manette virtuelle |
| deuxième manette | ne pilote pas (0 événement) ; manette partie → panneau enlevé, gate refermé |
| Home maintenu | `HOME maintenu -> menu systeme` + `SIGNAL -> fermeture` + `CONSOLE items=4` |
| `FERMER LA SESSION` | menu retiré en 503 ms puis `SYSTEME logout (<stub LOGOUT>)` ; jamais testé en réel au banc |
| `DECONNECTER LA MANETTE` | menu retiré en 504 ms, `bluetoothctl` détaché (stub 3 s terminé après la sortie) |


## Scan Bluetooth et appairage automatique (mode jeu + scan manuel)

- **Déclenchement auto** : `gpad-trigger` lit le drapeau de session console
  `$XDG_RUNTIME_DIR/gablue/session-console` (posé par `gablue-gaming-session`,
  consommé par `session-start.sh` au retour Plasma ; `GPAD_MODE=console|desktop`
  force au banc). En session jeu **sans manette evdev** (`nf == 0`), il lance
  `gpad --bt-scan --auto --state <fichier>` (même binaire que l'overlay, aucun
  démon séparé) et `gpad --attente <fichier>` pour afficher l'état à l'écran
  (carte discrète en bas : « Recherche de manette… », nom trouvé, appairage,
  connexion, « Manette connectée »). Hors session jeu (bureau Plasma) : **aucun
  scan automatique**. Dès qu'une manette revient (`nf > 0`), le scan auto et
  l'overlay d'attente sont coupés (l'état `connected` reste affiché ~1,5 s) ;
  le helper laisse aussi une manette evdev apparaître avant de retenter.
- **Délais** : le helper auto boucle sur des scans bornés de **20 s** puis une
  pause de **5 s** (`GPAD_BT_SCAN_SECS`, `GPAD_BT_PAUSE_SECS` au banc), jusqu'à
  une connexion ; un helper mort/verrouillé est retenté après 5 s. Le scan
  manuel, lui, tourne **sans timeout ni pause** jusqu'à `ARRETER LE SCAN` ou la
  connexion d'une manette.
- **Filtrage strict** (crate partagé `src/gablue-pads`, appelé par `gpad/src/btscan.rs`) : jamais un téléphone, casque,
  souris ou clavier. Une manette est retenue par l'icône BlueZ `input-gaming`,
  la classe Bluetooth joystick/gamepad (`0x0504`/`0x0508`), l'apparence GATT
  joystick/gamepad, un vendor de manette connu + HID, ou un nom de famille
  connue (DualSense/DualShock/Xbox/Switch Pro/Joy-Con/8BitDo/Stadia…). Une
  icône non-gaming, une classe audio/téléphone/ordinateur ou un clavier/souris
  est refusée ; chaque appareil ignoré est journalisé **une seule fois**
  (`IGNORE <mac> (<nom>) : <raison>`).
- **Appairage** : une manette **déjà appairée** est reconnectée immédiatement
  (`trust` + `connect`, jamais de re-pairing) et passe **avant** les inconnues :
  ces dernières attendent une grâce de 1 s (`GPAD_BT_GRACE_MS`) pendant que le
  scan continue. Ensuite `pair --agent NoInputNoOutput` → `trust` → `connect`.
  Échec : journalisé, même MAC mis en cooldown 30 s, le scan continue.
- **Arrêt et propreté** : `gpad --bt-scan` coupe `bluetoothctl` (scan radio) dès
  la connexion, publie `phase=connected`, puis se fait arrêter par
  `gpad-trigger` (auto) ou par le menu au succès ; le verrou `flock`
  (`<état>.lock`) empêche deux helpers de scanner ensemble et est **partagé**
  avec la page `MANETTES` de l'overlay (qui coupe un helper vivant avant de le
  prendre) : jamais deux scans radio concurrents. Le parsing, le filtre, les
  actions et les `PR_SET_PDEATHSIG` viennent du crate partagé
  `src/gablue-pads` (utilisé aussi par glauncher). Les enfants portent
  `PR_SET_PDEATHSIG` : la sortie de session/fermeture du service ne laisse ni
  helper ni `bluetoothctl` derrière. État partagé :
  `$XDG_RUNTIME_DIR/gablue/gpad-btscan.state` (`pid=`, `mode=`, `phase=`,
  `mac=`, `nom=`, `trouves=`, `message=`), surcharge `GPAD_BT_STATE`.
- **Page Manettes de l'overlay** : `MANETTES BLUETOOTH` (accueil ou menu
  système) ouvre l'appairage manuel dans `gpad` (`gpad/AGENTS.md`, TK-22) :
  inventaire, scan borné à la demande avec arrêt, action explicite par manette
  (Synchroniser/Connecter/Déconnecter) et oublier avec confirmation. Elle ne
  scanne que sur geste, ne lance aucun appairage sur simple découverte et
  utilise le même verrou `flock`/crate BlueZ que le helper.
- **Menu de scan manuel** : `RECHERCHER UNE MANETTE` lance le même helper en
  `--manual` ; le menu système se réduit alors à l'état du scan, au compteur
  d'appareils trouvés et à `ARRETER LE SCAN`, et **bloque toute sortie**
  (Échap/B, clic hors menu, changement de page, inactivité, Home court) tant
  que le scan tourne. Seuls `ARRETER LE SCAN` (coupe le helper proprement et
  rend la sortie) ou la connexion d'une manette (succès affiché puis fermeture
  auto ~1,2 s) libèrent. Un SIGTERM de session/sortie de service coupe le scan.
- **Hooks de banc** : `BLUETOOTHCTL=/chemin/stub` remplace BlueZ (jamais la
  vraie radio en test), `GPAD_BT_STATE` isole l'état, `GPAD_BT_SCAN` et
  `GPAD_ATTENTE` remplacent les deux enfants (défaut : le binaire overlay),
  `GPAD_MODE=console|desktop` force le mode. Script rejouable :
  `run-bt-scan-test.sh` (stub `bluetoothctl`, `GPAD_BIN`). Vérifié au banc headless
  (gamescope, `vpad` + stub `bluetoothctl`) : téléphone/casque/souris ignorés
  une fois, seule la DualSense est appairée/connectée, état `connected` puis
  arrêt ; scan manuel bloquant B/R1, `ARRETER LE SCAN` puis B rend la sortie ;
  succès fermant le menu ; desktop sans scan auto ; session jeu sans manette
  lançant scan + overlay, coupés à la réapparition d'une manette et sans
  processus restant à la fermeture du déclencheur.
