#!/usr/bin/python3
"""Tests des optimisations de latence (TK-10, serveur Rust + client WS)."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = Path(__file__).resolve().parent
for _p in (ROOT, TESTS):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

MEDIA = (ROOT / "core" / "src" / "media.rs").read_text(encoding="utf-8")
MGR = (ROOT / "src" / "manager.rs").read_text(encoding="utf-8")
PAD = (ROOT / "src" / "gamepad.rs").read_text(encoding="utf-8")
SERVER = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))
MAIN = (ROOT / "src" / "main.rs").read_text(encoding="utf-8")
APP = (ROOT / "web" / "app.js").read_text(encoding="utf-8")


class TestLatenceVideo(unittest.TestCase):
    def test_wait_frame_debloque_sur_nouvelle_image(self) -> None:
        # comportement couvert par media::tests::capture_wait_frame_et_arret
        for needle in (
            "pub fn wait_frame",
            "frame.seq != after_seq",
            "fn capture_wait_frame_et_arret",
            "Condvar",
        ):
            self.assertIn(needle, MEDIA)

    def test_front_sans_pacing_fixe(self) -> None:
        # polling manette ~1 ms via MessageChannel (contourne le clamp 4 ms
        # de Chromium sur les timers imbriqués), plus de pacing/transport WebRTC
        self.assertIn("new MessageChannel()", APP)
        self.assertIn("scheduleFastPadTick", APP)
        self.assertIn("pub fn ws_packet", MEDIA)
        self.assertIn("set_nodelay(true)", MAIN)
        self.assertIn("tap_io", MAIN)
        self.assertNotIn("PacedVideoTransport", MEDIA + SERVER)

    def test_capture_i420_sans_double_conversion(self) -> None:
        for needle in (
            "video/x-raw,format=I420",
            "videoconvert n-threads=4",
            "pack_i420",
            "vah264enc",
            "profile=constrained-baseline",
            "out_dims_for_scale",
            "H264Splitter",
        ):
            self.assertIn(needle, MEDIA)
        self.assertNotIn('format="rgb24"', MEDIA)
        self.assertIn("spawn_video_encoder", SERVER)

    def test_encodeur_h264_vaapi_pipeline(self) -> None:
        for needle in (
            "vah264enc name=enc bitrate={} rate-control=cbr key-int-max={}",
            "h264parse config-interval=-1",
            "fdsink fd=1",
            "gst-launch-1.0",
            "video_init",
        ):
            self.assertTrue(needle in MEDIA or needle in SERVER, needle)
        # création de clé forcée = redémarrage encodeur dans la boucle de session
        self.assertIn("let force_key = ctl.force_key.swap(false", SERVER)
        self.assertIn("if ctl.closed.load", SERVER)

    def test_helper_force_key_sans_restart_encodeur(self) -> None:
        helper = (ROOT / "core" / "src" / "gst_helper.py").read_text(encoding="utf-8")
        self.assertIn("video_event_new_upstream_force_key_unit", helper)
        self.assertIn("parse.send_event", helper)
        self.assertIn('include_str!("gst_helper.py")', MEDIA)
        self.assertIn('send_encoder_command(&mut child, "key\\n")', SERVER)
        # Changement de résolution/cadence/débit à chaud par commandes du
        # helper : aucun redémarrage de l'encodeur/pipewiresrc (gamescope
        # crashe dans paint_pipewire sur reconnexion PipeWire à chaud).
        for needle in (
            'format!("scale {} {}\\n"',
            'format!("fps {}\\n"',
            'format!("bitrate {}\\n"',
            "enc.set_property(\"bitrate\"",
            "scalecaps.set_property(\"caps\"",
            "fps_state[\"target\"] = fps",
            "Gst.PadProbeReturn.DROP",
            "add_probe(",
        ):
            self.assertTrue(needle in SERVER or needle in helper, needle)
        # Pas de videorate/caps framerate dynamiques : pipewiresrc échoue en
        # not-negotiated ; la décimation passe par la sonde de pad.
        self.assertNotIn("videorate", MEDIA)
        self.assertNotIn("|| force_key", SERVER)
        self.assertNotIn("|| out_w != cur_w", SERVER)
        # Réglages/image clé appliqués en ≤ 2 ms par la boucle de session.
        self.assertIn("ENCODER_POLL_INTERVAL: Duration = Duration::from_millis(2)", SERVER)
        self.assertIn("std::thread::sleep(ENCODER_POLL_INTERVAL)", SERVER)
        # Dimensions lues dans la SPS réelle (suit un scale à chaud).
        self.assertIn("pub fn sps_dimensions", MEDIA)
        self.assertIn("sps_dimensions(sps)", SERVER)

    def test_serveur_survit_perte_xwayland(self) -> None:
        inp = (ROOT / "src" / "input.rs").read_text(encoding="utf-8")
        for needle in (
            "XSetIOErrorHandler",
            "x_io_error_handler",
            "XSetErrorHandler",
            "x_error_handler",
            "guarded_xcall",
            "longjmp",
        ):
            self.assertIn(needle, inp)
        # gamescope arrêté avant toute déconnexion PipeWire dans stop_locked.
        stop = MGR[MGR.index("async fn stop_locked") :]
        self.assertLess(stop.index("stop_game_run"), stop.index("self.live.detach()"))

    def test_banc_present(self) -> None:
        for rel in ("tests/latency_game.py", "tests/bench_latency.py", "tests/bench_latency.mjs"):
            self.assertTrue((ROOT / rel).is_file(), rel)


class TestLatenceManette(unittest.TestCase):
    def test_ecriture_uinput_groupee(self) -> None:
        # un seul os.write groupé : encode_events + write_events, couvert par
        # gamepad::tests::evenements_et_diff_state
        for needle in (
            "fn encode_events",
            "std::mem::size_of::<InputEvent>()",
            "buf.extend_from_slice(bytes)",
            "libc::write(self.fd, buf.as_ptr()",
            "fn evenements_et_diff_state",
        ):
            self.assertIn(needle, PAD)

    def test_write_state_envoie_seulement_les_changements(self) -> None:
        for needle in (
            "fn diff_state",
            "state.axes.get(name).copied() != Some(*value)",
            "state.buttons.get(name).copied() != Some(*value)",
            "let mut events = diff_state(&mut state, axes, buttons);",
            "if !events.is_empty()",
        ):
            self.assertIn(needle, PAD)


class TestLatenceAudioEtPacing(unittest.TestCase):
    def test_audio_10ms_et_buffer_reduit(self) -> None:
        for needle in (
            "pub const AUDIO_CHUNK_SAMPLES: usize = 480;",
            "pub const AUDIO_CHUNK_BYTES: usize = AUDIO_CHUNK_SAMPLES * 2 * 2;",
            "pub const AUDIO_QUEUE_CHUNKS: usize = 16;",
            "buffer-time=10000",
            "latency-time=5000",
            ".monitor",
            "pub struct OpusEncoder",
            "libopus.so.0",
        ):
            self.assertIn(needle, MEDIA)
        self.assertIn("AUDIO_RATE", MEDIA)
        self.assertIn("OpusEncoder::new", SERVER)
        self.assertIn("audio_session_task", SERVER)

    def test_audio_fanout_borne(self) -> None:
        self.assertIn("tokio::sync::broadcast::channel", MEDIA)
        self.assertIn("AUDIO_QUEUE_CHUNKS", MEDIA)
        self.assertIn("fn audio_fanout_multi_spectateurs", MEDIA)


if __name__ == "__main__":
    unittest.main()
