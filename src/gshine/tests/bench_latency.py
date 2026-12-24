#!/usr/bin/python3
"""Banc de latence headless Gshine (TK-10, étendu TK-28).

Démarre un serveur Gshine sur un port libre avec tests/latency_game.py dans
gamescope headless, pilote tests/bench_latency.mjs (Playwright Chromium) et
mesure :

- vidéo : âge de la frame affichée = Date.now() - timestamp encodé dans l'image
  (médiane / moyenne / p95 / p99 en ms) en WS+WebCodecs ;
- manette : changement d'état côté client → appui BTN_SOUTH lu sur la manette
  virtuelle uinput (state→pad inclut le polling Gamepad, send→pad part du
  ws.send effectif) ;
- client tardif (--late-joiner), relance de jeu (--relaunch), stats de
  transport et erreurs.

Usage :
  .venv/bin/python tests/bench_latency.py [--transport ws] [--tunnel]
      [--json-out fichier] [--late-joiner] [--relaunch] [--screenshot fichier]
Variables : PLAYWRIGHT_MODULE_DIR (défaut ~/.cache/opencode/pw),
PLAYWRIGHT_BROWSERS_PATH (défaut ~/.cache/opencode/ms-playwright),
CLOUDFLARED_BIN (binaire cloudflared pour --tunnel).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import signal
import socket
import statistics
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


def stats(values: list[float]) -> dict:
    if not values:
        return {"count": 0}
    values = sorted(values)
    p95 = values[min(len(values) - 1, int(round(0.95 * (len(values) - 1))))]
    p99 = values[min(len(values) - 1, int(round(0.99 * (len(values) - 1))))]
    return {
        "count": len(values),
        "median": round(statistics.median(values), 2),
        "mean": round(statistics.mean(values), 2),
        "min": round(values[0], 2),
        "p95": round(p95, 2),
        "p99": round(p99, 2),
        "max": round(values[-1], 2),
    }


def wait_port(port: int, timeout: float = 30.0) -> bool:
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.5):
                return True
        except OSError:
            time.sleep(0.1)
    return False


def find_cloudflared() -> str | None:
    explicit = os.environ.get("CLOUDFLARED_BIN")
    if explicit and Path(explicit).exists():
        return explicit
    local = Path.home() / ".cache/opencode/cloudflared-linux-amd64"
    if local.exists():
        return str(local)
    return shutil.which("cloudflared")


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


def start_tunnel(port: int, logpath: Path):
    cloud = find_cloudflared()
    if not cloud:
        raise RuntimeError("cloudflared introuvable (CLOUDFLARED_BIN ou PATH)")
    last_error = ""
    for attempt in range(1, 3):
        logf = open(logpath, "w", encoding="utf-8")
        proc = subprocess.Popen(
            [str(ROOT / "tunnel.sh"), "--port", str(port), "--bin", cloud],
            cwd=str(ROOT),
            stdin=subprocess.DEVNULL,
            stdout=logf,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        deadline = time.time() + 45
        url = None
        while time.time() < deadline:
            txt = logpath.read_text(errors="replace") if logpath.exists() else ""
            m = re.search(r"https://[a-z0-9-]+\.trycloudflare\.com", txt)
            if m:
                url = m.group(0)
                break
            if proc.poll() is not None:
                break
            time.sleep(0.2)
        if not url:
            last_error = "pas d'URL trycloudflare\n" + logpath.read_text(errors="replace")[-1500:]
        else:
            host = url.split("://", 1)[1]
            ip = None
            # Le sous-domaine éphémère n'est publié dans le DNS public que
            # quelques secondes après l'enregistrement du tunnel (observé
            # jusqu'à ~6 s, parfois davantage) : attendre jusqu'à 60 s.
            deadline = time.time() + 60
            while time.time() < deadline:
                ip = resolve_doh(host)
                if ip:
                    break
                if proc.poll() is not None:
                    break
                time.sleep(0.5)
            if ip:
                time.sleep(1.0)
                return proc, logf, url, f"{host}={ip}"
            last_error = "DNS DoH trycloudflare non résolu\n" + logpath.read_text(errors="replace")[-1500:]
        try:
            os.killpg(proc.pid, signal.SIGTERM)
        except Exception:
            try:
                proc.terminate()
            except Exception:
                pass
        try:
            proc.wait(timeout=5)
        except Exception:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except Exception:
                pass
        logf.close()
        if attempt < 2:
            print("tunnel: échec DNS/URL, nouvelle tentative…", file=sys.stderr, flush=True)
    raise RuntimeError(last_error)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--video-samples", type=int, default=40)
    ap.add_argument("--pad-trials", type=int, default=25)
    ap.add_argument("--fps", type=int, default=30)
    ap.add_argument("--size", default="960x540")
    ap.add_argument("--quality", default="medium")
    ap.add_argument("--no-audio", action="store_true")
    ap.add_argument("--transport", choices=("ws",), default="ws", help="transport unique (ws, argument conservé)")
    ap.add_argument("--tunnel", action="store_true", help=" passer par un quick tunnel Cloudflare")
    ap.add_argument("--late-joiner", action="store_true", help="mesurer aussi un client qui rejoint en cours")
    ap.add_argument("--relaunch", action="store_true", help="relancer le jeu (FPS modifié) et remesurer")
    ap.add_argument("--screenshot", default="", help="capture PNG de la page à la fin")
    ap.add_argument("--json-out")
    args = ap.parse_args()

    tmp = Path(tempfile.mkdtemp(prefix="gshine-bench-", dir=str(Path.home() / ".cache/opencode")))
    cfg = tmp / "cfg" / "glauncher"
    cfg.mkdir(parents=True)
    (cfg / "config.toml").write_text('game_dirs = []\nscan_disks = false\n', encoding="utf-8")
    pad_log = tmp / "pad.log"
    server_log = tmp / "server.log"
    tunnel_log = tmp / "tunnel.log"
    port = free_port()
    py = ROOT / ".venv" / "bin" / "python"
    if not py.exists():
        py = Path(sys.executable)
    target = Path("/usr/bin/python3")
    cmd = f"{target} {ROOT / 'tests' / 'latency_game.py'}"
    env = dict(os.environ)
    env["GSHINE_NO_TUNNEL"] = "1"
    env["XDG_CONFIG_HOME"] = str(tmp / "cfg")
    env["XDG_CACHE_HOME"] = str(tmp / "cache")
    env["GSHINE_BENCH_PAD_LOG"] = str(pad_log)
    logf = open(server_log, "w", encoding="utf-8")
    server_cmd = [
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
        args.transport,
        "--port",
        str(port),
    ]
    if args.no_audio:
        server_cmd.append("--no-audio")
    proc = subprocess.Popen(
        server_cmd,
        cwd=str(ROOT),
        env=env,
        stdout=logf,
        stderr=subprocess.STDOUT,
    )
    tunnel = None
    tunnel_logf = None
    tunnel_url = None
    try:
        if not wait_port(port, 30):
            print("bench: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["BENCH_TRANSPORT"] = args.transport
        node_env["BENCH_VIDEO_SAMPLES"] = str(args.video_samples)
        node_env["BENCH_PAD_TRIALS"] = str(args.pad_trials)
        if args.late_joiner:
            node_env["BENCH_LATE_JOINER"] = "1"
        if args.relaunch:
            node_env["BENCH_RELAUNCH"] = "1"
            node_env["BENCH_FPS"] = str(args.fps)
        if args.screenshot:
            node_env["BENCH_SCREENSHOT"] = args.screenshot
        base_url = f"http://127.0.0.1:{port}"
        if args.tunnel:
            tunnel, tunnel_logf, tunnel_url, host_map = start_tunnel(port, tunnel_log)
            node_env["BENCH_HOST_MAP"] = host_map
            base_url = tunnel_url
        node_env["TEST_BASE"] = base_url
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "bench_latency.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=120,
        )
        if r.returncode != 0:
            print("bench: échec client", file=sys.stderr)
            print(r.stdout[-2000:], file=sys.stderr)
            print(r.stderr[-2000:], file=sys.stderr)
            if tunnel_log.exists():
                print("--- tunnel.log ---", file=sys.stderr)
                print(tunnel_log.read_text(errors="replace")[-1000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("BENCH_JSON ")), None)
        if line is None:
            print("bench: sortie client illisible", file=sys.stderr)
            print(r.stdout[-2000:], file=sys.stderr)
            return 1
        client = json.loads(line[len("BENCH_JSON ") :])
        # Attend que les appuis soient tous visibles sur uinput.
        events: list[float] = []
        deadline = time.time() + 3
        while time.time() < deadline:
            if pad_log.exists():
                events = [
                    float(x)
                    for x in pad_log.read_text(encoding="utf-8").splitlines()
                    if x.strip()
                ]
            if len(events) >= len(client["pad"]["trials"]):
                break
            time.sleep(0.05)
        trials = client["pad"]["trials"]
        state_to_pad = [
            events[i] - trials[i]["t0"]
            for i in range(min(len(events), len(trials)))
            if trials[i]["sendAt"] is not None
        ]
        send_to_pad = [
            events[i] - trials[i]["sendAt"]
            for i in range(min(len(events), len(trials)))
            if trials[i]["sendAt"] is not None
        ]
        tinfo = client.get("transportInfo") or {}
        transport = tinfo.get("transport") or {}
        late = client.get("late")
        result = {
            "config": {
                "transport": args.transport,
                "tunnel": bool(args.tunnel),
                "tunnel_url": tunnel_url,
                "fps": args.fps,
                "size": args.size,
                "quality": args.quality,
                "audio": not args.no_audio,
            },
            "video": {
                "encoded": [client["video"]["width"], client["video"]["height"]],
                **stats(client["video"]["samples"]),
                "samples_ms": client["video"]["samples"],
            },
            "pad": {
                "trials": len(trials),
                "press_events": len(events),
                "state_to_pad": stats(state_to_pad),
                "send_to_pad": stats(send_to_pad),
                "state_to_pad_ms": [round(x, 2) for x in state_to_pad],
                "send_to_pad_ms": [round(x, 2) for x in send_to_pad],
            },
            "transport_snapshot": {
                "mode": transport.get("mode"),
                "videoCodec": transport.get("videoCodec"),
                "frames": transport.get("frames"),
                "audioFrames": transport.get("audioFrames"),
                "videoBytes": transport.get("videoBytes"),
                "audioBytes": transport.get("audioBytes"),
                "queueMax": transport.get("queueMax"),
                "jitterMs": transport.get("jitterMs"),
                "rttMs": transport.get("rttMs"),
                "latencyMs": transport.get("latencyMs"),
                "latencyMedianMs": transport.get("latencyMedianMs"),
                "presentWaitMedianMs": transport.get("presentWaitMedianMs"),
                "errors": transport.get("errors"),
                "fallback": transport.get("fallback"),
            },
            "stats": client.get("stats"),
            "late_joiner": None,
            "relaunch": None,
            "page_errors": client.get("pageErrors", []),
        }
        relaunch = client.get("relaunch")
        if relaunch:
            rinfo = relaunch.get("info") or {}
            rtransport = rinfo.get("transport") or {}
            result["relaunch"] = {
                "video": {
                    "encoded": [relaunch["video"]["width"], relaunch["video"]["height"]],
                    **stats(relaunch["video"]["samples"]),
                },
                "before": relaunch["before"],
                "after": relaunch["after"],
                "pending_ui": {
                    "pending": relaunch["pending"].get("pending"),
                    "buttonHidden": relaunch["pending"].get("buttonHidden"),
                    "buttonDisabled": relaunch["pending"].get("buttonDisabled"),
                    "text": relaunch["pending"].get("text"),
                },
                "transport_mode": rtransport.get("mode"),
                "frames": rtransport.get("frames"),
                "errors": rtransport.get("errors"),
                "ui_state": (rinfo.get("ui") or {}).get("state"),
            }
        if late:
            late_transport = (late.get("info") or {}).get("transport") or {}
            late_state = (late.get("info") or {}).get("state") or {}
            result["late_joiner"] = {
                "video": {
                    "encoded": [late["video"]["width"], late["video"]["height"]],
                    **stats(late["video"]["samples"]),
                },
                "state": late_state,
                "transport_mode": late_transport.get("mode"),
                "frames": late_transport.get("frames"),
                "errors": late_transport.get("errors"),
                "page_errors": late.get("pageErrors", []),
            }
        text = json.dumps(result, ensure_ascii=False, indent=2)
        print(text)
        if args.json_out:
            Path(args.json_out).write_text(text + "\n", encoding="utf-8")
        return 0
    finally:
        for p in (tunnel, proc):
            if p is None:
                continue
            try:
                os.killpg(p.pid, signal.SIGTERM)
            except Exception:
                try:
                    p.terminate()
                except Exception:
                    pass
            try:
                p.wait(timeout=8)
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
