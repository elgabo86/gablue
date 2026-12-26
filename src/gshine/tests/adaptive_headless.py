#!/usr/bin/python3
"""Preuve headless TK-17 : qualité Auto, adaptation et application serveur.

Démarre un serveur Gshine avec `tests/fake_game.py`, pilote
`tests/adaptive_headless.mjs` (Playwright, stats réseau simulées via les hooks
du contrôleur), vérifie les messages WS `adaptive`, les logs serveur QUALITE,
la continuité vidéo/manette et l'arrêt propre.

Usage : .venv/bin/python tests/adaptive_headless.py [--json-out fichier]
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

    tmp = Path(tempfile.mkdtemp(prefix="gshine-adaptive-", dir=str(Path.home() / ".cache/opencode")))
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
    # Tester le client web du dépôt (sinon find_web_dir prend la copie
    # installée /usr/share/gshine/web, prioritaire).
    env["GSHINE_WEB_DIR"] = str(ROOT / "web")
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
            print("adaptive: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["ADAPTIVE_SCREENSHOT_DIR"] = str(Path.home() / ".cache/opencode")
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "adaptive_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=180,
        )
        if r.returncode != 0:
            print("adaptive: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-4000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("ADAPTIVE_JSON ")), None)
        if line is None:
            print("adaptive: sortie client illisible", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("ADAPTIVE_JSON ") :])
        steps = c["steps"]
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)

        init = steps["initial"]
        check(init["select"] == "medium", "défaut fixe Moyenne conservé", errors)
        check(init["settings"]["quality"] == "medium", "currentSettings medium par défaut", errors)
        check(init["adaptive"]["uiHidden"] is True, "cran effectif caché en mode fixe", errors)
        check(init["adaptive"]["activeQualityMode"] is None, "contrôleur inactif hors auto", errors)

        sel = steps["autoSelected"]
        check(sel["select"] == "auto", "option Auto sélectionnable", errors)
        check(sel["settings"]["quality"] == "auto", "currentSettings quality=auto", errors)
        check(sel["adaptive"]["uiHidden"] is False, "cran effectif Affiché en Auto", errors)
        check(
            "Auto : Moyenne" in sel["adaptive"]["uiText"] and "2,5 Mbit/s" in sel["adaptive"]["uiText"],
            f"affichage effectif initial : {sel['adaptive']['uiText']}",
            errors,
        )

        run = steps["autoRunning"]
        ctrl = run["adaptive"]["controller"]
        check(run["adaptive"]["activeQualityMode"] == "auto", "mode auto actif au lancement", errors)
        # Le contrôleur vit en temps réel : la montée peut avoir déjà commencé
        # (2,5 → ~2,675 Mbit/s après ~1 s stable) avant l'échantillonnage.
        check(
            2500000 <= ctrl["bitrate"] < 6000000 and ctrl["effective"] == "medium",
            f"contrôleur départ medium : {ctrl['bitrate']} {ctrl['effective']}",
            errors,
        )
        check("Auto : Moyenne" in run["adaptive"]["uiText"], f"UI auto en cours : {run['adaptive']['uiText']}", errors)
        check(c["statusAuto"]["running"] is True, "jeu lancé", errors)
        check(c["statusAuto"]["settings"]["quality"] == "auto", "/api/status quality=auto", errors)
        server_quality = run["adaptive"].get("serverQuality") or {}
        check(
            2500000 <= (server_quality.get("bitrate") or 0) < 6000000
            and server_quality.get("scale") == 0.75
            and server_quality.get("effective") == "medium",
            f"acquittement serveur initial : {server_quality}",
            errors,
        )
        launch_log = steps["afterUp"]["launchLog"]
        check(
            len(launch_log) == 1 and launch_log[0].get("quality") == "auto",
            f"launch WS transmet quality=auto : {launch_log}",
            errors,
        )

        down = steps["down"]["steps"]
        early = [s for s in down if s["changed"]]
        check(
            all(not s["changed"] for s in down if s["t"] < 2000),
            "aucune baisse avant ~2 s de congestion",
            errors,
        )
        check(
            len(early) == 2
            and early[0]["t"] == 2000
            and early[0]["bitrate"] == 1750000
            and early[0]["effective"] == "medium"
            and early[1]["t"] == 4000
            and early[1]["bitrate"] == 1225000
            and early[1]["effective"] == "low",
            f"baisses ×0,7 à 2 s puis 4 s : {early}",
            errors,
        )
        after_down = steps["afterDown"]
        ad = after_down["adaptive"]
        check(
            ad["controller"]["bitrate"] == 1225000 and ad["controller"]["effective"] == "low",
            f"état contrôleur après congestion : {ad['controller']['bitrate']} {ad['controller']['effective']}",
            errors,
        )
        check(
            "Auto : Basse" in ad["uiText"] and "1,2 Mbit/s" in ad["uiText"],
            f"UI effective après baisse : {ad['uiText']}",
            errors,
        )
        down_msgs = [m for m in after_down["adaptiveLog"] if m.get("direction") == "down"]
        check(
            [m.get("bitrate") for m in down_msgs] == [1750000, 1225000]
            and all(m.get("mode") == "auto" for m in down_msgs),
            f"messages WS adaptive down : {down_msgs}",
            errors,
        )
        srv_q = ad.get("serverQuality") or {}
        check(
            srv_q.get("bitrate") == 1225000
            and srv_q.get("scale") == 0.5
            and srv_q.get("effective") == "low",
            f"serveur a appliqué le cran bas : {srv_q}",
            errors,
        )

        va = steps["videoAlive"]
        check(va["after"] > va["before"], f"vidéo toujours vivante après adaptation : {va}", errors)
        pads = c.get("padStatus", {}).get("pads", {})
        check("1" in pads, f"manette virtuelle toujours fonctionnelle : {pads}", errors)

        up = steps["up"]
        changes = up["changes"]
        check(len(changes) >= 3, f"hausses progressives : {len(changes)}", errors)
        check(
            all(ch["direction"] == "up" for ch in changes),
            "récupération uniquement en hausse",
            errors,
        )
        check(
            all(
                changes[i]["t"] - changes[i - 1]["t"] >= 1000
                for i in range(1, len(changes))
            ),
            f"au plus un changement par seconde : {[ch['t'] for ch in changes]}",
            errors,
        )
        check(
            all(
                changes[i]["bitrate"] > changes[i - 1]["bitrate"]
                for i in range(1, len(changes))
            ),
            "débit strictement croissant en récupération",
            errors,
        )
        check(
            all(ch["bitrate"] <= 16000000 for ch in changes),
            "jamais au-dessus du cran max (16 Mbit/s)",
            errors,
        )
        check(
            up["adaptive"]["controller"]["bitrate"] == 16000000
            and up["adaptive"]["controller"]["effective"] == "veryhigh",
            f"plafond max atteint : {up['adaptive']['controller']['bitrate']} {up['adaptive']['controller']['effective']}",
            errors,
        )
        after_up = steps["afterUp"]
        up_msgs = [m for m in after_up["adaptiveLog"] if m.get("direction") == "up"]
        check(len(up_msgs) == len(changes), f"messages WS adaptive up : {len(up_msgs)}/{len(changes)}", errors)
        srv_up = after_up["adaptive"].get("serverQuality") or {}
        check(
            srv_up.get("bitrate") == 16000000
            and srv_up.get("scale") == 1.0
            and srv_up.get("effective") == "veryhigh",
            f"serveur au cran haut : {srv_up}",
            errors,
        )

        srv_text = server_log.read_text(errors="replace")
        check("quality': 'auto'" in srv_text or '"quality": "auto"' in srv_text or "quality=auto" in srv_text or "'quality': 'auto'" in srv_text, "serveur lance avec quality=auto", errors)
        check(
            "QUALITE" in srv_text
            and "débit=1750000" in srv_text
            and "échelle=0.75" in srv_text
            and "débit=1225000" in srv_text
            and "échelle=0.5" in srv_text
            and "débit=16000000" in srv_text
            and "échelle=1 " in srv_text,
            "logs serveur QUALITE avec débits/échelles attendus",
            errors,
        )
        check(
            "spectateur" in srv_text and "cran=low" in srv_text and "cran=veryhigh" in srv_text,
            "application par session tracée",
            errors,
        )
        stopped = steps["stopped"]
        check(stopped["launch"]["currentGame"] is None, "jeu arrêté proprement", errors)
        check(c["statusStopped"]["running"] is False, "serveur running=false après arrêt", errors)
        check(stopped["adaptive"]["activeQualityMode"] is None, "contrôleur arrêté avec le jeu", errors)
        check("processus gamescope/jeu arrêtés" in srv_text, "nettoyage gamescope tracé", errors)
        shot = Path(c.get("shots", {}).get("auto", ""))
        check(shot.is_file() and shot.stat().st_size > 2000, f"capture auto : {shot}", errors)

        summary = {
            "ok": not errors,
            "errors": errors,
            "page_errors": c.get("pageErrors", []),
            "down_changes": early,
            "up_changes": changes,
            "server_log_quality": [
                ln for ln in srv_text.splitlines() if "QUALITE" in ln
            ],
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
