#!/usr/bin/python3
"""Preuve headless TK-16 : MangoHud masqué par défaut, visible si activé.

Démarre un serveur Gshine avec `tests/input_game.py` (fond uni sombre) via
GSHINE_TEST_LAUNCH_CMD, pilote `tests/mangohud_headless.mjs` (Playwright) :
lancement par défaut (case décochée) puis relance avec MangoHud coché. Compare
les captures vidéo (pixels clairs dans la zone overlay) et les logs serveur
(env `MANGOHUD=1` uniquement, sans `--mangoapp`).

Usage : .venv/bin/python tests/mangohud_headless.py [--json-out fichier]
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

from PIL import Image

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


def bright_stats(path: Path) -> dict:
    img = Image.open(path).convert("RGB")
    w, h = img.size
    px = img.load()
    bright = 0
    colored = 0
    total = 0
    roi_bright = 0
    roi_colored = 0
    for y in range(h):
        for x in range(w):
            r, g, b = px[x, y]
            total += 1
            bri = max(r, g, b) > 90
            col = max(r, g, b) - min(r, g, b) > 40
            if bri:
                bright += 1
            if col:
                colored += 1
            if x < 200 and y < 90:
                if bri:
                    roi_bright += 1
                if col:
                    roi_colored += 1
    return {
        "size": [w, h],
        "bright": bright,
        "colored": colored,
        "total": total,
        "roi_bright": roi_bright,
        "roi_colored": roi_colored,
    }


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--json-out")
    args = ap.parse_args()

    tmp = Path(tempfile.mkdtemp(prefix="gshine-mangohud-", dir=str(Path.home() / ".cache/opencode")))
    games_dir = tmp / "games"
    games_dir.mkdir(parents=True)
    (games_dir / "Test.lgp").write_bytes(b"x")
    cfg = tmp / "cfg" / "glauncher"
    cfg.mkdir(parents=True)
    (cfg / "config.toml").write_text(
        f'game_dirs = ["{games_dir}"]\nscan_disks = false\n', encoding="utf-8"
    )
    # XDG_CONFIG_HOME pointe vers tmp/cfg : pas de MangoHud.conf utilisateur.
    server_log = tmp / "server.log"
    port = free_port()
    py = ROOT / ".venv" / "bin" / "python"
    if not py.exists():
        py = Path(sys.executable)
    env = dict(os.environ)
    env["GSHINE_NO_TUNNEL"] = "1"
    env["XDG_CONFIG_HOME"] = str(tmp / "cfg")
    env["XDG_CACHE_HOME"] = str(tmp / "cache")
    env["GSHINE_TEST_LAUNCH_CMD"] = "/usr/bin/vkcube"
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
            "high",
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
            print("mangohud: serveur non prêt", file=sys.stderr)
            print(server_log.read_text(errors="replace")[-2000:], file=sys.stderr)
            return 1
        node_env = dict(os.environ)
        node_env.setdefault("PLAYWRIGHT_MODULE_DIR", str(Path.home() / ".cache/opencode/pw"))
        node_env.setdefault(
            "PLAYWRIGHT_BROWSERS_PATH",
            str(Path.home() / ".cache/opencode/ms-playwright"),
        )
        node_env["TEST_BASE"] = f"http://127.0.0.1:{port}"
        node_env["MANGOHUD_SCREENSHOT_DIR"] = str(Path.home() / ".cache/opencode")
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "mangohud_headless.mjs")],
            cwd=str(ROOT),
            env=node_env,
            capture_output=True,
            text=True,
            timeout=150,
        )
        if r.returncode != 0:
            print("mangohud: échec client", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            print(r.stderr[-3000:], file=sys.stderr)
            print(server_log.read_text(errors="replace")[-4000:], file=sys.stderr)
            return 1
        line = next((l for l in r.stdout.splitlines() if l.startswith("MANGOHUD_JSON ")), None)
        if line is None:
            print("mangohud: sortie client illisible", file=sys.stderr)
            print(r.stdout[-4000:], file=sys.stderr)
            return 1
        c = json.loads(line[len("MANGOHUD_JSON ") :])
        steps = c["steps"]
        errors: list[str] = []
        check(not c.get("error"), "client sans erreur", errors)
        if c.get("error"):
            print(c["error"], file=sys.stderr)
        check(c.get("pageErrors") == [], "aucune erreur JS page", errors)

        init = steps["initial"]
        check(init["checked"] is False, "case MangoHud décochée par défaut", errors)
        check(init["settings"].get("mangohud") is False, f"réglage initial : {init['settings']}", errors)
        check(c["status0"]["settings"].get("mangohud") is False, "/api/status mangohud=false par défaut", errors)

        toggled = steps["toggled"]
        check(toggled["checked"] is True, "case MangoHud cochée", errors)
        check(toggled["settings"].get("mangohud") is True, f"réglage activé : {toggled['settings']}", errors)

        launches = c.get("launchLog", [])
        check(len(launches) == 2, f"deux messages launch : {len(launches)}", errors)
        if len(launches) >= 2:
            check(launches[0].get("mangohud") is False, f"launch 1 mangohud=false : {launches[0]}", errors)
            check(launches[1].get("mangohud") is True, f"launch 2 mangohud=true : {launches[1]}", errors)

        check(c["statusOff"]["settings"].get("mangohud") is False, "status run off mangohud=false", errors)
        check(c["statusOn"]["settings"].get("mangohud") is True, "status run on mangohud=true", errors)

        off_path = Path(c["shots"]["off"])
        on_path = Path(c["shots"]["on"])
        check(off_path.is_file() and off_path.stat().st_size > 2000, f"capture off : {off_path}", errors)
        check(on_path.is_file() and on_path.stat().st_size > 2000, f"capture on : {on_path}", errors)
        off_stats = bright_stats(off_path)
        on_stats = bright_stats(on_path)
        check(off_stats["size"] == [640, 360], f"taille capture off : {off_stats['size']}", errors)
        check(on_stats["size"] == [640, 360], f"taille capture on : {on_stats['size']}", errors)
        # vkcube : le cube reste au centre ; la zone haut-gauche (0..200 x 0..90)
        # ne contient que l'overlay MangoHud quand il est activé.
        check(
            off_stats["roi_bright"] < 300 and off_stats["roi_colored"] < 150,
            f"aucun overlay par défaut (zone haut-gauche) : {off_stats}",
            errors,
        )
        check(
            on_stats["roi_bright"] > off_stats["roi_bright"] + 400,
            f"overlay visible quand activé : off={off_stats['roi_bright']} on={on_stats['roi_bright']} pixels clairs",
            errors,
        )
        check(
            on_stats["roi_colored"] > off_stats["roi_colored"] + 400,
            f"couleurs overlay : off={off_stats['roi_colored']} on={on_stats['roi_colored']}",
            errors,
        )

        srv_text = server_log.read_text(errors="replace")
        check(srv_text.count("--mangoapp") == 0, f"aucun --mangoapp (un seul overlay via MANGOHUD=1) : {srv_text.count('--mangoapp')}", errors)
        check("mangohud=False" in srv_text and "mangohud=True" in srv_text, "logs des deux runs avec mangohud=False/True", errors)
        check(
            "lancement gamescope headless :" in srv_text
            and srv_text.count("--mangoapp") == 0,
            "commande gamescope tracée",
            errors,
        )

        summary = {
            "ok": not errors,
            "errors": errors,
            "page_errors": c.get("pageErrors", []),
            "off": off_stats,
            "on": on_stats,
            "launch_log": launches,
            "shots": c["shots"],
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
