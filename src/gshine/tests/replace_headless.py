#!/usr/bin/python3
"""Preuve headless : remplacer le jeu en cours sans cliquer sur Arrêter.

Serveur Gshine avec deux jeux `.lgp` (Alpha, Beta) et `tests/fake_game.py`,
client Playwright `tests/replace_headless.mjs` : Alpha tourne, sélection de
Beta → bouton « Remplacer » → clic → ancien PID arrêté, nouveau run Beta,
overlay de lancement, flux repris, même connexion WS, arrêt propre.

Usage : .venv/bin/python tests/replace_headless.py [--json-out fichier]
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


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--json-out")
    args = ap.parse_args()

    tmp = Path(tempfile.mkdtemp(prefix="gshine-replace-", dir=str(Path.home() / ".cache/opencode")))
    games_dir = tmp / "games"
    games_dir.mkdir(parents=True)
    (games_dir / "Alpha.lgp").write_bytes(b"x")
    (games_dir / "Beta.lgp").write_bytes(b"x")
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
            print("replace: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["REPLACE_SCREENSHOT_DIR"] = str(
            os.environ.get("REPLACE_SHOT_DIR", str(Path.home() / ".cache/opencode"))
        )
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "replace_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=180,
        )
        if r.returncode != 0:
            print("replace: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-4000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("REPLACE_JSON ")), None)
        if line is None:
            print("replace: sortie client illisible", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("REPLACE_JSON ") :])
        steps = c["steps"]
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)

        launched = steps["launchedAlpha"]
        pid_a = launched["status"]["pid"]
        check(
            launched["status"]["running"] is True
            and launched["status"]["game"]["name"] == "Alpha",
            f"Alpha lancé (pid {pid_a})",
            errors,
        )
        check(
            launched["video"]["state"] == "playing"
            and launched["video"]["overlayHidden"] is True,
            f"flux Alpha en lecture : {launched['video']['state']}",
            errors,
        )
        check(
            launched["launchUi"]["currentGame"] == "Alpha"
            and launched["launchUi"]["launchDisabled"] is False
            and launched["launchUi"].get("launchLabel") == "Arrêter"
            and launched["launchUi"].get("launchAction") == "stop",
            f"bouton Arrêter pour le jeu sélectionné en cours : {launched['launchUi']}",
            errors,
        )
        check(launched["wsCount"] == 1, "une seule connexion WS", errors)

        sel = steps["betaSelected"]
        check(
            sel["launchLabel"] == "Remplacer"
            and sel["launchDisabled"] is False
            and sel["currentGame"] == "Alpha",
            f"bouton Remplacer actif pour Beta : {sel}",
            errors,
        )

        rep = steps["replacedBeta"]
        ov = rep.get("overlay") or {}
        check(
            rep["oldPid"] == pid_a
            and rep["newPid"] != pid_a
            and rep["oldPidAlive"] is False
            and rep["newPidAlive"] is True,
            f"remplacement Alpha->Beta : {rep['oldPid']} -> {rep['newPid']}",
            errors,
        )
        check(
            rep["status"]["running"] is True and rep["status"]["game"]["name"] == "Beta",
            f"serveur servi par Beta : {rep['status'].get('game')}",
            errors,
        )
        check(
            ov.get("overlayHidden") is False and ov.get("state") in ("launching", "waiting"),
            f"overlay pendant le remplacement : {ov}",
            errors,
        )
        rac = rep.get("rightAfterClick") or {}
        rv = rac.get("video") or {}
        check(
            rv.get("replaceSurfaceCleared") is True
            and rv.get("hasSrcObject") is False
            and rv.get("srcObjectTracks", 0) == 0
            and rv.get("overlayHidden") is False,
            f"surface vidée dès le clic Remplacer (canvas noir + overlay) : {rv}",
            errors,
        )
        check(rep["wsCount"] == 1, "même connexion WS pendant le remplacement", errors)

        after = steps["betaAfter"]
        check(
            after["video"]["state"] == "playing"
            and after["video"]["overlayHidden"] is True
            and after["video"].get("replaceSurfaceCleared") is False
            and (after.get("framesBeta0") or 0) >= 2
            and (after["video"]["frames"] or 0) > (after.get("framesBeta0") or 0),
            f"flux Beta repris et animé après remplacement : frames {rep['framesBefore']} (Alpha) -> {after.get('framesBeta0')} -> {after['video']['frames']} ({after['video']['state']})",
            errors,
        )
        check(
            after["launchUi"]["currentGame"] == "Beta"
            and after["launchUi"]["selectedText"].endswith("Beta")
            and after["launchUi"].get("launchLabel") == "Arrêter"
            and after["launchUi"].get("launchAction") == "stop"
            and after["selectedPath"] == steps["games"]["beta"]["path"],
            f"UI Beta conservée avec bouton Arrêter : {after['launchUi']}",
            errors,
        )
        sw = steps.get("selectionSwitch") or {}
        check(
            (sw.get("otherSelected") or {}).get("launchLabel") == "Remplacer"
            and (sw.get("otherSelected") or {}).get("launchAction") == "replace"
            and (sw.get("currentSelected") or {}).get("launchLabel") == "Arrêter"
            and (sw.get("currentSelected") or {}).get("launchAction") == "stop",
            f"bascule Alpha/Beta pendant Beta : {sw}",
            errors,
        )
        check(after["wsCount"] == 1, "pas de reconnexion WS", errors)
        ws_game_states = [(m.get("state"), bool(m.get("replace"))) for m in after["wsGame"]]
        check(
            ("starting", True) in ws_game_states
            and ("running", True) in ws_game_states
            and not any(st == "stopped" for st, _ in ws_game_states),
            f"événements WS starting/running replace sans stopped : {ws_game_states}",
            errors,
        )
        check(
            any(m.get("path") == steps["games"]["beta"]["path"] for m in after["wsLaunch"]),
            f"message launch Beta envoyé : {after['wsLaunch']}",
            errors,
        )

        fail = steps.get("failure") or {}
        fv = fail.get("video") or {}
        check(
            fail.get("samePid") is True
            and fv.get("state") == "playing"
            and fv.get("overlayHidden") is True
            and fv.get("replaceSurfaceCleared") is False
            and fv.get("hasSrcObject") is False
            and fv.get("srcObjectTracks", 0) == 0
            and (fv.get("frames") or 0) > (fail.get("frames0") or 0)
            and fail.get("wsCount") == 1,
            f"échec invalide : ancien jeu/PID conservé et vidéo WS reprise : {fv}",
            errors,
        )

        stopped = steps["stopped"]
        check(
            stopped["status"]["running"] is False and stopped["wsCount"] == 1,
            "arrêt propre final",
            errors,
        )

        check(
            Path((c.get("shots") or {}).get("transition", "")).is_file()
            and Path((c.get("shots") or {}).get("transition", "")).stat().st_size > 2000,
            f"capture bascule WS : {c.get('shots', {}).get('transition')}",
            errors,
        )
        srv_text = server_log.read_text(errors="replace")
        launches = [ln for ln in srv_text.splitlines() if "lancement gamescope headless" in ln]
        check(
            len(launches) == 2 and srv_text.count("lancement navigateur OK") == 2,
            f"2 lancements exactement (Alpha puis Beta) : {len(launches)}",
            errors,
        )
        check(
            "processus gamescope/jeu arrêtés" in srv_text,
            "ancien run arrêté proprement avant le nouveau",
            errors,
        )
        shot = Path(c.get("shots", {}).get("beta", ""))
        check(
            shot.is_file() and shot.stat().st_size > 2000,
            f"capture Beta : {shot}",
            errors,
        )

        summary = {
            "ok": not errors,
            "errors": errors,
            "page_errors": c.get("pageErrors", []),
            "launch_count": len(launches),
            "pids": {"alpha": pid_a, "beta": rep["newPid"]},
            "shots": c.get("shots", {}),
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
