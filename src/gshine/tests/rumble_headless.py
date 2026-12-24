#!/usr/bin/python3
"""Preuve headless TK-24 : vibration jusqu'au bon actuator navigateur.

Démarre Gshine avec fake_game et `GSHINE_TEST_HOOKS=1`, injecte deux fausses
manettes Gamepad API avec `vibrationActuator.playEffect`, envoie un rumble de
test sur le slot global 2 et vérifie via Playwright :
- playEffect("dual-rumble", ...) appelé sur la 2e manette seulement, avec les
  bonnes magnitudes et une durée bornée (< 5000 ms, limite Chromium) ;
- un effet continu (60000 ms) est renouvelé avant expiration ;
- le stop appelle reset/arrêt ;
- un slot non mappé produit un diagnostic explicite sans vibrer.

Usage : .venv/bin/python tests/rumble_headless.py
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
    tmp = Path(tempfile.mkdtemp(prefix="gshine-rumble-", dir=str(Path.home() / ".cache/opencode")))
    server_log = tmp / "server.log"
    port = free_port()
    py = ROOT / ".venv" / "bin" / "python"
    if not py.exists():
        py = Path(sys.executable)
    env = dict(os.environ)
    env["GSHINE_NO_TUNNEL"] = "1"
    env["XDG_CONFIG_HOME"] = str(tmp / "cfg")
    env["XDG_CACHE_HOME"] = str(tmp / "cache")
    env["GSHINE_TEST_HOOKS"] = "1"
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
            print("rumble: serveur non prêt", file=sys.stderr)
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
            print("rumble: jeu de test non lancé", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-3000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["RUMBLE_SCREENSHOT_DIR"] = str(Path.home() / ".cache/opencode")
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "rumble_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=90,
        )
        if r.returncode != 0:
            print("rumble: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-2500:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-3000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("RUMBLE_JSON ")), None)
        if line is None:
            print("rumble: sortie client illisible", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("RUMBLE_JSON ") :])
        steps = c["steps"]
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)

        setup = steps["setup"]
        check(len(setup["pads"]) == 3, f"trois manettes simulées vues : {setup['pads']}", errors)
        check(
            len(setup["ui"]["roster"]) == 3
            and {e["slot"] for e in setup["ui"]["roster"]} == {1, 2, 3},
            f"roster serveur slots 1/2/3 : {setup['ui']['roster']}",
            errors,
        )
        rpads = setup["rumble"]["pads"]
        check(
            all(p["actuator"] for p in rpads)
            and sum(1 for p in rpads if p["playEffect"]) == 2
            and sum(1 for p in rpads if p["legacyPulse"]) == 1,
            f"actuators détectés (2 dual-rumble + 1 legacy pulse) : {rpads}",
            errors,
        )

        play = steps["play"]
        c0, c1 = play["calls"][:2]
        check(
            [c for c in c0 if c["kind"] == "play"] == [],
            f"aucune vibration jouée sur slot 1 : {c0}",
            errors,
        )
        plays = [c for c in c1 if c["kind"] == "play"]
        check(len(plays) >= 1, f"playEffect appelé sur slot 2 : {c1}", errors)
        p = plays[-1] if plays else {}
        check(p.get("type") == "dual-rumble", f"effet dual-rumble : {p.get('type')}", errors)
        check(
            abs(p.get("strongMagnitude", -1) - 0.75) < 1e-6
            and abs(p.get("weakMagnitude", -1) - 0.25) < 1e-6,
            f"magnitudes fortes/faibles : {p}",
            errors,
        )
        check(
            0 < p.get("duration", 0) <= 5000,
            f"durée bornée <= 5000 ms (Chromium) : {p.get('duration')}",
            errors,
        )
        diag = play["rumble"]["diag"]
        check(
            diag["lastSlot"] == 2
            and diag["lastEffect"] == "dual-rumble"
            and diag["lastParams"]
            and diag["lastParams"]["duration"] <= 5000
            and not diag["lastError"]
            and play["rumble"]["active"] == 1,
            f"diagnostic vibration sain : {diag}",
            errors,
        )
        renewed = steps["renewed"]
        rplays = [c for c in renewed["calls"][1] if c["kind"] == "play"]
        check(
            len(rplays) >= 2
            and renewed["rumble"]["diag"]["renewals"] >= 1
            and all(0 < c["duration"] <= 5000 for c in rplays),
            f"effet continu renouvelé : {len(rplays)} lectures {renewed['rumble']['diag']['renewals']} renouvellement(s)",
            errors,
        )
        stop = steps["stop"]
        check(
            any(c["kind"] == "reset" for c in stop["calls"][1])
            and stop["rumble"]["diag"]["stops"] >= 1
            and stop["rumble"]["active"] == 0,
            f"stop sur le bon actuator : {stop['calls'][1]}",
            errors,
        )
        check(
            [c for c in steps["stop"]["calls"][0] if c["kind"] == "play"] == [],
            "aucune vibration jouée sur slot 1 au stop",
            errors,
        )
        unm = steps["unmapped"]
        check(
            "slot 4" in (unm["rumble"]["diag"]["padError"] or ""),
            f"diagnostic slot non mappé : {unm['rumble']['diag']['padError']}",
            errors,
        )
        check(
            all(len(arr) == len(stop["calls"][i]) for i, arr in enumerate(unm["calls"])),
            "aucune vibration parasite pour un slot non mappé",
            errors,
        )
        legacy = steps["legacy"]
        lpulses = [c for c in legacy["calls"][2] if c["kind"] == "pulse"]
        check(
            len(lpulses) >= 1
            and all(c["value"] == 0.8 and 0 < c["duration"] <= 5000 for c in lpulses)
            and legacy["rumble"]["diag"]["lastEffect"] == "pulse"
            and legacy["rumble"]["diag"]["lastSlot"] == 3
            and not legacy["rumble"]["diag"]["lastError"],
            f"repli Firefox pulse() sur slot 3 : {lpulses}",
            errors,
        )
        check(
            all(
                len(legacy["calls"][i]) == len(unm["calls"][i])
                and all(c["kind"] != "pulse" for c in legacy["calls"][i])
                for i in (0, 1)
            ),
            "aucun appel croisé sur les manettes dual-rumble",
            errors,
        )
        legacy_stop = steps["legacyStop"]
        check(
            any(c["kind"] == "pulse" and c["value"] == 0 for c in legacy_stop["calls"][2])
            and legacy_stop["rumble"]["active"] == 0,
            f"arrêt pulse legacy : {legacy_stop['calls'][2]}",
            errors,
        )
        shot = Path(c.get("shots", {}).get("rumble", ""))
        check(shot.is_file() and shot.stat().st_size > 2000, f"capture : {shot}", errors)
        print(json.dumps({"ok": not errors, "errors": errors, "steps": steps}, ensure_ascii=False, indent=2))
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
