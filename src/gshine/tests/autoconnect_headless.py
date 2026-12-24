#!/usr/bin/python3
"""Preuve headless : arrivée sur la page avec un jeu déjà en cours -> stream auto.

Démarre un serveur Gshine avec `--cmd tests/fake_game.py` (jeu déjà lancé),
ouvre la page avec Playwright sans cliquer sur Démarrer et vérifie que la
vidéo passe en lecture (WS unique, frames), puis arrête proprement.

Usage : .venv/bin/python tests/autoconnect_headless.py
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


def check(cond: bool, label: str, errors: list[str]) -> None:
    print(("OK   " if cond else "FAIL ") + label)
    if not cond:
        errors.append(label)


def main() -> int:
    tmp = Path(tempfile.mkdtemp(prefix="gshine-autoconnect-", dir=str(Path.home() / ".cache/opencode")))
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
        [
            str(py),
            str(ROOT / "server.py"),
            "--cmd",
            f"/usr/bin/python3 {ROOT / 'tests' / 'fake_game.py'} --width 640 --height 360 --duration 60",
            "--size",
            "640x360",
            "--fps",
            "30",
            "--quality",
            "medium",
            "--no-audio",
            "--port",
            str(port),
        ],
        cwd=str(ROOT),
        env=env,
        stdout=logf,
        stderr=subprocess.STDOUT,
    )
    try:
        if not wait_port(port, 30):
            print("autoconnect: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        deadline = time.time() + 20
        running = False
        while time.time() < deadline:
            try:
                import urllib.request

                with urllib.request.urlopen(f"http://127.0.0.1:{port}/api/status") as r:
                    data = json.load(r)
                if data.get("running") and data.get("game"):
                    running = True
                    break
            except Exception:
                pass
            time.sleep(0.2)
        if not running:
            print("autoconnect: jeu de test non lancé", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-3000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["AUTOCONNECT_SCREENSHOT_DIR"] = str(Path.home() / ".cache/opencode")
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "autoconnect_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=90,
        )
        if r.returncode != 0:
            print("autoconnect: échec client", file=sys.stderr)
            print(r.stdout[-3000:], file=sys.stderr)
            print(r.stderr[-2000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-3000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("AUTOCONNECT_JSON ")), None)
        if line is None:
            print("autoconnect: sortie client illisible", file=sys.stderr)
            print(r.stdout[-3000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("AUTOCONNECT_JSON ") :])
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)
        auto = c["steps"]["auto"]
        check(c["steps"]["status"].get("running") is True, "jeu déjà en cours au démarrage", errors)
        check(auto["wsCount"] == 1, f"une seule WS auto : {auto['wsCount']}", errors)
        check(
            auto["video"]["state"] == "playing"
            and auto["video"]["overlayHidden"] is True
            and (auto["video"]["frames"] or 0) > 3,
            f"vidéo jouée sans clic : {auto['video']}",
            errors,
        )
        check(
            c["steps"]["later"]["frames"] > auto["video"]["frames"],
            f"images qui continuent : {auto['video']['frames']} -> {c['steps']['later']['frames']}",
            errors,
        )
        check(
            auto["launch"]["currentGame"] == "fake_game"
            or "fake_game" in str(auto["launch"]),
            f"jeu courant affiché : {auto['launch']}",
            errors,
        )
        shot = Path(c.get("shots", {}).get("auto", ""))
        check(shot.is_file() and shot.stat().st_size > 2000, f"capture : {shot}", errors)
        print(json.dumps({"ok": not errors, "errors": errors, "steps": c["steps"]}, ensure_ascii=False, indent=2))
        return 0 if not errors else 1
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
