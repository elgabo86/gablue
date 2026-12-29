#!/usr/bin/python3
"""Tests TK-21 : réglages en temps réel (qualité à chaud, structure en attente)."""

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

MGR = (ROOT / "src" / "manager.rs").read_text(encoding="utf-8")
SERVER = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))


class TestGameManagerReglagesTempsReel(unittest.TestCase):
    def test_comportements_couverts_par_rust(self) -> None:
        # qualité seule à chaud, structure en attente + relance explicite,
        # retour à la valeur active, sans jeu : manager::tests
        for needle in (
            "pub async fn apply_settings",
            "pub async fn restart_pending",
            "fn pending_restart_plan",
            "pub fn desired_settings",
            "pub fn active_settings",
            "pending_settings",
            "active_settings",
            "pending_restart",
            "fn reglages_sans_jeu_et_persistance",
            "fn qualite_seule_a_chaud_sans_redemarrage",
            "fn resolution_ou_fps_en_attente_puis_plan_de_relance",
            "fn qualite_pendant_attente_et_retour_valeur_active",
            "fn save_settings",
            "Settings::load_file",
        ):
            self.assertIn(needle, MGR)
        # les champs structurels déclenchent l'attente, la qualité non
        start = MGR.index("pub async fn apply_settings")
        end = MGR.index("fn pending_restart_plan", start)
        body = MGR[start:end]
        self.assertIn("new.size != active_now.size", body)
        self.assertIn("new.fps != active_now.fps", body)
        self.assertIn("new.mangohud != active_now.mangohud", body)
        self.assertIn("pending_settings = if pending { Some(new.clone()) } else { None };", body)
        self.assertIn("self.save_settings(&new);", body)

    def test_ws_settings_et_restart_sans_attente(self) -> None:
        async def run() -> None:
            with GshineServer(args=["--size", "640x360", "--fps", "30", "--quality", "medium"]) as srv:
                async with websockets.connect(srv.ws_url) as ws:
                    await ws_wait(ws, lambda m: m.get("t") == "roster", timeout=5)
                    # qualité à chaud sans jeu
                    await ws.send(json.dumps({"t": "settings", "quality": "low"}))
                    ack = await ws_wait(ws, lambda m: m.get("t") == "settings" and m.get("changed") is True, timeout=5)
                    self.assertIsNotNone(ack)
                    self.assertEqual(ack["settings"]["quality"], "low")
                    self.assertFalse(ack["pending"])
                    self.assertFalse(ack["restart"])
                    self.assertEqual(ack["active_settings"]["quality"], "low")
                    # valeur identique : aucun changement
                    await ws.send(json.dumps({"t": "settings", "quality": "low"}))
                    same = await ws_wait(ws, lambda m: m.get("t") == "settings" and m.get("changed") is False, timeout=5)
                    self.assertIsNotNone(same)
                    self.assertFalse(same["pending"])
                    # valeur invalide refusée sans effet
                    await ws.send(json.dumps({"t": "settings", "fps": 0}))
                    bad = await ws_wait(ws, lambda m: m.get("t") == "settings" and "error" in m, timeout=5)
                    self.assertIsNotNone(bad)
                    self.assertIn("fps", bad["error"])
                    self.assertEqual(bad["settings"]["fps"], 30)
                    # relance sans réglage en attente : no-op
                    await ws.send(json.dumps({"t": "restart"}))
                    r = await ws_wait(ws, lambda m: m.get("t") == "settings" and m.get("pending") is False, timeout=5)
                    self.assertIsNotNone(r)
                    self.assertFalse(r.get("changed"))
                st = srv.status()
                self.assertEqual(st["settings"]["quality"], "low")
                self.assertEqual(st["settings"]["fps"], 30)
                self.assertFalse(st["pending_restart"])

        asyncio.run(run())

    def test_ws_reglages_structurels_sans_jeu(self) -> None:
        async def run() -> None:
            with GshineServer() as srv:
                async with websockets.connect(srv.ws_url) as ws:
                    await ws_wait(ws, lambda m: m.get("t") == "roster", timeout=5)
                    await ws.send(json.dumps({"t": "settings", "fps": 30, "size": "1280x720", "mangohud": True}))
                    ack = await ws_wait(ws, lambda m: m.get("t") == "settings" and m.get("changed") is True, timeout=5)
                    self.assertIsNotNone(ack)
                    self.assertFalse(ack["pending"], "sans jeu, pas d'attente")
                    self.assertEqual(ack["settings"]["fps"], 30)
                    self.assertEqual(ack["settings"]["size"], "1280x720")
                    self.assertTrue(ack["settings"]["mangohud"])
                st = srv.status()
                self.assertEqual(st["settings"]["size"], "1280x720")
                self.assertFalse(st["pending_restart"])

        asyncio.run(run())


class TestFrontEtDocsTempsReel(unittest.TestCase):
    def test_js_selecteurs_et_etats(self) -> None:
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        for needle in (
            "sendSettingsPatch",
            't: "settings"',
            'fpsSelect.addEventListener("change"',
            'sizeSelect.addEventListener("change"',
            'qualitySelect.addEventListener("change"',
            'typ === "settings"',
            "applySettings(msg.settings, true)",
            "msg.restart",
            "msg.pending",
            "pendingRestart",
            "pendingSettingsEl",
            "applyRestartBtn",
            "setPendingSettings",
            "Réglages en attente",
            "En attente : ",
            't: "restart"',
            "Relance de ",
            "Application des nouveaux réglages",
            "video.pause()",
            "Réglages appliqués — relance",
            "settingsAppliedSummary",
            "Perfs du jeu affichées",
            "Réglages refusés",
            "lastServerQuality",
        ):
            self.assertIn(needle, js)
        for needle in (
            'id="pendingSettings"',
            'id="applyRestartBtn"',
            'data-settings-group="live"',
            'data-settings-group="restart"',
            "settingsRestart",
        ):
            self.assertIn(needle, html)
        for needle in (
            'mangoHudToggleEl.addEventListener("change"',
            "sendSettingsPatch({ mangohud: !!mangoHudToggleEl.checked })",
            "pendingSummary(settings, active)",
        ):
            self.assertIn(needle, js)
        start = js.index("function applySettings(")
        end = js.index("function sendSettingsPatch(", start)
        self.assertNotIn("dispatchEvent", js[start:end])

    def test_serveur_settings_temps_reel(self) -> None:
        for needle in (
            "pub async fn apply_settings",
            "pub async fn restart_pending",
            '"settings" =>',
            '"restart" =>',
            "state.hub.apply_run_quality",
            "pending_settings",
            "active_settings",
            "pending_restart",
            "pub fn broadcast_quality_states",
            '"state": "starting"',
            "réglages en attente appliqués par relance",
            "QUALITE",
            "launching.swap(true, Ordering::SeqCst)",
        ):
            self.assertTrue(needle in SERVER or needle in MGR, needle)
        self.assertIn("apply_run_quality", SERVER)
        self.assertIn("broadcast_quality_states", SERVER)


if __name__ == "__main__":
    unittest.main()
