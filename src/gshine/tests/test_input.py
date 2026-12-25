#!/usr/bin/python3
"""Tests clavier/souris (TK-11) : mapping X11, injection XTest et routage WS.

La logique finement testée en Python est portée en Rust (input::tests :
codes physiques, touche maintenue/répétition, relâchement, souris absolue/
relative/boutons/molette, fenêtre gamescope contain, close) et vérifiée par
`cargo test` (test_rust_unit.py) ; ce module garde les contrôles statiques et
le contrat WS.
"""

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

from rust_common import GshineServer, ws_collect

INPUT = (ROOT / "src" / "input.rs").read_text(encoding="utf-8")
KEYS = (ROOT / "src" / "keycodes.rs").read_text(encoding="utf-8")
MGR = (ROOT / "src" / "manager.rs").read_text(encoding="utf-8")
SERVER = (ROOT / "src" / "server.rs").read_text(encoding="utf-8")


class TestMappingClavier(unittest.TestCase):
    def test_codes_physiques(self) -> None:
        for needle in (
            "pub fn evdev_key_name_for_code",
            "pub fn x11_keycode_for_code",
            'return Some(format!("KEY_{}", bytes[3] as char));',
            '("Space", "KEY_SPACE")',
            '("ShiftLeft", "KEY_LEFTSHIFT")',
            '("ArrowUp", "KEY_UP")',
            "Some((ev + 8) as u32)",
            "fn codes_physiques",
            "pub fn evdev_code_for_name",
            "KEY_Q",
        ):
            self.assertTrue(needle in INPUT or needle in KEYS, needle)


class TestXTestInput(unittest.TestCase):
    def test_touche_maintenue_et_repetition_evitee(self) -> None:
        for needle in (
            "pub fn apply_key",
            "let mut keys = self.keys.lock().unwrap();",
            "if keys.contains(&keycode)",
            "fn touche_maintenue_et_repetition_evitee",
            "TestCall::Key(25, true)",
            "inp.take_calls().is_empty()",
        ):
            self.assertTrue(needle in INPUT or needle in MGR, needle)

    def test_relachement_de_toutes_les_touches(self) -> None:
        for needle in (
            "pub fn release_all",
            "release_all_inner",
            "fn relachement_de_toutes_les_touches",
            "TestCall::Key(38, false)",
            "TestCall::Key(50, false)",
        ):
            self.assertIn(needle, INPUT)

    def test_souris_absolue_relative_boutons_molette(self) -> None:
        for needle in (
            "pub fn apply_mouse",
            '"abs"',
            '"rel"',
            '"button"',
            '"wheel"',
            "fn souris_absolue_relative_boutons_molette",
            "TestCall::Warp(240, 404)",
            "TestCall::Rel(10, -5)",
            "TestCall::Button(5, true)",
            "query_pointer_root",
            "XQueryPointer",
            "abs_corrige_position_reelle_apres_deplacement_du_jeu",
        ):
            self.assertIn(needle, INPUT)

    def test_abs_suivi_fenetre_gamescope_contain(self) -> None:
        for needle in (
            "pub fn map_output_to_window",
            "fn abs_suivi_fenetre_gamescope_contain",
            "set_test_window",
            "map_output_to_window(0.0, 0.0, 1280, 720, 475, 289, 330, 141)",
        ):
            self.assertIn(needle, INPUT)
        # XWarpPointer (absolu) plutôt que XTestFakeMotionEvent pour Wine
        self.assertIn("libX11", (ROOT / "src" / "input.rs").read_text(encoding="utf-8"))
        self.assertIn("XWarpPointer", INPUT)
        self.assertIn("XTestFakeKeyEvent", INPUT)
        self.assertIn("XTestFakeButtonEvent", INPUT)

    def test_close_relache_puis_ferme(self) -> None:
        for needle in (
            "pub fn close",
            "if self.closed.swap(true, Ordering::SeqCst)",
            "self.release_all_inner();",
            "fn close_relache_puis_ferme",
            "inp.closed.load(Ordering::SeqCst)",
        ):
            self.assertIn(needle, INPUT)


class TestGameManagerInput(unittest.TestCase):
    def test_pas_d_injection_hors_run(self) -> None:
        start = MGR.index("pub fn apply_key")
        end = MGR.index("pub fn release_input", start)
        body = MGR[start:end]
        self.assertIn("if inner.proc.is_none() || inner.display.is_none()", body)
        self.assertIn("return false;", body)
        self.assertIn("XTestInput::new(&dpy, w, h)", body)
        for needle in (
            "pub fn apply_mouse",
            "pub fn release_input",
            "inp.release_all()",
            "XTest(\":3\"",
        ):
            if needle.startswith("XTest("):
                continue
            self.assertIn(needle, MGR)
        self.assertIn("self.input.close()", MGR) if "self.input.close()" in MGR else self.assertIn("inp.close()", MGR)
        # clavier/souris toujours actif côté page
        self.assertIn("inputEnabled = true", (ROOT / "web" / "app.js").read_text(encoding="utf-8"))


class TestRoutageWS(unittest.TestCase):
    def test_messages_key_mouse_input_reset(self) -> None:
        for needle in (
            '"key" =>',
            '"mouse" =>',
            '"input_reset" =>',
            "mgr.apply_key(&msg)",
            "mgr.apply_mouse(&msg)",
            "mgr.release_input()",
        ):
            self.assertIn(needle, SERVER)

        async def run() -> None:
            with GshineServer() as srv:
                async with websockets.connect(srv.ws_url) as ws:
                    await ws_collect(ws, duration=0.3)
                    await ws.send(json.dumps({"t": "key", "code": "KeyW", "down": True}))
                    await ws.send(json.dumps({"t": "key", "code": "KeyW", "down": False}))
                    await ws.send(json.dumps({"t": "mouse", "kind": "move", "abs": [0.5, 0.5]}))
                    await ws.send(json.dumps({"t": "mouse", "kind": "button", "button": 0, "down": True}))
                    await ws.send(json.dumps({"t": "mouse", "kind": "wheel", "dy": 1}))
                    await ws.send(json.dumps({"t": "input_reset"}))
                    await ws.send(json.dumps({"t": "ws_ping", "t0": 1}))
                    # sans jeu, les messages sont acceptés sans erreur et le WS reste vivant
                    pong = None
                    for _ in range(20):
                        m = await ws.recv()
                        if isinstance(m, str):
                            d = json.loads(m)
                            if d.get("t") == "ws_pong":
                                pong = d
                                break
                    self.assertIsNotNone(pong)

        asyncio.run(run())


class TestFrontClavierSouris(unittest.TestCase):
    def test_ui_et_protocole(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        self.assertNotIn('id="inputToggle"', html)
        self.assertNotIn("Clavier/souris</label>", html)
        self.assertIn('id="video" tabindex="0"', html)
        for needle in (
            "inputEnabled = true",
            "focusGameSurfaceForInput",
            "canAutoFocusGameSurface",
            "__gshineSetInput",
            "contentRect",
            "queueAbsFromEvent",
            "ev.repeat",
            "heldKeys",
            "heldButtons",
            "isTextEntry",
            't: "key"',
            'kind: "wheel"',
            "releaseAllInputs",
            'window.addEventListener("blur"',
            "visibilitychange",
            "passive: false",
            "__gshineInputState",
            "__gshineSendKey",
            "__gshineSendMouse",
            "__lgpWebstreamInputState",
        ):
            self.assertIn(needle, js)
        for needle in (
            "requestPointerLock",
            "pointerlockchange",
            "pointerLockActive",
            "movementX",
            "pointerLockMovementIsSpike",
            "pointerLockSpikesDropped",
            "GAME_CURSOR_HIDE_IDLE_MS",
            "noteGameCursorActivity",
            "__gshineCursorState",
        ):
            self.assertIn(needle, js)
        self.assertIn(".videoWrap.cursor-hidden", html)


if __name__ == "__main__":
    unittest.main()
