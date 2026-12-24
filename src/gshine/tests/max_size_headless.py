#!/usr/bin/python3
"""Preuve headless TK-22 : résolution gamescope unique (jeu + sortie).

Démarre un serveur Gshine (jeu 1280x720, plafond CLI 1080p) avec
`tests/fake_game.py`, pilote `tests/max_size_headless.mjs` (Playwright) et
vérifie :
- UI un seul sélecteur `#sizeSelect` (480p..2160p), pas de `#maxSizeSelect` ;
- le serveur plafonne toujours la sortie (`max_size` CLI) sans agrandir ;
- choix 480p en cours de jeu : mis en attente sans relancer (PID et flux
  continuent), puis bouton Relancer -> commande -W 854 -H 480 -w 854 -h 480,
  flux 854x480, ancien PID mort, overlay ;
- retour 720p : même flux attente + Relancer, commande -W 1280 -H 720 -w 1280
  -h 720, flux 1280x720 ;
- `/api/status.settings` à jour (size=max_size), sélection conservée, une seule
  WS, 3 lancements exactement, arrêt propre.

Usage : .venv/bin/python tests/max_size_headless.py [--json-out fichier]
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

    tmp = Path(tempfile.mkdtemp(prefix="gshine-maxsize-", dir=str(Path.home() / ".cache/opencode")))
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
        f"/usr/bin/python3 {ROOT / 'tests' / 'fake_game.py'} --width 1280 --height 720 --duration 90"
    )
    logf = open(server_log, "w", encoding="utf-8")
    proc = subprocess.Popen(
        [
            str(py),
            str(ROOT / "server.py"),
            "--size",
            "1280x720",
            "--max-size",
            "1920x1080",
            "--fps",
            "30",
            "--quality",
            "high",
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
            print("maxsize: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["MAX_SIZE_SCREENSHOT_DIR"] = str(Path.home() / ".cache/opencode")
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "max_size_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=180,
        )
        if r.returncode != 0:
            print("maxsize: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-4000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("MAXSIZE_JSON ")), None)
        if line is None:
            print("maxsize: sortie client illisible", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("MAXSIZE_JSON ") :])
        steps = c["steps"]
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)

        init = steps["initial"]
        check(
            init["hasMaxSelect"] is False
            and init["selectValue"] == "1280x720"
            and init["optionValues"]
            == ["854x480", "1280x720", "1920x1080", "2560x1440", "3840x2160"],
            f"sélecteur unique 480p..2160p (valeur initiale 720p) : {init}",
            errors,
        )
        check(
            init["status"]["settings"]["size"] == "1280x720"
            and init["status"]["settings"]["max_size"] == "1920x1080",
            f"réglages serveur initiaux (size 720p, plafond 1080p) : {init['status']['settings']}",
            errors,
        )

        launched = steps["launched"]
        pid0 = launched["status"]["pid"]
        check(
            launched["status"]["running"] is True
            and launched["status"]["settings"]["size"] == "1280x720"
            and launched["status"]["settings"]["max_size"] == "1280x720",
            f"lancement initial : {launched['status']['settings']}",
            errors,
        )
        check(
            launched["video"]["videoWidth"] == 1280
            and launched["video"]["videoHeight"] == 720,
            f"flux initial 1280x720 : {launched['video']['videoWidth']}x{launched['video']['videoHeight']}",
            errors,
        )
        check(launched["wsCount"] == 1, f"une seule connexion WS : {launched['wsCount']}", errors)

        pend = steps["cap480Pending"]
        check(
            pend["oldPid"] == pid0
            and pend["pidAlive"] is True
            and pend["status"].get("pending_restart") is True
            and pend["status"]["settings"]["size"] == "854x480"
            and pend["status"]["active_settings"]["size"] == "1280x720",
            f"480p en attente sans relance : {pend['status'].get('pending_restart')} {pend['status'].get('settings')}",
            errors,
        )
        check(
            pend["pendingUi"]["pending"] is True
            and pend["pendingUi"]["buttonHidden"] is False
            and "854x480" in pend["pendingUi"]["text"],
            f"bandeau/Relancer visibles : {pend['pendingUi']}",
            errors,
        )
        check(
            pend["framesAfter"] > pend["framesBefore"]
            and pend["video"]["state"] == "playing",
            f"flux continu pendant l'attente : {pend['framesBefore']} -> {pend['framesAfter']}",
            errors,
        )
        cap = steps["cap480"]
        ov = cap.get("overlay") or {}
        check(
            cap["oldPid"] == pid0 and cap["newPid"] != pid0,
            f"relance 480p : {cap['oldPid']} -> {cap['newPid']}",
            errors,
        )
        check(cap["oldPidAlive"] is False, "ancien PID terminé après relance 480p", errors)
        check(cap["newPidAlive"] is True, "nouveau PID vivant après relance 480p", errors)
        check(
            ov.get("overlayHidden") is False and ov.get("state") in ("launching", "waiting"),
            f"overlay pendant la relance : {ov}",
            errors,
        )
        check(
            cap["status"]["settings"]["size"] == "854x480"
            and cap["status"]["settings"]["max_size"] == "854x480"
            and cap["status"]["settings"]["quality"] == "high",
            f"réglages après 480p : {cap['status']['settings']}",
            errors,
        )
        check(cap["wsCount"] == 1, "pas de reconnexion WS lors de la relance", errors)
        check(
            any(
                m.get("t") == "settings"
                and m.get("size") == "854x480"
                and m.get("max_size") == "854x480"
                for m in cap["settingsSent"]
            ),
            f"patch WS unique size/max_size=854x480 : {cap['settingsSent']}",
            errors,
        )
        after = steps["cap480After"]
        check(
            after["video"]["state"] == "playing"
            and after["video"]["overlayHidden"] is True
            and after["video"]["videoWidth"] == 854
            and after["video"]["videoHeight"] == 480,
            f"flux 854x480 : {after['video']['videoWidth']}x{after['video']['videoHeight']} {after['video']['state']}",
            errors,
        )
        check(
            after["settingsUi"]["size"] == "854x480"
            and after["settingsUi"]["max_size"] == "854x480"
            and after["selectedPath"] is not None
            and after["launchUi"]["currentGame"] == "Test",
            f"sélection/UI conservées : {after['launchUi']} settings={after['settingsUi']}",
            errors,
        )

        raise_step = steps["raise720"]
        check(
            raise_step["pending"].get("pending_restart") is True
            and raise_step["pending"].get("pid") == cap["newPid"],
            f"720p en attente sans relance : {raise_step['pending'].get('pending_restart')}",
            errors,
        )
        check(
            raise_step["oldPid"] == cap["newPid"]
            and raise_step["newPid"] != cap["newPid"]
            and raise_step["oldPidAlive"] is False
            and raise_step["newPidAlive"] is True,
            f"relance 720p : {raise_step['oldPid']} -> {raise_step['newPid']}",
            errors,
        )
        check(
            raise_step["status"]["settings"]["size"] == "1280x720"
            and raise_step["status"]["settings"]["max_size"] == "1280x720",
            f"réglages après 720p : {raise_step['status']['settings']}",
            errors,
        )
        after2 = steps["raise720After"]
        check(
            after2["video"]["state"] == "playing"
            and after2["video"]["videoWidth"] == 1280
            and after2["video"]["videoHeight"] == 720,
            f"flux revenu 1280x720 : {after2['video']['videoWidth']}x{after2['video']['videoHeight']}",
            errors,
        )
        check(
            after2["settingsUi"]["size"] == "1280x720"
            and after2["settingsUi"]["max_size"] == "1280x720"
            and after2["launchUi"]["currentGame"] == "Test"
            and after2["selectedPath"] is not None,
            f"UI/jeu conservés après 720p : {after2['launchUi']}",
            errors,
        )

        stopped = steps["stopped"]
        check(
            stopped["status"]["running"] is False
            and stopped["launchUi"]["currentGame"] is None
            and stopped["wsCount"] == 1,
            "arrêt propre, WS unique",
            errors,
        )

        srv_text = server_log.read_text(errors="replace")
        launch_lines = [
            ln for ln in srv_text.splitlines() if "lancement gamescope headless" in ln
        ]
        check(
            len(launch_lines) == 3,
            f"exactement 3 lancements (initial, 480p, 720p) : {len(launch_lines)}",
            errors,
        )
        check(
            bool(launch_lines) and "-W 1280 -H 720 -w 1280 -h 720" in launch_lines[0],
            "commande initiale : -W 1280 -H 720 -w 1280 -h 720",
            errors,
        )
        check(
            len(launch_lines) >= 2
            and "-W 854 -H 480 -w 854 -h 480" in launch_lines[1]
            and "output=854x480" in launch_lines[1]
            and "max_size=854x480" in launch_lines[1],
            f"commande 480p : {launch_lines[1] if len(launch_lines) > 1 else 'absente'}",
            errors,
        )
        check(
            len(launch_lines) >= 3 and "-W 1280 -H 720 -w 1280 -h 720" in launch_lines[2],
            "commande retour 720p : -W 1280 -H 720 -w 1280 -h 720",
            errors,
        )
        shots = c.get("shots", {})
        for name in ("pending480", "cap480", "raise720"):
            shot = Path(shots.get(name, ""))
            check(
                shot.is_file() and shot.stat().st_size > 2000,
                f"capture {name} : {shot}",
                errors,
            )

        summary = {
            "ok": not errors,
            "errors": errors,
            "page_errors": c.get("pageErrors", []),
            "launch_count": len(launch_lines),
            "pids": {"initial": pid0, "cap480": cap["newPid"], "raise720": raise_step["newPid"]},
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
