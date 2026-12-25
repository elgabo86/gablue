#!/usr/bin/python3
"""Utilitaires communs aux tests Python du serveur Rust Gshine."""
from __future__ import annotations

import contextlib
import json
import os
import shutil
import signal
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
_BIN: Path | None = None
_BUILT = False


def ensure_built(force: bool = False) -> Path:
    global _BIN, _BUILT
    if _BIN is not None and _BUILT and not force:
        return _BIN
    env = os.environ.get("GSHINE_BIN")
    if env:
        _BIN = Path(env)
        _BUILT = True
        return _BIN
    if not _BUILT:
        r = subprocess.run(
            ["cargo", "build", "--quiet"],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            timeout=300,
        )
        if r.returncode != 0:
            raise RuntimeError("cargo build a échoué:\n" + r.stdout + r.stderr)
        _BUILT = True
    meta = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=str(ROOT),
        capture_output=True,
        text=True,
        timeout=30,
        check=True,
    )
    td = Path(json.loads(meta.stdout)["target_directory"])
    _BIN = td / "debug" / "gshine"
    if not _BIN.is_file():
        raise RuntimeError(f"binaire Rust introuvable : {_BIN}")
    return _BIN


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait_port(port: int, timeout: float = 20.0) -> bool:
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.3):
                return True
        except OSError:
            time.sleep(0.05)
    return False


class GshineServer:
    def __init__(
        self,
        args: list[str] | None = None,
        game_dirs: list[Path] | None = None,
        extra_env: dict[str, str] | None = None,
        password: str | None = None,
        no_audio: bool = True,
        port: int | None = None,
        tmp_prefix: str = "gshine-test-",
    ) -> None:
        self.port = port if port is not None else free_port()
        self.tmp = Path(tempfile.mkdtemp(prefix=tmp_prefix, dir=str(Path.home() / ".cache" / "opencode")))
        cfg = self.tmp / "cfg" / "glauncher"
        cfg.mkdir(parents=True)
        dirs = game_dirs or []
        toml = "game_dirs = [" + ", ".join(json.dumps(str(d)) for d in dirs) + "]\nscan_disks = false\n"
        (cfg / "config.toml").write_text(toml, encoding="utf-8")
        self.argv = [str(ensure_built()), "--bind", "127.0.0.1", "--port", str(self.port)]
        if no_audio:
            self.argv.append("--no-audio")
        if password:
            self.argv += ["--password", password]
        self.argv += args or []
        self.env = dict(os.environ)
        # Tester le web du dépôt (et pas une copie installée dans
        # /usr/share/gshine/web, prioritaire dans find_web_dir).
        self.env.setdefault("GSHINE_WEB_DIR", str(ROOT / "web"))
        self.env["GSHINE_NO_TUNNEL"] = "1"
        self.env["GSHINE_NO_CLIPBOARD"] = "1"
        self.env["GSHINE_NO_NOTIFY"] = "1"
        # Les binaires de tunnel simulés utilisent des hôtes factices : pas
        # d'attente DNS DoH dans les tests (surchargeable via extra_env).
        self.env["GSHINE_TUNNEL_DNS_WAIT_SECS"] = "0"
        self.env["XDG_CONFIG_HOME"] = str(self.tmp / "cfg")
        self.env["XDG_CACHE_HOME"] = str(self.tmp / "cache")
        self.env.pop("GSHINE_PASSWORD", None)
        self.env.pop("LGPWEB_PASSWORD", None)
        if extra_env:
            for k, v in extra_env.items():
                if v is None:
                    self.env.pop(k, None)
                else:
                    self.env[k] = v
        self.log_file = self.tmp / "server.log"
        self.proc: subprocess.Popen | None = None
        self._logf = None

    @property
    def base(self) -> str:
        return f"http://127.0.0.1:{self.port}"

    @property
    def ws_url(self) -> str:
        return f"ws://127.0.0.1:{self.port}/ws"

    def start(self, timeout: float = 20.0) -> "GshineServer":
        self._logf = open(self.log_file, "w", encoding="utf-8")
        self.proc = subprocess.Popen(
            self.argv,
            cwd=str(ROOT),
            env=self.env,
            stdin=subprocess.DEVNULL,
            stdout=self._logf,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        if not wait_port(self.port, timeout):
            self.stop()
            raise RuntimeError(
                "serveur Rust non prêt:\n" + self.log_text()[-4000:]
            )
        return self

    def log_text(self) -> str:
        try:
            return self.log_file.read_text(errors="replace")
        except OSError:
            return ""

    def stop(self) -> None:
        p = self.proc
        self.proc = None
        if p is not None:
            if p.poll() is None:
                try:
                    p.send_signal(signal.SIGTERM)
                except ProcessLookupError:
                    pass
                try:
                    p.wait(timeout=6)
                except subprocess.TimeoutExpired:
                    try:
                        os.killpg(p.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                    try:
                        p.wait(timeout=2)
                    except subprocess.TimeoutExpired:
                        pass
        if self._logf is not None:
            try:
                self._logf.close()
            except Exception:
                pass
            self._logf = None

    def cleanup(self) -> None:
        self.stop()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def __enter__(self) -> "GshineServer":
        return self.start()

    def __exit__(self, *exc) -> None:
        self.cleanup()

    def request(
        self,
        path: str,
        method: str = "GET",
        headers: dict[str, str] | None = None,
        timeout: float = 10.0,
    ) -> tuple[int, dict[str, str], bytes]:
        req = urllib.request.Request(self.base + path, method=method, headers=headers or {})
        try:
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                return resp.status, dict(resp.headers.items()), resp.read()
        except urllib.error.HTTPError as e:
            try:
                return e.code, dict(e.headers.items()), e.read()
            finally:
                e.close()

    def json(self, path: str, headers: dict[str, str] | None = None) -> tuple[int, dict]:
        status, _hdrs, body = self.request(path, headers=headers)
        try:
            data = json.loads(body.decode("utf-8"))
        except Exception:
            data = {"raw": body.decode("utf-8", "replace")}
        return status, data

    def status(self) -> dict:
        return self.json("/api/status")[1]


def make_temp_dir(prefix: str = "gshine-unit-") -> Path:
    return Path(tempfile.mkdtemp(prefix=prefix, dir=str(Path.home() / ".cache" / "opencode")))


def rm_tree(p: Path | None) -> None:
    if p is not None:
        shutil.rmtree(p, ignore_errors=True)


async def ws_collect(ws, duration: float = 0.3, stop=lambda d: False, limit: int = 200) -> list[dict]:
    """Lit les messages texte JSON pendant `duration` ou jusqu'à prédicat."""
    import asyncio

    out: list[dict] = []
    end = time.time() + duration
    while time.time() < end and len(out) < limit:
        try:
            m = await asyncio.wait_for(ws.recv(), timeout=0.15)
        except asyncio.TimeoutError:
            continue
        except Exception:
            break
        if isinstance(m, str):
            try:
                d = json.loads(m)
            except Exception:
                continue
            out.append(d)
            if stop(d):
                break
    return out


async def ws_wait(ws, pred, timeout: float = 5.0) -> dict | None:
    import asyncio

    end = time.time() + timeout
    while time.time() < end:
        try:
            m = await asyncio.wait_for(ws.recv(), timeout=min(0.25, max(0.01, end - time.time())))
        except asyncio.TimeoutError:
            continue
        except Exception:
            return None
        if isinstance(m, str):
            try:
                d = json.loads(m)
            except Exception:
                continue
            if pred(d):
                return d
    return None


@contextlib.contextmanager
def server(args=None, **kwargs):
    srv = GshineServer(args=args, **kwargs)
    try:
        srv.start()
        yield srv
    finally:
        srv.cleanup()
