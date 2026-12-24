#!/usr/bin/python3
"""Preuve headless TK-38 : tunnel Cloudflare sur demande explicite.

Lance `server.py` sans option de tunnel (mode par défaut) avec un faux
`wl-copy` dans le PATH : vérifie qu'aucune demande n'est faite au démarrage,
puis demande Cloudflare via l'API authentifiée, attend le lien trycloudflare
et la copie presse-papiers, vérifie le lien HTTPS public (certificat valide +
HTTP 200) puis l'arrêt propre du serveur et l'absence de cloudflared orphelin.

Usage : .venv/bin/python tests/tunnel_auto_headless.py [--json-out fichier]
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
URL_RE = re.compile(r"https://[a-z0-9-]+\.trycloudflare\.com/(?:#token=[A-Za-z0-9_~.-]+)?")
LOG_RE = re.compile(r"TUNNEL: lien Cloudflare : (https://\S+)")


def free_port() -> int:
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    return port


def wait_port(port: int, timeout: float = 30.0) -> bool:
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.5):
                return True
        except OSError:
            time.sleep(0.1)
    return False


def resolve_doh(host: str) -> str | None:
    try:
        req = urllib.request.Request(
            f"https://cloudflare-dns.com/dns-query?name={host}&type=A",
            headers={"accept": "application/dns-json"},
        )
        with urllib.request.urlopen(req, timeout=5) as r:
            data = json.loads(r.read().decode())
        for ans in data.get("Answer", []):
            if ans.get("type") == 1 and ans.get("data"):
                return ans["data"]
    except Exception:
        pass
    return None


def child_pids(pid: int) -> list[int]:
    try:
        raw = Path(f"/proc/{pid}/task/{pid}/children").read_text().strip()
        pids = [int(x) for x in raw.split()] if raw else []
        if pids:
            return pids
    except OSError:
        pass
    # repli : parcours /proc (enfants directs)
    out = []
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            stat = (entry / "stat").read_text()
            # format : pid (comm) state ppid ...
            close = stat.rfind(")")
            fields = stat[close + 2 :].split()
            if int(fields[1]) == pid:
                out.append(int(entry.name))
        except Exception:
            continue
    return out


def alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
        return True
    except OSError:
        return False


def stop_proc(proc: subprocess.Popen) -> None:
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=8)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=5)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--json-out")
    args = ap.parse_args()

    tmp = Path(tempfile.mkdtemp(prefix="gshine-tunnel-auto-", dir=str(Path.home() / ".cache/opencode")))
    bin_dir = tmp / "bin"
    bin_dir.mkdir()
    clip = tmp / "clipboard.txt"
    wl_copy = bin_dir / "wl-copy"
    wl_copy.write_text("#!/usr/bin/bash\ncat > \"$FAKE_CLIP_FILE\"\n", encoding="utf-8")
    wl_copy.chmod(0o755)
    cfg = tmp / "cfg" / "glauncher"
    cfg.mkdir(parents=True)
    (cfg / "config.toml").write_text("game_dirs = []\nscan_disks = false\n", encoding="utf-8")
    server_log = tmp / "server.log"
    port = free_port()
    py = ROOT / ".venv" / "bin" / "python"
    if not py.exists():
        py = Path(sys.executable)
    env = dict(os.environ)
    env["XDG_CONFIG_HOME"] = str(tmp / "cfg")
    env["XDG_CACHE_HOME"] = str(tmp / "cache")
    env["PATH"] = str(bin_dir) + os.pathsep + env.get("PATH", "")
    env["FAKE_CLIP_FILE"] = str(clip)
    env["WAYLAND_DISPLAY"] = env.get("WAYLAND_DISPLAY") or "wayland-test"
    env.pop("GSHINE_NO_TUNNEL", None)
    env.pop("LGPWEB_NO_TUNNEL", None)
    env.pop("GSHINE_NO_CLIPBOARD", None)
    env["GSHINE_TUNNEL"] = "1"

    errors: list[str] = []

    def check(cond: bool, label: str) -> None:
        print(("OK   " if cond else "FAIL ") + label)
        if not cond:
            errors.append(label)

    logf = open(server_log, "w", encoding="utf-8")
    proc = subprocess.Popen(
        [
            str(py),
            str(ROOT / "server.py"),
            "--transport",
            "ws",
            "--bind",
            "127.0.0.1",
            "--port",
            str(port),
            "--password",
            "tunnel-auto-secret",
            "--no-audio",
        ],
        cwd=str(ROOT),
        env=env,
        stdout=logf,
        stderr=subprocess.STDOUT,
    )
    tunnel_pids: list[int] = []
    url = None
    copied_line = False
    try:
        ready = wait_port(port, 30)
        check(ready, "serveur prêt")
        time.sleep(0.5)
        before = server_log.read_text(errors="replace") if server_log.exists() else ""
        check(
            "TUNNEL: lien Cloudflare" not in before
            and "TUNNEL: démarrage du tunnel Cloudflare" not in before,
            "aucune demande de tunnel au démarrage",
        )
        # Demande explicite (comme le clic tray/page) avec l'auth active.
        st = urllib.request.Request(
            f"http://127.0.0.1:{port}/auth",
            method="POST",
            headers={"X-Password": "tunnel-auto-secret"},
        )
        with urllib.request.urlopen(st, timeout=5) as r:
            cookie = (r.headers.get("Set-Cookie") or "").split(";", 1)[0]
        req = urllib.request.Request(
            f"http://127.0.0.1:{port}/api/tunnel/provider?provider=cloudflare&confirm=1",
            method="POST",
            headers={"Cookie": cookie},
        )
        with urllib.request.urlopen(req, timeout=5) as r:
            check(r.status == 200, "demande Cloudflare explicite acceptée")
        deadline = time.time() + 55
        while time.time() < deadline:
            txt = server_log.read_text(errors="replace") if server_log.exists() else ""
            m = LOG_RE.search(txt)
            if m:
                url = m.group(1)
                copied_line = "TUNNEL: lien copié dans le presse-papiers (wl-copy)" in txt
                if copied_line:
                    break
            if proc.poll() is not None:
                break
            time.sleep(0.2)
        check(url is not None and bool(URL_RE.fullmatch(url or "")), f"lien Cloudflare loggé : {url}")
        log_txt = server_log.read_text(errors="replace")
        check("TUNNEL: démarrage du tunnel Cloudflare automatique" in log_txt, "démarrage tunnel loggé")
        check(copied_line, "lien copié dans le presse-papiers (wl-copy simulé)")
        clip_txt = clip.read_text(encoding="utf-8").strip() if clip.exists() else ""
        check(clip_txt == (url or ""), f"presse-papiers = lien affiché ({len(clip_txt)} car.)")
        base_url = (url or "").split("#", 1)[0]
        check(
            url is not None and url.startswith("https://") and base_url.endswith("/"),
            "lien HTTPS utilisable (transport ws par défaut conservé)",
        )
        if url and "#token=" in url:
            token_file = tmp / "cache" / "opencode" / "gshine" / "auth-link-token"
            tok = token_file.read_text(encoding="utf-8").strip() if token_file.exists() else ""
            check(tok and url.endswith("#token=" + tok), "jeton de lien (#token=) inclus pour l'auth auto")

        # Vérifie le vrai tunnel HTTPS public (DoH + certificat public valide).
        if url:
            host = url.split("://", 1)[1].split("/", 1)[0]
            ip = None
            deadline = time.time() + 60
            while time.time() < deadline:
                ip = resolve_doh(host)
                if ip:
                    break
                time.sleep(0.5)
            check(ip is not None, f"DNS public du tunnel résolu : {host} -> {ip}")
            if ip:
                out = ""
                curl_rc = 1
                end_curl = time.time() + 30
                while time.time() < end_curl:
                    curl = subprocess.run(
                        [
                            "curl",
                            "-sS",
                            "--resolve",
                            f"{host}:443:{ip}",
                            "-o",
                            "/dev/null",
                            "-w",
                            "%{http_code} %{ssl_verify_result}",
                            base_url,
                        ],
                        capture_output=True,
                        text=True,
                        timeout=20,
                    )
                    out = curl.stdout.strip()
                    curl_rc = curl.returncode
                    if curl.returncode == 0 and out == "200 0":
                        break
                    time.sleep(1.0)
                check(
                    curl_rc == 0 and out == "200 0",
                    f"HTTPS public valide et certificat vérifié (http_code ssl_verify_result) : {out}",
                )

        tunnel_pids = child_pids(proc.pid)
        check(len(tunnel_pids) >= 1, f"cloudflared enfant du serveur : {tunnel_pids}")
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=5)
        # Laisse le temps au groupe tunnel de se terminer après SIGTERM serveur.
        deadline = time.time() + 5
        while time.time() < deadline and any(alive(pid) for pid in tunnel_pids):
            time.sleep(0.1)
        check(
            all(not alive(pid) for pid in tunnel_pids),
            f"aucun cloudflared orphelin après arrêt : {tunnel_pids}",
        )
        final_log = server_log.read_text(errors="replace")
        check("TUNNEL: tunnel Cloudflare arrêté" in final_log, "arrêt du tunnel loggé")
        check("CLEANUP: terminé" in final_log, "nettoyage serveur terminé")

        # --no-tunnel désactive bien toute demande de tunnel.
        env2 = dict(env)
        env2["GSHINE_NO_TUNNEL"] = "1"
        log2 = tmp / "server-notunnel.log"
        logf2 = open(log2, "w", encoding="utf-8")
        port2 = free_port()
        proc2 = subprocess.Popen(
            [
                str(py),
                str(ROOT / "server.py"),
                "--transport",
                "ws",
                "--bind",
                "127.0.0.1",
                "--port",
                str(port2),
                "--no-audio",
            ],
            cwd=str(ROOT),
            env=env2,
            stdout=logf2,
            stderr=subprocess.STDOUT,
        )
        try:
            wait_port(port2, 15)
            time.sleep(0.6)
            txt2 = log2.read_text(errors="replace")
            check(
                "tunnel public désactivé" in txt2
                and "TUNNEL: lien Cloudflare" not in txt2,
                "GSHINE_NO_TUNNEL=1 : tunnel désactivé",
            )
        finally:
            stop_proc(proc2)
            logf2.close()

        result = {
            "ok": not errors,
            "errors": errors,
            "url": url,
            "clipboard": clip_txt,
            "tunnel_pids": tunnel_pids,
            "server_log": str(server_log),
        }
        text = json.dumps(result, ensure_ascii=False, indent=2)
        print(text)
        if args.json_out:
            out = Path(args.json_out)
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_text(text + "\n", encoding="utf-8")
        return 0 if not errors else 1
    finally:
        # Ne jamais laisser de tunnel orphelin en cas d'échec du test.
        for pid in tunnel_pids:
            if alive(pid):
                try:
                    os.kill(pid, signal.SIGTERM)
                except OSError:
                    pass
        try:
            stop_proc(proc)
        finally:
            logf.close()
            shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
