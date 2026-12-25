#!/usr/bin/python3
"""Preuve headless : maintien de l'écran allumé pendant une partie.

Démarre un serveur Gshine sans jeu et lance tests/wakelock_headless.mjs avec un
navigateur mobile simulé (API Screen Wake Lock mockée) : verrou demandé en
jeu/attente, libéré à l'arrêt et onglet caché, redemandé au retour visible,
API absente ignorée sans erreur.

Usage : .venv/bin/python tests/wakelock_headless.py
"""
from __future__ import annotations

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
    tmp = Path(tempfile.mkdtemp(prefix="gshine-wakelock-", dir=str(Path.home() / ".cache/opencode")))
    cfg = tmp / "cfg" / "glauncher"
    cfg.mkdir(parents=True)
    (cfg / "config.toml").write_text("game_dirs = []\nscan_disks = false\n", encoding="utf-8")
    server_log = tmp / "server.log"
    port = free_port()
    env = dict(os.environ)
    env["GSHINE_NO_TUNNEL"] = "1"
    env["GSHINE_WEB_DIR"] = str(ROOT / "web")
    env["XDG_CONFIG_HOME"] = str(tmp / "cfg")
    env["XDG_CACHE_HOME"] = str(tmp / "cache")
    logf = open(server_log, "w", encoding="utf-8")
    proc = subprocess.Popen(
        [str(Path(sys.executable)), str(ROOT / "server.py"), "--no-audio", "--port", str(port)],
        cwd=str(ROOT),
        env=env,
        stdout=logf,
        stderr=subprocess.STDOUT,
    )
    try:
        if not wait_port(port, 30):
            print("wakelock: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault("PLAYWRIGHT_BROWSERS_PATH", str(Path.home() / ".cache/opencode/ms-playwright"))
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "wakelock_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=120,
        )
        for ln in r.stdout.splitlines():
            if ln.startswith("OK   ") or ln.startswith("FAIL "):
                print(ln)
        if r.returncode != 0:
            print("wakelock: échec client", file=sys.stderr)
            print(r.stdout[-2000:], file=sys.stderr)
            print(r.stderr[-2000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        line = next((ln for ln in r.stdout.splitlines() if ln.startswith("WAKELOCK_JSON ")), None)
        if line is None:
            print("wakelock: sortie client illisible", file=sys.stderr)
            return 1
        data = json.loads(line[len("WAKELOCK_JSON ") :])
        return 0 if not data.get("failures") else 1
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
    raise SystemExit(main())
