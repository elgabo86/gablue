"""Cases « Audio des manettes » : marqueurs et appels systemctl --user."""

import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from gablue_manager import local  # noqa: E402


class ManettesAudioTest(unittest.TestCase):
    def test_defaut_active_marqueurs_et_apply(self):
        with tempfile.TemporaryDirectory() as tmp:
            with mock.patch.dict(os.environ, {"HOME": tmp}), \
                 mock.patch.object(local, "_run", return_value=(0, "")) as run:
                state = local.manette_audio_state()
                self.assertTrue(state["dualsense"])
                self.assertTrue(state["ds4"])

                ok, err = local.manette_audio_apply(
                    {"dualsense": False, "ds4": False},
                )
                self.assertTrue(ok, err)
                base = Path(tmp) / ".config" / "gablue"
                self.assertTrue((base / "dualsense-bt.off").exists())
                self.assertTrue((base / "ds4-bt.off").exists())
                self.assertFalse(local.manette_audio_state()["dualsense"])
                argv = [call.args[0] for call in run.call_args_list]
                self.assertIn(
                    ["--user", "stop", "dualsense-neo.service"],
                    [args[1:] for args in argv],
                )
                self.assertIn(
                    ["--user", "restart", "ds4bt.path"],
                    [args[1:] for args in argv],
                )

                run.reset_mock()
                ok, err = local.manette_audio_apply(
                    {"dualsense": True, "ds4": True},
                )
                self.assertTrue(ok, err)
                self.assertFalse((base / "ds4-bt.off").exists())
                self.assertTrue(local.manette_audio_state()["ds4"])
                argv = [call.args[0] for call in run.call_args_list]
                self.assertNotIn(
                    ["--user", "stop", "ds4bt.service"],
                    [args[1:] for args in argv],
                )
                self.assertIn(
                    ["--user", "restart", "dualsense-neo.path"],
                    [args[1:] for args in argv],
                )

    def test_echec_systemctl_remonte(self):
        with tempfile.TemporaryDirectory() as tmp:
            with mock.patch.dict(os.environ, {"HOME": tmp}), \
                 mock.patch.object(
                     local, "_run", return_value=(1, "Failed to connect to bus"),
                 ):
                ok, err = local.manette_audio_apply({"ds4": False})
                self.assertFalse(ok)
                self.assertIn("ds4bt.path", err)
