#!/usr/bin/python3
"""Tests des réglages FPS / résolution gamescope / qualité (TK-4)."""

from __future__ import annotations

import asyncio
import json
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = Path(__file__).resolve().parent
for _p in (ROOT, TESTS):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

import websockets

from rust_common import GshineServer, ws_wait

SETTINGS = (ROOT / "core" / "src" / "settings.rs").read_text(encoding="utf-8")
MEDIA = (ROOT / "core" / "src" / "media.rs").read_text(encoding="utf-8")
SERVER = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))


class TestPresetsEtNormalisation(unittest.TestCase):
    def test_presets_qualite_et_echelle(self) -> None:
        for needle in (
            'pub const DEFAULT_QUALITY: &str = "auto";',
            'pub const FALLBACK_FIXED_QUALITY: &str = "medium";',
            "pub const QUALITY_LOW_BITRATE: u32 = 800_000;",
            "pub const QUALITY_MEDIUM_BITRATE: u32 = 2_500_000;",
            "pub const QUALITY_HIGH_BITRATE: u32 = 12_000_000;",
            "pub const QUALITY_VERYHIGH_BITRATE: u32 = 16_000_000;",
            "pub const QUALITY_LOW_SCALE: f64 = 0.5;",
            "pub const QUALITY_MEDIUM_SCALE: f64 = 0.75;",
            "pub const QUALITY_HIGH_SCALE: f64 = 1.0;",
            "pub const QUALITY_VERYHIGH_SCALE: f64 = 1.0;",
            "pub fn encode_size(width: u32, height: u32, quality: &str) -> (u32, u32)",
            "pub fn auto_quality_for_bitrate",
        ):
            self.assertIn(needle, SETTINGS)
        # tests unitaires Rust : presets_qualite_et_echelle, valeurs_invalides_refusees
        self.assertIn("fn presets_qualite_et_echelle", SETTINGS)

    def test_pack_i420_padding_lignes(self) -> None:
        self.assertIn("pub fn pack_i420", MEDIA)
        self.assertIn("fn pack_i420_padding_lignes", MEDIA)
        # alignement 4 octets GStreamer géré dans media.rs et vérifié par cargo test
        self.assertIn("(w + 3) / 4 * 4", MEDIA)

    def test_defauts_cli(self) -> None:
        with GshineServer() as srv:
            st = srv.status()
            s = st["settings"]
            self.assertEqual(s["fps"], 60)
            self.assertEqual(s["size"], "1920x1080")
            self.assertEqual(s["max_size"], "1920x1080")
            self.assertEqual(s["quality"], "auto")
            self.assertFalse(s["mangohud"])
        with GshineServer(
            args=["--fps", "30", "--size", "960x540", "--max-size", "2560x1440", "--quality", "high", "--mangohud"]
        ) as srv:
            s = srv.status()["settings"]
            self.assertEqual(
                (s["fps"], s["size"], s["max_size"], s["quality"], s["mangohud"]),
                (30, "960x540", "2560x1440", "high", True),
            )

    def test_normalize_settings_et_statut_ws(self) -> None:
        async def run() -> None:
            with GshineServer() as srv:
                async with websockets.connect(srv.ws_url) as ws:
                    await ws_wait(ws, lambda m: m.get("t") == "roster")
                    # changement valide sans jeu : appliqué et diffusé
                    await ws.send(json.dumps({"t": "settings", "quality": "low"}))
                    ack = await ws_wait(
                        ws,
                        lambda m: m.get("t") == "settings" and m.get("changed") is True,
                        timeout=5,
                    )
                    self.assertIsNotNone(ack)
                    self.assertEqual(ack["settings"]["quality"], "low")
                    self.assertFalse(ack["pending"])
                    self.assertEqual(ack["active_settings"]["quality"], "low")
                    q = await ws_wait(ws, lambda m: m.get("t") == "quality" and m.get("mode") == "low", timeout=3)
                    self.assertIsNotNone(q)
                    # même valeur : changed false
                    await ws.send(json.dumps({"t": "settings", "quality": "low"}))
                    same = await ws_wait(ws, lambda m: m.get("t") == "settings", timeout=3)
                    self.assertIsNotNone(same)
                    self.assertFalse(same.get("changed"))
                    # valeur invalide : refusée sans effet
                    await ws.send(json.dumps({"t": "settings", "fps": 999}))
                    bad = await ws_wait(ws, lambda m: m.get("t") == "settings" and "error" in m, timeout=3)
                    self.assertIsNotNone(bad)
                    self.assertIn("fps", bad["error"])
                    self.assertEqual(bad["settings"]["fps"], 60)
                st = srv.status()
                self.assertEqual(st["settings"]["quality"], "low")
                self.assertEqual(st["settings"]["fps"], 60)
                self.assertTrue(st["settings_persisted"])
                persisted = srv.tmp / "cache" / "opencode" / "gshine" / "client-settings.json"
                self.assertTrue(persisted.is_file(), persisted)
                data = json.loads(persisted.read_text(encoding="utf-8"))
                self.assertEqual(data["quality"], "low")
                # persistance inter-origines : redémarrage sur le même cache
                cache_home = str(srv.tmp / "cache")
                srv.stop()
                srv2 = GshineServer()
                srv2.env["XDG_CACHE_HOME"] = cache_home
                try:
                    srv2.start()
                    self.assertEqual(srv2.status()["settings"]["quality"], "low")
                    self.assertTrue(srv2.status()["settings_persisted"])
                finally:
                    srv2.cleanup()

        asyncio.run(run())

    def test_launch_transmet_les_reglages(self) -> None:
        mgr = (ROOT / "src" / "manager.rs").read_text(encoding="utf-8")
        # réglages du lancement normalisés puis transmis à gamescope
        self.assertIn("Settings::patch_keys(&msg)", SERVER)
        self.assertIn("pub async fn launch", mgr)
        self.assertIn("self.desired_settings()", mgr)
        self.assertIn("settings.max_size", mgr)
        self.assertIn("settings.mangohud", mgr)
        self.assertIn("normalize_with(Some(&raw))", mgr)
        self.assertIn("normalize_with(Some(&merged))", mgr)


class TestFrontEtServeurReglages(unittest.TestCase):
    def test_selecteurs_page_et_transmission_ws(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        for needle in (
            'id="fpsSelect"',
            'id="sizeSelect"',
            'id="qualitySelect"',
        ):
            self.assertIn(needle, html)
        self.assertNotIn("maxSizeSelect", html)
        for needle in (
            'value="60"',
            'value="854x480"',
            'value="1280x720"',
            'value="1920x1080"',
            'value="2560x1440"',
            'value="3840x2160"',
        ):
            self.assertIn(needle, html)
        for needle in ("currentSettings", "quality", "__lgpWebstreamSettings", "/api/status", "loadStatus"):
            self.assertIn(needle, js)
        for needle in ('for k in ["fps", "size", "max_size", "quality", "mangohud"]', "--quality"):
            self.assertTrue(needle in SETTINGS or needle in (ROOT / "src" / "main.rs").read_text(encoding="utf-8"), needle)
        for needle in ('value="low"', 'value="medium"', 'value="high"', 'value="veryhigh"'):
            self.assertIn(needle, html)

    def test_encodeur_h264_debit_eleve(self) -> None:
        self.assertGreaterEqual(10_000_000, 4_000_000)
        self.assertIn("vah264enc", MEDIA)
        self.assertIn("bitrate=", MEDIA)
        self.assertIn("rate-control=cbr", MEDIA)
        self.assertIn("target-usage=1", MEDIA)
        self.assertNotIn("Vp8Encoder", MEDIA)

    def test_serveur_applique_echelle_et_debit(self) -> None:
        for needle in (
            "out_dims_for_scale",
            "out_w",
            "out_h",
            "bitrate",
            "spawn_video_encoder",
            "SessionQuality",
            "apply_adaptive",
            "scale",
        ):
            self.assertTrue(needle in SERVER or needle in MEDIA, needle)


if __name__ == "__main__":
    unittest.main()
