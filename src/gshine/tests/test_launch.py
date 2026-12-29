#!/usr/bin/python3
"""Tests du lancement depuis le navigateur (TK-2), sans lancer gamescope."""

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
MAIN = (ROOT / "src" / "main.rs").read_text(encoding="utf-8")


class TestCommandes(unittest.TestCase):
    def test_commande_lgp_et_wgp(self) -> None:
        # couvert par manager::tests::commandes_jeu
        for needle in (
            "pub fn game_command_for_path",
            "lgplaunch",
            "gwine",
            "fn commandes_jeu",
            "assert!(!w.iter().any(|x| x == \"--xbox\"));",
        ):
            self.assertIn(needle, MGR)

    def test_env_wgp_garde_seulement_les_manettes_xbox_gshine(self) -> None:
        for needle in (
            'command.env("SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT", "0x045e/0x028e");',
            'command.env("MANGOHUD"',
            'command.env_remove("LOW_LATENCY_LAYER");',
            'command.env("DISABLE_LOW_LATENCY_LAYER", "1");',
        ):
            self.assertIn(needle, MGR)

    def test_build_game_command_cli_et_cmd(self) -> None:
        for needle in (
            "pub fn build_gamescope_command",
            "pub fn game_command_for_path",
            "--cmd",
            'vec!["sh".to_string(), "-c".to_string(),',
        ):
            self.assertTrue(needle in MGR or needle in MAIN, needle)
        self.assertIn("--game", MAIN)
        self.assertIn("--cmd", MAIN)

    def test_parse_args_sans_jeu(self) -> None:
        with GshineServer() as srv:
            st = srv.status()
            self.assertFalse(st["running"])
            self.assertIsNone(st["game"])
            self.assertIsNone(st["pid"])
        for needle in ("let mut game = None;", "let mut cmd = None;", "let mut port: u16 = 8090;"):
            self.assertIn(needle, MAIN)

    def test_override_commande_test_navigateur(self) -> None:
        for needle in (
            'std::env::var("GSHINE_TEST_LAUNCH_CMD")',
            'std::env::var("LGPWEB_TEST_LAUNCH_CMD")',
            'command.env("GSHINE_GAME_PATH"',
            "fn test_override_commande_test_navigateur" if False else "GSHINE_NO_TUNNEL",
        ):
            self.assertTrue(needle in MGR or needle in MAIN or needle in SERVER, needle)

    def test_launch_refuse_jeu_hors_liste(self) -> None:
        async def run() -> None:
            with GshineServer(game_dirs=[]) as srv:
                async with websockets.connect(srv.ws_url) as ws:
                    await ws_wait(ws, lambda m: m.get("t") == "roster", timeout=5)
                    await ws.send(json.dumps({"t": "launch", "path": "/tmp/inexistant.lgp"}))
                    err = await ws_wait(ws, lambda m: m.get("t") == "game" and m.get("state") == "error", timeout=5)
                    self.assertIsNotNone(err)
                    self.assertTrue(err.get("error"))
                    st = srv.status()
                    self.assertFalse(st["running"])
                    self.assertIsNone(st["pid"])
                    # le serveur reste vivant après le refus
                    await ws.send(json.dumps({"t": "ws_ping", "t0": 7}))
                    pong = await ws_wait(ws, lambda m: m.get("t") == "ws_pong", timeout=5)
                    self.assertEqual(pong["t0"], 7)

        asyncio.run(run())


class TestUnSeulJeu(unittest.TestCase):
    def test_un_seul_jeu_et_remplacement(self) -> None:
        # remplacement d'un jeu en cours, lancement concurrent refusé,
        # poll_exit : couverts par les tests unitaires Rust du Manager
        for needle in (
            "fn lancement_concurrent_et_reglages_invalides_refuses",
            "fn poll_exit_detecte_fin_naturelle",
            "un lancement est déjà en cours",
            "pub fn poll_exit",
            "replace_previous" if False else "was_running",
            '"replace".into()',
            "self.launching.swap(true, Ordering::SeqCst)",
        ):
            self.assertTrue(needle in MGR or needle in SERVER, needle)
        for needle in (
            '"state": "starting"',
            '"state": "running"',
            "starting.insert(\"replace\".into(), json!(true));",
            'obj.insert("replace".into(), json!(true));',
            'mgr.launch(&path, raw_settings).await',
        ):
            self.assertIn(needle, SERVER)

    def test_ws_refuse_launch_si_lancement_en_cours(self) -> None:
        start = SERVER.index('"launch" =>')
        end = SERVER.index('"stop" =>', start)
        body = SERVER[start:end]
        self.assertIn("if mgr.launching.load(Ordering::SeqCst)", body)
        self.assertIn("un lancement est déjà en cours", body)
        self.assertIn("return false;", body)


class TestApiStatusEtFront(unittest.TestCase):
    def test_status_endpoint(self) -> None:
        with GshineServer() as srv:
            st = srv.status()
            for key in ("running", "game", "pid", "viewers", "auth", "settings", "settings_persisted", "pads", "pad_roster", "station", "pending_restart"):
                self.assertIn(key, st, key)
            self.assertEqual(st["viewers"], 0)
            self.assertFalse(st["auth"])
        for needle in (
            '"running"',
            '"game"',
            '"pid"',
            '"viewers"',
            '"auth"',
            '"pads"',
            '"pad_roster"',
            '"station"',
            "pub fn status_json",
        ):
            self.assertIn(needle, SERVER)

    def test_front_un_seul_bouton_lancer_et_selection(self) -> None:
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        for needle in (
            "launchBtn",
            "selectedGame",
            "currentGame",
            "selectGame",
            "updateLaunchUi",
            "launchButtonAction",
            "requestStopGame",
            "launchAction",
            "Remplacer",
            "Arrêter",
            't: "launch"',
            "__lgpWebstreamLaunch",
            "__lgpWebstreamCurrentGame",
            "__gshineSelectGame",
        ):
            self.assertIn(needle, js)
        for needle in ('id="launchBtn"', 'id="selectedGame"', 'id="currentGame"'):
            self.assertIn(needle, html)
        self.assertIn("Un jeu tourne déjà : connecter le flux automatiquement", js)
        self.assertIn("if (!wantConnection && !ws)", js)
        self.assertIn("game-launch-btn", js)
        self.assertIn(".game-launch-btn", html)
        self.assertEqual(html.count(">Lancer</button>"), 1)

    def test_serveur_gere_message_launch(self) -> None:
        for needle in (
            '"launch" =>',
            "GSHINE_TEST_LAUNCH_CMD",
            "LGPWEB_TEST_LAUNCH_CMD",
            "/api/status",
            "LiveSource",
            "pub fn running",
            "launching",
            "un lancement est déjà en cours",
        ):
            self.assertTrue(needle in SERVER or needle in MGR, needle)


if __name__ == "__main__":
    unittest.main()
