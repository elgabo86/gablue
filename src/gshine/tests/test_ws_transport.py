#!/usr/bin/python3
"""Tests du transport WS binaire + WebCodecs (transport unique)."""

from __future__ import annotations

import asyncio
import json
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = Path(__file__).resolve().parent
for p in (ROOT, TESTS):
    if str(p) not in sys.path:
        sys.path.insert(0, str(p))

import websockets

from rust_common import GshineServer, ws_collect


class TestWsTransportHelpers(unittest.TestCase):
    def test_assets_webcodecs_et_badge(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        for needle in ('id="wsCanvas"', 'id="transportBadge"', "object-fit: contain"):
            self.assertIn(needle, html)
        for needle in (
            "new VideoDecoder(",
            "new AudioDecoder(",
            "EncodedVideoChunk",
            "EncodedAudioChunk",
            "handleWsBinary",
            "__gshineTransport",
            "transportMode",
            'ws.binaryType = "arraybuffer"',
            't: "keyframe"',
            "prepareReplaceSurface",
            "blackenWsCanvas",
            "wsSuppressRender",
            "replaceSurfaceCleared",
            "canvasNonBlack",
            "WS_DECODE_QUEUE_HIGH_WATER",
            "resetWsVideoDecoderForResync",
            "wsAwaitKeyframe",
            "__gshineWsQueueGuard",
            "MOBILE_DEFAULT_SETTINGS",
            "__gshineClientProfile",
            "WS_AUDIO_MAX_AHEAD_S",
            "stopWsAudioNodes",
            "audioResyncs",
            "__gshineTestAudioChunk",
            "transportBadgeEl.hidden = true",
        ):
            self.assertIn(needle, js)
        for needle in ("rtcOffer", "RTCPeerConnection", "createOffer", "srcObject = new MediaStream"):
            self.assertNotIn(needle, js)

    def test_server_ws_branche_rust(self) -> None:
        src = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))
        media = (ROOT / "core" / "src" / "media.rs").read_text(encoding="utf-8")
        main = (ROOT / "src" / "main.rs").read_text(encoding="utf-8")
        for needle in (
            "ws_packet(1,",
            "ws_packet(2,",
            "ws_ping",
            "ws_pong",
            "keyframe",
            "/api/transport",
            "ws_packet",
            "video_init",
            "audio_init",
        ):
            self.assertTrue(needle in (src + media) or needle in main, needle)
        self.assertIn('"ws"', main)
        self.assertIn("transport WebRTC supprimé", main)
        # en-tête binaire <BIdB (14 octets)
        self.assertIn("out.push(kind)", media)
        self.assertIn("seq.to_le_bytes()", media)
        self.assertIn("sent_ms.to_le_bytes()", media)

    def test_ws_initial_messages_et_ping(self) -> None:
        async def run() -> None:
            with GshineServer(no_audio=False) as srv:
                status, data = srv.json("/api/transport")
                self.assertEqual(status, 200)
                self.assertEqual(data["transport"], "ws")
                self.assertEqual(data["transports"], ["ws"])
                async with websockets.connect(srv.ws_url) as ws:
                    msgs = await ws_collect(ws, duration=0.5)
                    types = [m.get("t") for m in msgs]
                    self.assertIn("game", types)
                    self.assertIn("quality", types)
                    self.assertIn("chat", types)
                    self.assertIn("roster", types)
                    self.assertIn("audio_init", types)
                    welcome = next(m for m in msgs if m.get("t") == "chat" and m.get("kind") == "welcome")
                    self.assertIn("id", welcome)
                    self.assertEqual(welcome["history"], [])
                    audio_init = next(m for m in msgs if m.get("t") == "audio_init")
                    self.assertEqual(audio_init["codec"], "opus")
                    self.assertEqual(audio_init["sampleRate"], 48000)
                    self.assertEqual(audio_init["channels"], 2)
                    self.assertFalse(any("offer" in json.dumps(m) for m in msgs))
                    await ws.send(json.dumps({"t": "ws_ping", "t0": 123}))
                    pong = None
                    for _ in range(10):
                        m = await ws.recv()
                        if isinstance(m, str):
                            d = json.loads(m)
                            if d.get("t") == "ws_pong":
                                pong = d
                                break
                    self.assertIsNotNone(pong)
                    self.assertEqual(pong["t0"], 123)
                    self.assertIsInstance(pong["ts"], (int, float))
                    await ws.send(json.dumps({"t": "keyframe"}))
                    await ws.send(json.dumps({"t": "ws_keyframe"}))

        asyncio.run(run())


if __name__ == "__main__":
    unittest.main()
