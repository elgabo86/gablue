#!/usr/bin/python3
"""Bout en bout hors micro : PCM français → TinyASR → parseur → rapport hidraw."""

import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

RACINE = pathlib.Path(__file__).resolve().parent.parent
SCRIPT = RACINE / "dscolor"
FIXTURE = RACINE / "tests" / "fixtures" / "rouge.pcm"


@unittest.skipUnless(shutil.which("tinyasr"), "tinyasr absent")
class TestBoutEnBout(unittest.TestCase):
    def test_phrase_rouge(self):
        with tempfile.TemporaryDirectory() as tmp:
            hidraw = pathlib.Path(tmp) / "hidraw_factice"
            env = os.environ.copy()
            env["DUALSENSE_HIDRAW"] = str(hidraw)
            r = subprocess.run(
                [sys.executable, str(SCRIPT), "--input-pcm", str(FIXTURE)],
                capture_output=True, text=True, env=env, check=False, timeout=120,
            )
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertIn("rouge", r.stdout)
            rapport = hidraw.read_bytes()
            self.assertEqual(len(rapport), 78)
            self.assertEqual(tuple(rapport[47:50]), (255, 0, 0))
            self.assertIn("→ rouge (255, 0, 0)", r.stdout)


if __name__ == "__main__":
    unittest.main()
