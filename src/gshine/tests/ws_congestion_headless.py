#!/usr/bin/python3
"""Preuve headless : congestion réseau soudaine en qualité Auto (WS+WebCodecs).

Démarre Gshine avec `tests/fake_game.py` (960x540@60, qualité auto, audio) et
pilote `tests/ws_congestion_headless.mjs` (Playwright). Un proxy TCP limite la
voie serveur → navigateur à 200 Ko/s pendant 4 s : l'audio ne doit pas couper
plusieurs secondes (fenêtre vidéo en vol acquittée + priorité audio) et l'Auto
doit baisser rapidement (raison serveur/rtt/gel) puis remonter prudemment.

Usage : .venv/bin/python tests/ws_congestion_headless.py [--json-out fichier]
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = Path(__file__).resolve().parent
for _p in (ROOT, TESTS):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

from rust_common import GshineServer


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--json-out")
    ap.add_argument("--rate-bps", type=int, default=200000)
    args = ap.parse_args()

    cmd = (
        f"/usr/bin/python3 {ROOT / 'tests' / 'fake_game.py'} "
        "--width 960 --height 540 --duration 60"
    )
    srv = GshineServer(
        args=["--cmd", cmd, "--size", "960x540", "--fps", "60", "--quality", "auto"],
        no_audio=False,
    )
    try:
        srv.start()
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TARGET_PORT"] = str(srv.port)
        node_env["CONGESTION_RATE_BPS"] = str(args.rate_bps)
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "ws_congestion_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=120,
        )
        for ln in r.stdout.splitlines():
            if ln.startswith("OK   ") or ln.startswith("FAIL "):
                print(ln)
        line = next(
            (ln for ln in r.stdout.splitlines() if ln.startswith("CONGESTION_JSON ")),
            None,
        )
        if line is None:
            print("congestion: sortie client illisible", file=sys.stderr)
            print(r.stdout[-3000:], file=sys.stderr)
            print(r.stderr[-2000:], file=sys.stderr)
            print(srv.log_text()[-2000:], file=sys.stderr)
            return 1
        try:
            data = json.loads(line[len("CONGESTION_JSON ") :])
        except json.JSONDecodeError as exc:
            print("congestion: JSON illisible: %s" % exc, file=sys.stderr)
            print(line[:500], file=sys.stderr)
            print(line[-500:], file=sys.stderr)
            print(srv.log_text()[-3000:], file=sys.stderr)
            return 1
        log = srv.log_text()
        baisse = [
            ln
            for ln in log.splitlines()
            if "QUALITE:" in ln
            and (
                "serveur" in ln
                or "rtt" in ln
                or "gel" in ln
                or "pic" in ln
                or "pression" in ln
            )
        ]
        print(
            "OK   "
            if baisse
            else "FAIL "
            + "serveur : baisse auto journalisée avec raison ("
            + str(len(baisse))
            + " lignes)"
        )
        if not baisse:
            data.setdefault("failures", []).append("aucune baisse QUALITE journalisée")
        if args.json_out:
            out = Path(args.json_out)
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        if r.returncode != 0 or data.get("failures"):
            print("congestion: échec", file=sys.stderr)
            print(r.stderr[-2000:], file=sys.stderr)
            print(log[-2500:], file=sys.stderr)
            return 1
        return 0
    finally:
        srv.cleanup()


if __name__ == "__main__":
    sys.exit(main())
