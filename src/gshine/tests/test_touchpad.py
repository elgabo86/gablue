#!/usr/bin/python3
"""Tests TK-14 : indicateur de manette et manette tactile (statique)."""

from __future__ import annotations

import re
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))


class TestTouchPadStatic(unittest.TestCase):
    def test_html_controles_et_indicateur(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        for needle in (
            'id="touchPad"',
            'id="touchPadBtn"',
            'id="padStatus"',
            'class="padsStatus"',
            'data-tp-stick="left"',
            'data-tp-stick="right"',
            'data-tp-zone="left"',
            'data-tp-zone="right"',
            'class="tpSide tpSideLeft"',
            'class="tpSide tpSideRight"',
            'class="tpCenter"',
            ".touchPad[hidden]",
            "touch-action: none",
            "pointer-events: none",
            "--mobile-video-w:",
            "@media (max-width: 720px)",
        ):
            self.assertIn(needle, html)
        self.assertNotIn('id="tpModeBtn"', html)
        buttons = set(re.findall(r'data-tp-btn="(\d+)"', html))
        for idx in ("0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "12", "13", "14", "15"):
            self.assertIn(idx, buttons, f"bouton tactile {idx} absent")

    def test_js_controles_et_protocole(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        for needle in (
            "touchPadAutoVisible",
            "touchPadEffectiveVisible",
            "touchPadRosterActive",
            "touchPadClaimed",
            "touchPadSlot",
            "touchPadMessage",
            "sendTouchPad",
            "releaseTouchPadPointers",
            "bindTouchPadControls",
            "pointerdown",
            "pointermove",
            "pointerup",
            "pointercancel",
            "lostpointercapture",
            "setPointerCapture",
            "TOUCHPAD_DEADZONE",
            "applyDpad",
            "slideFace",
            "data-tp-zone",
            "data-tp-stick",
            "tpSide",
            "syncTouchPadAuto",
            "updatePadIndicator",
            "gshine.touchPad",
            "aria-expanded",
            "Manette tactile",
            "tactile : active",
            "tactile : masquée",
            "__gshineTouchPadState",
            "__gshineTouchPadSet",
            "__lgpWebstreamTouchPadState",
        ):
            self.assertIn(needle, js)
        # TK-51 : plus d'indicateur séparé ni de bouton dans le menu.
        self.assertNotIn('id="padIndicator"', html)
        self.assertNotIn('id="padIndicatorToggle"', html)
        self.assertNotIn("gshine.padIndicator", js)
        self.assertNotIn("setPadIndicatorVisible", js)
        # Le message tactile reprend exactement le format {t:"pad", slot, a, b, tr}.
        self.assertIn('t: "pad"', js)
        self.assertIn("touchPadButtons.slice()", js)
        self.assertIn("touchPadTriggers.map", js)
        # Pas de manette tactile par défaut si une manette physique est là,
        # ni avec une appli (Jellyfin/Gablue TV/YouTube) qui gère la manette
        # nativement : le bouton 🎮 permet de l'afficher au besoin.
        self.assertIn("padsSnapshot.length > 0", js)
        self.assertIn('currentGame.kind === "app"', js)
        # syncTouchPadAuto() est appelée par updateLaunchUi() avant
        # initTouchPad() : sans garde, TDZ sur TOUCHPAD_MAX_SLOT et page vide.
        self.assertIn("touchPadInitialized", js)
        self.assertIn("if (!touchPadInitialized) return;", js)


if __name__ == "__main__":
    unittest.main()
