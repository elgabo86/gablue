#!/usr/bin/python3
"""Preuve headless TK-35 : décodeur lent simulé en WS+WebCodecs.

Démarre un serveur Gshine (`tests/latency_game.py`, horloge ms dans l'image)
en transport WS+WebCodecs, injecte dans Playwright un `VideoDecoder` dont le
coût par image est proportionnel aux pixels (simulation d'un vieux Android),
et vérifie que la file du décodeur reste bornée, que la latence ne dérive pas,
que le client resynchronise sur image clé et que la qualité Auto s'adapte.

Usage :
  .venv/bin/python tests/ws_slow_decoder_headless.py \
      [--size 1920x1080] [--fps 60] [--quality auto] [--pixel-ns 24] \
      [--expect-overload] [--json-out fichier] [--screenshot fichier]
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
    ap.add_argument("--size", default="1920x1080")
    ap.add_argument("--fps", type=int, default=60)
    ap.add_argument("--quality", default="auto")
    ap.add_argument("--pixel-ns", type=float, default=24.0)
    ap.add_argument("--samples", type=int, default=55)
    ap.add_argument("--expect-overload", action="store_true")
    ap.add_argument("--expect-guard-only", action="store_true")
    ap.add_argument("--json-out")
    ap.add_argument("--screenshot")
    args = ap.parse_args()

    width, height = (int(x) for x in args.size.lower().split("x", 1))
    tmp = Path(tempfile.mkdtemp(prefix="gshine-slow-", dir=str(Path.home() / ".cache/opencode")))
    cfg = tmp / "cfg" / "glauncher"
    cfg.mkdir(parents=True)
    (cfg / "config.toml").write_text("game_dirs = []\nscan_disks = false\n", encoding="utf-8")
    server_log = tmp / "server.log"
    port = free_port()
    py = ROOT / ".venv" / "bin" / "python"
    if not py.exists():
        py = Path(sys.executable)
    cmd = f"/usr/bin/python3 {ROOT / 'tests' / 'latency_game.py'}"
    env = dict(os.environ)
    env["GSHINE_NO_TUNNEL"] = "1"
    env["XDG_CONFIG_HOME"] = str(tmp / "cfg")
    env["XDG_CACHE_HOME"] = str(tmp / "cache")
    env["GSHINE_BENCH_WIDTH"] = str(width)
    env["GSHINE_BENCH_HEIGHT"] = str(height)
    logf = open(server_log, "w", encoding="utf-8")
    proc = subprocess.Popen(
        [
            str(py),
            str(ROOT / "server.py"),
            "--cmd",
            cmd,
            "--size",
            args.size,
            "--fps",
            str(args.fps),
            "--quality",
            args.quality,
            "--transport",
            "ws",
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
            print("slow_decoder: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["SLOW_PIXEL_NS"] = str(args.pixel_ns)
        node_env["SLOW_SAMPLES"] = str(args.samples)
        node_env["SLOW_EXPECT_OVERLOAD"] = "1" if args.expect_overload else "0"
        node_env["SLOW_EXPECT_GUARD"] = "1" if args.expect_guard_only else "0"
        node_env["SLOW_LABEL"] = f"{args.size}@{args.fps} {args.quality}"
        if args.screenshot:
            node_env["SLOW_SCREENSHOT"] = str(args.screenshot)
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "ws_slow_decoder_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=150,
        )
        lines = [
            ln
            for ln in r.stdout.splitlines()
            if ln.startswith("OK   ") or ln.startswith("FAIL ") or ln.startswith("SLOW_JSON ")
        ]
        for ln in lines:
            if not ln.startswith("SLOW_JSON "):
                print(ln)
        line = next((ln for ln in lines if ln.startswith("SLOW_JSON ")), None)
        if line is None:
            print("slow_decoder: sortie client illisible", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-4000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("SLOW_JSON ") :])
        if args.json_out:
            out = Path(args.json_out)
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_text(json.dumps(c, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        if r.returncode != 0:
            print("slow_decoder: échec client", file=sys.stderr)
            if r.stderr:
                print(r.stderr[-3000:], file=sys.stderr)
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
