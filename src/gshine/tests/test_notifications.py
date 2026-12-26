#!/usr/bin/python3
"""Tests TK-19 : système de notifications toast (structure, accessibilité, hooks)."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))


class TestNotifications(unittest.TestCase):
    def test_html_css_toasts(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        for needle in (
            'id="toasts"',
            'class="toasts"',
            'aria-live="polite"',
            ".toast {",
            ".toast-leaving",
            "@keyframes toastIn",
            "@keyframes toastOut",
            "translateX(18px)",
            "prefers-reduced-motion: reduce",
            ".toast, .toast-leaving { animation: none; }",
            "position: fixed",
            "z-index: 30",
        ):
            self.assertIn(needle, html)

    def test_js_notifications_evenements_et_hooks(self) -> None:
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        self.assertNotIn("innerHTML", js)
        for needle in (
            "notifyToast",
            "dismissToast",
            "clearToasts",
            "TOAST_MAX = 3",
            "TOAST_DURATION_MS",
            "TOAST_EXIT_MS",
            "toast-leaving",
            'setAttribute("role", "status")',
            "textContent = label",
            "textContent = title",
            "toastItems.size >= TOAST_MAX",
            "setTimeout(() => dismissToast(id, false), duration)",
            # Événements clés câblés
            '"Jeu lancé"',
            '"Jeu arrêté"',
            '"Jeu terminé : "',
            '"Erreur de lancement"',
            '"Lancement refusé"',
            '"Connexion perdue"',
            '"Connexion rétablie"',
            '"Manettes réordonnées"',
            '"Vibration désactivée"',
            "déjà en cours",
            "scheduleReconnect",
            "recoveredAfterDrop",
            "isTunneledAccess",
            "TUNNEL_RECONNECT_MAX_ATTEMPTS",
            '"Tunnel interrompu"',
            '"Tunnel terminé"',
            "resetReconnectState",
            "syncStatsToastOffset",
            "stream-stats-visible",
            "toasts-top-stats",
            # Hooks de test
            "__gshineNotify",
            "__gshineToastsState",
            "__gshineClearToasts",
            "__lgpWebstreamNotify",
            "__lgpWebstreamToastsState",
            "__lgpWebstreamClearToasts",
        ):
            self.assertIn(needle, js)


if __name__ == "__main__":
    unittest.main()
