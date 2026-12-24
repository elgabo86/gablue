#!/usr/bin/python3
"""Tests TK-23 : le bouton Home/Guide ne doit pas ouvrir l'overlay de l'hôte.

La manette virtuelle uinput de Gshine est vue par `gpad-trigger` de Gablue :
`BTN_MODE` (bouton 16) est retiré des capacités et du mapping (vérifié aussi
par les tests unitaires Rust gamepad::tests::home_neutralise_et_mapping_boutons).
"""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PAD = (ROOT / "src" / "gamepad.rs").read_text(encoding="utf-8")


class TestHomeNeutralise(unittest.TestCase):
    def test_btn_mode_absent_des_capacites_et_du_mapping(self) -> None:
        start = PAD.index("const BUTTON_CODES")
        end = PAD.index("];", start)
        codes = PAD[start:end]
        self.assertNotIn("BTN_MODE", codes)
        for name in (
            "BTN_SOUTH",
            "BTN_EAST",
            "BTN_NORTH",
            "BTN_WEST",
            "BTN_TL",
            "BTN_TR",
            "BTN_SELECT",
            "BTN_START",
            "BTN_THUMBL",
            "BTN_THUMBR",
        ):
            self.assertIn(name, codes)
        start = PAD.index("const BTN_INDEX")
        end = PAD.index("];", start)
        mapping = PAD[start:end]
        self.assertNotIn("(16,", mapping)
        self.assertNotIn("BTN_MODE", mapping)
        for idx, name in (
            (0, "BTN_SOUTH"),
            (1, "BTN_EAST"),
            (2, "BTN_NORTH"),
            (3, "BTN_WEST"),
            (4, "BTN_TL"),
            (5, "BTN_TR"),
            (8, "BTN_SELECT"),
            (9, "BTN_START"),
            (10, "BTN_THUMBL"),
            (11, "BTN_THUMBR"),
        ):
            self.assertIn(f"({idx}, {name})", mapping)
        # capacités uinput dérivées de BUTTON_CODES
        self.assertIn("for &code in BUTTON_CODES", PAD)

    def test_source_neutralisation_documentee(self) -> None:
        self.assertIn("BTN_MODE", PAD)
        self.assertIn("gpad-trigger", PAD)
        # Le mapping ne lit que 0..15 (b[16] ignoré)
        self.assertIn("for &(idx, code) in BTN_INDEX", PAD)


if __name__ == "__main__":
    unittest.main()
