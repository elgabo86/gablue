# RetroPlayer — contrat du sous-projet

Navigateur et lecteur de bandes-son de jeux rétro (joshw.info), GUI egui.
Le code vit **ici** (`gablue/src/retroplayer/`) ; le dépôt standalone et le TUI
Go d'origine ont été abandonnés (20/11), il n'en reste rien.

Montage « B » : `zxtune123` décode en WAV, `rodio` joue, la boucle « comme dans le
jeu » est tenue par notre source audio (pas par zxtune).

## Nom et périmètre

L'application s'appelle **RetroPlayer** : paquets `retroplayer` /
`retroplayer-core`, binaire `retroplayer`, app_id Wayland `retroplayer`, cache
`~/.cache/retroplayer`, variables `RETROPLAYER_*`.

Elle a porté le nom **GTracker** du 22/11 au 09/12/2026, avec un arrangeur
multitrack (mixer, tempo, découpe, projet) : cet arrangeur est **retiré** sur
demande user (09/12), le retour au simple lecteur est fait dans un seul commit
(jamais de renommage partiel, l'image pointerait sur un binaire absent).

Les données déjà sur le poste sont reprises, pas perdues : `util::cache_root`
renomme `~/.cache/gtracker` → `~/.cache/retroplayer` au premier lancement (et
`gtracker.db` → `retroplayer.db`), et `GTRACKER_CACHE`/`GTRACKER_RAM_MB` restent
acceptés en repli. Les exports déjà présents dans `~/Musique/GTracker/` ne
bougent pas ; les nouveaux vont dans `~/Musique/RetroPlayer/`.

## Installation dans l'image

- `Containerfile-gablue`, étape `retroplayer-build` (toolchain jetée) :
  `COPY src/retroplayer/{Cargo.toml,Cargo.lock,crates,assets}` puis
  `files/scripts/build-retroplayer` (`alsa-lib-devel` + `pkg-config` pour `cpal`)
  → `/out/retroplayer`, récupéré par
  `COPY --from=retroplayer-build /out/retroplayer /usr/bin/retroplayer`.
  **`assets/` est obligatoire** : l'icône est embarquée par `include_bytes!`.
- `.desktop` : `files/system/all/usr/share/applications/retroplayer.desktop`
  (`StartupWMClass=retroplayer`) ; icône vectorielle :
  `files/system/all/usr/share/icons/hicolor/scalable/apps/retroplayer.svg`.
  L'app_id Wayland est fixé dans `main.rs` (`ViewportBuilder::with_app_id`) : sans
  lui KWin ne rattache pas la fenêtre au `.desktop` et affiche l'icône générique.
- Icône : `assets/make-icon.py` (PIL, supersampling 4×) écrit `assets/icon.rgba`
  (128×128, embarquée), `assets/icon-512.png` et `assets/icon.svg`, **plus la copie
  installée** dans `files/system/.../scalable/apps/` — une seule source, jamais
  deux dessins à garder synchro. Relancer le script après toute retouche.
- Décodeur de secours : étape `vgmstream-build` →
  `COPY --from=vgmstream-build /out/vgmstream-cli /usr/bin/vgmstream-cli`
  (`vgmstream.rs` le trouve par PATH).
- Runtime : `zxtune123` (décodage WAV de RetroPlayer) est installé par
  `files/scripts/post-install` ; le tarball ZXTune apporte aussi `zxtune-qt`
  (GUI Qt) et son entrée de bureau, **exclus** du démontage tar — ne pas
  ré-exclure `zxtune123` comme le faisait l'ancienne version Go.

## Layout

- `crates/core` — bibliothèque : base SQLite (`db`), scraping joshw.info (`joshw`),
  téléchargement/extraction 7z + `.m3u` (`archive`, `m3u`), décodage (`decode`),
  lecteur (`player`), boucle (`loopdetect`, `spc`, `psf`, `genh`), export MP3/FLAC
  + tags (`convert`), divers (`util`, `model`, `vgmstream`).
- `crates/gui` — binaire `retroplayer`, egui/eframe **Wayland natif** (`eframe`
  avec la seule fonctionnalité `wayland` : la règle de la maison interdit X11, et
  un client XWayland n'est qu'un `WM_CLASS` pour KWin). Une seule fenêtre, un
  seul fichier `main.rs`.
- `bin/zxtune123` n'est pas versionné : cherché dans `$ZXTUNE`,
  `~/.cache/retroplayer/bin`, `bin/`, puis `PATH`.

## Interface (ce que l'utilisateur voit)

- Deux vues : **Catalogue** (toute la base joshw.info) et **Téléchargés**
  (archives déjà extraites, supprimables). Recherche multi-mots, filtre par
  console, tri nom / console / date.
- Double-clic sur une archive → téléchargement, extraction, liste des pistes.
  Clic sur une piste → décodage puis lecture.
- Lecteur : lecture/pause, position (seek), volume, boucle, piste précédente /
  suivante, état du titre et de la boucle retenue.
- **Boucle** : OFF au démarrage (demande user, 19/11). Fenêtre par défaut =
  A/B enregistrée en base → boucle du format (VGM, `.spc` ID666) → période
  détectée dans le rendu (PSF) → longueur du `.m3u` recalée → fichier entier.
  Le mode est global (piste suivante incluse). Une piste se termine **net**, sans
  fondu de sortie (demande user, 20/11) ; la couture de boucle a un fondu croisé
  de 2 ms (voir plus bas).
- **A/B** : deux bords réglables à la souris, mémorisés par piste dans `loops`
  (`db.set_loop_window`) ; le bouton « piste entière » efface la ligne pour que
  le morceau complet redevienne accessible.
- Export : dossier cible (dossier Musique XDG + `RetroPlayer`), MP3 (VBR de
  zxtune) ou FLAC, tagué titre / compositeur / album.

## Build / test

```
./build.sh                      # dev local : génère .build/alsa/alsa.pc (en-têtes de brew) puis cargo build --release
cargo test -p retroplayer-core  # loopdetect, m3u, liens et noms joshw, décodage
./check.sh                      # tests des deux crates, doit finir par OK
cargo run -p retroplayer-core --example loopcheck -- /chemin/piste.psf   # fenêtre + tours
cargo run -p retroplayer-core --example probe -- /chemin/piste.spc        # durée sans rendu
cargo run -p retroplayer-core --example inspect -- /chemin/fichier.vgz
cargo run -p retroplayer-core --example scancheck -- <id>                 # pistes vues dans une archive
./run.sh
```

Dans l'image, le build ne passe pas par `build.sh` : `build-retroplayer` installe
`alsa-lib-devel`/`pkg-config` et appelle `cargo build --release --locked` (le
bricolage `alsa.pc` ne sert qu'à Kinoite, où les en-têtes manquent).
Vérification headless préférée à la GUI : `loopcheck` imprime la fenêtre détectée
et le nombre de tours en quelques centaines de ms.

## Règles et pièges (vécu)

- `cpal` exige les en-têtes ALSA absents de Kinoite : headers de brew + `libasound.so.2`
  du système lié via un `alsa.pc` généré. Ne pas remplacer par la libasound de brew
  (les plugins PipeWire sont ceux du système).
- `zxtune123 --wav filename=…` **n'écrit rien** (sortie 0, silence) si l'extension de
  sortie n'est pas audio → toujours écrire `.part.wav` puis renommer (vécu 19/11).
- Compteurs VGM en échantillons 44,1 kHz à partir de la v1.50 ; en ticks avant.
- `--null` joue à vitesse maximale : réservé aux tests de touches.
- L'API egui 0.37 est centrée `Ui` : `App::ui(&mut self, ui, frame)`, `Panel::top(..).show(ui, ..)`,
  `CentralPanel::show(ui, ..)`.
- Le dossier `folder` de la base est la source de l'URL (`a`…`z`, `0-9`, `zzz_*`) ;
  recalculer la première lettre casse les entrées `zzz_*` (bug de la version Go).
- **Mise à jour du catalogue : un dossier raté cachait des jeux entiers.** `joshw::update`
  lançait un thread par site (24 requêtes d'un coup, timeout 15 s) et avalait tout
  `Err` (`if let Ok(…)`) : un passage laissait des **sites entiers** absents (GBS, SMD,
  Wii…) et des dossiers tronqués, sans un mot — « il ne trouve pas Yoshi's Island sur
  SNES » (vécu 24/11 : base à 25 329 lignes au lieu de 39 646, dossier `spc/s` à 87
  entrées sur 410). Règles : un **404** est un dossier absent du site (tous n'ont pas
  `zzz_prototypes`) → `Ok("")`, pas un raté ; toute autre erreur **remet le dossier en
  fin de file** (5 tentatives, pause croissante, 4 requêtes à la fois — l'IPv6 de
  joshw.info est injoignable d'ici, `ureq` sort parfois « Network is unreachable »,
  constaté 24/11) ; `UpdateReport` porte `inserted` **et** `failed`, l'UI affiche
  « N dossiers non récupérés, relancer la mise à jour » et les URL partent sur stderr.
  Mesure après correction : 0 raté sur 696 dossiers, 128 s. L'update est **additif**
  (`INSERT OR IGNORE`, rien n'est supprimé) : le relancer ne coûte que le réseau.
- Cache : `~/.cache/retroplayer/{retroplayer.db,archives/<id>,bin}` — compatible avec la
  base de l'ancienne version (mêmes tables `files`). Les échantillons décodés ne vont
  pas sur le disque : cache mémoire (`RETROPLAYER_RAM_MB`, 512 Mo par défaut).
- `archives/<id>/.complete` contient `CACHE_VERSION` : l'incrémenter quand l'analyse des
  pistes change, sinon les caches existants gardent un index périmé **sans retélécharger**
  (vécu 19/11 : titres « Title Theme,0:01:55.087 » figés dans la base).
- Un dossier `archives/<id>` sans `.complete` **n'est plus supprimé** : une analyse de
  pistes qui échoue (aucune piste reconnue) laissait le dossier sans marque, et la
  tentative suivante effaçait des centaines de Mo déjà extraits avant de les
  re-télécharger (vécu 21/11, Super Mario Galaxy : 732 Mo). L'extraction 7z réécrit
  par-dessus, elle est idempotente. Conséquence : `CACHE_VERSION` doit être incrémenté
  dès que `scan` change (passé à `5` quand `walk` a accepté les formats vgmstream).
- **Index des `.m3u` : vérifier la base avant de s'y fier.** Les sets GBS écrivent
  `0,1,…,N-1` (le premier morceau porte l'index 0) alors que zxtune compte à partir
  de 1 (`?#0` est invalide) : sans décalage, chaque piste jouait le morceau
  *précédent* — titre, durée et boucle tombaient sur un autre morceau (vécu 21/11,
  Wario Land GB : « Title » jouait un thème de niveau). `m3u::parse` décale tout de
  +1 dès qu'une ligne porte l'index 0 (NSF, indexés à 1, ne bougent pas ; `$00`
  hexa est déjà converti en 1). Une réindexation vide les fenêtres A/B de l'entrée
  (`loops`) : elles désigneraient un autre morceau.
- **Durée `.m3u` = arrondi à la seconde, donc trop courte.** Boucler dessus perd un
  bout à chaque tour (vécu 21/11, Kirby's Adventure NES « Vegetable Valley » : 38 s
  annoncés, boucle réelle **38,318 s** — mesuré sur l'enveloppe, pic net, et le
  signal n'est *pas* reproductible à l'échantillon, seul le RMS l'est). Le rendu
  contient plusieurs tours : `loopdetect::refine_announced` cherche la meilleure
  médiane de corrélation à ±0,8 s (enveloppe 5 ms, fenêtres 6 s, toutes les
  positions) et n'accepte que ≥ 0,90. Sous ce seuil seulement, `detect` peut
  proposer une période dans ±10 % de la durée annoncée. Sonde : 300–400 ms par piste
  (mise en cache mémoire).
- Durées `.m3u` : `88` (s), `M:SS`, `M:SS.mmm`, `H:MM:SS` — `parse_len` accepte les quatre
  et traite `0:00:00` comme une valeur valide (champ de boucle vide) ; filtrer les zéros à
  l'usage, pas au parsing.
- Durées manquantes (PSF/XA, sets sans `.m3u`) : `decode::probe` lance zxtune avec
  `stdbuf -oL --wav` et coupe le processus dès la ligne `Time: … Loop duration: …`
  (~30 ms/piste, aucun rendu gardé). zxtune met ses métadonnées sur **stdout**, et
  sans `stdbuf` elles restent dans le tampon jusqu'à la fin du rendu.
- Fondu PSF : zxtune l'applique **dans** la durée rendue en lecture unique (`fade`
  des tags `[TAG]`), mais **pas** en mode boucle — vérifié : `--loop --wav` rend des
  centaines de secondes à niveau constant (aucun fondu) et répète toutes les `length`.
  Donc la piste boucle sur `length` entière, pas sur `length − fade` (piège : couper
  au début du fondu ampute 8 s de musique, vécu Ape Escape 19/11).
  Le rendu de lecture est fait depuis une copie `.[stem].__nofade.psf` (tag `fade=0`,
  même dossier pour que `_lib=` résolve), supprimée juste après ; `walk()` ignore les
  fichiers cachés pour qu'elle ne devienne jamais une piste.
  **Les sets N64 (`.usf`/`.miniusf`) portent le même bloc `[TAG]`** (`length=2:25`,
  `fade=10`) : `psf::is_psf_like` doit donc les inclure, sinon zxtune rend le fondu
  dans les 2:25 et « la fin de chanson a un fade out » même en boucle (vécu 13/12,
  Zelda OoT « Title Theme » : queue à −44 dB au lieu de −32). Mesure du correctif :
  RMS par seconde des 15 dernières secondes d'un `decode::decode`, avant/après.
- **Boucle officielle des `.spc` (SNES)** : le tag ID666 texte la porte —
  « seconds until loop » (3 chiffres à 0xA9) + fondu (`0xAC`, ms) — et zxtune la
  respecte (595 s de boucle + 10 s de fondu = WAV de 605 s). `spc::loop_window`
  la lit et `decode`/`probe` la préfèrent au `.m3u` : `Some((0, 595))`, une passe.
  78 % des rips joshw mesurés portent le champ (300/386) ; les rippers le bourrent
  de **NUL** ou d'espaces, les deux se retirent avant `parse` (vécu 21/11 : `5\0\0`
  ignoré, la piste tombait sur la détection d'enveloppe). Pas de champ équivalent
  ailleurs : NSF/GBS/HES/SID n'ont pas de point de boucle (le driver boucle à
  l'exécution), PSF/USF donnent `length`/`fade`, VGM et GENH leur en-tête.
- `tracks.loop` / `tracks.loop_start` : `NULL` = jamais mesuré, `0` = mesuré sans
  boucle distincte, `> 0` = fenêtre. C'est ce qui évite de relancer la sonde à chaque
  ouverture. `PRAGMA user_version` invalide les mesures d'une version précédente
  (v2 : fenêtres PSF fausses ; v3 : boucle `.spc` non lue ; v4 : blanc de tête
  du rendu retiré, la timeline a bougé de 28 à 75 ms → `UPDATE tracks SET
  loop = NULL, loop_start = NULL`).
- **Fenêtre A/B en base : toujours la valider.** Une ligne `loops` périmée masque la
  boucle du format : constaté le 21/11, rendu PSF de 269 s et ligne `(0, 362 s)` en
  base → la boucle zxtune (20 → 192,6 s) n'était **jamais** jouée, l'intro et le
  silence après la boucle revenaient à chaque tour (« la boucle ne se fait pas alors
  que zxtune y arrivait »). Rejet si la fin dépasse `decoded.total`, ou si la
  fenêtre englobe la boucle détectée ; une A/B *intérieure* à la boucle reste
  valable.
- Boucle activable à tout moment, y compris après la fin du morceau : rodio a
  consommé la source, donc `Player` garde les PCM et `queue_from()` réinjecte une
  `LoopSource` (même chose pour seek/lecture après la fin). `LoopSource::next`
  enroule **avant** le test de fin de buffer : en mode boucle, la source ne rend
  jamais `None`.
- En boucle, l'UI affiche la **durée du cycle** (la fenêtre) ou, à défaut, la durée
  de la piste : zxtune rend 3 min fixes pour un NSF de 1:55, et la barre suit le cycle
  pour que le curseur warp au point de reprise. Le libellé rappelle la durée totale de
  la piste quand le rendu contient plusieurs tours.
- Piste entière : un A/B « appliquer » est écrit dans `loops` et revient **à chaque
  lecture** de la piste ; sans le bouton « piste entière » (qui supprime la ligne
  `loops`), le morceau complet n'est plus accessible (demande user, 21/11).
- Cache audio **en mémoire seulement** (`decode.rs`) : le rendu passe par un WAV
  temporaire dans `/dev/shm` aussitôt relu puis supprimé (fichier *et* dossier), et les
  échantillons restent en RAM pour les relectures — LRU plafonné à 512 Mo de PCM
  (`RETROPLAYER_RAM_MB`), analyse de boucle comprise dans l'entrée. Aucun WAV ne
  persiste : l'ancien cache disque montait à 1,7 Go pour 47 pistes (vécu 20/11) pour un
  gain nul. Supprimer une archive vide le cache mémoire (`decode::clear_ram_cache`).
- **La liste des pistes et le décodeur doivent accepter les mêmes extensions** :
  `walk` prend `is_audio(...) || vgmstream::handles(...)` (plus les fichiers non
  vides), sinon une archive dont tout l'audio passe par vgmstream apparaît **vide**
  (« aucune piste reconnue »). Vécu 21/11 : Super Mario Galaxy = 74 `.ast` +
  105 `.bms` de séquence, zéro piste — `.ast` manquait dans `vgmstream::EXTENSIONS`
  et dans `AUDIO_EXTS`. Les `.txtp` de 0 octet (marqueurs de canaux d'un rip
  multi-piste) sont ignorés ; les `.bms` Nintendo ne sont lus par **aucun** des deux
  décodeurs (zxtune sort en erreur) → ne pas les ajouter à `AUDIO_EXTS`.
  Diagnostic : `cargo run --release -p retroplayer-core --example scancheck -- <id>`.
- Formats que zxtune ne lit pas (`.txtp`, `.fsb`, `.bfstm`, `.btsnd`, `.hca`, `.at3`,
  `.at9`, `.xma`…) : repli sur `vgmstream-cli` (`vgmstream.rs`) — métadonnées `-I`
  (durée, points de boucle du format), décodage `-l 1 -f 0` (un tour, sans fondu),
  sous-piste `-s N`. `.vag` et `.mp3` restent à zxtune (reconnus, mesuré sur un set PS3
  `psf3.joshw.info`). Si vgmstream échoue (codec absent, conteneur exotique), `decode`
  **retombe sur zxtune** au lieu d'afficher une erreur.
- `loopingInfo` de `-I` est un sous-objet `{"start":N,"end":M}` (pas `loopStart`) : le
  lire à part, sinon la boucle du fichier est perdue (vécu 20/11, `.btsnd` Wii U).
- Build image : `files/scripts/build-vgmstream` (étape `vgmstream-build`), version
  r2168 épinglée + sha256. `USE_VORBIS` et `USE_MPEG` **indispensables** : les banques
  FSB5 des sets Switch/Wii U sont du Vorbis (39/207 fichiers lisibles sans, 207/207
  avec). `USE_FFMPEG=OFF` : les libs de l'image viennent de negativo17, `ffmpeg-devel`
  de Fedora donnerait un autre soname → binaire qui ne charge pas. Prix : Opus dans un
  FSB5 ne passe pas.
- PSF : `length` n'est **pas** la période de boucle, c'est N tours de la séquence
  (`loopdetect` : autocorrélation de l'enveloppe RMS, candidats `total/N`, affinage
  audio). Boucler sur `length` rejouait la même partie deux fois (vécu 20/11, Ape
  Escape « Dark Ruins » : 6:02 = 2 × 3:00.73). Résultat dans l'entrée du cache
  mémoire (`Decoded`), comme la boucle.
- Le premier tour peut être précédé d'un silence que les tours suivants n'ont pas
  (zxtune rejoue à partir du point de boucle) : `leading_silence()` démarre la boucle
  après lui, sinon on entend un blanc à chaque tour (vécu 20/11, « Stage Select » :
  218 ms). Une fenêtre « piste entière » en base (`loops`) cède à la période détectée :
  ce n'est pas un choix A/B.
- Une intro **non silencieuse** est sautée seulement si la transition est franche
  (`find_start` : 8 s de contenu répété après 8 s qui ne le sont pas) — vécu
  « Western Land » : intro 52 s puis boucle de 64 s, pour un `length` de 163 s (2,55
  tours, donc pas de « nombre entier de tours » à chercher). Un rendu qui varie à
  l'échantillon près (état de réverbération) ne donne aucune frontière fiable : on ne
  coupe rien.
- Période : `refine` garde le **maximum** de 4 fenêtres d'1 s (2 moitiés du rendu),
  pas la moyenne — mesuré 20/11 sur « Stage Select » : moyenne 0,43 partout (pic noyé
  par la réverbération, détection perdue), maximum 0,96. Le prix est qu'une coïncidence
  peut faire gagner quelques ms. D'où l'étape suivante.
- Recalage de couture (`detect` étape 5) : la période globale reste à quelques ms près,
  donc on recale la **fin** de boucle sur le début en corrélant une fenêtre courte
  (0,25 s) sur ±30 ms — court exprès, sinon la réverbération noie la comparaison.
  Mesuré : « Stage Select » passe de 5,9000 s (période de la grille) à 5,8835 s, ce que
  confirme une corrélation à 2 s sur le rendu (±0,1 ms).
- Le score d'un décalage est la **fraction** des positions où le contenu se répète
  (enveloppe RMS, fenêtres 2 s, balayage à 50 ms — une grille de 0,25 s rate le pic
  d'une période courte, vécu « Stage Select »). Un décalage qui revient des dizaines
  de fois (`total / P > 8`) est un motif, pas la boucle, et est écarté. L'analyse est
  refaite à chaque décodage (elle vit dans l'entrée du cache mémoire) : pas de fichier
  annexe à versionner.
- **Boucle des USF/miniusf N64 : le fichier entier**, et c'est mesuré, pas un oubli.
  Le `[TAG]` y donne bien `length`/`fade` (voir plus haut : ils servent à retirer le
  fondu), mais la période ne se détecte pas dans le rendu — corrélation max 0,28 sur
  « World Map », et `--loop` de zxtune relance le module toutes les `length` au lieu
  de révéler le point de boucle (relevé 21/11 : audio continu, mais la corrélation
  tombe à 0 aux redémarrages du module) → `decode` exclut ces formats de la branche
  de détection PSF (`psf::is_n64_usf`) et la piste boucle sur `total`, ce qui inclut
  l'intro éventuelle — le manuel A/B reste la solution pour ces sets. Le rendu en
  mode boucle ne peut pas être récupéré en flux : `filename=/dev/stdout` ne rend que
  l'en-tête (156 octets), le backend WAV écrit un en-tête provisoire et a besoin d'un
  fichier cherchable. Même conclusion pour un SPC sans `.m3u` : aucune longueur
  déclarée, la boucle reste le fichier entier.
- **Blanc numérique de tête de rendu : retiré du PCM** (vécu 21/11 sur FF8
  « Force Your Way », 36 ms ; étendu le 26/11). zxtune écrit **des zéros exacts**
  au début de chaque WAV rendu — la montée en régime de son moteur : mesuré
  74,94 ms à l'identique sur les USF N64 (Banjo-Tooie) et 28 à 39 ms sur les PSF
  (FF8). `decode_uncached` le retire du PCM (`head_zeros`, zéros exacts seulement,
  cap 200 ms) et décale d'autant les durées et fenêtres **absolues** (en-tête
  VGM/SPC, longueur `.m3u`) avec `shift_window` : sans ça la boucle désignerait un
  autre instant. `head_silence`/`LoopSource.head` restent un filet pour le PCM
  vgmstream, **rendus en échantillons entrelacés, pas en trames** — tout `pos` de
  `LoopSource` est un index d'échantillon. Version trames = index impair dès que la
  tête compte un nombre impair de trames (mesuré 1661 trames sur FF8) → **canaux
  inversés** : « une fois ça joue plus à gauche, une fois plus à droite » (vécu
  21/11). Test : `le_blanc_de_tete_ne_decale_pas_les_canaux`, plus
  `blanc_numerique_de_tete_retire` (rognage + décalage de fenêtre). Les fenêtres
  mesurées en base sont oubliées (`user_version` 4).
- **Blanc de tête/queue d'un fichier audio courant : retiré du PCM**
  (`decode::trim_edge_silence`, demande user 21/11). Un `.wav`/`.mp3`/`.flac`/`.ogg`
  peut commencer par une ou deux secondes de blanc ; seuil 1e-4 (le bruit de fond
  d'un mp3 n'est pas du blanc), cap 10 s de chaque côté, rien si le reste ferait
  moins d'une seconde. **Réservé à `util::is_common_audio`** : sur un chiptune, les
  points de boucle et la durée du `.m3u` sont absolus et ne survivraient pas au
  décalage.
- **Pas** de fondu de sortie : une piste se termine net (demande utilisateur, 20/11).
  Ne pas réintroduire de `fade` de sortie dans `LoopSource`.
- Fondu croisé de couture en boucle : **2 ms**, rampe en cosinus (`LoopSource.xfade`).
  Plus long (10 ms) = on mélange la fin de phrase et l'attaque suivante → flam audible
  (« quelques ms de décalage », vécu 20/11) ; plus court = la marche de la couture
  s'entend comme un clic (vécu 20/11, « mini coupe » sans fondu).
- Export : le backend MP3 de zxtune veut ses options en **une seule map séparée par
  des virgules** (`--mp3=mode=cbr,bitrate=320,filename=…`) : un titre contenant une
  virgule couperait le nom. On encode donc **toujours** dans un fichier temporaire au
  nom sûr, puis `rename` atomique dans le dossier d'export ; la détection
  d'écrasement (`… (2).mp3`) se fait sur le nom final. `--flac` n'existe pas dans
  zxtune (0.7.x, constaté 21/11) : le FLAC passe par un WAV temporaire puis
  `ffmpeg -c:a flac`, le WAV étant supprimé ensuite.
- Dossier d'export = dossier Musique XDG (`util::music_dir`) : `xdg-user-dir
  MUSIC`, puis `XDG_MUSIC_DIR` de `user-dirs.dirs`, puis `$HOME/Musique`. Ne jamais
  coder un nom en dur : sur ce poste c'est `~/Musique`, **sans « s »** (vécu 21/11).
  Sous-dossier `RetroPlayer`.
- egui 0.37 : `weak_text_alpha` vaut 0,6 par défaut, illisible sur les libellés
  11,5 px en thème sombre → passé à 0,78 dans `style()` (constaté 19/11, à
  revérifier à la prochaine version).

## État

Fait : base + recherche (par nom/console/année/tags), tri (nom, console, date),
filtre par console, mise à jour joshw.info, téléchargement/extraction avec cache
listé et supprimable (vue « Téléchargés »), pistes `.m3u`, lecture
(pause/seek/position/volume), boucle format + `.spc` + A/B en base, détection de la
boucle PSF dans le rendu, cache audio en RAM, export MP3/FLAC taggé, repli
`vgmstream-cli`, icône.

À faire : export « intro + N boucles + fondu », lecture des `.psf2`/`.ss2` non
couverts, repli quand `zxtune123` est absent (message clair au lieu d'une piste
muette).
