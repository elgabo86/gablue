#!/usr/bin/python3
"""Tests de l'interface (TK-13) : styles, panneaux repliables et persistance."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))


class TestUiPanneauxEtStyles(unittest.TestCase):
    def test_html_panneaux_et_toggles(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        for needle in (
            'id="toggleGamesBtn"',
            'aria-controls="gamesPanel"',
            'id="gamesPanel"',
            'id="chatPanel"',
            'id="chatBtn"',
            'aria-controls="chatPanel"',
            'id="fsBtn"',
            'id="launchBtn"',
            "aside#gamesPanel[hidden]",
            "aside#chatPanel[hidden]",
            "button:focus-visible",
            "--accent:",
            "--radius",
            "@media (max-width: 720px)",
            "object-fit: contain",
            "body.fs-hide-ui header",
            "body.fs-hide-ui aside#gamesPanel",
            "body.fs-hide-ui main",
            "grid-template-columns: 300px minmax(0, 1fr)",
            "display: contents",
            '"brand primary"',
            '"tools tools"',
            "body.fs-mode:not(.fs-hide-ui) header { display: grid; }",
            'id="mobileHeaderTools"',
            'id="rotateBtn"',
            'id="touchPadFloatBtn"',
            'id="mobileGameBtn"',
            'id="mobileGameBtnLabel"',
            'id="gamesCloseBtn"',
        ):
            self.assertIn(needle, html)

    def test_js_toggles_persistance_et_hooks(self) -> None:
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        for needle in (
            "toggleGamesBtnEl",
            "setGamesOpen",
            "setChatOpen",
            "readPanelPref",
            "writePanelPref",
            "gshine.panels.games",
            "gshine.panels.chat",
            "aria-expanded",
            "__gshinePanelsState",
            "__lgpWebstreamPanelsState",
            "syncFullscreenUi",
            "fs-mode",
            "fs-hide-ui",
            "__gshineFullscreenState",
            "fullscreenchange",
            "toggleMobileOrientation",
            "updateMobileGameToolsUi",
            "__gshineMobileUiState",
            "screen.orientation.lock",
            'classList.toggle("games-closed"',
            "updateMobileGameButton",
        ):
            self.assertIn(needle, js)
        self.assertNotIn("innerHTML", js)
        # La vidéo reste dans main flexible (pas de largeur fixe).
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        self.assertIn("main {\n      flex: 1;", html)


    def test_js_multiview_autoconnect_et_autoplay(self) -> None:
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        for needle in (
            "idleStatusPoll",
            "setInterval(idleStatusPoll, 1000)",
            "function playVideo()",
            "audioMutedByPolicy",
            "markUserGesture",
            "pointerdown",
            "resumeWsAudio",
            "wsAudioCtx",
            "muted: video.muted",
            "audioMutedByPolicy,",
        ):
            self.assertIn(needle, js)
        # Plus de lecture vidéo WebRTC autoplay : l'audio WS reprend au geste.
        self.assertNotIn("RTCPeerConnection", js)
        self.assertTrue((ROOT / "tests/multiview_headless.py").is_file())
        self.assertTrue((ROOT / "tests/multiview_headless.mjs").is_file())


if __name__ == "__main__":
    unittest.main()
