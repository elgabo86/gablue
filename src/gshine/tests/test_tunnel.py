#!/usr/bin/python3
"""Tests statiques/outillage du tunnel HTTPS/WSS (TK-27) et AutoTunnel Rust."""

from __future__ import annotations

import json
import os
import re
import signal
import stat
import subprocess
import sys
import tempfile
import time
import unittest
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = Path(__file__).resolve().parent
for _p in (ROOT, TESTS):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

from rust_common import GshineServer

SCRIPT = ROOT / "tunnel.sh"
TUNNEL_RS = (ROOT / "src" / "tunnel.rs").read_text(encoding="utf-8")
UTIL_RS = (ROOT / "src" / "util.rs").read_text(encoding="utf-8")
MAIN_RS = (ROOT / "src" / "main.rs").read_text(encoding="utf-8")


def wait_log(srv: GshineServer, needle: str, timeout: float = 8.0) -> str:
    end = time.time() + timeout
    while time.time() < end:
        text = srv.log_text()
        if needle in text:
            return text
        time.sleep(0.05)
    return srv.log_text()


def wait_log_count(srv: GshineServer, needle: str, count: int, timeout: float = 8.0) -> str:
    end = time.time() + timeout
    while time.time() < end:
        text = srv.log_text()
        if text.count(needle) >= count:
            return text
        time.sleep(0.05)
    return srv.log_text()


def wait_pid_dead(pid: int, timeout: float = 4.0) -> bool:
    end = time.time() + timeout
    while time.time() < end:
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return True
        time.sleep(0.05)
    return False


def http_json(url: str, method: str = "GET"):
    req = urllib.request.Request(url, method=method)
    try:
        with urllib.request.urlopen(req, timeout=5) as r:
            return r.status, json.loads(r.read().decode())
    except urllib.error.HTTPError as e:
        try:
            data = json.loads(e.read().decode())
        except Exception:
            data = {}
        finally:
            e.close()
        return e.code, data


class TestTunnel(unittest.TestCase):
    def test_script_executable_et_syntaxe(self) -> None:
        self.assertTrue(SCRIPT.is_file())
        mode = SCRIPT.stat().st_mode
        self.assertTrue(mode & stat.S_IXUSR, "tunnel.sh doit être exécutable")
        r = subprocess.run(["bash", "-n", str(SCRIPT)], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_help_documente_https_ws(self) -> None:
        r = subprocess.run([str(SCRIPT), "--help"], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        for needle in ("--port", "--named", "--bin", "--transport ws", "TURN", "CLOUDFLARE_TUNNEL_TOKEN"):
            self.assertIn(needle, r.stdout)

    def test_option_inconnue_et_port_invalide(self) -> None:
        r = subprocess.run([str(SCRIPT), "--nimporte"], capture_output=True, text=True)
        self.assertEqual(r.returncode, 2)
        r = subprocess.run([str(SCRIPT), "--port", "abc"], capture_output=True, text=True)
        self.assertEqual(r.returncode, 2)

    def test_quick_tunnel_arguments(self) -> None:
        with tempfile.TemporaryDirectory(dir=str(Path.home() / ".cache/opencode")) as tmp:
            fake = Path(tmp) / "cloudflared"
            log = Path(tmp) / "args.txt"
            fake.write_text(
                "#!/usr/bin/bash\nprintf '%s\\n' \"$@\" > \"$FAKE_LOG\"\n",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            env = dict(os.environ)
            env["FAKE_LOG"] = str(log)
            r = subprocess.run(
                [str(SCRIPT), "--port", "8123", "--bin", str(fake)],
                capture_output=True,
                text=True,
                env=env,
            )
            self.assertEqual(r.returncode, 0, r.stderr)
            args = log.read_text(encoding="utf-8").splitlines()
            self.assertIn("tunnel", args)
            self.assertIn("--url", args)
            self.assertIn("http://127.0.0.1:8123", args)
            self.assertIn("--protocol", args)
            self.assertIn("http2", args)

    def test_named_tunnel_sans_jeton_dans_argv(self) -> None:
        with tempfile.TemporaryDirectory(dir=str(Path.home() / ".cache/opencode")) as tmp:
            fake = Path(tmp) / "cloudflared"
            log = Path(tmp) / "args.txt"
            fake.write_text(
                "#!/usr/bin/bash\nprintf 'TOKEN=%s\\n' \"${TUNNEL_TOKEN:-}\" > \"$FAKE_LOG\"\n"
                "printf 'ARG=%s\\n' \"$@\" >> \"$FAKE_LOG\"\n",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            env = dict(os.environ)
            env["FAKE_LOG"] = str(log)
            env["CLOUDFLARE_TUNNEL_TOKEN"] = "secret-test-token"
            r = subprocess.run(
                [str(SCRIPT), "--named", "gshine", "--bin", str(fake)],
                capture_output=True,
                text=True,
                env=env,
            )
            self.assertEqual(r.returncode, 0, r.stderr)
            out = log.read_text(encoding="utf-8")
            self.assertIn("TOKEN=secret-test-token", out)
            self.assertNotIn(
                "secret-test-token",
                " ".join(line for line in out.splitlines() if line.startswith("ARG=")),
            )
            self.assertIn("run", out)

    def test_https_origine_locale(self) -> None:
        with tempfile.TemporaryDirectory(dir=str(Path.home() / ".cache/opencode")) as tmp:
            fake = Path(tmp) / "cloudflared"
            log = Path(tmp) / "args.txt"
            fake.write_text(
                "#!/usr/bin/bash\nprintf '%s\\n' \"$@\" > \"$FAKE_LOG\"\n",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            env = dict(os.environ)
            env["FAKE_LOG"] = str(log)
            r = subprocess.run(
                [str(SCRIPT), "--port", "8123", "--bin", str(fake), "--https"],
                capture_output=True,
                text=True,
                env=env,
            )
            self.assertEqual(r.returncode, 0, r.stderr)
            args = log.read_text(encoding="utf-8").splitlines()
            self.assertIn("https://127.0.0.1:8123", args)
            self.assertIn("--no-tls-verify", args)

    def test_helpers_et_cli_rust(self) -> None:
        for needle in (
            "pub fn auto_tunnel_disabled",
            "pub fn public_tunnel_url",
            "GSHINE_NO_TUNNEL",
            "LGPWEB_NO_TUNNEL",
            "GSHINE_TUNNEL",
            "#token=",
            "url_encode_component",
            "trycloudflare.com",
            "fn test_parse_tunnel_url",
            "fn auto_tunnel_desactivation_env",
            "fn cycle_de_vie_binaire_simule",
        ):
            self.assertTrue(needle in TUNNEL_RS or needle in UTIL_RS, needle)
        for needle in (
            '"--no-tunnel"',
            '"--tunnel-bin"',
            "CLOUDFLARED_BIN",
            "GSHINE_CLOUDFLARED_BIN",
        ):
            self.assertTrue(needle in MAIN_RS or needle in UTIL_RS, needle)
        self.assertIn("tunnel.init()", MAIN_RS)
        self.assertNotIn("tunnel.start()", MAIN_RS, "aucune demande automatique au démarrage")
        self.assertIn("into_make_service_with_connect_info", MAIN_RS)
        # --no-tunnel via binaire : pas de lien Cloudflare même avec binaire factice
        with tempfile.TemporaryDirectory(dir=str(Path.home() / ".cache/opencode")) as tmp:
            fake = Path(tmp) / "cloudflared"
            fake.write_text("#!/usr/bin/bash\necho 'https://x.trycloudflare.com'\nsleep 30\n", encoding="utf-8")
            fake.chmod(0o755)
            with GshineServer(
                args=["--no-tunnel", "--tunnel-bin", str(fake)],
                extra_env={"GSHINE_NO_TUNNEL": "", "GSHINE_NO_CLIPBOARD": "1"},
            ) as srv:
                time.sleep(0.3)
                self.assertNotIn("lien Cloudflare", srv.log_text())
                code, data = http_json(
                    srv.base + "/api/tunnel/provider?provider=cloudflare&confirm=1",
                    method="POST",
                )
                self.assertEqual(code, 400)
                self.assertIn("--no-tunnel", data.get("error", ""))
                self.assertNotIn("lien Cloudflare", srv.log_text())

    def test_copie_presse_papiers_wl_copy_simule(self) -> None:
        with tempfile.TemporaryDirectory(dir=str(Path.home() / ".cache/opencode")) as tmp:
            root = Path(tmp)
            bin_dir = root / "bin"
            bin_dir.mkdir()
            clip = root / "clipboard.txt"
            wl = bin_dir / "wl-copy"
            wl.write_text("#!/usr/bin/bash\ncat > \"$FAKE_CLIP_FILE\"\n", encoding="utf-8")
            wl.chmod(0o755)
            fake = root / "cloudflared"
            fake.write_text(
                "#!/usr/bin/bash\nprintf 'INF |  https://fake-clip-test.trycloudflare.com  |\\n'\nexec sleep 30\n",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            env = {
                "PATH": str(bin_dir) + os.pathsep + os.environ.get("PATH", ""),
                "WAYLAND_DISPLAY": "wayland-test",
                "FAKE_CLIP_FILE": str(clip),
                "GSHINE_NO_CLIPBOARD": "",
                "GSHINE_NO_TUNNEL": "",
                "GSHINE_TUNNEL": "1",
            }
            with GshineServer(args=["--tunnel-bin", str(fake)], extra_env=env) as srv:
                time.sleep(0.3)
                self.assertNotIn("lien Cloudflare", srv.log_text(), "aucune demande au démarrage")
                code, data = http_json(
                    srv.base + "/api/tunnel/provider?provider=cloudflare&confirm=1",
                    method="POST",
                )
                self.assertEqual(code, 200, data)
                text = wait_log(srv, "presse-papiers (wl-copy)")
                self.assertIn("lien Cloudflare : https://fake-clip-test.trycloudflare.com/", text)
                end = time.time() + 2
                while time.time() < end and not clip.exists():
                    time.sleep(0.05)
                self.assertEqual(clip.read_text(encoding="utf-8"), "https://fake-clip-test.trycloudflare.com/")

    def test_auto_tunnel_cycle_de_vie_binaire_simule(self) -> None:
        with tempfile.TemporaryDirectory(dir=str(Path.home() / ".cache/opencode")) as tmp:
            root = Path(tmp)
            fake = root / "cloudflared"
            pidfile = root / "pid.txt"
            fake.write_text(
                "#!/usr/bin/bash\n"
                f"echo $$ > \"{pidfile}\"\n"
                "printf 'INF |  https://fake-tunnel-tk38.trycloudflare.com  |\\n'\n"
                "exec sleep 300\n",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            env = {
                "GSHINE_NO_CLIPBOARD": "1",
                "GSHINE_NO_TUNNEL": "",
                "GSHINE_TUNNEL": "1",
            }
            srv = GshineServer(args=["--password", "secret", "--tunnel-bin", str(fake)], extra_env=env)
            try:
                srv.start()
                time.sleep(0.3)
                self.assertFalse(pidfile.exists(), "aucune demande automatique au démarrage")
                self.assertNotIn("lien Cloudflare :", srv.log_text())
                st, hdrs, _body = srv.request(
                    "/auth", method="POST", headers={"X-Password": "secret"}
                )
                self.assertEqual(st, 200)
                cookie = (hdrs.get("Set-Cookie") or hdrs.get("set-cookie") or "").split(";", 1)[0]
                st, _hdrs, body = srv.request(
                    "/api/tunnel/provider?provider=cloudflare&confirm=1",
                    method="POST",
                    headers={"Cookie": cookie},
                )
                self.assertEqual(st, 200, body)
                text = wait_log(srv, "lien Cloudflare :")
                token_file = srv.tmp / "cache" / "opencode" / "gshine" / "auth-link-token"
                token = token_file.read_text(encoding="utf-8").strip()
                self.assertIn(
                    f"lien Cloudflare : https://fake-tunnel-tk38.trycloudflare.com/#token={token}",
                    text,
                )
                self.assertTrue(pidfile.exists())
                pid = int(pidfile.read_text().strip())
                os.kill(pid, 0)
                srv.stop()
                end = time.time() + 3
                while time.time() < end:
                    try:
                        os.kill(pid, 0)
                    except ProcessLookupError:
                        break
                    time.sleep(0.05)
                with self.assertRaises(ProcessLookupError):
                    os.kill(pid, 0)
            finally:
                srv.cleanup()

    def test_auto_tunnel_verifie_lien_et_recree(self) -> None:
        with tempfile.TemporaryDirectory(dir=str(Path.home() / ".cache/opencode")) as tmp:
            root = Path(tmp)
            bin_dir = root / "bin"
            bin_dir.mkdir()
            starts = root / "starts.txt"
            fake_curl = bin_dir / "curl"
            fake_curl.write_text("#!/usr/bin/bash\nexit 1\n", encoding="utf-8")
            fake_curl.chmod(0o755)
            fake = root / "cloudflared"
            fake.write_text(
                "#!/usr/bin/bash\n"
                f"echo start >> \"{starts}\"\n"
                "printf 'INF |  https://fake-health-test.trycloudflare.com  |\\n'\n"
                "exec sleep 30\n",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            env = {
                "PATH": str(bin_dir) + os.pathsep + os.environ.get("PATH", ""),
                "GSHINE_NO_CLIPBOARD": "1",
                "GSHINE_NO_TUNNEL": "",
                "GSHINE_TUNNEL": "1",
                "GSHINE_TUNNEL_CHECK_SECS": "1",
            }
            with GshineServer(args=["--tunnel-bin", str(fake)], extra_env=env) as srv:
                time.sleep(0.3)
                self.assertFalse(starts.exists(), "aucune demande automatique au démarrage")
                code, data = http_json(
                    srv.base + "/api/tunnel/provider?provider=cloudflare&confirm=1",
                    method="POST",
                )
                self.assertEqual(code, 200, data)
                text = wait_log(srv, "recréation automatique du tunnel", timeout=12.0)
                self.assertIn("lien Cloudflare injoignable (1/2)", text)
                self.assertIn("lien Cloudflare invalide — recréation automatique du tunnel", text)
                end = time.time() + 8
                while time.time() < end:
                    lines = starts.read_text(encoding="utf-8").splitlines() if starts.exists() else []
                    if len(lines) >= 2:
                        break
                    time.sleep(0.1)
                self.assertGreaterEqual(
                    len(starts.read_text(encoding="utf-8").splitlines()), 2,
                    "le tunnel doit être recréé après deux liens injoignables",
                )
                text = wait_log(srv, "lien Cloudflare :", timeout=6.0)
                self.assertGreaterEqual(text.count("lien Cloudflare : https://fake-health-test.trycloudflare.com/"), 2)

    def test_auto_tunnel_429_pas_de_relance_auto(self) -> None:
        with tempfile.TemporaryDirectory(dir=str(Path.home() / ".cache/opencode")) as tmp:
            root = Path(tmp)
            starts = root / "starts.txt"
            fake = root / "cloudflared"
            fake.write_text(
                "#!/usr/bin/bash\n"
                f"echo start >> \"{starts}\"\n"
                "echo 'quick tunnel provisioning failed with status 429' >&2\n"
                "exit 1\n",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            env = {
                "GSHINE_NO_CLIPBOARD": "1",
                "GSHINE_NO_TUNNEL": "",
                "GSHINE_TUNNEL": "1",
            }
            with GshineServer(args=["--tunnel-bin", str(fake)], extra_env=env) as srv:
                time.sleep(0.3)
                self.assertFalse(starts.exists(), "aucune demande automatique au démarrage")
                code, data = http_json(
                    srv.base + "/api/tunnel/provider?provider=cloudflare&confirm=1",
                    method="POST",
                )
                self.assertEqual(code, 200, data)
                text = wait_log(srv, "limite de création Cloudflare (429/1015)", timeout=8.0)
                self.assertIn("pas de relance automatique", text)
                count1 = len(starts.read_text(encoding="utf-8").splitlines())
                time.sleep(2.0)
                count2 = len(starts.read_text(encoding="utf-8").splitlines())
                self.assertEqual(count1, count2, "aucune nouvelle requête Cloudflare sans demande")
                code, status = http_json(srv.base + "/api/status")
                self.assertEqual(status["tunnel"]["state"], "rate_limited")
                # Relance manuelle uniquement.
                code, data = http_json(
                    srv.base + "/api/tunnel/provider?provider=cloudflare&confirm=1",
                    method="POST",
                )
                self.assertEqual(code, 200, data)
                end = time.time() + 5
                while time.time() < end:
                    if len(starts.read_text(encoding="utf-8").splitlines()) >= 2:
                        break
                    time.sleep(0.1)
                self.assertGreaterEqual(
                    len(starts.read_text(encoding="utf-8").splitlines()), 2,
                    "une demande manuelle doit relancer cloudflared",
                )

    def test_tray_actions_et_sante_tunnel_rust(self) -> None:
        tray = (ROOT / "src" / "tray.rs").read_text(encoding="utf-8")
        util = (ROOT / "src" / "util.rs").read_text(encoding="utf-8")
        for needle in (
            "fn activate",
            "open_in_browser",
            "Quitter Gshine",
            "shutdown.notify_one",
            "navigateur ouvert",
            "Copier le lien Cloudflare (indisponible)",
            "enabled: cf_available",
            "Basculer vers Pinggy",
            "Basculer vers tunnl.gg",
            "Demander un tunnel Pinggy",
            "Demander un tunnel tunnl.gg",
            "Revenir à Cloudflare",
            "Demander un tunnel Cloudflare",
            "Redemander un tunnel Cloudflare",
            "Relancer la demande Cloudflare",
            "request_provider(provider, true)",
            "request_provider(\"cloudflare\", true)",
            "Relancer un nouveau tunnel",
            "restart_current(true)",
        ):
            self.assertIn(needle, tray)
        self.assertNotIn("(confirmer)", tray)
        for needle in ("pub fn open_in_browser", "xdg-open", "gio"):
            self.assertIn(needle, util)
        for needle in (
            "pub fn tunnel_check_secs",
            "GSHINE_TUNNEL_CHECK_SECS",
            "probe_tunnel_url",
            "recréation automatique du tunnel",
            "limite de création Cloudflare (429/1015)",
            "pas de relance automatique",
            "pub fn parse_provider_url",
            "pub fn request_provider",
            "confirmation explicite requise",
            "free.pinggy.io",
            "proxy.tunnl.gg",
            "output=json",
            "GSHINE_SSH_BIN",
            "x:localServerTls",
        ):
            self.assertIn(needle, TUNNEL_RS)

    def test_ui_tunnel_options_et_api_locale_tailscale(self) -> None:
        html = (ROOT / "web" / "index.html").read_text(encoding="utf-8")
        app = (ROOT / "web" / "app.js").read_text(encoding="utf-8")
        server = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))
        for needle in (
            'id="tunnelOptions"',
            'id="tunnelAutostart"',
            'id="tunnelStatus"',
            'id="tunnelRestartBtn"',
            'id="tunnelUrlLink"',
            "Tunnel Cloudflare au démarrage",
            "Créer un tunnel",
        ):
            self.assertIn(needle, html, "options tunnel absentes de la page")
        self.assertLess(
            html.index('id="tunnelOptions"'),
            html.index('id="padsPanel"'),
            "le bloc tunnel doit être dans la section Options des réglages",
        )
        for needle in (
            "/api/tunnel/restart",
            "/api/tunnel/autostart",
            "tunnelAutostart",
            "updateTunnelUi",
            "control_allowed",
            "tunnelRestartBtn",
            "Créer un tunnel",
            "Recréer le tunnel",
            "__gshineTunnelState",
        ):
            self.assertIn(needle, app)
        for needle in (
            "/api/tunnel/provider",
            "/api/tunnel/restart",
            "/api/tunnel/autostart",
            "confirmation explicite requise",
            "request_provider",
            "restart_current",
            "set_autostart",
            "requires_confirmation",
            'status.insert("tunnel"',
            "control_allowed",
            "tunnel_control_allowed",
            "is_local_or_tailscale_ip",
            "host_is_public_tunnel",
            "StatusCode::FORBIDDEN",
        ):
            self.assertIn(needle, server)

    def test_restart_depuis_page_et_refus_relais_public(self) -> None:
        with tempfile.TemporaryDirectory(dir=str(Path.home() / ".cache/opencode")) as tmp:
            root = Path(tmp)
            starts = root / "starts.txt"
            pids = root / "pids.txt"
            fake = root / "cloudflared"
            fake.write_text(
                "#!/usr/bin/bash\n"
                f"echo $$ >> \"{pids}\"\n"
                f"echo start >> \"{starts}\"\n"
                "printf 'INF |  https://fake-page-tunnel.trycloudflare.com  |\\n'\n"
                "exec sleep 60\n",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            env = {
                "GSHINE_NO_CLIPBOARD": "1",
                "GSHINE_NO_TUNNEL": "",
                "GSHINE_TUNNEL": "1",
                "GSHINE_TUNNEL_CHECK_SECS": "3600",
            }
            with GshineServer(args=["--tunnel-bin", str(fake)], extra_env=env) as srv:
                time.sleep(0.3)
                # Accès loopback direct : la page peut piloter le tunnel.
                code, status = http_json(srv.base + "/api/status")
                self.assertEqual(code, 200)
                self.assertTrue(status["tunnel"]["control_allowed"])
                self.assertEqual(status["tunnel"]["state"], "idle")
                # Requête relayée par le tunnel public (en-têtes Cloudflare) :
                # lecture seule, jamais de contrôle.
                code, status = srv.json(
                    "/api/status",
                    headers={"Cf-Connecting-Ip": "203.0.113.9"},
                )
                self.assertEqual(code, 200)
                self.assertFalse(status["tunnel"]["control_allowed"])
                code, _hdrs, _body = srv.request(
                    "/api/tunnel/restart?confirm=1",
                    method="POST",
                    headers={"Cf-Connecting-Ip": "203.0.113.9"},
                )
                self.assertEqual(code, 403)
                self.assertFalse(starts.exists())
                # Sans confirmation explicite : refus.
                code, data = http_json(
                    srv.base + "/api/tunnel/restart", method="POST"
                )
                self.assertEqual(code, 400)
                self.assertIn("confirmation explicite", data.get("error", ""))
                # Création depuis la page locale.
                code, data = http_json(
                    srv.base + "/api/tunnel/restart?confirm=1", method="POST"
                )
                self.assertEqual(code, 200, data)
                text = wait_log(srv, "lien Cloudflare : https://fake-page-tunnel.trycloudflare.com/")
                self.assertIn("lien Cloudflare : https://fake-page-tunnel.trycloudflare.com/", text)
                first_pid = int(pids.read_text(encoding="utf-8").splitlines()[0])
                code, status = http_json(srv.base + "/api/status")
                self.assertEqual(status["tunnel"]["state"], "active")
                self.assertEqual(status["tunnel"]["url"], "https://fake-page-tunnel.trycloudflare.com/")
                # Recréation : nouvel URL/processus, ancien tué.
                code, data = http_json(
                    srv.base + "/api/tunnel/restart?confirm=1", method="POST"
                )
                self.assertEqual(code, 200, data)
                end = time.time() + 5
                while time.time() < end:
                    lines = pids.read_text(encoding="utf-8").splitlines() if pids.exists() else []
                    if len(lines) >= 2:
                        break
                    time.sleep(0.05)
                lines = pids.read_text(encoding="utf-8").splitlines()
                self.assertGreaterEqual(len(lines), 2, "un nouveau cloudflared est lancé")
                self.assertNotEqual(first_pid, int(lines[-1]))
                self.assertTrue(wait_pid_dead(first_pid), "ancien tunnel arrêté à la recréation")
                end = time.time() + 4
                state = ""
                while time.time() < end:
                    code, status = http_json(srv.base + "/api/status")
                    state = status["tunnel"]["state"]
                    if state == "active":
                        break
                    time.sleep(0.05)
                self.assertEqual(state, "active")

    def test_autostart_demarrage_persistant_et_arret(self) -> None:
        with tempfile.TemporaryDirectory(dir=str(Path.home() / ".cache/opencode")) as tmp:
            root = Path(tmp)
            starts = root / "starts.txt"
            pids = root / "pids.txt"
            fake = root / "cloudflared"
            fake.write_text(
                "#!/usr/bin/bash\n"
                f"echo start >> \"{starts}\"\n"
                f"echo $$ >> \"{pids}\"\n"
                "printf 'INF |  https://fake-autostart.trycloudflare.com  |\\n'\n"
                "exec sleep 120\n",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            env = {
                "GSHINE_NO_CLIPBOARD": "1",
                "GSHINE_NO_TUNNEL": "",
                "GSHINE_TUNNEL": "1",
                "GSHINE_TUNNEL_CHECK_SECS": "3600",
                "GSHINE_TUNNEL_RETRY_SECS": "1",
            }
            srv = GshineServer(args=["--tunnel-bin", str(fake)], extra_env=env)
            autostart_file = srv.tmp / "cache" / "opencode" / "gshine" / "tunnel-autostart"
            try:
                srv.start()
                time.sleep(0.3)
                self.assertFalse(starts.exists(), "aucune demande automatique par défaut")
                st = srv.status()["tunnel"]
                self.assertEqual(st["state"], "idle")
                self.assertFalse(st["autostart"])

                # Refus sans confirmation, depuis le tunnel public, ou valeur invalide.
                code, data = http_json(
                    srv.base + "/api/tunnel/autostart?enabled=1", method="POST"
                )
                self.assertEqual(code, 400)
                self.assertIn("confirmation explicite", data.get("error", ""))
                code, _hdrs, _body = srv.request(
                    "/api/tunnel/autostart?enabled=1&confirm=1",
                    method="POST",
                    headers={"Cf-Connecting-Ip": "203.0.113.9"},
                )
                self.assertEqual(code, 403)
                code, data = http_json(
                    srv.base + "/api/tunnel/autostart?enabled=peut-etre&confirm=1",
                    method="POST",
                )
                self.assertEqual(code, 400)
                self.assertFalse(starts.exists())

                # Activation : persistée et tunnel lancé immédiatement.
                code, data = http_json(
                    srv.base + "/api/tunnel/autostart?enabled=1&confirm=1",
                    method="POST",
                )
                self.assertEqual(code, 200, data)
                self.assertTrue(data["tunnel"]["autostart"])
                wait_log(srv, "lien Cloudflare : https://fake-autostart.trycloudflare.com/")
                self.assertEqual(autostart_file.read_text(encoding="utf-8").strip(), "1")
                st = srv.status()["tunnel"]
                self.assertEqual(st["state"], "active")
                self.assertTrue(st["autostart"])

                # Perte du tunnel : recréation automatique.
                first_pid = int(pids.read_text(encoding="utf-8").splitlines()[-1])
                os.kill(first_pid, signal.SIGTERM)
                end = time.time() + 6
                while time.time() < end:
                    lines = starts.read_text(encoding="utf-8").splitlines() if starts.exists() else []
                    if len(lines) >= 2:
                        break
                    time.sleep(0.05)
                self.assertGreaterEqual(
                    len(starts.read_text(encoding="utf-8").splitlines()), 2,
                    "le tunnel perdu doit être recréé automatiquement",
                )
                end = time.time() + 4
                state = ""
                while time.time() < end:
                    state = srv.status()["tunnel"]["state"]
                    if state == "active":
                        break
                    time.sleep(0.05)
                self.assertEqual(state, "active")

                # Redémarrage du serveur : le tunnel repart seul.
                srv.stop()
                count_before = len(starts.read_text(encoding="utf-8").splitlines())
                srv.start()
                end = time.time() + 6
                while time.time() < end:
                    lines = starts.read_text(encoding="utf-8").splitlines() if starts.exists() else []
                    if len(lines) > count_before:
                        break
                    time.sleep(0.05)
                self.assertGreater(
                    len(starts.read_text(encoding="utf-8").splitlines()), count_before,
                    "le tunnel doit être demandé au démarrage du serveur",
                )
                wait_log(srv, "tunnel Cloudflare au démarrage activé")
                end = time.time() + 4
                state = ""
                while time.time() < end:
                    state = srv.status()["tunnel"]["state"]
                    if state == "active":
                        break
                    time.sleep(0.05)
                self.assertEqual(state, "active")

                # Désactivation : tunnel arrêté, option persistée à 0.
                active_pid = int(pids.read_text(encoding="utf-8").splitlines()[-1])
                code, data = http_json(
                    srv.base + "/api/tunnel/autostart?enabled=0&confirm=1",
                    method="POST",
                )
                self.assertEqual(code, 200, data)
                self.assertFalse(data["tunnel"]["autostart"])
                end = time.time() + 4
                state = ""
                while time.time() < end:
                    state = srv.status()["tunnel"]["state"]
                    if state == "stopped":
                        break
                    time.sleep(0.05)
                self.assertEqual(state, "stopped")
                self.assertTrue(wait_pid_dead(active_pid), "cloudflared arrêté à la désactivation")
                self.assertEqual(autostart_file.read_text(encoding="utf-8").strip(), "0")

                # Nouveau démarrage : plus aucune demande automatique.
                srv.stop()
                count_off = len(starts.read_text(encoding="utf-8").splitlines())
                srv.start()
                time.sleep(0.5)
                self.assertEqual(
                    len(starts.read_text(encoding="utf-8").splitlines()), count_off,
                    "option désactivée : aucun tunnel au démarrage",
                )
                st = srv.status()["tunnel"]
                self.assertEqual(st["state"], "idle")
                self.assertFalse(st["autostart"])
            finally:
                srv.cleanup()

    def test_autostart_retente_apres_echec(self) -> None:
        with tempfile.TemporaryDirectory(dir=str(Path.home() / ".cache/opencode")) as tmp:
            root = Path(tmp)
            starts = root / "starts.txt"
            fake = root / "cloudflared"
            fake.write_text(
                "#!/usr/bin/bash\n"
                f"echo start >> \"{starts}\"\n"
                f"n=$(cat \"{root / 'count.txt'}\" 2>/dev/null || echo 0); n=$((n+1)); echo \"$n\" > \"{root / 'count.txt'}\"\n"
                "if [ \"$n\" -eq 1 ]; then\n"
                "  echo 'ERR failed to request quick Tunnel: connexion refusée' >&2\n"
                "  exit 1\n"
                "fi\n"
                "printf 'INF |  https://fake-retry.trycloudflare.com  |\\n'\n"
                "exec sleep 120\n",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            env = {
                "GSHINE_NO_CLIPBOARD": "1",
                "GSHINE_NO_TUNNEL": "",
                "GSHINE_TUNNEL": "1",
                "GSHINE_TUNNEL_CHECK_SECS": "3600",
                "GSHINE_TUNNEL_RETRY_SECS": "1",
            }
            with GshineServer(args=["--tunnel-bin", str(fake)], extra_env=env) as srv:
                time.sleep(0.3)
                code, data = http_json(
                    srv.base + "/api/tunnel/autostart?enabled=1&confirm=1",
                    method="POST",
                )
                self.assertEqual(code, 200, data)
                text = wait_log(srv, "nouvelle tentative automatique dans 1 s", timeout=8.0)
                self.assertIn("échec du tunnel Cloudflare", text)
                text = wait_log(
                    srv, "lien Cloudflare : https://fake-retry.trycloudflare.com/", timeout=8.0
                )
                self.assertIn("lien Cloudflare : https://fake-retry.trycloudflare.com/", text)
                end = time.time() + 3
                while time.time() < end:
                    if srv.status()["tunnel"]["state"] == "active":
                        break
                    time.sleep(0.05)
                self.assertEqual(srv.status()["tunnel"]["state"], "active")

    def test_bascule_pendant_demande_cloudflare_annule_ancienne(self) -> None:
        with tempfile.TemporaryDirectory(dir=str(Path.home() / ".cache/opencode")) as tmp:
            root = Path(tmp)
            bin_dir = root / "bin"
            bin_dir.mkdir()
            cf_pidfile = root / "cf.pid"
            fake_cf = bin_dir / "cloudflared"
            fake_cf.write_text(
                "#!/usr/bin/bash\n"
                f"echo $$ >> \"{cf_pidfile}\"\n"
                "sleep 20\n"
                "printf 'INF |  https://fake-pending-cancel.trycloudflare.com  |\\n'\n"
                "exec sleep 300\n",
                encoding="utf-8",
            )
            fake_cf.chmod(0o755)
            fake_ssh = bin_dir / "ssh"
            fake_ssh.write_text(
                "#!/usr/bin/bash\n"
                "if printf '%s\\n' \"$@\" | grep -qx 'free.pinggy.io'; then\n"
                "  printf 'You can access local server via following URL(s):\\n'\n"
                "  printf 'https://fake-pinggy-pending.a.pinggy.link\\n'\n"
                "else\n"
                "  printf '{\"event\":\"tunnel\",\"url\":\"https://fake-tunnl-pending.tunnl.gg\"}\\n'\n"
                "fi\n"
                "exec sleep 300\n",
                encoding="utf-8",
            )
            fake_ssh.chmod(0o755)
            notify_log = root / "notify.log"
            fake_notify = bin_dir / "notify-send"
            fake_notify.write_text(
                "#!/usr/bin/bash\nprintf '%s\\n' \"$*\" >> \"$FAKE_NOTIFY_LOG\"\n",
                encoding="utf-8",
            )
            fake_notify.chmod(0o755)
            env = {
                "PATH": str(bin_dir) + os.pathsep + os.environ.get("PATH", ""),
                "GSHINE_NO_CLIPBOARD": "1",
                "GSHINE_NO_NOTIFY": "",
                "FAKE_NOTIFY_LOG": str(notify_log),
                "GSHINE_NO_TUNNEL": "",
                "GSHINE_TUNNEL": "1",
                "GSHINE_SSH_BIN": "",
                "GSHINE_TUNNEL_CHECK_SECS": "3600",
            }
            with GshineServer(args=["--tunnel-bin", str(fake_cf)], extra_env=env) as srv:
                time.sleep(0.3)
                self.assertFalse(cf_pidfile.exists(), "aucune demande automatique au démarrage")
                code, data = http_json(
                    srv.base + "/api/tunnel/provider?provider=cloudflare&confirm=1",
                    method="POST",
                )
                self.assertEqual(code, 200, data)
                end = time.time() + 5
                while time.time() < end and not cf_pidfile.exists():
                    time.sleep(0.05)
                self.assertTrue(cf_pidfile.exists(), "le cloudflared demandé doit démarrer")
                cf_pid = int(cf_pidfile.read_text(encoding="utf-8").strip())
                code, status = http_json(srv.base + "/api/status")
                tunnel = status["tunnel"]
                self.assertEqual(tunnel["provider"], "cloudflare")
                self.assertEqual(tunnel["state"], "starting")
                self.assertTrue(
                    tunnel["fallback_suggested"],
                    "les relais de secours doivent être proposés pendant la demande Cloudflare",
                )
                os.kill(cf_pid, 0)
                end = time.time() + 4
                while time.time() < end:
                    if notify_log.exists() and "Demande de tunnel Cloudflare" in notify_log.read_text(encoding="utf-8"):
                        break
                    time.sleep(0.05)
                self.assertTrue(
                    notify_log.exists()
                    and "Demande de tunnel Cloudflare" in notify_log.read_text(encoding="utf-8"),
                    "notification brève de demande de tunnel",
                )

                # Redemander Cloudflare pendant la demande annule l'ancienne.
                code, data = http_json(
                    srv.base + "/api/tunnel/provider?provider=cloudflare&confirm=1",
                    method="POST",
                )
                self.assertEqual(code, 200, data)
                end = time.time() + 5
                while time.time() < end:
                    pids = cf_pidfile.read_text(encoding="utf-8").splitlines()
                    if len(pids) >= 2:
                        break
                    time.sleep(0.05)
                pids = cf_pidfile.read_text(encoding="utf-8").splitlines()
                self.assertGreaterEqual(len(pids), 2, "nouveau cloudflared relancé")
                self.assertTrue(wait_pid_dead(cf_pid), "ancien cloudflared en attente tué")
                cf_pid = int(pids[-1].strip())
                os.kill(cf_pid, 0)
                code, status = http_json(srv.base + "/api/status")
                self.assertEqual(status["tunnel"]["state"], "starting")

                # Choisir Pinggy pendant la demande Cloudflare annule l'ancienne.
                code, data = http_json(
                    srv.base + "/api/tunnel/provider?provider=pinggy&confirm=1",
                    method="POST",
                )
                self.assertEqual(code, 200, data)
                text = wait_log(srv, "lien Pinggy : https://fake-pinggy-pending.a.pinggy.link/")
                self.assertIn("lien Pinggy : https://fake-pinggy-pending.a.pinggy.link/", text)
                end = time.time() + 4
                while time.time() < end:
                    if "Relais Pinggy actif" in notify_log.read_text(encoding="utf-8"):
                        break
                    time.sleep(0.05)
                self.assertIn("Relais Pinggy actif", notify_log.read_text(encoding="utf-8"))
                self.assertTrue(wait_pid_dead(cf_pid), "cloudflared en attente doit être tué")
                self.assertNotIn("lien Cloudflare :", text)
                code, status = http_json(srv.base + "/api/status")
                tunnel = status["tunnel"]
                self.assertEqual(tunnel["provider"], "pinggy")
                self.assertEqual(tunnel["state"], "active")
                self.assertEqual(tunnel["url"], "https://fake-pinggy-pending.a.pinggy.link/")
                self.assertTrue(tunnel["fallback_active"])
                self.assertIn("tunnel Cloudflare arrêté", text)

    def test_relais_secours_confirmation_et_bascule(self) -> None:
        with tempfile.TemporaryDirectory(dir=str(Path.home() / ".cache/opencode")) as tmp:
            root = Path(tmp)
            bin_dir = root / "bin"
            bin_dir.mkdir()
            cf_pids = root / "cf-pids.txt"
            ssh_log = root / "ssh.log"
            fake_cf = bin_dir / "cloudflared"
            fake_cf.write_text(
                "#!/usr/bin/bash\n"
                f"echo $$ >> \"{cf_pids}\"\n"
                "printf 'INF |  https://fake-cf-fallback.trycloudflare.com  |\\n'\n"
                "exec sleep 300\n",
                encoding="utf-8",
            )
            fake_cf.chmod(0o755)
            fake_ssh = bin_dir / "ssh"
            fake_ssh.write_text(
                "#!/usr/bin/bash\n"
                f"printf 'INVOCATION %s\\n' \"$$\" >> \"{ssh_log}\"\n"
                f"printf 'ARG %s\\n' \"$@\" >> \"{ssh_log}\"\n"
                "if printf '%s\\n' \"$@\" | grep -qx 'free.pinggy.io'; then\n"
                "  printf 'You can access local server via following URL(s):\\n'\n"
                "  printf 'https://fake-pinggy-test.a.pinggy.link\\n'\n"
                "else\n"
                "  printf '{\"event\":\"tunnel\",\"url\":\"https://fake-tunnl-test.tunnl.gg\",\"stable\":false}\\n'\n"
                "fi\n"
                "exec sleep 300\n",
                encoding="utf-8",
            )
            fake_ssh.chmod(0o755)
            env = {
                "PATH": str(bin_dir) + os.pathsep + os.environ.get("PATH", ""),
                "GSHINE_NO_CLIPBOARD": "1",
                "GSHINE_NO_TUNNEL": "",
                "GSHINE_TUNNEL": "1",
                "GSHINE_SSH_BIN": "",
                "GSHINE_TUNNEL_CHECK_SECS": "3600",
            }
            with GshineServer(args=["--tunnel-bin", str(fake_cf)], extra_env=env) as srv:
                time.sleep(0.3)
                self.assertFalse(cf_pids.exists(), "aucun cloudflared au démarrage")
                self.assertFalse(ssh_log.exists(), "aucun relais SSH au démarrage")
                self.assertEqual(srv.status()["tunnel"]["state"], "idle")
                code, data = http_json(
                    srv.base + "/api/tunnel/provider?provider=cloudflare&confirm=1",
                    method="POST",
                )
                self.assertEqual(code, 200, data)
                text = wait_log(srv, "lien Cloudflare : https://fake-cf-fallback.trycloudflare.com/")
                self.assertIn("lien Cloudflare : https://fake-cf-fallback.trycloudflare.com/", text)
                code, status = http_json(srv.base + "/api/status")
                self.assertEqual(code, 200)
                tunnel = status.get("tunnel", {})
                self.assertEqual(tunnel.get("provider"), "cloudflare")
                self.assertEqual(tunnel.get("state"), "active")
                self.assertEqual(tunnel.get("url"), "https://fake-cf-fallback.trycloudflare.com/")
                self.assertFalse(tunnel.get("fallback_suggested"))
                self.assertTrue(tunnel.get("needs_confirmation"))
                self.assertFalse(ssh_log.exists(), "aucun relais SSH au démarrage")
                cf_pid_1 = int(cf_pids.read_text(encoding="utf-8").splitlines()[0])

                # Sans confirmation : refus explicite, aucun processus SSH lancé.
                code, data = http_json(srv.base + "/api/tunnel/provider?provider=pinggy", method="POST")
                self.assertEqual(code, 400)
                self.assertIn("confirmation explicite requise", data.get("error", ""))
                self.assertTrue(data.get("requires_confirmation"))
                time.sleep(0.3)
                self.assertFalse(ssh_log.exists())
                code, status = http_json(srv.base + "/api/status")
                self.assertEqual(status["tunnel"]["provider"], "cloudflare")
                self.assertEqual(status["tunnel"]["state"], "active")

                # Relais inconnu refusé même avec confirm=1.
                code, data = http_json(
                    srv.base + "/api/tunnel/provider?provider=autre&confirm=1", method="POST"
                )
                self.assertEqual(code, 400)
                self.assertIn("relais inconnu", data.get("error", ""))

                # Bascule confirmée vers Pinggy.
                code, data = http_json(
                    srv.base + "/api/tunnel/provider?provider=pinggy&confirm=1", method="POST"
                )
                self.assertEqual(code, 200, data)
                text = wait_log(srv, "lien Pinggy : https://fake-pinggy-test.a.pinggy.link/")
                self.assertIn("lien Pinggy : https://fake-pinggy-test.a.pinggy.link/", text)
                self.assertIn("confirmation explicite", text)
                code, status = http_json(srv.base + "/api/status")
                tunnel = status["tunnel"]
                self.assertEqual(tunnel["provider"], "pinggy")
                self.assertEqual(tunnel["state"], "active")
                self.assertEqual(tunnel["url"], "https://fake-pinggy-test.a.pinggy.link/")
                self.assertTrue(tunnel["fallback_active"])
                self.assertTrue(wait_pid_dead(cf_pid_1), "cloudflared doit être arrêté à la bascule")
                log1 = ssh_log.read_text(encoding="utf-8")
                args1 = "\n".join(
                    line[4:] for line in log1.splitlines() if line.startswith("ARG ")
                )
                self.assertIn("free.pinggy.io", args1)
                self.assertIn("-p\n443", args1)
                self.assertIn(f"-R0:localhost:{srv.port}", args1)
                self.assertIn("StrictHostKeyChecking=accept-new", args1)
                self.assertIn("UserKnownHostsFile=", args1)
                self.assertIn("BatchMode=yes", args1)
                pinggy_pid = int(re.search(r"INVOCATION (\d+)", log1).group(1))

                # Bascule confirmée vers tunnl.gg (sortie JSON).
                code, data = http_json(
                    srv.base + "/api/tunnel/provider?provider=tunnl&confirm=1", method="POST"
                )
                self.assertEqual(code, 200, data)
                text = wait_log(srv, "lien tunnl.gg : https://fake-tunnl-test.tunnl.gg/")
                self.assertIn("lien tunnl.gg : https://fake-tunnl-test.tunnl.gg/", text)
                code, status = http_json(srv.base + "/api/status")
                tunnel = status["tunnel"]
                self.assertEqual(tunnel["provider"], "tunnl")
                self.assertEqual(tunnel["state"], "active")
                self.assertEqual(tunnel["url"], "https://fake-tunnl-test.tunnl.gg/")
                self.assertTrue(wait_pid_dead(pinggy_pid), "ssh Pinggy doit être arrêté")
                log2 = ssh_log.read_text(encoding="utf-8")
                invocations = re.findall(r"INVOCATION (\d+)", log2)
                self.assertEqual(len(invocations), 2)
                tunnl_pid = int(invocations[-1])
                second = log2.split("INVOCATION", 2)[-1]
                args2 = "\n".join(
                    line[4:] for line in second.splitlines() if line.startswith("ARG ")
                )
                self.assertIn("proxy.tunnl.gg", args2)
                self.assertIn("output=json", args2)
                self.assertIn(f"80:localhost:{srv.port}", args2)
                self.assertIn("-n\n-T", args2)
                self.assertIn("StrictHostKeyChecking=accept-new", args2)

                # Revenir à Cloudflare, toujours avec confirmation.
                code, data = http_json(
                    srv.base + "/api/tunnel/provider?provider=cloudflare&confirm=1", method="POST"
                )
                self.assertEqual(code, 200, data)
                text = wait_log_count(
                    srv, "lien Cloudflare : https://fake-cf-fallback.trycloudflare.com/", 2
                )
                self.assertGreaterEqual(
                    text.count("lien Cloudflare : https://fake-cf-fallback.trycloudflare.com/"), 2
                )
                code, status = http_json(srv.base + "/api/status")
                self.assertEqual(status["tunnel"]["provider"], "cloudflare")
                self.assertEqual(status["tunnel"]["state"], "active")
                self.assertTrue(wait_pid_dead(tunnl_pid), "ssh tunnl.gg doit être arrêté")
                cf_pids_lines = cf_pids.read_text(encoding="utf-8").splitlines()
                self.assertGreaterEqual(len(cf_pids_lines), 2)
                final_cf_pid = int(cf_pids_lines[-1])
            # Arrêt du serveur : le relais courant est nettoyé.
            self.assertTrue(wait_pid_dead(final_cf_pid), "cloudflared final encore vivant")

    def test_docs_et_script(self) -> None:
        agents = (ROOT / "AGENTS.md").read_text(encoding="utf-8")
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        for text in (agents, readme):
            self.assertIn("tunnel.sh", text)
            self.assertIn("--transport ws", text)
            self.assertIn("Cloudflare", text)
        script = SCRIPT.read_text(encoding="utf-8")
        low = script.lower()
        self.assertIn("sans turn", low)
        self.assertNotIn("turn:", low)
        self.assertNotIn("stun:", low)
        self.assertIn("TUNNEL_TOKEN", script)
        self.assertTrue((ROOT / "tests" / "tunnel_headless.py").is_file())
        self.assertTrue((ROOT / "tests" / "tunnel_headless.mjs").is_file())


if __name__ == "__main__":
    unittest.main()
