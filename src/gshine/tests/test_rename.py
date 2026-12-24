#!/usr/bin/python3
"""Tests du renommage de l'application en Gshine (TK-9)."""

from __future__ import annotations

import os
import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = Path(__file__).resolve().parent
for _p in (ROOT, TESTS):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

from rust_common import GshineServer, ensure_built


class TestRenommageGshine(unittest.TestCase):
    def test_interface_et_pages_gshine(self) -> None:
        index = (ROOT / "web/index.html").read_text(encoding="utf-8")
        login = (ROOT / "web/login.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        self.assertIn("<title>Gshine</title>", index)
        self.assertIn("<h1>Gshine</h1>", index)
        self.assertIn("<title>Gshine — connexion</title>", login)
        self.assertIn("<h1>Gshine</h1>", login)
        self.assertNotIn("lgp-webstream", index.lower())
        self.assertNotIn("lgp-webstream", login.lower())
        self.assertIn("Client Gshine", js)
        self.assertIn('const OWN_PAD_MARKER = "gshine"', js)
        self.assertIn('"gshine.rumble"', js)

    def test_docs_et_textes_gshine(self) -> None:
        for rel in ("README.md", "AGENTS.md", "check.sh", "tests/fake_game.py", "tests/test_static.py"):
            text = (ROOT / rel).read_text(encoding="utf-8")
            self.assertNotIn("lgp-webstream", text.lower(), rel)
        self.assertTrue((ROOT / "README.md").read_text(encoding="utf-8").startswith("# Gshine"))
        self.assertTrue((ROOT / "AGENTS.md").read_text(encoding="utf-8").startswith("# Gshine"))
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        self.assertIn("cd gablue/src/gshine", readme)
        self.assertIn("/usr/bin/gshine", readme)
        self.assertIn("Gshine — fake game", (ROOT / "tests/fake_game.py").read_text(encoding="utf-8"))

    def test_serveur_gshine_et_compat(self) -> None:
        src = "\n".join(p.read_text(encoding="utf-8") for p in sorted((ROOT / "src").glob("*.rs")))
        self.assertNotIn("lgp-webstream", src.lower())
        for needle in (
            "Gshine — streaming de jeux local",
            "Xbox 360 Controller (Gshine)",
            "gshine_session",
            "gshine-",
            "/CN=Gshine",
            "GSHINE_PASSWORD",
            "LGPWEB_PASSWORD",
            "GSHINE_TEST_LAUNCH_CMD",
            "LGPWEB_TEST_LAUNCH_CMD",
            "GSHINE_TEST_HOOKS",
            "LGPWEB_TEST_HOOKS",
            "GSHINE_GAME_PATH",
        ):
            self.assertTrue(needle in src, needle)
        wrapper = (ROOT / "server.py").read_text(encoding="utf-8")
        self.assertNotIn("lgp-webstream", wrapper.lower())

    def test_hooks_gshine_et_alias(self) -> None:
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        for name in (
            "SendPad",
            "PadOrder",
            "Pads",
            "ReorderPad",
            "ChatState",
            "ChatOpen",
            "TestRumble",
            "SetRumble",
            "RumbleState",
            "State",
            "PcInfo",
            "Stats",
            "Games",
            "Launch",
            "Stop",
            "CurrentGame",
            "Settings",
        ):
            self.assertIn(f"window.__gshine{name} =", js)
            self.assertIn(f"window.__lgpWebstream{name} = window.__gshine{name};", js)

    def test_env_gshine_prioritaire(self) -> None:
        # intégration réelle : GSHINE_PASSWORD prime sur l'ancien alias
        with GshineServer(extra_env={"GSHINE_PASSWORD": "nouveau", "LGPWEB_PASSWORD": "ancien"}) as srv:
            st, _h, body = srv.request("/auth", method="POST", headers={"X-Password": "ancien"})
            self.assertEqual(st, 401, body)
            st, _h, body = srv.request("/auth", method="POST", headers={"X-Password": "nouveau"})
            self.assertEqual(st, 200, body)
        with GshineServer(extra_env={"LGPWEB_PASSWORD": "ancien"}) as srv:
            st, _h, body = srv.request("/auth", method="POST", headers={"X-Password": "ancien"})
            self.assertEqual(st, 200, body)
        # Aide CLI : Gshine + GSHINE_PASSWORD.
        r = subprocess.run([str(ensure_built()), "--help"], capture_output=True, text=True, timeout=10)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("Gshine", r.stdout)
        self.assertIn("GSHINE_PASSWORD", r.stdout)

    def test_commande_test_gshine(self) -> None:
        mgr = (ROOT / "src" / "manager.rs").read_text(encoding="utf-8")
        # priorité au nouveau nom puis repli sur l'ancien alias, comme TestEnvGshine
        self.assertIn('std::env::var("GSHINE_TEST_LAUNCH_CMD")', mgr)
        i_new = mgr.index('std::env::var("GSHINE_TEST_LAUNCH_CMD")')
        i_legacy = mgr.index('std::env::var("LGPWEB_TEST_LAUNCH_CMD")', i_new)
        self.assertLess(i_new, i_legacy)
        self.assertIn('env("GSHINE_GAME_PATH"', mgr)

if __name__ == "__main__":
    unittest.main()
