#!/usr/bin/python3
"""Preuve headless TK-19 : notifications toast animées et événements clés.

Démarre un serveur Gshine avec `tests/fake_game.py`, pilote
`tests/notifications_headless.mjs` (Playwright) et vérifie le rendu, les
animations, l'échappement, l'empilement max 3, l'auto-effacement, le clic,
`prefers-reduced-motion` et les notifications des événements réels.

Usage : .venv/bin/python tests/notifications_headless.py [--json-out fichier]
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

    tmp = Path(tempfile.mkdtemp(prefix="gshine-notify-", dir=str(Path.home() / ".cache/opencode")))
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
            print("notifications: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["NOTIFY_SCREENSHOT_DIR"] = str(Path.home() / ".cache/opencode")
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "notifications_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=180,
        )
        if r.returncode != 0:
            print("notifications: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-4000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("NOTIFY_JSON ")), None)
        if line is None:
            print("notifications: sortie client illisible", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("NOTIFY_JSON ") :])
        steps = c["steps"]
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)

        cont = steps["container"]
        check(cont["exists"] is True, "conteneur #toasts présent", errors)
        check(cont["ariaLive"] == "polite", "conteneur aria-live=polite", errors)
        check(cont["position"] == "fixed", f"toasts en surimpression fixed : {cont['position']}", errors)
        check(cont["pointerEvents"] == "none", "conteneur ne bloque pas la page", errors)
        check(cont["state"]["count"] == 0, "aucune notification au départ", errors)
        check(cont["state"]["max"] == 3, "empilement max 3 exposé", errors)

        esc = steps["escaped"]
        check(esc["domText"] == '<b>inject</b> & "x"', f"texte échappé (textContent) : {esc['domText']!r}", errors)
        check(esc["domTitle"] == "Essai <i>titre</i>", f"titre échappé : {esc['domTitle']!r}", errors)
        check(not esc["hasBoldElement"] and not esc["hasItalicElement"], "aucun balisage HTML injecté", errors)
        check(esc["role"] == "status", "toast role=status", errors)
        check("toastIn" in (esc["animationName"] or ""), f"animation d'entrée : {esc['animationName']}", errors)
        check(esc["state"]["count"] == 1, "notification affichée", errors)
        check(esc["state"]["items"][0]["kind"] == "info", "kind info conservé", errors)

        after_auto = steps["afterAutoDismiss"]
        check(after_auto["state"]["count"] == 0 and after_auto["domCount"] == 0, "auto-effacement après quelques secondes", errors)

        leaving = steps["leaving"]
        check(leaving["hasLeavingClass"] is True, "classe toast-leaving au clic", errors)
        check("toastOut" in (leaving["animationName"] or ""), f"animation de sortie : {leaving['animationName']}", errors)
        after_click = steps["afterClickDismiss"]
        check(after_click["state"]["count"] == 0 and after_click["domCount"] == 0, "notification retirée du DOM après sortie", errors)

        stack = steps["stack"]
        titles = [it["title"] for it in stack["state"]["items"]]
        check(stack["state"]["count"] == 3 and stack["domCount"] == 3, "3 notifications maximum", errors)
        check(titles == ["Titre 1", "Titre 2", "Titre 3"], f"la plus ancienne est évincée : {titles}", errors)
        kinds = [it["kind"] for it in stack["state"]["items"]]
        check(kinds == ["warning", "error", "info"], f"kinds des toasts empilés : {kinds}", errors)

        rm = steps["reducedMotion"]
        check(rm["animationName"] == "none", f"prefers-reduced-motion sans animation : {rm['animationName']}", errors)

        launch = steps["launchToast"]
        check(launch["item"] is not None, "toast Jeu lancé affiché", errors)
        if launch["item"]:
            check(launch["item"]["kind"] == "success", "toast Jeu lancé en success", errors)
            check("fps" in launch["item"]["text"] and "qualité" in launch["item"]["text"], f"détails du lancement : {launch['item']['text']}", errors)
        check("toastIn" in (launch["animationName"] or ""), "toast de lancement animé", errors)
        check(launch["role"] == "status", "toast de lancement accessible role=status", errors)

        ref = steps["refusal"]
        check(ref["item"] is not None, "toast Erreur de lancement affiché", errors)
        if ref["item"]:
            check(ref["item"]["kind"] == "error", "erreur de lancement en kind error", errors)
            check("jeu absent" in ref["item"]["text"], f"message d'erreur complet : {ref['item']['text']}", errors)

        reorder = steps["reorder"]
        check(reorder["order"] == [1, 0], f"manettes permutées : {reorder['order']}", errors)
        reorder_titles = [it["title"] for it in reorder["state"]["items"]]
        check("Manettes réordonnées" in reorder_titles, f"toast de permutation : {reorder_titles}", errors)
        if "Manettes réordonnées" in reorder_titles:
            item = next(it for it in reorder["state"]["items"] if it["title"] == "Manettes réordonnées")
            check("Joueur 2" in item["text"], f"texte permutation : {item['text']}", errors)

        off_titles = [it["title"] for it in steps["rumbleOff"]["items"]]
        check("Vibration désactivée" in off_titles, f"toast vibration désactivée : {off_titles}", errors)

        stop_titles = [it["title"] for it in steps["stopToast"]["items"]]
        check("Jeu arrêté" in stop_titles, f"toast Jeu arrêté : {stop_titles}", errors)
        if "Jeu arrêté" in stop_titles:
            stop_item = next(it for it in steps["stopToast"]["items"] if it["title"] == "Jeu arrêté")
            check(stop_item["kind"] == "info" and "Test" in stop_item["text"], f"détails arrêt : {stop_item}", errors)
        check(c.get("statusStopped", {}).get("running") is False, "serveur arrêté proprement", errors)
        shot = Path(c.get("shots", {}).get("launch", ""))
        check(shot.is_file() and shot.stat().st_size > 2000, f"capture toast : {shot}", errors)

        summary = {
            "ok": not errors,
            "errors": errors,
            "page_errors": c.get("pageErrors", []),
            "stack_titles": titles,
            "launch": launch.get("item"),
            "refusal": ref.get("item"),
            "reorder": reorder.get("state", {}).get("items"),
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
