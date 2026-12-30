#!/usr/bin/python3
"""Tests statiques de la porte Gshine (rapides, sans lancer de jeu)."""

from __future__ import annotations

import py_compile
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def rust_sources() -> str:
    return "\n".join(
        p.read_text(encoding="utf-8")
        for p in sorted((ROOT / "src").glob("*.rs"))
        + sorted((ROOT / "core" / "src").glob("*.rs"))
    )


class TestStatic(unittest.TestCase):
    def test_python_syntax(self) -> None:
        for rel in ("server.py", "tests/fake_game.py"):
            cfile = Path(tempfile.gettempdir()) / f"gshine-{Path(rel).name}c"
            py_compile.compile(str(ROOT / rel), cfile=str(cfile), doraise=True)

    def test_wrapper_rust(self) -> None:
        srv = (ROOT / "server.py").read_text(encoding="utf-8")
        for needle in ("cargo", "gshine", "os.execv", "GSHINE_BIN"):
            self.assertIn(needle, srv)
        self.assertTrue((ROOT / "Cargo.toml").is_file())
        self.assertTrue((ROOT / "src" / "main.rs").is_file())
        self.assertTrue((ROOT / "core" / "Cargo.toml").is_file())

    def test_web_assets(self) -> None:
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        self.assertIn("<video", html)
        self.assertIn('id="wsCanvas"', html)
        self.assertIn("/app.js", html)
        for needle in (
            "getGamepads",
            "WebSocket",
            "new VideoDecoder(",
            "new AudioDecoder(",
            't: "pad"',
            "handleWsBinary",
        ):
            self.assertIn(needle, js)

    def test_assistance_web_assets(self) -> None:
        html = (ROOT / "web" / "assistance.html").read_text(encoding="utf-8")
        for needle in ("Assistance à distance", "VideoDecoder", "new WebSocket"):
            self.assertIn(needle, html)
        for absent in (
            "Envoyer des fichiers",
            "Télécharger…",
            "clipToggle",
            "dropOverlay",
            "xferKey",
            "/api/files/upload",
        ):
            self.assertNotIn(absent, html)
        import re
        import subprocess
        script = re.search(r"<script>(.*?)</script>", html, re.S)
        self.assertIsNotNone(script)
        with tempfile.NamedTemporaryFile("w", suffix=".js", delete=False) as handle:
            handle.write(script.group(1))
            path = Path(handle.name)
        try:
            r = subprocess.run(["node", "--check", str(path)], capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, r.stderr)
        finally:
            path.unlink(missing_ok=True)

    def test_server_invariants(self) -> None:
        srv = rust_sources()
        for needle in (
            "VirtualGamepad",
            "uinput",
            "Xbox 360 Controller",
            "--backend",
            "headless",
            "pipewiresrc",
            "target-object=",
            "PULSE_SINK",
            "lgplaunch",
            "gwine",
            "vah264enc",
        ):
            self.assertIn(needle, srv)

    def test_fake_game_reads_virtual_pad(self) -> None:
        fake = (ROOT / "tests/fake_game.py").read_text(encoding="utf-8")
        self.assertIn("py-evdev-uinput", fake)
        self.assertIn("Xbox 360 Controller", fake)

    def test_plus_de_webrtc_cote_serveur(self) -> None:
        cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
        self.assertNotIn("aiortc", cargo.lower())
        srv = rust_sources()
        self.assertNotIn("RTCPeerConnection", srv)
        self.assertNotIn("webrtc", (ROOT / "web/app.js").read_text(encoding="utf-8").lower())
        self.assertIn("ws_packet", srv)


if __name__ == "__main__":
    unittest.main()
