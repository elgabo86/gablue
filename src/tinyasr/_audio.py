"""Décodage audio pour TinyASR sans PyAV (surcharge Gablue).

Remplace le fichier amont `tinyasr/_audio.py` (version 0.2.0 épinglée) :
`av`/FFmpeg embarqué (~80–105 Mio) n'est pas installé, on passe par le
`ffmpeg` système déjà présent dans l'image Gablue. Le contrat public reste
`chunks(path) -> Iterator[bytes]` : PCM float32 mono 16 kHz par morceaux.
"""

from collections.abc import Iterator
from pathlib import Path
import subprocess


def chunks(path: Path) -> Iterator[bytes]:
    """Yield 16 kHz mono float32 PCM as it is decoded via system ffmpeg."""
    if not path.is_file():
        raise ValueError(f'not a local audio file: {path}')
    cmd = [
        'ffmpeg', '-v', 'error', '-nostdin', '-i', str(path),
        '-vn', '-f', 'f32le', '-ac', '1', '-ar', '16000', 'pipe:1',
    ]
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        while True:
            data = proc.stdout.read(65536)
            if not data:
                break
            yield data
    finally:
        proc.stdout.close()
        err = proc.stderr.read().decode(errors='replace').strip()
        proc.stderr.close()
        rc = proc.wait()
    if rc != 0:
        raise ValueError(f'could not decode {path}: {err}')
