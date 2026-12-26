#!/usr/bin/python3
"""Preuve headless TK-14 : indicateur de manette + manette tactile.

Démarre un serveur Gshine sur un port libre, pilote `tests/touchpad_headless.mjs`
(Playwright, fausse Gamepad API, souris + multi-touch synthétique), vérifie les
messages `pad` émis, le masquage automatique avec manette physique, la
persistance et la vue mobile, et produit des captures de contrôle.

Usage : .venv/bin/python tests/touchpad_headless.py [--json-out fichier]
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


def last_pad(log: list[dict]) -> dict | None:
    pads = [m for m in log if m.get("t") == "pad"]
    return pads[-1] if pads else None


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--json-out")
    args = ap.parse_args()

    tmp = Path(tempfile.mkdtemp(prefix="gshine-touchpad-", dir=str(Path.home() / ".cache/opencode")))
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
            print("touchpad: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["TOUCHPAD_SCREENSHOT_DIR"] = str(Path.home() / ".cache/opencode")
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "touchpad_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=120,
        )
        if r.returncode != 0:
            print("touchpad: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-3000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("TOUCHPAD_JSON ")), None)
        if line is None:
            print("touchpad: sortie client illisible", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("TOUCHPAD_JSON ") :])
        steps = c["steps"]
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)

        init_hidden = steps["initialHidden"]
        check(init_hidden["visible"] is False and init_hidden["elementHidden"] is True,
              "PC : manette tactile masquée par défaut", errors)
        init = steps["initial"]
        check(init["visible"] is True and init["manual"] == "on",
              "PC : manette tactile affichée après clic sur le bouton", errors)
        check(init["elementHidden"] is False, "élément tactile affiché", errors)
        check(init["slot"] == 1, f"manette tactile slot 1 : {init['slot']}", errors)
        check(
            "manette : aucune" in init["indicatorText"]
            and "tactile : active (Joueur 1)" in init["indicatorText"],
            f"indicateur initial : {init['indicatorText']}",
            errors,
        )
        check("Manette tactile" in init["padsText"], "ligne tactile dans la liste des manettes", errors)
        check(init["touchBtnExpanded"] == "true", "bouton tactile aria-expanded=true", errors)

        bt = steps.get("beforeTouchStatus") or {}
        check(
            any(e.get("key") == "touchpad" and e.get("slot") == 1 for e in (bt.get("pad_roster") or [])),
            f"tactile activée manuellement sur PC : slot 1 réservé : {bt.get('pad_roster')}",
            errors,
        )
        check(
            init.get("rosterActive") is True,
            f"état roster tactile actif après activation manuelle : {init.get('rosterActive')}",
            errors,
        )

        bd = steps["buttonADown"]
        msg = last_pad(bd["log"])
        check(bd["state"]["buttons"][0] == 1, "bouton A pressé (souris)", errors)
        check(bd["state"]["pressedButtons"] == 1, "classe pressed sur A", errors)
        check(msg is not None and msg.get("slot") == 1 and msg["b"][0] == 1, f"message pad A envoyé : {msg}", errors)
        bu = steps["buttonAUp"]
        msg = last_pad(bu["log"])
        at = steps.get("afterTouchStatus") or {}
        check(
            any(
                e.get("key") == "touchpad" and e.get("slot") == 1
                for e in (at.get("pad_roster") or [])
            ),
            f"tactile utilisée réserve le slot 1 : {at.get('pad_roster')}",
            errors,
        )
        check(bu["state"]["buttons"][0] == 0, "bouton A relâché", errors)
        check(bu["state"]["pressedButtons"] == 0, "classe pressed retirée", errors)
        check(msg is not None and msg["b"][0] == 0, f"message pad relâchement A : {msg}", errors)

        sd = steps["stickDrag"]
        check(sd["state"]["axes"][0] > 0.4, f"stick gauche axe X > 0.4 : {sd['state']['axes']}", errors)
        check(sd["state"]["axes"][1] < -0.4, f"stick gauche axe Y < -0.4 : {sd['state']['axes']}", errors)
        check(sd["state"]["activeSticks"] == 1, "stick actif marqué", errors)
        check("translate(" in (sd.get("knob") or ""), f"knob déplacé : {sd.get('knob')}", errors)
        smsg = last_pad(sd["log"])
        check(
            smsg is not None and smsg["a"][0] > 0.4 and smsg["a"][1] < -0.4,
            f"message pad stick envoyé : {smsg}",
            errors,
        )
        su = steps["stickUp"]
        check(su["state"]["axes"] == [0, 0, 0, 0], f"axes remis à zéro : {su['state']['axes']}", errors)
        check(su["state"]["activeSticks"] == 0, "stick relâché", errors)

        md = steps["multiDown"]
        st = md["state"]
        msg = last_pad(md["log"])
        check(st["pointerCount"] == 3, f"multi-touch 3 pointeurs : {st['pointerCount']}", errors)
        check(
            st["buttons"][0] == 1 and st["buttons"][1] == 1 and st["buttons"][6] == 1,
            f"boutons A+B+LT actifs : {st['buttons'][:8]}",
            errors,
        )
        check(st["triggers"] == [1, 0], f"gâchette LT à 1 : {st['triggers']}", errors)
        check(
            msg is not None and msg["b"][0] == 1 and msg["b"][1] == 1 and msg["tr"][0] == 1,
            f"message multi-touch envoyé : {msg}",
            errors,
        )
        mp = steps["multiPartialUp"]
        msg = last_pad(mp["log"])
        check(mp["state"]["pointerCount"] == 2, "un doigt relâché, deux restants", errors)
        check(mp["state"]["buttons"][0] == 0 and mp["state"]["buttons"][1] == 1, "A relâché, B toujours tenu", errors)
        check(msg is not None and msg["b"][0] == 0 and msg["b"][1] == 1, f"message relâchement partiel : {msg}", errors)
        mu = steps["multiUp"]
        msg = last_pad(mu["log"])
        check(mu["state"]["pointerCount"] == 0, "tous les doigts relâchés", errors)
        check(all(v == 0 for v in mu["state"]["buttons"]), "boutons tous relâchés", errors)
        check(msg is not None and all(v == 0 for v in msg["b"]) and msg["tr"] == [0, 0], f"message neutre final : {msg}", errors)

        dp = steps.get("dpad") or {}
        check(dp.get("diag") == [1, 0, 0, 1], f"croix 8 directions : diagonale haut+droite : {dp.get('diag')}", errors)
        check(dp.get("down") == [0, 1, 0, 0], f"croix : glissement vers le bas : {dp.get('down')}", errors)
        check(dp.get("up") == [0, 0, 0, 0], f"croix : relâchement à zéro : {dp.get('up')}", errors)

        fs = steps.get("floatingStick") or {}
        fdown = fs.get("down") or {}
        fmoved = fs.get("moved") or {}
        fup = fs.get("up") or {}
        check(fdown.get("active") is True and bool(fdown.get("transform")), f"stick flottant : base déplacée sous le doigt : {fdown}", errors)
        check(fdown.get("axes") == [0, 0], f"stick flottant : axe neutre au premier contact : {fdown.get('axes')}", errors)
        check(
            (fmoved.get("axes") or [0, 0])[0] > 0.4 and (fmoved.get("axes") or [0, 0])[1] < -0.4,
            f"stick flottant : glissement réactif : {fmoved.get('axes')}",
            errors,
        )
        check(fup.get("active") is False and fup.get("axes") == [0, 0] and not fup.get("transform"), f"stick flottant : remise à zéro : {fup}", errors)

        auto = steps.get("afterReloadAuto") or {}
        check(auto.get("visible") is False and auto.get("manual") is None,
              f"PC : tactile masquée par défaut en mode auto : {auto.get('visible')} {auto.get('manual')}", errors)
        ph = steps["physical"]
        check(ph["physical"] == 1, f"manette physique détectée : {ph['physical']}", errors)
        check(ph["visible"] is False and ph["elementHidden"] is True, "manette tactile masquée automatiquement avec manette physique", errors)
        check(
            "Joueur 1" in ph["indicatorText"]
            and "Wireless Controller" in ph["indicatorText"]
            and "tactile : masquée" in ph["indicatorText"],
            f"indicateur manette physique : {ph['indicatorText']}",
            errors,
        )
        check("Manette tactile" not in ph["padsText"], "plus de ligne tactile auto-masquée", errors)

        mw = steps["manualWithPhysical"]
        check(mw["visible"] is True and mw["manual"] == "on", "activation manuelle malgré manette physique", errors)
        check(mw["slot"] == 2, f"slot tactile 2 avec manette physique : {mw['slot']}", errors)
        check("tactile : active (Joueur 2)" in mw["indicatorText"], f"indicateur tactile slot 2 : {mw['indicatorText']}", errors)
        mmsg = last_pad(steps["manualPhysicalPadMsg"])
        check(mmsg is not None and mmsg.get("slot") == 2 and mmsg["b"][0] == 1, f"message tactile slot 2 : {mmsg}", errors)

        mh = steps["manualHidden"]
        check(mh["visible"] is False and mh["manual"] == "off", "masquage manuel mémorisé", errors)
        check("tactile : masquée" in mh["indicatorText"], f"indicateur masquée : {mh['indicatorText']}", errors)
        pg = steps["physicalGone"]
        check(pg["physical"] == 0, "manette physique partie", errors)
        check(pg["visible"] is False, "choix manuel off conservé après départ manette physique", errors)


        per = steps["persisted"]
        check(per["visible"] is False and per["elementHidden"] is True, "manette tactile masquée conservée au rechargement", errors)
        check(per["manual"] == "off", "préférence tactile persistsée", errors)

        res = steps["restored"]
        check(res["visible"] is True and res["elementHidden"] is False, "manette tactile réaffichée via bouton", errors)
        check(res["manual"] == "on", "bouton tactile mémorise on", errors)
        check("tactile : active (Joueur 1)" in res["indicatorText"], f"indicateur restauré : {res['indicatorText']}", errors)

        bl = steps["blur"]
        check(bl["before"]["buttons"][0] == 1, "bouton A enfoncé avant blur", errors)
        check(bl["after"]["pointerCount"] == 0 and bl["after"]["buttons"][0] == 0, "boutons relâchés au blur", errors)
        bmsg = last_pad(bl["log"])
        check(bmsg is not None and bmsg["b"][0] == 0, f"message neutre envoyé au blur : {bmsg}", errors)

        mob = steps["mobile"]
        check(mob["count"] >= 14, f"contrôles tactiles présents : {mob['count']}", errors)
        check(mob["allVisible"] is True, "tous les contrôles tactiles visibles sur mobile", errors)
        check(mob["allInViewport"] is True, f"contrôles dans l'écran mobile {mob['viewport']}", errors)
        check(mob["noHorizontalOverflow"] is True, "aucun débordement horizontal mobile", errors)
        check(mob["state"]["visible"] is True, "manette tactile visible sur mobile", errors)

        ms = steps.get("manualPhysicalStatus") or {}
        mpads = ms.get("pads", {})
        check(
            "1" in mpads and "2" in mpads,
            f"serveur a créé les manettes virtuelles slots 1 et 2 : {mpads}",
            errors,
        )
        srv = c.get("serverStatus", {})
        pads = srv.get("pads", {})
        check(
            list(pads) == ["1"] and "touchpad" in [
                e.get("key") for e in (srv.get("pad_roster") or [])
            ],
            f"tactile seule en slot 1, pas de manette fantôme slot 2 : {pads} {srv.get('pad_roster')}",
            errors,
        )

        shots = c.get("shots", {})
        for name in ("desktop", "mobile"):
            p = Path(shots.get(name, ""))
            check(p.is_file() and p.stat().st_size > 2000, f"capture {name} : {p}", errors)

        summary = {
            "ok": not errors,
            "errors": errors,
            "page_errors": c.get("pageErrors", []),
            "indicator": {
                "initial": init["indicatorText"],
                "physical": ph["indicatorText"],
                "manual_slot2": mw["indicatorText"],
                "restored": res["indicatorText"],
            },
            "pads_server": pads,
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
