#!/usr/bin/python3
"""Preuve headless TK-15 : overlay de chargement, arrêt immédiat, fin de jeu.

Démarre un serveur Gshine avec `tests/fake_game.py` (via
GSHINE_TEST_LAUNCH_CMD), pilote `tests/loading_headless.mjs` (Playwright) et
vérifie les états vidéo DOM/JS ainsi que les captures de contrôle.

Usage : .venv/bin/python tests/loading_headless.py [--json-out fichier]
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


def check(cond: bool, label: str, errors: list[str]) -> None:
    print(("OK   " if cond else "FAIL ") + label)
    if not cond:
        errors.append(label)


def video_cleared(v: dict) -> bool:
    return (
        not v.get("hasSrcObject")
        and v.get("srcObjectTracks", 0) == 0
        and v.get("readyState") == 0
        and v.get("videoWidth") == 0
        and v.get("paused") is True
        and v.get("canvasNonBlack") == 0
    )


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--json-out")
    args = ap.parse_args()

    tmp = Path(tempfile.mkdtemp(prefix="gshine-loading-", dir=str(Path.home() / ".cache/opencode")))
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
            print("loading: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["LOADING_SCREENSHOT_DIR"] = str(Path.home() / ".cache/opencode")
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "loading_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=150,
        )
        if r.returncode != 0:
            print("loading: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-4000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("LOADING_JSON ")), None)
        if line is None:
            print("loading: sortie client illisible", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("LOADING_JSON ") :])
        steps = c["steps"]
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)

        init = steps["initial"]
        check(init["video"]["overlayHidden"] is False, "overlay visible au départ", errors)
        check(init["video"]["state"] == "idle", f"état initial idle : {init['video']['state']}", errors)

        loading = steps["loading"]
        lv = loading["video"]
        check(lv["state"] in ("launching", "waiting"), f"overlay de lancement actif : {lv['state']}", errors)
        check(lv["overlayHidden"] is False, "overlay de chargement visible", errors)
        check(lv["spinnerVisible"] is True, "spinner visible pendant le chargement", errors)
        check("Lancement de Test" in lv["title"], f"texte de lancement : {lv['title']}", errors)
        check(lv["overlayBackground"] == "rgb(0, 0, 0)", "fond opaque noir de l'overlay", errors)
        check(loading["overlayInsideMain"] is True, "overlay limité à la zone vidéo", errors)
        check(loading["chatBtnReachable"] is True, "contrôles d'en-tête non masqués par l'overlay", errors)
        check(lv["overlayDisplay"] == "flex", "overlay affiché en flex", errors)

        playing = steps["playing"]
        pv = playing["video"]
        check(pv["state"] == "playing", "première image rendue → état playing", errors)
        check(pv["overlayHidden"] is True, "overlay caché dès la première image", errors)
        check(pv["spinnerVisible"] is False, "spinner masqué pendant la lecture", errors)
        check((pv["frames"] or 0) > 0, f"frames vidéo décodées : {pv.get('frames')}", errors)
        vw = pv.get("wsWidth") or pv["videoWidth"]
        vh = pv.get("wsHeight") or pv["videoHeight"]
        check(vw > 0 and vh > 0, f"dimensions vidéo : {vw}x{vh}", errors)

        si = steps["stoppedImmediate"]
        sv = si["video"]
        check(si["statusText"].startswith("arrêt du jeu"), f"statut arrêt demandé : {si['statusText']}", errors)
        check(sv["state"] == "stopped", "état stoppé immédiatement au clic", errors)
        check(sv["overlayHidden"] is False, "overlay arrêté visible immédiatement", errors)
        check(sv["title"] == "Arrêté", f"titre overlay : {sv['title']}", errors)
        check(sv["overlayBackground"] == "rgb(0, 0, 0)", "fond noir opaque après arrêt", errors)
        check(video_cleared(sv), f"vidéo vidée immédiatement : {sv}", errors)

        stopped = steps["stopped"]
        check(stopped["video"]["state"] == "stopped", "état stoppé confirmé", errors)
        check(stopped["launch"]["currentGame"] is None, "plus de jeu en cours", errors)
        check(stopped["launch"]["launchDisabled"] is False, "bouton Lancer réactivé", errors)
        check(stopped["selectedRows"] == 1, "sélection conservée après arrêt", errors)
        check("arrêté" in stopped["statusText"], f"statut arrêté : {stopped['statusText']}", errors)
        check(video_cleared(stopped["video"]), "vidéo toujours vide après confirmation", errors)

        rl = steps["relaunchLoading"]
        check(rl["video"]["state"] in ("launching", "waiting"), f"relance → nouvel overlay : {rl['video']['state']}", errors)
        check(rl["video"]["overlayHidden"] is False, "overlay visible à la relance", errors)
        check(rl["video"]["spinnerVisible"] is True, "spinner visible à la relance", errors)

        rp = steps["relaunchPlaying"]
        check(rp["video"]["state"] == "playing", "relance : état playing", errors)
        check(rp["video"]["overlayHidden"] is True, "relance : overlay caché", errors)
        check((rp["video"]["frames"] or 0) > 0, "relance : nouvelles frames reçues", errors)

        ended = steps["ended"]
        ev = ended["video"]
        check("targetPid" in c.get("kill", {}), f"processus jeu ciblé : {c.get('kill')}", errors)
        check(ev["state"] == "ended", f"fin naturelle → état ended : {ev['state']}", errors)
        check(ev["overlayHidden"] is False, "overlay de fin visible", errors)
        check(ev["title"] == "Jeu terminé", f"titre fin de jeu : {ev['title']}", errors)
        check("terminé" in ev["detail"] or "interrompu" in ev["detail"], f"détail fin : {ev['detail']}", errors)
        check(video_cleared(ev), f"vidéo vidée à la fin naturelle : {ev}", errors)
        check(ended["launch"]["currentGame"] is None, "jeu terminé : plus de jeu courant", errors)
        check(ended["launch"]["launchDisabled"] is False, "jeu terminé : bouton Lancer réactivé", errors)
        check(ended["selectedRows"] == 1, "jeu terminé : sélection conservée", errors)
        check("jeu terminé" in ended["statusText"], f"statut jeu terminé : {ended['statusText']}", errors)

        shots = c.get("shots", {})
        for name in ("loading", "playing", "ended"):
            p = Path(shots.get(name, ""))
            check(p.is_file() and p.stat().st_size > 2000, f"capture {name} : {p}", errors)

        summary = {
            "ok": not errors,
            "errors": errors,
            "page_errors": c.get("pageErrors", []),
            "kill": c.get("kill"),
            "states": {
                "loading": lv["state"],
                "playing_frames": pv.get("frames"),
                "stopped_immediate": sv,
                "ended": {
                    "title": ev["title"],
                    "detail": ev["detail"],
                    "status": ended["statusText"],
                },
            },
            "shots": shots,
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
