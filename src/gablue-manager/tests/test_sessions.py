"""Tests des sessions de contrôle à distance partagées Manager / tray.

Aucun affichage, aucun privilège : fichiers JSON dans un dossier temporaire
(`GREMOTE_STATE_DIR`), processus `sleep` réels chef de leur groupe pour la
vivacité et l'arrêt (`/proc/<pid>/stat`).
"""

import contextlib
import json
import os
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from gablue_manager import sessions, traystate  # noqa: E402


@contextlib.contextmanager
def dossier_etat():
    ancien = os.environ.get("GREMOTE_STATE_DIR")
    with tempfile.TemporaryDirectory(prefix="gablue-sessions-") as dossier:
        os.environ["GREMOTE_STATE_DIR"] = dossier
        try:
            yield Path(dossier)
        finally:
            if ancien is None:
                os.environ.pop("GREMOTE_STATE_DIR", None)
            else:
                os.environ["GREMOTE_STATE_DIR"] = ancien


def lancer_groupe(secondes: int = 30) -> subprocess.Popen:
    """Processus réel chef de son propre groupe (`start_new_session`)."""
    return subprocess.Popen(
        ["sleep", str(secondes)],
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL, start_new_session=True,
    )


def ecrire_session(dossier: Path, pid: int, **extra) -> Path:
    info = sessions._proc_stat(pid)
    assert info is not None
    _etat, _ppid, _pgrp, starttime = info
    document = {
        "version": 1, "kind": "bureau-distant", "role": "sortant",
        "pid": pid, "pgid": pid, "starttime": starttime,
        "since": 1_800_000_000.0, "target": "gab@gen1",
        **extra,
    }
    chemin = dossier / f"gremote-{pid}.json"
    chemin.write_text(json.dumps(document), encoding="utf-8")
    return chemin


class SessionsTest(unittest.TestCase):
    def test_lecture_et_vivacite(self):
        with dossier_etat() as dossier:
            self.assertEqual(sessions.lire_sessions(dossier), [])
            # Fichier invalide, pid inexistant, kind inconnu : ignorés.
            (dossier / "casse.json").write_text("{pas du json", encoding="utf-8")
            (dossier / "mort.json").write_text(json.dumps({
                "version": 1, "kind": "bureau-distant", "pid": 999_999,
                "pgid": 999_999, "starttime": 1, "since": 1.0,
            }), encoding="utf-8")
            (dossier / "inconnu.json").write_text(json.dumps({
                "version": 1, "kind": "autre", "pid": 1, "pgid": 1,
                "starttime": 1, "since": 1.0,
            }), encoding="utf-8")
            proc = lancer_groupe()
            try:
                chemin = ecrire_session(dossier, proc.pid)
                vivantes = sessions.lire_sessions()
                self.assertEqual(len(vivantes), 1)
                session = vivantes[0]
                self.assertEqual(session["pid"], proc.pid)
                self.assertEqual(session["kind"], "bureau-distant")
                self.assertEqual(session["label"], "Bureau distant")
                self.assertEqual(session["target"], "gab@gen1")
                # Mauvais starttime : PID réutilisé jamais cru.
                document = json.loads(chemin.read_text(encoding="utf-8"))
                fou = dict(document, starttime=document["starttime"] + 1)
                self.assertIsNone(sessions.session_live(fou))
                # Mauvais groupe (pas chef de groupe) : refusé aussi.
                self.assertIsNone(sessions.session_live(dict(document, pgid=1)))
                # Doublon de PID dans deux fichiers : une seule session.
                (dossier / "copie.json").write_text(
                    json.dumps(document), encoding="utf-8"
                )
                self.assertEqual(len(sessions.lire_sessions()), 1)
            finally:
                proc.terminate()
                proc.wait(timeout=5)

    def test_assistance_et_phrases_de_menu(self):
        maintenant = 1_800_000_000.0
        base = {
            "pid": 111, "pgid": 111, "starttime": 123,
            "kind": "assistance", "role": "entrant",
            "label": "Assistance", "target": "", "since": maintenant - 42,
        }
        une = sessions.resume([base], maintenant=maintenant)
        self.assertTrue(une["active"])
        self.assertEqual(une["icon"], "gablue-remote")
        self.assertEqual(une["lines"], ["Assistance · depuis 42 s"])
        self.assertEqual(une["menu"], ["Arrêter la session distante"])
        self.assertEqual(une["title"], "Assistance · depuis 42 s")
        self.assertEqual(une["sessions"][0]["arret"],
                         "Arrêter la session distante")
        deux = sessions.resume([
            base,
            {**base, "pid": 222, "pgid": 222, "starttime": 456,
             "kind": "bureau-distant", "role": "sortant",
             "label": "Bureau distant", "target": "gab@gen1",
             "since": maintenant - 3600},
        ], maintenant=maintenant)
        self.assertEqual(deux["count"], 2)
        self.assertEqual(deux["title"], "2 sessions distantes")
        self.assertIn("Arrêter la session distante — Assistance", deux["menu"])
        self.assertIn(
            "Arrêter la session distante — Bureau distant (gab@gen1)",
            deux["menu"],
        )
        vide = sessions.resume([], maintenant=maintenant)
        self.assertFalse(vide["active"])
        self.assertEqual(vide["menu"], [])
        self.assertEqual(vide["icon"], "")
        for secondes, attendu in (
            (-5, "depuis 0 s"), (12, "depuis 12 s"), (59.9, "depuis 59 s"),
            (60, "depuis 1 min"), (3600, "depuis 1 h 00 min"),
            (3660, "depuis 1 h 01 min"), (86400, "depuis 1 j 0 h"),
        ):
            self.assertEqual(sessions.duree_depuis(secondes), attendu)

    def test_pour_cibles(self):
        liste = [
            {"pid": 1, "target": "gab@gen1"},
            {"pid": 2, "target": "bob@192.168.1.110"},
            {"pid": 3, "target": ""},
        ]
        # Le compte n'est pas discriminant : même hôte suffit (« adresse sans
        # le compte » quand TARGET est donné sans @).
        self.assertEqual(
            [s["pid"] for s in sessions.pour_cibles(
                liste, {"gab@gen1", "gab@192.168.1.110"})],
            [1, 2],
        )
        self.assertEqual(
            [s["pid"] for s in sessions.pour_cibles(
                liste, {"gab@10.0.0.5"})],
            [],
        )
        self.assertEqual(sessions.pour_cibles(liste, set()), [])

    def test_arret_groupe_et_cli(self):
        with dossier_etat() as dossier:
            principal = subprocess.Popen(
                ["bash", "-c", "sleep 30 & wait"],
                stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL, start_new_session=True,
            )
            try:
                ecrire_session(dossier, principal.pid)
                enfant = subprocess.check_output(
                    ["pgrep", "-P", str(principal.pid)], text=True
                ).split()[0]
                self.assertEqual(sessions.main_stop(str(principal.pid)), 0)
                self.assertIsNotNone(principal.wait(timeout=5))
                # L'enfant du groupe est tué avec le chef (killpg).
                time.sleep(0.2)
                self.assertFalse(Path(f"/proc/{enfant}").exists())
                # L'arbre a déjà disparu : plus de session, CLI idempotent faux.
                self.assertEqual(sessions.lire_sessions(), [])
                self.assertEqual(sessions.main_stop(str(principal.pid)), 1)
                self.assertEqual(sessions.main_stop("pas-un-pid"), 2)
            finally:
                if principal.poll() is None:
                    principal.kill()
                    principal.wait(timeout=5)

    def test_etat_tray_actif_puis_disparu(self):
        with dossier_etat() as dossier:
            proc = lancer_groupe()
            try:
                ecrire_session(dossier, proc.pid, since=time.time() - 5)
                document = traystate.build()
                self.assertTrue(document["remote_active"])
                self.assertEqual(document["remote_menu"],
                                 ["Arrêter la session distante"])
                self.assertIn("Session distante", document["tooltip"])
                self.assertTrue(any(
                    "Bureau distant" in ligne and "gab@gen1" in ligne
                    for ligne in document["tooltip"]
                ))
                self.assertEqual(document["remote"]["count"], 1)
                # Le processus meurt sans retirer son fichier (SIGKILL) :
                # l'état disparaît, aucun fichier fantôme affiché.
                proc.kill()
                proc.wait(timeout=5)
                apres = traystate.build()
                self.assertFalse(apres["remote_active"])
                self.assertEqual(apres["remote"]["sessions"], [])
                self.assertNotIn("Session distante", apres["tooltip"])
            finally:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait(timeout=5)

    def test_gremote_enregistre_et_arrete_la_session(self):
        """Le vrai script gremote (ssh/client simulés) écrit puis retire l'état."""
        gremote = ROOT.parent.parent / "files/system/all/usr/bin/gremote"
        if not gremote.is_file():
            self.skipTest("script gremote absent de cet arbre")
        with dossier_etat() as dossier, tempfile.TemporaryDirectory(
            prefix="gablue-fakebin-"
        ) as bin_dir:
            bin_path = Path(bin_dir)
            faux_ssh = bin_path / "ssh"
            faux_ssh.write_text(
                "#!/usr/bin/bash\n"
                "echo 'GREMOTE-STREAM-READY 3499 virtual 1920x1080'\n"
                "sleep 30\n",
                encoding="utf-8",
            )
            faux_ssh.chmod(0o755)
            faux_client = bin_path / "gremote-client"
            faux_client.write_text(
                "#!/usr/bin/bash\ncat >/dev/null\nsleep 30\n",
                encoding="utf-8",
            )
            faux_client.chmod(0o755)
            env = dict(os.environ)
            env.update({
                "PATH": f"{bin_dir}:/usr/bin:/bin",
                "GREMOTE_STATE_DIR": str(dossier),
                "GREMOTE_CLIENT_BIN": str(faux_client),
                "HOME": str(dossier),
                "XDG_RUNTIME_DIR": str(dossier / "run"),
            })
            (dossier / "run").mkdir()
            proc = subprocess.Popen(
                ["/usr/bin/bash", str(gremote), "gab@gen1"],
                stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL, start_new_session=True, env=env,
            )
            try:
                fichier = dossier / f"gremote-{proc.pid}.json"
                for _ in range(100):
                    if fichier.is_file():
                        break
                    if proc.poll() is not None:
                        self.fail(f"gremote sorti trop tôt ({proc.returncode})")
                    time.sleep(0.05)
                self.assertTrue(fichier.is_file(), "fichier de session absent")
                document = json.loads(fichier.read_text(encoding="utf-8"))
                self.assertEqual(document["kind"], "bureau-distant")
                self.assertEqual(document["role"], "sortant")
                self.assertEqual(document["pid"], proc.pid)
                self.assertEqual(document["pgid"], proc.pid)
                self.assertEqual(document["target"], "gab@gen1")
                self.assertGreaterEqual(document["starttime"], 0)
                vivantes = sessions.lire_sessions()
                self.assertEqual([s["pid"] for s in vivantes], [proc.pid])
                etat = traystate.build()
                self.assertTrue(etat["remote_active"])
                self.assertIn("Arrêter la session distante", etat["remote_menu"])
                # Arrêt depuis le tray/Manager : le groupe meurt, le trap
                # retire le fichier et le tray ne voit plus rien.
                self.assertEqual(sessions.main_stop(str(proc.pid)), 0)
                self.assertIsNotNone(proc.wait(timeout=5))
                self.assertFalse(fichier.exists())
                self.assertEqual(sessions.lire_sessions(), [])
                self.assertFalse(traystate.build()["remote_active"])
            finally:
                if proc.poll() is None:
                    try:
                        os.killpg(proc.pid, 15)
                    except OSError:
                        pass
                    try:
                        proc.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        proc.wait(timeout=3)


if __name__ == "__main__":
    unittest.main()
