#!/usr/bin/python3
"""Preuve headless TK-33 : retrait/réattribution d'une manette assignée.

Lance un serveur Gshine sans jeu, pilote `tests/pad_remove_headless.mjs`
(Playwright, fausses Gamepads, deux postes puis un troisième) et vérifie :
- bouton Retirer avec aria-label sur chaque manette assignée ;
- retrait distant du Joueur 1 : roster libéré, manette virtuelle uinput
  supprimée, messages tardifs ignorés, indicateur mis à jour ;
- réattribution (bouton Réattribuer) du poste cible : reprend le plus petit
  slot libre (Joueur 1) ;
- retrait local puis nouveau poste Pote -> Joueur 1, Gigafed reste Joueur 2 ;
- retrait / réattribution de la manette tactile (slot libéré puis repris).

Usage : .venv/bin/python tests/pad_remove_headless.py [--json-out fichier]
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

    tmp = Path(tempfile.mkdtemp(prefix="gshine-padrem-", dir=str(Path.home() / ".cache/opencode")))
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
            print("pad_remove: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["PAD_REMOVE_SCREENSHOT_DIR"] = str(
            os.environ.get("PAD_REMOVE_SHOT_DIR", str(Path.home() / ".cache/opencode"))
        )
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "pad_remove_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=180,
        )
        if r.returncode != 0:
            print("pad_remove: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-4000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("PAD_REMOVE_JSON ")), None)
        if line is None:
            print("pad_remove: sortie client illisible", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("PAD_REMOVE_JSON ") :])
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

        init = steps.get("initial") or {}
        st0 = init.get("status") or {}
        roster0 = st0.get("pad_roster") or []
        check(
            [(e.get("slot"), e.get("pc_name")) for e in roster0]
            == [(1, "Gen1"), (2, "Gigafed")],
            f"deux postes initialement Joueur 1 et 2 : {[(e.get('slot'), e.get('pc_name')) for e in roster0]}",
            errors,
        )
        check(
            sorted((st0.get("pads") or {}).keys()) == ["1", "2"],
            f"deux manettes virtuelles uinput : {st0.get('pads')}",
            errors,
        )
        for label, side in (("Gen1", init.get("b") or {}), ("Gigafed", init.get("c") or {})):
            buttons = side.get("removeButtons") or []
            check(
                len(buttons) == len(side.get("rows") or []) and len(buttons) >= 2,
                f"{label} : bouton Retirer sur chaque manette ({len(buttons)})",
                errors,
            )
            check(
                all(
                    b.get("label", "").startswith("Retirer ")
                    and "(Joueur " in b.get("label", "")
                    and b.get("station")
                    and b.get("key")
                    for b in buttons
                ),
                f"{label} : aria-label explicite des boutons Retirer : {[b.get('label') for b in buttons]}",
                errors,
            )

        rj = steps.get("removeJ1Button") or {}
        check(
            rj.get("count") == 1 and rj.get("label") == "Retirer Wireless Controller (Joueur 1)",
            f"bouton Retirer du Joueur 1 : {rj}",
            errors,
        )
        ar = steps.get("afterRemoteRemove") or {}
        check(
            any(
                m.get("t") == "pad_remove"
                and m.get("station_id") == (init.get("b") or {}).get("station")
                and "wireless-controller-" in m.get("key", "")
                for m in ((ar.get("c") or {}).get("wsLog") or [])
            ),
            "message WS pad_remove ciblant le poste de Gen1",
            errors,
        )
        sta = ar.get("status") or {}
        roa = sta.get("pad_roster") or []
        check(
            len(roa) == 1 and roa[0].get("slot") == 2 and roa[0].get("pc_name") == "Gigafed",
            f"roster serveur après retrait du Joueur 1 : {roa}",
            errors,
        )
        check(
            sorted((sta.get("pads") or {}).keys()) == ["2"],
            f"uinput du Joueur 1 supprimé, celui de Gigafed conservé : {sta.get('pads')}",
            errors,
        )
        check(
            len(((ar.get("c") or {}).get("roster") or [])) == 1,
            "page de Gigafed : plus qu'une manette assignée",
            errors,
        )
        cb = ar.get("b") or {}
        check(
            len(cb.get("removedKeys") or []) == 1 and len(cb.get("order") or []) == 0,
            f"poste Gen1 : manette retirée et ordre local vidé : {cb.get('removedKeys')} / {cb.get('order')}",
            errors,
        )
        removed_rows = [r for r in (cb.get("rows") or []) if r.get("slot") == "Retirée"]
        check(
            len(removed_rows) == 1 and removed_rows[0].get("name") == "Wireless Controller",
            f"ligne « Retirée » visible chez Gen1 : {removed_rows}",
            errors,
        )
        rb = cb.get("readdButtons") or []
        check(
            len(rb) == 1 and rb[0].get("label") == "Réattribuer Wireless Controller",
            f"bouton Réattribuer proposé : {rb}",
            errors,
        )
        check(
            "manette : aucune" in (cb.get("indicator") or "")
            and "Wireless Controller" not in (cb.get("indicator") or ""),
            f"indicateur #padStatus mis à jour : {cb.get('indicator')!r}",
            errors,
        )
        check(
            not any(
                m.get("t") == "pad" and m.get("station_id") == cb.get("station")
                for m in (cb.get("logAfterPress") or [])
            ),
            "presser A sur la manette retirée n'envoie plus de pad",
            errors,
        )
        check(
            ((ar.get("statusAfterPress") or {}).get("pad_roster") or []) == roa
            and sorted(((ar.get("statusAfterPress") or {}).get("pads") or {}).keys()) == ["2"],
            "aucune résurrection du slot après pression",
            errors,
        )

        readd = steps.get("readded") or {}
        strd = readd.get("status") or {}
        rord = strd.get("pad_roster") or []
        b_station = (init.get("b") or {}).get("station")
        check(
            any(e.get("station_id") == b_station and e.get("slot") == 1 for e in rord),
            f"réattribution : Gen1 reprend le Joueur 1 : {rord}",
            errors,
        )
        check(
            sorted((strd.get("pads") or {}).keys()) == ["1", "2"],
            f"uinput recréé pour le slot 1 : {strd.get('pads')}",
            errors,
        )
        br = readd.get("b") or {}
        check(
            (br.get("removedKeys") or []) == [] and (br.get("readdButtons") or []) == [],
            f"Gen1 : plus de manette retirée en attente : {br.get('removedKeys')}",
            errors,
        )
        check(
            any(r.get("slot") == "Joueur 1" and r.get("station") == b_station for r in (br.get("rows") or [])),
            f"ligne Joueur 1 restaurée chez Gen1 : {br.get('rows')}",
            errors,
        )
        check(
            "Joueur 1" in (br.get("indicator") or ""),
            f"indicateur Gen1 restauré : {br.get('indicator')!r}",
            errors,
        )
        check(
            any(
                m.get("t") == "pads"
                and any(p.get("key", "").startswith("wireless-controller-") for p in (m.get("pads") or []))
                for m in (readd.get("wsLog") or [])
            ),
            "réattribution diffusée via un roster pads",
            errors,
        )

        lr = steps.get("localRemove") or {}
        stlr = lr.get("status") or {}
        check(
            len(stlr.get("pad_roster") or []) == 1
            and (stlr.get("pad_roster") or [])[0].get("pc_name") == "Gigafed"
            and sorted((stlr.get("pads") or {}).keys()) == ["2"],
            f"retrait local du Joueur 1 : roster/uinput libérés : {stlr.get('pad_roster')} / {stlr.get('pads')}",
            errors,
        )
        check(
            len(lr.get("removedKeys") or []) == 1
            and any(b.get("key", "").startswith("wireless-controller-") for b in (lr.get("readdButtons") or [])),
            "retrait local : ligne Réattribuer présente",
            errors,
        )

        ns = steps.get("newStation") or {}
        stns = ns.get("status") or {}
        rns = stns.get("pad_roster") or []
        check(
            any(e.get("pc_name") == "Pote" and e.get("slot") == 1 for e in rns)
            and any(e.get("pc_name") == "Gigafed" and e.get("slot") == 2 for e in rns),
            f"nouveau poste Pote récupère le Joueur 1, Gigafed reste Joueur 2 : {[(e.get('slot'), e.get('pc_name')) for e in rns]}",
            errors,
        )
        check(
            sorted((stns.get("pads") or {}).keys()) == ["1", "2"],
            f"uinput du nouveau Joueur 1 + Gigafed : {stns.get('pads')}",
            errors,
        )
        d = ns.get("d") or {}
        check(
            any(r.get("slot") == "Joueur 1" and r.get("pc") == "Pseudo : Pote" for r in (d.get("rows") or [])),
            f"page Pote voit son Joueur 1 : {d.get('rows')}",
            errors,
        )
        check(
            "Joueur 1" in (d.get("indicator") or ""),
            f"indicateur de Pote : {d.get('indicator')!r}",
            errors,
        )
        c_rows = (ns.get("c") or {}).get("rows") or []
        check(
            any(r.get("slot") == "Joueur 1" and r.get("pc") == "Pseudo : Pote" for r in c_rows)
            and any(r.get("slot") == "Joueur 2" and r.get("pc") == "Pseudo : Gigafed" for r in c_rows),
            f"page Gigafed voit Pote Joueur 1 et Gigafed Joueur 2 : {c_rows}",
            errors,
        )

        tp = steps.get("touchpad") or {}
        ston = tp.get("statusOn") or {}
        stoff = tp.get("statusOff") or {}
        stre = tp.get("statusReadd") or {}
        check(
            any(e.get("key") == "touchpad" and e.get("slot") == 3 for e in (ston.get("pad_roster") or []))
            and sorted((ston.get("pads") or {}).keys()) == ["1", "2", "3"],
            f"tactile activée occupe le slot 3 : {ston.get('pad_roster')} / {ston.get('pads')}",
            errors,
        )
        check(
            not any(e.get("key") == "touchpad" for e in (stoff.get("pad_roster") or []))
            and sorted((stoff.get("pads") or {}).keys()) == ["1", "2"],
            f"tactile retirée libère le slot 3 et ferme son uinput : {stoff.get('pad_roster')} / {stoff.get('pads')}",
            errors,
        )
        off = tp.get("off") or {}
        check(
            off.get("touch", {}).get("visible") is False
            and off.get("touch", {}).get("removed") is True
            and any(b.get("key") == "touchpad" for b in (off.get("readdButtons") or [])),
            f"tactile retirée : état et bouton Réattribuer : {off.get('touch')} / {off.get('readdButtons')}",
            errors,
        )
        check(
            any(e.get("key") == "touchpad" and e.get("slot") == 3 for e in (stre.get("pad_roster") or [])),
            f"tactile réattribuée reprend le slot 3 : {stre.get('pad_roster')}",
            errors,
        )
        readd_touch = tp.get("readd") or {}
        check(
            readd_touch.get("touch", {}).get("visible") is True
            and readd_touch.get("touch", {}).get("removed") is False
            and readd_touch.get("touch", {}).get("rosterActive") is True
            and not any(b.get("key") == "touchpad" for b in (readd_touch.get("readdButtons") or [])),
            f"tactile réattribuée visible et active : {readd_touch.get('touch')}",
            errors,
        )
        check(
            any(
                m.get("t") == "pad_remove" and m.get("key") == "touchpad"
                for m in (tp.get("wsLog") or [])
            ),
            "retrait tactile envoyé par pad_remove",
            errors,
        )

        for shot_key in ("removed", "newStation"):
            shot = Path((c.get("shots") or {}).get(shot_key, ""))
            check(shot.is_file() and shot.stat().st_size > 2000, f"capture {shot_key} : {shot}", errors)

        summary = {
            "ok": not errors,
            "errors": errors,
            "page_errors": c.get("pageErrors", []),
            "initial_roster": roster0,
            "after_remove_roster": roa,
            "after_readd_roster": rord,
            "after_new_station_roster": rns,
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
