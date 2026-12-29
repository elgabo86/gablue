#!/usr/bin/python3
"""Tests TK-17 : mode qualité auto (contrôleur JS + serveur par session)."""

from __future__ import annotations

import asyncio
import json
import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = Path(__file__).resolve().parent
for _p in (ROOT, TESTS):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

import websockets

from rust_common import GshineServer, ws_collect, ws_wait

SERVER = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))
SETTINGS = (ROOT / "core" / "src" / "settings.rs").read_text(encoding="utf-8")


class TestControleurJs(unittest.TestCase):
    def test_unitaire_node(self) -> None:
        r = subprocess.run(
            ["node", str(ROOT / "tests" / "adaptive_controller_test.cjs")],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            timeout=30,
        )
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("adaptive_controller_test: OK", r.stdout)


class TestServeurAdaptatif(unittest.TestCase):
    def test_helpers_et_qualite_auto(self) -> None:
        # seuils et bornes : couverts par settings::tests et server::tests
        for needle in (
            "pub fn auto_quality_for_bitrate",
            "AUTO_HIGH_THRESHOLD",
            "AUTO_MEDIUM_THRESHOLD",
            'pub const DEFAULT_QUALITY: &str = "auto";',
            'pub const FALLBACK_FIXED_QUALITY: &str = "medium";',
        ):
            self.assertIn(needle, SETTINGS)
        for needle in (
            "pub struct SessionQuality",
            "pub fn apply_adaptive",
            "AUTO_START_BITRATE",
            "AUTO_MAX_BITRATE",
            "AUTO_FLOOR_BITRATE",
            "fn session_fixe_et_adaptative",
        ):
            self.assertIn(needle, SERVER)

    def test_session_fixe_et_adaptative_ws(self) -> None:
        async def run() -> None:
            # mode auto : départ Moyenne puis adaptation/acquittement
            with GshineServer(args=["--quality", "auto"]) as srv:
                async with websockets.connect(srv.ws_url) as ws:
                    first_q = await ws_wait(ws, lambda m: m.get("t") == "quality", timeout=5)
                    self.assertIsNotNone(first_q)
                    self.assertEqual(first_q["mode"], "auto")
                    self.assertEqual(first_q["effective"], "medium")
                    self.assertEqual(first_q["bitrate"], 2_500_000)
                    self.assertAlmostEqual(first_q["scale"], 0.75)
                    await ws.send(json.dumps({"t": "adaptive", "bitrate": 1_225_000, "reasons": ["pertes"]}))
                    ack = await ws_wait(ws, lambda m: m.get("t") == "quality" and m.get("bitrate") == 1_225_000, timeout=5)
                    self.assertIsNotNone(ack)
                    self.assertEqual(
                        {k: ack[k] for k in ("t", "mode", "effective", "bitrate", "scale")},
                        {"t": "quality", "mode": "auto", "effective": "low", "bitrate": 1_225_000, "scale": 0.5},
                    )
                    await ws.send(json.dumps({"t": "adaptive", "bitrate": 99_000_000, "reasons": []}))
                    ack2 = await ws_wait(ws, lambda m: m.get("t") == "quality" and m.get("effective") == "veryhigh", timeout=5)
                    self.assertIsNotNone(ack2)
                    self.assertEqual(ack2["bitrate"], 16_000_000)
                    self.assertEqual(ack2["scale"], 1.0)
                    # valeurs invalides ignorées (pas de nouvel acquittement)
                    await ws.send(json.dumps({"t": "adaptive", "bitrate": "x"}))
                    await ws.send(json.dumps({"t": "adaptive", "bitrate": None}))
                    extra = await ws_collect(ws, duration=0.3)
                    self.assertFalse(any(m.get("t") == "quality" for m in extra))
            # cran fixe : aucun message adaptatif n'est acquitté
            with GshineServer(args=["--quality", "high"]) as srv:
                async with websockets.connect(srv.ws_url) as ws:
                    msgs = await ws_collect(ws, duration=0.4)
                    self.assertFalse(any(m.get("t") == "quality" for m in msgs))
                    await ws.send(json.dumps({"t": "adaptive", "bitrate": 1_225_000}))
                    extra = await ws_collect(ws, duration=0.3)
                    self.assertFalse(any(m.get("t") == "quality" for m in extra))

        asyncio.run(run())


class TestFrontAdaptatif(unittest.TestCase):
    def test_select_auto_controleur_et_ui(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        adaptive = (ROOT / "web" / "adaptive.js").read_text(encoding="utf-8")
        for needle in (
            '<option value="auto" selected>Auto</option>',
            'id="qualityEffective"',
            'src="/adaptive.js"',
        ):
            self.assertIn(needle, html)
        self.assertIn('<option value="medium">Moyenne</option>', html)
        self.assertIn('<option value="veryhigh">Très haute</option>', html)
        for needle in (
            "GshineAdaptive",
            "createController",
            "pollAdaptiveStats",
            "ws_ping",
            "ws_pong",
            "buildWsAdaptiveSample",
            "loopLagMs",
            "wsAdaptiveLastPollAt",
            "wsDecoderGraceUntil",
            "ADAPTIVE_SAMPLE_INTERVAL_MS = 250",
            "setInterval(pollAdaptiveStats, ADAPTIVE_SAMPLE_INTERVAL_MS)",
            "qualityEffective",
            't: "adaptive"',
            'typ === "quality"',
            "__gshineAdaptiveState",
            "__gshineAdaptiveFeed",
            "__lgpWebstreamAdaptiveState",
        ):
            self.assertIn(needle, js)
        for needle in (
            "decreaseFactor",
            "congestionPersistMs",
            "stableRecoverMs",
            "minChangeIntervalMs",
            "floorBitrate",
            "maxBitrate",
            "createController",
            "decodeCeilingRelaxMs",
            "deviceCeiling",
            "deviceLoopLagMs",
            "loopLagMs",
        ):
            self.assertIn(needle, adaptive)
        for needle in (
            '"adaptive"',
            "apply_adaptive",
            "apply_run_quality",
            "QUALITE",
            "quality_json_info",
            "SessionQuality",
            "ctl.sync_quality",
            'pub const DEFAULT_QUALITY: &str = "auto";',
        ):
            self.assertTrue(needle in SERVER or needle in SETTINGS, needle)

    def test_resolution_flux_par_spectateur(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        self.assertIn('id="streamSizeSelect"', html)
        self.assertIn("Résolution max du jeu", html)
        self.assertIn("Résolution flux", html)
        self.assertIn('t: "stream_size"', js)
        self.assertIn("gshine.streamSize", js)
        self.assertIn("set_stream_cap", SERVER)
        self.assertIn("stream_cap", SERVER)
        # FPS du flux par spectateur, distinct du FPS max du jeu.
        self.assertIn('id="streamFpsSelect"', html)
        self.assertIn("FPS max du jeu", html)
        self.assertIn("FPS flux", html)
        self.assertIn('t: "stream_fps"', js)
        self.assertIn("gshine.streamFps", js)
        self.assertIn("set_stream_fps", SERVER)
        self.assertIn("effective_stream_fps", SERVER)


if __name__ == "__main__":
    unittest.main()
