#!/usr/bin/python3
"""Qualité gremote : CBR inchangé et image clé sur changement sec (TK-25).

Gshine et son mode Auto restent en CBR (comportement inchangé) ; gremote garde
le même CBR sans option de quantizer, et la sonde de changement sec de
`gst_helper.py` n'est activée que par gremote (argv[7] = 1, `fps_cap` fourni).
Le VBR (débit insuffisant sur gen1) et `max-qp` (oscillation du quantizer /
scintillement du fond statique sous CBR) ont été écartés après mesure réelle.
"""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


class TestGremoteQualite(unittest.TestCase):
    def test_cbr_inchange_sans_vbr_ni_max_qp(self) -> None:
        media = (ROOT / "core" / "src" / "media.rs").read_text(encoding="utf-8")
        self.assertIn("rate-control=cbr key-int-max={}", media)
        self.assertIn("h264_encoder_params(kbps, H264_KEY_INT_MAX)", media)
        self.assertNotIn("rate-control=vbr", media)
        self.assertNotIn("pub max_qp", media)
        self.assertNotIn("max-qp={}", media)
        # Gshine garde le CBR par défaut (mode Auto intact).
        stream = (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8")
        self.assertNotIn("encoder_vbr", stream)
        self.assertNotIn("encoder_max_qp", stream)
        streamd = (ROOT / "remote" / "src" / "bin" / "streamd.rs").read_text(encoding="utf-8")
        self.assertNotIn("encoder_vbr", streamd)
        self.assertNotIn("encoder_max_qp", streamd)
        # Débit par défaut et cadence max gremote inchangés.
        self.assertIn("const KEY_INT_MAX_FPS: u32 = 60;", streamd)
        self.assertIn("let mut quality: u32 = 75;", streamd)

    def test_detection_changement_sec_dans_gst_helper(self) -> None:
        helper = (ROOT / "core" / "src" / "gst_helper.py").read_text(encoding="utf-8")
        for needle in (
            "scene_enabled = (sys.argv[7].strip() == \"1\")",
            "SCENE_CUT_THRESHOLD",
            "scene_sample(buf)",
            "extract_dup(",
            "changement sec détecté",
            "send_key()",
            'scene_state["pending"]',
            "or scene_enabled",
        ):
            self.assertIn(needle, helper)
        # La trame de la coupure devient IDR immédiatement (pas de report au
        # tour de boucle principal qui laissait passer une P-frame coûteuse).
        self.assertNotIn("idle_add(request_scene_key)", helper)
        media = (ROOT / "core" / "src" / "media.rs").read_text(encoding="utf-8")
        self.assertIn('if max_fps.is_some() { "1" } else { "0" }', media)
        # La sonde est posée sur le pad de scalecaps à chaud, sans redémarrer
        # pipewiresrc ; Gshine (fps_cap None) envoie 0.
        self.assertIn("set_fps_probe(target_fps < source_fps or cap_state[\"fps\"] > 0 or scene_enabled)", helper)
        self.assertIn(".arg(if max_fps.is_some() { \"1\" } else { \"0\" })", media)


if __name__ == "__main__":
    unittest.main()
