#!/usr/bin/python3
"""Tests de l'authentification optionnelle (TK-5), intégration serveur Rust."""

from __future__ import annotations

import asyncio
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = Path(__file__).resolve().parent
for _p in (ROOT, TESTS):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

import websockets

from rust_common import GshineServer, ensure_built

AUTH_RS = ((ROOT / "src" / "auth.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "auth.rs").read_text(encoding="utf-8"))
SERVER_RS = ((ROOT / "src" / "server.rs").read_text(encoding="utf-8") + (ROOT / "core" / "src" / "stream.rs").read_text(encoding="utf-8"))
MAIN_RS = (ROOT / "src" / "main.rs").read_text(encoding="utf-8")


def raw_request(srv: GshineServer, path: str, method: str = "GET", headers: dict[str, str] | None = None):
    return srv.request(path, method=method, headers=headers)


def cookie_from(hdrs: dict[str, str]) -> str | None:
    val = hdrs.get("Set-Cookie") or hdrs.get("set-cookie")
    if not val:
        return None
    return val


class TestAuthRust(unittest.TestCase):
    def test_logique_couverte_par_rust(self) -> None:
        for needle in (
            "fn constant_eq",
            "fn sans_mot_de_passe_acces_libre",
            "fn mot_de_passe_et_sessions",
            "fn session_expiree_refusee",
            "fn lien_tunnel_et_sessions_persistants",
            "fn extraction_cookie",
            "HttpOnly",
            "SameSite=Lax",
            "token_urlsafe(32)",
            "auth-sessions.json",
            "auth-link-token",
        ):
            self.assertTrue(needle in AUTH_RS or needle in MAIN_RS, needle)

    def test_resolution_mot_de_passe_cli(self) -> None:
        binary = str(ensure_built())
        with tempfile.TemporaryDirectory(dir=str(Path.home() / ".cache/opencode")) as tmp:
            pfile = Path(tmp) / "pw"
            pfile.write_text("fichierpass\n", encoding="utf-8")
            # --password-file démarre et active l'auth
            with GshineServer(args=["--password-file", str(pfile)]) as srv:
                st, data = srv.json("/api/status")
                self.assertEqual(st, 401)
                st, _h, body = raw_request(srv, "/auth", "POST", {"X-Password": "fichierpass"})
                self.assertEqual(st, 200, body)
            pfile.write_text("\n", encoding="utf-8")
            r = subprocess.run([binary, "--password-file", str(pfile)], capture_output=True, text=True, timeout=10)
            self.assertNotEqual(r.returncode, 0)
            r = subprocess.run([binary, "--password", ""], capture_output=True, text=True, timeout=10)
            self.assertNotEqual(r.returncode, 0)
            r = subprocess.run([binary, "--password-file", "/chemin/inexistant"], capture_output=True, text=True, timeout=10)
            self.assertNotEqual(r.returncode, 0)
            r = subprocess.run([binary, "--password", "a", "--password-file", str(pfile)], capture_output=True, text=True, timeout=10)
            self.assertNotEqual(r.returncode, 0)


class TestAuthHttpIntegration(unittest.TestCase):
    def test_mode_avec_mot_de_passe_et_session(self) -> None:
        srv = GshineServer(password="secret")
        try:
            srv.start()
            # Sans session : page de login sur /, tout le reste protégé.
            st, hdrs, body = raw_request(srv, "/")
            self.assertEqual(st, 200)
            self.assertIn(b"loginPassword", body)
            self.assertNotIn(b"gamesList", body)
            for path in ("/api/games", "/api/status", "/app.js", "/index.html"):
                st, _h, _b = raw_request(srv, path)
                self.assertEqual(st, 401, path)
            # mauvais mot de passe : refusé, aucun cookie
            st, hdrs, body = raw_request(srv, "/auth", "POST", {"X-Password": "mauvais"})
            self.assertEqual(st, 401)
            self.assertIsNone(cookie_from(hdrs))
            self.assertIn(b"mot de passe incorrect", body)
            # bon mot de passe : cookie HttpOnly + session
            st, hdrs, body = raw_request(srv, "/auth", "POST", {"X-Password": "secret"})
            self.assertEqual(st, 200, body)
            sc = cookie_from(hdrs)
            self.assertIsNotNone(sc)
            for part in ("HttpOnly", "SameSite=Lax", "Path=/", "Max-Age=", "gshine_session="):
                self.assertIn(part, sc)
            cookie = sc.split(";", 1)[0]
            st, _h, body = raw_request(srv, "/", headers={"Cookie": cookie})
            self.assertEqual(st, 200)
            self.assertIn(b"gamesList", body)
            st, data = srv.json("/api/status", headers={"Cookie": cookie})
            self.assertEqual(st, 200)
            self.assertTrue(data["auth"])
            st, data = srv.json("/api/games", headers={"Cookie": cookie})
            self.assertEqual(st, 200)
            self.assertIsInstance(data["games"], list)
            # jeton invalide refusé
            self.assertEqual(raw_request(srv, "/api/games", headers={"Cookie": "gshine_session=faux"})[0], 401)
            # /ws sans session refusé
            async def ws_unauth():
                try:
                    async with websockets.connect(srv.ws_url):
                        return 101
                except websockets.exceptions.InvalidStatus as exc:
                    return exc.response.status_code

            self.assertEqual(asyncio.run(ws_unauth()), 401)
            # jeton de lien tunnel (fragment #token=) : auth sans mot de passe
            token_file = srv.tmp / "cache" / "opencode" / "gshine" / "auth-link-token"
            link = token_file.read_text(encoding="utf-8").strip()
            self.assertGreaterEqual(len(link), 24)
            self.assertEqual(raw_request(srv, "/auth", "POST", {"X-Token": "mauvais"})[0], 401)
            st, hdrs, _b = raw_request(srv, "/auth", "POST", {"X-Token": link})
            self.assertEqual(st, 200)
            self.assertIsNotNone(cookie_from(hdrs))
            # session persistante après redémarrage (même cache)
            cache_home = str(srv.tmp / "cache")
            srv.stop()
            srv2 = GshineServer(password="secret")
            srv2.env["XDG_CACHE_HOME"] = cache_home
            try:
                srv2.start()
                st, data = srv2.json("/api/status", headers={"Cookie": cookie})
                self.assertEqual(st, 200, data)
                tok2 = (Path(cache_home) / "opencode" / "gshine" / "auth-link-token").read_text(encoding="utf-8").strip()
                self.assertEqual(tok2, link)
                # déconnexion : cookie effacé et session révoquée
                st, hdrs, _b = raw_request(srv2, "/logout", headers={"Cookie": cookie})
                self.assertEqual(st, 200)
                sc2 = cookie_from(hdrs) or ""
                self.assertIn("Max-Age=0", sc2)
                self.assertEqual(raw_request(srv2, "/api/games", headers={"Cookie": cookie})[0], 401)
            finally:
                srv2.cleanup()
        finally:
            srv.cleanup()

    def test_profil_client_par_appareil(self) -> None:
        with GshineServer() as srv:
            st, data = srv.json("/api/client-profile?key=dev-abcdefgh")
            self.assertEqual(st, 200)
            self.assertIsNone(data["profile"])
            st, data = srv.json(
                "/api/client-profile?key=dev-abcdefgh&station_id=cli-1234567890ab&pc_name=Jean%20Pierre"
            )
            self.assertEqual(st, 200)
            self.assertEqual(data["profile"]["pc_name"], "Jean Pierre")
            st, data = srv.json("/api/client-profile?key=dev-abcdefgh")
            prof = data["profile"]
            self.assertEqual(prof["pc_name"], "Jean Pierre")
            self.assertEqual(prof["station_id"], "cli-1234567890ab")
            st, data = srv.json("/api/client-profile?key=dev-abcdefgh&stream_stats=1")
            self.assertEqual(st, 200)
            self.assertTrue(data["profile"]["stream_stats"])
            st, data = srv.json("/api/client-profile?key=dev-abcdefgh")
            self.assertTrue(data["profile"]["stream_stats"])
            self.assertEqual(data["profile"]["pc_name"], "Jean Pierre")
            self.assertEqual(srv.json("/api/client-profile?key=dev-abcdefgh&stream_stats=2")[0], 400)
            self.assertEqual(srv.json("/api/client-profile?key=x")[0], 400)
            self.assertEqual(
                srv.json("/api/client-profile?key=dev-abcdefgh&station_id=bad&pc_name=X")[0], 400
            )
            self.assertTrue((srv.tmp / "cache" / "opencode" / "gshine" / "client-profiles.json").is_file())

    def test_mode_sans_mot_de_passe(self) -> None:
        with GshineServer() as srv:
            st, _h, body = raw_request(srv, "/")
            self.assertEqual(st, 200)
            self.assertIn(b"gamesList", body)
            st, data = srv.json("/api/status")
            self.assertEqual(st, 200)
            self.assertFalse(data["auth"])
            self.assertEqual(srv.json("/api/games")[0], 200)

            async def ws_unauth():
                async with websockets.connect(srv.ws_url) as ws:
                    await ws.recv()
                    await ws.recv()
                    await ws.recv()
                return "ok"

            self.assertEqual(asyncio.run(ws_unauth()), "ok")


class TestFichiersEtGardeFous(unittest.TestCase):
    def test_page_login_et_deconnexion(self) -> None:
        login = (ROOT / "web/login.html").read_text(encoding="utf-8")
        html = (ROOT / "web/index.html").read_text(encoding="utf-8")
        js = (ROOT / "web/app.js").read_text(encoding="utf-8")
        for needle in (
            'id="loginPassword"',
            'id="loginBtn"',
            'fetch("/auth"',
            '"X-Password"',
            '"X-Token"',
            "location.hash",
            "URLSearchParams",
        ):
            self.assertIn(needle, login)
        self.assertNotIn('id="logoutBtn"', html)
        self.assertNotIn("logoutBtn", js)
        self.assertIn('path == "/logout"', SERVER_RS)

    def test_serveur_securite_et_logs(self) -> None:
        src = AUTH_RS + SERVER_RS + MAIN_RS
        for needle in (
            "constant_eq",
            "token_urlsafe",
            "HttpOnly",
            "LGPWEB_PASSWORD",
            "--password-file",
            "authentification active (mot de passe requis)",
            "accès libre (aucun mot de passe)",
            "mot de passe incorrect",
            "tentative de connexion refusée",
            "connexion réussie",
        ):
            self.assertIn(needle, src)
        # Le mot de passe n'est jamais passé au log
        self.assertNotIn("log(\"AUTH\", &password", src)
        self.assertNotIn("mot de passe={}", src)


if __name__ == "__main__":
    unittest.main()
