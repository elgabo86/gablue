#!/usr/bin/python3
"""Preuve headless TK-13 : panneaux repliables, vidéo qui s'ajuste, captures.

Démarre un serveur Gshine sur un port libre (config glauncher vide), pilote
`tests/ui_headless.mjs` (Playwright), vérifie les états/tailles et produit des
captures de contrôle dans ~/.cache/opencode/tk13-ui-*.png.

Usage : .venv/bin/python tests/ui_headless.py [--json-out fichier]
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

    tmp = Path(tempfile.mkdtemp(prefix="gshine-ui-", dir=str(Path.home() / ".cache/opencode")))
    cfg = tmp / "cfg" / "glauncher"
    cfg.mkdir(parents=True)
    (cfg / "config.toml").write_text("game_dirs = []\nscan_disks = false\n", encoding="utf-8")
    server_log = tmp / "server.log"
    port = free_port()
    py = ROOT / ".venv" / "bin" / "python"
    if not py.exists():
        py = Path(sys.executable)
    env = dict(os.environ)
    env["GSHINE_NO_TUNNEL"] = "1"
    env["XDG_CONFIG_HOME"] = str(tmp / "cfg")
    env["XDG_CACHE_HOME"] = str(tmp / "cache")
    logf = open(server_log, "w", encoding="utf-8")
    proc = subprocess.Popen(
        [
            str(py),
            str(ROOT / "server.py"),
            "--size",
            "960x540",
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
            print("ui: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["UI_SCREENSHOT_DIR"] = os.environ.get(
            "UI_SCREENSHOT_DIR", str(Path.home() / ".cache/opencode")
        )
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "ui_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=90,
        )
        if r.returncode != 0:
            print("ui: échec client", file=sys.stderr)
            print(r.stdout[-3000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("UI_JSON ")), None)
        if line is None:
            print("ui: sortie client illisible", file=sys.stderr)
            print(r.stdout[-3000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("UI_JSON ") :])
        steps = c["steps"]
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)

        init = steps["initial"]
        check(init["state"]["gamesOpen"] is True, "liste des jeux ouverte au départ", errors)
        check(init["state"]["chatOpen"] is False, "chat fermé au départ", errors)
        check(init["gamesPanelWidth"] >= 250, f"panneau jeux visible ({init['gamesPanelWidth']}px)", errors)
        vf = steps.get("videoFocus") or {}
        check(
            vf.get("focused") is True and vf.get("outlineStyle") == "none",
            f"TK-70 : aucun cadre de focus autour de la vidéo : {vf}",
            errors,
        )
        # TK-44 : PC sans barre d'en-tête horizontale, menu vertical à gauche
        # au-dessus de la liste des jeux, vidéo à droite.
        hdr = init["headerRect"]
        gr = init["gamesRect"]
        mr = init["mainRect"]
        check(
            hdr["x"] == 0 and hdr["y"] == 0 and gr["x"] == 0 and hdr["h"] > 120,
            f"PC : menu vertical à gauche en haut (header {hdr}, jeux {gr})",
            errors,
        )
        check(
            abs(hdr["w"] - gr["w"]) <= 2 and abs(gr["y"] - (hdr["y"] + hdr["h"])) <= 2,
            f"PC : menu au-dessus de la liste des jeux dans la même colonne ({hdr} / {gr})",
            errors,
        )
        check(
            init["headerDirection"] == "column" and mr["x"] >= hdr["w"] - 2,
            f"PC : en-tête en colonne et vidéo à droite (direction={init['headerDirection']}, main={mr})",
            errors,
        )
        check(
            init["logoutExists"] is False and init["statusVisible"] is False,
            f"TK-59 : bouton Déconnexion et ligne de statut retirés (logout={init['logoutExists']}, statusVisible={init['statusVisible']})",
            errors,
        )
        w_open = init["videoWidth"]

        gh = steps["gamesHidden"]
        check(gh["state"]["gamesOpen"] is False, "bouton Jeux masque la liste", errors)
        check(gh["state"]["gamesBtnExpanded"] == "false", "aria-expanded=false sur le bouton Jeux", errors)
        check(gh["gamesPanelWidth"] == 0, "panneau jeux masqué (largeur 0)", errors)
        check(
            gh["headerRect"]["w"] >= 290 and gh["headerRect"]["h"] > 120 and gh["toggleVisible"],
            f"TK-61 : liste refermée en sous-menu, le menu gauche reste visible ({gh['headerRect']}, toggle={gh['toggleRect']})",
            errors,
        )

        rh = steps["reloadedHidden"]
        check(rh["state"]["gamesOpen"] is False, "état liste masquée conservé au rechargement", errors)
        check(
            abs(rh["videoWidth"] - gh["videoWidth"]) <= 4 and rh["toggleVisible"],
            f"rechargement liste refermée : menu gauche et bouton toujours accessibles ({rh['toggleRect']})",
            errors,
        )

        gs = steps["gamesShown"]
        check(gs["state"]["gamesOpen"] is True, "bouton Jeux réaffiche la liste", errors)
        check(gs["videoWidth"] <= w_open + 4, f"vidéo revenue à largeur initiale ({gs['videoWidth']}px)", errors)

        co = steps["chatOpen"]
        check(co["state"]["chatOpen"] is True, "bouton Chat ouvre le panneau", errors)
        check(co["state"]["chatBtnExpanded"] == "true", "aria-expanded=true sur le bouton Chat", errors)
        check(co["chatPanelWidth"] >= 250, f"panneau chat visible ({co['chatPanelWidth']}px)", errors)
        check(
            co["state"]["gamesOpen"] is False and abs(co["videoWidth"] - gs["videoWidth"]) <= 4,
            f"chat comme sous-menu gauche : prend la colonne des sous-menus, referme la liste des jeux, vidéo inchangée : {gs['videoWidth']} → {co['videoWidth']}px",
            errors,
        )

        cc = steps["chatClosed"]
        check(cc["state"]["chatOpen"] is False, "croix ferme le chat", errors)
        check(abs(cc["videoWidth"] - co["videoWidth"]) <= 4, "vidéo stable à la fermeture du sous-menu chat (colonne gauche conservée)", errors)

        cp = steps["chatPersisted"]
        check(cp["state"]["chatOpen"] is True, "état chat ouvert conservé au rechargement", errors)
        check(steps["chatFinalClosed"]["state"]["chatOpen"] is False, "chat refermé via bouton Chat", errors)

        bf = steps.get("beforeFullscreen") or {}
        check(
            bf.get("state", {}).get("chatOpen") is True
            and bf.get("state", {}).get("gamesOpen") is False,
            "avant plein écran : chat ouvert comme sous-menu (liste des jeux refermée)",
            errors,
        )
        fs_step = steps.get("fullscreen") or {}
        fstate = fs_step.get("state") or {}
        fsinfo = fs_step.get("fs") or {}
        vp = fs_step.get("viewport") or {}
        check(fstate.get("fullscreenMode") is True, "fullscreen : mode plein écran actif", errors)
        check(
            fsinfo.get("header", {}).get("visible") is False
            and fsinfo.get("header", {}).get("display") == "none",
            f"fullscreen : en-tête masqué : {fsinfo.get('header')}",
            errors,
        )
        for name in ("gamesPanel", "chatPanel", "touchPad", "toasts"):
            info = fsinfo.get(name) or {}
            check(
                info.get("visible") is False and info.get("display") == "none",
                f"fullscreen : {name} masqué : {info}",
                errors,
            )
        check(
            fsinfo.get("main", {}).get("width") == vp.get("w")
            and fsinfo.get("main", {}).get("height") == vp.get("h")
            and fsinfo.get("videoWrap", {}).get("width") == vp.get("w")
            and fsinfo.get("videoWrap", {}).get("height") == vp.get("h"),
            f"fullscreen : flux plein viewport {vp} main={fsinfo.get('main')} wrap={fsinfo.get('videoWrap')}",
            errors,
        )
        fexit = steps.get("fullscreenExit") or {}
        fe_state = fexit.get("state") or {}
        fe_fs = fexit.get("fs") or {}
        check(
            fe_state.get("fullscreenMode") is False and fe_fs.get("active") is False,
            "sortie plein écran (Échap) : mode désactivé",
            errors,
        )
        check(
            fe_fs.get("header", {}).get("visible") is True
            and fe_state.get("gamesOpen") is False
            and fe_state.get("chatOpen") is True
            and (fexit.get("snapshot") or {}).get("gamesPanelWidth", 0) == 0
            and (fexit.get("snapshot") or {}).get("chatPanelWidth", 0) >= 250,
            f"sortie plein écran : en-tête et panneaux restaurés {fe_state}",
            errors,
        )
        check(
            fsinfo.get("fullscreenElement") in ("HTML", None),
            f"fullscreen : API Fullscreen utilisée ou repli visuel ({fsinfo.get('fullscreenElement')})",
            errors,
        )

        fmr = steps.get("fullscreenMenuReveal") or {}
        fmri = fmr.get("fs") or {}
        check(
            fmr.get("headerVisible") is True
            and fmr.get("gamesVisible") is False
            and fmri.get("menuRevealed") is True
            and fmri.get("active") is True
            and fmr.get("animationName") == "fsMenuIn"
            and fmr.get("animationDuration") == "0.22s"
            and fmr.get("chatVisible") is True
            and fmr.get("chatPosition") == "relative"
            and fmr.get("chatAnimationName") == "fsMenuIn"
            and (fmr.get("chatRect") or {}).get("w") == 300
            and fmr.get("state", {}).get("chatOpen") is True
            and fmr.get("state", {}).get("gamesOpen") is False,
            f"plein écran : survol bord gauche révèle le menu animé (fsMenuIn) et le chat (fsChatIn) : {fmr}",
            errors,
        )
        fmc = steps.get("fullscreenMenuClosing") or {}
        check(
            fmc.get("headerVisibleDuring") is True
            and fmc.get("animationName") == "fsMenuOut"
            and (fmc.get("fs") or {}).get("menuClosing") is True,
            f"plein écran : fermeture du menu animée (fsMenuOut) : {fmc}",
            errors,
        )
        fmh = steps.get("fullscreenMenuHidden") or {}
        fmhi = fmh.get("fs") or {}
        check(
            fmhi.get("menuRevealed") is False
            and fmhi.get("active") is True
            and fmh.get("headerDisplay") == "none",
            f"plein écran : souris hors menu masque le menu sans quitter le plein écran : {fmh}",
            errors,
        )
        check(
            fmh.get("chatVisible") is False and fmh.get("chatDisplay") == "none",
            f"plein écran : le chat disparaît avec le menu : {fmh}",
            errors,
        )

        shots = c.get("shots", {})
        for name in ("open", "gamesHidden", "chatOpen", "fullscreen", "fullscreenMenu"):
            p = Path(shots.get(name, ""))
            check(p.is_file() and p.stat().st_size > 2000, f"capture {name} : {p}", errors)

        summary = {
            "ok": not errors,
            "errors": errors,
            "page_errors": c.get("pageErrors", []),
            "widths": {
                "video_panels_open": w_open,
                "video_games_hidden": gh["videoWidth"],
                "video_chat_open": co["videoWidth"],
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
