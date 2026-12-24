#!/usr/bin/python3
"""Preuve headless TK-20 : manettes multi-PC, noms/PC, glisser-déposer.

Lance un serveur Gshine sans jeu, pilote `tests/pads_headless.mjs` (Playwright,
fausses Gamepads) et vérifie :
- noms nettoyés (IDs techniques, STANDARD GAMEPAD, (Gshine)) et nom de PC ;
- nom de PC éditable, persisté, propagé au roster serveur ;
- glisser-déposer souris au-dessus/en dessous avec indication visuelle et
  `pad_reset`, secours clavier/boutons et persistance de l'ordre ;
- deux postes isolés (localStorage distincts) avec une manette chacun →
  slots 1 et 2 distincts, messages WS séparés par poste, roster partagé.

Usage : .venv/bin/python tests/pads_headless.py [--json-out fichier]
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

    tmp = Path(tempfile.mkdtemp(prefix="gshine-pads-", dir=str(Path.home() / ".cache/opencode")))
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
            print("pads: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["PADS_SCREENSHOT_DIR"] = str(Path.home() / ".cache/opencode")
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "pads_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=180,
        )
        if r.returncode != 0:
            print("pads: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-4000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("PADS_JSON ")), None)
        if line is None:
            print("pads: sortie client illisible", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("PADS_JSON ") :])
        steps = c["steps"]
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)

        # Noms propres
        cleaned = steps["names"]["cleaned"]
        check(
            cleaned == ["Wireless Controller", "Xbox 360 Controller", "Xbox 360 Controller", "Manette"],
            f"noms nettoyés : {cleaned}",
            errors,
        )
        # Identité de poste stable et valeurs par défaut lisibles
        init = steps["initialPc"]
        server_station = c.get("stationServer") or {}
        check(
            bool(server_station.get("id")) and init["serverStation"]["id"] == server_station["id"],
            f"identifiant de poste serveur stable : {server_station}",
            errors,
        )
        check(
            init["clientStationId"].startswith("cli-")
            and init["localStorageStation"] == init["clientStationId"],
            f"identifiant de poste client persistant : {init['clientStationId']}",
            errors,
        )
        check(
            init["pcName"] != server_station.get("default_name")
            and init["pcName"].startswith("Joueur ")
            and init["inputValue"] == init["pcName"]
            and init["pcName"].strip() != "",
            f"pseudo par défaut propre au client (pas l'hôte) : {init['pcName']!r}",
            errors,
        )
        check(
            init["clientStationId"].replace("cli-", "")[-6:] in init["pcName"]
            and not init["pcName"].replace(".", "").isdigit(),
            f"pseudo par défaut unique et lisible : {init['pcName']}",
            errors,
        )
        check(
            init["chatUser"] == init["pcName"],
            f"pseudo de chat par défaut = pseudo : {init['chatUser']!r}",
            errors,
        )

        # Roster initial 3 manettes, noms propres et PC
        bd = steps["beforeDrag"]
        rows = bd["rows"]
        check(len(rows) == 3, f"3 lignes de manettes : {len(rows)}", errors)
        check([r["name"] for r in rows] == ["Wireless Controller", "Xbox 360 Controller", "Fancy Pad"], f"noms des lignes : {[r['name'] for r in rows]}", errors)
        check(
            all(
                bad not in bd["rowsText"]
                for bad in ("054c-09cc", "045e-028e", "STANDARD GAMEPAD", "(Gshine)")
            ),
            "aucun identifiant technique affiché",
            errors,
        )
        check(
            all(r["slot"] == f"Joueur {i + 1}" for i, r in enumerate(rows)),
            f"slots Joueur 1..3 : {[r['slot'] for r in rows]}",
            errors,
        )
        check(
            all(r["pc"] == f"Pseudo : {init['pcName']}" for r in rows),
            f"pseudo sur chaque ligne : {[r['pc'] for r in rows]}",
            errors,
        )
        check(bd["handles"] == 3, f"poignées de glissement : {bd['handles']}", errors)
        check(bd["buttons"] == 6, f"boutons ↑/↓ conservés : {bd['buttons']}", errors)
        roster = bd["status"].get("pad_roster", [])
        check(
            len(roster) == 3
            and [e["slot"] for e in roster] == [1, 2, 3]
            and all(e["station_id"] == init["clientStationId"] for e in roster)
            and [e["name"] for e in roster] == ["Wireless Controller", "Xbox 360 Controller", "Fancy Pad"],
            f"roster serveur : {roster}",
            errors,
        )

        # Nom de PC éditable + persisté + serveur
        pe = steps["pcEdited"]
        check(pe["ui"]["pcName"] == "Salon", "nom PC modifié : Salon", errors)
        check(pe["chatUser"] == "Salon", "pseudo de chat suit le pseudo : Salon", errors)
        check(pe["localStorageName"] == "Salon", "nom PC persisté en localStorage", errors)
        check(pe["panelPc"] == "Salon", "data-pc-name mis à jour", errors)
        check(
            all(e.get("pc_name") == "Salon" for e in pe["status"].get("pad_roster", [])),
            f"roster serveur renommé : {pe['status'].get('pad_roster')}",
            errors,
        )

        # Glisser-déposer après
        da = steps["dragAfter"]
        check(
            da["sourceDragging"] is True and da["drag"] and da["drag"]["index"] == 0,
            f"source en cours de glissement : {da['drag']}",
            errors,
        )
        check(
            da["targetClassAfter"] is True and da["drag"]["target"] == {"index": 2, "after": True},
            f"indicateur drop après la ligne cible : {da['drag']}",
            errors,
        )
        check(da["afterHeight"] == "2px", f"ligne visuelle après (::after) : {da['afterHeight']}", errors)
        ada = steps["afterDragAfter"]
        check(ada["ui"]["order"] == [1, 2, 0], f"ordre après drop dessous : {ada['ui']['order']}", errors)
        check(
            [r["name"] for r in ada["ui"]["rows"]] == ["Xbox 360 Controller", "Fancy Pad", "Wireless Controller"],
            f"lignes réordonnées : {[r['name'] for r in ada['ui']['rows']]}",
            errors,
        )
        check(ada["resets"] > ada["resetsBefore"], f"pad_reset envoyé : {ada['resetsBefore']} -> {ada['resets']}", errors)
        check(
            ada["lastReset"].get("station_id") == init["clientStationId"],
            f"pad_reset ciblé poste : {ada['lastReset']}",
            errors,
        )
        check(
            [e["name"] for e in ada["status"].get("pad_roster", [])]
            == ["Xbox 360 Controller", "Fancy Pad", "Wireless Controller"],
            f"roster serveur réordonné : {ada['status'].get('pad_roster')}",
            errors,
        )
        check(
            any("Joueur 3" in t["text"] and "Wireless Controller" in t["text"] for t in ada["toasts"]),
            f"notification de permutation : {ada['toasts']}",
            errors,
        )

        # Glisser-déposer avant
        db = steps["dragBefore"]
        check(
            db["targetClassBefore"] is True and db["drag"]["target"] == {"index": 1, "after": False},
            f"indicateur drop avant la ligne cible : {db['drag']}",
            errors,
        )
        check(db["beforeHeight"] == "2px", f"ligne visuelle avant (::before) : {db['beforeHeight']}", errors)
        adb = steps["afterDragBefore"]
        check(adb["ui"]["order"] == [2, 1, 0], f"ordre après drop dessus : {adb['ui']['order']}", errors)
        check(adb["resets"] > adb["resetsBefore"], "pad_reset aussi après drop dessus", errors)

        # Clavier et boutons
        kb = steps["keyboard"]
        check(kb["afterUpOrder"] == [2, 0, 1], f"flèche haut réordonne : {kb['afterUpOrder']}", errors)
        check(kb["afterDownOrder"] == [2, 1, 0], f"flèche bas restaure : {kb['afterDownOrder']}", errors)
        check(kb["afterUpActive"]["index"] == "0", f"focus conservé sur la poignée : {kb['afterUpActive']}", errors)
        btn = steps["buttons"]
        check(btn["order"] == [1, 2, 0], f"bouton ↓ réordonne : {btn['order']}", errors)
        check(btn["resets"] > btn["resetsBefore"], "pad_reset aussi via bouton", errors)

        # Persistance
        rel = steps["reloaded"]
        check(rel["order"] == [1, 2, 0], f"ordre persisté au rechargement : {rel['order']}", errors)
        check(rel["pcName"] == "Salon" and rel["inputValue"] == "Salon", "nom PC persisté au rechargement", errors)
        check(
            rel["stationBefore"] == rel["stationAfter"] == rel["localStorage"]["station"],
            "identifiant de poste stable au rechargement",
            errors,
        )
        check(
            rel["localStorage"]["pc"] == "Salon"
            and json.loads(rel["localStorage"]["order"] or "[]") == [e["key"] for e in steps["afterDragAfter"]["status"].get("pad_roster", [])],
            f"localStorage ordre/pseudo : {rel['localStorage']}",
            errors,
        )
        check(
            [r["name"] for r in rel["rows"]] == ["Xbox 360 Controller", "Fancy Pad", "Wireless Controller"]
            and all(r["pc"] == "Pseudo : Salon" for r in rel["rows"]),
            f"affichage restauré : {rel['rows']}",
            errors,
        )
        check(
            [e["name"] for e in rel["status"].get("pad_roster", [])]
            == ["Xbox 360 Controller", "Fancy Pad", "Wireless Controller"]
            and [e["slot"] for e in rel["status"].get("pad_roster", [])] == [1, 2, 3],
            f"roster serveur restauré : {rel['status'].get('pad_roster')}",
            errors,
        )
        touch = steps["touchRow"]
        check(
            len(touch["rows"]) == 1
            and touch["rows"][0]["name"] == "Manette tactile"
            and touch["rows"][0]["pc"] == "Pseudo : Salon",
            f"ligne tactile avec pseudo : {touch['rows']}",
            errors,
        )

        # Deux postes : slots 1 et 2 distincts, roster partagé
        tp = steps["twoPcs"]
        st = tp["status"]
        roster = st.get("pad_roster", [])
        check(len(roster) == 2, f"roster 2 postes : {len(roster)} entrées", errors)
        check(
            sorted(e["slot"] for e in roster) == [1, 2],
            f"slots distincts 1 et 2 : {[e['slot'] for e in roster]}",
            errors,
        )
        check(
            len({e["station_id"] for e in roster}) == 2
            and {e["pc_name"] for e in roster} == {"Gen1", "Gigafed"},
            f"postes identifiés : {[(e['station_id'], e['pc_name']) for e in roster]}",
            errors,
        )
        check(
            tp["b"]["station"] != tp["c"]["station"],
            f"stations clientes distinctes : {tp['b']['station']} / {tp['c']['station']}",
            errors,
        )
        for label, side in (("B", tp["b"]), ("C", tp["c"])):
            names = [r["name"] for r in side["rows"]]
            pcs = [r["pc"] for r in side["rows"]]
            slots = [r["slot"] for r in side["rows"]]
            check(
                names == ["Wireless Controller", "Wireless Controller"]
                and slots == ["Joueur 1", "Joueur 2"]
                and {p.replace("Pseudo : ", "") for p in pcs} == {"Gen1", "Gigafed"},
                f"page {label} voit les 2 joueurs/pseudos : {list(zip(slots, names, pcs))}",
                errors,
            )
            check(
                sum(1 for r in side["rows"] if r["local"]) == 1,
                f"page {label} : une seule ligne locale (sa manette)",
                errors,
            )
        check(
            "Joueur 1" in (tp["b"].get("indicator") or "")
            and "Joueur 2" in (tp["c"].get("indicator") or ""),
            f"indicateurs par slot global : B={tp['b'].get('indicator')!r} C={tp['c'].get('indicator')!r}",
            errors,
        )
        check(
            st.get("pads", {}) and "1" in st.get("pads", {}) and "2" in st.get("pads", {}),
            f"deux manettes virtuelles distinctes côté serveur : {st.get('pads')}",
            errors,
        )

        # Isolation des messages par poste
        iso = steps["isolation"]
        key_b = tp["b"]["station"]
        key_c = tp["c"]["station"]
        pad_b = [m for m in iso["logB1"] if m.get("t") == "pad" and m.get("b", [0])[0] == 1]
        check(
            len(pad_b) >= 1
            and all(m.get("station_id") == key_b for m in pad_b)
            and all("wireless-controller-" in m.get("key", "") and m.get("key", "").endswith("#1") for m in pad_b),
            f"B envoie A pour sa station : {pad_b[-1] if pad_b else None}",
            errors,
        )
        check(
            not any(m.get("t") == "pad" and m.get("station_id") == key_b for m in iso["logC1"]),
            "C n'émet aucun message de la station B",
            errors,
        )
        pad_c = [m for m in iso["logC2"] if m.get("t") == "pad" and m.get("b", [0, 0])[1] == 1]
        check(
            len(pad_c) >= 1 and all(m.get("station_id") == key_c for m in pad_c),
            f"C envoie B pour sa station : {pad_c[-1] if pad_c else None}",
            errors,
        )
        check(
            not any(m.get("t") == "pad" and m.get("station_id") == key_c for m in iso["logB2"]),
            "B n'émet aucun message de la station C",
            errors,
        )
        iso_roster = iso["status"].get("pad_roster", [])
        check(
            sorted(e["slot"] for e in iso_roster) == [1, 2],
            f"roster stable après pressions : {iso_roster}",
            errors,
        )

        # Renommage PC propagé
        rn = steps["renameB"]
        check(
            any(r["pc"] == "Pseudo : Salon Gen1" for r in rn["rowsC"]),
            f"renommage visible sur l'autre poste : {rn['rowsC']}",
            errors,
        )
        check(
            any(e["pc_name"] == "Salon Gen1" for e in rn["status"].get("pad_roster", [])),
            f"renommage propagé au serveur : {rn['status'].get('pad_roster')}",
            errors,
        )

        # Déconnexion du second poste
        ad = steps["afterDisconnect"]
        check(len(ad["status"].get("pad_roster", [])) == 1, f"roster après déconnexion : {ad['status'].get('pad_roster')}", errors)
        check(len(ad["rowsB"]) == 1 and ad["rowsB"][0]["pc"] == "Pseudo : Salon Gen1", f"ligne restante B : {ad['rowsB']}", errors)
        check(
            any(m.get("t") == "pad" and m.get("station_id") == key_b for m in ad["logB"]),
            "B continue d'envoyer sa manette après déconnexion de C",
            errors,
        )
        check((c.get("steps", {}).get("finalStatus", {}).get("pad_roster") or []) == [], "roster vide après déconnexions", errors)

        shot = Path(c.get("shots", {}).get("drag", ""))
        check(shot.is_file() and shot.stat().st_size > 2000, f"capture drag : {shot}", errors)

        summary = {
            "ok": not errors,
            "errors": errors,
            "page_errors": c.get("pageErrors", []),
            "cleaned_names": cleaned,
            "two_pcs_roster": roster,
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
