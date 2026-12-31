# tinyasr — surcharge Gablue (paquet image)

TinyASR 0.2.0 est installé dans l'image par `files/scripts/build-tinyasr` dans
`/usr/lib/tinyasr` (paquet Python + `platformdirs`, **sans `av`/PyAV**) et
exposé par `/usr/bin/tinyasr` (Python 3.15 système, sans runtime uv embarqué).
Modèles pré-téléchargés dans `/usr/share/tinyasr/cache/tinyasr/` (`fr-de` +
`silero_vad`), le lanceur force `XDG_CACHE_HOME=/usr/share/tinyasr/cache` pour
que `--offline` fonctionne pour tous les utilisateurs (lecture seule).

## Surcharge `_audio.py`

`_audio.py` remplace le fichier amont homonyme au build : `av` n'est pas
installé, le décodage des fichiers (`transcribe`, WAV/MP3/FLAC/MKV…) passe par
le `ffmpeg` système en flux (`f32le`, 16 kHz, mono). `stream` (PCM brut stdin)
n'utilise pas ce décodeur. Le contrat amont est réduit à
`chunks(path) -> Iterator[bytes]` (PCM float32 mono 16 kHz).

- Le fichier est recopié à chaque build (pas de `patch` textuel) ; les mises à
  jour de TinyASR n'ont rien à réappliquer tant que `chunks()` garde ce contrat.
- Le build teste le décodage sur un WAV généré par `ffmpeg` puis
  `tinyasr transcribe --offline` : une rupture d'API ou de modèle casse le build.
- Taille ajoutée à l'image : ~2,4 Mio de paquet + ~32,6 Mio de modèles
  (`fr-de` 30,8 Mio + VAD 1,9 Mio) — contre ~80–105 Mio pour `av.libs` seul.

## Modèle

Un seul pack est pré-installé : `fr-de` (seul pack contenant le français),
utilisé avec `--language fr`. Le modèle est un réseau partagé fr/de : pas de
découpage de langue fiable, `fr-de` reste à ~30,8 Mio. Ne pas ajouter d'autre
modèle sans raison (chacun ~30–38 Mio).
