# dstest — couleurs vocales pour la lightbar DualSense

Commande Gablue `/usr/bin/dstest` (source unique `src/dstest/dstest`,
stdlib `/usr/bin/python3` uniquement) : on parle dans le micro de la DualSense,
TinyASR (`tinyasr`, installé dans l'image, modèle `fr-de` en français)
transcrit en continu, le script reconnaît la couleur en français et l'écrit
dans la lightbar **en direct** en hidraw. Aucun droit root, aucune règle udev
supplémentaire.

## Fichiers

- `dstest` — script principal, installé en `/usr/bin/dstest` par
  `files/scripts/build-dstest`.
- `tests/test_couleurs.py` — parseur de couleurs + rapports hidraw + écriture factice.
- `tests/test_e2e.py` — bout en bout sur PCM français (`tests/fixtures/rouge.pcm`).
- `tests/fixtures/rouge.pcm` — « Mets la lumière en rouge, s'il te plaît. »
  (16 kHz mono s16le, généré par edge-tts).

## Utilisation

```bash
dstest                                   # écoute le micro DualSense (auto-détecté)
dstest --verbose                         # affiche aussi les transcriptions partielles
dstest --dry-run                         # montre les couleurs sans écrire la manette
dstest --source <nom>                    # force une source PipeWire (test)
dstest --sink <nom>                      # force la sortie des bips (défaut : DualSense BT/USB auto)
dstest --hidraw /dev/hidraw10            # force une DualSense précise
dstest --list                            # hidraw DualSense, micros, tinyasr
dstest --set "bleu ciel"                 # applique une couleur et quitte
dstest --set 255,128,0                   # RGB direct
dstest --set off                         # éteint la lightbar
dstest --input-pcm fichier.pcm           # rejoue un PCM 16 kHz mono s16le
```

Commandes vocales : ~140 couleurs simples françaises (rouge, vert, bleu, jaune,
orange, violet, rose, cyan, magenta, turquoise, blanc, marron, brun, gris, or,
noir, écarlate, cramoisi, carmin, vermillon, bordeaux, olive, prune, pêche,
abricot, moutarde, taupe, saphir, sarcelle…), nuances (`bleu ciel`, `bleu nuit`,
`vert olive`, `rouge sang`, `rose clair`, `jaune d'or`…), modificateurs
(`rouge plus clair`, `plus foncé` seul), extinction (`éteins`, `noir`, `off`),
animation `arc-en-ciel` (cycle HSV 25 i/s, 4,8 s par tour, jusqu'à une autre
commande ; `arreter()` restaure la couleur stable), `sirène`/`sirène de police`/
`gyrophare` (alternance rouge/bleu toutes les 150 ms), et flash coloré :
`flash <couleur>` (3 par défaut), `4 flash blanc`, `7 flash bleu`, `flash bleu
7 fois`, chiffres ou mots français (1 à 30, plafonné), 120 ms allumé / 80 ms
éteint puis retour à la couleur précédente, ou extinction si aucune. Vibration :
`3 vibrations`, `trois vibrations`, `vibre 3 fois` (1 par défaut sans nombre,
plafonné à 30) — impulsions moteurs 180 ms allumé / 300 ms éteint, lightbar non
touchée. Bips sonores : `bip`, `1 bip`, `3 bips`, `trois bips`, `bip 2 fois`,
`2 fois bip` (1 par défaut, plafonné à 30) — WAV mono 48 kHz s16le généré en
stdlib (sinus 1 kHz, 90 ms, pause 90 ms, fondu 5 ms, volume 0,35), joué par
`pw-play --target=<sink>` ; sink = **DualSense choisie uniquement** (celle
sélectionnée par clignotement ou `--hidraw`) : en Bluetooth `dualsense-neo`,
en USB la carte ALSA du **même port USB** (sysfs `…/1-1` commun au HID
`1-1:1.3` et à l'audio `1-1:1.0` ; deux DualSense → chacune ses bips et son
micro) ; sans manette choisie, `dualsense-neo` prioritaire puis USB ; jamais un
sink DualShock 4 (corrigé 01/01/2027 : « DualShock 4 (Bluetooth) » contenait
« bluetooth » et passait avant la DualSense USB, les bips partaient sur la
DS4) ; erreur si aucune sortie DualSense pour la manette choisie ; `stop`/`arrête` tuent le `pw-play` en cours. `stop`/`arrête` coupent
aussi vibration et bips en cours. Le dernier effet prononcé gagne
(vibration/bip/couleur/flash/sirène). `stop`,
`arrête`, `éteins`, `off`, `noir` coupent toute animation et éteignent la LED.
La dernière commande prononcée dans l'énoncé gagne ;
le parseur déduplique par clé **canonique** (partiels puis commit) — flash :
RGB + nombre, couleur : RGB, vibration/bip : nombre — pour ne pas rejouer un
flash ou re-éclaircir `plus clair` quand le partiel se reformule (« 6 flashs
blancs » → « Six flash blancs… », « blanc »/« blancs », « flash »/« flashs »).

## Fonctionnement

- **Micro** : source PipeWire détectée par `pw-dump` (nom ou description contenant
  DualSense + micro) : USB `…DualSense…Headset__source` / `…Mic__source` /
  `dualsense_usb_internal_mic` ou Bluetooth `ds-mic` (interne) /
  `ds-mic-headset` (casque). Même association que le sink à la DualSense
  choisie : Bluetooth → `ds-mic`/`ds-mic-headset` (jamais un micro USB si le
  BT a été choisi), USB → carte du même port USB (sysfs ; le remap
  `dualsense_usb_internal_mic` est rattaché à l'unique carte USB DualSense) ;
  priorité au Bluetooth sinon. Ne suit **jamais** le
  défaut Plasma (`pactl get-default-source` : rien à voir avec le bip sur le
  haut-parleur interne). `parecord`
  sort du PCM 16 kHz mono s16le, poussé par blocs de
  100 ms dans `tinyasr stream --model fr-de --language fr`.
- **TinyASR** : commande `/usr/bin/tinyasr` et modèle `fr-de` fournis par
  l'image (`src/tinyasr/AGENTS.md`) ; la limite de 5 min par session du CLI est
  gérée par relance automatique tant que la session a duré ≥ 30 s ; une sortie
  plus précoce est une erreur (micro/modèle).
- **Lightbar sans root (comme Steam)** : ouverture en écriture de
  `/dev/hidrawN` (règle udev `71-sony-controllers.rules` / steam-input :
  `TAG+="uaccess"` pour `054c:0ce6` et `054c:0df2`) et envoi du rapport de
  sortie HID :
  - Bluetooth/uhid : rapport `0x31` (78 octets), `seq<<4` + tag `0x10`,
    `valid_flag1` bit 2 (`LIGHTBAR_CONTROL_ENABLE`) à l'offset 4, RGB aux
    offsets 47–49, CRC-32 (seed `0xA2`, `zlib.crc32`) LE en 74–77 ;
  - USB : rapport `0x02` (63 octets), flag à l'offset 2, RGB en 45–47, sans CRC.
  Le nœud hidraw est choisi parmi les DualSense (vendor `054c`, produit
  `0ce6`/`0df2`), priorité au driver `playstation` et accessible en écriture.
  **Plusieurs DualSense** : en interactif (TTY), chacune clignote en blanc
  `1, 2, 3…` fois (numéro affiché = nombre de clignotements), puis le script
  demande le numéro vu (`r` pour refaire clignoter) ; en non-interactif ou
  `--dry-run`, erreur/liste demandant `--hidraw /dev/hidrawN` (`--dry-run`
  n'écrit aucun clignotement). Une seule manette : sélection silencieuse.
- **Dry-run / tests** : `DUALSENSE_HIDRAW=/chemin/fichier` écrit le rapport dans
  un fichier au lieu du nœud réel ; `DUALSENSE_HIDRAW_USB=1` force le format USB.

## Vérifications faites (31/12/2026)

- `/usr/bin/python3 -m unittest discover -s src/dstest/tests` → 37 tests OK
  (parseur, choix multi-manette par clignotements, effets arc-en-ciel/sirène/
  flash + nombre de flashs + vibration + nombre et arrêt/stop + bips (parseur,
  WAV, lecteur factice, arrêt par stop), rapports 0x31/0x02 + CRC + moteurs,
  écriture factice, dry-run, E2E TinyASR sur `tests/fixtures/rouge.pcm` →
  rapport 78 octets, RGB `255 0 0`, CRC valide).
- Pipeline live réel avec micro Bluetooth DualSense (`ds-mic`) et la correction
  `dualsense-neo` (trame Opus 71 octets) : voix reconnue par TinyASR (`Stop`,
  `Arc-en-ciel`, `Rouge`, `Jaune`, `Cyan`…), lightbar pilotée en hidraw.
- Micro USB DualSense toujours muet sur ce poste (0 octet).
