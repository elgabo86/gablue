#!/usr/bin/python3
"""Preuve réelle de la redirection audio PipeWire d'un flux de jeu (sink nul).

Lance le serveur Rust avec une cible de test qui démarre `fake_game.py` et un
client PipeWire natif `pw-play` (qui ignore PULSE_SINK et joue sur le sink de
l'hôte), attend que le serveur logue la redirection de ce flux vers le sink
nul du run, puis vérifie dans `pw-dump` que le flux est lié à ce sink. Nettoie
tout à la fin (arrêt serveur, jeu, sink nul).

Usage : .venv/bin/python tests/audio_route_headless.py [--json-out fichier]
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
import wave
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def make_silence_wav(path: Path, seconds: float = 8.0) -> None:
    rate = 48000
    with wave.open(str(path), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(b"\x00\x00\x00\x00" * int(rate * seconds))


def free_port() -> int:
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    return port


def wait_port(port: int, timeout: float = 20.0) -> bool:
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.3):
                return True
        except OSError:
            time.sleep(0.05)
    return False


def pump_ws(port: int, timeout: float = 10.0) -> bool:
    """Ouvre une session WS pour que le serveur maintienne le flux/qualité."""
    try:
        from websockets.sync.client import connect

        with connect(f"ws://127.0.0.1:{port}/ws", open_timeout=timeout) as ws:
            end = time.time() + timeout
            while time.time() < end:
                try:
                    ws.recv(timeout=0.2)
                except TimeoutError:
                    pass
        return True
    except Exception:
        return False


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--json-out")
    args = ap.parse_args()
    tmp = Path(tempfile.mkdtemp(prefix="gshine-route-", dir=str(Path.home() / ".cache/opencode")))
    wav = tmp / "silence.wav"
    make_silence_wav(wav)
    cfg = tmp / "cfg" / "glauncher"
    cfg.mkdir(parents=True)
    (cfg / "config.toml").write_text("game_dirs = []\nscan_disks = false\n", encoding="utf-8")
    script = tmp / "jeu_audio.sh"
    script.write_text(
        "#!/usr/bin/bash\n"
        f"/usr/bin/python3 {ROOT / 'tests' / 'fake_game.py'} --width 320 --height 180 --duration 40 &\n"
        "FG=$!\n"
        f"pw-play '{wav}' &\n"
        "PG=$!\n"
        "sleep 40 &\n"
        "wait $PG 2>/dev/null || true\n"
        "kill $FG 2>/dev/null || true\n",
        encoding="utf-8",
    )
    script.chmod(0o755)
    port = free_port()
    log_path = tmp / "server.log"
    env = dict(os.environ)
    env["GSHINE_NO_TUNNEL"] = "1"
    env["GSHINE_NO_CLIPBOARD"] = "1"
    env["XDG_CONFIG_HOME"] = str(tmp / "cfg")
    env["XDG_CACHE_HOME"] = str(tmp / "cache")
    logf = open(log_path, "w", encoding="utf-8")
    proc = subprocess.Popen(
        [
            str(ROOT / ".venv" / "bin" / "python"),
            str(ROOT / "server.py"),
            "--cmd",
            f"/usr/bin/bash {script}",
            "--size",
            "480x270",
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
    result: dict = {"ok": False, "port": port, "moved": [], "sink": None, "streams": []}
    try:
        if not wait_port(port, 20):
            raise RuntimeError("serveur non prêt: " + log_path.read_text(errors="replace")[-1500:])
        deadline = time.time() + 25
        moved_line = None
        sink_name = None
        while time.time() < deadline:
            text = log_path.read_text(errors="replace")
            for line in text.splitlines():
                if "flux du jeu redirigé vers" in line:
                    moved_line = line
                    # format: ... flux du jeu redirigé vers gshine-123-0: App (flux 42)
                    part = line.split("flux du jeu redirigé vers ", 1)[1]
                    sink_name = part.split(":", 1)[0].strip()
                    result["moved"].append(part.split(": ", 1)[1] if ": " in part else part)
                    break
            if moved_line:
                break
            if proc.poll() is not None:
                break
            time.sleep(0.25)
        result["sink"] = sink_name
        result["moved_line"] = moved_line
        time.sleep(0.3)
        dump = json.loads(subprocess.run(["pw-dump"], capture_output=True, text=True, timeout=4).stdout)
        streams = []
        if sink_name:
            node_id = None
            sink_serial = None
            for obj in dump:
                props = (obj.get("info") or {}).get("props") or {}
                if props.get("node.name") == sink_name:
                    node_id = obj.get("id")
                    sink_serial = str(props.get("object.serial"))
            for obj in dump:
                if obj.get("type") != "PipeWire:Interface:Link":
                    continue
                info = obj.get("info") or {}
                if info.get("input-node-id") == node_id:
                    streams.append(info.get("output-node-id"))
            result["sink_serial"] = sink_serial
            result["linked_outputs"] = streams
            result["streams"] = [{"app": "pw-play", "linked": bool(streams)}]
        result["ok"] = bool(moved_line) and bool(result.get("streams")) and any(
            s.get("linked") for s in result.get("streams", [])
        )
        text = json.dumps(result, ensure_ascii=False, indent=2)
        print(text)
        if args.json_out:
            Path(args.json_out).write_text(text + "\n", encoding="utf-8")
        return 0 if result["ok"] else 1
    except Exception as exc:
        result["error"] = repr(exc)
        result["log"] = log_path.read_text(errors="replace")[-3000:]
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return 1
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=8)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=3)
        logf.close()
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
