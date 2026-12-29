#!/usr/bin/python3
"""Tests TK-20 : postes stables, roster multi-PC, noms propres, glisser-déposer."""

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

PAD = (ROOT / "src" / "gamepad.rs").read_text(encoding="utf-8")
UTIL = (ROOT / "src" / "util.rs").read_text(encoding="utf-8")
SERVER = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))


class TestStationIdentity(unittest.TestCase):
    def test_id_stable_et_nom_lisible(self) -> None:
        # intégration réelle : identifiant persisté dans station.json et exposé
        with GshineServer() as srv:
            st = srv.status()["station"]
            self.assertRegex(st["id"], r"^pc-[0-9a-f]{12}$")
            self.assertTrue(st["hostname"])
            self.assertTrue(st["default_name"])
            first_id = st["id"]
            self.assertEqual(st["id"], srv.status()["station"]["id"])
            station_file = srv.tmp / "cache" / "opencode" / "gshine" / "station.json"
            self.assertTrue(station_file.is_file())
            self.assertEqual(json.loads(station_file.read_text())["id"], first_id)
        with GshineServer(extra_env={"GSHINE_STATION_ID": "poste-fixe-42"}) as srv:
            self.assertEqual(srv.status()["station"]["id"], "poste-fixe-42")
        for needle in (
            "pub fn station_identity",
            "GSHINE_STATION_ID",
            "station.json",
            "default_name",
            "GSHINE_NO_CLIPBOARD",
        ):
            self.assertIn(needle, UTIL)


class TestGamepadSetMultiPoste(unittest.TestCase):
    def test_slots_multi_poste_et_retrait_ws(self) -> None:
        async def run() -> None:
            with GshineServer() as srv:
                async with websockets.connect(srv.ws_url) as ws:
                    await ws_wait(ws, lambda m: m.get("t") == "roster", timeout=5)
                    await ws.send(
                        json.dumps(
                            {
                                "t": "pads",
                                "station_id": "gen1",
                                "pc_name": "Gen1",
                                "pads": [{"key": "wireless#1", "name": "Wireless Controller"}],
                            }
                        )
                    )
                    r = await ws_wait(ws, lambda m: m.get("t") == "roster" and len(m.get("pads", [])) == 1, timeout=5)
                    self.assertIsNotNone(r)
                    self.assertEqual(
                        r["pads"],
                        [{"slot": 1, "station_id": "gen1", "pc_name": "Gen1", "key": "wireless#1", "name": "Wireless Controller"}],
                    )
                    await ws.send(
                        json.dumps(
                            {
                                "t": "pads",
                                "station_id": "gigafed",
                                "pc_name": "Gigafed",
                                "pads": [{"key": "wireless#1", "name": "Wireless Controller"}],
                            }
                        )
                    )
                    r2 = await ws_wait(ws, lambda m: m.get("t") == "roster" and len(m.get("pads", [])) == 2, timeout=5)
                    self.assertIsNotNone(r2)
                    self.assertEqual([e["slot"] for e in r2["pads"]], [1, 2])
                    self.assertEqual([e["station_id"] for e in r2["pads"]], ["gen1", "gigafed"])
                    self.assertEqual([e["pc_name"] for e in r2["pads"]], ["Gen1", "Gigafed"])
                    st = srv.status()
                    self.assertEqual(len(st["pad_roster"]), 2)
                    # retrait ciblé du poste gen1 seulement
                    await ws.send(json.dumps({"t": "pad_remove", "station_id": "gen1", "key": "wireless#1"}))
                    removed = await ws_wait(ws, lambda m: m.get("t") == "pad_removed", timeout=5)
                    self.assertIsNotNone(removed)
                    self.assertEqual(removed["slot"], 1)
                    # le roster diffusé est aussi exposé par /api/status
                    self.assertEqual(
                        [(e["slot"], e["station_id"]) for e in srv.status()["pad_roster"]],
                        [(2, "gigafed")],
                    )
                    # réordonnancement intra-poste : le basculement de la manette existante garde son slot
                    await ws.send(
                        json.dumps(
                            {
                                "t": "pads",
                                "station_id": "gen1",
                                "pc_name": "Gen1",
                                "pads": [
                                    {"key": "keyboard#1", "name": "Clavier"},
                                    {"key": "wireless#1", "name": "Wireless Controller"},
                                ],
                            }
                        )
                    )
                    r3 = await ws_wait(ws, lambda m: m.get("t") == "roster" and any(e.get("key") == "keyboard#1" for e in m.get("pads", [])), timeout=5)
                    self.assertIsNotNone(r3)
                    keys = {(e["slot"], e["station_id"], e["key"]) for e in r3["pads"]}
                    self.assertIn((1, "gen1", "keyboard#1"), keys)
                    self.assertIn((2, "gigafed", "wireless#1"), keys)
                    self.assertIn((3, "gen1", "wireless#1"), keys)

        asyncio.run(run())

    def test_reordonner_roster_global_tactile_ws(self) -> None:
        async def run() -> None:
            with GshineServer() as srv:
                async with websockets.connect(srv.ws_url) as ws:
                    await ws_wait(ws, lambda m: m.get("t") == "roster", timeout=5)
                    await ws.send(
                        json.dumps(
                            {
                                "t": "pads",
                                "station_id": "gab",
                                "pc_name": "Gab",
                                "pads": [
                                    {"key": "wireless#1", "name": "Wireless Controller"},
                                    {"key": "touchpad", "name": "Manette tactile"},
                                ],
                            }
                        )
                    )
                    r1 = await ws_wait(ws, lambda m: m.get("t") == "roster" and len(m.get("pads", [])) == 2, timeout=5)
                    self.assertEqual(
                        [(e["slot"], e["station_id"], e["key"]) for e in r1["pads"]],
                        [(1, "gab", "wireless#1"), (2, "gab", "touchpad")],
                    )
                    await ws.send(
                        json.dumps(
                            {
                                "t": "pads",
                                "station_id": "pote",
                                "pc_name": "Pote",
                                "pads": [{"key": "wireless#1", "name": "Wireless Controller"}],
                            }
                        )
                    )
                    r2 = await ws_wait(ws, lambda m: m.get("t") == "roster" and len(m.get("pads", [])) == 3, timeout=5)
                    self.assertEqual(
                        [(e["slot"], e["station_id"], e["key"]) for e in r2["pads"]],
                        [(1, "gab", "wireless#1"), (2, "gab", "touchpad"), (3, "pote", "wireless#1")],
                    )
                    await ws.send(
                        json.dumps(
                            {
                                "t": "pad_reorder",
                                "order": [
                                    {"station_id": "gab", "key": "touchpad"},
                                    {"station_id": "gab", "key": "wireless#1"},
                                    {"station_id": "pote", "key": "wireless#1"},
                                ],
                            }
                        )
                    )
                    r3 = await ws_wait(
                        ws,
                        lambda m: m.get("t") == "roster"
                        and any(e.get("key") == "touchpad" and e.get("slot") == 1 for e in m.get("pads", [])),
                        timeout=5,
                    )
                    self.assertIsNotNone(r3)
                    self.assertEqual(
                        [(e["slot"], e["station_id"], e["key"]) for e in r3["pads"]],
                        [(1, "gab", "touchpad"), (2, "gab", "wireless#1"), (3, "pote", "wireless#1")],
                    )
                    self.assertEqual(
                        [(e["slot"], e["station_id"], e["key"]) for e in srv.status()["pad_roster"]],
                        [(1, "gab", "touchpad"), (2, "gab", "wireless#1"), (3, "pote", "wireless#1")],
                    )
                    # Même ordre : pas de nouveau roster.
                    await ws.send(
                        json.dumps(
                            {
                                "t": "pad_reorder",
                                "order": [
                                    {"station_id": "gab", "key": "touchpad"},
                                    {"station_id": "gab", "key": "wireless#1"},
                                    {"station_id": "pote", "key": "wireless#1"},
                                ],
                            }
                        )
                    )
                    await ws.send(json.dumps({"t": "ws_ping", "t0": 99}))
                    pong = await ws_wait(ws, lambda m: m.get("t") == "ws_pong", timeout=5)
                    self.assertEqual(pong.get("t0"), 99)

        asyncio.run(run())

    def test_comportements_unitaires_rust(self) -> None:
        # slots distincts par poste, fermeture uinput à la libération, retrait/
        # réattribution : couverts par gamepad::tests (fake PadDevice)
        for needle in (
            "fn roster_multi_poste_et_slots",
            "fn pad_virtuelle_fermee_quand_slot_libere",
            "fn retirer_manette_libere_slot_et_ferme_uinput",
            "pub fn update_roster",
            "pub fn apply_station_pad",
            "pub fn reset_station",
            "pub fn remove_pad",
            "pub fn remove_station",
            "pub fn reorder_roster",
            "known_stations",
            "bindings",
        ):
            self.assertIn(needle, PAD)


class TestFrontEtProtocolePostes(unittest.TestCase):
    def test_html_css_pc_et_glisser_deposer(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        for needle in (
            'id="pcNameInput"',
            'aria-label="Pseudo"',
            'maxlength="32"',
            "data-pc-name",
            ".pcNameRow",
            ".pad-handle",
            ".pad-info",
            ".pad-pc",
            ".pad-row.pad-dragging",
            ".pad-row.pad-drop-before::before",
            ".pad-row.pad-drop-after::after",
            ".pad-remove-btn",
            ".pad-readd-btn",
            ".pad-removed-row",
            "cursor: grab",
            "touch-action: none",
        ):
            self.assertIn(needle, html)

    def test_js_noms_pc_roster_et_drag(self) -> None:
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        for needle in (
            "cleanPadName",
            "STANDARD GAMEPAD",
            "Gshine",
            "\\s*\\((?:Gshine|gshine)\\)",
            "sanitizePcName",
            "pcNameInputEl",
            "gshine.pcName",
            "gshine.padOrder",
            "gshine.stationId",
            "ensureClientStationId",
            "defaultPcNameFromStation",
            "serverRoster",
            "sendPadsRoster",
            "localRosterPayload",
            'typ === "roster"',
            "optimisticOwnRoster",
            "pad-drop-before",
            "pad-drop-after",
            "startPadDrag",
            "applyPadDrop",
            "padDropTargetAt",
            "setPointerCapture",
            "ArrowUp",
            "ArrowDown",
            "pad-handle",
            "pad-up",
            "pad-down",
            "pad-remove-btn",
            "pad-readd-btn",
            "removePadEntry",
            "readdPadEntry",
            "applyLocalPadRemoval",
            "removedPadKeys",
            "removedPadInfo",
            "pad_remove",
            "pad_removed",
            "pad_reorder",
            "applyRosterOrder",
            "reorderRosterEntry",
            "rosterEntriesSorted",
            "syncLocalOrderFromRoster",
            "Joueur ",
            '"Pseudo : "',
            "pad_reset",
            "station_id",
            "__gshinePadUiState",
            "__gshineSetPcName",
            "__gshineCleanPadName",
            "__gshinePadDragState",
            "__lgpWebstreamPadUiState",
        ):
            self.assertIn(needle, js)
        self.assertNotIn("innerHTML", js)

    def test_serveur_station_roster(self) -> None:
        for needle in (
            "pub struct GamepadSet",
            "pub fn roster",
            "pub fn update_roster",
            "pub fn apply_station_pad",
            "pub fn reset_station",
            "pub fn remove_pad",
            "pub fn remove_station",
            '"pad_remove"',
            '"pad_removed"',
            '"pad_reorder"',
            '"pad_roster"',
            '"station"',
            '"roster"',
        ):
            self.assertTrue(needle in PAD or needle in SERVER, needle)


if __name__ == "__main__":
    unittest.main()
