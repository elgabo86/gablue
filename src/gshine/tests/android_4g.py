#!/usr/bin/python3
"""Banc réel Android 4G (TK-29).

Démarre un serveur Gshine en WS+WebCodecs derrière un quick tunnel Cloudflare
(HTTPS/WSS, mot de passe), expose le CDP de Chrome Android via
`adb forward tcp:9222 localabstract:chrome_devtools_remote`, pilote la page
avec Playwright `connectOverCDP` (tests/android_4g.mjs) et collecte âge image,
cadence VideoDecoder, decodeQueueSize et erreurs. Nettoie serveur, tunnel,
forward adb et Chrome.

Prérequis : téléphone branché/déverrouillé, débogage USB, 4G active/Wi-Fi off,
Chrome Android (com.android.chrome) activé temporairement, socket CDP exposé.

Usage :
  .venv/bin/python tests/android_4g.py --size 960x540 --fps 30 --quality medium \
      [--samples 40] [--json-out fichier] [--screenshot fichier]
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tests"))
from bench_latency import free_port, start_tunnel, wait_port  # noqa: E402

CDP_PORT = 9222


def adb(*args: str, timeout: float = 15) -> subprocess.CompletedProcess:
    return subprocess.run(
        ["adb", *args], capture_output=True, text=True, timeout=timeout
    )


def cdp_version(port: int) -> dict | None:
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/json/version", timeout=2) as r:
            return json.loads(r.read().decode())
    except Exception:
        return None


def ensure_chrome_cdp(port: int) -> dict:
    dev = adb("get-state")
    if dev.returncode != 0 or dev.stdout.strip() != "device":
        raise RuntimeError("aucun téléphone adb en état device: " + (dev.stderr or dev.stdout).strip())
    adb("forward", "--remove", f"tcp:{port}")
    fwd = adb("forward", f"tcp:{port}", "localabstract:chrome_devtools_remote")
    if fwd.returncode != 0:
        raise RuntimeError("adb forward CDP impossible: " + (fwd.stderr or fwd.stdout).strip())
    ver = cdp_version(port)
    if ver is None:
        adb("shell", "input", "keyevent", "KEYCODE_WAKEUP")
        adb(
            "shell",
            "am",
            "start",
            "-a",
            "android.intent.action.VIEW",
            "-d",
            "about:blank",
            "-n",
            "com.android.chrome/com.google.android.apps.chrome.Main",
        )
        deadline = time.time() + 25
        while time.time() < deadline:
            time.sleep(0.5)
            ver = cdp_version(port)
            if ver is not None:
                break
    if ver is None:
        raise RuntimeError(
            "CDP Chrome Android indisponible : vérifier que com.android.chrome est "
            "activé (adb shell pm enable --user 0 com.android.chrome), l'écran "
            "déverrouillé et Chrome lancé"
        )
    return ver


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--size", default="960x540")
    ap.add_argument("--fps", type=int, default=30)
    ap.add_argument("--quality", default="medium")
    ap.add_argument("--samples", type=int, default=40)
    ap.add_argument("--password", default=os.environ.get("ANDROID_TEST_PASSWORD", "android-secret"))
    ap.add_argument("--json-out")
    ap.add_argument("--screenshot")
    ap.add_argument("--cdp-port", type=int, default=CDP_PORT)
    ap.add_argument("--leave-chrome", action="store_true", help="ne pas arrêter Chrome à la fin")
    args = ap.parse_args()

    tmp = Path(tempfile.mkdtemp(prefix="gshine-android-", dir=str(Path.home() / ".cache/opencode")))
    cfg = tmp / "cfg" / "glauncher"
    cfg.mkdir(parents=True)
    (cfg / "config.toml").write_text("game_dirs = []\nscan_disks = false\n", encoding="utf-8")
    server_log = tmp / "server.log"
    tunnel_log = tmp / "tunnel.log"
    port = free_port()
    py = ROOT / ".venv" / "bin" / "python"
    if not py.exists():
        py = Path(sys.executable)
    env = dict(os.environ)
    env["GSHINE_NO_TUNNEL"] = "1"
    env["XDG_CONFIG_HOME"] = str(tmp / "cfg")
    env["XDG_CACHE_HOME"] = str(tmp / "cache")
    logf = open(server_log, "w", encoding="utf-8")
    cmd = f"/usr/bin/python3 {ROOT / 'tests' / 'latency_game.py'}"
    server = subprocess.Popen(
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
            "--bind",
            "127.0.0.1",
            "--password",
            args.password,
            "--port",
            str(port),
        ],
        cwd=str(ROOT),
        env=env,
        stdout=logf,
        stderr=subprocess.STDOUT,
    )
    tunnel = None
    tunnel_logf = None
    tunnel_url = None
    cdp = None
    rc = 1
    try:
        if not wait_port(port, 30):
            print("android: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        cdp = ensure_chrome_cdp(args.cdp_port)
        tunnel, tunnel_logf, tunnel_url, _host_map = start_tunnel(port, tunnel_log)
        print(
            f"android: Chrome {cdp.get('Browser')} · tunnel {tunnel_url} · {args.size}@{args.fps} {args.quality}",
            flush=True,
        )
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env["ANDROID_CDP_URL"] = f"http://127.0.0.1:{args.cdp_port}"
        node_env["TEST_BASE"] = tunnel_url
        node_env["TUNNEL_PASSWORD"] = args.password
        node_env["ANDROID_VIDEO_SAMPLES"] = str(args.samples)
        if args.screenshot:
            node_env["ANDROID_SCREENSHOT"] = args.screenshot
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "android_4g.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=180,
        )
        if r.returncode != 0:
            print(r.stdout[-2500:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            if tunnel_log.exists():
                print("--- tunnel.log ---", file=sys.stderr)
                print(tunnel_log.read_text(errors="replace")[-1200:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("ANDROID_JSON ")), None)
        if line is None:
            print(r.stdout[-2000:], file=sys.stderr)
            print(r.stderr[-2000:], file=sys.stderr)
            return 1
        client = json.loads(line[len("ANDROID_JSON ") :])
        result = {
            "config": {
                "size": args.size,
                "fps": args.fps,
                "quality": args.quality,
                "tunnel": True,
                "tunnel_url": tunnel_url,
                "password": bool(args.password),
                "cdp_browser": cdp.get("Browser"),
                "cdp_ua": cdp.get("User-Agent"),
                "samples_requested": args.samples,
            },
            **client,
        }
        text = json.dumps(result, ensure_ascii=False, indent=2)
        print(text)
        if args.json_out:
            out = Path(args.json_out)
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_text(text + "\n", encoding="utf-8")
        rc = 0
        return 0
    finally:
        if tunnel is not None:
            try:
                os.killpg(tunnel.pid, signal.SIGTERM)
            except Exception:
                try:
                    tunnel.terminate()
                except Exception:
                    pass
            try:
                tunnel.wait(timeout=8)
            except Exception:
                try:
                    os.killpg(tunnel.pid, signal.SIGKILL)
                except Exception:
                    pass
        if tunnel_logf:
            tunnel_logf.close()
        try:
            server.terminate()
            server.wait(timeout=8)
        except Exception:
            try:
                os.killpg(server.pid, signal.SIGKILL)
            except Exception:
                server.kill()
        if cdp is not None:
            adb("forward", "--remove", f"tcp:{args.cdp_port}")
            if not args.leave_chrome:
                adb("shell", "am", "force-stop", "com.android.chrome")
        logf.close()
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
