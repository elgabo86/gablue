#!/usr/bin/python3
"""Preuve headless TK-12 : sélection → lancement par ligne → Arrêter → relance.

Démarre un serveur Gshine sur un port libre avec un faux jeu `.lgp` dans une
config glauncher temporaire (commande remplacée par `sleep 30` via
GSHINE_TEST_LAUNCH_CMD), pilote `tests/launch_headless.mjs` (Playwright) puis
vérifie les états UI/serveur.

Usage : .venv/bin/python tests/launch_headless.py [--json-out fichier]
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

    tmp = Path(tempfile.mkdtemp(prefix="gshine-launch-", dir=str(Path.home() / ".cache/opencode")))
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
    env["GSHINE_TEST_LAUNCH_CMD"] = "/bin/sleep 30"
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
            print("launch: serveur non prêt", file=sys.stderr)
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
            ["node", str(ROOT / "tests" / "launch_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=120,
        )
        if r.returncode != 0:
            print("launch: échec client", file=sys.stderr)
            print(r.stdout[-3000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-3000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("LAUNCH_JSON ")), None)
        if line is None:
            print("launch: sortie client illisible", file=sys.stderr)
            print(r.stdout[-3000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("LAUNCH_JSON ") :])
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)

        init = c["initial"]
        check(init["launchButtons"] == 1, f"un seul bouton Lancer dans la page : {init['launchButtons']}", errors)
        check(init["rowButtons"] == 1, "bouton d'action dans la ligne de jeu", errors)
        check(init["ui"]["selected"] is None, "aucun jeu sélectionné au départ", errors)
        check(init["ui"]["launchDisabled"] is True, "bouton Lancer désactivé sans sélection", errors)

        sel = c["afterSelect"]
        check(sel["ui"]["selected"] is not None, "clic sur une ligne sélectionne le jeu", errors)
        check(sel["selectedRows"] == 1, "ligne sélectionnée surlignée", errors)
        check("Test" in sel["ui"]["selectedText"], f"jeu sélectionné affiché : {sel['ui']['selectedText']}", errors)
        check(sel["ui"]["launchDisabled"] is False, "bouton Lancer activé après sélection", errors)

        run1 = c["running1"]
        run2 = c["running2"]
        check(run1["status"].get("running") is True, "jeu lancé après clic Lancer", errors)
        check(run1["ui"]["currentGame"] is not None, "jeu en cours affiché dans l'UI", errors)
        check(
            run1["ui"]["launchDisabled"] is False
            and run1["ui"].get("launchLabel") == "Arrêter"
            and run1["ui"].get("launchAction") == "stop"
            and run1["ui"].get("launchDatasetAction") == "stop",
            f"bouton principal devient « Arrêter » pour le jeu en cours : {run1['ui']}",
            errors,
        )
        check("Test" in run1["ui"]["currentText"], f"libellé jeu en cours : {run1['ui']['currentText']}", errors)
        check(
            isinstance(run1["status"].get("started_at"), (int, float)),
            f"serveur expose started_at : {run1['status'].get('started_at')}",
            errors,
        )
        check(
            isinstance(run1["ui"].get("gameStartedAtMs"), (int, float)),
            "UI mémorise l'heure de lancement",
            errors,
        )
        check(
            run1["ui"].get("elapsedSeconds") is not None and "·" in run1["ui"]["currentText"],
            f"temps écoulé affiché : {run1['ui']['currentText']}",
            errors,
        )
        later1 = c["running1Later"]["ui"]
        check(
            later1.get("elapsedSeconds", 0) >= run1["ui"]["elapsedSeconds"] + 1,
            f"temps écoulé qui avance : {run1['ui']['elapsedSeconds']} → {later1.get('elapsedSeconds')}s",
            errors,
        )

        rep = c["afterReplace"]
        check(
            rep["status"]["pid"] != run1["status"]["pid"]
            and rep["oldPid"] == run1["status"]["pid"]
            and rep["oldPidAlive"] is False
            and rep["newPidAlive"] is True,
            f"relance directe sans Arrêter remplace le run : {rep['oldPid']} -> {rep['status']['pid']}",
            errors,
        )
        check(
            rep["ui"]["currentGame"] is not None
            and rep["ui"].get("launchLabel") == "Arrêter"
            and rep["ui"].get("launchAction") == "stop",
            f"jeu courant conservé et bouton en Arrêter après remplacement : {rep['ui']}",
            errors,
        )

        st1 = c["stopped1"]
        check(st1["status"].get("running") is False, "Arrêter stoppe le jeu", errors)
        check(st1["ui"]["currentGame"] is None, "plus de jeu en cours après Arrêter", errors)
        check(st1["status"].get("started_at") is None, "started_at remis à zéro après Arrêter", errors)
        check(st1["ui"].get("elapsedSeconds") is None, "temps écoulé effacé après Arrêter", errors)
        check(st1["ui"]["selected"] == run1["ui"]["selected"], "sélection conservée après Arrêter", errors)
        check(
            st1["ui"]["launchDisabled"] is False
            and st1["ui"].get("launchLabel") == "Lancer"
            and st1["ui"].get("launchAction") == "launch",
            f"bouton principal revient à « Lancer » après Arrêter : {st1['ui']}",
            errors,
        )

        check(run2["status"].get("running") is True, "relance après Arrêter", errors)
        check(
            run2["ui"].get("launchLabel") == "Arrêter",
            f"bouton principal de nouveau « Arrêter » au 2e lancement : {run2['ui']}",
            errors,
        )
        check(run2["status"].get("pid") != run1["status"].get("pid"), "nouveau run après relance", errors)
        st2 = c["stopped2"]
        check(st2["status"].get("running") is False, "second arrêt OK", errors)
        check(
            st2["ui"]["currentGame"] is None
            and st2["ui"].get("launchLabel") == "Lancer"
            and st2["ui"].get("launchAction") == "launch",
            f"clic sur le bouton « Arrêter » du jeu en cours stoppe et rend « Lancer » : {st2['ui']}",
            errors,
        )

        server_text = server_log.read_text(errors="replace")
        check(
            server_text.count("lancement navigateur OK") == 3,
            "3 lancements navigateur côté serveur (initial, remplacement, relance)",
            errors,
        )
        summary = {
            "ok": not errors,
            "errors": errors,
            "page_errors": c.get("pageErrors", []),
            "launch_buttons": init["launchButtons"],
            "row_buttons": init["rowButtons"],
            "selected_text": sel["ui"]["selectedText"],
            "running_text": run1["ui"]["currentText"],
            "pid_run1": run1["status"].get("pid"),
            "pid_replace": rep["status"].get("pid"),
            "pid_run2": run2["status"].get("pid"),
            "states": {
                "initial_disabled": init["ui"]["launchDisabled"],
                "selected_enabled": not sel["ui"]["launchDisabled"],
                "running_enabled": not run1["ui"]["launchDisabled"],
                "stopped_enabled": not st1["ui"]["launchDisabled"],
            },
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
