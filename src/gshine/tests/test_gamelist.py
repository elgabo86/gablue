#!/usr/bin/python3
"""Tests de la liste des jeux (config Gablue Manager/glauncher, scan, icônes)."""

from __future__ import annotations

import json
import os
from urllib.parse import quote
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = Path(__file__).resolve().parent
for _p in (ROOT, TESTS):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

from rust_common import GshineServer

RUST = (ROOT / "src" / "gamelist.rs").read_text(encoding="utf-8")
PNG = b"\x89PNG\r\n\x1a\n" + b"\x00" * 80


def temp_root(tag: str) -> Path:
    root = Path(tempfile.mkdtemp(prefix=f"gshine-games-{tag}-", dir=str(Path.home() / ".cache" / "opencode")))
    return root


class TestConfig(unittest.TestCase):
    def test_defaults_et_parse_rust(self) -> None:
        for needle in (
            "pub struct Config",
            "scan_depth: 3",
            "scan_skip: DEFAULT_SKIP",
            "pub fn parse_config",
            "pub fn load_config",
            "config.toml",
            "fn config_defauts_et_parse",
            "scan_dossiers_configurees_et_tri",
        ):
            self.assertIn(needle, RUST)
        self.assertIn('"drive_c"', RUST)
        self.assertIn("fn external_mounts_from", RUST)
        self.assertIn("fn scan_disques_et_mountinfo", RUST)
        self.assertIn("DISK_IGNORES", RUST)
        self.assertIn('"node_modules"', RUST)


class TestScanApi(unittest.TestCase):
    def setUp(self) -> None:
        self.root = temp_root("scan")
        self.games = self.root / "Jeux"
        self.games.mkdir(parents=True)
        (self.games / "sub").mkdir()
        (self.games / "a.lgp").write_bytes(b"x")
        (self.games / "sub" / "b.WGP").write_bytes(b"x")
        (self.games / "l1" / "l2").mkdir(parents=True)
        (self.games / "l1" / "l2" / "deep.lgp").write_bytes(b"x")
        (self.games / "l1" / "l2" / "l3").mkdir()
        (self.games / "l1" / "l2" / "l3" / "trop.lgp").write_bytes(b"x")
        (self.games / "drive_c").mkdir()
        (self.games / "drive_c" / "ignore.wgp").write_bytes(b"x")
        (self.games / ".cache").mkdir()
        (self.games / ".cache" / "hidden.wgp").write_bytes(b"x")
        (self.games / ".hidden.wgp").write_bytes(b"x")

    def tearDown(self) -> None:
        import shutil

        shutil.rmtree(self.root, ignore_errors=True)

    def test_scan_et_tri_endpoint_games(self) -> None:
        a = self.games / "a.lgp"
        b = self.games / "sub" / "b.WGP"
        deep = self.games / "l1" / "l2" / "deep.lgp"
        os.utime(a, (1000, 1000))
        os.utime(deep, (2000, 2000))
        os.utime(b, (3000, 3000))
        with GshineServer(game_dirs=[self.games, self.games], extra_env={"HOME": str(self.root)}) as srv:
            status, data = srv.json("/api/games")
            self.assertEqual(status, 200)
            games = data["games"]
            self.assertEqual([g["name"] for g in games], ["b", "deep", "a"])
            self.assertEqual([int(g["mtime"]) for g in games], [3000, 2000, 1000])
            kinds = {g["name"]: g["kind"] for g in games}
            self.assertEqual(kinds, {"a": "lgp", "b": "wgp", "deep": "lgp"})
            self.assertFalse(any("ignore" in g["path"] or "hidden" in g["path"] or "trop" in g["path"] for g in games))
        # scan_disks=false ne scanne pas les disques externes (couvert par Rust)
        with GshineServer(game_dirs=[], extra_env={"HOME": str(self.root)}) as srv:
            status, data = srv.json("/api/games")
            self.assertEqual(status, 200)
            self.assertEqual(data["games"], [])
            self.assertEqual(len(data["apps"]), 3)

    def test_applis_dans_la_liste(self) -> None:
        with GshineServer(game_dirs=[], extra_env={"HOME": str(self.root)}) as srv:
            status, data = srv.json("/api/games")
            self.assertEqual(status, 200)
            apps = data["apps"]
            self.assertEqual([a["name"] for a in apps], ["Jellyfin", "Gablue TV", "YouTube"])
            self.assertEqual([a["kind"] for a in apps], ["app", "app", "app"])
            self.assertEqual(
                [a["path"] for a in apps],
                ["app:jellyfin", "app:gablue-tv", "app:youtube"],
            )
            for a in apps:
                self.assertTrue(a["icon"].startswith("/apps/"), a)
                st, hdrs, body = srv.request(a["icon"])
                self.assertEqual(st, 200, a["icon"])
                ctype = hdrs.get("Content-Type") or hdrs.get("content-type") or ""
                self.assertIn("image/svg+xml", ctype, hdrs)
                self.assertIn(b"<svg", body)

    def test_serveur_et_page_exposent_la_liste(self) -> None:
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        server = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))
        self.assertIn("/api/games", server)
        self.assertIn("gamelist::list_games_value", server)
        self.assertIn("/api/games", js)
        self.assertIn("gamesList", js)
        self.assertIn('id="gamesList"', html)
        self.assertIn("gamesSort", js)
        self.assertIn('id="gamesSort"', html)
        self.assertIn("/api/game-icon", server)
        self.assertIn("/api/game-icon", js)
        self.assertIn("game-icon", html)
        self.assertIn("gamelist::game_icon", server)
        # Applis (Jellyfin, Gablue TV, YouTube) : liste séparée avec icônes.
        self.assertIn("list_apps", RUST)
        self.assertIn("app_command", RUST)
        self.assertIn("list_games_value", RUST)
        for needle in ("allApps", "app-row", "data.apps", "gamesSectionTitle", "Applis"):
            self.assertIn(needle, js)
        self.assertIn(".app-row", html)
        for name in ("jellyfin.svg", "gablue-tv.svg", "youtube.svg"):
            self.assertTrue((ROOT / "web" / "apps" / name).is_file(), name)


class TestIcones(unittest.TestCase):
    def test_slugify_et_helpers_rust(self) -> None:
        self.assertIn("pub fn slugify", RUST)
        self.assertIn("fn slugify_et_icones", RUST)
        self.assertIn("fn extraction_unsquashfs_et_marqueur_miss", RUST)
        self.assertIn("pack-icons", RUST)
        self.assertIn(".icon.png", RUST)
        self.assertIn("unsquashfs", RUST)
        self.assertIn('"-no-progress"', RUST)
        self.assertIn('"-cat"', RUST)
        self.assertIn(".miss", RUST)
        self.assertIn("valid_icon", RUST)

    def test_endpoint_icone_unsquashfs_et_repli(self) -> None:
        root = temp_root("icons")
        try:
            bin_dir = root / "bin"
            bin_dir.mkdir()
            counter = root / "appels.txt"
            script = bin_dir / "unsquashfs"
            script.write_text(
                "#!/bin/sh\n"
                f"echo x >> {counter}\n"
                "case \"$*\" in\n"
                "  *avec.lgp*) printf '\\211PNG\\r\\n\\032\\n' ; head -c 80 /dev/zero ;;\n"
                "  *) exit 1 ;;\n"
                "esac\n",
                encoding="utf-8",
            )
            script.chmod(0o755)
            avec = root / "avec.lgp"
            sans = root / "sans.wgp"
            replit = root / "Repli.lgp"
            fallback = root / "Repli fallback.wgp"
            for p in (avec, sans, replit, fallback):
                p.write_bytes(b"x")
            # icône de repli dans le cache glauncher (config cache_dir)
            glaucache = root / "glauncher"
            icons = glaucache / "pack-icons"
            icons.mkdir(parents=True)
            (icons / "repli-fallback.png").write_bytes(PNG)
            env = {
                "HOME": str(root),
                "PATH": f"{bin_dir}:{os.environ.get('PATH', '')}",
            }
            with GshineServer(game_dirs=[], extra_env=env) as srv:
                cfg = srv.tmp / "cfg" / "glauncher" / "config.toml"
                cfg.write_text(
                    'game_dirs = []\nscan_disks = false\ncache_dir = "' + str(glaucache) + '"\n',
                    encoding="utf-8",
                )
                # extraction .icon.png réelle via unsquashfs simulé
                st, hdrs, body = srv.request("/api/game-icon?path=" + quote(str(avec)))
                self.assertEqual(st, 200, body[:200])
                self.assertTrue(hdrs.get("Content-Type", "").startswith("image/png") or hdrs.get("content-type", "").startswith("image/png"))
                self.assertEqual(body, PNG)
                cache_dir = srv.tmp / "cache" / "opencode" / "gshine" / "game-icons"
                self.assertTrue(list(cache_dir.glob("*.png")))
                # second appel : cache propre, pas de nouvel appel unsquashfs
                avant = counter.read_text().count("x")
                st, _h, body = srv.request("/api/game-icon?path=" + quote(str(avec)))
                self.assertEqual((st, body), (200, PNG))
                self.assertEqual(counter.read_text().count("x"), avant)
                # sans icône dans le pack : 404 puis marqueur .miss (pas de rappel)
                st, _h, _b = srv.request("/api/game-icon?path=" + quote(str(sans)))
                self.assertEqual(st, 404)
                avant = counter.read_text().count("x")
                st, _h, _b = srv.request("/api/game-icon?path=" + quote(str(sans)))
                self.assertEqual(st, 404)
                self.assertEqual(counter.read_text().count("x"), avant)
                # repli glauncher pack-icons puis cache propre
                st, _h, body = srv.request("/api/game-icon?path=" + quote(str(fallback)))
                self.assertEqual((st, body), (200, PNG))
                # extension refusée / chemin absent
                self.assertEqual(srv.request("/api/game-icon?path=/tmp/pas_un_paquet.txt")[0], 404)
                self.assertEqual(srv.request("/api/game-icon?path=x.lgp")[0], 404)
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)


if __name__ == "__main__":
    unittest.main()
