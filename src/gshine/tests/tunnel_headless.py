#!/usr/bin/python3
"""Preuve headless TK-27 : accès extérieur via tunnel Cloudflare HTTPS/WSS.

Démarre Gshine en transport ws avec mot de passe et fake_game, expose-le via
`tunnel.sh` (vrai quick tunnel trycloudflare.com), puis pilote Chromium
Playwright sur l'URL publique : login, page, WS+WebCodecs vidéo/audio, manette
jusqu'au canvas, arrêt/relance. La résolution du sous-domaine éphémère passe
par DoH Cloudflare (le résolveur local peut ne pas le voir) et Chromium reçoit
une règle --host-resolver-rules ; le certificat HTTPS public reste vérifié.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import signal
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
    p = s.getsockname()[1]
    s.close()
    return p


def wait_port(port: int, timeout: float = 30.0) -> bool:
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.5):
                return True
        except OSError:
            time.sleep(0.1)
    return False


def resolve_doh(host: str) -> str | None:
    import urllib.request
    try:
        req = urllib.request.Request(
            f"https://cloudflare-dns.com/dns-query?name={host}&type=A",
            headers={"accept": "application/dns-json"},
        )
        with urllib.request.urlopen(req, timeout=5) as r:
            data = json.loads(r.read().decode())
        for ans in data.get("Answer", []):
            if ans.get("type") == 1 and ans.get("data"):
                return ans["data"]
    except Exception:
        pass
    return None


def find_cloudflared() -> str | None:
    explicit = os.environ.get("CLOUDFLARED_BIN")
    if explicit and Path(explicit).exists():
        return explicit
    local = Path.home() / ".cache/opencode/cloudflared-linux-amd64"
    if local.exists():
        return str(local)
    return shutil.which("cloudflared")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--json-out")
    args = ap.parse_args()

    cloud = find_cloudflared()
    if not cloud:
        print("tunnel: cloudflared introuvable (CLOUDFLARED_BIN ou PATH)", file=sys.stderr)
        return 1

    tmp = Path(tempfile.mkdtemp(prefix="gshine-tunnel-", dir=str(Path.home() / ".cache/opencode")))
    games_dir = tmp / "games"
    games_dir.mkdir(parents=True)
    (games_dir / "Test.lgp").write_bytes(b"x")
    cfg = tmp / "cfg" / "glauncher"
    cfg.mkdir(parents=True)
    (cfg / "config.toml").write_text(
        f'game_dirs = ["{games_dir}"]\nscan_disks = false\n', encoding="utf-8"
    )
    server_log = tmp / "server.log"
    tunnel_log = tmp / "tunnel.log"
    password = "tunnel-secret"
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
    server = subprocess.Popen(
        [
            str(py),
            str(ROOT / "server.py"),
            "--transport",
            "ws",
            "--bind",
            "127.0.0.1",
            "--password",
            password,
            "--size",
            "640x360",
            "--fps",
            "30",
            "--quality",
            "low",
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
    try:
        if not wait_port(port, 30):
            print("tunnel: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        tunnel_logf = open(tunnel_log, "w", encoding="utf-8")
        # Passe par le script livré tunnel.sh (outillage réellement testé).
        tunnel = subprocess.Popen(
            [str(ROOT / "tunnel.sh"), "--port", str(port), "--bin", cloud],
            cwd=str(ROOT),
            stdin=subprocess.DEVNULL,
            stdout=tunnel_logf,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        deadline = time.time() + 45
        url = None
        while time.time() < deadline:
            txt = tunnel_log.read_text(errors="replace") if tunnel_log.exists() else ""
            m = re.search(r"https://[a-z0-9-]+\.trycloudflare\.com", txt)
            if m:
                url = m.group(0)
                break
            if tunnel.poll() is not None:
                break
            time.sleep(0.2)
        if not url:
            print("tunnel: pas d'URL trycloudflare", file=sys.stderr)
            print(tunnel_log.read_text(errors="replace")[-1500:], file=sys.stderr)
            return 1
        host = url.split("://", 1)[1]
        ip = None
        deadline = time.time() + 30
        while time.time() < deadline:
            ip = resolve_doh(host)
            if ip:
                break
            if tunnel.poll() is not None:
                break
            time.sleep(0.5)
        if not ip:
            print("tunnel: DNS DoH du sous-domaine non résolu", file=sys.stderr)
            return 1
        time.sleep(1.0)
        print(f"tunnel: URL publique {url} (edge {ip})", flush=True)
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = url
        node_env["TUNNEL_PASSWORD"] = password
        node_env["TUNNEL_HOST_MAP"] = f"{host}={ip}"
        node_env["TUNNEL_SHOT_DIR"] = str(Path.home() / ".cache/opencode")
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "tunnel_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=150,
        )
        print(r.stdout)
        if r.returncode != 0:
            print("tunnel: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-4000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            print("--- tunnel.log ---", file=sys.stderr)
            print(tunnel_log.read_text(errors="replace")[-1500:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("TUNNEL_JSON ")), None)
        if line is None:
            print("tunnel: sortie client illisible", file=sys.stderr)
            print(r.stdout[-2000:], file=sys.stderr)
            return 1
        data = json.loads(line[len("TUNNEL_JSON ") :])
        if data.get("failures"):
            return 1
        if args.json_out:
            Path(args.json_out).write_text(
                json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
            )
        # Nettoyage vérifié du sous-processus tunnel (exec cloudflared).
        os.killpg(tunnel.pid, signal.SIGTERM)
        tunnel.wait(timeout=8)
        check_dead = time.time() + 3
        while time.time() < check_dead and tunnel.poll() is None:
            time.sleep(0.1)
        if tunnel.poll() is None:
            os.killpg(tunnel.pid, signal.SIGKILL)
            tunnel.wait(timeout=3)
        return 0
    finally:
        for p in (tunnel, server):
            if p is None:
                continue
            if p.poll() is None:
                try:
                    os.killpg(p.pid, signal.SIGTERM)
                except Exception:
                    try:
                        p.terminate()
                    except Exception:
                        pass
                try:
                    p.wait(timeout=6)
                except Exception:
                    try:
                        os.killpg(p.pid, signal.SIGKILL)
                    except Exception:
                        pass
        if tunnel_logf:
            tunnel_logf.close()
        logf.close()
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
