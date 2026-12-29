#!/usr/bin/python3
"""Tests TK-16 : option MangoHud dans le flux (cachée par défaut)."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = Path(__file__).resolve().parent
for _p in (ROOT, TESTS):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

from rust_common import GshineServer


class TestCommandeEtEnvMangoHud(unittest.TestCase):
    def test_commande_gamescope_sans_mangoapp(self) -> None:
        mgr = (ROOT / "src" / "manager.rs").read_text(encoding="utf-8")
        sinh = (ROOT / "core" / "src" / "settings.rs").read_text(encoding="utf-8")
        # un seul overlay : MANGOHUD=1 côté jeu, jamais --mangoapp sur gamescope
        self.assertNotIn('full.push("--mangoapp"', mgr)
        self.assertIn('full.push("--".to_string())', mgr)
        # défaut désactivé
        self.assertIn("mangohud: false", sinh)
        # tests unitaires Rust dédiés
        self.assertIn("fn commande_gamescope_mangohud_et_max_size", mgr)

    def test_env_masque_le_jeu_et_signale_l_option(self) -> None:
        mgr = (ROOT / "src" / "manager.rs").read_text(encoding="utf-8")
        # MangoHud est toujours préchargé (masqué par no_display=1 si décoché)
        # pour permettre la bascule dynamique Shift_R+F12 via XTest.
        self.assertIn('command.env("MANGOHUD", "1");', mgr)
        self.assertIn('command.env("GSHINE_MANGOHUD", "1");', mgr)
        self.assertIn('"no_display=0"', mgr)
        self.assertIn('"no_display=1"', mgr)
        self.assertIn('command.env("MANGOHUD_CONFIG", combined_cfg);', mgr)
        self.assertIn('"read_cfg"', mgr)

    def test_defaut_desactive_et_cli(self) -> None:
        main = (ROOT / "src" / "main.rs").read_text(encoding="utf-8")
        self.assertIn('"--mangohud" => mangohud = true', main)
        self.assertIn("let mut mangohud = false;", main)
        # via le binaire : /api/status expose le défaut puis --mangohud
        with GshineServer() as srv:
            st = srv.status()
            self.assertFalse(st["settings"]["mangohud"])
        with GshineServer(args=["--mangohud"]) as srv:
            st = srv.status()
            self.assertTrue(st["settings"]["mangohud"])


class TestFrontMangoHud(unittest.TestCase):
    def test_checkbox_et_transmission(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        mgr = (ROOT / "src" / "manager.rs").read_text(encoding="utf-8")
        sinh = (ROOT / "core" / "src" / "settings.rs").read_text(encoding="utf-8")
        main = (ROOT / "src" / "main.rs").read_text(encoding="utf-8")
        self.assertIn('id="mangoHudToggle"', html)
        self.assertIn('<input id="mangoHudToggle" type="checkbox">', html)
        self.assertIn("Afficher les perfs du jeu (MangoHud)</label>", html)
        self.assertNotIn("> Afficher les stats</label>", html)
        for needle in (
            "mangoHudToggleEl",
            "mangohud: !!(mangoHudToggleEl && mangoHudToggleEl.checked)",
            "settings.mangohud",
            "sendSettingsPatch({ mangohud:",
        ):
            self.assertIn(needle, js)
        for needle in (
            "build_gamescope_command",
            'command.env("MANGOHUD"',
            'command.env("MANGOHUD_CONFIG"',
            '"fps", "size", "max_size", "quality", "mangohud"',
        ):
            self.assertTrue(needle in mgr or needle in sinh, needle)
        self.assertIn("--mangohud", main)


if __name__ == "__main__":
    unittest.main()
