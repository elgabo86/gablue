# gpad — l'overlay (Rust, wayland-client brut + layer-shell + shm)

Surface `zwlr_layer_shell_v1` (layer overlay, région d'entrée vide : la souris
traverse), manette grabée en evdev pendant l'ouverture, rendu 100 % main dans un
buffer shm (aucun toolkit). Deux habillages : **RETRO** (police bitmap 5×7
embarquée) et **MODERNE** (Noto Sans TTF + glyphes de manette Xelu, embarqués
dans `assets/`). Contrat des gestes et liste des composants : `AGENTS.md` racine.

## Réglages : l'accueil, puis deux catégories

Le menu **est** le panneau : aucune fenêtre secondaire. L'accueil porte **les
gestes du quotidien à plat** (volumes, mode souris, clavier, capture écran /
enregistrement / replay) puis **deux catégories** de réglages : `OPTIONS
D'AFFICHAGE`, `OPTIONS DE CAPTURE`. `SYSTEME` a été **retirée le 25/11/2026**
(demande de l'utilisateur) : ses lignes vivent dans le **menu système** (Home
maintenu) et deux chemins pour les mêmes sorties n'apportaient rien. Une
catégorie n'existe que si
elle porte **au moins trois lignes propres** — un domaine d'une ou deux lignes
n'a pas de page, ses lignes sont sur l'accueil (réorganisé le 24/11/2026 :
`JEU`, `FENETRES`, `SON`, `PERF` et `MANETTE` ont disparu). On navigue
(haut/bas, D-pad **ou** stick gauche), `A` ouvre une catégorie, `B` revient à
l'accueil ; chaque ligne de réglage se manipule **au gauche/droite**, appliquée
**immédiatement** — rien à valider.

| Section / ligne | Curseur | Effet |
|---|---|---|
| `ACCUEIL` / `VOLUME GENERAL` | 21 crans, 0..100 % | ±5 % par cran (`pactl`, sink par défaut) ; **A = muet / non muet** (le niveau est conservé) |
| `ACCUEIL` / `VOLUME JEU` | idem, sur le flux du jeu | visible seulement si le jeu émet du son : flux rattaché au jeu par **les mêmes liens que sa fenêtre** (`jeu_de` : PID publié, descendant, environnement `GWINE_WGP_FILE`/`LGPACK_FILE`, session — cette dernière coupée ici : en console tout le poste la partage), donc indépendant du général |
| `ACCUEIL` / `VOLUME APP` | idem, sur l'application compagne | visible seulement si une vidéo à côté émet du son : flux **du PID de la fenêtre de l'app** (ou d'un descendant), à défaut de nom reconnu (`VacuumTube`, `Jellyfin`, `tvqt`/`gablue-tv`, `YouTube` — `audio::est_compagne`). Le PID est indispensable : `tvqt` joue par un `mpv` enfant et son flux s'appelle « mpv » (vécu 29/11/2026) |
| `AFFICHAGE` / `MANGOHUD` | 3 positions, `MASQUE` **à gauche** → `PAR DEFAUT` → `HORIZONTAL` | `mangohud.sh set-vue` — **même source que le dialogue « MangoHud… » de Gablue Manager** (`${XDG_CONFIG_HOME:-~/.config}/MangoHud/MangoHud.conf`), voir plus bas |
| `AFFICHAGE` / `FPS` | 7 positions, `30` → `48` → `60` → `90` → `120` → `165` → `INF` | `mangohud.sh set-fps` ; une limite **hors crans** (MangoJuice, dialogue « MangoHud… » de Gablue Manager) est affichée **telle quelle** et le curseur se pose sur le cran le plus proche — le premier gauche/droite repart de la vraie valeur (`refresh_mangohud` → `fps_reel`) |
| `AFFICHAGE` / `VRR` | **interrupteur** (A) | VRR **automatique** (Adaptive Sync de KWin) sur toutes les sorties capables ↔ désactivé : `vrr.sh toggle` → `kscreen-doctor output.<nom>.vrrpolicy.automatic\|never` |
| `CAPTURE` / `QUALITE` | 5 positions, 1..5 (**3**) | `qualite` dans `recorder.conf` (QP par niveau, qualité constante : `../../gablue-rec/AGENTS.md`) |
| `CAPTURE` / `CODEC` | 2 positions, **`H.264`** → `H.265` | `codec` ; H.264 par défaut **pour que le fichier s'ouvre partout** |
| `CAPTURE` / `RESOLUTION` | 4 positions, `720P` → `1080P` → `1440P` → **`SOURCE`** | `resolution` (`1280x720`, `1920x1080`, `2560x1440`, `source`) ; `SOURCE` par défaut (natif), les tailles fixes servent au partage léger |
| `CAPTURE` / `FPS REC` | 4 positions, **`60`** → `120` → `144` → `FLIPS` | `fps` (plafond d'émission ; `flips` = taux réel des flips) |
| `CAPTURE` / `CURSEUR` | 2 positions, **`MASQUE`** → `AFFICHE` | `curseur` (affiché = v2, non implémenté) |
| `CAPTURE` / `DUREE REPLAY` | 5 positions, `15` → **`30`** → `60` → `120` → `300` s | `replay_sec` dans `recorder.conf` (le démon relit le fichier seul) |
| `CAPTURE` / `REPLAY AUTOMATIQUE` | **interrupteur** (A) | `auto_replay` (défaut **off**) : démarre le buffer dès qu'un `.lgp`/`.wgp` tourne |
| `AFFICHAGE` / `PRIORITE ACTIVE` | **interrupteur** (A) | « optimiser au premier plan » : `cpu.weight` **×100** (10 000) **et** VRAM réservée (`dmem.low` = capacité de chaque GPU) pour l'app de la fenêtre active ↔ désactivé : `booster.sh toggle` → `autostart` dans `~/.config/kcgroupsrc` + `systemctl --user restart\|stop plasma-foreground-booster.service` |
| `AFFICHAGE` / `STYLE RETRO` / `STYLE MODERNE` | **interrupteur** (A) | le libellé porte le style courant (OFF = retro, ON = moderne), appliqué **à chaud** + écrit dans `~/.config/gablue/gpad-style` |

`AFFICHAGE` **a absorbé `PERF`** (24/11/2026) : HUD, limite de FPS, VRR,
priorité CPU et style sont le même sujet — ce qu'on voit, et à quelle vitesse.
Les sorties (`TOUT FERMER`, modes de session, extinction) ne vivent plus que
dans le **menu système** (Home maintenu, `menu_systeme`).

`PRIORITE ACTIVE` n'est pas du CPU seul (vérifié le 24/11/2026 sur
`foreground_booster`, variante *dmemcg* : `cpu.weight` 100 → **10 000** et
`dmem.low` 0 → **capacité VRAM des GPU**, rien d'autre — ni `io.weight`, ni
`memory.low`, ni quota). Et c'est **par unité systemd**, pas par fenêtre :
`GetUnitByPID` rend l'unité qui *englobe* le pid, donc un jeu lancé depuis
Konsole est boosté dans le scope du terminal (aucun `systemd-run` dans gwine,
lgplaunch ni glauncher), et en session console tout — KWin, glauncher, jeu —
vit dans `session-N.scope` : le boost porte alors sur la session entière.
Sous pression VRAM, c'est le vrai gain pour un jeu ; le CPU n'est qu'une part
relative, sans plafond.

- Les lignes `CAPTURE` et `REPLAY` écrivent `~/.config/gablue/recorder.conf` :
  le démon en **surveille le `mtime`** (poll 500 ms), donc aucune socket à
  connaître, aucun `reload` à envoyer. Un changement de codec pendant un
  enregistrement est **différé** (`pending` dans `status`, l'overlay l'affiche).
- La ligne s'appelle **`PRIORITE ACTIVE`**, pas « optimiser au premier plan » :
  à l'échelle 3 la police bitmap avance de 6 × échelle, donc **18 caractères**
  tiennent dans les 340 px utiles et `text_fit` **tronque** (il ne réduit pas) —
  le libellé exact demandé (24 caractères) finissait en « OPTIMISER AU PREMI.. ».
  Le nom reste court depuis que `PERF` a été absorbé par `AFFICHAGE` : une
  ligne ne fait pas une phrase, le libellé dit l'effet.
- **MangoHud n'a qu'une source** : `${XDG_CONFIG_HOME:-~/.config}/MangoHud/MangoHud.conf`
  (même chemin que MangoHud, sans repli sur `~/.config` quand `XDG_CONFIG_HOME`
  est posé), réglée
  ici ou par le dialogue « MangoHud… » de Gablue Manager (mêmes trois vues,
  mêmes clés `no_display` / `horizontal` / `fps_limit`). Les lanceurs gwine et
  LGP ne posent plus leurs propres clés (`mangohud`, `mangohud_layout`,
  `fps_limit` dans leurs fichiers d'options) : en `MANGOHUD_CONFIG` elles
  gagnaient clé par clé et masquaient donc ce réglage au lancement. Toute
  évolution de la sémantique se fait **des deux côtés** (`mangohud.sh` ↔
  `local.write_mangohud_conf`).
- L'état affiché est **relu** dans `~/.config/kcgroupsrc` (`booster.sh get`,
  au démarrage et après chaque bascule), jamais un cache : la clé peut avoir
  changé depuis Gablue Manager, qui écrit la même. **Clé absente = activé**
  (défaut de Plasma, et la lecture de Gablue Manager dit pareil).

- Chaque ligne de réglage est plus haute (86 px au lieu de 46) : nom à gauche,
  valeur à droite, **curseur** dessous. Toutes les valeurs sont au **même corps**
  (échelle 2) : `60 %`, `30`, `30 s`, `Masqué`, `Moderne` — à l'échelle 3 le
  volume et les FPS écrasaient les autres lignes (constaté).
- **Curseur façon Plasma** : sillon arrondi continu (6 px de haut, bouts ronds),
  rempli jusqu'à la poignée, poignée ronde de 16 px à liseré sombre. **Pas de
  graduations** (Plasma n'en a pas ; la valeur est écrite à droite).
- **Un seul jeu de centres** pour le sillon, le remplissage et la poignée
  (`centre(i) = x + 8 + i*pas`, pas = `(w-16)/(n-1)`) : les graduations
  partaient de `x + pas*i` et la poignée de `x + pas*i + 9`, elle flottait donc
  ~6 px à droite de son repère — flagrant sur les curseurs à 3 crans.
- Le sillon non rempli (`piste`) doit **se voir sur le panneau sombre** : à
  `0x1e2832` il se confondait avec le fond et l'on ne voyait que la poignée
  (constaté en RETRO) → `0x2c3846`.
- Sur la ligne **sélectionnée**, le curseur prend les variantes
  `curseur_*_sur` (poignée bleue à contour sombre sur la pastille claire) : une
  poignée blanche sur pastille blanche ne se voyait pas.
- **États à deux valeurs = interrupteur**, pas un mot : `REPLAY`,
  `MODE SOURIS`, `PLEIN ECRAN` (page FENETRE) affichent une
  pastille `interrupteur()` (rail `rail`, bouton clair, glissé à gauche/droite).
  Le rail doit être plus clair que le panneau, sinon seul le bouton se voit.
- Les valeurs **butent** aux extrémités : un curseur ne repart pas à zéro.
- Haut/bas **continuent de naviguer** même sur une ligne de réglage : on se
  pose, on règle, on repart.
- Abandonné en cours de route : `FPS 60/120` (libellé remplacé par `FPS` +
  valeur), sous-vues plein panneau, **panneau secondaire coulissant** (le
  demandé est « dans le menu même » : ne pas y revenir). Marge layer-shell :
  **positive honorée** (bordure mesurée à x=1600 pour `--test-margin 480`),
  **négative ignorée** par KWin → le panneau glisse par décalage du **dessin**.
- `GPAD_SON_DEMO=1` : deux flux audio factices (jeu 80 %, app 35 %) posés par
  `refresh_sons` — banc visuel des trois volumes de l'accueil sans lancer un jeu
  et une vidéo.
- `FOCUS fps|mango|volume|capture|fin|bascule|accueil` : le panneau s'ouvre
  sur la ligne visée, curseur dessus (`fps`/`mango`/`capture`/`fin` dans leur
  **catégorie**, `volume`/`bascule` sur l'**accueil** depuis le 24/11/2026).
  Mesuré : `FOCUS fps` → catégorie `AFFICHAGE`, `FPS` sélectionné.
  Mesuré aussi : `FOCUS mango` puis stick droite → `vue=horizontal` ;
  `FOCUS accueil` photographie l'accueil (banc).
- `GPAD_MODE=console|desktop` force le mode de session (banc) ; sans lui, il
  vient de `XDG_SESSION_DESKTOP`/`XDG_CURRENT_DESKTOP` comme dans le launcher.

Mesuré : `VOLUME` 50 → 60 → 55 % (`pactl`), `A` → `MUTE true` puis
`MUTE false` ; `MANGOHUD` gauche → `vue=masque` ; `FPS` gauche → `fps=165` ;
**D-pad** gauche/droite → même effet que le stick.

## Pages : MENU, APPLICATIONS (L1/R1) et catégories

Deux pages de premier niveau dans le même panneau : `MENU` (les catégories,
défaut) et `APPLICATIONS`. **R1 avance, L1 recule** (elles allaient dans le
même sens) ; une catégorie et la liste des fenêtres sont des **allers-retours** :
`B` (ou `L1`/`R1`) en sort vers la page qui l'a ouverte au lieu de fermer le
panneau, et activer une fenêtre y revient aussi (`fen_retour`). La sélection est propre à chaque page, la liste
affichée est celle de la page courante (`liste()`), et la navigation saute les
entrées non sélectionnables (`pas_selectable()` ; aujourd'hui toutes le sont,
l'en-tête compris). Deux sous-pages hors cycle : **FENETRE** (actions de la
fenêtre active) et **FENETRES** (liste) — on y entre par l'en-tête ou par
`CHOISIR FENETRE`, on en sort par `B`.

**Changement de page animé** : le **contenu** glisse horizontalement (l'ancienne
page sort d'un côté, la nouvelle entre de l'autre, 180 ms) ; l'en-tête de
fenêtre et le pied ne bougent pas. Le dessin passe par `Canvas::ox` (décalage)
et `Canvas::clip` (découpe) : la liste est dessinée **deux fois** pendant
l'animation, avec `self.page` permuté entre les deux. Le `poll` descend à 8 ms
tant que `pdep` tourne.

**Titre de page** : sous le nom de la fenêtre (18 px plus bas, avec de l'air
avant la liste), le nom de la page **centré** en échelle 3 (`MENU`,
`OPTIONS D'AFFICHAGE`, `OPTIONS DE CAPTURE`, `OPTIONS AUDIO`, `APPLIS`,
`FENÊTRE`, `FENÊTRES`, `SORTIE`) avec un
**filet d'accent dégradé
de chaque côté** (`filet_fondu_inv` à gauche, `filet_fondu` à droite), **2 px
d'épaisseur** et alpha 0xBB : à 1 px et 0x66 le filet disparaissait sur le
papier peint (constaté « pas assez visible »). Pas de pastille dans le titre.

**Suivi de page** : un **rond** par page de premier niveau (`ORDRE_PAGES` :
`ACCUEIL`, `APPLIS` ; 9 px, écart 9), la courante pleine en accent et grossie
de 2 px, les autres en `rail`. Des carrés à l'origine — le titre n'en veut plus,
le suivi reste, en ronds (demandé). Ni une catégorie ni les sous-pages
`FENÊTRE`/`FENÊTRES` n'ont de rond à elles : c'est la page qui les a ouvertes
qui reste allumée (`page_cycle()`).

**Page `MENU` (accueil) — un tableau de bord, plus un sommaire de catégories.**
L'accueil portait huit sous-menus, dont trois à une ou deux lignes : un appui
pour un geste. Depuis le 24/11/2026 il mêle **les gestes du quotidien à plat**
et trois catégories de réglages (chevron au bord droit) :

```
BUREAU
[en-tête fenêtre active]   (bouton : ouvre la page FENETRE)
VOLUME GENERAL · VOLUME JEU · VOLUME APP   (les deux derniers : si le flux existe)
MODE SOURIS · CLAVIER VIRTUEL · MANETTES BLUETOOTH · OPTIONS AUDIO · OPTIONS RESEAU
CAPTURE ECRAN · ENREGISTRER · ACTIVER LE REPLAY · SAUVER REPLAY (si le buffer tourne)
OPTIONS D'AFFICHAGE ▸  FPS MAX · MANGOHUD · VRR · PRIORITE ACTIVE · STYLE
OPTIONS DE CAPTURE  ▸  — VIDEO —  QUALITE · CODEC · RESOLUTION · FPS REC · CURSEUR · DUREE REPLAY · REPLAY AUTOMATIQUE
                        — IMAGE —  FORMAT PHOTO · QUALITE PHOTO

CONSOLE (GablueGaming)
FERMER LE JEU | FERMER L'APPLICATION   (selon la fenêtre active ; absente si
                                        c'est un LANCEUR de jeux : glauncher, ES-DE)
RELANCER LE JEU                         (si un jeu tourne : ferme puis relance)
FERMER YOUTUBE | FERMER GABLUE TV | FERMER JELLYFIN   (app compagne ouverte
                                        derrière le jeu ; libellé dynamique)
BASCULER SUR L'APPLICATION | BASCULER SUR LE JEU | BASCULER SUR GLAUNCHER
  (dès qu'une app compagne est ouverte : jeu ET app, ou app seule ⇄ glauncher)
VOLUME GENERAL · VOLUME JEU · VOLUME APP   (curseur posé ICI à l'ouverture)
MODE SOURIS · CLAVIER VIRTUEL · MANETTES BLUETOOTH · OPTIONS AUDIO · OPTIONS RESEAU
CAPTURE ECRAN · ENREGISTRER · ACTIVER LE REPLAY · SAUVER REPLAY (si le buffer tourne)
OPTIONS D'AFFICHAGE ▸ …   OPTIONS DE CAPTURE ▸ …
(les sorties sont dans le menu système, Home maintenu : plus de catégorie SYSTEME)
```

Pourquoi : `MODE SOURIS`, `CAPTURE ECRAN` et `ENREGISTRER` sont des **gestes
de partie**, pas des réglages — ils ne doivent pas coûter un sous-menu. Les
**volumes ouvrent la liste**, juste sous le nom de la fenêtre : c'est le seul
réglage qu'on touche en jouant (demandé le 25/11/2026).
**Mode jeu : `RELANCER LE JEU` et fermeture de l'app compagne** (31/12/2026).
Quand un jeu tourne (`fenetre_jeu` ou `jeu_publie`), l'accueil console porte
`RELANCER LE JEU` juste sous la ligne de fermeture : confirmation armée (comme
`FERMER LE JEU`), puis l'action **ferme le jeu** (mêmes signaux que
`arreter_jeu`, partagé avec `forcer_fermeture`) et relance le même jeu par
`glauncher --launch <paquet>` (mêmes options propres au jeu, plein écran KWin
et `running.txt` ; repli sur la cmdline gwine/lgplaunch ou
`gablue-steam-run -- …`). Un script détaché `scripts/relancer-jeu` attend la
mort des anciens PID (démontage du paquet) puis lance la commande dans une
portée `systemd-run --user` pour que le jeu ne meure pas avec le service
`gablue-pad`. Le jeu relancé n'a pas de fenêtre de bibliothèque : l'ancien
glauncher revient derrière, le nouveau lanceur headless force le plein écran.
Une application compagne ouverte **derrière le jeu** (YOUTUBE, GABLUE TV,
JELLYFIN) ajoute `Entree::FermerAppli` (`FERMER YOUTUBE`, `FERMER GABLUE TV`,
`FERMER JELLYFIN` selon `nom_compagne_fenetre`, confirmation armée) qui ferme
son arbre de PID sans toucher au jeu ; quand l'app compagne est elle-même
active, la ligne `FERMER L'APPLICATION` prend le même libellé dynamique.
`FermerAppli` n'existe qu'en **console** et pas au bureau.
**Au bureau, `RELANCER LE JEU` vit dans la page `FENETRE`** (02/01/2027),
juste sous `FERMER`, uniquement quand l'application active est un
`.wgp`/`.lgp` (jeu publié par gwine/lgplaunch, lien `jeu` de la fenêtre) :
même confirmation armée, même action (`relancer_jeu`), qui ne tue et ne
relance que les publications de CE jeu (`meme_jeu`), jamais un autre jeu
publié. La liste est reconstruite par `maj_fenetre_menu` dès que `jeu` change,
sans perdre la ligne sélectionnée.

`FERMER` et `PLEIN ECRAN` **ne sont plus sur l'accueil du BUREAU** (demandé le
25/11/2026) : ce sont des actions de la fenêtre, elles vivent dans la page
`FENETRE` (A sur l'en-tête) — sans fenêtre active, l'accueil n'a ainsi aucune
ligne sans cible. En **console** (`GablueGaming`), l'en-tête n'est PAS un
bouton (page sans objet en jeu) et `FERMER` monte sur la première ligne ;
`PLEIN ECRAN` et `CHOISIR FENETRE` n'y existent pas (tout est plein écran, et
la liste des fenêtres n'apporte rien). Le mode est déduit de
`XDG_SESSION_DESKTOP`/`XDG_CURRENT_DESKTOP` (`GPAD_MODE` pour le banc), jamais
d'un réglage.

**Séparateurs de section** (`Entree::Titre`) : la page CAPTURE en porte deux,
`VIDEO` puis `IMAGE` (25/11/2026 : les réglages de `gpad-rec` et ceux des
captures d'écran n'ont rien à voir et se lisaient d'un seul bloc). Ce sont de
petits libellés de 34 px, **non sélectionnables** : `pas_selectable` les saute
et `premier_action` ne s'y arrête pas, donc le curseur ne tombe jamais dessus.
Une page ne commence jamais par l'un d'eux (test).

**Toutes les lignes d'une valeur ont la même hauteur** (46 px ; seuls les
réglages à curseur montent à 86) : les catégories étaient à 56, d'où un écart entre elles qui ne ressemblait à aucune
autre ligne (constaté le 25/11/2026). Une catégorie se reconnaît à son
**chevron**, pas à sa hauteur.

Mécanique : `Entree::SousMenu(libellé, Cat)` + `Page::Categorie(Cat)` ;
`A` ouvre, `B` revient à l'accueil **le curseur sur la catégorie quittée**,
`L1`/`R1` sortent d'une catégorie vers la page de premier niveau. Le contenu
est figé dans `cat_items` à l'entrée ; l'accueil, lui, est reconstruit par
`maj_accueil` (bascule, `SAUVER REPLAY`, volumes : rien de mort sur la page),
et **l'entrée d'une catégorie ne glisse pas** : l'animation de `aller_page`
rejoue l'ancienne liste en changeant `page`, or toutes les catégories partagent
`cat_items` — l'ancienne serait peinte avec le contenu de la nouvelle.
L'en-tête de fenêtre (`Entree::Fenetre`, hauteur nulle) est en tête de CHAQUE
catégorie du bureau : il reste sélectionnable là (en console il n'existe pas).
Le gate BPF suit le **panneau**,
jamais la profondeur du menu : entrer dans une catégorie ne rouvre rien. Le menu
système (`--console`, Home maintenu) reste une liste plate : ses cinq actions
irréversibles n'ont pas besoin de sous-menus.

**Un réglage = un vrai contrôle, jamais du texte nu****Un réglage = un vrai contrôle, jamais du texte nu** : les énumérations
(`QUALITE`, `CODEC`, `RESOLUTION`, `FPS` de CAPTURE, comme `VOLUME`/`FPS`/
`DUREE`)
prennent la **valeur à droite + le curseur gradué dessous** (ligne de 86 px), et
le **`CURSEUR` est un interrupteur** comme `VRR`, `REPLAY AUTOMATIQUE`, `PRIORITE`,
`STYLE` (ligne de 46 px). `FPS` (capture) liste **AUTO en tête** (valeur par
défaut, `flips`), puis les cadences bornées croissantes. Toute ligne de CAPTURE en simple libellé/valeur jure
avec le reste du panneau.

Avec ces lignes hautes, la page **défile même en 1440p** (`reg_top` + barre de
position à droite). `liste_budget()` se déduit du **haut réel de l'aide du bas**
(pas d'un 90/180 approximatif) et une ligne n'est dessinée que si elle tient
**entièrement** : sinon les dernières lignes passaient sous les commandes
(« Naviguer / Menu / Fenêtre », constaté 21/11/2026 avec les sliders de CAPTURE).
Corollaire : les lignes sorties en haut (`i < reg_top`) ne doivent **pas**
avancer `y` — les compter faisait démarrer la fenêtre visible à `y0 + dessus`
au lieu de `y0`, la dernière option finissait derrière l'aide et les pastilles,
et le test de fin ne pouvait plus se déclencher. Le cas court (1080p) se vérifie
avec `GPAD_TEST_BUDGET`, le bas de liste avec `--focus fin`.

L'en-tête est le **premier élément de chaque page** (`Entree::Fenetre`) : il est
donc sélectionnable partout. **À l'ouverture, le curseur est sur la fenêtre
active** (`index_entete()`) — c'est ce qu'on regarde en premier, et `A` y ouvre
la page `FENÊTRE` (demandé). **Sans fenêtre active** (info KWin entièrement
vide : titre **et** classe), le panneau ouvre **`APPLICATIONS`** avec son
premier élément : la page ACTIONS n'aurait aucune cible (demandé). Une fenêtre
sans titre mais avec sa classe (Project Midas) reste une fenêtre : elle garde
ses actions, et la classe sert de nom. Une page atteinte par **L1/R1** s'ouvre,
elle, sur son **contenu** (`premier_action()`) ; `--focus` (Home+bas) garde la
ligne qu'il impose (`focus_impose`).

En **session console** (`session_console`, distinct du drapeau `--console` du
menu système), le curseur se pose sur **`VOLUME GENERAL`** à l'ouverture :
l'accueil y commence par `FERMER`, et un appui réflexe en ouvrant ne doit pas
fermer le jeu (demandé le 25/11/2026). `curseur_console` porte cette décision ;
la boucle ne touche pas non plus à la page/au curseur en console. Vécu le
26/11/2026 : le test portait sur `self.console` (le drapeau), jamais posé sur
le panneau latéral — le panneau ouvrait donc sur `FERMER`, et
`index_entete().unwrap_or(0)` y retombait aussi faute d'en-tête.

Le choix se fait **dans la boucle**, pas au démarrage : l'info de fenêtre arrive
par D-Bus ~100 ms après le lancement, et décider plus tôt ouvrait
`APPLICATIONS` alors qu'une fenêtre était active (constaté). `page_initiale`
passe à vrai au premier `Info` reçu (`recu`) ou après une grâce de **600 ms**
(garantit un panneau utilisable même sans KWin). En **résident**, pas de
grâce : le script pousse depuis le démarrage de la session, attendre ne
servirait qu'à montrer la page ACTIONS par défaut pendant que le panneau est
déjà visible, puis à basculer sèchement sur APPLIS (vécu gen1 20/11/2026,
script `wininfo` jamais chargé).
Ordre retenu : la fenêtre active, **ses volumes** — la seule chose qu'on règle
en jouant —, ses gestes (pointer, capturer), puis les réglages (on les change
une fois). Ses actions destructrices (`FERMER`, `PLEIN ECRAN`) sont dans sa
page, pas ici (25/11/2026). Aucun séparateur sur l'accueil : les catégories se
reconnaissent à leur chevron, et toutes les lignes ont la même hauteur.

**Page `APPLICATIONS`** — voir ci-dessous.

| Ligne | Fenêtre reconnue (class/desktop) | Lancement (si absente) |
|---|---|---|
| `GLAUNCHER` | `glauncher` | `scripts/toggle-glauncher` → `/usr/bin/glauncher --fullscreen` (plein écran **même depuis le bureau** ; sans le drapeau le launcher y ouvre une fenêtre) |
| `EMULATIONSTATION` | `esde`, `es-de`, `emulationstation` | `scripts/toggle-es` → `~/AppImages/esde.appimage` (plein écran par nature ; **lanceur de jeux**, masqué pendant une partie comme `GLAUNCHER`) |
| `STEAM` | `steam` **à l'identique**, ou desktopFileName `com.valvesoftware.Steam` | `scripts/toggle-steam` → `flatpak run com.valvesoftware.Steam -bigpicture` (**lanceur de jeux**, masqué pendant une partie comme `GLAUNCHER`) |
| `YOUTUBE` | `vacuumtube` | `scripts/toggle-yt` → `flatpak run … --fullscreen` |
| `GABLUE TV` | `tvqt`, `gablue_tv`, `gablue-tv` | `scripts/toggle-tv` → `/usr/bin/tvqt --fullscreen` |
| `JELLYFIN` | `jellyfin` | `scripts/toggle-jellyfin` → `flatpak run … --fullscreen` (ligne **ajoutée seulement si** `flatpak list --app` le contient) |

- **Un appui sur une appli DÉJÀ OUVERTE l'amène au premier plan, elle ne la
  ferme jamais** (l'ancienne bascule la tuait — pénible en usage manette). Le
  panneau lit les fenêtres (`lire_fenetres`, même `lister.js` que la page
  Fenêtres, sans changer de page), cherche une fenêtre dont la class ou le
  desktopFileName contient un motif de `appli_correspond`, puis active son UUID
  (`activer_par_uuid`, le script KWin de la page Fenêtres). Statut `YOUTUBE:
  ACTIVE`. **Steam échappe à la sous-chaîne** : sa class est comparée à
  l'identique (`steam`), sinon `steam_app_<appid>` — la class d'un jeu Steam —
  ferait activer le jeu au lieu de Big Picture.
- **Les lanceurs de jeux (`GLAUNCHER`, `EMULATIONSTATION`, `STEAM`)
  disparaissent de la liste tant qu'un jeu tourne** (`maj_applis`, relue à
  chaque passe du panneau visible, `lire_jeux_actifs`). Ouvrir la bibliothèque,
  ES-DE **ou Steam** par-dessus un jeu plein écran laissait un écran noir et
  interrompait la partie (signalé le 29/11/2026) : ce sont des lanceurs, pas des
  applis compagnes. L'appui est en plus refusé si la ligne était encore
  affichée le temps d'une passe (`GLAUNCHER: JEU EN COURS`,
  `EMULATIONSTATION: JEU EN COURS`, `STEAM: JEU EN COURS`). Un jeu Steam n'est
  vu par cette règle que s'il est **déclaré** (`gablue-steam-run` écrit le même
  `running.txt`) ; sinon c'est la confirmation ci-dessous qui protège.
- **Un seul frontend vivant** (07/12/2026) : ouvrir `STEAM` ferme ES-DE et
  l'inverse — `frontend_remplace` le dit, `fermer-applis` l'applique en
  épargnant la cible. La **bibliothèque** n'en ferme aucun : `fermer-applis`
  reçoit `GLAUNCHER,STEAM` (liste de `sauf` séparée par des virgules), sinon
  `BASCULER SUR GLAUNCHER` tuerait Big Picture et le jeu Steam en cours.
  **Si le frontend qui va être fermé a un jeu à l'écran**, la ligne s'arme
  (« STEAM A UN JEU — A POUR FERMER ET LANCER … ») : ni Steam ni ES-DE ne
  publient de `running.txt` propres, la seule preuve est une **fenêtre dont le
  PID descend de celle du frontend** (`frontend_joue`), et le second appui
  consomme comme les sorties de session. Sans fenêtre descendante, la
  permutation reste immédiate (pas de confirmation sur le geste courant).
- **Une seule application compagne à la fois en session console** : avant
  d'activer ou de lancer une appli, `fermer-applis <nom>` ferme les autres
  (ES-DE, **Steam**, VacuumTube, Gablue TV, Jellyfin) en **épargnant** celle
  qu'on ouvre (argument `sauf` du script, qui accepte une **liste** séparée par
  des virgules : la bibliothèque épargne `GLAUNCHER,STEAM`). Fermer Steam
  emporte Big Picture **et son jeu en cours** (`flatpak kill`) : c'est ce qui
  rend la permutation des frontends vraie, et c'est pour ça que la
  bibliothèque, elle, l'épargne. Plusieurs apps pouvaient tourner ensemble en
  mode jeu (signalé le 29/11/2026). Au bureau, rien n'est fermé : plusieurs apps
  y sont normales. **ES-DE part avec son émulateur** : `fermer-applis` tue
  l'**arbre** de processus (le runtime AppImage ne pousse que `es-de` et
  `squashfuse` ; l'émulateur est un enfant de `es-de`), enfants d'abord, TERM
  puis KILL borné à 1 s, et démonte le squashfuse. Tuer le seul runtime
  laissait le frontend, l'émulateur et le montage vivants — vérifié sur gen1 le
  29/11/2026 (fermeture réelle de l'AppImage, `sauf` qui épargne l'arbre).
- **Une appli ouverte depuis cette page coupe le son du jeu** (`couper_jeu_si_actif`) :
  sans ça les deux sonnaient ensemble, alors que `BASCULER` le faisait déjà
  (signalé le 29/11/2026). Le son est rendu quand l'app compagne disparaît
  (`refresh_bascule`, sans attendre un geste).
- **Le panneau se ferme dès qu'on a choisi une appli** (`request_close` après
  l'activation comme après le lancement) : c'est un menu de lancement, il n'a
  rien à rester par-dessus le jeu ou l'appli qu'on vient d'ouvrir. Une entrée
  sans script (`RIEN A FAIRE`) le laisse ouvert — rien n'a été lancé. Un appui
  ignoré (même appli dans les 2,5 s) ne le ferme pas non plus.
- Le script `toggle-*` n'est appelé que si **aucune** fenêtre ne correspond
  (appli pas encore démarrée, ou KWin injoignable) : détaché, le panneau ne se
  fige pas, statut `YOUTUBE: LANCEMENT`. Les scripts **ne tuent plus rien** :
  si l'appli tourne mais que sa fenêtre n'a pas été reconnue, ils répondent
  « deja ouverte » au lieu de fermer une seconde fois par surprise.
- **Doublon d'appui** : un second A sur la même appli dans les 2,5 s est ignoré
  (`DEJA EN COURS`) — l'appli n'est pas encore visible pour `pgrep`, le script
  la relancerait.
- **Plein écran** : `tvqt` ne passe en plein écran que sur `--fullscreen`
  (`gablue_tv/app.py`), `VacuumTube` et Jellyfin Desktop l'ont aussi (vérifié
  par `flatpak run org.jellyfin.JellyfinDesktop --help`). Mesuré : `tvqt
  --fullscreen` → `WIN … fs=true Gablue TV | gablue-tv`.
- Dossier des scripts fourni par `SCRIPTS` (exporté par `run-gpad.sh`) ;
  `TVQT` et `ESDE` surchargeables pour tester au banc sans lancer les vraies
  applis.
- Mesuré : `APPLIS 4` ici (client Jellyfin installé) ; `PAGE Applis` →
  `SELECT YOUTUBE` → `APPLI YOUTUBE active uuid=… ok=true` (fenêtre factice
  `vacuumtube` ramenée au premier plan) ; sans fenêtre → `APPLI …/toggle-tv` ;
  icônes : `ICONE appli … -> trouvee` pour les quatre.

## Clavier virtuel

Le clavier vit **dans le résident** (`src/clavier.rs`), pas dans un second
binaire : il garde le grab déjà tenu, donc aucun transfert de manette, aucun
`exec`, aucune animation KWin — et il se ferme sans quitter le processus. Il
s'ouvre par l'IPC (`kbd <node>`) ou par `--clavier <node>` (repli du
déclencheur : un seul usage, puis sortie, sinon chaque appui laisserait un
overlay orphelin).

- **Surface dédiée à la taille du panneau**, transparente,
  `keyboard_interactivity = None` + région d'entrée vide : le focus reste à la
  fenêtre active et la souris traverse. Elle est ancrée en haut à gauche et
  **déplacée par marges layer-shell** : KWin ne réagit qu'à `marginsChanged`
  (`scheduleRearrange`), sans configure et sans renvoyer de tampon.
- **`set_margin` prend `(top, right, bottom, left)`** — pas l'ordre du CSS. Se
  tromper donne un panneau collé au bord gauche qui ne bouge qu'en vertical
  (la valeur de X part dans la marge haute), et ça ressemble à un bug de
  compositeur : vérifier l'ordre avant tout le reste.
- **Le déplacement se calcule par TOUR DE BOUCLE (8 ms pendant qu'on pousse),
  jamais à l'arrivée d'un évènement.** Une manette Bluetooth n'émet que ~25
  rapports par seconde : en bougeant sur évènement, le panneau avançait par
  bonds de 25 pas/s (« on dirait du 25 fps », constaté). Le `poll` passe à 8 ms
  dès que le stick sort de la zone morte (`Clavier::mouvement_actif`), et
  `bouger()` intègre le `dt` réel — c'est exactement ce que faisait le
  prototype, fluide.
- **Ne JAMAIS élargir cette surface à l'écran** en dessinant le panneau dedans
  (première version, à ne pas refaire) : à chaque nouveau tampon KWin fait
  `im.convertTo()` sur **toute l'image** (`GLTexture::update`) — 3,7 M pixels
  par image en 1440p, d'où un déplacement qui saccade. Le dessin du panneau
  coûte 0,31 ms (`--bench-clavier`), le coût était donc bien côté compositeur.
  Une surface pleine taille n'a qu'un intérêt : apprendre la taille **logique**
  de l'écran (sonde au premier `configure`, puis on rétrécit) — c'est ce qui
  évite de supposer un facteur d'échelle.
- **Frappe par clavier uinput** (`gablue-clavier`, créé au premier usage —
  350 ms d'enregistrement, gardé toute la session) : le noyau livre les touches
  à la fenêtre active comme un clavier USB. KWin n'implémente pas
  `zwp_virtual_keyboard_v1`, d'où ce chemin. Toujours envoyer le `SYN_REPORT`
  du **relâchement**, même sans modificateur : sans lui la touche reste
  enfoncée côté noyau et KWin la répète (10 Entrées pour un appui, constaté).
- **Table dérivée du keymap XKB** de la session (`xkbcommon`, `kxkbrc`, puis
  `GPAD_CLAVIER_LAYOUT`/`GPAD_CLAVIER_VARIANT` pour le banc) : 4 niveaux
  affichés, accents morts marqués, `code evdev = keycode XKB − 8`. Aucune table
  en dur, donc ch-DE marche sans code. Seule exception : la **couche NAV**
  (Échap n'y est pas, il est sur la rangée spéciale ; Suppr, Inser, Début, Fin,
  Page préc./suiv., flèches et F1-F12) est une table statique — ce sont des
  touches de navigation, pas des caractères, aucun keymap ne les fournit.
- **Couche NAV** (case `NAV` + pastille d'en-tête, comme le `?123` d'un
  téléphone) : elle remplace les 4 rangées de lettres et **garde la rangée
  spéciale**, donc NAV et ÉCHAP restent atteignables depuis les deux pages (un
  panneau sans NAV ne reviendrait jamais aux lettres). Même nombre de rangées
  que la page des lettres : la hauteur ne bouge pas. Libellés en mots
  (`GAUCHE`, `PGPREC`) et pas en symboles : Noto Sans n'est pas garanti de
  porter les flèches. `Etat::basculer_nav` **borne le curseur** sur la nouvelle
  page — sans ça il désignerait une case inexistante, dessinée nulle part, et
  Croix taperait hors table (test `bascule_nav_borne_le_curseur`).
- **Échap existe** (rangée spéciale, `Genre::Echap`) : Rond **ferme le
  clavier**, il n'annule pas une boîte de dialogue — l'ancienne justification
  (« Rond ferme, le clavier n'en a pas besoin ») confondait les deux. La
  rangée spéciale porte aussi **ALT collante** (Alt+Tab avec START, Alt+flèche
  = historique) ; `TAB` et `ENTREE` en ont été retirés (doublons exacts de
  START et R2) pour lui faire de la place, et l'ESPACE est passé de 150 à
  132 px : le panneau reste **707×367**.
- **Tampon = panneau** (707×367) : on repeint entièrement à chaque image
  (~0,3 ms, 0,2 ms sur la couche NAV), et un déplacement ne redessine **rien**
  (seules les marges changent, le tampon n'est pas renvoyé).
  `--bench-clavier --dump-clavier <préfixe>` écrit les deux pages en PPM pour
  l'inspection visuelle (le tampon est opaque : le dump ne dépend d'aucun
  compositeur).
- **Retour visuel de frappe** (`Etat::presse`, `PRESSE_DUREE` 120 ms) : la
  touche frappée s'allume en **aplat d'accent + liseré clair** et s'éteint
  seule. Il en fallait un : Croix tape la touche **sélectionnée**, donc la
  frappe ne changeait rien à l'écran (l'état « sélection » était déjà là).
  Les touches spéciales suivent (Carré → `RETOUR`, Triangle → `ESPACE`, R2 →
  `ENTREE`, START → `TAB`) ; 120 ms couvre la répétition (80 ms), donc une
  touche tenue reste allumée tant qu'elle tape. **L1/R1 n'ont pas de case** :
  c'est le rappel `L1/R1 CURSEUR TEXTE` du pied qui s'allume, en **pastille
  d'accent** (texte sombre), seul retour possible — l'effet, lui, est dans la
  fenêtre active. `tick()` redessine tant que le flash vit (puis une dernière
  fois pour l'éteindre) et `anime()` maintient le `poll` à 8 ms : à 100 ms, une
  touche allumée 120 ms s'éteindrait jusqu'à 200 ms plus tard. Mesuré au banc
  (`--bench-clavier`, dump PPM contre un rendu sans frappe) : 1 964 pixels
  changent pour une touche (la seule concernée), 664 pour la pastille L1/R1.
- Position mémorisée dans `~/.config/gablue/gpad-clavier` (écrite à la
  fermeture), bornée à l'écran à chaque ouverture.

| Geste | Effet |
|---|---|
| D-pad / stick gauche | curseur entre les touches (400 ms puis 110 ms) |
| Stick droit | déplacer le clavier (courbe `gpad-mouse`, zone morte 0,08, mais **2 → 26 px/frame** : 12 était trop lent pour traverser un 2560 px, demande du 26/11/2026) |
| Croix | taper la touche (400 ms puis 80 ms) |
| Carré | retour arrière (répétition) |
| Triangle | espace (répétition) |
| Rond | fermer le clavier |
| L1 / R1 | curseur de texte ← / → (répétition tenue) |
| **L2** | **Maj maintenue** → L2+L1/R1 = **sélection** |
| R2 | Entrée |
| L3 | Maj collante ; R3 | Ctrl collant ; SELECT | AltGr collante |
| START | Tab |
| **NAV** (case) | bascule la couche de navigation : Suppr, Inser, Début, Fin, Page préc./suiv., flèches, F1-F12 |
| **ÉCHAP** (case) | envoie Échap à la fenêtre active (Rond ne ferme que le clavier) |
| **ALT** (case) | Alt collante → Alt+Tab avec START, Alt+flèche = historique |

Sur la couche NAV, Croix tape la touche de navigation (répétition 80 ms : une
flèche tenue avance dans le texte) et les modificateurs collants s'appliquent
(`Ctrl`+flèche = mot par mot, L2+flèche = sélection).

Disposition calquée sur les OSK console (Steam Deck : `X` = backspace, `Y` =
espace, `L2` = Maj, `R2` = Entrée ; PS5 : croix tape, carré efface, triangle
espace, rond ferme, **L1/R1 = curseur de texte**, L2 = Maj). Aucune combinaison
ne demande de tenir un petit bouton : la sélection est **index gauche (L2) +
index droit (L1/R1)**, les pouces restent sur le D-pad et les boutons. Un chord
« Select tenu + D-pad » a été écarté : Select est sous le pouce déjà posé sur
le D-pad.

Les touches qu'un OSK console ne montre pas (Échap, Suppr, flèches verticales,
Début/Fin, F1-F12) sont sur la **couche NAV** plutôt que dans une cinquième
rangée ou un chord : une case se voit, un chord se devine. Deux touches de la
rangée spéciale ont été sacrifiées pour ça (`TAB`, `ENTREE`, doublons exacts de
START et R2) et l'ESPACE a maigri de 18 px, ce qui laisse le panneau à
**707×367** — la taille du tampon ne change pas, donc ni la position mémorisée
ni l'allocation des tampons ne bougent.

Mesuré (banc vpad, `--clavier` sur la manette virtuelle) : `KBD OPEN` →
`KBD ch/fr ecran=2560x1440 pos=(926,993)` → deux pas + Croix tapent `a` puis
`s` dans une fenêtre Qt, Rond → `HIDDEN` et le processus sort (code 0).

Piège mesuré : `norme_axe` **borne** à −1..1. Un périphérique qui annonce une
plage étroite (`0..1`) et envoie 32767 donnait `mag ≈ 32766`, la courbe
quadratique explosait et un seul événement produisait un déplacement de 2 Gpx
(`attempt to add with overflow`). Ne jamais retirer ces bornes.

## Mode souris

`MODE SOURIS` lance/arrête `gpad-mouse` **et ferme le panneau**, dans les deux
sens (demande du 25/11/2026 après essai du contraire) : en entrant, il rend son
grab au pointeur au lieu de laisser l'utilisateur fermer à la main ; en
sortant, le pointeur rend la manette et rien ne reste à l'écran. Le binaire
**grabbe le node evdev** dès qu'il peut — le premier essai échoue tant que
l'overlay tient le grab du panneau, il est donc **retenté toutes les 0,5 s** ;
sans ça il restait sans grab après la fermeture et le jeu continuait de
recevoir la manette. Tant que le panneau est ouvert, c'est notre grab qui
parle et `gpad-mouse` reste muet.

**Home, en mode souris** : le grab du pointeur rend le déclencheur sourd à
Home — le menu était donc perdu jusqu'à un `kill`. `gpad-mouse` reçoit
`--ipc <socket du résident>`, du déclencheur **et du panneau** (`mouse_toggle`
lui passe `self.ipc_path`) : au **premier Home**, s'il tient le grab, il
**prête** la manette
(relâche le grab, sinon l'overlay ne peut pas le prendre) puis demande
`open <node>` au résident. Le panneau revient, le **mode souris reste allumé**
et reprend la manette à la fermeture par le grab retenté. Si c'est l'overlay
qui tient le grab, `gpad-mouse` ne fait rien — Home appartient au panneau.
Sans cet `--ipc` le premier appui ne faisait que prêter la manette ; le
déclencheur, redevenu voyant, n'ouvrait qu'au **second** (vécu « des fois deux
fois Home », 25/11/2026).
Un `gpad-mouse` zombie restait vu « ACTIF » (son `/proc` survit) alors que le
processus était mort : `gpad` **récolte ses enfants** à chaque tour
(`waitpid(-1, WNOHANG)`), ce qui couvre aussi `vrr.sh` et les scripts.
La ligne affiche `ACTIF` (vert) ou `ARRET`, relue une fois par seconde en
scannant `/proc/<pid>/comm` (aucun fork).

Mesuré : `SELECT MODE SOURIS` → `MOUSE START gpad-mouse`,
`gpad-mouse` = 1 processus, **aucun `GPAD_DOWN`** (le panneau reste) ; un
second A → `MOUSE STOP gpad-mouse (1)`, panneau toujours ouvert. Home+R3 et
Home+carré depuis `gpad-trigger` → `COMBO Home+R3` / `COMBO Home+carre`.

## Stick : un pas par poussée (hystérésis + délai)

Le stick gauche **et** le D-pad naviguent, mais seul le stick dérive : ses
`EV_ABS` arrivent en continu, et un stick qui flotte autour d'un seuil unique
arme/réarme à chaque échantillon → **sauts de deux ou trois lignes « parfois »**
(constaté). Deux verrous :

- **hystérésis** : armé en franchissant **1/3** de la demi-plage, réarmé
  seulement quand l'écart retombe **sous 1/6** (`stick_x_latched` /
  `stick_y_latched`) ;
- **`PAS_MIN` = 140 ms** entre deux pas au stick (`derniere_nav`), pour le stick
  qui traverse le seuil d'un coup. Le D-pad n'est pas concerné : un `HAT` ne
  produit qu'un événement par appui.

Mesuré au banc : deux impulsions de stick à 50 ms d'écart → **un** seul pas
(`NAV DOWN` une fois) ; à 400 ms → deux pas.

## Bouton : une pression physique = une frappe

Un bouton qui rebondit (membrane usée) ou un rapport dupliqué du pilote livre
deux `EV_KEY … 1` pour **une** pression. Sur l'en-tête de fenêtre, le premier
ouvre la page `FENÊTRE` et le second **arme** `FERMER` : la confirmation était
déjà à l'écran sans qu'on ait rien décidé (constaté à l'usage, 21/11/2026).
`frappe_nouvelle()` (tout `EV_KEY` de la boucle evdev, clavier virtuel exclu)
jette donc :

- un appui qui n'est pas précédé du **relâchement du même bouton** (rapport
  dupliqué : `DejaTenue`) ;
- un second appui à moins de `FRAPPE_MIN_MS` (**80 ms**) du précédent (rebond :
  `Rebond`).

Le relâchement est **toujours** retenu, et la valeur `2` (autorépétition)
traverse : la table d'actions l'ignore déjà. Un vrai double appui humain fait
≥ 100 ms, un rebond < 25 ms — ne pas élargir la fenêtre sans mesure, elle
avalerait une confirmation faite vite. Journal : `FRAPPE ignoree (code 0x130
DejaTenue|Rebond)` ; l'état est remis à neuf à chaque `open` (un bouton resté
tenu à la fermeture n'amorce rien et ne fait pas jeter le premier appui).
Vérifié par `cargo test une_pression_physique` (les deux rejets, un vrai double
appui, et l'indépendance entre deux boutons).

## Rendu : styles RETRO et MODERNE

Tout est dessiné à la main dans un buffer shm (pas de toolkit). **Aucune couleur
n'est une constante** : le dessin lit `self.th` (struct `Theme`), qui porte à la
fois la palette et la géométrie (rayons, barres d'accent, ombre).

| Style | Police | Allure |
|---|---|---|
| `RETRO` (défaut) | bitmap 5×7 embarquée, **capitales** | SteamOS : fond quasi noir (~91 %), accent bleu Steam `#1a9fff`, **surbrillance claire en pastille** à texte sombre, rayon 16 / sélection 20 |
| `MODERNE` | Noto Sans TTF (`fontdue`), casse de phrase accentuée | **même thème, même géométrie** (`theme_pour()` renvoie `theme_retro()` pour les deux) + **glyphes de manette Xelu** dans l'aide du bas, marqueur de sélection en trait d'accent |

- **Choix à chaud** : ligne `STYLE` dans la catégorie `AFFICHAGE`. C'est un
  **interrupteur** (`A`, pas un curseur) dont le libellé dit le style courant —
  `Style retro` (OFF) / `Style moderne` (ON) — appliqué immédiatement et écrit
  dans `~/.config/gablue/gpad-style` (choix mémorisé).
- **Résolution au démarrage** : `--style <retro|moderne>` > `PAD_STYLE` (banc)
  > fichier > `retro`. Un nom inconnu retombe sur `retro` (`style_normalise`
  mappe `moderne|modern|ttf` → 1, tout le reste → 0, donc `deck`/`nu`/`breeze`
  des anciennes configs restent valides).
- **Une seule identité visuelle** : MODERNE ne change ni couleurs ni géométrie,
  seulement la police et les glyphes. Un futur curseur de palette changera les
  couleurs des deux d'un coup.
- **`Theme::sur()`** : la surbrillance est **claire**, les gris/verts/rouges de
  la ligne sélectionnée passent en version sombre (`sel_txt`, `sel_dim`,
  `sel_ok`, `sel_warn`), sinon illisibles.

Géométrie et chrome, communs aux deux styles :

- **Coins arrondis** (`coins(rayon)`) : on efface les pixels hors du quart de
  cercle — le buffer étant en alpha, ça donne un vrai arrondi sans anti-aliasing.
- **Fond en dégradé vertical** (`rect_v`) : le jeu se devine derrière. Mesuré sur
  fond blanc : `srgb(57,62,73)` au milieu du panneau (~86 % opaque).
- **Cadre** : liseré 1 px (`edge`) ; aucune barre d'accent (retirée, la pastille
  claire suffit).
- **Ombre portée** décalée (+6/+8) et arrondie comme le panneau (absente si
  `ombre == 0`), jamais sur un voile (translucide sur opaque = fenêtre sur le
  bureau).
- **Sélection** : dégradé **arrondi** (`rrect_v`) — jamais `rect_v` + `coins()` :
  `coins()` évide les coins à transparent, donc dès qu'une fenêtre claire passe
  derrière le menu système la pastille « ronde » redevient un **rectangle**
  (constaté). Même traitement pour l'en-tête de fenêtre active.
- **Marqueur de sélection** : `>` en RETRO (langage pixel art), **trait d'accent
  arrondi** en MODERNE (un chevron fait « terminal » à côté d'une police moderne).
- **Ombre portée** : **panneau latéral seulement**. Dans le menu système le
  cadre est posé sur un voile translucide : l'ombre y dessinait un liseré d'une
  autre couleur en bas et à droite (constaté, retiré).
- **`rrect()`** : rectangle arrondi qui **n'efface rien** — pour tout ce qui se
  pose *sur* le panneau (sillon, poignée, interrupteur). `coins()` sert au cadre,
  où il faut au contraire évider les coins.
- **`coins_fond()`** : `coins()` **efface** les pixels hors du quart de cercle
  (transparent). Sous un voile, cela perçait un **trou clair** aux quatre coins
  du cadre — visible autour du menu système. `coins_fond(…, fond)` y repose la
  couleur du dessous (voile en plein écran, 0 pour le panneau latéral dont la
  surface *est* le panneau).
- **Voile du menu système** : 85 % (0xd8) minimum — une photo claire derrière un
  modal reste trop lisible sinon.

### MODERNE : police et glyphes

- **Police** : `fontdue` 0.9.5, `assets/NotoSans-Regular.ttf` embarqué par
  `include_bytes!`, chargé **une fois** (`charger_police`), 9 px × échelle (la
  hauteur de capitale tombe sur les 7 × échelle du bitmap, donc toutes les mises
  en page existantes tiennent). Licence **Apache 2.0** →
  `assets/LICENSE-NotoSans.txt`.
- **Sous-ensemble embarqué** : l'asset n'est pas la Noto Sans complète mais
  **1580 glyphes** (112 Ko au lieu de 607) — latin + étendu, grec, cyrillique,
  ponctuation, devises, flèches/formes. `fontdue` parse **tout** le fichier au
  chargement, glyphes inutilisés compris : mesuré 20/11/2026, tas ~10 Mo pour
  la police complète contre ~2 Mo pour ce sous-ensemble, soit RSS du résident
  **13 Mo au lieu de 19** — rendu identique (A/B sur capture : 9 pixels
  différents sur 518 000, le bord du panneau). Les symboles `→ ↔ ✕ ○`
  employés dans les libellés sont **déjà absents** de la police complète
  (glyphes PNG Xelu pour les boutons) : rien perdu.
  Régénération (fonttools hors image, l'asset est commité ; sortie dans un
  fichier temporaire puis remplacement, jamais entrée = sortie) :
  `uvx --from fonttools pyftsubset assets/NotoSans-Regular.ttf --output-file=/tmp/NotoSans-subset.ttf --unicodes="U+0000-024F,U+02B0-02FF,U+0300-036F,U+0370-03FF,U+0400-04FF,U+1E00-1EFF,U+2000-206F,U+20A0-20CF,U+2100-214F,U+2190-21FF,U+2200-22FF,U+2500-25FF,U+2713-2718" --layout-features='' --no-hinting --desubroutinize`
  puis `mv /tmp/NotoSans-subset.ttf assets/NotoSans-Regular.ttf`.
- **Casse de phrase** (`joli()`) : la source est en capitales ASCII ; en MODERNE
  chaque libellé devient « Choisir fenêtre » avec ses accents (`ACCENTS`), les
  sigles restent en capitales (`SIGLES` : FPS, TV, HUD, REC…). Ne touche **que**
  les chaînes entièrement en capitales : les légendes de fenêtres, les noms
  d'applis et les valeurs numériques gardent leur casse. RETRO garde ses
  capitales (la bitmap n'a pas de minuscules).
  **Mots composés** (`casse_mot`) : apostrophe et tiret coupent le mot en
  parties traitées séparément, sinon il restait en capitales — « OPTIONS
  D'AFFICHAGE » affichait « Options d'AFFICHAGE », le mot n'étant pas
  « entièrement alphabétique » (signalé le 25/11/2026). Une partie d'une seule
  lettre est une élision française (`d'affichage`), et `MM:SS` ou `A: OUVRIR`
  ne changent pas : le deux-points n'est pas un séparateur de mot.
- **Glyphes** : `assets/glyphes/{ps,xbox}/` (pack **Xelu**, CC0 —
  `assets/glyphes/README-Xelu-CC0.txt`), 100×100 PNG, embarqués par
  `include_bytes!` et chargés au premier dessin (`charger_glyphes`). Famille
  choisie par `pad_sony` (croix/rond vs A/B). Ils sont blittés **dans leurs
  couleurs d'origine** : teintés d'une seule couleur, la lettre évidée du disque
  disparaît à 21 px (mesuré).
- **Aide du bas** (MODERNE uniquement) : deux lignes avec les glyphes
  (`aide_ligne`, **24 px** — à 21 px les lettres des boutons restaient
  illisibles) — `[dpad] Naviguer  [L1][R1] Menu  [L2][R2] Fenêtre` puis
  `[A] Valider  [B] Fermer`. Une paire de gâchettes s'écrit `l1|r1` (glyphes
  accolés, sans grand trou). En RETRO, la ligne texte d'origine (et les glyphes
  dessinés ✕/○ pour une manette Sony) est conservée.
- **Confirmation** : une ligne armée affiche `CONFIRMER` en échelle 2 avec le
  **glyphe du bouton qui confirme** (croix PS / A Xbox), centré sur la ligne,
  au lieu d'un `?`.
- **`B` sur une ligne armée ne fait que la désarmer** (journal
  `DESARME (FERMER) par B`, statut `PRET`) : il ne revient pas en arrière et ne
  ferme pas le panneau. L'armement est testé **avant** les `Cancel` de
  sous-page (`FENETRE`, `FENETRES`) et avant la fermeture — sinon le geste
  « annuler » faisait sortir du menu (constaté).

`argb_p()` (prémultiplié) est obligatoire pour tout pixel **translucide** : le
buffer est en `Argb8888` prémultiplié, une couleur pleine y ressort plus claire
que voulu (les aplats sombres du panneau, eux, ne bougent quasi pas).

## Fenêtre active : en-tête et page FENETRE

En haut du panneau : **icône + légende + classe** de la fenêtre active. Quand un
jeu publié est rattaché à la fenêtre, la légende est son **nom de paquet** et la
classe disparaît (elle n'apprend rien) ; une fenêtre **sans titre** affiche sa
classe (Project Midas). Cet en-tête est une entrée comme les autres
(`Entree::Fenetre`), présente en tête de
**chaque** page ; **aucun filet de séparation** sous lui (retiré : il coupait le
panneau en deux pour rien). Sa **classe** (nom d'appli) a sa propre ligne sous
le nom, le **titre de page** vient encore dessous, et la liste des choix commence
à **162 px** : sans cet air, le nom de la fenêtre se confond avec le premier
choix (constaté en MODERNE).

### Page FENETRE (fenêtre active)

A sur l'en-tête ouvre une **page**, exactement comme `CHOISIR FENETRE` ouvre la
liste des fenêtres — même présentation, même retour (une boîte flottante a été
essayée puis abandonnée : deux langages visuels pour le même genre de choix, et
un fond qu'il fallait assombrir/éclaircir sans fin).

C'est le **seul** endroit où vivent `FERMER` et `PLEIN ECRAN` depuis le
25/11/2026 (ils étaient aussi sur l'accueil) : ce sont des actions de la
fenêtre, et sans fenêtre active l'accueil n'a plus de ligne sans cible.

| Entrée | Effet |
|---|---|
| `FERMER` | A **arme** (ligne et rappel `CONFIRMER` en rouge) ; un second A envoie **SIGKILL** au pid **et à tous ses descendants** |
| `RELANCER LE JEU` | **seulement** si l'application active est un `.wgp`/`.lgp` (`jeu_relancable_wgp_lgp`) : sous `FERMER`, même confirmation armée que `FERMER` ; tue puis relance le même paquet via `scripts/relancer-jeu`, comme `RELANCER LE JEU` du mode jeu |
| `PLEIN ECRAN` | A bascule le plein écran de la fenêtre active (interrupteur), immédiatement — ligne **absente en session console** (tout y est plein écran) |
| `CHOISIR FENETRE` | ouvre la liste des fenêtres |

- `B` revient sur **la page d'origine** (`fen_page_retour`), le panneau reste
  ouvert, **le curseur sur le nom de la fenêtre** (`index_entete`) : c'est de là
  qu'on a ouvert la page, on doit repartir de là.
- La page n'est **pas** dans le cycle L1/R1 : on en sort par `B`.
- `CAPTURE ECRAN`, `REPLAY`… restent sur la page ACTIONS : cette page ne contient
  que les actions de la fenêtre (et le choix d'une autre).
- **Aucune fenêtre active** (info KWin entièrement vide, `a_fenetre()`) : A sur
  l'en-tête ouvre **directement la liste** (`SELECT FENETRE (aucune)`) — il n'y
  a rien à fermer. Un titre vide **avec** une classe n'est pas « aucune
  fenêtre » : la page FENETRE s'ouvre normalement (vécu Project Midas .lgp,
  20/11/2026).
- Dans le **menu système**, l'aide du bas est **centrée** dans le cadre (alignée
  à gauche sous un menu centré, ça se voyait) ; le panneau latéral, lui, montre
  le **titre de page** sous l'en-tête.

Bouger dans la liste (ou changer de page) **désarme** : on ne ferme jamais par
inadvertance après avoir navigué. **Le panneau se retire après le kill**
(demandé le 01/12/2026) : la cible n'existe plus, il n'a rien à montrer — et
un échec du kill (PID inconnu, `EPERM`) le laisse ouvert pour lire le statut.

**Un lanceur de jeux n'est pas une cible** : quand la fenêtre active est
`glauncher` ou ES-DE (`fenetre_lanceur`, mêmes motifs que la page APPLIS), la
ligne de fermeture de l'accueil console **disparaît** — `FERMER L'APPLICATION`
y annonçait qu'on allait fermer notre propre bibliothèque (constaté le
01/12/2026). Au bureau, la page FENETRE garde son `FERMER` : c'est un choix
explicite.

**L'arbre, pas le seul pid** (`descendants()` lit en profondeur les
`children` de **tous les threads** de chaque processus, `/proc/<pid>/task/*/children`) :
un `kill` du pid de la fenêtre laissait ses enfants **reparentés à systemd**,
donc vivants — un émulateur lancé par ES-DE (enfant du frontend), les
sous-processus d'une AppImage, le `QtWebEngineProcess` d'une appli flatpak. Le
thread principal seul ne suffit pas : WebEngine et Wine forment leurs enfants
depuis un thread de travail, invisibles dans `/proc/<pid>/task/<pid>/children`
(fallait le constater : le lien jeu ↔ fenêtre échouait sur le banc). Les enfants
sont tués **avant** le parent, sinon le parent meurt d'abord et les orphelins
échappent au kill. Mesuré :

| Cible | Avant | Après |
|---|---|---|
| arbre de test (bash → bash → python fenêtre → 2 `sleep`) | 4 processus | `KILL 34886 enfants=2` → **tout mort**, plus aucun `sleep 300` |
| **ES-DE** (AppImage : runtime + `squashfuse` + `es-de`) | pid fenêtre `es-de`, parent runtime, sibling `squashfuse` | `KILL 35137` → runtime et mount `/tmp/.mount_esde…` **partis seuls en ~2 s**, aucun `fusermount` nécessaire |
| **Jellyfin** (flatpak) | `jellyfin-desktop` + `QtWebEngineProcess` + sous-sandbox `bwrap --args 73` | `KILL 35505 enfants=1` → plus rien 2 s après, sous-sandbox comprise |

**Ce que le kill ne fait délibérément PAS** — la portée est la seule sûreté
possible ici :

- **aucun `pkill bwrap`** : les `bwrap` de **gwine**, de ZapZap, de SyncThingy…
  ne sont pas des descendants de la fenêtre tuée et doivent survivre ;
- **aucun `fusermount -uz`** : les montages **LGP** (`/tmp/lgpackmount-*`) et les
  AppImages en cours ne sont pas à nous ; les superviseurs (runtime AppImage,
  `bwrap` de flatpak) démontent et sortent seuls quand leur enfant meurt — c'est
  mesuré ci-dessus, et c'est la raison de ne rien balayer ;
- **`squashfuse` n'est jamais visé en premier** : il est frère/parent de la
  fenêtre et non descendant ; c'est le piège déjà documenté dans
  `scripts/killthemall` (tuer le démon d'abord laisse le jeu figé sur des
  lectures FUSE mortes) ;
- pas de scan global de `/proc` pour tuer des jeux ou des montages : uniquement
  l'arbre du pid de la fenêtre. **Seule exception**, un balayage restreint aux
  `winedbg` **orphelins** (`ppid == 1`, `tuer_winedbg_orphelins()` appelé après
  un kill réussi) : un débogueur Wine reparenté n'a plus de fenêtre pour le
  cibler, et tant qu'il vit le wineserver reste en vie — le lancement suivant
  rejoint alors une session morte (« Mode joiner ») et le jeu refuse de
  démarrer (vécu 05/12/2026 : Rayman Legends Retold). Un `winedbg` dont le
  parent vit encore (autre jeu en cours) n'est jamais touché.

## Logo, nom et icône du jeu lancé (glauncher, gwine, lgplaunch)

Quand la fenêtre active est celle d'un jeu lancé, le **logo du jeu** (visuel
SteamGridDB) s'affiche **au-dessus de l'en-tête de fenêtre**, dans une bande
pleine largeur ; l'en-tête, le titre de page et la liste descendent d'autant
(`logo_taille` → `decalage_logo`, répercuté dans `fen_visibles`). L'en-tête
lui-même prend le **nom du paquet** et **son icône**. Visible **aussi en
session console** : la garde `self.console` de `logo_taille`, présente depuis
l'introduction, le masquait justement là où il sert de repère (retirée le
25/11/2026 sur signalement : « plus de logo du jeu dans l'overlay »).

- **Deux publications, même format** (`lire_jeux_actifs`) : le cache de
  glauncher (`<cache>/running.txt` : `slug=`, `nom=`, `pids=`, `logo=`,
  `icone=`) et le dossier d'exécution de la session
  (`$XDG_RUNTIME_DIR/gablue/running.txt`, repli `/tmp/gablue-<uid>`), où
  **gwine et lgplaunch** publient `nom=`, `paquet=` (chemin du `.wgp`/`.lgp`) et
  `pids=`. Les deux sont lues à chaque passe ; le jeu dont **aucun PID ne vit**
  est écarté (lanceur tué en pleine partie).
- **Le lien fenêtre ↔ jeu est le PID, jamais la classe** : `wininfo.js` pousse
  le PID de la fenêtre active. Quatre liens, du plus sûr au plus large : PID
  publié tel quel ; PID **descendant** d'un PID publié (jeu natif, ou jeu dans
  son `bwrap`) ; **environnement** du processus — `GWINE_WGP_FILE` (gwine) ou
  `LGPACK_FILE` (lgplaunch) nomme le paquet lancé, et ce chemin doit être celui
  publié (ou un argument de la cmdline d'un PID publié quand seul glauncher
  publie) ; même **session** qu'un descendant publié — Wine reparente ses
  processus à systemd, la fenêtre n'est plus dans l'arbre mais garde la session
  de `bwrap --new-session`. La session de gpad est **exclue** de ce quatrième
  lien : un paquet lancé depuis un terminal est dans la session du bureau, et
  toutes les fenêtres matcheraient (le lien par descendance suffit alors).
- **Les jeux à launcher interne (Steam, Unity) exigent le lien par
  environnement** : leurs processus sont reparentés à systemd **et** prennent
  chacun leur propre session (le `setsid` du wineserver), donc ni l'arbre ni la
  session ne les rattachent au PID publié. Vécu Sonic Superstars 19/11/2026 :
  `pids=30751,30498` (bwrap, gwine), fenêtre `pid=30813` (`SonicSuperstars.exe`,
  ppid=systemd, session 30813) → aucun lien, pas de logo ; l'environnement de
  `30813` portait `GWINE_WGP_FILE=/run/media/.../Sonic Superstars.wgp`. Un jeu
  ne peut donc pas être reconnu par la seule classe (`steam_proton`).
- **`paquet=` donne le slug**, donc les visuels du cache, résolus à chaque
  lecture (une fois par seconde) : `slugify` est la règle exacte du launcher
  (`library::slugify`, accents conservés). Les fichiers, eux, sont nommés
  d'après le **jeu SteamGridDB** (`assets/identities.txt`, partagé par
  Syncthing) et non d'après le paquet : `cle_visuels` applique la même règle
  que `covers::key` du launcher (`<id>-<nom slugifié>`, `<id>` seul si le nom
  manque, slug du paquet si le jeu n'est jamais identifié) — les deux doivent
  rester d'accord, sinon plus de logo. Logo :
  `assets/logos/<clé>.png` ; icône : `assets/icons/<clé>.png` d'abord (une
  icône choisie y arrive, et le dossier est partagé entre postes), puis
  `<id>.png` (visuel rangé avant que le nom soit connu), puis
  `pack-icons/<slug>.png`. **PNG seulement** (l'overlay ne décode pas le
  JPEG) : `glauncher --art <paquet>`, lancé en fond par gwine/lgplaunch juste
  après la publication, convertit et écrit ce qui manque dans son cache. Le
  launcher normalise tout le cache (héros et grilles en JPEG 1920 / 600×900,
  logos 1000 px et icônes 256 px en PNG) : un logo du cache ne dépasse donc
  jamais ~1 Mo, et l'overlay n'a pas à redimensionner pour ses 96 px. Le
  visuel apparaît donc **tout seul**, une seconde après son téléchargement,
  sans que le lanceur republie quoi que ce soit.
- **L'overlay ne télécharge rien et n'invente aucun visuel** : chemin absent du
  fichier, visuel absent du cache, image illisible = pas de bandeau, pas
  d'icône substituée.
- Le **cache** est celui de glauncher : `GLAUNCHER_CACHE` (banc), sinon
  `cache_dir` de `~/.config/glauncher/config.toml`, sinon
  `~/.local/share/glauncher`.
- **Nom et icône de l'en-tête viennent du paquet**, pas de la fenêtre : une
  fenêtre de jeu `gwine`/`lgplaunch` porte le titre du binaire et l'icône de
  l'exécutable. Quand `nom=` est publié, il remplace la légende KWin et la
  **ligne de classe disparaît** (`steam_proton` n'apprend rien) ; `icone=`
  remplace la résolution d'icône habituelle. Sans ces clés (image antérieure),
  l'en-tête retombe sur la fenêtre, comme avant.
- **Relu** au changement de fenêtre et une fois par seconde (le visuel peut
  arriver dans le cache après le lancement) ; journal `LOGO <chemin> (<slug>)`
  ou `LOGO aucun`.
- Hauteur plafonnée à `LOGO_MAX_H` (96 px), largeur bornée au panneau, ratio
  conservé (blit `Canvas::image`, même moyenne de boîte que les icônes).
  **Air identique au-dessus et au-dessous** (`LOGO_MARGE`, 16 px) : l'en-tête
  part de `MARGE + logo + MARGE`, donc le décalage vaut
  `th + 2×MARGE − 50` — la marge fixe de 50 px de l'en-tête était la cause d'un
  écart de 10 px en haut contre 60 en bas (vécu 19/11). Sous 18 px de haut,
  l'image n'a plus d'air à elle : rien n'est affiché. En **menu système**
  (`--console`), jamais.
- **La bande n'est réservée que si la page tient** : `decalage_logo` compare la
  bande à la place restante (`hauteur_contenu`, mêmes hauteurs que le dessin).
  Une page pleine — RÉGLAGES et ses sept lignes hautes — la masque plutôt que
  de pousser sa dernière ligne hors du panneau ; la page FENÊTRES défile, elle
  garde le bandeau et s'ajuste (`fen_visibles`).
- Banc sans jeu : `../test-logo.sh` (fenêtre du terminal + un logo du cache ;
  `--jeu` suit la publication réelle — celle de glauncher **ou** celle de
  gwine/lgplaunch).

## Liste des fenêtres (menu `CHOISIR FENETRE`)

`CHOISIR FENETRE` (entrée de la page FENETRE, ou A sur l'en-tête quand aucune
fenêtre n'est active) ouvre une
page qui liste les fenêtres **activables** avec leur icône (titre + marqueur
`ACTIVE`). A active la fenêtre choisie par son UUID KWin (`internalId`), puis le
panneau revient **à la page d'origine** (`fen_retour`) ; `B` y revient aussi
sans activer. L2/R2 font la même chose
sans ouvrir la liste — **sauf quand le panneau est ouvert et qu'une app
compagne tourne** : la gâchette bascule alors jeu ⇄ app (voir `BASCULER`).

Filtre = celui d'une barre des tâches : `normalWindow && !skipTaskbar && resourceClass`.
Sans lui, `plasmashell`, `xwaylandvideobridge` et le panneau lui-même
(`resourceClass=gpad`) apparaissent dans la liste ; **le même filtre**
sert au cyclage L2/R2 (sinon « précédente » tombe sur le bureau) **et à la
fenêtre active de l'en-tête** (`wininfo.js`) : le pont vidéo XWayland
(`xwaylandvideobridge`, `normalWindow` mais `skipTaskbar`) prend le focus au
login et, sans ce filtre, le panneau s'ouvrait sur la page FENÊTRE du pont au
lieu de la page APPLICATIONS (vécu 18/11/2026).

**L2/R2 dans le panneau ouvert** : si une application compagne est ouverte à
côté du jeu (`bascule_app`, relue à chaque appui), la gâchette **bascule jeu ⇄
app** au lieu de faire défiler les fenêtres — c'est le geste du quotidien
(regarder une vidéo à côté du jeu). **Le panneau reste ouvert** (demandé le
29/11/2026 : la bascule ne doit pas coûter un nouveau Home), et le libellé de
la ligne `BASCULER` suit la cible. **Sans jeu mais avec une app compagne**, la
gâchette va et vient entre l'app et **glauncher** (comme le combo hors panneau
depuis le 25/11/2026 : revenir à la bibliothèque au lieu de cycler des fenêtres
au hasard) — elle ne faisait rien avant (`basculer` exigeait un jeu, 29/11/2026),
puis réactivait l'app déjà devant, sans aucun chemin vers glauncher depuis le
panneau (signalé le 06/12/2026). Les deux chemins relisent la liste des fenêtres
**à cet instant**, `self.fenetres` n'étant remplie que par la page FENETRES
(sans ça, glauncher n'y était jamais et la bascule cyclait, signalé le
29/11/2026). Sans app compagne, le cyclage reprend son cours. Vérifié au banc
(manette virtuelle `evgrab/vpad`, KWin virtuel) : `GPAD_BASCULE_DEMO=1` +
R2 → script `kwin-activer-…` chargé et panneau **toujours ouvert** ; sans la
démo, R2 → `CYCLE 1 ok=true`. `GPAD_BASCULE_DEMO=sansjeu` (avec
`GPAD_MODE=console`) simule l'app compagne devant et glauncher ouvert : un KWin
`--virtual` masqué + `gpad-shot` photographient la ligne `BASCULER SUR GLAUNCHER`
sans rien afficher sur le bureau du user (06/12/2026).

**La ligne `BASCULER` (console) nomme sa cible** : `BASCULER SUR L'APPLICATION`
quand le jeu est devant, `BASCULER SUR LE JEU` quand l'app a le focus
(demandé le 29/11/2026). Elle existe dès qu'une **app compagne** est ouverte :
jeu + app (bascule dans les deux sens), ou **app seule** — et **sans jeu** la
ligne va et vient entre l'app et la bibliothèque : `BASCULER SUR GLAUNCHER`
quand l'app est devant, `BASCULER SUR L'APPLICATION` au retour
(`libelle_bascule_pour`, 01/12 puis 06/12/2026). Sans glauncher ouvert, la
cible retombe sur l'app et le libellé ne promet jamais une cible absente. Les
deux libellés longs (27 et 23 caractères) ne tiennent pas à l'échelle 3 (18 au
plus) : la ligne descend à l'échelle 2 plutôt que d'être tronquée.

**VRR coupé pendant l'overlay** (25/11/2026) : sous Adaptive Sync le panneau
scintille (signalé). À l'ouverture, `suspendre_vrr` lit `vrr.sh get` et, si le
réglage est `auto`, lance `vrr.sh off` en fond (asynchrone, jamais bloquant) ;
`reprendre_vrr` remet `on` à la fermeture (`cacher`, ou sortie du processus non
résident). Un réglage `never`/`mixte` n'est pas touché. Contrepartie : le
passage par `kscreen-doctor` **écrit** la politique dans
`kwinoutputconfig.json` — un gpad tué au SIGKILL pendant que l'overlay est
ouvert laisse donc le VRR sur « jamais » jusqu'à la ligne `VRR` du panneau.

**La bascule met le jeu en icône** (25/11/2026) : retirer `fullScreen` ne
suffit pas pour un jeu XWayland/Proton, qui garde la taille de l'écran et
reprend le focus aussitôt (`SetForegroundWindow` de Wine) — l'app apparaissait
une fraction de seconde puis le jeu revenait (signalé par l'utilisateur). Le
script KWin minimise donc la fenêtre du jeu en allant vers l'app
(`w.minimized = true`), la restaure au retour, et dé-minimise la cible avant de
l'activer.

**Cyclage L2/R2** (`cycler_fenetre`) : script KWin **généré** à chaque appui
(`CYCLE_JS`), ancré sur l'**UUID** de la fenêtre active (poussé par `wininfo.js`)
et parcourant un ordre **stable** (position à l'écran), jamais `stackingOrder` —
celui-ci change à chaque activation, ce qui faisait rebondir L2 sur les deux
dernières fenêtres au lieu de parcourir la pile (constaté à l'usage, 17/11/2026).
**En console pendant une partie, la fenêtre de glauncher (l'écran noir resté
derrière le jeu) est retirée du cycle** (`__MASQUER_LAUNCHER__`, calculé par
`masquer_launcher_au_cycle` : session console + `lire_jeux_actifs` non vide) —
L2/R2 ne doit pas basculer sur du noir ni masquer le jeu. Le même script sert
au panneau et au combo hors panneau (`bascule_combo` → `cycler_fenetres`).
Détail du script et de la signature D-Bus : `kwin/AGENTS.md`.

Les icônes sont préchargées **à l'ouverture de la liste** (SVG rastérisé une
fois) : les résoudre pendant le dessin ferait sauter le panneau. Au-delà de la
hauteur visible, la page défile pour garder la sélection à l'écran.

Mesuré : `WIN pid=36418 fs=false VacuumTube | rocks.shy.VacuumTube` puis
`FULLSCREEN true` + `WIN … fs=true` ; `KILL ARME pid=…` puis `KILL <pid> rc=0`
et la fenêtre cible meurt (test sur `ffplay`, jamais sur une appli de l'user).
`PAD_ICONE_TEST=<nom>` permet de tester la résolution d'icône sans fenêtre.

## Pièges de la recherche d'icône

- **Deux dispositions de thème** : `hicolor/48x48/apps/x` mais **`breeze/apps/48/x`**
  (le dossier de taille est *après* la catégorie). Oublier la seconde fait
  échouer toutes les applis KDE.
- **Le nom d'icône n'est pas le `desktopFileName`** : Konsole déclare
  `Icon=utilities-terminal`. Il faut lire le `.desktop` (applications XDG) avant
  de chercher.
- **Breeze ne livre que des SVG** (aucun PNG) : rastérisés une fois par
  ImageMagick dans `~/.cache/opencode/icons/`.
- **La catégorie n'est pas toujours `apps`** : `video-display`, l'icône que
  déclare `gablue-tv.desktop`, n'existe que dans `Adwaita/scalable/devices/`
  et `AdwaitaLegacy/48x48/legacy/`. La recherche balaie donc `apps`, `devices`
  et `legacy` et le thème `AdwaitaLegacy` — sinon Gablue TV est la seule ligne
  du menu sans icône.
- **`Icon=` peut être un CHEMIN ABSOLU** : `esde.desktop` déclare
  `Icon=/home/gab/AppImages/.icons/esde`, un SVG **sans extension**. On prend le
  chemin tel quel (plus `.png`/`.svg` essayés) avant de chercher dans les thèmes,
  et on tente le décodage PNG avant de conclure au SVG (se fier à l'extension
  ratait ce fichier).
- Police du panneau : 5x7, **le `?` n'existait pas** (glyphe ajouté à `glyph()`).

Navigation : la liste **boucle** (bas depuis la dernière ligne revient à la
première) — pendant un test, un « bas » de trop a relancé le clavier virtuel au
lieu de tuer ; en cas de doute, relire `SELECT …` dans le journal avant de
conclure.

## Trois volumes (`src/audio.rs`)

`pactl list sink-inputs` donne, pour chaque flux, son volume et son
`application.process.id` : c'est la seule source qui permet de régler le **jeu**
ou l'**application compagne** sans toucher à la musique de fond (le volume
général n'est qu'un flux parmi d'autres). `audio::parser` est pur (testé sur une
sortie réelle figée), `regler`/`basculer_mute` passent par `pactl
set-sink-input-volume|mute`.

Deux pièges constatés le 22/11 sur cette machine, qui se lisaient comme « les
lignes VOLUME JEU / VOLUME APP n'apparaissent jamais » :
- **`LC_ALL=C` obligatoire** : `pactl` est traduit (« Entrée de la destination
  #88 », « Bouchonné : non », « Sourdine : non ») ; un poste en français ne
  produisait aucun flux. Un banc à fixtures anglaises ne le voyait pas.
- **le PID d'un flux n'est pas toujours dans le flux** : sous PipeWire, `mpv`
  ne publie pas `application.process.id`. Il faut lire `pactl list clients`
  (`Client: N` du flux → `application.process.id`, à défaut
  `pipewire.sec.pid`) : sans ça, aucun flux n'était rattaché à un PID, donc
  jamais au paquet du jeu ni à une app compagne. Un flux n'existe que **pendant la lecture** : une
app ouverte mais muette n'a pas de ligne, et c'est voulu (pas de ligne morte).
Après chaque réglage, les flux sont relus : `pactl` peut borner ou refuser, et
l'écran ne doit jamais afficher un chiffre inventé. Depuis que les volumes sont
sur l'accueil (24/11/2026), les flux sont aussi relus à **chaque ouverture**
(`a_rafraichir`, après la première image) : il n'y a plus d'entrée de catégorie
pour les rafraîchir. Le libellé « VOLUME
GENERAL » évite la confusion avec les deux autres.

Deux rattachements distincts, et c'est le **PID** qui tranche (vécu gen1
29/11/2026, deux parties d'affilée) :
- **jeu** : `flux_jeu_actif` passe par `jeu_de_liens`, les mêmes liens que la
  fenêtre (PID publié, descendant, environnement `GWINE_WGP_FILE`/`LGPACK_FILE`).
  Sans ça, un jeu Wine reparenté (DQ7 : le flux est `DQ7R-Win64-Shipping.exe`,
  `ppid=1`, session à lui) n'avait **aucune ligne `VOLUME JEU`** alors que le
  flux existait ; `WIN pid=6576` + `SON jeu=None`, mesuré.
- **app compagne** : `flux_app` cherche le flux **du PID de la fenêtre de
  l'app** (ou d'un descendant), et ne retombe sur `est_compagne(nom)` que si la
  fenêtre n'est pas connue. `tvqt` joue par un `mpv` enfant et PipeWire publie
  `application.name = "mpv"` : aucun motif de `est_compagne` n'y figure, donc
  `VOLUME APP` manquait alors que la vidéo sonnait (signalé le 29/11/2026).

Le lien par **session** de `jeu_de` n'est jamais utilisé dans ces deux
chemins (`par_session = false`) : en session console, KWin, glauncher, les
outils et le jeu partagent la même session — la musique du menu aurait été
prise pour le son du jeu, et `BASCULE` désignait glauncher comme jeu (mesuré au
banc : `BASCULE jeu=Some("glauncher")`). Il ne vaut que pour la **fenêtre
active**, où il n'y a qu'une candidate.

## Enregistrement et replay : deux pistes indépendantes

Un seul pipeline encode, deux muxeurs écrivent : l'anneau TS du replay et le
mp4. Les deux tournent donc **ensemble** (vérifié : `replay.start` puis
`record.start`, puis `save` → deux fichiers décodés), et l'exclusivité héritée
de gpu-screen-recorder (deux processus, deux encodeurs) n'a plus lieu d'être.

| Ligne (page ACTIONS) | Ce qu'elle fait |
|---|---|
| `ENREGISTRER UNE VIDEO` | bascule l'enregistrement, un seul sens ; pendant la capture le libellé devient `STOP ENREGISTRER` avec un compteur `MM:SS` (`H:MM:SS` au-delà de l'heure) |
| `ACTIVER LE REPLAY` | interrupteur du buffer, **manipulable pendant une capture** : c'est le seul chemin du panneau pour arrêter le replay. Libellé explicite depuis le 25/11/2026 (« REPLAY » seul ne disait pas qu'on l'activait) |
| `SAUVER REPLAY` | sauvegarde les N dernières secondes ; la valeur à droite dit la profondeur du buffer (`30s`). **La ligne est absente quand le buffer est arrêté** (demandé le 21/11/2026 : une ligne grisée « INACTIF » n'apprend rien), la page ACCUEIL est reconstruite à chaque changement de `replay_active` (`maj_accueil`, curseur ramené dans les bornes) |

- **`ENREGISTRER UNE VIDEO` ferme le panneau AVANT de filmer** : au démarrage,
  `combo_apres = Apres::Record` + `request_close()`, le recorder n'est lancé
  qu'après `FENETRE RETIREE -> action differee` — sinon le panneau se filme
  lui-même. À l'**arrêt**, le panneau reste (rien ne se filme plus).
- **Tout l'état vient de la socket** (`capture::etat()` : `recording`, `replay`,
  `pending`, `t`) : le compteur est le `t` du démon, plus aucun fichier d'état
  ni `pgrep`/`comm` tronqué à 15 octets (l'ancien monde gpu-screen-recorder).
- **Combos, panneau ouvert** : mêmes gestes que panneau fermé, exécutés après
  retrait de la surface — `Home+gauche` = enregistrement (`Apres::Record`),
  `Home+haut` = replay (`Apres::ReplayStart` s'il est arrêté, `Apres::Replay`
  sauvegarde s'il tourne), `Home+bas` = arrêt du buffer
  (`Apres::ReplayStop`), `Home+droite` = capture.
- **A sur `REPLAY` ne se contredit pas pendant le démarrage** : `replay_active`
  est posé tout de suite, et la passe d'état d'une seconde ne le corrige **pas**
  pendant les 6 s qui suivent la bascule (`replay_attente`). `replay.sh start`
  prend ~1,2 s (bip + pause + attente du démon) : sans cette fenêtre, la ligne
  repassait « ARRET » une demi-seconde avant de revenir « ACTIF ».
- **Replay : bip de départ, puis silence.** `replay.sh start` joue
  `sounds/beep.wav` **et attend** `BIP_PAUSE` (0,35 s) **avant** de lancer le
  buffer : le monitor du sink garde la queue du son quelques centaines de ms,
  un buffer lancé aussitôt l'enregistrerait. L'**arrêt** et la **sauvegarde**
  restent muets (un son de fin partirait dans le buffer encore ouvert) : c'est
  le rumble qui confirme.
- **L'enregistrement a le même bip de départ**, dans le même ordre : bip, pause,
  puis encodeur — vérifié sur un clip (`beep.wav` culmine à −0,9 dB, la première
  seconde du fichier à −7,8 dB, donc **le bip n'est pas dedans**). `grec`, le
  `.desktop` et le replay automatique le sautent (`GPAD_SANS_BIP=1`).

## Combos depuis le panneau ouvert, et glyphes Sony

Deux manques comblés par la même modification du lecteur evdev :

- **Les combos marchent panneau ouvert.** C'est l'overlay qui tient le grab,
  donc `gpad-trigger` est aveugle : c'est lui qui doit voir Home + direction.
  `BTN_MODE` reste `home_down` ; la direction suivante devient un combo au lieu
  d'une navigation. Appui bref (< 600 ms) sans direction = fermeture.
- **L'action attend que la fenêtre soit retirée** : `combo_apres` est exécuté
  après `wl_surface.destroy()` + flush, juste avant `GPAD_DOWN`. Sinon le
  menu se filmerait dans l'enregistrement — c'est exactement ce qu'on veut
  éviter. Mesuré : 203 ms entre le combo et la fin, ordre du journal
  `COMBO Home+gauche` → `FENETRE RETIREE -> action differee` → `GPAD_DOWN` →
  `RECORDER_STUB toggle`.
- **Glyphes Sony (RETRO)** : si la manette est Sony (`id/vendor = 054c`), l'aide
  du bas affiche **✕ VALIDER ○ FERMER** au lieu de `A:`/`B:`. La police bitmap
  n'a ni ✕ ni ○ : ils sont **dessinés** (deux diagonales ; anneau de 40 points).
  En MODERNE, ce sont les vrais glyphes PS5 du pack Xelu. Vérifié sur la vraie DualSense :
  `PAD /dev/input/event14 sony=true bt=true`. La détection est faite **avant**
  le grab (un node illisible ne doit pas changer l'interface).

Le bas du panneau ne montre plus que deux lignes de commande
(`DPAD/STICK: NAVIGUER`, `A: VALIDER B: FERMER`) : le journal de diagnostic
(evdev/hidraw/PAD/GATE/REC) et le balayage des lecteurs toutes les secondes ont
été retirés — ils coûtaient un scan `/proc` inutile une fois le banc validé.

## Rafraîchissement : tout état relu doit salir le panneau

Le panneau ne se redessine que si `dirty` est vrai. Tout état lu **en dehors
d'un événement manette** (mode replay, mode souris, compteur, fenêtre active)
doit donc mettre `dirty = true` **quand il change** — sinon l'écran garde
l'ancienne valeur : le mode replay restait affiché `ARRET` pendant qu'il
tournait (constaté 16/11/2026).

**Reconstruire la liste ne touche JAMAIS le menu système** (`liste_accueil`,
testé) : en `--console`, `maj_accueil` reprend `menu_systeme`, pas
`accueil_items`. La passe de `refresh_recorder` (replay qui tourne) appelait
`maj_accueil` même en console : le menu Home affichait alors « Fermer / Volume
général / Options de capture… » à la place des sorties, ~0,5 s après son
ouverture — vécu le 26/11/2026 en session jeu (buffer de replay automatique),
invisible au bureau. Repro au banc : socket `gpad-rec` factice avec
`replay=true`, capture 2 s après le Home maintenu.

## Menu système : fondu, pas de zoom

Le panneau latéral **glisse** (il a un bord par lequel sortir) ; le menu
système (`--console`, cadre centré sur un voile plein écran) **s'efface** :
`opacite` va de 0 à 1 en **700 ms** à l'ouverture, et de 1 à 0 en **320 ms** à
la fermeture (`fondu_ms + 380` à l'entrée, `fondu_ms` à la sortie, base
`PAD_FONDU_MS` = 320). L'entrée est volontairement plus lente : sur un fond
sombre la montée courte ne se voyait pas. Le fondu d'entrée part de la **première image** (bloc `configured &&
!slid_in`), jamais du début du processus : le démarrage — wayland, script KWin,
icônes — prend **138 ms** mesurés, donc un fondu lancé trop tôt était quasiment
terminé quand la surface paraissait (constaté : « ça ne fait pas la fondue »).

**Première image JAMAIS entièrement transparente** (25/11/2026, Plasma 6.8) :
KWin ne libère pas les tampons d'une surface layer-shell qu'il considère
invisible — une image dont tous les pixels sont à alpha 0 (panneau dessiné
hors de la surface, `off = panel_w`, ou `opacite = 0`) n'en reçoit plus
(`wl_buffer::Release` espacé de ~9 s, mesuré au banc avec `WAYLAND_DEBUG`), et
comme le dessin suivant attend un tampon libre, le panneau restait invisible
pendant des minutes. En session **console** KWin libère normalement, d'où un
banc qui ne voyait rien. D'où `ENTREE_SLIVER` : la **première** image de chaque
ouverture garde **2 px** du bord du panneau opaques (invisibles à l'œil) pour
que le tampon soit libéré, et c'est **de là** que part le glissement
(`off = panel_w - 2` → `0`). Aucun état entièrement transparent n'est envoyé
pendant l'entrée ; le menu système, lui, s'efface (fondu).

**Fermeture au bureau : la surface est DÉTRUITE, jamais seulement démontée**
(25/11/2026) : `attach(None)` + commit laissait KWin la surface vivante mais
**jamais remappée** — au Home suivant le binaire dessinait et commitait
normalement (vérifié au journal : tampon attaché, `off = 0`, 480×1080) et rien
n'apparaissait, puis la passe d'inactivité refermait le panneau. `cacher`
détruit donc la surface layer-shell et la surface wl, et `ouvrir` en recrée une
(`sorties[ecran]`) ; le configure refait les tampons dans la foulée. Mesuré :
trois ouvertures/fermetures d'affilée, panneau visible à chaque fois (capture
KWin). Le coût est un aller-retour de configure, invisible à l'œil.

**Calibrage** (enregistrement 60 fps + moyenne d'un patch sur la pastille de la
première ligne) : à 160 ms, la montée ne durait que **~100 ms** à l'écran (5
images utiles) — invisible à l'usage, tout en étant correct au log. À 380/320 ms
la rampe perçue fait ~300/250 ms. Toute modification de ces durées se vérifie
**à l'écran**, jamais au log : une opacité qui progresse ne garantit pas qu'on la
voit. `appliquer_opacite()` multiplie les quatre canaux de **tout** le
tampon (format prémultiplié : l'alpha reste cohérent avec les couleurs), et
`running = false` attend la fin du fondu — la surface reste montée jusqu'à ce
qu'elle soit transparente.

Pourquoi : démonter la surface d'un coup laissait KWin animer la fermeture de
la fenêtre, donc un **dézoom** sur le menu qui part (constaté, « c'est moche »).
La fondue est la nôtre, KWin zoome une surface déjà invisible.

## Entrée du panneau : glissement depuis la droite (pas de fondu)

**Un seul chemin**, résident (IPC) comme overlay jetable : la première image
est opaque sur `ENTREE_SLIVER` (2 px) et le panneau glisse de
`panel_w - 2` → `0` en **200 ms** (ease-out cubic). Aucune attente de
l'animation de KWin : `entree`, `PAD_PANNEAU_DELAI_MS` et la distinction
console/bureau ont été **retirés le 26/11/2026** — ils laissaient le bureau
sans glissement (« il apparaît sur place »), et l'attente ne servait qu'aux
overlays jetables, qui n'existent presque plus (repli sans résident).

Mesuré sur cette machine (2560×1440, captures `gpad-shot` en rafale pendant
l'entrée, bord gauche du panneau) : **2397 → 2303 → 2229 → 2171 → 2081** px
(2080 = panneau en place), donc le panneau vient bien de la droite ; trois
ouvertures/fermetures d'affilée le montrent chaque fois en place à 2081
(Plasma libère les tampons grâce aux 2 px de la première image).

**Pas de fondu pendant le glissement** : les deux easings étant « ease-out », le
panneau était à 87 % de sa course à 90 ms alors qu'il n'était qu'à moitié opaque
— on ne voyait que la fin du mouvement, d'où « il apparaît sur place » (constaté
le 18/11/2026, après une première version qui fondait pendant le glissement).

**KWin n'anime plus la surface** (01/12/2026) : la portée layer-shell vaut
`utility`, plus `gpad`. KWin traduit la portée en **type de fenêtre**
(`scopeToType`, `layershellv1window.cpp` : nom inconnu → `WindowType::Normal`),
et ses effets d'apparition ne prennent que certaines catégories — `scale`
(échelle 0,8 + opacité 0, 200 ms) et `fade` animent `normalWindow || dialog`,
`fadingpopups` les popups/OSD/splash/barres. Le panneau, « normal », recevait
donc **zoom + fondu de KWin par-dessus notre glissement** à chaque ouverture
(constaté : « ça zoome au lieu de glisser »). `utility` n'est animé par aucun
des trois. L'empilement ne bouge pas : `LayerShellV1Window::belongsToLayer`
suit la **couche du protocole** (overlay), jamais le type de fenêtre. À
revérifier après une montée de version de KWin (les listes d'effets peuvent
changer).

`appliquer_opacite()` s'applique donc **au panneau aussi** : la garde
`if !self.side` qui l'en excluait datait du temps où il ne fondait pas (le fondu
était alors un no-op silencieux — mesuré : pixel identique avec ou sans).

## Mode résident (`--resident --ipc <socket>`)

Le service ne lance **plus** un overlay par appui : `gpad-trigger` démarre
`gpad` une fois, en résident, et lui envoie `open <node> <cibles…>`,
`kbd <node>`, `bascule <sens>` ou `close` sur un socket Unix (`lire_ipc`),
plus deux questions avec réponse : `state` (`open`/`closed`) et `etiquette`
(`jeu`/`autre`/`inconnu`, pour l'étiquette d'une capture — le jeu seulement
s'il était devant). Tout l'état d'ouverture est refait par
`ouvrir()` : manette du node grabée, cibles du gate reposées puis `open`, page
remise sur `ACCUEIL`, curseur en tête, `depart`/`derniere_activite` réinitialisés
(sinon la passe d'inactivité de 10 s refermait le panneau aussitôt ouvert), puis
glissement depuis la droite (`panel_w - ENTREE_SLIVER` → `0`, 200 ms).

- **La surface est détruite à la fermeture et recréée à l'ouverture** (voir
  « Fermeture au bureau ») : ce qui reste de l'ancien résident mappé, c'est
  l'absence d'`exec` — le socket répond en **0,4 ms** et le premier tampon
  arrive **6 ms** plus tard (**11,5 ms** depuis le relâchement de Home, bout en
  bout au banc), panneau en place ~205 ms (contre ~470 ms par ouverture avec
  exec).
- **Hors des listes de KWin** : la fenêtre layer-shell n'apparaît pas dans
  `workspace.windowList()` (vérifié le 19/11/2026) — ni barre des tâches, ni
  liste FENÊTRES, même quand sa surface existe.
- **Écran : celui qui a le focus** (double écran, 24/11/2026). Layer-shell
  **fige l'écran à la création** de la surface : un résident mappé une fois
  restait sur l'écran du démarrage et le panneau s'ouvrait à côté du jeu. Le
  nom de la sortie active vient de KWin
  (`org.kde.KWin.activeOutputName` par zbus, ~1 ms, mesuré) ; il est comparé à
  celui de la surface courante et, **seulement s'il a changé**, la surface est
  détruite et recréée sur le `wl_output` correspondant (nom lu par l'événement
  `wl_output.name`, v4 — `sorties` dans `App`, écrans branchés à chaud liés par
  le `wl_registry`). Le résident garde donc sa surface mappée tant qu'on ne
  change pas d'écran : aucune animation de KWin à repayer à chaque Home. Sortie
  connue de KWin mais pas encore annoncée par Wayland = on **ne bouge pas**.
  `--console` et les vues jetables visent l'écran au focus **à leur démarrage**
  (pas de `kbus`). Mesuré le 24/11/2026 avec un seul écran : `ECRAN …` au
  démarrage et à chaque `open`, et bascule à chaud (destruction + recréation de
  la surface) vérifiée en forçant le changement — panneau redessiné, visible,
  sans animation supplémentaire.
- **Caché = presque mort** : pas de manette, gate refermé, aucun scan `/proc` ni
  lecture de `running.txt`, aucun dessin ; `poll` à **1 s** (pas `-1` :
  `signal()` installe `SA_RESTART`, un `poll(-1)` serait repris après SIGTERM et
  le processus ne sortirait jamais — mesuré). SIGTERM met `quitter = true` :
  sortie après la fermeture, même en résident (sinon systemd attendrait son
  `TimeoutStopSec`).
- **Le script KWin `wininfo.js` reste chargé** entre deux ouvertures (son
  QTimer pousse la fenêtre active toutes les 300 ms) : à l'ouverture, le nom,
  la page et le logo du jeu sont **déjà** justes, sans rechargement D-Bus ni
  attente du premier `Info`. Coût : 3 push/s, négligeable.
- **Relancé s'il est muet** : tant que le script ne pousse plus (aucun `Info`
  depuis **3 s** — il en envoie un toutes les 300 ms), le résident **caché**
  recharge `wininfo.js` une fois par minute (KWin redémarré, chargement initial
  raté). La tentative précédente est déchargée avant la suivante (pas
  d'empilement de scripts dans KWin). C'est la **fraîcheur** du dernier `Info`
  qui fait foi : `recu` reste vrai à vie. Sans ça le panneau restait aveugle
  jusqu'à la fin de la session : en-tête vide, page d'ouverture APPLICATIONS.
- En résident, `request_close()` ne quitte pas : il glisse hors écran puis
  `cacher()` rend la manette, ferme le gate et exécute l'action différée
  (`executer_apres`, replay/capture/clavier) — panneau déjà hors écran.
- `--resident` : aucune manette au démarrage (le node arrive avec `open`), gate
  et cibles posés à chaque ouverture, `--seconds`/SIGTERM restent des sorties.
  Le socket `--ipc` est créé au **premier `configure`** (`demarrer_ipc`) : son
  existence signifie « panneau prêt », et aucun `open` ne peut tomber sur une
  surface sans taille. Il est retiré à la sortie (pas de fichier mort à chaque
  redémarrage du service).
- La police TTF est chargée **après le premier `commit`** Wayland (elle ne sert
  qu'au premier dessin) : ~15 ms de parsing recouverts par la réponse de KWin.
  Les réglages (`pactl`, VRR, MangoHud, booster) sont relus **après la première
  image** (`a_rafraichir`), jamais avant.

## Fermeture automatique par inactivité (10 s)

Panneau latéral **et** menu système se ferment après **10 s** sans **entrée
voulue** (`inactivite`, `--idle N`, `0` = jamais) : bouton appuyé, direction de
D-pad, ou stick sorti de sa zone morte (`/5` de la demi-plage). Le bruit de
repos ne compte pas — rafraîchir sur *tout* événement lu laissait un panneau
ouvert **11 min** avec la manette grabée (un DualShock 4 émet `ABS_X` 124↔125 en
continu, mesuré ; le jeu ne recevait plus rien). `surveiller_inactivite()` est
appelée à chaque tour de boucle et passe par `request_close()` (glissement de
sortie, pas de disparition sèche) ; journal `CLOSE (inactivite 10s)`.

Mesuré : `--idle 4`, stick poussé à t=3,5 s → toujours ouvert à t=5,5 s
(rafraîchi), puis `CLOSE (inactivite 4s)` après 4 s de vrai silence.

Pourquoi : un panneau laissé ouvert tient `EVIOCGRAB` — le jeu ne reçoit plus
rien — et le menu système masque l'écran. Mesuré au banc : `--idle 5` →
`CLOSE (inactivite 5s)` puis sortie propre.

## Gate : commandes bornées

`gate_cmd()` ouvre **une connexion par commande** (`clear`, `target`, `open`,
`close`) et n'attend aucune réponse : le démon répond sur sa sortie, jamais sur
la socket. Le `connect` est **borné à 500 ms** (thread + `recv_timeout`) : sur
une file d'attente saturée, `UnixStream::connect` attend indéfiniment, et
l'overlay restait figé — surface déjà retirée, mais `EVIOCGRAB` en main — si
bien que Home ne répondait plus du tout (vécu 18/11/2026, démon bloqué par un
client muet). Une commande perdue vaut mieux que ça : le démon est idempotent
(`clear` + `target`s reposés à chaque ouverture).

Sans `close` (overlay tué au SIGKILL, OOM), le hook du gate reste attaché : la
manette ne parle plus aux jeux jusqu'à la prochaine ouverture du panneau, dont
la séquence `clear` → `target` → `open` → `close` rétablit l'état. Rien à
nettoyer à la main.

## Ligne de commande et variables d'environnement

| Drapeau | Effet |
|---|---|
| `--grab <node>` | manette à grabber (sinon détection auto) |
| `--no-grab` | aucun grab (test de rendu) |
| `--gate <sock>` / `--gate-target <node>` | socket du démon de gate et nodes à couper |
| `--seconds N` | auto-fermeture après N secondes (bancs) |
| `--idle N` | fermeture après N secondes **sans événement manette** (`0` = jamais ; 10 s par défaut) |
| `--width N` | largeur du panneau latéral (480 par défaut) |
| `--slide-ms N` | durée du glissement (0 = 180 ms entrée / 140 ms sortie) |
| `--console` | mode **menu système** : surface plein écran assombrie + cadre centré, sans KWin, sans nom de menu ni en-tête (voir `trigger/AGENTS.md`) |
| `--resident` | survit entre deux ouvertures (surface mappée transparente hors écran) ; `open`/`close` arrivent par `--ipc` |
| `--ipc <socket>` | socket de commande du déclencheur (`open <node> <cibles…>`, `kbd <node>`, `bascule <sens>`, `close`, `state`, `etiquette`) |
| `--fullscreen` | surface plein écran (banc) |
| `--focus fps\|mango\|volume\|capture\|fin\|bascule\|accueil\|manettes\|reseau\|audio` | ouvre la page de la ligne, curseur dessus (`volume`/`bascule` sur l'accueil, `accueil` = le tableau de bord, `manettes` = page Bluetooth manuel, `reseau` = page `OPTIONS RESEAU`, `audio` = page `OPTIONS AUDIO`) |
| `--style retro\|moderne` | style visuel (prioritaire sur `PAD_STYLE` et le fichier) |
| `--test-margin N` | marge layer-shell positive (banc) |
| `--no-kwin` | n'installe pas le script d'info de fenêtre |
| `--clavier [node]` | ouvre **directement le clavier virtuel**, puis sort à la fermeture (repli du déclencheur, banc). Sans node : la manette détectée ; sans aucune manette : sortie code 1 |
| `--bench-clavier` | mesure le coût d'une image du clavier (aucun Wayland, aucune fenêtre, aucun grab) : `BENCH panneau … ms` |
| `--bt-scan --manual\|--auto [--state F]` | helper de scan/appairage Bluetooth (aucun Wayland) : mode auto borné 20 s + pause 5 s, mode manuel sans timeout ; état dans `GPAD_BT_STATE` ou `--state` |
| `--attente <fichier>` | overlay d'attente du mode jeu (carte discrète en bas, sans grab ni menu) relisant l'état du scan Bluetooth |

| Variable | Rôle |
|---|---|
| `RECORDER`, `SCREENSHOT`, `MANGOHUD`, `VRR`, `BOOSTER`, `REPLAY`, `RUMBLE`, `PACTL` | outils remplacés par des stubs (`PACTL` = `pactl` de la page AUDIO) |
| `KILLTHEMALL`, `FERMERAPPLIS`, `SCRIPTS`, `MOUSE` | idem pour les actions et combos |
| `GPAD_CLAVIER_LAYOUT`, `GPAD_CLAVIER_VARIANT` | forcent la disposition du clavier (banc, sans toucher `kxkbrc`) |
| `REBOOT`, `POWEROFF`, `LOGOUT`, `BLUETOOTHCTL` | commandes système remplacées (le banc n'éteint ni ne déconnecte jamais la session, et ne coupe jamais la vraie manette) |
| `GPAD_BT_STATE`, `GPAD_BT_SCAN_SECS`, `GPAD_BT_PAUSE_SECS`, `GPAD_BT_GRACE_MS` | état du scan et délais du helper (scan auto du mode jeu ; la page `MANETTES` lance le helper `--manual` continu jusqu'à l'arrêt) |
| `PAD_NODE` | manette qui a déclenché (transmise au replay et à `rumble`) |
| `PAD_SONY`, `PAD_BT_MAC` | forcent famille / transport (banc, manette virtuelle) |
| `GPAD_TRIGGER_PID` | pid de `gpad-trigger` à prévenir sur Home maintenu |
| `PAD_STYLE` | style de démarrage (banc, sans écrire de fichier) |
| `GPAD_MODE` | `console`\|`desktop` : force le mode de session (banc ; sinon `XDG_SESSION_DESKTOP`/`XDG_CURRENT_DESKTOP`) |
| `PAD_FONDU_MS` | durée du fondu du menu système (défaut 140 ms ; banc : ralentir pour le mesurer) |
| `PAD_NO_KWIN`, `PAD_ICONE_TEST` | banc : sans KWin, test de résolution d'icône |
| `KWIN_SCRIPTS` | dossier des scripts KWin (`kwin/`) |

## Mesuré (overlay)

| Mesure | Valeur |
|---|---|
| glissement de sortie | bordure mesurée x=2118 → 2383 (repart à droite) ; marges layer-shell ignorées par KWin → décalage du **dessin** |
| volume dans la liste | 50 → 60 → 55 %, confirmé par `pactl` |
| A sur VOLUME | `MUTE true` puis `MUTE false` (niveau conservé) |
| FPS dans la liste | cran gauche → `fps=165` écrit dans le fichier de test ; fichier à `fps_limit=144` (hors crans) → droite `FPS_IDX 5 (165)`, gauche `FPS_IDX 4 (120)` depuis la vraie valeur, jamais depuis un cran par défaut |
| MangoHud dans la liste | cran droite → `vue=horizontal`, cran gauche → `vue=masque` |
| style | `--style truc` → `STYLE RETRO (retro) police=bitmap` ; `A` sur `STYLE` → `STYLE MODERNE (moderne) police=ttf` + fichier + bascule à chaud |
| vrr | `A` sur `VRR` → `VRR desactive` puis `kscreen-doctor -o` montre `Vrr: Never` sur chaque sortie ; second `A` → `Vrr: Automatic` (mesuré, `vrr=auto`) |
| glyphes | `GLYPHES 11 (xbox)` au premier dessin MODERNE ; manette Sony → `(ps)` |
| booster | catégorie `AFFICHAGE`, 3 « bas » depuis `FPS` (FPS → MANGOHUD → VRR → PRIORITE ACTIVE) → `SELECT PRIORITE ACTIVE` ; `A` → `BOOSTER actif` puis `BOOSTER inactif`, avec `kwriteconfig6 … autostart true\|false` + `systemctl --user restart\|stop plasma-foreground-booster.service` (HOME et `systemctl` factices) |


## Scan Bluetooth : page MANETTES et overlay d'attente

- Le menu système (Home maintenu) ne porte **plus** `MANETTES BLUETOOTH`,
  `RECHERCHER UNE MANETTE` ni `OPTIONS RESEAU` (retirés le 30/12/2026 sur
  demande) : il garde veille, mode, tout fermer, `DECONNECTER LA MANETTE` et
  les sorties. Les pages manettes/réseau vivent sur l'accueil. L'action
  `RECHERCHER UNE MANETTE` (scan continu) reste dans le code mais n'est plus
  exposée ; son historique : l'action lance le helper
  `gpad --bt-scan --manual --state <état>` (même binaire, aucun Wayland) et
  passe le menu sur une liste dédiée : ligne d'état dynamique
  (`Entree::ScanEtat` : recherche, manette trouvée, appairage, connexion,
  manette connectée, erreur), compteur `Entree::ScanTrouves` et seule action
  `ARRETER LE SCAN`. Pendant le scan, `apply_menu` ignore B/Échap, L1/R1 et
  L2/R2, `request_close` est refusé (sauf `quitter`/SIGTERM), l'inactivité est
  suspendue et le Home court ne ferme pas. `ARRETER LE SCAN` tue le helper,
  retire le fichier d'état et rend la liste normale ; la connexion (phase
  `connected`) coupe le helper, affiche « MANETTE CONNECTEE » ~1,2 s puis ferme
  le menu automatiquement. Un helper mort (bluetoothctl absent, tué) libère le
  menu avec `SCAN INTERROMPU` plutôt que de le bloquer à vie.
- Le helper (`src/btscan.rs`) est partagé par le mode jeu (`gpad-trigger`
  lance `--auto`) et le menu (`--manual`). Filtrage strict, priorité aux
  manettes déjà appairées, journal des refus une fois par MAC et machine
  d'état détaillés → `trigger/AGENTS.md` (« Scan Bluetooth et appairage
  automatique »). Le parsing/filtre/actions viennent du crate partagé
  `src/gablue-pads` (même code que glauncher, voir `src/gablue-pad/AGENTS.md`
  « Logique BlueZ partagée »).
- `--attente <fichier>` est l'overlay du mode jeu sans manette : surface
  layer-shell plein écran transparente, région d'entrée vide, carte 640×156 en
  bas (aucun voile, aucun grab, aucun KWin) qui relit l'état toutes les 150 ms.
  `gpad-trigger` la lance et l'arrête ; sans état lisible elle affiche
  « RECHERCHE DE MANETTE… ».
- Tests unitaires : `btscan::tests` (filtre téléphone/casque/souris/clavier
  vs DualSense/Xbox/8BitDo, classe/apparence, état lu/écrit, libellés) et
  `tests::menu_scan_manuel_et_sortie_bloquee` (liste de scan, sortie bloquée
  hors `quitter`). Banc headless gamescope + `vpad` + stub `BLUETOOTHCTL` :
  voir le rapport TK-15.

## Page Manettes Bluetooth (appairage manuel, TK-22)

- **Entrée** : `MANETTES BLUETOOTH` sur l'accueil (toutes sessions) ; retirée
  du **menu système** le 30/12/2026. `--focus manettes` ouvre directement la
  page (banc). Pilotable
  entièrement à la manette : haut/bas, `A` agit, `B` remonte d'un niveau
  (`MANETTE` → `MANETTES` → accueil, curseur sur la ligne), `L1`/`R1`
  reviennent à l'accueil. Le titre est `MANETTES` / `MANETTE`.
- **Page `MANETTES`** : inventaire relu via le crate partagé `src/gablue-pads`
  (`bluetoothctl devices`/`Paired`/`Connected`/`info`, filtre strict :
  téléphone/casque/souris/clavier jamais listés), trié connectées d'abord,
  puis appairées, puis par nom ; **sections** `MANETTES CONNECTEES`,
  `MANETTES APPAIREES`, `AUTRES MANETTES` (`Entree::Titre`, 34 px, non
  sélectionnables) quand l'état change. Chaque ligne (`Entree::Manette(i)`,
  hauteur 66) : nom sur toute la largeur (vert si connectée), puis ligne 2
  état + batterie en % (`CONNECTEE - 82 %`, **uniquement si connectée** :
  BlueZ garde la dernière valeur en cache après déconnexion, `batterie_visible`)
  et **jauge de batterie** à gauche (24 px, rouge ≤ 20 %), action courte
  **alignée à droite** (`Déconnecter` / `Synchroniser` — plus de `Connecter`
  pour une manette déjà appairée : elle se reconnecte seule à l'allumage par
  le bouton PS, demandé le 30/12/2026). Première ligne `RECHERCHER UNE
  MANETTE` / `ARRETER LA RECHERCHE` : lance le helper `gpad --bt-scan
  --manual` (scan sans timeout) qui **associe toutes les manettes trouvées**
  — appairage `NoInputNoOutput` + `trust` + connexion, priorité/reconnexion
  d'une manette déjà appairée — et continue jusqu'à `A` sur `ARRETER LA
  RECHERCHE` ou la fermeture de la page/overlay (jamais borné à 10 s, jamais
  arrêté à la première manette : `Session::associes` évite de retraiter les
  manettes déjà associées pendant la session). La page suit le fichier d'état
  toutes les 120 ms (`rafraichir_scan_manettes` : message + ligne d'étape sur
  la manette, `ENTREE::ManettesRecherche`/`ManettesMessage`) et relit
  l'inventaire aux phases `Trouve`/`Connecte` pour afficher chaque manette
  associée en vert. Filtre strict BlueZ inchangé (jamais téléphone/casque/
  souris/clavier).
- **Page `MANETTE`** : titre + état/batterie ; action primaire explicite
  seulement si utile (`Synchroniser` = appairage `NoInputNoOutput` + `trust` +
  connexion pour une manette inconnue, `Déconnecter` si connectée) — une
  manette **déjà appairée déconnectée** n'a plus de ligne `Connecter` : il
  reste `OUBLIER L'APPAIRAGE` (`bluetoothctl remove`) avec **confirmation
  armée** : premier `A` arme (`OUBLIER:<mac>`, ligne en rouge + hint, journal
  `ARME OUBLIER <mac>`), second `A` exécute, `B` désarme ; aucune suppression
  sans ce second appui. Étape en cours affichée (`EN COURS`), succès/erreur
  clairs (`appairage impossible : Failed to pair…`, `bluetoothctl absent`,
  `No default controller`, timeout BlueZ…) puis retour à l'état normal ;
  l'inventaire est relu après chaque action, et une manette disparue (ex.
  oubliée) ramène à la liste. Messages dynamiques passés par `maj_ascii()`
  (capitales ASCII pour RETRO) puis `joli()` en MODERNE (table `ACCENTS`
  étendue ; `connectees`/`appairees`/`trouvees`).
- **Cycle de vie et verrou** : `arreter_manettes()` coupe le helper de
  recherche (SIGTERM + attente + suppression de l'état), l'inventaire et
  l'action en cours à la sortie de la page (B/L1/R1), sur `request_close`,
  `cacher()` et en fin de boucle/session ; `rafraichir_manettes()` draine les
  évènements et interroge le helper à chaque tour. Le helper `gpad --bt-scan
  --manual` prend lui-même le verrou `flock` partagé (coupe un scan auto
  vivant) : la page ne prend plus de verrou et ne tue le helper que pour
  l'arrêter (jamais deux scans radio concurrents). Tous les `bluetoothctl`
  portent `PR_SET_PDEATHSIG` (crate `gablue-pads`) : un gpad tué net ne laisse
  aucun appairage orphelin. Journal : `PAGE MANETTES`, `PAGE MANETTE <mac>
  (<nom>)`, `BT MANETTES inventaire n=… […]`, `BT MANETTES scan
  auto-pairing pid=…`, `BT MANETTES scan phase=… nom=… trouves=…`, `BT
  MANETTES stop scan`, `BT MANETTES scan fini…`, `ACTION mac=`, `etape …`,
  `FIN mac=… ok=/erreur=`, `OUBLI mac=`, `ARME OUBLIER <mac>`, `MANETTE
  disparue -> MANETTES`.
- **Tests** : `cargo test` du crate `gablue-pads` (parsing/filtre/actions,
  `action_pour` : appairée → `Aucune`) + `tests::manettes_libelles_tri_et_casse`
  ici (libellés de scan, états, tri, batterie visible connectée seulement,
  casse/joli, sélection/hauteur des entrées) ; banc headless gamescope + stub
  `BLUETOOTHCTL` (association continue de deux manettes successives, arrêt,
  inventaire filtré, Synchroniser/Déconnecter, oublier + ré-appairage,
  SIGTERM/PDEATHSIG) : vérifié 30/12/2026 (helper manuel associe deux manettes
  à la suite puis reste en phase `scan`).

## Page `OPTIONS RESEAU` (filaire / Wi-Fi, tâche du 30/12/2026)

- **Entrée** : `OPTIONS RESEAU` sur l'accueil (toutes sessions, **en dernier**
  après `OPTIONS DE CAPTURE`), retirée du **menu système** le 30/12/2026, avec
  chevron `>` de sous-menu ; `MANETTES BLUETOOTH` en porte un aussi.
  `--focus reseau` ouvre directement la page (banc). Pilotage manette :
  haut/bas, `A` agit sur la ligne, `B` revient à l'accueil/menu système (curseur
  sur `OPTIONS RESEAU`), `L1`/`R1` reviennent à l'accueil. Page hors cycle
  L1/R1, comme `MANETTES`. Titre `OPTIONS RESEAU`, même chevron `>` que
  `MANETTES BLUETOOTH` et les catégories. Les options réseau de glauncher ont
  été retirées le 30/12/2026.
- **Contenu** (`src/network.rs`, réutilise `nmcli`/NetworkManager sans démon
  ni root ; parsing testé sur les sorties réelles du poste, SSID échappés,
  dédoublonnage par signal, tri connecté d'abord puis signal) :
  - ligne 0 `SCANNER LES RESEAUX` (un scan Wi-Fi `--rescan yes` **à la
    demande**, une passe à l'ouverture ou sur `A` ; jamais en boucle ; libellé
    `SCAN EN COURS...` pendant la lecture) ;
  - ligne `RESEAU_MESSAGE` (état/étape/erreur, non sélectionnable) ;
  - **sections explicites** `RESEAU FILAIRE` et `RESEAUX WI-FI` (`Entree::Titre`,
    34 px, non sélectionnables) : le filaire et le Wi-Fi ne se confondent plus
    dans une liste plate (refonte du 30/12/2026) ;
  - interfaces **filaires** (`Filaire <iface>`, 66 px) : titre vert si connecté,
    ligne 2 `connecté - <IPv4>` / `déconnecté`, action `Connecter`/`Déconnecter`
    **alignée à droite de la 1re ligne** (échelle 2, couleur d'accent — elle
    n'est plus noyée en bout de détail) ;
  - réseaux **Wi-Fi** (`<SSID>`, 66 px) : titre vert si connecté, action
    `Déconnecter` / `Connecter` / `Mot de passe` (libellé court, plus de
    « Connecter (mot de passe) » tronqué) alignée à droite de la 1re ligne ;
    ligne 2 = `connecté - <N>% - <sécurité>` ou `<N>% - <sécurité>` (sécurité
    `WPA2/WPA3`, `ouvert`), **jauge de signal 4 barres** à droite (aucun texte
    coupé en bout de ligne) ; `AUCUN RESEAU WIFI` / `AUCUNE INTERFACE RESEAU`
    sinon. Seuls `ethernet` et `wifi` sont gardés (ni boucles, ni ponts, ni
    `tailscale0`). **Liste longue** : `Page::Reseau` est défilante
    (`reg_top`/`ajuster_defilement`) avec barre de défilement à droite, comme
    `MANETTES` ; la sélection suit la ligne malgré l'insertion des sections.
  - Wi-Fi déjà connu : `nmcli connection up id <SSID>` (secret dans le profil
    NetworkManager) ; ouvert inconnu ou déjà connu : `device wifi connect` sans
    mot de passe ; connecté : `device disconnect <iface>`.
- **Mot de passe Wi-Fi (réseau inconnu sécurisé)** : `A` ouvre le **clavier
  virtuel en saisie interne** (`ouvrir_clavier_saisie`, `kbd_saisie`) sans
  effacer le panneau. Les touches composent le texte dans le clavier au lieu
  d'être injectées par uinput (aucun `Injection::new` dans ce mode) : `A/Croix`
  tape la touche (casse/AltGr du keymap de la session, accents morts composés
  par `composer_accent`), `Triangle` espace, `Carré` efface, `R2` valide,
  `Rond`/`Échap` annule. Le titre du clavier affiche `MOT DE PASSE WIFI - N
  CAR.`. Un mot de passe vide est refusé sans fermer (`mot de passe vide...`).
  À la validation le texte part directement dans `nmcli device wifi connect
  <SSID> password <mot> ifname <iface>` puis est effacé (jamais écrit sur
  disque ni journalisé) ; une fin d'action relit l'état avec `--rescan no`
  (pas de radio consommée). `fermer_clavier` en mode saisie annule et revient
  au panneau (ne ferme pas l'overlay).
- **États et journal** : fils de fond `network::instantane_async` /
  `network::lancer_reseau_async` → canal `reseau_tx/rx` drainé à chaque tour
  (`rafraichir_reseau`, même hors page), une action à la fois (`reseau_occupe`
  porte l'étape sur la ligne et dans le message), `reseau_lecture` pour le
  scan ; jamais de scan radio en boucle. Journal : `PAGE RESEAU`, `RESEAU ETAT
  filaires=… wifi=… reseaux=…`, `RESEAU scan`, `RESEAU ACTION cible=…`,
  `RESEAU MDP ssid=…`, `RESEAU FIN cible=… ok/erreur=…`, `RESEAU MDP annule`,
  `RESEAU retour`.
- **Limites assumées** : pas de 802.1X/hotspots captifs ; un profil Wi-Fi dont
  le nom diffère du SSID n'est pas reconnu comme connu ; la liste Wi-Fi hors
  rescan est le cache NetworkManager ; le mot de passe est passé en argument à
  `nmcli` le temps de la commande (même comportement que l'ancien écran
  glauncher).
- **Tests** : `network::tests` (parsing `device show`, `wifi list`,
  `profils`, échappement `:`, tri, actions et erreurs `Error:` ;
  `instantane_reseau_reel` ignoré) + `clavier::tests::saisie_interne_capture_les_touches`,
  `accents_morts_composes_en_saisie`, `tests::reseau_libelles_et_selection`,
  `categories_et_session` (`OPTIONS RESEAU` dernier sur l'accueil, absent du
  menu système comme les manettes). Banc : `--focus reseau` (commande `nmcli`
  réelle ou stub dans `PATH`).

## Page `OPTIONS AUDIO` (sorties, entrées, applications — 30/12/2026)

- **Entrée** : `OPTIONS AUDIO` sur l'accueil (toutes sessions, juste avant
  `OPTIONS RESEAU`), chevron `>` de sous-menu, absente du **menu système** ;
  `--focus audio` ouvre directement la page (banc). Pilotage manette :
  haut/bas, `A` agit, `B` revient à l'accueil (curseur sur `OPTIONS AUDIO`) ou
  de la page `SORTIE` vers `OPTIONS AUDIO` (curseur sur l'application),
  `L1`/`R1` reviennent à l'accueil. Titres `OPTIONS AUDIO` et `SORTIE` (page
  de choix de sortie d'une application).
- **Les démons audio des manettes restent visibles pendant le menu** : le gate
  BPF exempte `dualsense-neo` et `gablue-ds4bt` par leur `comm` (sinon le sink
  DualSense quittait sur `EAGAIN` et disparaissait de `pactl list sinks`,
  `sorties=2` au lieu de 3 — constaté le 31/12/2026 ; détail →
  `../gate/AGENTS.md`).
- **Source unique `pactl`** (`src/audio.rs`, `LC_ALL=C`, `LANGUAGE=C`,
  surcharge `PACTL` pour le banc ; aucun démon, aucun root) : `pactl info`
  (sortie/entrée par défaut), `list sinks`, `list sources` (les sources
  `monitor` — `Monitor of Sink` ≠ `n/a` — sont **écartées**, seuls les vrais
  micros sont listés), `list clients` + `list sink-inputs` (flux par
  application). Parsing pur et testé sur des sorties réelles figées,
  `instantane_audio_reel` ignoré par défaut.
- **Contenu** (`Entree::AudioSortie/AudioEntree/AudioAppli`, hauteur 66,
  sections `Entree::AudioSection` `SORTIES`, `ENTRÉES`, `APPLICATIONS`
  (hauteur 44 : barre d'accent, libellé et filet fondu) ; message
  `AudioMessage`, ligne vide `AudioVide(&'static str)` non sélectionnables) :
  - **présentation (30/12/2026, refonte « pro »)** : chaque ligne a une
    **tuile d'icône 36 px** (`GenreAudio` : `Sortie` haut-parleur, `Hdmi`
    écran, `Entree` micro, `Appli` double croche, `Manette` manette) —
    fond ardoise `carte_icone` + pictogramme accent, ou vert
    `carte_icone_actif` + pictogramme `ok` si l'élément est actif/défaut —
    et une **pastille** à droite : bouton plein accent `Définir`/`Choisir`
    (texte sombre) ou badge vert plein `Défaut`/`Actuelle`. Le titre passe
    par `text_reduit_brut` (3→2 puis troncature), le détail par
    `text_fit_brut` (ellipse `…` en MODERNE, coupure sur le mot précédent ;
    `...` en RETRO bitmap à chasse fixe). En **MODERNE**, titre sur toute la
    largeur et pastille sur la ligne de détail ; une ligne sans détail dont
    le titre tient à côté de la pastille est centrée sur une seule ligne. En
    **RETRO**, la pastille est sur la ligne de titre et le détail garde toute
    la largeur (chasse fixe large). La page `SORTIE` ouvre sur une **carte
    d'en-tête** (`AudioAppliTitre`, hauteur 84 : nom de l'appli + `Sortie :
    <sortie>`), puis la section `SORTIES`.
  - **icône manette (DS4 / DualSense)** : `audio_est_manette` reconnaît une
    sortie/entrée de manette Sony d'après `name`/`description`/`device`
    (`dualsense`, `dualshock`, `ds4`, `playstation`, `dualsense-neo`),
    jamais d'après le libellé/le moniteur (un téléviseur « Sony » ne doit
    pas devenir une manette). Même sink que le son sorte par le haut-parleur
    interne ou par le jack 3,5 mm (`dualsense-neo` et `gablue-ds4bt` suivent
    tous deux le jack ; le DS4 joue par son haut-parleur interne sans casque,
    son libellé est `DualShock 4 (Bluetooth)`) : l'icône manette est la même
    dans les deux cas, elle identifie l'appareil et pas le transducteur.
  - **libellés** : `EntreeAudio` sépare le suffixe de port ` Internal
    Microphone` de la description PipeWire (« DualSense wireless controller
    (PS5) » en titre, « Internal Microphone » en détail) pour éviter un
    titre interminable tronqué.
  - **sorties** : `Entree::AudioSortie(i)` — badge `Défaut` si c'est la
    sortie par défaut, sinon bouton `Définir` ; `A` fait
    `pactl set-default-sink` **et déplace vers la nouvelle sortie les flux
    qui étaient sur l'ancienne sortie par défaut** (un flux déjà routé à la
    main reste où il est), pour que le choix s'entende tout de suite ;
  - **entrées** : `Entree::AudioEntree(i)` — même langage (badge `Défaut` /
    bouton `Définir`), `A` fait `pactl set-default-source` et déplace les
    `source-outputs` branchés sur l'ancienne entrée ;
  - **applications** : `Entree::AudioAppli(i)` — flux regroupés par
    `application.name` (`audio::grouper_applications`, tous les flux d'une
    même appli bougent ensemble) ; détail `Vers <sortie>` (ou `Plusieurs
    sorties`, `- muet`), bouton `Choisir` ouvrant la page `SORTIE` (carte
    `AudioAppliTitre` = nom + `Sortie : <sortie>`) qui liste les sorties ;
    `A` sur une destination déplace les flux (`pactl move-sink-input`) puis
    revient sur `OPTIONS AUDIO` avec le message de résultat ; une appli qui
    disparaît pendant qu'on choisit ramène automatiquement à la liste.
  - **HDMI multiples** : le libellé d'une sortie HDMI/DP est toujours
    numéroté — `HDMI 1 - <moniteur>`, `HDMI 2 - <moniteur>`… — d'après le
    profil ALSA (`hdmi-stereo` = 1, `hdmi-stereo-extra1` = 2, `-extraN` = N+1)
    ou le port actif (`Active Port: hdmi-output-0` = 1, `hdmi-output-1` = 2,
    …), le moniteur venant de `node.nick`/`alsa.name` (repli : crochet
    `[…]` de la description) ; deux ports HDMI de la même carte ne se
    confondent donc jamais, même quand `Description` est identique. La 2e
    ligne affiche le contrôleur (`device.description`). Les titres
    dynamiques passent par `text_reduit_brut`/`text_fit_brut` (échelle 3→2
    puis troncature) : la casse du moniteur (`VX2718-2KPC`) et des noms
    d'appareils est conservée en MODERNE, sans la casse de phrase de `joli`.
- **Rafraîchissement et journal** : lecture synchrone à l'entrée (~20 ms),
  après chaque action et **une fois par seconde** tant que la page est
  visible (les flux applicatifs changent seuls) ; comparaison d'instantané,
  reconstruction des lignes et `dirty` seulement si l'état change. Journal :
  `PAGE AUDIO`, `AUDIO ETAT sorties=… entrees=… applis=… defaut=…`,
  `AUDIO ACTION sortie=…/entree=…`, `AUDIO APPLI <nom> -> <sortie>`,
  `AUDIO FIN … ok=/erreur=`, `AUDIO retour`, `PAGE AUDIO APPLI …`.
- **Tests** : `audio::tests` (parsing sinks/sources/clients/sink-inputs,
  monitors marqués, défauts, `source-outputs`, HDMI 1/2 par profil et par
  port actif, `hdmi` générique non répété, regroupement par appli,
  séparation `Internal Microphone`) + `tests::audio_libelles_et_selection`
  (sélection, hauteurs 44/66/84, casse/joli, `OPTIONS AUDIO` sur l'accueil
  avant `OPTIONS RESEAU`, absent du menu système) et
  `tests::audio_detection_manette` (DualSense USB/BT, DS4, HDMI « Sony TV »
  et micro USB non détectés). Banc headless gamescope + stub `PACTL`
  (captures RETRO/MODERNE de la page audio et de la page `SORTIE`, dump
  temporaire du tampon retiré ensuite) : `67 passed, 0 failed, 2 ignored`
  le 31/12/2026 ; `--focus audio` lit aussi le poste réel en lecture seule.
