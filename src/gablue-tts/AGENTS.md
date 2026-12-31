# gablue-tts — synthèse vocale locale Gablue

Commande `/usr/bin/gablue-tts` : synthèse texte → WAV/lecture, réutilisable
par les projets Gablue (Alma, notifications, scripts). Distinct de TinyASR
(reconnaissance vocale à la demande).

## Contrat

- `gablue-tts [options] "texte"` : sans `--output`, WAV temporaire lu par
  `pw-play` ; `-o/--output FICHIER` écrit sans lire (`-` = WAV sur stdout) ;
  `-p/--play` lit aussi ; `-v/--voice NOM|CHEMIN` change de voix ;
  `-l/--list-voices` liste les voix ; texte = plusieurs arguments joints par
  espace.
- Voix par défaut : `/usr/share/gablue-tts/voices/fr_FR-siwis-medium.onnx`
  (+ `.onnx.json`), Piper `fr_FR-siwis-medium` quantifiée int8 par
  k2-fsa/sherpa-onnx (CC-BY 4.0, dataset SIWIS) ; `NOTICE` et `MODEL_CARD`
  installés à côté.
- Runtime : `/usr/lib/gablue-tts/piper_exe` + `libpiper.so` (piper1-gpl
  v1.9.3, GPL-3.0-or-later, strippés ~2,8 Mio) ; lie l'`onnxruntime` système
  (`libonnxruntime.so.1`, paquet `onnxruntime`) et réutilise
  `/usr/share/espeak-ng-data` (paquet `espeak-ng`) — aucune lib embarquée.
- **Tout est dans l'image** (comme TinyASR) : la voix est téléchargée et
  vérifiée à la construction de l'image, aucun téléchargement au premier
  lancement.
- Mesures (31/12/2026, siwis-medium int8) : ~1,4 s pour 4 s de parole (dont
  ~0,9 s de chargement du modèle — pas de service résident), ~190 Mio RSS ;
  ~21,4 Mio ajoutés à l'image (2,8 runtime + 18,6 voix).
- Voix alternative : low k2-fsa 20 Mio (~0,5 s) en déposant le fichier ONNX
  dans `/usr/share/gablue-tts/voices/` ; toute voix Piper ONNX + `.onnx.json`
  compatible libpiper convient.

## Build et installation

- `files/scripts/build-gablue-tts` (étape jetée `gablue-tts-build`) :
  installe les outils de build, télécharge et vérifie (sha256) l'archive
  piper1-gpl v1.9.3, les en-têtes onnxruntime 1.26.0 (bibliothèque = paquet
  système) et l'archive de la voix `vits-piper-fr_FR-siwis-medium-int8` ;
  compile avec RPATH `$ORIGIN` et dépose `/out/piper_exe`,
  `/out/libpiper.so`, `/out/voices/`.
- `files/scripts/gablue-tts-install` (image finale) : pose la commande
  `src/gablue-tts/gablue-tts` en `/usr/bin/gablue-tts`, `COPYING` et
  `VOICE-NOTICE`, vérifie `libonnxruntime.so.1` et `espeak-ng-data`, lance un
  test de fumée WAV (échec build si la voix ou le moteur est cassé), nettoie
  `/src/gablue-tts`.
- Dépendances runtime explicites dans `files/scripts/rpm` : `onnxruntime`,
  `espeak-ng` (et `pipewire-utils` fournit `pw-play`).
