#!/usr/bin/python3
"""Preuve headless TK-26 : transport WS binaire + WebCodecs avec fake_game.

Démarre un serveur Gshine en transport WS, pilote
tests/ws_transport_headless.mjs (Playwright Chromium) et vérifie vidéo+audio
WebCodecs, badge, image clé, second spectateur WS simultané, arrêt et relance.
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

    tmp = Path(tempfile.mkdtemp(prefix="gshine-ws-transport-", dir=str(Path.home() / ".cache/opencode")))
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
        f"/usr/bin/python3 {ROOT / 'tests' / 'fake_game.py'} --width 640 --height 360 --duration 60"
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
            "low",
            "--port",
            str(port),
            "--transport",
            "ws",
        ],
        cwd=str(ROOT),
        env=env,
        stdout=logf,
        stderr=subprocess.STDOUT,
    )
    try:
        if not wait_port(port, 30):
            print("ws_transport: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["WS_TRANSPORT_SHOT_DIR"] = str(Path.home() / ".cache/opencode")
        node_env["WS_TEST_WS_PATH"] = "/"
        node_env["WS_TEST_SECOND_PATH"] = "/?transport=ws"
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "ws_transport_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=150,
        )
        print(r.stdout)
        if r.returncode != 0:
            print("ws_transport: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-4000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("WS_JSON ")), None)
        if line is None:
            print("ws_transport: sortie client illisible", file=sys.stderr)
            print(r.stdout[-2000:], file=sys.stderr)
            return 1
        data = json.loads(line[len("WS_JSON ") :])
        if data.get("failures"):
            return 1
        if args.json_out:
            Path(args.json_out).write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        return 0
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=8)
        except subprocess.TimeoutExpired:
            proc.kill()
        logf.close()
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
