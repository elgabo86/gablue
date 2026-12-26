#!/usr/bin/env python3
"""Lanceur historique de Gshine : délègue au serveur Rust (`gshine`).

Le serveur est désormais implémenté en Rust (src/, Cargo.toml) : transport
unique WebSocket binaire + WebCodecs, capture PipeWire/GStreamer, H.264 VAAPI,
Opus, uinput, XTest, tunnel Cloudflare automatique et icône de notification.
Ce fichier ne garde que le point d'entrée habituel pour les scripts et
habitudes (`python server.py ...`) : il localise ou construit le binaire puis
l'exécute avec les mêmes arguments et l'environnement courant.
"""
from __future__ import annotations

import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent


def _candidate_bins() -> list[Path]:
    env = os.environ.get("GSHINE_BIN")
    if env:
        return [Path(env)]
    out = []
    try:
        cfg = subprocess.run(
            ["cargo", "metadata", "--no-deps", "--format-version", "1"],
            cwd=str(ROOT), capture_output=True, text=True, timeout=20,
        )
        if cfg.returncode == 0:
            import json
            td = Path(json.loads(cfg.stdout).get("target_directory", ""))
            if str(td):
                out += [td / "release" / "gshine", td / "debug" / "gshine"]
    except Exception:
        pass
    out += [
        Path.home() / ".cache/opencode/cargo-target/release/gshine",
        Path.home() / ".cache/opencode/cargo-target/debug/gshine",
        ROOT / "target" / "release" / "gshine",
    ]
    return out


def find_or_build() -> Path:
    for p in _candidate_bins():
        if p.is_file() and os.access(p, os.X_OK):
            return p
    if not shutil.which("cargo"):
        sys.stderr.write("gshine: binaire introuvable et cargo absent\n")
        raise SystemExit(127)
    sys.stderr.write("gshine: construction du serveur Rust…\n")
    r = subprocess.run(["cargo", "build", "--release"], cwd=str(ROOT))
    if r.returncode != 0:
        raise SystemExit(r.returncode)
    for p in _candidate_bins():
        if p.is_file() and os.access(p, os.X_OK):
            return p
    sys.stderr.write("gshine: binaire toujours introuvable après construction\n")
    raise SystemExit(127)


def main() -> None:
    # Lancement depuis le dépôt : servir web/ du dépôt, pas la copie installée
    # dans /usr/share/gshine/web (sinon le client et le contrôleur adaptatif
    # de l'image écrasent ceux du git).
    if not os.environ.get("GSHINE_WEB_DIR"):
        web = ROOT / "web"
        if web.is_dir():
            os.environ["GSHINE_WEB_DIR"] = str(web)
    binary = find_or_build()
    os.execv(str(binary), [str(binary), *sys.argv[1:]])


if __name__ == "__main__":
    main()
