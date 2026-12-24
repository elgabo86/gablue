#!/usr/bin/python3
"""Tests TK-22 : choix de la résolution maximale gamescope (`max_size`)."""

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

MGR = (ROOT / "src" / "manager.rs").read_text(encoding="utf-8")
UTIL = (ROOT / "src" / "util.rs").read_text(encoding="utf-8")
SETTINGS = (ROOT / "src" / "settings.rs").read_text(encoding="utf-8")
MAIN = (ROOT / "src" / "main.rs").read_text(encoding="utf-8")


class TestResolutionMax(unittest.TestCase):
    def test_plafond_sans_agrandir(self) -> None:
        # cap_output_size : tests unitaires Rust complets (util::tests::parse_size_et_plafond)
        self.assertIn("pub const DEFAULT_MAX_SIZE: &str = \"1920x1080\";", SETTINGS)
        self.assertIn("pub fn cap_output_size", UTIL)
        for needle in (
            "(width.min(mw), height.min(mh))",
            "Err(_) => (width, height)",
        ):
            self.assertIn(needle, UTIL)

    def test_commande_gamescope_output_et_nested(self) -> None:
        for needle in (
            "pub fn build_gamescope_command",
            "let (out_w, out_h) = cap_output_size(width, height, max_size);",
            '"-W".to_string(),',
            "out_w.to_string(),",
            '"-w".to_string(),',
            "width.to_string(),",
        ):
            self.assertIn(needle, MGR)
        # défaut historique quand max_size absent : sortie = rendu
        self.assertIn("_ => (width, height),", UTIL)
        self.assertIn("pub fn cap_output_size(width: u32, height: u32, max_size: Option<&str>) -> (u32, u32)", UTIL)

    def test_cli_et_normalisation(self) -> None:
        with GshineServer() as srv:
            self.assertEqual(srv.status()["settings"]["max_size"], "1920x1080")
        with GshineServer(args=["--max-size", "2560x1440"]) as srv:
            self.assertEqual(srv.status()["settings"]["max_size"], "2560x1440")
        self.assertIn('"--max-size" => max_size = value_of(&argv, &mut i, "--max-size")?,', MAIN)
        self.assertIn("max_size: \"1920x1080\".into()", SETTINGS)

    def test_changement_max_size_pendant_jeu_en_attente_puis_relance(self) -> None:
        # Comportement couvert par les tests unitaires Rust du Manager :
        # résolution/fps/mangohud -> pending_settings puis plan de relance explicite.
        for needle in (
            "fn resolution_ou_fps_en_attente_puis_plan_de_relance",
            "fn reglages_sans_jeu_et_persistance",
            "fn pending_restart_plan",
            "pub async fn restart_pending",
            "pending_settings",
        ):
            self.assertIn(needle, MGR)
        self.assertIn("pending_restart", MGR)

    def test_front_et_serveur_max_size(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        for needle in (
            'id="sizeSelect"',
            "Résolution",
            '<option value="854x480">480p</option>',
            '<option value="1280x720">720p</option>',
            '<option value="1920x1080" selected>1080p</option>',
            '<option value="2560x1440">1440p</option>',
            '<option value="3840x2160">2160p</option>',
        ):
            self.assertIn(needle, html)
        self.assertNotIn("maxSizeSelect", html)
        for needle in (
            "const size = sizeSelect.value",
            "max_size: size",
            "sendSettingsPatch({ size, max_size: size })",
        ):
            self.assertIn(needle, js)
        self.assertNotIn("maxSizeSelect", js)
        for needle in (
            "DEFAULT_MAX_SIZE",
            "cap_output_size",
            "max_size",
            "--max-size",
        ):
            self.assertTrue(needle in MGR or needle in UTIL or needle in SETTINGS or needle in MAIN, needle)
        self.assertIn('for k in ["fps", "size", "max_size", "quality", "mangohud"]', SETTINGS)


if __name__ == "__main__":
    unittest.main()
