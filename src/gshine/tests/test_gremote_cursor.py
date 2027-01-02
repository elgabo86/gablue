#!/usr/bin/python3
"""Contrat filaire et intégration du curseur distant gremote (TK-24).

Le décodage bitmap, la déduplication et le changement de forme sont couverts
par les tests unitaires Rust de `remote/src/cursor.rs` (appelés par
`test_rust_unit.py`) ; ce test vérifie le câblage serveur/client/page web,
le crochet PipeWire et le protocole JSON.
"""

from __future__ import annotations

import re
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


class TestGremoteCursor(unittest.TestCase):
    def test_kwin_demande_la_metadonnee_curseur(self) -> None:
        kwin = (ROOT / "remote" / "src" / "kwin.rs").read_text(encoding="utf-8")
        self.assertIn("Pointer::Metadata", kwin)
        self.assertNotIn("Pointer::Hidden", kwin)
        self.assertNotIn("Pointer::Embedded", kwin)
        self.assertEqual(kwin.count("Pointer::Metadata"), 2)

    def test_crochet_dans_le_pipeline_sans_second_consommateur(self) -> None:
        # KWin n'accepte qu'un consommateur utile de son nœud screencast : la
        # métadonnée est lue dans pipewiresrc via le crochet LD_PRELOAD.
        hook = (ROOT / "remote" / "cursor_hook.c").read_text(encoding="utf-8")
        for needle in (
            "SPA_META_Cursor",
            "pw_stream_dequeue_buffer",
            "bitmap_offset",
            "SPA_VIDEO_FORMAT_RGBA",
            "GREMOTE_CURSOR_FD",
            '{"hidden":true}',
        ):
            self.assertIn(needle, hook)
        media = (ROOT / "core" / "src" / "media.rs").read_text(encoding="utf-8")
        for needle in (
            "GREMOTE_CURSOR_FD",
            "LD_PRELOAD",
            "/usr/lib64/gremote-cursor-hook.so",
            "UnixStream::pair()",
        ):
            self.assertIn(needle, media)
        build = (ROOT.parent.parent / "files" / "scripts" / "build-gshine").read_text(
            encoding="utf-8"
        )
        self.assertIn("libgremote-cursor-hook.so", build)
        self.assertIn("cursor_hook.c", build)
        container = (ROOT.parent.parent / "Containerfile-gablue").read_text(encoding="utf-8")
        self.assertIn("/usr/lib64/gremote-cursor-hook.so", container)
        # Plus de second flux PipeWire (il affamait la vidéo KWin).
        streamd = (ROOT / "remote" / "src" / "bin" / "streamd.rs").read_text(encoding="utf-8")
        cursor_rs = (ROOT / "remote" / "src" / "cursor.rs").read_text(encoding="utf-8")
        for forbidden in ("spawn_listener", "CursorListener", "start_cursor_watch"):
            self.assertNotIn(forbidden, streamd)
            self.assertNotIn(forbidden, cursor_rs)
        self.assertNotIn('pipewire = "0.10"', (ROOT / "remote" / "Cargo.toml").read_text())

    def test_protocole_curseur_forme_et_cache(self) -> None:
        cursor = (ROOT / "remote" / "src" / "cursor.rs").read_text(encoding="utf-8")
        for needle in (
            "CursorTracker",
            "CursorShared",
            "from_premultiplied",
            "from_hook_json",
            "MAX_CURSOR_DIMENSION",
            "shape_id",
            "unpremultiply_rgba",
            "hidden",
            '"t": "cursor"',
            '"rgba"',
            '"hidden": true',
        ):
            self.assertIn(needle, cursor)
        streamd = (ROOT / "remote" / "src" / "bin" / "streamd.rs").read_text(encoding="utf-8")
        for needle in ("CursorShape::from_hook_json", "cursor.publish", "cursor_rx", "cursor_sink"):
            self.assertIn(needle, streamd)

    def test_client_natif_et_page_assistance(self) -> None:
        proto = (ROOT / "remote" / "src" / "bin" / "client" / "proto.rs").read_text(encoding="utf-8")
        self.assertIn('"cursor"', proto)
        self.assertIn("parse_ws_message", proto)
        main = (ROOT / "remote" / "src" / "bin" / "client" / "main.rs").read_text(encoding="utf-8")
        self.assertIn("UserEvent::Cursor", main)
        self.assertIn("CustomCursor::from_rgba", main)
        self.assertIn("WaylandCursor", main)
        self.assertIn("shape.hidden", main)
        wl_cursor = (ROOT / "remote" / "src" / "bin" / "client" / "wl_cursor.rs").read_text(
            encoding="utf-8"
        )
        for needle in (
            "set_cursor",
            "wl_shm",
            "last_serial",
            "Argb8888",
            "memfd_create",
            "desired.hidden",
            "set_cursor(serial, None, 0, 0)",
        ):
            self.assertIn(needle, wl_cursor)
        # Options existantes --local-cursor / --hide-local-cursor intactes.
        self.assertIn("--local-cursor", main)
        self.assertIn("--hide-local-cursor", main)

        html = (ROOT / "web" / "assistance.html").read_text(encoding="utf-8")
        for needle in (
            'typ === "cursor"',
            "function applyCursor",
            "canvas.style.cursor",
            'canvas.style.cursor = "none"',
            "msg.hidden === true",
            "toDataURL(\"image/png\")",
            "new ImageData(rgba, w, h)",
        ):
            self.assertIn(needle, html)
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


if __name__ == "__main__":
    unittest.main()
