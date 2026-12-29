#!/usr/bin/python3
"""Lance les tests unitaires Rust (logique serveur : réglages, auth, manettes,
XTest, manager, média, tunnel, gamelist...)."""

from __future__ import annotations

import re
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


class TestRustUnit(unittest.TestCase):
    def test_cargo_test(self) -> None:
        r = subprocess.run(
            ["cargo", "test", "--quiet", "--workspace"],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            timeout=300,
        )
        out = (r.stdout or "") + (r.stderr or "")
        self.assertEqual(r.returncode, 0, out[-4000:])
        # Workspace : plusieurs binaires de test (gshine, gshine-core,
        # gremote-stream) émettent chacun leur ligne « test result ».
        matches = re.findall(r"test result: ok\. (\d+) passed; (\d+) failed", out)
        self.assertTrue(matches, out[-2000:])
        passed = sum(int(a) for a, _b in matches)
        failed = sum(int(b) for _a, b in matches)
        self.assertGreaterEqual(passed, 60, "tests unitaires Rust attendus")
        self.assertEqual(failed, 0)

    def test_sans_webrtc_ni_aiortc(self) -> None:
        cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
        self.assertNotIn("aiortc", cargo.lower())
        self.assertNotIn("webrtc", cargo)
        for p in (ROOT / "src").glob("*.rs"):
            text = p.read_text(encoding="utf-8")
            self.assertNotIn("aiortc", text, p.name)
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        for needle in ("RTCPeerConnection", "createOffer", "createAnswer", "RTCRtpSender"):
            self.assertNotIn(needle, js)
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        self.assertNotIn("webrtc", html.lower())


if __name__ == "__main__":
    unittest.main()
