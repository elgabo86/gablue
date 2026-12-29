#!/usr/bin/python3
"""Tests de la vibration jeu → navigateur (TK-8), sans matériel."""

from __future__ import annotations

import asyncio
import json
import os
import subprocess
import sys
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = Path(__file__).resolve().parent
for _p in (ROOT, TESTS):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

import websockets

from rust_common import GshineServer, ws_collect, ws_wait

PAD = (ROOT / "src" / "gamepad.rs").read_text(encoding="utf-8")
SERVER = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))


class TestFFVersRumble(unittest.TestCase):
    def test_ff_normalisation_et_gain(self) -> None:
        # logique couverte par gamepad::tests (ff_play_stop_et_normalisation,
        # ff_continu_gain_et_inconnu, reset_relache_vibration_active)
        for needle in (
            "fn handle_ff_play",
            "fn handle_ff_upload",
            "fn handle_ff_erase",
            "fn release_ff",
            "const UI_END_FF_UPLOAD: libc::c_ulong = 0x406855c9;",
            "const UI_END_FF_ERASE: libc::c_ulong = 0x400c55cb;",
            "60000",
            "fn ff_play_stop_et_normalisation",
            "fn ff_continu_gain_et_inconnu",
            "fn reset_relache_vibration_active",
        ):
            self.assertIn(needle, PAD)
        self.assertIn("FF_GAIN", PAD)
        self.assertIn("FF_AUTOCENTER", PAD)

    def test_callback_route_par_slot_ws(self) -> None:
        async def run() -> None:
            with GshineServer(extra_env={"GSHINE_TEST_HOOKS": "1"}) as srv:
                async with websockets.connect(srv.ws_url) as ws:
                    await ws_wait(ws, lambda m: m.get("t") == "roster", timeout=5)
                    await ws.send(
                        json.dumps(
                            {
                                "t": "pads",
                                "station_id": "teststation",
                                "pc_name": "Test",
                                "pads": [{"key": "wireless#1", "name": "Wireless Controller"}],
                            }
                        )
                    )
                    roster = await ws_wait(
                        ws,
                        lambda m: m.get("t") == "roster" and any(e.get("station_id") == "teststation" for e in m.get("pads", [])),
                        timeout=5,
                    )
                    self.assertIsNotNone(roster)
                    entry = next(e for e in roster["pads"] if e["station_id"] == "teststation")
                    slot = entry["slot"]
                    self.assertEqual(slot, 1)
                    await ws.send(
                        json.dumps(
                            {
                                "t": "pad",
                                "station_id": "teststation",
                                "key": "wireless#1",
                                "a": [0, 0, 0, 0],
                                "b": [],
                                "tr": [0, 0],
                            }
                        )
                    )
                    deadline = time.time() + 3
                    path = None
                    while time.time() < deadline:
                        st = srv.status()
                        path = (st.get("pads") or {}).get(str(slot))
                        if path and path != "?":
                            break
                        await asyncio.sleep(0.05)
                    self.assertTrue(path and path != "?", f"manette virtuelle non créée: {st}")
                    await ws.send(json.dumps({"t": "test_rumble", "slot": slot, "strong": 0.8, "weak": 0.3, "duration": 250}))
                    msg = await ws_wait(ws, lambda m: m.get("t") == "rumble", timeout=5)
                    self.assertIsNotNone(msg)
                    self.assertEqual((msg["slot"], msg["strong"], msg["weak"], msg["duration"]), (slot, 0.8, 0.3, 250))
                    # retrait de la manette -> uinput fermé et retiré
                    await ws.send(json.dumps({"t": "pad_remove", "station_id": "teststation", "key": "wireless#1"}))
                    removed = await ws_wait(ws, lambda m: m.get("t") == "pad_removed", timeout=5)
                    self.assertIsNotNone(removed)
                    self.assertEqual(removed["slot"], slot)
                    self.assertNotIn(str(slot), srv.status().get("pads") or {})

        asyncio.run(run())


@unittest.skipUnless(
    os.path.exists("/dev/uinput") and os.access("/dev/uinput", os.W_OK),
    "uinput non accessible",
)
class TestFFReelUinput(unittest.TestCase):
    def test_upload_et_play_reel_emet_rumble(self) -> None:
        """Un client evdev séparé (comme le jeu) uploade et joue un effet réel
        sur la manette virtuelle du serveur Rust et le WS reçoit `rumble`."""

        async def run() -> None:
            with GshineServer() as srv:
                async with websockets.connect(srv.ws_url) as ws:
                    await ws_wait(ws, lambda m: m.get("t") == "roster", timeout=5)
                    await ws.send(
                        json.dumps(
                            {
                                "t": "pads",
                                "station_id": "teststation",
                                "pc_name": "Test",
                                "pads": [{"key": "wireless#1", "name": "Wireless Controller"}],
                            }
                        )
                    )
                    await ws_wait(
                        ws,
                        lambda m: m.get("t") == "roster" and any(e.get("station_id") == "teststation" for e in m.get("pads", [])),
                        timeout=5,
                    )
                    await ws.send(
                        json.dumps(
                            {
                                "t": "pad",
                                "station_id": "teststation",
                                "key": "wireless#1",
                                "a": [0, 0, 0, 0],
                                "b": [],
                                "tr": [0, 0],
                            }
                        )
                    )
                    deadline = time.time() + 3
                    path = None
                    while time.time() < deadline:
                        path = (srv.status().get("pads") or {}).get("1")
                        if path and path != "?":
                            break
                        await asyncio.sleep(0.05)
                    self.assertTrue(path and path != "?", "manette virtuelle non créée")
                    client = r"""
import sys, time
from evdev import InputDevice, ecodes, ff
dev = InputDevice(sys.argv[1])
eff = ff.Effect()
eff.type = ecodes.FF_RUMBLE
eff.id = -1
eff.direction = 0
eff.ff_trigger = ff.Trigger(0, 0)
eff.ff_replay = ff.Replay(500, 0)
eff.u.ff_rumble_effect = ff.Rumble(40000, 20000)
eid = dev.upload_effect(eff)
dev.write(ecodes.EV_FF, eid, 1)
dev.syn()
time.sleep(0.25)
dev.write(ecodes.EV_FF, eid, 0)
dev.syn()
time.sleep(0.05)
dev.close()
"""
                    r = subprocess.run(
                        [sys.executable, "-c", client, path],
                        capture_output=True,
                        text=True,
                        timeout=10,
                    )
                    self.assertEqual(r.returncode, 0, r.stderr)
                    play = await ws_wait(
                        ws,
                        lambda m: m.get("t") == "rumble" and m.get("duration") == 500 and m.get("strong", 0) > 0.5 and m.get("weak", 0) > 0.2,
                        timeout=5,
                    )
                    self.assertIsNotNone(play, "aucun rumble émis pour l'effet réel")
                    self.assertEqual(play["slot"], 1)
                    stop = await ws_wait(
                        ws,
                        lambda m: m.get("t") == "rumble" and m.get("strong") == 0 and m.get("weak") == 0 and m.get("duration") == 0,
                        timeout=5,
                    )
                    self.assertIsNotNone(stop, "stop FF non émis")

        asyncio.run(run())


class TestFrontEtServeurRumble(unittest.TestCase):
    def test_ui_option_vibration_active_par_defaut(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        self.assertIn('id="rumbleToggle"', html)
        self.assertIn("checked", html[html.index('id="rumbleToggle"') - 10 : html.index('id="rumbleToggle"') + 60])
        for needle in (
            "vibrationActuator",
            "playEffect",
            "dual-rumble",
            "applyRumble",
            "strongMagnitude",
            "weakMagnitude",
            "stopAllRumbles",
            "rumbleEnabled",
            "rumbleToggleEl",
            'typ === "rumble"',
            "__lgpWebstreamTestRumble",
            "__lgpWebstreamRumbleState",
            "RUMBLE_CHUNK_MS",
            "invalid-parameter",
            "rumbleTargetForSlot",
            "playRumbleChunk",
            "leftTrigger",
            "rightTrigger",
            "rumbleDiag",
            "lastError",
        ):
            self.assertIn(needle, js)

    def test_serveur_ff_et_message_rumble(self) -> None:
        for needle in (
            "FF_RUMBLE",
            "UI_FF_UPLOAD",
            "UI_FF_ERASE",
            "fn ff_loop",
            "fn handle_ff_play",
            "fn handle_ff_upload",
            "fn handle_ff_erase",
            "FF slot",
            "uploadé",
        ):
            self.assertIn(needle, PAD)
        for needle in (
            '"t": "rumble"',
            '"test_rumble"',
            "LGPWEB_TEST_HOOKS",
            "GSHINE_TEST_HOOKS",
            "GamepadSet::new(rumble_cb)",
        ):
            self.assertTrue(needle in SERVER or needle in (ROOT / "src" / "main.rs").read_text(encoding="utf-8"), needle)


if __name__ == "__main__":
    unittest.main()
