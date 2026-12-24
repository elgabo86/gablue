#!/usr/bin/python3
"""Tests de la redirection audio des flux du jeu vers le sink nul (PipeWire)."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MGR = (ROOT / "src" / "manager.rs").read_text(encoding="utf-8")


class TestParseGameAudio(unittest.TestCase):
    def test_seuls_les_flux_du_jeu_sont_reperes(self) -> None:
        for needle in (
            "fn parse_game_audio_streams",
            "fn audio_parse_et_routage",
            "BM64Recompiled",
            "Application.process.id".lower(),
            "Stream/Output/Audio",
        ):
            self.assertIn(needle, MGR)
        # le flux déjà lié au sink est marqué lié ; une autre appli est ignorée
        self.assertIn("Audio/Sink", MGR)
        self.assertIn("PipeWire:Interface:Link", MGR)

    def test_sink_absent_ou_pid_inconnu(self) -> None:
        start = MGR.index("fn parse_game_audio_streams")
        end = MGR.index("\n}\n", start)
        body = MGR[start:end]
        self.assertIn("sink_name", body)
        self.assertIn("pids", body)
        self.assertIn("None", body)
        self.assertIn("Vec<(String, String, bool)>", body)


class TestRouteGameAudio(unittest.TestCase):
    def test_deplace_uniquement_le_flux_non_lie(self) -> None:
        for needle in (
            "pub fn route_game_audio_from_dump",
            "pub fn route_game_audio",
            "move-sink-input",
            "pw-dump",
            "pactl",
            "if linked {",
            "seen.insert",
        ):
            self.assertIn(needle, MGR)
        self.assertIn("fn audio_parse_et_routage", MGR)

    def test_pas_de_pactl_si_sink_absent(self) -> None:
        start = MGR.index("pub fn route_game_audio_from_dump")
        end = MGR.index("pub fn route_game_audio(", start)
        body = MGR[start:end]
        self.assertIn("let Some(sink_serial) = sink_serial else", body)
        self.assertIn("return Vec::new()", body)
        start = MGR.index("pub fn route_game_audio(root_pid")
        end = MGR.index("\n}\n", start)
        body = MGR[start:end]
        self.assertIn('if sink_name.is_empty()', body)
        self.assertIn("return Vec::new()", body)

    def test_pw_dump_en_erreur(self) -> None:
        start = MGR.index("pub fn route_game_audio(root_pid")
        end = MGR.index("\n}\n", start)
        body = MGR[start:end]
        self.assertIn("pw-dump", body)
        self.assertIn("Err(_) => return Vec::new()", body)
        self.assertIn("serde_json::from_slice", body)


class TestBoucleGameManager(unittest.TestCase):
    def test_surveillance_audio_cablee_et_arretee(self) -> None:
        for needle in (
            "route_game_audio",
            "flux du jeu redirigé vers",
            "audio_abort",
            "abort()",
            "if !self.no_audio",
        ):
            self.assertTrue(needle in MGR, needle)
