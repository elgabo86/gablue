#!/usr/bin/python3
"""Preuve headless TK-32 : interface mobile portrait/paysage et petit écran.

Démarre un serveur Gshine (fake_game dans gamescope headless, WS+WebCodecs
disponible), pilote tests/mobile_ui_headless.mjs (Playwright, contexte mobile
hasTouch) et vérifie : en-tête compact, zone vidéo prioritaire, tiroir
réglages, panneaux jeux/chat en surimpression, manette tactile dans l'écran,
flux canvas WS+WebCodecs et bouton tactile fonctionnel. Produit des captures.

Usage : .venv/bin/python tests/mobile_ui_headless.py [--json-out fichier]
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

    tmp = Path(tempfile.mkdtemp(prefix="gshine-mobile-", dir=str(Path.home() / ".cache/opencode")))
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
    env["GSHINE_WEB_DIR"] = str(ROOT / "web")
    logf = open(server_log, "w", encoding="utf-8")
    proc = subprocess.Popen(
        [
            str(py),
            str(ROOT / "server.py"),
            "--cmd",
            f"/usr/bin/python3 {ROOT / 'tests' / 'fake_game.py'}",
            "--size",
            "960x540",
            "--max-size",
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
            print("mobile: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env.setdefault("MOBILE_UI_SHOT_DIR", str(Path.home() / ".cache/opencode"))
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "mobile_ui_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=120,
        )
        if r.returncode != 0:
            print("mobile: échec client", file=sys.stderr)
            print(r.stdout[-3000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("MOBILE_JSON ")), None)
        if line is None:
            print("mobile: sortie client illisible", file=sys.stderr)
            print(r.stdout[-3000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("MOBILE_JSON ") :])
        if args.json_out:
            out = Path(args.json_out)
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_text(json.dumps(c, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        for view in ("portrait", "landscape", "small"):
            check(c.get("pageErrors", {}).get(view) == [], f"{view} : aucune erreur JS page", errors)
        for name in ("mobile-pad-hidden.png", "mobile-rotate-landscape.png", "mobile-fullscreen.png"):
            pshot = Path(c.get("shots", {}).get({
                "mobile-pad-hidden.png": "touchPadHidden",
                "mobile-rotate-landscape.png": "rotatedLandscape",
                "mobile-fullscreen.png": "mobileFullscreen",
            }[name], ""))
            check(pshot.is_file() and pshot.stat().st_size > 2000, f"capture {name} : {pshot}", errors)

        p = c["portrait"]["initial"]
        pf = c["portrait"]["final"]
        check(p["panels"]["mobileLayout"] is True, "portrait : layout mobile actif", errors)
        check(p["panels"]["gamesOpen"] is False, "portrait : jeux fermés au chargement (vidéo prioritaire)", errors)
        check(p["panels"]["chatOpen"] is False, "portrait : chat fermé au chargement", errors)
        check(p["header"]["h"] <= 100, f"portrait : en-tête deux rangées ({p['header']['h']}px)", errors)
        check(p["main"]["h"] >= 0.75 * p["vh"], f"portrait : zone vidéo prioritaire ({p['main']['h']}/{p['vh']})", errors)
        check(p["noHorizontalOverflow"] and p["noVerticalScroll"], "portrait : pas de scroll parasite", errors)
        check(p["controlsCount"] >= 16, f"portrait : contrôles tactiles présents ({p['controlsCount']})", errors)
        check(p["controlsAllInViewport"], "portrait : contrôles tactiles dans l'écran", errors)
        check(p["controlsMinW"] >= 30 and p["controlsMinH"] >= 30, f"portrait : cibles tactiles lisibles ({p['controlsMinW']}x{p['controlsMinH']})", errors)
        check(p["touch"]["visible"] is True, "portrait : manette tactile visible", errors)
        cg = p.get("currentGame") or {}
        check(
            (p.get("mobileUi") or {}).get("mobileGameLabel") == (cg.get("name") or "Jeux")
            and (p.get("mobileGameBtn") or {}).get("visible") is True
            and (p.get("mobileGameBtn") or {}).get("w", 0) >= 30,
            f"portrait : bouton flottant jeu affiche le jeu en cours : {p.get('mobileUi', {}).get('mobileGameLabel')!r} jeu={cg.get('name')!r}",
            errors,
        )
        check(p["transport"]["mode"] == "ws", "portrait : transport WS+WebCodecs actif", errors)
        check(p["badge"]["hidden"] is True and p["badge"]["text"] == "", "portrait : badge technique WS+WebCodecs masqué", errors)
        check((p["transport"].get("errors") or []) == [], "portrait : aucune erreur transport", errors)
        can = c["steps"].get("portraitCanvas") or {}
        check(can.get("hidden") is False and can.get("w", 0) > 0, f"portrait : canvas WS affiché ({can.get('w')}x{can.get('h')})", errors)
        check(can.get("avg", 0) > 5, f"portrait : image décodée sur canvas (moyenne {can.get('avg')})", errors)
        check((c["steps"].get("portraitFramesAdvance") or 0) >= 5, f"portrait : flux qui avance ({c['steps'].get('portraitFramesAdvance')} images)", errors)
        ta = c["steps"].get("touchA") or {}
        check(
            ta.get("downPressed") == 1 and ta.get("upPressed") == 0 and ta.get("downMsg") and ta.get("upMsg"),
            "portrait : bouton tactile A envoie pad 1 puis 0",
            errors,
        )

        hv = c["steps"].get("headerVisible") or {}
        hh = c["steps"].get("headerHiddenOutsideTap") or {}
        hh_ui = hh.get("mobileUi") or {}
        hh_can = hh.get("canvas") or {}
        hv_can = hv.get("canvas") or {}
        check(
            hv_can.get("y", 0) >= 90,
            f"portrait : en-tête visible, vidéo sous l'en-tête ({hv_can.get('y')})",
            errors,
        )
        check(
            (hv.get("mobileUi") or {}).get("headerHidden") is False
            and hh_ui.get("headerHidden") is True
            and hh_ui.get("headerRevealVisible") is True
            and hh_can.get("y", 0) >= 28
            and hh_can.get("y", 0) <= 40,
            f"portrait : appui hors de l'en-tête le masque et vidéo juste sous le ⌄ "
            f"(hidden={hh_ui.get('headerHidden')}, reveal={hh_ui.get('headerRevealVisible')}, canvasY={hh_can.get('y')})",
            errors,
        )

        so = c["steps"]["settingsOpen"]
        check(so["panels"]["headerSheetOpen"] is True and so["headerSheet"]["visible"], "portrait : tiroir réglages ouvert", errors)
        check(so["fpsSelect"]["visible"] and so["fpsSelect"]["y"] + so["fpsSelect"]["h"] <= so["vh"], "portrait : réglages accessibles dans l'écran", errors)
        check(so["noHorizontalOverflow"], "portrait : tiroir réglages sans débordement", errors)
        sc = c["steps"]["settingsClosed"]
        check(sc["panels"]["headerSheetOpen"] is False and not sc["headerSheet"]["visible"], "portrait : Échap ferme le tiroir réglages", errors)
        sd = c["steps"].get("settingsBackdropDismiss") or {}
        sp = c["steps"].get("settingsBackdropPad") or {}
        check(
            sd.get("panels", {}).get("headerSheetOpen") is False
            and not (sd.get("headerSheet") or {}).get("visible")
            and (sp.get("buttons") or [0])[0] == 0,
            f"portrait : appui hors du tiroir le ferme sans appuyer sur A : open={sd.get('panels', {}).get('headerSheetOpen')} pad={(sp.get('buttons') or [])[:1]}",
            errors,
        )

        go = c["steps"]["gamesOpen"]
        check(go["gamesPanel"]["visible"] and abs(go["gamesPanel"]["y"] - go["header"]["h"]) <= 1 and go["gamesPanel"]["w"] == go["vw"], "portrait : jeux en surimpression sous l'en-tête", errors)
        check(go["header"]["visible"] and go["mobileMenuBtn"]["visible"], "portrait : en-tête accessible au-dessus du panneau", errors)
        check(not c["steps"]["gamesClosed"]["gamesPanel"]["visible"], "portrait : bouton Jeux referme le panneau", errors)
        co = c["steps"]["chatOpen"]
        check(co["chatPanel"]["visible"] and co["chatPanel"]["w"] == co["vw"], "portrait : chat en surimpression plein écran", errors)
        check(not c["steps"]["chatClosed"]["chatPanel"]["visible"], "portrait : croix ferme le chat", errors)

        # TK-41 : outils flottants mobile (masquer manette + rotation)
        mt = c["steps"].get("mobileTools") or {}
        check(
            (mt.get("mobileTools") or {}).get("visible") is True
            and (mt.get("rotateBtn") or {}).get("visible") is True
            and (mt.get("touchPadFloatBtn") or {}).get("visible") is True
            and (mt.get("mobileGameBtn") or {}).get("visible") is True,
            f"portrait : boutons flottants mobile visibles : tools={mt.get('mobileTools')} jeu={mt.get('mobileGameBtn')} rotate={mt.get('rotateBtn')} pad={mt.get('touchPadFloatBtn')}",
            errors,
        )
        check(
            (mt.get("mobileUi") or {}).get("toolsDisplay") == "flex"
            and (mt.get("rotateBtn") or {}).get("w", 0) >= 30
            and (mt.get("touchPadFloatBtn") or {}).get("w", 0) >= 30,
            f"portrait : boutons tactiles confortables : {mt.get('mobileUi')}",
            errors,
        )
        th = c["steps"].get("touchPadFloatHidden") or {}
        check(
            (th.get("touch") or {}).get("visible") is False
            and (th.get("touch") or {}).get("elementHidden") is True
            and (th.get("touch") or {}).get("floatBtnExpanded") == "false"
            and (th.get("mobileUi") or {}).get("touchPadVisible") is False,
            f"portrait : bouton flottant masque la manette tactile : {th.get('touch')}",
            errors,
        )
        check(
            (th.get("canvas") or {}).get("visible") is True
            and th.get("noHorizontalOverflow")
            and th.get("noVerticalScroll"),
            "portrait : manette masquée, flux toujours visible sans débordement",
            errors,
        )
        ts = c["steps"].get("touchPadFloatShown") or {}
        check(
            (ts.get("touch") or {}).get("visible") is True
            and (ts.get("touch") or {}).get("elementHidden") is False
            and (ts.get("touch") or {}).get("floatBtnExpanded") == "true",
            f"portrait : second clic réaffiche la manette tactile : {ts.get('touch')}",
            errors,
        )
        oq = c["steps"].get("orientationRequested") or {}
        check(
            (oq.get("orientationLog") or [])[-1:] == ["landscape"]
            and (oq.get("mobileUi") or {}).get("orientationTarget") == "landscape"
            and (oq.get("mobileUi") or {}).get("orientationLocked") is True,
            f"portrait : bouton rotation demande le paysage (lock={oq.get('orientationLog')}, ui={oq.get('mobileUi')})",
            errors,
        )
        rl = c["steps"].get("rotatedLandscape") or {}
        rul = rl.get("mobileUi") or {}
        check(
            rul.get("portrait") is False
            and rul.get("hideUi") is False
            and (rl.get("header") or {}).get("visible") is True
            and (rl.get("touchPad") or {}).get("visible") is True
            and (rl.get("mobileTools") or {}).get("visible") is True
            and rl.get("noHorizontalOverflow")
            and rl.get("noVerticalScroll"),
            f"paysage après rotation : interface mobile/manette/outils conservés : ui={rul} header={rl.get('header')} touch={rl.get('touchPad')}",
            errors,
        )
        check(
            (rl.get("main") or {}).get("h", 0) >= 0.8 * rl.get("vh", 1)
            and (rl.get("controlsAllInViewport") is True),
            f"paysage après rotation : vidéo prioritaire et contrôles dans l'écran ({rl.get('main')}, {rl.get('vw')}x{rl.get('vh')})",
            errors,
        )
        rp = c["steps"].get("rotatedPortrait") or {}
        check(
            (rp.get("orientationLog") or [])[-1:] == ["portrait"]
            and (rp.get("mobileUi") or {}).get("portrait") is True
            and (rp.get("mobileUi") or {}).get("orientationTarget") == "portrait"
            and rp.get("noHorizontalOverflow")
            and rp.get("noVerticalScroll"),
            f"retour portrait : rotation inverse demandée et layout stable : {rp.get('orientationLog')} {rp.get('mobileUi')}",
            errors,
        )
        mf = c["steps"].get("mobileFullscreen") or {}
        mfu = mf.get("mobileUi") or {}
        check(
            mfu.get("fullscreenMode") is True
            and mfu.get("hideUi") is False
            and mfu.get("touchPadVisible") is True
            and (mf.get("touchPad") or {}).get("visible") is True
            and (mf.get("mobileTools") or {}).get("visible") is True
            and (mf.get("canvas") or {}).get("visible") is True,
            f"portrait : plein écran mobile garde la manette virtuelle et les outils : ui={mfu} touch={mf.get('touchPad')} tools={mf.get('mobileTools')}",
            errors,
        )
        mfe = c["steps"].get("mobileFullscreenExit") or {}
        check(
            (mfe.get("mobileUi") or {}).get("fullscreenMode") is False
            and (mfe.get("header") or {}).get("visible") is True,
            f"portrait : sortie du plein écran mobile restaure l'interface : {mfe.get('mobileUi')}",
            errors,
        )
        check(pf["panels"]["gamesOpen"] is False and pf["panels"]["chatOpen"] is False, "portrait : retour à la vidéo seule", errors)

        l = c["landscape"]["initial"]
        check(l["panels"]["mobileLayout"] is True, "paysage : layout mobile actif", errors)
        check(l["header"]["h"] <= 50, f"paysage : en-tête compact ({l['header']['h']}px)", errors)
        check(l["noHorizontalOverflow"] and l["noVerticalScroll"], "paysage : pas de scroll parasite", errors)
        check(l["controlsAllInViewport"], "paysage : contrôles tactiles dans l'écran", errors)
        check(l["controlsMinW"] >= 38 and l["controlsMinH"] >= 32, f"paysage : cibles tactiles confortables ({l['controlsMinW']}x{l['controlsMinH']})", errors)
        check(l["main"]["h"] >= 0.8 * l["vh"], f"paysage : vidéo prioritaire ({l['main']['h']}/{l['vh']})", errors)
        check(l["badge"]["hidden"] is True and l["badge"]["text"] == "", "paysage : badge technique WS+WebCodecs masqué", errors)

        s = c["small"]["initial"]
        check(s["panels"]["mobileLayout"] is True, "petit écran : layout mobile actif", errors)
        check(s["noHorizontalOverflow"] and s["noVerticalScroll"], "petit écran : pas de scroll parasite", errors)
        check(s["controlsAllInViewport"], "petit écran : contrôles tactiles dans l'écran", errors)
        check(s["controlsMinW"] >= 30 and s["controlsMinH"] >= 30, f"petit écran : tailles minimales ({s['controlsMinW']}x{s['controlsMinH']})", errors)

        if errors:
            print(f"mobile: {len(errors)} échec(s)", file=sys.stderr)
            return 1
        print("mobile: OK")
        return 0
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=12)
        except Exception:
            proc.kill()
        logf.close()
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
