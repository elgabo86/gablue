#!/usr/bin/python3
"""Tests du parseur de couleurs et des rapports hidraw (fichier factice)."""

import contextlib
import importlib.util
import io
import os
import pathlib
import struct
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import zlib

RACINE = pathlib.Path(__file__).resolve().parent.parent
SCRIPT = RACINE / "dstest"

from importlib.machinery import SourceFileLoader

loader = SourceFileLoader("dualsense_color", str(SCRIPT))
spec = importlib.util.spec_from_loader("dualsense_color", loader)
mod = importlib.util.module_from_spec(spec)
loader.exec_module(mod)


class TestCouleurs(unittest.TestCase):
    def test_couleur_simple(self):
        self.assertEqual(mod.trouver_couleur("Mets la lumière en ROUGE, s'il te plaît."), ("rouge", (255, 0, 0)))

    def test_accents_et_feminin(self):
        self.assertEqual(mod.trouver_couleur("vert")[1], (0, 255, 0))
        self.assertEqual(mod.trouver_couleur("lumière verte")[1], (0, 255, 0))
        self.assertEqual(mod.trouver_couleur("bleue")[1], (0, 0, 255))

    def test_motif_le_plus_long(self):
        self.assertEqual(mod.trouver_couleur("bleu ciel")[1], (135, 206, 235))
        self.assertEqual(mod.trouver_couleur("bleu")[1], (0, 0, 255))
        self.assertEqual(mod.trouver_couleur("rouge sang")[1], (178, 34, 34))

    def test_derniere_couleur_gagne(self):
        self.assertEqual(mod.trouver_couleur("rouge puis bleu")[1], (0, 0, 255))

    def test_off(self):
        self.assertEqual(mod.trouver_couleur("éteins la lumière"), ("eteins", (0, 0, 0)))
        self.assertEqual(mod.trouver_couleur("noir")[1], (0, 0, 0))
        self.assertEqual(mod.trouver_couleur("off")[1], (0, 0, 0))
        self.assertEqual(mod.trouver_couleur("stop")[1], (0, 0, 0))
        self.assertEqual(mod.trouver_couleur("arrête")[1], (0, 0, 0))

    def test_sirene(self):
        for texte in ("sirène de police", "sirene", "gyrophare"):
            commande = mod.analyser(texte)
            self.assertIsNotNone(commande, texte)
            self.assertEqual(commande["effet"], "sirene", texte)
        self.assertEqual(mod.analyser("sirene puis rouge")["effet"], "couleur")
        self.assertEqual(mod.analyser("rouge puis sirène")["effet"], "sirene")

    def test_modificateurs(self):
        self.assertEqual(mod.trouver_couleur("rouge plus clair")[1], (255, 102, 102))
        self.assertEqual(mod.trouver_couleur("plus clair", (255, 0, 0))[1], (255, 102, 102))
        self.assertEqual(mod.trouver_couleur("plus foncé", (255, 0, 0))[1], (153, 0, 0))
        self.assertIsNone(mod.trouver_couleur("plus clair"))

    def test_couleurs_simples_completes(self):
        for texte in ("brun", "écarlate", "cramoisi", "olive", "pêche", "prune",
                      "saphir", "turquoise", "moutarde", "taupe", "sarcelle"):
            self.assertIsNotNone(mod.trouver_couleur(texte), texte)
        self.assertEqual(mod.trouver_couleur("brune")[1], (101, 67, 33))
        self.assertEqual(mod.trouver_couleur("vert olive")[1], (107, 142, 35))
        self.assertEqual(mod.trouver_couleur("jaune d'or")[1], (255, 215, 0))
        self.assertEqual(mod.trouver_couleur("bleu roi")[1], (0, 102, 204))

    def test_arc_en_ciel(self):
        for texte in ("arc-en-ciel", "arc en ciel", "arcenciel", "mets un arc-en-ciel"):
            commande = mod.analyser(texte)
            self.assertIsNotNone(commande, texte)
            self.assertEqual(commande["effet"], "arc_en_ciel", texte)
        self.assertEqual(mod.analyser("arc-en-ciel puis rouge")["effet"], "couleur")
        self.assertEqual(mod.analyser("rouge puis arc-en-ciel")["effet"], "arc_en_ciel")

    def test_flash(self):
        commande = mod.analyser("flash rouge")
        self.assertEqual(commande["effet"], "flash")
        self.assertEqual(commande["rgb"], (255, 0, 0))
        self.assertEqual(mod.analyser("flashe bleu ciel")["rgb"], (135, 206, 235))
        self.assertEqual(mod.analyser("rouge flash")["effet"], "couleur")
        self.assertEqual(mod.analyser("flash plus clair", (255, 0, 0))["effet"], "flash")
        self.assertEqual(mod.analyser("flash rouge")["nb"], 3)

    def test_nombre_de_flashs(self):
        self.assertEqual(mod.analyser("4 flash blanc")["nb"], 4)
        self.assertEqual(mod.analyser("4 flash blanc")["rgb"], (255, 255, 255))
        self.assertEqual(mod.analyser("7 flash bleu")["nb"], 7)
        self.assertEqual(mod.analyser("sept flash bleu")["nb"], 7)
        self.assertEqual(mod.analyser("quatre flashs blancs")["nb"], 4)
        self.assertEqual(mod.analyser("flash bleu 7 fois")["nb"], 7)
        self.assertEqual(mod.analyser("flash 2 rouge")["nb"], 2)
        self.assertEqual(mod.analyser("4 fois flash vert")["nb"], 4)
        self.assertEqual(mod.analyser("dix-sept flash rose")["nb"], 17)
        self.assertEqual(mod.analyser("4 flash plus clair", (255, 0, 0))["nb"], 4)
        self.assertEqual(mod.analyser("99 flash rouge")["nb"], mod.NB_FLASH_MAX)

    def test_vibration(self):
        commande = mod.analyser("3 vibrations")
        self.assertEqual(commande["effet"], "vibration")
        self.assertEqual(commande["nb"], 3)
        self.assertEqual(mod.analyser("trois vibrations")["nb"], 3)
        self.assertEqual(mod.analyser("vibre 3 fois")["nb"], 3)
        self.assertEqual(mod.analyser("vibration")["nb"], 1)
        self.assertEqual(mod.analyser("99 vibrations")["nb"], mod.NB_VIBRATION_MAX)
        self.assertEqual(mod.analyser("3 vibrations puis rouge")["effet"], "couleur")
        self.assertEqual(mod.analyser("rouge puis 3 vibrations")["nb"], 3)

    def test_bip(self):
        self.assertEqual(mod.analyser("bip")["effet"], "bip")
        self.assertEqual(mod.analyser("bip")["nb"], 1)
        self.assertEqual(mod.analyser("1 bip")["nb"], 1)
        self.assertEqual(mod.analyser("3 bips")["nb"], 3)
        self.assertEqual(mod.analyser("trois bips")["nb"], 3)
        self.assertEqual(mod.analyser("bip 2 fois")["nb"], 2)
        self.assertEqual(mod.analyser("2 fois bip")["nb"], 2)
        self.assertEqual(mod.analyser("dix-sept bips")["nb"], 17)
        self.assertEqual(mod.analyser("99 bips")["nb"], mod.NB_BIP_MAX)
        self.assertEqual(mod.analyser("rouge puis 2 bips")["effet"], "bip")
        self.assertEqual(mod.analyser("2 bips puis rouge")["effet"], "couleur")
        self.assertEqual(mod.analyser("3 vibrations puis 2 bips")["effet"], "bip")
        self.assertEqual(mod.analyser("2 bips puis 3 vibrations")["effet"], "vibration")

    def test_generer_wav_bips(self):
        with tempfile.TemporaryDirectory() as tmp:
            wav = pathlib.Path(tmp) / "bips.wav"
            mod.generer_wav_bips(wav, nb=3, duree=0.01, pause=0.01, rate=8000)
            with mod.wave.open(str(wav), "rb") as w:
                self.assertEqual(w.getnchannels(), 1)
                self.assertEqual(w.getframerate(), 8000)
                self.assertEqual(
                    w.getnframes(),
                    3 * 80 + 2 * 80,
                    "3 bips de 80 échantillons + 2 pauses de 80",
                )

    def test_hsv_arc_en_ciel(self):
        self.assertEqual(mod.hsv_vers_rgb(0), (255, 0, 0))
        self.assertEqual(mod.hsv_vers_rgb(120), (0, 255, 0))
        self.assertEqual(mod.hsv_vers_rgb(240), (0, 0, 255))

    def test_inexistant(self):
        self.assertIsNone(mod.trouver_couleur("bonjour la lumiere"))
        self.assertIsNone(mod.trouver_couleur(""))


class TestRapportsHidraw(unittest.TestCase):
    def test_rapport_bluetooth(self):
        rapport = mod.construire_rapport((135, 206, 235), bus=0x0005, seq=3)
        self.assertEqual(len(rapport), 78)
        self.assertEqual(rapport[0], 0x31)
        self.assertEqual(rapport[1], 0x30)
        self.assertEqual(rapport[2], 0x10)
        self.assertEqual(rapport[4] & 0x04, 0x04)
        self.assertEqual(tuple(rapport[47:50]), (135, 206, 235))
        crc = struct.unpack("<I", rapport[74:78])[0]
        self.assertEqual(crc, zlib.crc32(bytes([0xA2]) + rapport[:74]) & 0xFFFFFFFF)

    def test_rapport_usb(self):
        rapport = mod.construire_rapport((255, 0, 0), bus=0x0003, seq=0)
        self.assertEqual(len(rapport), 63)
        self.assertEqual(rapport[0], 0x02)
        self.assertEqual(rapport[2] & 0x04, 0x04)
        self.assertEqual(tuple(rapport[45:48]), (255, 0, 0))

    def test_rapport_vibration(self):
        rapport = mod.construire_rapport(None, bus=0x0005, seq=1, moteur=(120, 200))
        self.assertEqual(len(rapport), 78)
        self.assertEqual(rapport[3] & 0x03, 0x02)
        self.assertEqual(rapport[5], 200)  # motor_right
        self.assertEqual(rapport[6], 120)  # motor_left
        self.assertEqual(rapport[41] & 0x04, 0x04)
        self.assertEqual(rapport[4] & 0x04, 0, "lightbar non touchée")
        crc = struct.unpack("<I", rapport[74:78])[0]
        self.assertEqual(crc, zlib.crc32(bytes([0xA2]) + rapport[:74]) & 0xFFFFFFFF)
        usb = mod.construire_rapport(None, bus=0x0003, seq=0, moteur=(120, 200))
        self.assertEqual(len(usb), 63)
        self.assertEqual(usb[1] & 0x03, 0x02)
        self.assertEqual(usb[3], 200)
        self.assertEqual(usb[4], 120)
        self.assertEqual(usb[39] & 0x04, 0x04)
        self.assertEqual(usb[2] & 0x04, 0, "lightbar non touchée")


class ManetteFactice:
    def __init__(self):
        self.writes = []
        self.vibrations = []
        self.lock = threading.Lock()

    def ecrire(self, rgb):
        with self.lock:
            self.writes.append(rgb)

    def vibrer(self, gauche, droite):
        with self.lock:
            self.vibrations.append((gauche, droite))


def _evenement(texte, genre="partial"):
    mots = [{"text": mot, "join": False} for mot in texte.split()]
    if genre == "commit":
        return {"type": "commit", "words": mots}
    return {"type": "partial", "open": mots, "tail": []}


class TestEffets(unittest.TestCase):
    def test_sirene_puis_stop(self):
        manette = ManetteFactice()
        etat = mod.Couleurs(manette)
        etat.gerer(_evenement("rouge"))
        self.assertEqual(manette.writes[-1], (255, 0, 0))
        etat.gerer(_evenement("sirène de police"))
        self.assertEqual(etat.effet_courant, "sirene")
        fin = time.monotonic() + 2
        while time.monotonic() < fin and (0, 0, 255) not in manette.writes:
            time.sleep(0.02)
        self.assertIn((0, 0, 255), manette.writes)
        etat.gerer(_evenement("sirène de police", "commit"))
        etat.gerer(_evenement("stop"))
        self.assertIsNone(etat.effet_courant)
        self.assertEqual(manette.writes[-1], (0, 0, 0))
        n = len(manette.writes)
        time.sleep(0.25)
        self.assertEqual(len(manette.writes), n, "l'animation continue après stop")

    def test_flash_restaure_couleur(self):
        manette = ManetteFactice()
        etat = mod.Couleurs(manette)
        etat.gerer(_evenement("bleu"))
        etat.gerer(_evenement("flash rouge"))
        self.assertEqual(etat.effet_courant, "flash")
        self.assertEqual(manette.writes[-1], (255, 0, 0))
        fin = time.monotonic() + 2
        while time.monotonic() < fin and etat.effet_courant == "flash":
            time.sleep(0.02)
        self.assertIsNone(etat.effet_courant)
        self.assertGreaterEqual(manette.writes.count((0, 0, 0)), 3)
        self.assertEqual(manette.writes[-1], (0, 0, 255))

    def test_flash_quatre_fois(self):
        manette = ManetteFactice()
        etat = mod.Couleurs(manette)
        etat.gerer(_evenement("bleu"))
        etat.gerer(_evenement("4 flash blanc"))
        self.assertEqual(etat.effet_courant, "flash")
        fin = time.monotonic() + 2
        while time.monotonic() < fin and etat.effet_courant == "flash":
            time.sleep(0.02)
        self.assertIsNone(etat.effet_courant)
        self.assertEqual(manette.writes.count((255, 255, 255)), 4)
        self.assertEqual(manette.writes.count((0, 0, 0)), 4)
        self.assertEqual(manette.writes[-1], (0, 0, 255))

    def test_flash_partiels_variants_ne_rejouent_pas(self):
        manette = ManetteFactice()
        etat = mod.Couleurs(manette)
        appels = []
        etat._lancer_flash = lambda rgb, nb=3: appels.append((rgb, nb))
        etat.gerer(_evenement("6 flashs blancs."))
        etat.gerer(_evenement("Six flash blancs. Oui, je mets du blanc."))
        etat.gerer(_evenement("Six flash blancs. Oui, mais du coup"))
        self.assertEqual(appels, [((255, 255, 255), 6)],
                         "un seul flash ×6 malgré les partiels reformulés")

    def test_cle_canonique_variantes(self):
        self.assertEqual(mod.analyser("6 flashs blancs.")["cle"],
                         mod.analyser("Six flash blancs. Oui, je mets du blanc.")["cle"])
        self.assertEqual(mod.analyser("3 vibrations")["cle"],
                         mod.analyser("trois vibrations là")["cle"])

    def test_trois_vibrations(self):
        manette = ManetteFactice()
        etat = mod.Couleurs(manette)
        etat.gerer(_evenement("3 vibrations"))
        self.assertEqual(etat.effet_courant, "vibration")
        fin = time.monotonic() + 3
        while time.monotonic() < fin and etat.effet_courant == "vibration":
            time.sleep(0.02)
        self.assertIsNone(etat.effet_courant)
        actifs = [v for v in manette.vibrations if v != (0, 0)]
        self.assertEqual(actifs, [(200, 200)] * 3)
        self.assertEqual(manette.vibrations[-1], (0, 0))

    def test_vibration_arretee_par_stop(self):
        manette = ManetteFactice()
        etat = mod.Couleurs(manette)
        etat.gerer(_evenement("10 vibrations"))
        time.sleep(0.05)
        etat.gerer(_evenement("stop"))
        self.assertEqual(manette.vibrations[-1], (0, 0))
        n = len(manette.vibrations)
        time.sleep(0.3)
        self.assertEqual(len(manette.vibrations), n, "la vibration continue après stop")

    def test_bip_avec_lecteur_factice(self):
        manette = ManetteFactice()
        with tempfile.TemporaryDirectory() as tmp:
            tmp = pathlib.Path(tmp)
            journal = tmp / "journal.txt"
            lecteur = tmp / "faux_pw_play"
            lecteur.write_text(
                "#!/bin/sh\n"
                "printf '%s\\n' \"$1\" >> \"$DSC_TEST_JOURNAL\"\n"
                "cp \"$1\" \"$DSC_TEST_WAV\"\n",
                encoding="utf-8",
            )
            lecteur.chmod(0o755)
            wav_copie = tmp / "recu.wav"
            os.environ["DSC_TEST_JOURNAL"] = str(journal)
            os.environ["DSC_TEST_WAV"] = str(wav_copie)
            try:
                etat = mod.Couleurs(
                    manette, bip_sink="factice", bip_joueur=str(lecteur)
                )
                etat.gerer(_evenement("3 bips"))
                self.assertEqual(etat.effet_courant, "bip")
                fin = time.monotonic() + 3
                while time.monotonic() < fin and etat.effet_courant == "bip":
                    time.sleep(0.02)
                self.assertIsNone(etat.effet_courant)
                self.assertEqual(len(journal.read_text().splitlines()), 1)
                with mod.wave.open(str(wav_copie), "rb") as w:
                    self.assertGreater(w.getnframes(),
                                       3 * int(mod.BIP_RATE * mod.BIP_DUREE))
            finally:
                del os.environ["DSC_TEST_JOURNAL"]
                del os.environ["DSC_TEST_WAV"]

    def test_bip_arrete_par_stop(self):
        manette = ManetteFactice()
        with tempfile.TemporaryDirectory() as tmp:
            lecteur = pathlib.Path(tmp) / "lecteur_lent"
            lecteur.write_text("#!/bin/sh\nexec sleep 5\n", encoding="utf-8")
            lecteur.chmod(0o755)
            etat = mod.Couleurs(
                manette, bip_sink="factice", bip_joueur=str(lecteur)
            )
            etat.gerer(_evenement("10 bips"))
            time.sleep(0.1)
            etat.gerer(_evenement("stop"))
            self.assertIsNone(etat.effet_courant)
            self.assertEqual(etat._fil, None)

    def test_arc_en_ciel_puis_arret(self):
        manette = ManetteFactice()
        etat = mod.Couleurs(manette)
        etat.gerer(_evenement("vert"))
        etat.gerer(_evenement("arc-en-ciel"))
        fin = time.monotonic() + 2
        while time.monotonic() < fin and len(set(manette.writes[1:])) < 3:
            time.sleep(0.02)
        self.assertGreaterEqual(len(set(manette.writes[1:])), 3)
        etat.arreter()
        self.assertIsNone(etat.effet_courant)
        self.assertEqual(manette.writes[-1], (0, 255, 0))


class TestSourceMicro(unittest.TestCase):
    def test_prefere_bluetooth(self):
        from unittest import mock
        sources = [
            ("alsa_input.usb-Sony_...DualSense...Mic__source",
             "DualSense wireless controller (PS5) Internal Microphone"),
            ("ds-mic", "DualSense Microphone (Bluetooth)"),
        ]
        with mock.patch.object(mod, "lister_sources_audio", return_value=sources):
            self.assertEqual(mod.trouver_source()[0], "ds-mic")

    def test_force_source(self):
        self.assertEqual(mod.trouver_source("ma-source"), ("ma-source", "ma-source"))


class _ManetteCtx:
    def __init__(self, bus, sysfs="", noeud="/dev/hidraw3"):
        self.bus = bus
        self.sysfs = sysfs
        self.noeud = pathlib.Path(noeud)


class TestAssociationAudio(unittest.TestCase):
    """La DualSense choisie dans dstest impose son micro et sa sortie (bips)."""

    def test_usb_suit_la_manette_choisie(self):
        from unittest import mock
        sources = [
            ("alsa_input.usb-Sony_...DualSense...A.Default__Headset__source",
             "DualSense Headset Microphone (USB)"),
            ("ds-mic", "DualSense Internal Microphone (Bluetooth)"),
        ]
        sysfs = {
            "alsa_input.usb-Sony_...DualSense...A.Default__Headset__source":
                "/devices/pci0000:00/0000:00:08.1/0000:c6:00.3/usb1/1-1/1-1:1.0/sound/card2",
        }
        manette = _ManetteCtx(
            0x0003,
            sysfs="/sys/devices/pci0000:00/0000:00:08.1/0000:c6:00.3/usb1/1-1/1-1:1.0/0003:054C:0CE6.0010/hidraw/hidraw3",
        )
        with mock.patch.object(mod, "lister_sources_audio", return_value=sources), \
             mock.patch.object(mod, "_noeuds_audio_sysfs", return_value=sysfs):
            nom, _desc = mod.trouver_source(manette=manette)
        self.assertEqual(nom, "alsa_input.usb-Sony_...DualSense...A.Default__Headset__source")

    def test_deux_usb_chaque_manette_son_micro(self):
        from unittest import mock
        sources = [
            ("alsa_input.usb-Sony_...DualSense...A.Default__Headset__source",
             "DualSense Headset Microphone (USB)"),
            ("alsa_input.usb-Sony_...DualSense...B.Default__Headset__source",
             "DualSense Headset Microphone (USB)"),
        ]
        sysfs = {
            sources[0][0]: "/devices/pci0000:00/usb1/1-1/1-1:1.0/sound/card2",
            sources[1][0]: "/devices/pci0000:00/usb1/1-2/1-2:1.0/sound/card3",
        }
        manette_b = _ManetteCtx(
            0x0003,
            sysfs="/sys/devices/pci0000:00/usb1/1-2/1-2:1.0/0003:054C:0CE6.0006/hidraw/hidraw4",
        )
        with mock.patch.object(mod, "lister_sources_audio", return_value=sources), \
             mock.patch.object(mod, "_noeuds_audio_sysfs", return_value=sysfs):
            nom, _desc = mod.trouver_source(manette=manette_b)
        self.assertEqual(nom, sources[1][0])

    def test_bluetooth_choisit_le_micro_bt(self):
        from unittest import mock
        sources = [
            ("alsa_input.usb-Sony_...DualSense...Mic__source",
             "DualSense Internal Microphone (USB)"),
            ("ds-mic", "DualSense Internal Microphone (Bluetooth)"),
        ]
        manette = _ManetteCtx(0x0005)
        with mock.patch.object(mod, "lister_sources_audio", return_value=sources), \
             mock.patch.object(mod, "_noeuds_audio_sysfs", return_value={}):
            self.assertEqual(mod.trouver_source(manette=manette)[0], "ds-mic")

    def test_sink_bips_suit_la_manette_choisie(self):
        from unittest import mock
        sinks = [
            ("dualsense-neo", "DualSense (Bluetooth)"),
            ("alsa_output.usb-Sony_...DualSense...Default__Speaker__sink",
             "DualSense (USB)"),
        ]
        sysfs = {
            sinks[1][0]: "/devices/pci0000:00/usb1/1-1/1-1:1.0/sound/card2",
        }
        usb = _ManetteCtx(
            0x0003,
            sysfs="/sys/devices/pci0000:00/usb1/1-1/1-1:1.0/0003:054C:0CE6.0010/hidraw/hidraw3",
        )
        bt = _ManetteCtx(0x0005)
        with mock.patch.object(mod, "_noeuds_audio_sysfs", return_value=sysfs):
            self.assertEqual(
                mod.choisir_sink_manette(sinks, usb), sinks[1][0]
            )
            self.assertEqual(
                mod.choisir_sink_manette(sinks, bt), "dualsense-neo"
            )
            self.assertEqual(mod.choisir_sink_manette(sinks), "dualsense-neo")


class TestChoixManette(unittest.TestCase):
    @staticmethod
    def _candidats():
        return [
            {"noeud": pathlib.Path("/dev/hidraw10"), "bus": 0x0005, "produit": 0x0CE6,
             "driver": "playstation", "nom": "DualSense Wireless Controller", "uniq": "58:10:31:15:79:f8"},
            {"noeud": pathlib.Path("/dev/hidraw11"), "bus": 0x0003, "produit": 0x0CE6,
             "driver": "playstation", "nom": "DualSense Wireless Controller", "uniq": ""},
        ]

    def test_clignote_et_choisit(self):
        candidats = self._candidats()
        reponses = iter(["x", "r", "2"])
        appels = []
        sortie = io.StringIO()
        with contextlib.redirect_stdout(sortie):
            choisi = mod.choisir_manette(
                candidats, dry_run=False,
                entree=lambda _: next(reponses),
                clignoter=lambda m, n: appels.append((m["noeud"].name, n)),
                pause=lambda _: None,
            )
        self.assertEqual(choisi, candidats[1])
        self.assertEqual(appels, [
            ("hidraw10", 1), ("hidraw11", 2),
            ("hidraw10", 1), ("hidraw11", 2),
        ])
        texte = sortie.getvalue()
        self.assertIn("Réponse invalide", texte)
        self.assertIn("1 clignotement", texte)
        self.assertIn("2 clignotements", texte)

    def test_dry_run_ne_clignote_pas(self):
        candidats = self._candidats()
        appels = []
        with contextlib.redirect_stdout(io.StringIO()):
            choisi = mod.choisir_manette(
                candidats, dry_run=True,
                entree=lambda _: "1",
                clignoter=lambda m, n: appels.append(n),
                pause=lambda _: None,
            )
        self.assertEqual(choisi, candidats[0])
        self.assertEqual(appels, [])


class TestLightbarFactice(unittest.TestCase):
    def _lancer(self, *args, env_sup=None):
        env = os.environ.copy()
        if env_sup:
            env.update(env_sup)
        return subprocess.run(
            [sys.executable, str(SCRIPT), *args],
            capture_output=True, text=True, env=env, check=False,
        )

    def test_set_couleur(self):
        with tempfile.TemporaryDirectory() as tmp:
            hidraw = pathlib.Path(tmp) / "hidraw_factice"
            env = {"DUALSENSE_HIDRAW": str(hidraw)}
            r = self._lancer("--set", "bleu ciel", env_sup=env)
            self.assertEqual(r.returncode, 0, r.stderr)
            rapport = hidraw.read_bytes()
            self.assertEqual(len(rapport), 78)
            self.assertEqual(rapport[0], 0x31)
            self.assertEqual(tuple(rapport[47:50]), (135, 206, 235))
            r = self._lancer("--set", "255,128,0", env_sup=env)
            self.assertEqual(r.returncode, 0, r.stderr)
            rapport = hidraw.read_bytes()
            self.assertEqual(tuple(rapport[47:50]), (255, 128, 0))

    def test_dry_run_n_ecrit_pas(self):
        with tempfile.TemporaryDirectory() as tmp:
            hidraw = pathlib.Path(tmp) / "hidraw_factice"
            hidraw.write_text("0 0 0\n")
            r = self._lancer("--set", "rouge", "--dry-run", env_sup={"DUALSENSE_HIDRAW": str(hidraw)})
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertEqual(hidraw.read_text(), "0 0 0\n")

    def test_couleur_inconnue(self):
        with tempfile.TemporaryDirectory() as tmp:
            hidraw = pathlib.Path(tmp) / "hidraw_factice"
            r = self._lancer("--set", "zzz", env_sup={"DUALSENSE_HIDRAW": str(hidraw)})
            self.assertEqual(r.returncode, 1)


if __name__ == "__main__":
    unittest.main()
