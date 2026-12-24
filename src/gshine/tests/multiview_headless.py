#!/usr/bin/python3
"""Preuve headless : spectateur oisif -> lancement depuis un autre PC.

Démarre un serveur SANS jeu (liste une entrée de test), ouvre deux pages :
la spectatrice reste sur la page sans jeu, la lanceuse sélectionne le jeu et
clique Lancer (commande remplacée par fake_game). Vérifie que :
- la spectatrice se connecte seule (polling /api/status) et la vidéo avance ;
- l'autoplay avec son refusé bascule en lecture muette puis le clic réactive
  le son ;
- un seul gamescope/jeu est lancé (pas de relance par le second spectateur).

Usage : .venv/bin/python tests/multiview_headless.py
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
    tmp = Path(tempfile.mkdtemp(prefix="gshine-multiview-", dir=str(Path.home() / ".cache/opencode")))
    games_dir = tmp / "games"
    games_dir.mkdir(parents=True)
    (games_dir / "Test.lgp").write_bytes(b"x")
    cfg = tmp / "cfg" / "glauncher"
    cfg.mkdir(parents=True)
    (cfg / "config.toml").write_text(
        f'game_dirs = ["{games_dir}"]\nscan_disks = false\n', encoding="utf-8"
    )
    server_log = tmp / "server.log"
    port = free_port()
    py = ROOT / ".venv" / "bin" / "python"
    if not py.exists():
        py = Path(sys.executable)
    env = dict(os.environ)
    env["GSHINE_NO_TUNNEL"] = "1"
    env["XDG_CONFIG_HOME"] = str(tmp / "cfg")
    env["XDG_CACHE_HOME"] = str(tmp / "cache")
    env["GSHINE_TEST_LAUNCH_CMD"] = (
        f"/usr/bin/python3 {ROOT / 'tests' / 'fake_game.py'} --width 640 --height 360 --duration 30"
    )
    logf = open(server_log, "w", encoding="utf-8")
    proc = subprocess.Popen(
        [
            str(py),
            str(ROOT / "server.py"),
            "--size",
            "640x360",
            "--fps",
            "30",
            "--quality",
            "medium",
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
            print("multiview: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "multiview_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=120,
        )
        if r.returncode != 0:
            print("multiview: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-2000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-4000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("MULTIVIEW_JSON ")), None)
        if line is None:
            print("multiview: sortie client illisible", file=sys.stderr)
            print(r.stdout[-3000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("MULTIVIEW_JSON ") :])
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)
        idle = c["steps"]["viewerIdle"]
        check(idle["state"]["ws"] == -1, f"spectatrice idle non connectée : {idle['state']}", errors)
        check(idle["wsCount"] == 0, f"aucune WS avant lancement : {idle['wsCount']}", errors)
        auto = c["steps"]["viewerAuto"]
        check(auto["wsCount"] == 1, f"une WS auto après lancement : {auto['wsCount']}", errors)
        check(
            auto["video"]["state"] == "playing" and (auto["video"]["frames"] or 0) > 3,
            f"vidéo jouée chez la spectatrice : {auto['video']}",
            errors,
        )
        check(
            auto["video"]["userGestureSeen"] is False and auto["audio"]["enabled"] is True,
            f"avant geste : son actif en attente d'interaction : {auto['audio']}",
            errors,
        )
        check(
            auto["audio"].get("audioBlockedByAutoplay") is True
            and auto["audio"].get("audioBlockedHintVisible") is True
            and "activer le son" in (auto["audio"].get("audioBlockedHintText") or ""),
            f"avant geste : invite visible pour débloquer le son : {auto['audio']}",
            errors,
        )
        later = c["steps"]["viewerLater"]
        check(
            later["video"]["frames"] > auto["video"]["frames"],
            f"images qui avancent : {auto['video']['frames']} -> {later['video']['frames']}",
            errors,
        )
        after = c["steps"]["afterGesture"]
        check(
            after["muted"] is False
            and after["userGestureSeen"] is True
            and after["audio"]["wsAudioCtxState"] == "running"
            and after["audio"]["enabled"] is True
            and after["audio"]["audioBlockedByAutoplay"] is False
            and after["audio"]["audioBlockedHintVisible"] is False,
            f"son débloqué au premier clic sur 🔊 sans le couper : {after['audio']}",
            errors,
        )
        log = server_log.read_text(errors="replace")
        launches = log.count("lancement gamescope headless :")
        check(launches == 1, f"un seul lancement de jeu ({launches})", errors)
        print(
            json.dumps(
                {
                    "ok": not errors,
                    "errors": errors,
                    "steps": c["steps"],
                    "launches": launches,
                },
                ensure_ascii=False,
                indent=2,
            )
        )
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
