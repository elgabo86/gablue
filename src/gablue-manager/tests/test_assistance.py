"""Tests de la logique du mode assistance à distance (TK-17), sans GUI."""

import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from gablue_manager import assistance, sessions  # noqa: E402


class TextesEtLiensTest(unittest.TestCase):
    def test_modal_acceptation(self):
        title, body = assistance.consent_message("…abcd", "14:32:05", True)
        self.assertEqual(title, "Un utilisateur distant demande à prendre la main")
        for needle in ("14:32:05", "…abcd", "Cloudflare", "pas vérifiée",
                       "Refus par défaut", "45 secondes"):
            self.assertIn(needle, body)
        _, local = assistance.consent_message("…abcd", "", False)
        self.assertIn("réseau local / Tailscale", local)
        self.assertNotIn("Cloudflare", local)

    def test_url_et_parsing_tunnel(self):
        self.assertEqual(
            assistance.link_url("https://abc.trycloudflare.com/", "jeton"),
            "https://abc.trycloudflare.com/?token=jeton",
        )
        self.assertEqual(
            assistance.link_url("https://100.64.0.29:3499", "jeton"),
            "https://100.64.0.29:3499/?token=jeton",
        )
        self.assertEqual(
            assistance.parse_tunnel_url(
                "INF |  https://joli-test-abcd.trycloudflare.com  |"),
            "https://joli-test-abcd.trycloudflare.com",
        )
        self.assertEqual(
            assistance.parse_tunnel_url("x https://a.trycloudflare.com/ y"),
            "https://a.trycloudflare.com",
        )
        self.assertIsNone(assistance.parse_tunnel_url("pas d'url ici"))

    def test_page_web_sans_info_avant_acceptation(self):
        page = (ROOT.parent.parent / "src/gshine/web/assistance.html")
        if not page.is_file():
            self.skipTest("page assistance absente")
        html = page.read_text(encoding="utf-8")
        for needle in (
            "Assistance à distance", "Demande refusée", "Tu contrôles le poste de",
            "VideoDecoder", "EncodedVideoChunk", "new WebSocket", "grant=",
        ):
            self.assertIn(needle, html)
        for absent in (
            "Envoyer des fichiers", "Télécharger…", "/api/files/upload",
            "/api/files/download", "/api/files/clipboard", "X-Gremote-Xfer",
            "dropOverlay", "clipToggle", "Copier ici", "Coller ici",
            "toolbar",
        ):
            self.assertNotIn(absent, html)
        # Aucune information locale (nom d'hôte, utilisateur) figée dans la page.
        self.assertNotIn(os.uname().nodename, html)
        self.assertNotIn(os.environ.get("USER", "@@"), html)

    def test_adresses_de_repli(self):
        self.assertEqual(
            assistance.parse_tailscale_ip("100.64.0.29\n"),
            "100.64.0.29",
        )
        self.assertEqual(assistance.parse_tailscale_ip("8.8.8.8\n"), "")
        self.assertEqual(
            assistance.parse_ip_route_src(
                "1.1.1.1 via 192.168.1.1 dev wlan0 src 192.168.1.50 uid 1000"),
            "192.168.1.50",
        )
        self.assertEqual(assistance.parse_ip_route_src(""), "")
        ts = subprocess.CompletedProcess(["tailscale"], 0, "100.64.0.29\n", "")
        lan = subprocess.CompletedProcess(["ip"], 0, "1.1.1.1 dev wlan0 src 192.168.1.50 uid 1000\n", "")
        self.assertEqual(assistance.tailscale_address(lambda *a, **k: ts), "100.64.0.29")
        self.assertEqual(assistance.lan_address(lambda *a, **k: lan), "192.168.1.50")
        self.assertEqual(assistance.tailscale_address(lambda *a, **k: lan), "")
        self.assertEqual(assistance.lan_address(lambda *a, **k: ts), "")
        # Relais séparés dans la fenêtre (plus de choix combiné).
        self.assertIn("local", assistance.PROVIDERS)
        self.assertIn("tailscale", assistance.PROVIDERS)
        self.assertNotEqual(assistance.provider_label("local"), assistance.provider_label("tailscale"))

    def test_find_cloudflared(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            explicit = home / "mon-cloudflared"
            explicit.write_text("#!/bin/sh\n", encoding="utf-8")
            explicit.chmod(0o755)
            self.assertEqual(
                assistance.find_cloudflared(
                    {"CLOUDFLARED_BIN": str(explicit), "HOME": str(home),
                     "PATH": ""}, home),
                str(explicit),
            )
            self.assertIsNone(assistance.find_cloudflared(
                {"CLOUDFLARED_BIN": str(home / "absent"), "HOME": str(home),
                 "PATH": ""}, home))
            cache = home / ".cache/opencode"
            cache.mkdir(parents=True)
            cached = cache / "cloudflared-linux-amd64"
            cached.write_text("#!/bin/sh\n", encoding="utf-8")
            cached.chmod(0o755)
            self.assertEqual(
                assistance.find_cloudflared(
                    {"HOME": str(home), "PATH": ""}, home),
                str(cached),
            )


class MachineEtatsTest(unittest.TestCase):
    def test_aucune_capture_avant_acceptation(self):
        etat = assistance.AssistanceState(now=1000.0, ttl=2700, consent=45)
        self.assertEqual(etat.phase, "waiting")
        self.assertTrue(etat.link_valid)
        self.assertFalse(etat.capture_allowed)
        self.assertEqual(etat.on_request(1001.0, False), "invalid")
        self.assertTrue(etat.link_dead)

        etat = assistance.AssistanceState(now=1000.0, ttl=2700, consent=45)
        self.assertEqual(etat.on_request(1001.0, True), "pending")
        self.assertEqual(etat.phase, "pending")
        self.assertTrue(etat.link_valid)
        self.assertFalse(etat.capture_allowed)
        # Une seconde demande pendant l'attente ne réarme pas le délai.
        self.assertEqual(etat.on_request(1010.0, True), "pending")
        self.assertEqual(etat.pending_until, 1001.0 + 45)
        # Acceptation : capture autorisée seulement là, jeton consommé/lien mort.
        self.assertEqual(etat.on_decision(1002.0, True), "accepted")
        self.assertTrue(etat.capture_allowed)
        self.assertTrue(etat.token_consumed)
        self.assertFalse(etat.link_valid)
        self.assertIsNotNone(etat.grant)
        # Reconnexion avec le lien consommé : refusée, session intacte.
        self.assertEqual(etat.on_request(1003.0, True), "invalid")
        self.assertEqual(etat.phase, "accepted")
        # Grant à usage unique : mauvais grant ne le consomme pas, bon oui.
        mauvais = "mauvais"
        self.assertFalse(etat.consume_grant(mauvais))
        self.assertTrue(etat.consume_grant(etat.grant or ""))
        self.assertIsNone(etat.grant)
        self.assertEqual(etat.on_stop(), "ended")
        self.assertFalse(etat.capture_allowed)

    def test_refus_expiration_et_invalidation(self):
        etat = assistance.AssistanceState(now=1000.0, ttl=2700, consent=45)
        etat.on_request(1000.0, True)
        self.assertEqual(etat.on_decision(1001.0, False), "refused")
        self.assertFalse(etat.link_valid)
        self.assertFalse(etat.capture_allowed)
        self.assertEqual(etat.on_request(1002.0, True), "invalid")

        etat = assistance.AssistanceState(now=1000.0, ttl=2700, consent=45)
        etat.on_request(1000.0, True)
        self.assertEqual(etat.tick(1045.1), "expired")
        self.assertTrue(etat.link_dead)
        self.assertEqual(etat.on_request(1046.0, True), "invalid")
        self.assertFalse(etat.capture_allowed)

        # Lien jamais ouvert : expire aussi.
        etat = assistance.AssistanceState(now=1000.0, ttl=10, consent=45)
        self.assertEqual(etat.tick(1010.5), "expired")
        self.assertTrue(etat.link_dead)

        # Session acceptée : expiration de la TTL → terminée.
        etat = assistance.AssistanceState(now=1000.0, ttl=100, consent=45)
        etat.on_request(1000.0, True)
        etat.on_decision(1001.0, True)
        self.assertEqual(etat.tick(1100.5), "ended")
        self.assertFalse(etat.capture_allowed)


class FinConnexionTest(unittest.TestCase):
    def test_detection_fermeture_navigateur(self):
        ctl = assistance.AssistanceApp(None)
        self.assertFalse(ctl._remote_closed())
        ctl.server_tail.append("[00:00:01] ASSISTANCE: utilisateur distant déconnecté — fin de session")
        self.assertTrue(ctl._remote_closed())
        ctl.server_tail = ["[00:00:01] WS: client déconnecté"]
        self.assertTrue(ctl._remote_closed())
        ctl.server_tail = ["[00:00:01] CLEANUP: arrêt en cours…"]
        self.assertFalse(ctl._remote_closed())


class ComboTest(unittest.TestCase):
    EV_KEY = 1

    def test_combo_arret_physique(self):
        detecteur = assistance.ComboDetector()
        self.assertFalse(detecteur.feed(self.EV_KEY, assistance.KEY_LEFTCTRL, 1))
        self.assertFalse(detecteur.feed(self.EV_KEY, assistance.KEY_LEFTALT, 1))
        self.assertFalse(detecteur.feed(self.EV_KEY, assistance.KEY_LEFTSHIFT, 1))
        # Code inconnu / relâchement : pas de déclenchement.
        self.assertFalse(detecteur.feed(0, 0, 0))
        self.assertFalse(detecteur.feed(self.EV_KEY, 30, 1))
        self.assertFalse(detecteur.feed(self.EV_KEY, 30, 0))
        # Fin pressée avec les trois modificateurs → déclenche.
        self.assertTrue(detecteur.feed(self.EV_KEY, assistance.KEY_END, 1))
        # Répétition (value=2) ou relâchement ne redéclenche pas.
        self.assertFalse(detecteur.feed(self.EV_KEY, assistance.KEY_END, 2))
        detecteur.feed(self.EV_KEY, assistance.KEY_END, 0)
        self.assertTrue(detecteur.feed(self.EV_KEY, assistance.KEY_END, 1))
        # Modificateurs relâchés : plus de déclenchement.
        for code in (assistance.KEY_LEFTCTRL, assistance.KEY_LEFTALT,
                     assistance.KEY_LEFTSHIFT, assistance.KEY_END):
            detecteur.feed(self.EV_KEY, code, 0)
        self.assertFalse(detecteur.feed(self.EV_KEY, assistance.KEY_END, 1))
        # Modificateurs droits acceptés aussi.
        detecteur = assistance.ComboDetector()
        for code in (assistance.KEY_RIGHTCTRL, assistance.KEY_RIGHTALT,
                     assistance.KEY_RIGHTSHIFT):
            self.assertFalse(detecteur.feed(self.EV_KEY, code, 1))
        self.assertTrue(detecteur.feed(self.EV_KEY, assistance.KEY_END, 1))


class JournalEtEtatTest(unittest.TestCase):
    def test_journal_sans_jeton_et_permissions(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "sous" / "assistance.log"
            assistance.log_event(path, "demande_recue", "snippet …abcd")
            assistance.log_event(path, "acceptee")
            content = path.read_text(encoding="utf-8")
            self.assertIn("demande_recue", content)
            self.assertIn("acceptee", content)
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)

    def test_arret_des_notifications_en_attente(self):
        ctl = assistance.AssistanceApp(None)
        proc = subprocess.Popen(
            ["sleep", "30"], stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        ctl.notify_procs.append(proc)
        ctl._stop_notifications()
        self.assertEqual(proc.wait(timeout=3), -15)
        self.assertEqual(ctl.notify_procs, [])

    def test_fichier_etat_partage_avec_le_tray(self):
        proc = subprocess.Popen(
            ["sleep", "30"], stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            start_new_session=True,
        )
        ancien = os.environ.get("GREMOTE_STATE_DIR")
        try:
            with tempfile.TemporaryDirectory() as tmp:
                os.environ["GREMOTE_STATE_DIR"] = tmp
                info = sessions._proc_stat(proc.pid)
                self.assertIsNotNone(info)
                self.assertEqual(info[2], proc.pid)
                path = Path(tmp) / f"assistance-{proc.pid}.json"
                self.assertTrue(assistance.write_state_file(
                    path, proc.pid, info[3], time.time() - 3))
                vivantes = sessions.lire_sessions()
                self.assertEqual(len(vivantes), 1)
                self.assertEqual(vivantes[0]["kind"], "assistance")
                self.assertEqual(vivantes[0]["role"], "entrant")
                resume = sessions.resume(vivantes)
                self.assertEqual(resume["menu"], ["Arrêter la session distante"])
                self.assertIn("Assistance", resume["lines"][0])
                self.assertEqual(resume["icon"], "gablue-remote")
        finally:
            if ancien is None:
                os.environ.pop("GREMOTE_STATE_DIR", None)
            else:
                os.environ["GREMOTE_STATE_DIR"] = ancien
            proc.terminate()
            proc.wait(timeout=5)


def _streamd_binary() -> str | None:
    candidats = [
        os.environ.get("GREMOTE_STREAMD_BIN") or "",
        "/usr/bin/gremote-streamd",
        str(Path.home() / ".cache/opencode/cargo-target/release/gremote-streamd"),
    ]
    for candidat in candidats:
        if candidat and os.path.isfile(candidat) and os.access(candidat, os.X_OK):
            return candidat
    return None


@unittest.skipUnless(_streamd_binary(), "gremote-streamd non construit")
class ServeurConsentementTest(unittest.TestCase):
    """Consentement réel de `gremote-streamd --assistance` (sans capture)."""

    TOKEN = "jeton-lien-0123456789abcdef"
    ADMIN = "admin-secret-0123456789abcdef"

    def _demarrer(self, extra=None):
        import urllib.request
        env = dict(os.environ)
        env.update({
            "GREMOTE_ASSISTANCE_ADMIN": self.ADMIN,
            "GREMOTE_ASSISTANCE_CONSENT_SECS": "1.0",
        })
        if extra:
            env.update(extra)
        proc = subprocess.Popen(
            [_streamd_binary(), "--assistance", "--port", "0",
             "--token-stdin", "--kind", "physical", "--no-audio",
             "--no-clipboard"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, text=True, env=env,
        )
        proc.stdin.write(self.TOKEN + "\n")
        proc.stdin.flush()
        for _ in range(100):
            line = proc.stdout.readline()
            if line.startswith("GREMOTE-STREAM-READY"):
                return proc, int(line.split()[1])
        proc.kill()
        self.fail("serveur d'assistance muet")

    def _req(self, url, method="GET", headers=None):
        import urllib.error
        import urllib.request
        request = urllib.request.Request(url, method=method, headers=headers or {})
        try:
            with urllib.request.urlopen(request, timeout=3) as resp:
                return resp.status, resp.read().decode()
        except urllib.error.HTTPError as exc:
            return exc.code, exc.read().decode()

    def test_page_refus_et_jeton_non_rejouable(self):
        proc, port = self._demarrer()
        try:
            base = f"http://127.0.0.1:{port}"
            status, page = self._req(base + "/")
            self.assertEqual(status, 200)
            self.assertIn("Assistance à distance", page)
            # Aucune info sensible avant acceptation.
            self.assertNotIn(os.uname().nodename, page)
            status, body = self._req(base + "/api/assistance/request?token=mauvais", "POST")
            self.assertEqual(status, 401)
            status, body = self._req(base + "/api/assistance/request?token=" + self.TOKEN, "POST")
            self.assertEqual(status, 200)
            self.assertEqual(json.loads(body)["state"], "pending")
            status, _ = self._req(base + "/api/assistance/local-status")
            self.assertEqual(status, 401)
            status, body = self._req(
                base + "/api/assistance/local-status",
                headers={"X-Assist-Admin": self.ADMIN})
            self.assertEqual(status, 200)
            self.assertEqual(json.loads(body)["state"], "pending")
            status, body = self._req(
                base + "/api/assistance/decision?action=refuse", "POST",
                {"X-Assist-Admin": self.ADMIN})
            self.assertEqual(status, 200)
            self.assertEqual(json.loads(body)["state"], "refused")
            status, body = self._req(base + "/api/assistance/status?token=" + self.TOKEN)
            self.assertEqual(status, 410)
            self.assertEqual(json.loads(body)["state"], "refused")
            # Un lien refusé n'est jamais rejoué.
            status, _ = self._req(base + "/api/assistance/request?token=" + self.TOKEN, "POST")
            self.assertEqual(status, 410)
        finally:
            proc.terminate()
            proc.wait(timeout=3)

    def test_expiration_demande(self):
        proc, port = self._demarrer()
        try:
            base = f"http://127.0.0.1:{port}"
            self._req(base + "/api/assistance/request?token=" + self.TOKEN, "POST")
            time.sleep(1.3)
            status, body = self._req(base + "/api/assistance/status?token=" + self.TOKEN)
            self.assertEqual(status, 410)
            self.assertEqual(json.loads(body)["state"], "expired")
            status, _ = self._req(base + "/api/assistance/request?token=" + self.TOKEN, "POST")
            self.assertEqual(status, 410)
        finally:
            proc.terminate()
            proc.wait(timeout=3)

    def test_liens_directs_https_auto_signe(self):
        """LAN/Tailscale : TLS auto-signé pour que WebCodecs existe (contexte sûr)."""
        aide = subprocess.run([_streamd_binary(), "--help"],
                              capture_output=True, text=True)
        if "--tls" not in (aide.stdout or ""):
            self.skipTest("gremote-streamd sans --tls (binaire image antérieur)")
        import ssl
        import urllib.request
        with tempfile.TemporaryDirectory() as tmp:
            proc, port = self._demarrer({
                "GREMOTE_ASSISTANCE_TLS": "1",
                "XDG_CACHE_HOME": tmp,
            })
            try:
                ctx = ssl.create_default_context()
                ctx.check_hostname = False
                ctx.verify_mode = ssl.CERT_NONE
                with urllib.request.urlopen(
                        f"https://127.0.0.1:{port}/", context=ctx, timeout=3) as resp:
                    page = resp.read().decode()
                self.assertEqual(resp.status, 200)
                self.assertIn("Assistance à distance", page)
                self.assertIn("Lien non sécurisé", page)
            finally:
                proc.terminate()
                proc.wait(timeout=3)


class RelaisAlternatifsTest(unittest.TestCase):
    def test_parse_urls_relais(self):
        self.assertEqual(
            assistance.parse_provider_url(
                "pinggy", "connect to https://abc.free.pinggy.link/ ready"),
            "https://abc.free.pinggy.link",
        )
        self.assertEqual(
            assistance.parse_provider_url(
                "tunnl", '{"event":"tunnel","url":"https://xyz.tunnl.gg"}'),
            "https://xyz.tunnl.gg",
        )
        self.assertEqual(
            assistance.parse_provider_url("tunnl", "https://b.tunnl.gg ok"),
            "https://b.tunnl.gg",
        )
        self.assertIsNone(assistance.parse_provider_url("pinggy", "pas de lien"))

    def test_commandes_relais(self):
        avec_cf = assistance.tunnel_command("cloudflare", 4321, "/bin/cf")
        self.assertEqual(avec_cf[:2], ["/bin/cf", "tunnel"])
        self.assertIn("--protocol", avec_cf)
        self.assertIn("http2", avec_cf)
        self.assertIn("--metrics", avec_cf)
        self.assertIn("http://127.0.0.1:4321", avec_cf)
        pinggy = assistance.tunnel_command(
            "pinggy", 4321, ssh="/usr/bin/ssh", known_hosts=Path("/tmp/kh"))
        self.assertIn("-p", pinggy)
        self.assertIn("-R0:localhost:4321", pinggy)
        self.assertIn("UserKnownHostsFile=/tmp/kh", pinggy)
        self.assertEqual(pinggy[-1], "free.pinggy.io")
        tunnl = assistance.tunnel_command(
            "tunnl", 4321, ssh="/usr/bin/ssh", known_hosts=Path("/tmp/kh"))
        self.assertIn("80:localhost:4321", tunnl)
        self.assertEqual(tunnl[-2:], ["proxy.tunnl.gg", "output=json"])

    def test_dns_json_et_attente_publiee(self):
        self.assertTrue(assistance.dns_json_has_a(
            '{"Status":0,"Answer":[{"type":1,"data":"1.2.3.4"}]}'))
        self.assertFalse(assistance.dns_json_has_a('{"Status":3}'))

        class FauxRun:
            def __init__(self):
                self.calls = 0

            def __call__(self, argv, **kwargs):
                self.calls += 1
                if argv[0] == "curl" and "/api/assistance/status" in argv[-1]:
                    return subprocess.CompletedProcess(argv, 0, '{"state":"waiting"}\n200', "")
                if argv[0] == "curl":
                    return subprocess.CompletedProcess(argv, 0, "", "")
                return subprocess.CompletedProcess(argv, 1, "", "")

        self.assertTrue(assistance.probe_tunnel_ready(
            "https://abc.trycloudflare.com", "jeton", run=FauxRun()))
        mauvais = subprocess.CompletedProcess(["curl"], 0, '{"state":"invalid"}\n401', "")
        self.assertFalse(assistance.probe_tunnel_ready(
            "https://abc.trycloudflare.com", "jeton", run=lambda *a, **k: mauvais))

        vus = []

        def espion(argv, **kwargs):
            vus.append(argv)
            if "/api/assistance/status" in argv[-1]:
                return subprocess.CompletedProcess(argv, 0, '{"state":"waiting"}\n200', "")
            return subprocess.CompletedProcess(argv, 0, "", "")

        self.assertTrue(assistance.probe_tunnel_ready(
            "https://192.168.1.50:3499", "jeton", run=espion, insecure=True))
        self.assertTrue(all("-k" in argv for argv in vus))
        vus.clear()
        self.assertTrue(assistance.probe_tunnel_ready(
            "https://abc.trycloudflare.com", "jeton", run=espion))
        self.assertTrue(all("-k" not in argv for argv in vus))

        clock = [0.0]

        def faux_sleep(sec):
            clock[0] += sec

        dns_calls = [0]

        def faux_dns(host):
            dns_calls[0] += 1
            return dns_calls[0] > 1

        messages = []
        ok = assistance.wait_tunnel_ready(
            "https://abc.trycloudflare.com", "jeton", threading.Event(),
            progress=messages.append, timeout=10, dns=faux_dns,
            probe=lambda base, tok: dns_calls[0] > 1,
            clock=lambda: clock[0], sleep=faux_sleep,
        )
        self.assertTrue(ok)
        self.assertTrue(any("publication DNS" in m for m in messages))
        self.assertEqual(dns_calls[0], 2)

        # Arrêt ou délai : False sans boucle infinie.
        t = [0.0]
        self.assertFalse(assistance.wait_tunnel_ready(
            "https://abc.trycloudflare.com", "jeton", threading.Event(),
            timeout=1, dns=lambda h: False, probe=lambda b, t: False,
            clock=lambda: t[0], sleep=lambda s: t.__setitem__(0, t[0] + s),
        ))
        stop = threading.Event()
        stop.set()
        self.assertFalse(assistance.wait_tunnel_ready(
            "https://abc.trycloudflare.com", "jeton", stop, timeout=10,
            dns=lambda h: True, probe=lambda b, t: True,
            clock=lambda: 0.0, sleep=lambda s: s,
        ))


class ChoixRelaisInitialTest(unittest.TestCase):
    def test_aucun_relais_par_defaut(self):
        from PySide6.QtWidgets import QApplication

        env = {"QT_QPA_PLATFORM": "offscreen",
               "WAYLAND_DISPLAY": "wayland-test",
               "XDG_RUNTIME_DIR": tempfile.mkdtemp(prefix="assist-choice-")}
        with mock.patch.dict(os.environ, env):
            app = QApplication.instance() or QApplication([])
            ctl = assistance.AssistanceApp(app)
            ctl.log_path = "/tmp/opencode/assist-choice-test.log"
            ctl._start_evdev = lambda: None
            with mock.patch.object(ctl, "_begin_provider",
                                   side_effect=AssertionError("relais lancé")), \
                    mock.patch.object(assistance, "find_cloudflared",
                                      side_effect=AssertionError("cloudflare consulté")):
                self.assertTrue(ctl.start())
            self.assertEqual(ctl.phase, "choice")
            self.assertEqual(ctl.provider, "")
            self.assertTrue(ctl.panel_provider_buttons["pinggy"].isEnabled())
            self.assertTrue(ctl.panel_provider_buttons["tunnl"].isEnabled())
            ctl._finish("test")


class OuvertureDirecteTest(unittest.TestCase):
    def test_run_assistance_sans_popup(self):
        from PySide6.QtWidgets import QMessageBox

        env = {
            "QT_QPA_PLATFORM": "offscreen",
            "WAYLAND_DISPLAY": "wayland-test",
            "XDG_RUNTIME_DIR": tempfile.mkdtemp(prefix="assist-run-"),
        }

        class FauxControleur:
            def __init__(self, _app):
                pass

            def start(self):
                return False

            def request_signal_stop(self, *_args):
                pass

        with mock.patch.dict(os.environ, env), \
                mock.patch.object(QMessageBox, "exec",
                                  side_effect=AssertionError("popup affiché")), \
                mock.patch.object(assistance, "AssistanceApp", FauxControleur):
            rc = assistance.run_assistance()
        self.assertEqual(rc, 1)


if __name__ == "__main__":
    unittest.main()
