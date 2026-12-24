#!/usr/bin/python3
"""Preuve headless TK-52 : sous-menus repliables, notifications et manettes.

Démarre un serveur Gshine sans jeu (aucun gamescope), un client Playwright ;
vérifie les sous-menus Réglages/Manettes repliables persistés, le bouton
désactiver les notifications (coupe notifyToast, persistance), le retrait de
l'indicateur manette permanent/statut/Déconnexion et les toasts temporaires
de connexion/déconnexion de manette.

Usage : .venv/bin/python tests/menu_submenus_headless.py [--json-out fichier]
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def free_port() -> int:
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    return port


def wait_port(port: int, timeout: float = 30.0) -> bool:
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.5):
                return True
        except OSError:
            time.sleep(0.1)
    return False


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--json-out")
    args = ap.parse_args()

    tmp = Path(tempfile.mkdtemp(prefix="gshine-menu-", dir=str(Path.home() / ".cache/opencode")))
    cfg = tmp / "cfg" / "glauncher"
    cfg.mkdir(parents=True)
    (cfg / "config.toml").write_text("game_dirs = []\nscan_disks = false\n", encoding="utf-8")
    server_log = tmp / "server.log"
    port = free_port()
    py = ROOT / ".venv" / "bin" / "python"
    if not py.exists():
        py = Path(sys.executable)
    env = dict(os.environ)
    env["GSHINE_NO_TUNNEL"] = "1"
    env["XDG_CONFIG_HOME"] = str(tmp / "cfg")
    env["XDG_CACHE_HOME"] = str(tmp / "cache")
    logf = open(server_log, "w", encoding="utf-8")
    proc = subprocess.Popen(
        [str(py), str(ROOT / "server.py"), "--no-audio", "--port", str(port)],
        cwd=str(ROOT),
        env=env,
        stdout=logf,
        stderr=subprocess.STDOUT,
    )
    try:
        if not wait_port(port, 30):
            print("menu_submenus: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["MENU_SUBMENUS_SHOT_DIR"] = os.environ.get(
            "MENU_SUBMENUS_SHOT_DIR", str(Path.home() / ".cache/opencode")
        )
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "menu_submenus_headless.mjs")],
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
            (ln for ln in r.stdout.splitlines() if ln.startswith("MENU_SUBMENUS_JSON ")),
            None,
        )
        if line is None:
            print("menu_submenus: sortie client illisible", file=sys.stderr)
            print(r.stdout[-3000:], file=sys.stderr)
            print(r.stderr[-2000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("MENU_SUBMENUS_JSON ") :])
        if args.json_out:
            out = Path(args.json_out)
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_text(json.dumps(c, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        if r.returncode != 0:
            print("menu_submenus: échec client", file=sys.stderr)
            if r.stderr:
                print(r.stderr[-2000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-3000:], file=sys.stderr)
            return 1
        return 0
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=8)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=5)
        logf.close()
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
