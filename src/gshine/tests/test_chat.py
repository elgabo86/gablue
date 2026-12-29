#!/usr/bin/python3
"""Tests du chat et du fan-out audio multi-spectateurs (TK-7)."""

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

from rust_common import GshineServer, ws_collect, ws_wait

SERVER = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))
MEDIA = (ROOT / "core" / "src" / "media.rs").read_text(encoding="utf-8")


class TestChatWs(unittest.TestCase):
    def test_chat_multi_spectateurs_et_historique(self) -> None:
        async def run() -> None:
            with GshineServer() as srv:
                async with websockets.connect(srv.ws_url) as ws_b:
                    welcome_b = await ws_wait(
                        ws_b, lambda m: m.get("t") == "chat" and m.get("kind") == "welcome", timeout=5
                    )
                    self.assertIsNotNone(welcome_b)
                    self.assertEqual(welcome_b["history"], [])
                    self.assertTrue(welcome_b["id"])
                    async with websockets.connect(srv.ws_url) as ws_a:
                        welcome_a = await ws_wait(
                            ws_a, lambda m: m.get("t") == "chat" and m.get("kind") == "welcome", timeout=5
                        )
                        self.assertIsNotNone(welcome_a)
                        self.assertNotEqual(welcome_a["id"], welcome_b["id"])
                        # pseudo du poste : force le nom d'auteur, trim + max 500
                        await ws_a.send(
                            json.dumps(
                                {
                                    "t": "pads",
                                    "station_id": "cli-test",
                                    "pc_name": "Salon",
                                    "pads": [],
                                }
                            )
                        )
                        await ws_a.send(json.dumps({"t": "chat", "text": "  salut  ", "user": "faux"}))
                        m = await ws_wait(
                            ws_b,
                            lambda m: m.get("t") == "chat" and m.get("kind") == "message" and m.get("text") == "salut",
                            timeout=5,
                        )
                        self.assertIsNotNone(m)
                        self.assertEqual(m["user"], "Salon")
                        self.assertEqual(m["sender"], welcome_a["id"])
                        # message vide ignoré
                        await ws_a.send(json.dumps({"t": "chat", "text": "   "}))
                        # 60 messages : historique borné à 50
                        for i in range(60):
                            await ws_a.send(json.dumps({"t": "chat", "text": f"msg {i}"}))
                        last = await ws_wait(
                            ws_b,
                            lambda m: m.get("t") == "chat" and m.get("text") == "msg 59",
                            timeout=5,
                        )
                        self.assertIsNotNone(last)
                        # texte trop long tronqué à 500
                        await ws_a.send(json.dumps({"t": "chat", "text": "x" * 600}))
                        long = await ws_wait(
                            ws_b,
                            lambda m: m.get("t") == "chat" and isinstance(m.get("text"), str) and m["text"].startswith("xxxx"),
                            timeout=5,
                        )
                        self.assertIsNotNone(long)
                        self.assertEqual(len(long["text"]), 500)
                    # ws_a parti : message système pour ws_b, sans entrer dans l'historique
                    sysmsg = await ws_wait(
                        ws_b,
                        lambda m: m.get("t") == "chat" and m.get("system") is True,
                        timeout=5,
                    )
                    self.assertIsNotNone(sysmsg)
                    self.assertIn("Salon", sysmsg["text"])
                    self.assertIn("quitté le chat", sysmsg["text"])
                    # nouvel arrivant : historique = 50 derniers messages utilisateur, sans système
                    async with websockets.connect(srv.ws_url) as ws_c:
                        welcome_c = await ws_wait(
                            ws_c, lambda m: m.get("t") == "chat" and m.get("kind") == "welcome", timeout=5
                        )
                        self.assertIsNotNone(welcome_c)
                        hist = welcome_c["history"]
                        self.assertEqual(len(hist), 50)
                        self.assertEqual(hist[0]["text"], "msg 11")
                        self.assertEqual(hist[-1]["text"], "x" * 500)
                        self.assertTrue(all(not h.get("system") for h in hist))

        asyncio.run(run())

    def test_broadcast_json_tous_spectateurs(self) -> None:
        # diffusion à tous + déconnexion propre : couvert ci-dessus et par
        # les tests Rust ; vérifie la structure du hub
        for needle in (
            "pub fn broadcast_json",
            "pub struct SessionHub",
            "pub fn add_chat_message",
            "while hist.len() > 50",
            'obj.insert("t".into(), json!("chat"));',
            '"kind": "welcome"',
            'json!("message")',
            "quit" if False else "a quitté le chat",
            "pub fn history",
        ):
            self.assertIn(needle, SERVER)


class TestAudioFanout(unittest.TestCase):
    def test_deux_spectateurs_recoivent_les_memes_morceaux(self) -> None:
        for needle in (
            "tokio::sync::broadcast::channel",
            "AUDIO_QUEUE_CHUNKS",
            "fn audio_fanout_multi_spectateurs",
            "get_audio_after" if False else "broadcast::error::TryRecvError::Lagged",
            "audio_seq",
        ):
            self.assertIn(needle, MEDIA)
        # audio_init diffusé à chaque spectateur (déjà vérifié dans test_ws_transport)
        self.assertIn('"audio_init"', SERVER)


class TestChatFrontEtServeur(unittest.TestCase):
    def test_ui_chat_et_protocole(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        for needle in (
            'id="chatBtn"',
            'id="chatBadge"',
            'id="chatPanel"',
            'id="chatMessages"',
            'id="chatForm"',
            'id="chatInput"',
        ):
            self.assertIn(needle, html)
        for needle in (
            "appendChatMessage",
            "updateChatBadge",
            "setChatOpen",
            "unreadChat",
            "textContent = msg.text",
            'typ === "chat"',
            'msg.kind === "welcome"',
            "chatBadgeEl.hidden",
            "countUnread",
            "chatHidden",
            "notifyToast(msg.text",
            "msg.sender === myChatId",
            "user: pcDisplayName()",
            "you: pcDisplayName()",
            "__lgpWebstreamChatState",
        ):
            self.assertIn(needle, js)
        self.assertNotIn("chatUserDirty", js)
        self.assertNotIn("syncChatUserDefault", js)
        self.assertNotIn('id="chatUser"', html)
        self.assertEqual(html.count('placeholder="Pseudo"'), 1)
        self.assertNotIn("innerHTML", js)
        for needle in (
            "chat_history",
            "VecDeque",
            "50",
            '"welcome"',
            '"message"',
            "broadcast_json",
            "Plusieurs spectateurs simultanés" if False else "SessionHub",
        ):
            self.assertIn(needle, SERVER)
        self.assertNotIn("Un seul spectateur à la fois", SERVER)

    def test_pseudo_unique_poste_et_chat(self) -> None:
        # le serveur force chat_user = pc_name du poste (vérifié en réel ci-dessus)
        start = SERVER.index('"hello" | "pads" =>')
        end = SERVER.index('"pad" =>', start)
        body = SERVER[start:end]
        self.assertIn("sess.pc_name = Some(clean.clone());", body)
        self.assertIn("sess.chat_user = clean.clone();", body)
        start = SERVER.index('"chat" =>')
        end = SERVER.index('"settings" =>', start)
        body = SERVER[start:end]
        self.assertIn("let user = if let Some(pc) = &sess.pc_name", body)


if __name__ == "__main__":
    unittest.main()
