#!/usr/bin/python3
"""Preuve headless TK-21 : réglages FPS/résolution/qualité en temps réel.

Démarre un serveur Gshine avec `tests/fake_game.py` (854x480@30 qualité
moyenne), pilote `tests/live_settings_headless.mjs` (Playwright) et vérifie :
- qualité changée à chaud : même PID, flux continu, débit/échelle mis à jour ;
- résolution/FPS changés pendant un jeu : mis en attente SANS relance (bandeau
  + bouton Relancer, flux et PID inchangés), puis clic Relancer -> ancien PID
  mort, nouveau PID, overlay de chargement, flux revient, sélection gardée ;
- valeur identique : aucun redémarrage ;
- spectateur qui rejoint/recharge : voit les réglages et le jeu courants ;
- logs serveur : 3 lancements exactement, qualité à chaud, attentes et débits
  tracés.

Usage : .venv/bin/python tests/live_settings_headless.py [--json-out fichier]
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

    tmp = Path(tempfile.mkdtemp(prefix="gshine-live-", dir=str(Path.home() / ".cache/opencode")))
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
        f"/usr/bin/python3 {ROOT / 'tests' / 'fake_game.py'} --width 854 --height 480 --duration 90"
    )
    logf = open(server_log, "w", encoding="utf-8")
    proc = subprocess.Popen(
        [
            str(py),
            str(ROOT / "server.py"),
            "--size",
            "854x480",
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
            print("live: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["LIVE_SETTINGS_SCREENSHOT_DIR"] = str(Path.home() / ".cache/opencode")
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "live_settings_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=180,
        )
        if r.returncode != 0:
            print("live: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-4000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("LIVE_JSON ")), None)
        if line is None:
            print("live: sortie client illisible", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("LIVE_JSON ") :])
        steps = c["steps"]
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)

        init = steps["initialUi"]
        check(
            init
            == {
                "fps": 30,
                "size": "854x480",
                "max_size": "854x480",
                "quality": "medium",
                "mangohud": False,
            },
            f"réglages initiaux UI : {init}",
            errors,
        )
        launched = steps["launched"]
        pid0 = launched["status"]["pid"]
        check(launched["status"]["running"] is True and pid0, f"jeu lancé pid={pid0}", errors)
        check(launched["frames"] > 5, f"premières images reçues : {launched['frames']}", errors)
        check(launched["wsCount"] == 1, f"une seule connexion WS : {launched['wsCount']}", errors)

        ql = steps["qualityLive"]
        check(ql["status"]["pid"] == pid0, f"qualité à chaud : PID inchangé {pid0}", errors)
        check(ql["pidAliveOld"] is True, "ancien PID toujours vivant pendant le flux", errors)
        check(
            ql["status"]["settings"]["quality"] == "low"
            and ql["settingsUi"]["quality"] == "low",
            f"qualité low appliquée (serveur+UI) : {ql['status']['settings']} / {ql['settingsUi']}",
            errors,
        )
        sq = ql["adaptive"]["serverQuality"] or {}
        check(
            sq.get("mode") == "low"
            and sq.get("effective") == "low"
            and sq.get("bitrate") == 800000
            and sq.get("scale") == 0.5,
            f"état qualité serveur bas : {sq}",
            errors,
        )
        check(
            ql["framesAfter"] > ql["framesBefore"],
            f"flux continu pendant le changement qualité : {ql['framesBefore']} -> {ql['framesAfter']}",
            errors,
        )
        check(
            ql["video"]["state"] == "playing" and ql["video"]["overlayHidden"] is True,
            f"vidéo toujours en lecture : {ql['video']['state']}",
            errors,
        )
        check(ql["wsCount"] == 1, "pas de reconnexion WS lors du changement qualité", errors)
        check(
            any(
                t.get("title") == "Réglages appliqués" and "qualité Basse" in t.get("text", "")
                for t in ql["toasts"]
            ),
            f"toast réglages à chaud : {ql['toasts']}",
            errors,
        )

        sv = steps["sameValue"]
        check(sv["pid"] == pid0, f"valeur identique : PID inchangé {sv['pid']}", errors)

        ps = steps["pendingSize"]
        check(
            ps["oldPid"] == pid0
            and ps["pidAliveOld"] is True
            and ps["status"].get("pending_restart") is True
            and ps["status"]["settings"]["size"] == "1280x720"
            and ps["status"]["active_settings"]["size"] == "854x480",
            f"taille en attente sans relance : {ps['status'].get('pending_restart')} {ps['status'].get('settings')}",
            errors,
        )
        check(
            ps["pendingUi"]["pending"] is True
            and ps["pendingUi"]["buttonHidden"] is False
            and ps["pendingUi"]["textHidden"] is False
            and "1280x720" in ps["pendingUi"]["text"],
            f"bandeau/Relancer visibles : {ps['pendingUi']}",
            errors,
        )
        check(
            ps["framesAfter"] > ps["framesBefore"] and ps["video"]["state"] == "playing",
            f"flux continu pendant l'attente taille : {ps['framesBefore']} -> {ps['framesAfter']}",
            errors,
        )
        check(
            any(
                t.get("title") == "Réglages en attente"
                for t in ps.get("toasts", [])
            ),
            f"toast réglages en attente : {ps.get('toasts')}",
            errors,
        )

        rs = steps["restartSize"]
        ov = rs.get("overlay") or {}
        check(rs["oldPid"] == pid0 and rs["newPid"] != pid0, f"relance résolution : {rs['oldPid']} -> {rs['newPid']}", errors)
        check(rs["oldPidAlive"] is False, "ancien PID terminé après relance résolution", errors)
        check(rs["newPidAlive"] is True, "nouveau PID vivant après relance résolution", errors)
        check(
            ov.get("overlayHidden") is False
            and ov.get("state") in ("launching", "waiting")
            and (ov.get("state") == "launching" or "attente" in ov.get("title", "").lower()),
            f"overlay de chargement pendant la relance : {ov}",
            errors,
        )
        check(
            rs["status"]["settings"]["size"] == "1280x720"
            and rs["status"]["settings"]["fps"] == 30
            and rs["status"]["settings"]["quality"] == "low",
            f"réglages après relance taille : {rs['status']['settings']}",
            errors,
        )
        check(rs["wsCount"] == 1, "pas de reconnexion WS lors de la relance taille", errors)
        rsa = steps["restartSizeAfter"]
        check(
            rsa["video"]["state"] == "playing"
            and rsa["video"]["overlayHidden"] is True
            and rsa["frames"] > 3
            and rsa["framesLater"] > rsa["frames"],
            f"flux revenu après relance taille : {rsa['video']['state']} frames {rsa['frames']}->{rsa['framesLater']}",
            errors,
        )
        check(
            rsa["selectedPath"] == rsa["gamePath"]
            and rsa["launchUi"]["currentGame"] == "Test"
            and rsa["settingsUi"]["size"] == "1280x720",
            f"sélection et jeu conservés : {rsa['launchUi']} settings={rsa['settingsUi']}",
            errors,
        )

        pf = steps["pendingFps"]
        check(
            pf["oldPid"] == rs["newPid"]
            and pf["pidAliveOld"] is True
            and pf["status"].get("pending_restart") is True
            and pf["status"]["settings"]["fps"] == 60
            and pf["status"]["active_settings"]["fps"] == 30,
            f"FPS en attente sans relance : {pf['status'].get('pending_restart')} {pf['status'].get('settings')}",
            errors,
        )
        check(
            pf["pendingUi"]["pending"] is True and pf["pendingUi"]["buttonHidden"] is False,
            f"bouton Relancer visible pour FPS : {pf['pendingUi']}",
            errors,
        )
        rf = steps["restartFps"]
        check(
            rf["oldPid"] == rs["newPid"] and rf["newPid"] != rs["newPid"],
            f"relance FPS : {rf['oldPid']} -> {rf['newPid']}",
            errors,
        )
        check(rf["oldPidAlive"] is False, "ancien PID terminé après relance FPS", errors)
        check(rf["newPidAlive"] is True, "nouveau PID vivant après relance FPS", errors)
        check(
            rf["status"]["settings"]["fps"] == 60
            and rf["status"]["settings"]["size"] == "1280x720"
            and rf["status"]["settings"]["quality"] == "low",
            f"réglages après relance FPS : {rf['status']['settings']}",
            errors,
        )
        check(rf["wsCount"] == 1, "pas de reconnexion WS lors de la relance FPS", errors)
        rfa = steps["restartFpsAfter"]
        check(
            rfa["video"]["state"] == "playing"
            and rfa["video"]["overlayHidden"] is True
            and rfa["selectedPath"] == rfa["gamePath"]
            and rfa["launchUi"]["currentGame"] == "Test"
            and rfa["settingsUi"]["fps"] == 60,
            f"flux et sélection après relance FPS : {rfa['video']['state']} {rfa['launchUi']}",
            errors,
        )

        pm = steps["pendingMango"]
        check(
            pm["oldPid"] == rf["newPid"]
            and pm["pidAliveOld"] is True
            and pm["status"].get("pending_restart") is True
            and pm["status"]["settings"]["mangohud"] is True
            and pm["status"]["active_settings"]["mangohud"] is False,
            f"MangoHud en attente sans relance : {pm['status'].get('pending_restart')} {pm['status'].get('settings')} / actif {pm['status'].get('active_settings')}",
            errors,
        )
        check(
            pm["pendingUi"]["pending"] is True
            and pm["pendingUi"]["buttonHidden"] is False
            and pm["pendingUi"]["textHidden"] is False
            and "Stats" in pm["pendingUi"]["text"],
            f"bandeau/Relancer visibles pour MangoHud : {pm['pendingUi']}",
            errors,
        )
        check(
            pm["framesAfter"] > pm["framesBefore"] and pm["wsCount"] == rf["wsCount"]
            and any(t.get("title") == "Réglages en attente" for t in pm.get("toasts", [])),
            f"flux continu et toast attente pour MangoHud : {pm['framesBefore']} -> {pm['framesAfter']}",
            errors,
        )
        rm = steps["restartMango"]
        check(
            rm["oldPid"] == pm["oldPid"] and rm["newPid"] != pm["oldPid"],
            f"relance MangoHud : {rm['oldPid']} -> {rm['newPid']}",
            errors,
        )
        check(rm["oldPidAlive"] is False, "ancien PID terminé après relance MangoHud", errors)
        check(rm["newPidAlive"] is True, "nouveau PID vivant après relance MangoHud", errors)
        check(
            rm["status"]["settings"]["mangohud"] is True
            and rm["status"]["settings"]["fps"] == 60
            and rm["status"]["settings"]["size"] == "1280x720"
            and rm["wsCount"] == rf["wsCount"],
            f"réglages après relance MangoHud : {rm['status']['settings']}",
            errors,
        )
        rma = steps["restartMangoAfter"]
        check(
            rma["video"]["state"] == "playing"
            and rma["video"]["overlayHidden"] is True
            and rma["selectedPath"] == rma["gamePath"]
            and rma["launchUi"]["currentGame"] == "Test"
            and rma["settingsUi"]["mangohud"] is True
            and rma["pendingUi"]["pending"] is False,
            f"flux et sélection après relance MangoHud : {rma['video']['state']} {rma['launchUi']}",
            errors,
        )

        pad = steps["padAfterRestart"]
        check("1" in (pad.get("pads") or {}), f"manette toujours fonctionnelle après relances : {pad.get('pads')}", errors)

        spec = steps["spectator"]
        for label, snap in (("rejoint", spec["join"]), ("rechargé", spec["reload"])):
            check(
                snap["settings"]["fps"] == 60
                and snap["settings"]["size"] == "1280x720"
                and snap["settings"]["quality"] == "low"
                and snap["settings"]["mangohud"] is True,
                f"spectateur {label} : réglages courants {snap['settings']}",
                errors,
            )
            check(
                snap["launch"]["currentGame"] == "Test" and "En cours : Test" in snap["currentText"],
                f"spectateur {label} : jeu courant {snap['launch']} / {snap['currentText']}",
                errors,
            )

        stopped = steps["stopped"]
        check(
            stopped["status"]["running"] is False and stopped["launchUi"]["currentGame"] is None,
            f"arrêt propre : {stopped['status'].get('running')}",
            errors,
        )
        check(stopped["wsCount"] == 1, "connexion unique conservée jusqu'à l'arrêt", errors)

        srv_text = server_log.read_text(errors="replace")
        launches = [ln for ln in srv_text.splitlines() if "lancement gamescope headless" in ln]
        check(
            len(launches) == 4,
            f"exactement 4 lancements (initial + taille + FPS + MangoHud) : {len(launches)}",
            errors,
        )
        hot = [ln for ln in srv_text.splitlines() if "QUALITE: réglages:" in ln]
        check(
            any("'quality': 'low'" in ln and "pending=False" in ln for ln in hot)
            and any("'size': '1280x720'" in ln and "pending=True" in ln for ln in hot)
            and any("'fps': 60" in ln and "pending=True" in ln for ln in hot)
            and any("'mangohud': True" in ln and "pending=True" in ln for ln in hot),
            f"logs réglages (qualité chaude, attentes) : {hot}",
            errors,
        )
        check(
            srv_text.count("réglages en attente appliqués par relance") == 3,
            "3 relances explicites appliquées (taille + FPS + MangoHud)",
            errors,
        )
        check(
            "débit cible=800000" in srv_text and "échelle=0.5" in srv_text,
            "log débit cible 800000 / échelle 0.5 appliqué au sender",
            errors,
        )
        check(
            srv_text.count("processus gamescope/jeu arrêtés") >= 4,
            "anciens gamescope arrêtés à chaque relance et à l'arrêt final",
            errors,
        )
        shot = Path(c.get("shots", {}).get("afterSize", ""))
        check(shot.is_file() and shot.stat().st_size > 2000, f"capture après relance : {shot}", errors)

        summary = {
            "ok": not errors,
            "errors": errors,
            "page_errors": c.get("pageErrors", []),
            "launch_count": len(launches),
            "hot_settings_logs": hot,
            "pids": {"initial": pid0, "size": rs["newPid"], "fps": rf["newPid"], "mangohud": rm["newPid"]},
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
