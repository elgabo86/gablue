#!/usr/bin/python3
"""Preuve headless clavier/souris Gshine (TK-11).

Démarre un serveur Gshine sur un port libre avec tests/input_game.py (cible
X11 qui journalise les événements reçus) dans gamescope headless, pilote
tests/input_headless.mjs (Playwright Chromium headless) puis vérifie dans le
journal du jeu que clic, mouvements, touches (codes physiques), boutons,
molette, perte de focus et arrêt du jeu atteignent bien le jeu via XTest.

Usage : .venv/bin/python tests/input_headless.py [--json-out fichier]
Variables : PLAYWRIGHT_MODULE_DIR (défaut ~/.cache/opencode/pw),
PLAYWRIGHT_BROWSERS_PATH (défaut ~/.cache/opencode/ms-playwright).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from evdev import ecodes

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


def keycode(code: str) -> int:
    name = "KEY_" + code.removeprefix("Key")
    return int(ecodes.ecodes[name]) + 8


def near(a: float, b: float, tol: float = 4.0) -> bool:
    return abs(a - b) <= tol


def check(cond: bool, label: str, errors: list[str]) -> None:
    print(("OK   " if cond else "FAIL ") + label)
    if not cond:
        errors.append(label)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--json-out")
    args = ap.parse_args()

    tmp = Path(tempfile.mkdtemp(prefix="gshine-input-", dir=str(Path.home() / ".cache/opencode")))
    cfg = tmp / "cfg" / "glauncher"
    cfg.mkdir(parents=True)
    (cfg / "config.toml").write_text("game_dirs = []\nscan_disks = false\n", encoding="utf-8")
    event_log = tmp / "input.log"
    server_log = tmp / "server.log"
    port = free_port()
    py = ROOT / ".venv" / "bin" / "python"
    if not py.exists():
        py = Path(sys.executable)
    target = Path("/usr/bin/python3")
    cmd = f"{target} {ROOT / 'tests' / 'input_game.py'}"
    env = dict(os.environ)
    env["GSHINE_NO_TUNNEL"] = "1"
    env["XDG_CONFIG_HOME"] = str(tmp / "cfg")
    env["XDG_CACHE_HOME"] = str(tmp / "cache")
    env["GSHINE_INPUT_LOG"] = str(event_log)
    logf = open(server_log, "w", encoding="utf-8")
    proc = subprocess.Popen(
        [
            str(py),
            str(ROOT / "server.py"),
            "--cmd",
            cmd,
            "--size",
            "960x540",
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
            print("input: serveur non prêt", file=sys.stderr)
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
            ["node", str(ROOT / "tests" / "input_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=120,
        )
        if r.returncode != 0:
            print("input: échec client", file=sys.stderr)
            print(r.stdout[-3000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            print("--- journal serveur ---", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-3000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("INPUT_JSON ")), None)
        if line is None:
            print("input: sortie client illisible", file=sys.stderr)
            print(r.stdout[-3000:], file=sys.stderr)
            return 1
        client = json.loads(line[len("INPUT_JSON ") :])
        # Laisse les derniers événements arriver dans le journal X11.
        deadline = time.time() + 2
        events: list[dict] = []
        while time.time() < deadline:
            events = []
            if event_log.exists():
                for raw in event_log.read_text(encoding="utf-8").splitlines():
                    try:
                        events.append(json.loads(raw))
                    except Exception:
                        pass
            if any(e.get("kind") == "key" and e.get("code") == keycode("KeyE") and e.get("press") is False for e in events):
                break
            time.sleep(0.05)
        server_text = server_log.read_text(errors="replace")

        errors: list[str] = []
        check(not client.get("error"), "client sans erreur", errors)
        if client.get("error"):
            print(client["error"], file=sys.stderr)
        check(client.get("pageErrors") == [], "aucune erreur JS page", errors)

        settings = client["rect"]["settings"]
        m = re.match(r"(\d+)x(\d+)", settings["size"])
        width, height = int(m.group(1)), int(m.group(2))
        fx, fy = client["click"]["fx"], client["click"]["fy"]
        exp_x = round(fx * (width - 1))
        exp_y = round(fy * (height - 1))
        print(f"résolution gamescope {width}x{height} ; clic attendu X11 ({exp_x}, {exp_y})")

        motions = [e for e in events if e.get("kind") == "motion"]
        buttons = [e for e in events if e.get("kind") == "button"]
        keys = [e for e in events if e.get("kind") == "key"]

        # 1) Clic sur la vidéo : mouvement absolu + bouton gauche aux bonnes coords.
        left_presses = [b for b in buttons if b["button"] == 1 and b["press"]]
        check(len(left_presses) == 2, f"2 clics gauche attendus (clic initial + reprise après option) : {len(left_presses)}", errors)
        check(
            any(near(mm["root_x"], exp_x) and near(mm["root_y"], exp_y) for mm in motions),
            f"mouvement absolu X11 vers ({exp_x},{exp_y}) reçu par le jeu",
            errors,
        )
        if left_presses:
            b = left_presses[0]
            check(
                near(b["root_x"], exp_x) and near(b["root_y"], exp_y),
                f"ButtonPress gauche aux coords du clic ({b['root_x']},{b['root_y']})",
                errors,
            )
        check(
            any(b["button"] == 1 and b["press"] is False for b in buttons),
            "ButtonRelease gauche reçu",
            errors,
        )

        # 2) Pointeur libre : pas de pointer lock, mouvement absolu vers un autre point.
        ac = client["afterClick"]
        check(ac["enabled"] is True and ac["capturing"] and ac["activeElement"] == "video", "clic vidéo donne le focus/capture", errors)
        check("pointerLocked" not in ac, "pointeur libre (aucun pointer lock)", errors)
        check(
            "requestPointerLock" not in (ROOT / "web/app.js").read_text(encoding="utf-8"),
            "requestPointerLock absent du client",
            errors,
        )
        fx2, fy2 = client["move2"]["fx"], client["move2"]["fy"]
        exp2_x = round(fx2 * (width - 1))
        exp2_y = round(fy2 * (height - 1))
        sends = client.get("sends", [])
        abs_sends = [s for s in sends if s.get("t") == "mouse" and s.get("kind") == "move" and s.get("abs")]
        check(bool(abs_sends), "messages WS mouse abs envoyés par la page", errors)
        check(
            any(
                near(s["abs"][0], fx2, 0.01) and near(s["abs"][1], fy2, 0.01)
                for s in abs_sends
            ),
            f"position absolue normalisée transmise vers ({fx2},{fy2})",
            errors,
        )
        check(
            any(near(mm["root_x"], exp2_x) and near(mm["root_y"], exp2_y) for mm in motions),
            f"déplacement libre du pointeur vers ({exp2_x},{exp2_y}) reçu par le jeu",
            errors,
        )

        # 3) Clavier : touche maintenue, auto-répétition ignorée, codes physiques.
        kw = client["keyWHeld"]
        check("KeyW" in kw["keys"], "touche KeyW maintenue côté page", errors)
        check("KeyW" not in client["keyWReleased"]["keys"], "KeyW relâchée côté page", errors)
        kw_events = [e for e in keys if e["code"] == keycode("KeyW")]
        check(
            [e["press"] for e in kw_events] == [True, False],
            f"KeyW : un seul KeyPress puis KeyRelease (répétition évitée) : {[e['press'] for e in kw_events]}",
            errors,
        )
        kq_events = [e for e in keys if e["code"] == keycode("KeyQ")]
        check(
            [e["press"] for e in kq_events] == [True, False],
            f"KeyQ (code physique AZERTY) : keycode {keycode('KeyQ')} press/release reçu",
            errors,
        )

        # 4) Perte de focus : relâchement de la touche maintenue.
        check(client["afterBlur"]["keys"] == [], "touches relâchées après perte de focus", errors)
        kd_events = [e for e in keys if e["code"] == keycode("KeyD")]
        check(
            [e["press"] for e in kd_events] == [True, False],
            f"KeyD relâchée par le blur : {[e['press'] for e in kd_events]}",
            errors,
        )

        # 5) Boutons droit/milieu et molette.
        check(any(b["button"] == 3 and b["press"] for b in buttons), "bouton droit (X 3) press", errors)
        check(any(b["button"] == 3 and b["press"] is False for b in buttons), "bouton droit (X 3) release", errors)
        check(any(b["button"] == 2 and b["press"] for b in buttons), "bouton milieu (X 2) press", errors)
        check(any(b["button"] == 2 and b["press"] is False for b in buttons), "bouton milieu (X 2) release", errors)
        check(any(b["button"] == 5 and b["press"] for b in buttons), "molette bas (X 5) press", errors)
        check(any(b["button"] == 5 and b["press"] is False for b in buttons), "molette bas (X 5) release", errors)

        # 6) Option désactivable : aucun clic supplémentaire quand décochée.
        dis = client["afterDisable"]
        check(dis["enabled"] is False, "option Clavier/souris décochée", errors)
        dclick = client["afterDisabledClick"]
        check(
            not dclick["capturing"] and dclick["enabled"] is False,
            "clic vidéo sans capture quand l'option est désactivée",
            errors,
        )
        check(client["afterEnable"]["enabled"] is True, "option Clavier/souris réactivée", errors)

        # 7) Arrêt du jeu : touche maintenue relâchée + fermeture XTest.
        check(client["afterStop"]["keys"] == [], "touches relâchées à l'arrêt du jeu", errors)
        ke_events = [e for e in keys if e["code"] == keycode("KeyE")]
        check(
            [e["press"] for e in ke_events] == [True, False],
            f"KeyE relâchée à l'arrêt : {[e['press'] for e in ke_events]}",
            errors,
        )
        check(client["statusAfterStop"].get("running") is False, "jeu arrêté après stop", errors)
        check("injection clavier/souris XTest fermée" in server_text, "XTest fermé au nettoyage", errors)
        check("CLEANUP: terminé" not in server_text, "serveur encore vivant avant arrêt orchestrateur", errors)

        if errors:
            print("debug client:", json.dumps({k: client.get(k) for k in ("pageErrors", "afterRefocus", "keyEHeld", "afterStop")}, ensure_ascii=False))
        summary = {
            "ok": not errors,
            "errors": errors,
            "page_errors": client.get("pageErrors", []),
            "resolution": [width, height],
            "expected_click": [exp_x, exp_y],
            "expected_move": [exp2_x, exp2_y],
            "counts": {
                "motion": len(motions),
                "button": len(buttons),
                "key": len(keys),
                "ws_sends": len(sends),
            },
            "abs_sends": abs_sends[-2:],
            "keys_received": sorted({e["code"] for e in keys}),
            "button_codes": sorted({b["button"] for b in buttons}),
            "server_cleanup": [l for l in server_text.splitlines() if "INPUT" in l or "CLEANUP" in l][-6:],
        }
        text = json.dumps(summary, ensure_ascii=False, indent=2)
        print(text)
        if args.json_out:
            Path(args.json_out).write_text(text + "\n", encoding="utf-8")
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
