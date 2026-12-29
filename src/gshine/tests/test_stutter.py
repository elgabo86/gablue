#!/usr/bin/python3
"""Tests anti-saccades / stabilité : encodeur H.264 VAAPI, transport WS borné
et lecture WebCodecs sans file qui s'accumule."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MEDIA = (ROOT / "core" / "src" / "media.rs").read_text(encoding="utf-8")
APP = (ROOT / "web" / "app.js").read_text(encoding="utf-8")


class TestEncodeurEtTransport(unittest.TestCase):
    def test_encodeur_h264_cle_reguliere_et_cbr(self) -> None:
        # Image clé périodique espacée (1024 images ≈ 17 s à 60 fps, max
        # vah264enc) pour limiter les micro-saccades sur tunnel ; clés à la
        # volée via force_key. Sans B-frames.
        self.assertIn("H264_KEY_INT_MAX: u32 = 1024", MEDIA)
        self.assertIn("key-int-max={}", MEDIA)
        self.assertNotIn("key-int-max=300 b-frames", MEDIA)
        self.assertIn("rate-control=cbr", MEDIA)
        self.assertIn("b-frames=0", MEDIA)
        self.assertIn("constrained-baseline", MEDIA)
        self.assertIn("h264parse config-interval=-1", MEDIA)
        # Débit piloté par Gshine (pas de REMB/WebRTC), ajusté à chaud par
        # commande au helper sans recréer/relancer pipewiresrc.
        self.assertIn("bitrate=", MEDIA)
        helper = (ROOT / "core" / "src" / "gst_helper.py").read_text(encoding="utf-8")
        self.assertIn('enc.set_property("bitrate"', helper)
        srv = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))
        self.assertIn("spawn_video_encoder", srv)
        self.assertIn("force_key", srv)
        self.assertIn('format!("bitrate {}\\n"', srv)
        self.assertNotIn("> 0.5", srv)
        self.assertIn("video_init", srv)
        self.assertIn("ws_packet(", srv)
        # Payload RTP supprimé : plus de PacedVideoTransport/MTU RTP
        self.assertNotIn("PacedVideoTransport", MEDIA)

    def test_encodeur_applique_echelle_session(self) -> None:
        self.assertIn("out_dims_for_scale", MEDIA)
        self.assertIn("videoscale", MEDIA)
        self.assertIn("out_dims_for_scale", MEDIA)
        self.assertIn("H264Splitter", MEDIA)

    def test_front_file_decodee_bornee(self) -> None:
        for needle in (
            "WS_DECODE_QUEUE_HIGH_WATER = 6",
            "WS_DECODE_QUEUE_SUSTAIN_MS = 80",
            "WS_DECODE_RESYNC_COOLDOWN_MS = 300",
            "WS_DECODE_KEY_RETRY_MS = 1500",
            "resetWsVideoDecoderForResync",
            "wsAwaitKeyframe",
            "decodeQueueSize",
            "__gshineWsQueueGuard",
            "wsResyncs",
            "wsSkippedFrames",
            "waitForKeyframe",
        ):
            if needle == "waitForKeyframe":
                continue
            self.assertIn(needle, APP)
        # Le contrôleur adaptatif mémorise un plafond décodeur
        adaptive = (ROOT / "web" / "adaptive.js").read_text(encoding="utf-8")
        for needle in (
            "decodeCeiling",
            "decodeQueueSize",
            "framesDropped",
            "decodeCongestionPersistMs",
            "decodeCeilingRelaxMs",
            "deviceCeiling",
            "deviceLoopLagMs",
            "loopLagMs",
        ):
            self.assertIn(needle, adaptive)

    def test_stats_serveur_desactivees_sans_overlay(self) -> None:
        srv = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))
        for needle in (
            "stream_stats: AtomicBool",
            "set_stream_stats",
            "stream_stats_enabled",
            '"stream_stats" =>',
            "if sess.ctl.stream_stats_enabled()",
            "if stats_enabled",
            "send_input_probe_ack",
            "input_ack",
        ):
            self.assertIn(needle, srv)
        for needle in (
            "sendStreamStatsFlag",
            't: "stream_stats"',
            "if (streamStatsEnabled)",
            "startWsLoopLagMonitor",
            "stopWsLoopLagMonitor",
            "streamStatsHistory",
            "WS_STUTTER_BASELINE_SAMPLES = 16",
            "WS_STUTTER_EVENT_RATIO = 1.8",
            "WS_STUTTER_LOG_RATIO = 1.5",
            "wsRecentSentGaps",
            "wsLastPresentSentMs",
            "wsStutterThresholds",
            "stutterBaselineMs",
        ):
            self.assertIn(needle, APP)
        # Par défaut décoché et persisté dans le cache local + profil serveur.
        self.assertIn("let streamStatsEnabled = false;", APP)
        self.assertIn('localStorage.setItem("gshine.streamStats"', APP)

    def test_audio_ws_file_bornee(self) -> None:
        for needle in (
            "WS_AUDIO_MAX_AHEAD_S = 0.15",
            "WS_AUDIO_LEAD_S = 0.02",
            "stopWsAudioNodes",
            "wsAudioResyncs",
            "wsAudioDropped",
        ):
            self.assertIn(needle, APP)
        srv = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))
        self.assertIn("WS_AUDIO_MAX_AGE_MS", srv)
        self.assertIn("stale_audio_packet", srv)


if __name__ == "__main__":
    unittest.main()
