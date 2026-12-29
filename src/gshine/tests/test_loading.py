#!/usr/bin/python3
"""Tests TK-15 : overlay de chargement, effacement vidéo et fin naturelle."""

from __future__ import annotations

import asyncio
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace

ROOT = Path(__file__).resolve().parent.parent
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

import server  # noqa: E402


class TestFinNaturelle(unittest.TestCase):
    def test_fin_naturelle_rust(self) -> None:
        mgr = (ROOT / "src" / "manager.rs").read_text(encoding="utf-8")
        srv = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))
        for needle in (
            "poll_exit",
            "last_exit_code",
            "process_exit",
        ):
            self.assertIn(needle, mgr + srv)
        for needle in (
            "handle_natural_stop",
            "process_exit",
            "close_sessions",
            "broadcast_json",
        ):
            self.assertIn(needle, srv)
        # la boucle de surveillance (main.rs) appelle la fin naturelle
        main = (ROOT / "src" / "main.rs").read_text(encoding="utf-8")
        self.assertIn("poll_exit()", main)
        self.assertIn("handle_natural_stop(code).await", main)


class TestOverlayStatic(unittest.TestCase):
    def test_html_overlay_et_spinner(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        for needle in (
            'id="videoOverlay"',
            'id="videoSpinner"',
            'id="videoOverlayTitle"',
            'id="videoOverlayDetail"',
            "class=\"videoWrap\"",
            ".videoOverlay[hidden]",
            "@keyframes videoSpin",
            "pointer-events: none",
            "prefers-reduced-motion",
        ):
            self.assertIn(needle, html)

    def test_stats_flux_libelles_clairs(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        for needle in (
            ">Image totale</span>",
            'id="ssTransport"',
            ">Réseau image</span>",
            ">Décodage</span>",
            ">Affichage</span>",
            ">Réseau A/R</span>",
            ">Audio</span>",
            ">Entrées</span>",
            ">File décodeur (img)</span>",
            ">Images ignorées</span>",
            'id="streamStatsGraph"',
            ">30 s · image</span>",
            "rouge = saccade",
        ):
            self.assertIn(needle, html)
        for needle in (
            "streamStatsSampleMedian",
            "streamStatsAudioLatencyMs",
            "ssTransportEl",
            "ssDecodeEl",
            "ssPresentEl",
            "ssAudioEl",
            "ssInputEl",
            "wsTransportSamples",
            "wsDecodeSamples",
            "drawStreamStatsGraph",
            "streamStatsHistory",
            "stream_stats",
            "input_ack",
            "maybeAttachInputProbe",
            "startWsLoopLagMonitor",
            "stopWsLoopLagMonitor",
            "WS_AUDIO_TARGET_AHEAD_S",
            "WS_AUDIO_RATE_MAX",
            "wsAudioAheadSmoothS",
            "wsAudioRate",
            "<1 ms",
        ):
            self.assertIn(needle, js)

    def test_js_etats_video(self) -> None:
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        for needle in (
            "setVideoUi",
            "clearVideoFrame",
            "armVideoFrameWatch",
            "maybeMarkVideoPlaying",
            "closeWsMedia",
            "blackenWsCanvas",
            "showVideoLoading",
            "showVideoWaiting",
            "resetVideoStopped",
            "\"Jeu terminé\"",
            "\"Arrêté\"",
            "process_exit",
            "Flux interrompu",
            "__gshineVideoUi",
            "__lgpWebstreamVideoUi",
        ):
            self.assertIn(needle, js)

    def test_serveur_notifie_les_spectateurs(self) -> None:
        srv = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))
        self.assertIn("handle_natural_stop", srv)
        self.assertIn('"reason": "process_exit"', srv)
        self.assertIn("mgr.stop().await", srv)
        self.assertIn("self.hub.close_sessions()", srv)


if __name__ == "__main__":
    unittest.main()
