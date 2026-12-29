#!/usr/bin/python3
"""Tests de l'arrêt type overlay Gablue (TK-3), sans lancer de vrais jeux.

Les trois scénarios (wgp SIGKILL immédiat descendants→racine, lgp descendants
SIGKILL avec squashfuse épargné, cmd descendants puis racine) sont couverts
par les tests unitaires Rust manager::tests (ProcOps factice).
"""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MGR = (ROOT / "src" / "manager.rs").read_text(encoding="utf-8")
SERVER = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))


class TestArretType(unittest.TestCase):
    def test_wgp_sigkill_immediat_descendants_puis_racine(self) -> None:
        for needle in (
            "pub fn stop_game_run_with",
            'Some("wgp") => kill_tree_ops(ops, root, tree_wait, true)',
            "fn kill_tree_ops",
            "desc.reverse()",
            "ordered.push(root_pid)",
            "SIGKILL",
            "fn arret_wgp_sigkill_immediat_descendants_puis_racine",
        ):
            self.assertIn(needle, MGR)

    def test_lgp_children_sigkill_squashfuse_epargne(self) -> None:
        for needle in (
            "find_launcher",
            '"lgplaunch"',
            'if ops.cmdline(pid).contains("squashfuse")',
            "SIGKILL",
            "launcher_wait",
            "fn arret_lgp_children_sigkill_squashfuse_epargne",
        ):
            self.assertIn(needle, MGR)

    def test_cmd_arbre_descendants_puis_racine(self) -> None:
        for needle in (
            "SIGTERM",
            "let remaining: Vec<i32>",
            "SIGKILL",
            "fn arret_cmd_arbre_descendants_puis_racine",
        ):
            self.assertIn(needle, MGR)
        self.assertIn('_ => kill_tree_ops(ops, root, tree_wait, false)', MGR)

    def test_winedbg_orphelins_tues(self) -> None:
        for needle in (
            "fn winedbg_orphans",
            "winedbg",
            "fn kill_winedbg(&self) -> Vec<i32>",
            "impl ProcOps for RealProcOps",
            "SIGKILL",
            'log("GAME", &format!("winedbg orphelin {} tué", pid))',
        ):
            self.assertIn(needle, MGR)
        self.assertIn("ops.kill_winedbg()", MGR)


class TestStopFrontEtServeur(unittest.TestCase):
    def test_bouton_arreter_et_message_stop(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        self.assertIn('id="stopBtn"', html)
        for needle in ('t: "stop"', 'msg.state === "stopped"', "__lgpWebstreamStop", "cleanupPeer()"):
            self.assertIn(needle, js)
        for needle in ('"stop" =>', "mgr.stop().await", '"reason": "stopped"', "close_sessions"):
            self.assertIn(needle, SERVER)
        for needle in ("stop_game_run", "stop_game_run_with", "squashfuse", "winedbg", "winedbg_orphans"):
            self.assertIn(needle, MGR)
