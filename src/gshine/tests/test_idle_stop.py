#!/usr/bin/python3
"""Tests de l'arrêt automatique du jeu sans navigateur (5 min par défaut)."""

from __future__ import annotations

import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = Path(__file__).resolve().parent
for _p in (ROOT, TESTS):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

from rust_common import ensure_built

MAIN = (ROOT / "src" / "main.rs").read_text(encoding="utf-8")
SERVER = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))


class TestIdleStop(unittest.TestCase):
    def test_decision_et_minuterie_rust(self) -> None:
        # décision couverte par server::tests::arret_auto_decision_et_notations
        for needle in (
            "pub fn idle_stop_needed",
            "fn arret_auto_decision_et_notations",
            "pub fn refresh_idle_stop",
            "pub fn cancel_idle_stop",
            "if viewers > 0 || !has_game || delay <= 0.0",
            "if state.hub.count() > 0",
            "mgr.stop().await;",
            "state.gamepad.lock().unwrap().reset(None);",
        ):
            self.assertIn(needle, SERVER)
        # branchements : connexion/fermeture WS, lancement, fin de jeu
        self.assertIn("state.cancel_idle_stop();", SERVER)
        self.assertIn("state.refresh_idle_stop();", SERVER)

    def test_args_idle_stop_valides_et_invalides(self) -> None:
        binary = str(ensure_built())
        for bad in ("-1", "nan", "inf", "abc"):
            r = subprocess.run([binary, "--idle-stop", bad], capture_output=True, text=True, timeout=10)
            self.assertNotEqual(r.returncode, 0, bad)
            self.assertIn("idle-stop", (r.stdout + r.stderr).lower(), bad)


class TestArgIdleStop(unittest.TestCase):
    def test_defaut_5_min_et_surcharge(self) -> None:
        for needle in (
            "--idle-stop",
            "GSHINE_IDLE_STOP_SECONDS",
            "DEFAULT: 300.0",
            "fn test_resolve_idle_stop",
            "if !raw.is_finite() || raw < 0.0",
        ):
            if needle == "DEFAULT: 300.0":
                self.assertIn("_ => 300.0,", MAIN)
            else:
                self.assertIn(needle, MAIN)

    def test_branchement_ws_et_arret(self) -> None:
        for needle in (
            "aucun navigateur connecté depuis",
            "handle_natural_stop",
            "state.cancel_idle_stop();",
            "state.refresh_idle_stop();",
            "self.hub.close_sessions()",
        ):
            self.assertTrue(needle in SERVER or needle in MAIN, needle)


if __name__ == "__main__":
    unittest.main()
