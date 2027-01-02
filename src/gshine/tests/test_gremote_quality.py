#!/usr/bin/python3
"""Qualité gremote : CBR + max-qp au départ et image clé sur changement sec (TK-25).

Gshine et son mode Auto restent en CBR (comportement inchangé) ; gremote garde
le CBR et plafonne le quantizer (`max-qp=30`) pour les premières images, et la
sonde de changement sec de `gst_helper.py` n'est activée que par gremote
(argv[7] = 1, `fps_cap` fourni). Le VBR a été écarté après mesure réelle sur
gen1 (débit insuffisant).
"""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


class TestGremoteQualite(unittest.TestCase):
    def test_cbr_max_qp_pour_gremote_seulement(self) -> None:
        media = (ROOT / "core" / "src" / "media.rs").read_text(encoding="utf-8")
        self.assertIn("pub max_qp: Option<u32>", media)
        self.assertIn("rate-control=cbr{}", media)
        self.assertIn("max-qp={}", media)
        self.assertIn("h264_encoder_params(kbps, cfg.max_qp, H264_KEY_INT_MAX)", media)
        self.assertNotIn("rate-control=vbr", media)
        # Gshine garde le CBR par défaut (mode Auto intact).
        stream = (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8")
        self.assertIn("pub encoder_max_qp: Option<u32>", stream)
        self.assertIn("encoder_max_qp: None", stream)
        self.assertIn("max_qp: encoder_max_qp", stream)
        streamd = (ROOT / "remote" / "src" / "bin" / "streamd.rs").read_text(encoding="utf-8")
        self.assertIn("encoder_max_qp: Some(30)", streamd)
        self.assertNotIn("encoder_vbr", streamd)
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
