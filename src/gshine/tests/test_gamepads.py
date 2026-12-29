#!/usr/bin/python3
"""Tests du routage multi-manettes par slot (TK-6), côté Rust + front."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PAD = (ROOT / "src" / "gamepad.rs").read_text(encoding="utf-8")
SERVER = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))


class TestGamepadSet(unittest.TestCase):
    def test_slots_a_la_demande_et_validation(self) -> None:
        # comportement couvert aussi par gamepad::tests (trait PadDevice factice)
        for needle in (
            "pub fn slot_of",
            "MAX_GAMEPADS",
            "if slot < 1 || slot > MAX_GAMEPADS as i64",
            "pub fn apply_pad",
            "pub fn reset(",
            "pub fn close(",
            "pub fn slots(",
            "pub fn with_factory",
        ):
            self.assertIn(needle, PAD)
        self.assertIn("pub struct GamepadSet", PAD)
        self.assertIn("const MAX_GAMEPADS: u8 = 4;", PAD)

    def test_slot_par_defaut_compat_single(self) -> None:
        start = PAD.index("pub fn slot_of")
        end = PAD.index("\n    }", start)
        body = PAD[start:end]
        self.assertIn("msg.get(\"slot\")", body)
        self.assertIn("as_i64", body)
        self.assertIn("Value::Bool(_)", body)
        self.assertIn("unwrap_or(json!(1))", body)
        self.assertIn("1", body)


class TestFrontEtServeurMultiManettes(unittest.TestCase):
    def test_ui_et_protocole(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        for needle in ('id="padsList"', 'id="padsPanel"'):
            self.assertIn(needle, html)
        for needle in (
            "reorderPads",
            "pad-up",
            "pad-down",
            "Joueur ",
            "pad_reset",
            "slot",
            "__lgpWebstreamPadOrder",
            "readGamepad(gp, slot)",
            "OWN_PAD_MARKER",
            "isOwnVirtualPad",
            "!isOwnVirtualPad(p)",
            "isDs2xboxMirror",
            "045e-028e-Xbox 360 Controller",
        ):
            self.assertIn(needle, js)
        for needle in (
            "pub struct GamepadSet",
            "const MAX_GAMEPADS: u8 = 4;",
            '"pad_reset"',
            'status.insert("pads".into(), Value::Object(gp.slots()))',
            "apply_station_pad(",
            'pub const VIRTUAL_PAD_NAME: &str = "Xbox 360 Controller (Gshine)";',
            "VIRTUAL_PAD_NAME.as_bytes()",
            "vendor: if steam_identity { 0x28de } else { 0x045e }",
            "product: if steam_identity { 0x11ff } else { 0x028e }",
        ):
            self.assertTrue(needle in PAD or needle in SERVER or needle in PAD, needle)


if __name__ == "__main__":
    unittest.main()
