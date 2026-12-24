#!/usr/bin/python3
"""Preuve headless TK-34 : bascule WS+WebCodecs sans image figée.

Serveur Gshine en transport WS (deux jeux .lgp Alpha/Beta, fake_game),
client Playwright `tests/replace_ws_headless.mjs` : Alpha tourne, clic
Remplacer Beta -> canvas immédiatement noir + overlay opaque pendant la
bascule, Beta n'apparaît qu'à sa première frame, puis échec de remplacement
(chemin invalide) qui reprend Beta sans changer de PID.

Usage : .venv/bin/python tests/replace_ws_headless.py [--json-out fichier]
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


def canvas_black(snap: dict) -> bool:
    v = snap.get("video") or {}
    return (
        v.get("canvasNonBlack") == 0
        and v.get("frames") == 0
        and v.get("wsSuppressed") is True
        and v.get("replaceSurfaceCleared") is True
        and v.get("overlayHidden") is False
        and (snap.get("overlay") or {}).get("hidden") is False
    )


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--json-out")
    args = ap.parse_args()

    tmp = Path(tempfile.mkdtemp(prefix="gshine-replace-ws-", dir=str(Path.home() / ".cache/opencode")))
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
            "--transport",
            "ws",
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
            print("replace_ws: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["REPLACE_WS_SHOT_DIR"] = str(
            os.environ.get("REPLACE_WS_SHOT_DIR", str(Path.home() / ".cache/opencode"))
        )
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "replace_ws_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=180,
        )
        if r.returncode != 0:
            print("replace_ws: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-4000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("REPLACE_WS_JSON ")), None)
        if line is None:
            print("replace_ws: sortie client illisible", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("REPLACE_WS_JSON ") :])
        if args.json_out:
            Path(args.json_out).write_text(
                json.dumps(c, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
            )
        steps = c.get("steps", {})
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)

        alpha = steps.get("alpha") or {}
        sa = alpha.get("snap") or {}
        va = sa.get("video") or {}
        check(
            (alpha.get("status") or {}).get("game", {}).get("name") == "Alpha"
            and (alpha.get("status") or {}).get("running") is True,
            f"Alpha lancé : {alpha.get('status', {}).get('game')}",
            errors,
        )
        check(
            va.get("state") == "playing"
            and va.get("overlayHidden") is True
            and (va.get("frames") or 0) > 5
            and (va.get("canvasNonBlack") or 0) > 50
            and (sa.get("transport") or {}).get("mode") == "ws",
            f"Alpha WS visible avant bascule : frames={va.get('frames')} nonNoir={va.get('canvasNonBlack')}",
            errors,
        )

        tr = steps.get("transition") or {}
        rac = tr.get("rightAfterClick") or {}
        during = tr.get("during") or {}
        check(
            canvas_black(rac),
            f"dès le clic Remplacer : canvas noir + overlay + frames 0 : {rac.get('video')} overlay={rac.get('overlay')}",
            errors,
        )
        check(
            (rac.get("overlay") or {}).get("state") in ("launching", "waiting")
            and "Lancement de Beta" in (rac.get("overlay") or {}).get("title", "")
            and "Fermeture du jeu en cours" in (rac.get("overlay") or {}).get("detail", ""),
            f"overlay de bascule opaque : {rac.get('overlay')}",
            errors,
        )
        check(
            (rac.get("overlay") or {}).get("background") in ("rgb(0, 0, 0)", "black"),
            f"fond overlay opaque noir : {(rac.get('overlay') or {}).get('background')}",
            errors,
        )
        check(
            canvas_black(during) and (during.get("launch") or {}).get("launchInProgress") is True,
            f"pendant starting/replace : surface toujours noire et overlay visible : {during.get('video')}",
            errors,
        )

        beta = steps.get("beta") or {}
        sb = beta.get("snap") or {}
        vb = sb.get("video") or {}
        check(
            (beta.get("status") or {}).get("game", {}).get("name") == "Beta"
            and (beta.get("status") or {}).get("pid")
            and (alpha.get("status") or {}).get("pid") != (beta.get("status") or {}).get("pid")
            and beta.get("oldPidAlive") is False,
            f"Beta remplace Alpha : {(alpha.get('status') or {}).get('pid')} -> {(beta.get('status') or {}).get('pid')}",
            errors,
        )
        check(
            vb.get("state") == "playing"
            and vb.get("overlayHidden") is True
            and vb.get("replaceSurfaceCleared") is False
            and vb.get("wsSuppressed") is False
            and (vb.get("frames") or 0) > 3
            and (vb.get("canvasNonBlack") or 0) > 50
            and (beta.get("status") or {}).get("game", {}).get("name") == "Beta",
            f"Beta visible après sa première frame : frames={vb.get('frames')} nonNoir={vb.get('canvasNonBlack')} state={vb.get('state')}",
            errors,
        )
        check(
            beta.get("wsCount") == 1
            and any(m.get("state") == "starting" and m.get("replace") for m in beta.get("wsGame") or [])
            and any(m.get("state") == "running" and m.get("replace") for m in beta.get("wsGame") or [])
            and not any(m.get("state") == "stopped" for m in beta.get("wsGame") or []),
            f"même WS, événements starting/running replace sans stopped : {[(m.get('state'), bool(m.get('replace'))) for m in beta.get('wsGame') or []]}",
            errors,
        )

        fail = steps.get("failure") or {}
        fs = fail.get("failureStart") or {}
        fr = fail.get("failureRecovered") or {}
        vf = fr.get("video") or {}
        check(
            fail.get("samePid") is True
            and (fail.get("status") or {}).get("game", {}).get("name") == "Beta",
            f"échec invalide : ancien PID Beta conservé : {fail.get('status', {}).get('pid')}",
            errors,
        )
        check(
            vf.get("state") == "playing"
            and vf.get("overlayHidden") is True
            and vf.get("replaceSurfaceCleared") is False
            and vf.get("wsSuppressed") is False
            and (vf.get("frames") or 0) > (fail.get("frames0") or 0)
            and (vf.get("canvasNonBlack") or 0) > 50,
            f"échec invalide : flux Beta repris et animé : frames {fail.get('frames0')} -> {vf.get('frames')} nonNoir={vf.get('canvasNonBlack')}",
            errors,
        )
        check(
            fail.get("wsCount") == 1,
            "pas de reconnexion WS après échec",
            errors,
        )
        check(
            (fs.get("video") or {}).get("replaceSurfaceCleared") is True
            or (fs.get("overlay") or {}).get("hidden") is False,
            f"surface vidée dès la demande de remplacement invalide : {fs.get('video')}",
            errors,
        )

        stopped = steps.get("stopped") or {}
        check(
            (stopped.get("status") or {}).get("running") is False and stopped.get("wsCount") == 1,
            "arrêt propre final",
            errors,
        )
        for key in ("alpha", "transition", "beta"):
            shot = Path((c.get("shots") or {}).get(key, ""))
            check(shot.is_file() and shot.stat().st_size > 2000, f"capture {key} : {shot}", errors)

        summary = {
            "ok": not errors,
            "errors": errors,
            "page_errors": c.get("pageErrors", []),
            "alpha_pid": (alpha.get("status") or {}).get("pid"),
            "beta_pid": (beta.get("status") or {}).get("pid"),
            "transition_canvas_non_black": (during.get("video") or {}).get("canvasNonBlack"),
            "beta_frames": vb.get("frames"),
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
