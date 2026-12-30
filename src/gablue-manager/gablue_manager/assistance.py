"""Mode assistance à distance à la demande (TK-17).

Lancé depuis l'entrée .desktop `gablue-assistance.desktop` ou par Gablue
Manager (`--assistance`) :
- ouvre directement la fenêtre d'assistance (choix du relais, sans popup) ;
- démarre `gremote --serve --assistance` sur 127.0.0.1 (ou l'adresse
  Tailscale/LAN si Cloudflare est indisponible) et un tunnel Cloudflare quick
  éphémère (`cloudflared`), avec un jeton de lien à usage unique ;
- affiche le lien copiable, la boîte modale d'acceptation et le bandeau
  permanent « Assistance en cours — écran contrôlé » avec bouton Arrêter ;
- notifie (KDE, urgence critique + action Arrêter) demande, acceptation,
  refus/expiration et fin ;
- écoute le combo physique Ctrl+Alt+Shift+End sur l'evdev réel (jamais
  transmis à la session) et surveille la perte de connexion de l'utilisateur distant ;
- écrit l'état partagé `sessions.py` (kind `assistance`, role `entrant`) pour
  que le tray et Gablue Manager puissent aussi voir et arrêter la session.

Aucune capture PipeWire/KWin n'est ouverte avant l'acceptation locale : c'est
`gremote-streamd --assistance` qui démarre son screencast seulement après le
POST de décision. Le mode est un mode bureau (Plasma) : sans affichage, il
refuse de démarrer (voir `files/system/AGENTS.md`).
"""

from __future__ import annotations

import datetime as _dt
import json
import os
import re
import secrets
import select
import signal
import socket
import struct
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

from . import journal, sessions

CONSENT_SECONDS = 45.0
TTL_SECONDS = 45.0 * 60.0
MAX_CLIP_BYTES = 256 * 1024
#: Bornes de la machine à états (mêmes phases que `gremote-streamd`).
STATES = ("waiting", "pending", "accepted", "refused", "expired", "invalid", "ended")
TERMINAL_STATES = frozenset({"refused", "expired", "invalid", "ended"})

#: Combo d'arrêt d'urgence (evdev Linux : Ctrl + Alt + Shift + Fin).
KEY_LEFTCTRL, KEY_RIGHTCTRL = 29, 97
KEY_LEFTALT, KEY_RIGHTALT = 56, 100
KEY_LEFTSHIFT, KEY_RIGHTSHIFT = 42, 54
KEY_END = 107
_CTRLS = (KEY_LEFTCTRL, KEY_RIGHTCTRL)
_ALTS = (KEY_LEFTALT, KEY_RIGHTALT)
_SHIFTS = (KEY_LEFTSHIFT, KEY_RIGHTSHIFT)


# ---------------------------------------------------------------------------
# Fonctions pures (testées sans affichage, sans processus)
# ---------------------------------------------------------------------------

def consent_message(snippet: str, when: str = "", cloudflare: bool = True,
                    provider: str = "") -> tuple[str, str]:
    """Texte de la boîte modale d'acceptation (heure, tronçon du jeton)."""
    title = "Un utilisateur distant demande à prendre la main"
    if provider == "pinggy":
        lieu = "Le trafic passe par Pinggy (relais tiers public)."
    elif provider == "tunnl":
        lieu = "Le trafic passe par tunnl.gg (relais tiers public)."
    elif provider == "tailscale":
        lieu = "Le trafic passe par Tailscale."
    elif provider == "local":
        lieu = "Le trafic passe par le réseau local (LAN)."
    elif cloudflare:
        lieu = "Le trafic passe par Cloudflare."
    else:
        lieu = "Le trafic passe par le réseau local / Tailscale."
    lines = []
    if when:
        lines.append(f"Heure : {when}")
    if snippet:
        lines.append(f"Jeton : {snippet}")
    lines.append(lieu)
    lines.append(
        "L'identité de l'utilisateur distant n'est pas vérifiée (IP et navigateur ne "
        "prouvent rien). Acceptez seulement si vous attendiez cette demande."
    )
    lines.append("Refus par défaut si vous ne répondez pas dans 45 secondes.")
    return title, "\n".join(lines)


def link_url(base_url: str, token: str) -> str:
    """Lien public complet : base + jeton en paramètre de requête."""
    base = base_url.rstrip("/")
    return f"{base}/?token={token}"


def parse_tunnel_url(text: str) -> str | None:
    """Extrait l'URL `https://<aléatoire>.trycloudflare.com` des logs cloudflared."""
    match = re.search(r"https://[a-z0-9-]+\.trycloudflare\.com", text or "")
    return match.group(0) if match else None


def parse_tailscale_ip(text: str) -> str:
    """Première IPv4 Tailscale valide (100.64.0.0/10), ou chaîne vide."""
    import ipaddress
    for line in (text or "").splitlines():
        value = line.strip()
        try:
            ip = ipaddress.IPv4Address(value)
        except ValueError:
            continue
        if ip in ipaddress.IPv4Network("100.64.0.0/10"):
            return str(ip)
    return ""


def parse_ip_route_src(text: str) -> str:
    """Adresse source `src <ip>` de `ip route get`, ou chaîne vide."""
    match = re.search(r"\bsrc\s+(\d+\.\d+\.\d+\.\d+)\b", text or "")
    return match.group(1) if match else ""


def find_cloudflared(env: dict | None = None, home: Path | None = None) -> str | None:
    """Binaire cloudflared : surcharge, cache local, ~/.local/bin puis PATH."""
    env = os.environ if env is None else env
    explicit = (env.get("CLOUDFLARED_BIN") or "").strip()
    if explicit:
        return explicit if os.path.isfile(explicit) and os.access(explicit, os.X_OK) else None
    home_dir = home if home is not None else Path(env.get("HOME") or "~").expanduser()
    candidates = [
        home_dir / ".cache/opencode/cloudflared-linux-amd64",
        home_dir / ".local/bin/cloudflared",
    ]
    for candidate in candidates:
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return str(candidate)
    for directory in (env.get("PATH") or "/usr/bin:/bin").split(os.pathsep):
        candidate = Path(directory) / "cloudflared"
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return str(candidate)
    return None


PROVIDERS = ("cloudflare", "pinggy", "tunnl", "local", "tailscale")
PROVIDER_LABELS = {
    "cloudflare": "Cloudflare",
    "pinggy": "Pinggy",
    "tunnl": "tunnl.gg",
    "local": "Réseau local (LAN)",
    "tailscale": "Tailscale",
}


def provider_label(provider: str) -> str:
    return PROVIDER_LABELS.get(provider, "relais")


def _scan_https_host(text: str, suffixes: tuple[str, ...]) -> str | None:
    """Hôte `https://…` d'un relais si son domaine figure dans les suffixes."""
    needle = "https://"
    idx = 0
    while True:
        pos = (text or "").find(needle, idx)
        if pos < 0:
            return None
        rest = text[pos + len(needle):]
        host = ""
        for ch in rest:
            if ch.isascii() and (ch.islower() or ch.isdigit() or ch in "-."):
                host += ch
            else:
                break
        host = host.rstrip(".")
        if any(host.endswith(s) and len(host) > len(s) and not host.startswith(".")
               for s in suffixes):
            return f"https://{host}"
        idx = pos + len(needle)


def parse_provider_url(provider: str, line: str) -> str | None:
    """URL publique d'un relais Pinggy/tunnl.gg d'après une ligne de sortie."""
    if provider == "pinggy":
        return _scan_https_host(
            line,
            (".pinggy.link", ".pinggy-free.link", ".pinggy.net", ".pinggy.online"),
        )
    if provider == "tunnl":
        try:
            value = json.loads(line)
        except (ValueError, TypeError):
            value = None
        if (isinstance(value, dict) and value.get("event") == "tunnel"
                and isinstance(value.get("url"), str)):
            found = _scan_https_host(value["url"], (".tunnl.gg",))
            if found:
                return found
        return _scan_https_host(line, (".tunnl.gg",))
    return None


def host_from_url(url: str) -> str:
    """Hôte nu d'une URL http(s), ou chaîne vide."""
    rest = (url or "").strip()
    for prefix in ("https://", "http://"):
        if rest.startswith(prefix):
            rest = rest[len(prefix):]
            break
    else:
        return ""
    return rest.split("/", 1)[0].split(":", 1)[0].strip()


def find_ssh_bin(env: dict | None = None) -> str | None:
    """Binaire ssh pour les relais Pinggy/tunnl.gg (surcharge GREMOTE_SSH_BIN)."""
    env = os.environ if env is None else env
    explicit = (env.get("GREMOTE_SSH_BIN") or "").strip()
    if explicit:
        return explicit if os.path.isfile(explicit) and os.access(explicit, os.X_OK) else None
    for directory in (env.get("PATH") or "/usr/bin:/bin").split(os.pathsep):
        candidate = Path(directory) / "ssh"
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return str(candidate)
    return None


def ssh_known_hosts_path(home: Path | None = None) -> Path:
    env_home = os.environ.get("HOME") or "~"
    base = home if home is not None else Path(env_home).expanduser()
    return base / ".cache/opencode/ssh_known_hosts"


def tunnel_command(provider: str, port: int, cloudflared: str = "",
                   ssh: str = "", known_hosts: Path | None = None) -> list[str]:
    """Commande du relais choisi (mêmes mécanismes que Gshine)."""
    if provider == "cloudflare":
        proto = os.environ.get("GREMOTE_TUNNEL_PROTOCOL") or "http2"
        return [
            cloudflared or "cloudflared", "tunnel", "--no-autoupdate",
            "--metrics", "127.0.0.1:0", "--protocol", proto,
            "--url", f"http://127.0.0.1:{port}",
        ]
    ssh_bin = ssh or "ssh"
    known = known_hosts or ssh_known_hosts_path()
    if provider == "pinggy":
        args = [ssh_bin, "-p", "443", f"-R0:localhost:{port}"]
    elif provider == "tunnl":
        args = [ssh_bin, "-n", "-T", "-R", f"80:localhost:{port}"]
    else:
        raise ValueError(f"relais inconnu : {provider}")
    for option in (
        "StrictHostKeyChecking=accept-new",
        f"UserKnownHostsFile={known}",
        "BatchMode=yes", "ConnectTimeout=15", "ServerAliveInterval=30",
        "ServerAliveCountMax=3", "ExitOnForwardFailure=yes", "LogLevel=ERROR",
    ):
        args.extend(["-o", option])
    if provider == "pinggy":
        args.append("free.pinggy.io")
    else:
        args.extend(["proxy.tunnl.gg", "output=json"])
    return args


def dns_json_has_a(body: str) -> bool:
    """Réponse DoH JSON contient-elle un enregistrement A ?"""
    try:
        value = json.loads(body)
    except (ValueError, TypeError):
        return False
    answers = value.get("Answer") if isinstance(value, dict) else None
    if not isinstance(answers, list):
        return False
    return any(
        isinstance(ans, dict) and ans.get("type") == 1
        and isinstance(ans.get("data"), str) and ans.get("data")
        for ans in answers
    )


def dns_lookup_a(host: str, run=subprocess.run) -> bool | None:
    """Résolution publique par DoH (1.1.1.1) : True/False/None (indéterminé).

    Passe par Cloudflare DoH pour ne pas empoisonner le cache local avec un
    NXDOMAIN pendant la propagation d'un quick tunnel.
    """
    url = ("https://cloudflare-dns.com/dns-query?name="
           + urllib.parse.quote(host) + "&type=A")
    try:
        out = run(
            ["curl", "-sS", "--max-time", "5", "--connect-timeout", "3",
             "-H", "accept: application/dns-json", url],
            capture_output=True, text=True, timeout=7,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    if out.returncode != 0:
        return None
    body = out.stdout or ""
    if dns_json_has_a(body):
        return True
    if '"Status"' in body:
        return False
    return None


def probe_tunnel_ready(base_url: str, token: str, run=subprocess.run,
                       insecure: bool = False) -> bool:
    """Le lien public sert-il bien NOTRE serveur d'assistance avec CE jeton ?

    Vérifie la page d'assistance puis `/api/assistance/status` (GET, ne consomme
    pas le jeton) : un 401 signifie que le jeton n'est pas celui reçu par le
    serveur, donc le lien serait refusé côté utilisateur distant.
    `insecure` accepte le certificat auto-signé des liens directs HTTPS.
    """
    base = base_url.rstrip("/")
    curl = ["curl", "-sS", "--noproxy", "*", "--max-time", "8",
            "--connect-timeout", "5"]
    if insecure:
        curl.append("-k")
    try:
        page = run(curl + ["-f", "-o", "/dev/null", base + "/"],
                   capture_output=True, text=True, timeout=10)
        if page.returncode != 0:
            return False
        url = base + "/api/assistance/status?token=" + urllib.parse.quote(token)
        status = run(curl + ["-w", "\n%{http_code}", url],
                     capture_output=True, text=True, timeout=10)
    except (OSError, subprocess.SubprocessError):
        return False
    if status.returncode != 0:
        return False
    lines = (status.stdout or "").rstrip("\n").rsplit("\n", 1)
    if len(lines) != 2 or lines[1].strip() != "200":
        return False
    try:
        body = json.loads(lines[0])
    except (ValueError, TypeError):
        return False
    return str(body.get("state") or "") in ("waiting", "pending")


def wait_tunnel_ready(base_url: str, token: str, should_stop,
                      progress=None, timeout: float | None = None,
                      dns=dns_lookup_a, probe=probe_tunnel_ready,
                      clock=time.monotonic, sleep=time.sleep) -> bool:
    """Attend que le tunnel soit publié (DNS) puis serve le lien (animation).

    `should_stop` est un callable/Event (`is_set`) ; `progress(message)` est
    appelé quand l'étape change. Retourne True si prêt, False si arrêt/délai.
    """
    if timeout is None:
        try:
            timeout = float(os.environ.get("GREMOTE_TUNNEL_DNS_WAIT_SECS") or 600)
        except ValueError:
            timeout = 600.0
    host = host_from_url(base_url)
    is_ip = bool(re.fullmatch(r"\d+\.\d+\.\d+\.\d+", host)) or host in ("localhost", "")
    started = clock()
    deadline = started + timeout
    last_note = ""

    def stopped() -> bool:
        try:
            return bool(should_stop.is_set() if hasattr(should_stop, "is_set")
                        else should_stop())
        except Exception:
            return True

    while not stopped():
        elapsed = int(clock() - started)
        if clock() >= deadline:
            return False
        if is_ip:
            if probe(base_url, token):
                return True
            note = f"Vérification du lien local… ({elapsed} s)"
        else:
            resolved = dns(host)
            if resolved is False:
                note = (f"Attente de la publication DNS de {host}… ({elapsed} s, "
                        f"max {int(timeout)} s)")
            else:
                if probe(base_url, token):
                    return True
                note = f"Tunnel ouvert, vérification du lien ({elapsed} s)…"
        if note != last_note and progress is not None:
            last_note = note
            try:
                progress(note)
            except Exception:
                pass
        if stopped():
            break
        sleep(0.5)
    return False


def tailscale_address(run=subprocess.run) -> str:
    """Adresse IPv4 Tailscale (100.64.0.0/10) de ce poste, ou chaîne vide."""
    try:
        out = run(["tailscale", "ip", "-4"], capture_output=True, text=True,
                  timeout=3)
        if out.returncode == 0:
            ip = parse_tailscale_ip(out.stdout)
            if ip:
                return ip
    except (OSError, subprocess.SubprocessError):
        pass
    return ""


def lan_address(run=subprocess.run) -> str:
    """Adresse IPv4 du réseau local (route par défaut), ou chaîne vide."""
    try:
        out = run(["ip", "-4", "route", "get", "1.1.1.1"], capture_output=True,
                  text=True, timeout=3)
        if out.returncode == 0:
            ip = parse_ip_route_src(out.stdout)
            if ip:
                return ip
    except (OSError, subprocess.SubprocessError):
        pass
    return ""


def fallback_address(run=subprocess.run) -> str:
    """Adresse de repli : Tailscale, puis LAN, puis boucle locale."""
    return tailscale_address(run) or lan_address(run) or "127.0.0.1"


class AssistanceState:
    """Machine à états logique (miroir de celle de `gremote-streamd`).

    Sert aux tests et de garde-fou côté contrôleur : aucune capture (`capture`)
    n'est autorisée avant `accepted`, et un lien n'est valide qu'une fois.
    """

    def __init__(self, now: float, ttl: float = TTL_SECONDS,
                 consent: float = CONSENT_SECONDS):
        self.phase = "waiting"
        self.started = now
        self.ttl = ttl
        self.consent = consent
        self.deadline = now + ttl
        self.pending_until = 0.0
        self.token_consumed = False
        self.link_dead = False
        self.grant: str | None = None

    @property
    def capture_allowed(self) -> bool:
        return self.phase == "accepted"

    @property
    def link_valid(self) -> bool:
        return not self.link_dead and self.phase in ("waiting", "pending")

    def on_request(self, now: float, token_ok: bool) -> str:
        if not token_ok:
            if self.phase not in TERMINAL_STATES:
                self.phase = "invalid"
            self.link_dead = True
            return "invalid" if token_ok is False and self.phase != "accepted" else self.phase
        if self.phase == "accepted":
            # Jeton déjà consommé : l'ouverture d'un lien consommé est refusée
            # sans toucher à la session active.
            self.link_dead = True
            return "invalid"
        if not self.link_valid:
            self.phase = "invalid"
            return self.phase
        if now >= self.deadline:
            self.phase = "expired"
            self.link_dead = True
            return self.phase
        if self.phase == "waiting":
            self.phase = "pending"
            self.pending_until = now + self.consent
        return self.phase

    def on_decision(self, now: float, accept: bool) -> str:
        self.tick(now)
        if self.phase != "pending":
            return self.phase
        if accept:
            self.phase = "accepted"
            self.token_consumed = True
            self.link_dead = True
            self.grant = secrets.token_urlsafe(16)
        else:
            self.phase = "refused"
            self.link_dead = True
        return self.phase

    def tick(self, now: float) -> str:
        if self.phase in TERMINAL_STATES:
            return self.phase
        if self.phase in ("waiting", "pending"):
            if now >= self.deadline or (
                self.phase == "pending" and now >= self.pending_until
            ):
                self.phase = "expired"
                self.link_dead = True
        elif self.phase == "accepted" and now >= self.deadline:
            self.phase = "ended"
            self.link_dead = True
            self.grant = None
        return self.phase

    def consume_grant(self, grant: str) -> bool:
        if self.phase != "accepted" or not self.grant:
            return False
        if not secrets.compare_digest(self.grant, grant):
            return False
        self.grant = None
        return True

    def on_stop(self) -> str:
        self.phase = "ended"
        self.link_dead = True
        self.grant = None
        return self.phase


class ComboDetector:
    """Détecte Ctrl+Alt+Shift+Fin sur des événements evdev bruts."""

    def __init__(self):
        self.pressed: set[int] = set()

    def feed(self, ev_type: int, code: int, value: int) -> bool:
        if ev_type != 1:  # EV_KEY
            return False
        if value == 0:
            self.pressed.discard(code)
            return False
        if value == 1:
            self.pressed.add(code)
        else:
            return False
        has_ctrl = any(c in self.pressed for c in _CTRLS)
        has_alt = any(c in self.pressed for c in _ALTS)
        has_shift = any(c in self.pressed for c in _SHIFTS)
        return has_ctrl and has_alt and has_shift and KEY_END in self.pressed


def log_event(path: str | Path, event: str, detail: str = "") -> None:
    """Journal local des événements d'assistance, jamais de jeton en clair."""
    try:
        target = Path(path)
        target.parent.mkdir(parents=True, exist_ok=True)
        now = _dt.datetime.now().astimezone().isoformat(timespec="seconds")
        line = f"{now} {event}"
        if detail:
            line += " — " + detail.replace("\n", " ")
        fd = os.open(target, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o600)
        with os.fdopen(fd, "a", encoding="utf-8") as handle:
            handle.write(line + "\n")
    except OSError:
        pass


def default_log_path() -> Path:
    base = Path(os.environ.get("XDG_STATE_HOME") or
                Path.home() / ".local/state")
    return base / "gablue-manager" / "assistance.log"


def default_state_dir() -> Path:
    override = os.environ.get("GREMOTE_STATE_DIR")
    if override:
        return Path(override)
    runtime = os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}"
    return Path(runtime) / "gablue" / "gremote"


def write_state_file(path: Path, pid: int, starttime: int, since: float) -> bool:
    """Écrit le fichier de session `assistance` (format `sessions.py`)."""
    document = {
        "version": 1,
        "kind": sessions.KIND_ASSISTANCE,
        "role": "entrant",
        "pid": pid,
        "pgid": pid,
        "starttime": starttime,
        "since": since,
        "target": "",
    }
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        os.chmod(path.parent, 0o700)
        temporary = path.with_name(path.name + ".tmp")
        temporary.write_text(json.dumps(document), encoding="utf-8")
        os.replace(temporary, path)
        return True
    except OSError:
        return False


def proc_starttime(pid: int) -> tuple[int, int] | None:
    """(pgrp, starttime) de `/proc/<pid>/stat`, ou None."""
    info = sessions._proc_stat(pid)
    if info is None:
        return None
    _state, _ppid, pgrp, starttime = info
    return pgrp, starttime


# ---------------------------------------------------------------------------
# Contrôleur runtime (Qt, processus, tunnel, evdev, notifications)
# ---------------------------------------------------------------------------

def _gremote_path() -> str | None:
    explicit = os.environ.get("GREMOTE_BIN")
    if explicit and os.path.isfile(explicit):
        return explicit
    repo = Path(__file__).resolve().parents[3] / "files/system/all/usr/bin/gremote"
    for candidate in (Path("/usr/bin/gremote"), repo):
        if candidate.is_file():
            return str(candidate)
    return None


def _streamd_path() -> str | None:
    explicit = os.environ.get("GREMOTE_STREAMD_BIN")
    if explicit and os.path.isfile(explicit):
        return explicit
    home = Path.home()
    for candidate in (
        Path("/usr/bin/gremote-streamd"),
        home / ".cache/opencode/cargo-target/release/gremote-streamd",
    ):
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return str(candidate)
    return None


def _free_port(bind_ip: str) -> int:
    env = os.environ.copy()
    for _ in range(10):
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as probe:
            probe.bind((bind_ip, 0))
            port = probe.getsockname()[1]
        if bind_ip == "127.0.0.1":
            return port
        # gremote vérifie que le port est libre sur 127.0.0.1 avant de lancer.
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as loop:
            try:
                loop.bind(("127.0.0.1", port))
            except OSError:
                continue
        return port
    return port


def _descendants(pid: int) -> list[int]:
    """PID descendants d'un processus via `/proc/*/stat`."""
    children: dict[int, list[int]] = {}
    try:
        entries = list(Path("/proc").iterdir())
    except OSError:
        return []
    for entry in entries:
        if not entry.name.isdigit():
            continue
        try:
            stat = (entry / "stat").read_text(encoding="utf-8")
            rest = stat[stat.rindex(")") + 1:].split()
            ppid = int(rest[1])
        except (OSError, ValueError, IndexError):
            continue
        children.setdefault(ppid, []).append(int(entry.name))
    out: list[int] = []
    stack = [pid]
    seen = set()
    while stack:
        current = stack.pop()
        for child in children.get(current, []):
            if child not in seen:
                seen.add(child)
                out.append(child)
                stack.append(child)
    return out


class _Banner:
    """Bandeau toujours-au-dessus en haut de chaque écran, avec bouton Arrêter.

    Wayland interdit à un client de positionner une fenêtre normale : le
    bandeau passe par **layer-shell** (`org.kde.layershell`, `layer-shell-qt`
    présent avec KWin). Une simple fenêtre plein écran s'était révélée
    néfaste : dès qu'elle prenait le focus (clic sur le bandeau), KWin la
    considérait comme fenêtre plein écran active et Plasma activait « Ne pas
    déranger », ce qui masquait les notifications (« notification cachée pour
    ne pas déranger », constaté le 30/12/2026). Une surface layer-shell de la
    taille exacte du bandeau, sans interactivité clavier, ne prend jamais le
    focus et ne bloque que sa propre zone ; le repli sans layer-shell garde
    l'ancienne fenêtre plein écran masquée.
    """

    _QML = """
import QtQuick
import QtQuick.Window
import org.kde.layershell as LS

Window {
    id: win
    visible: false
    width: bannerWidth
    height: 46
    color: "transparent"
    flags: Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint
    property var bannerScreen: null
    property int bannerWidth: 700
    property int bannerMarginLeft: 10
    property string bannerText: ""
    property string bannerColor: "#e01b24"
    LS.Window.layer: LS.Window.LayerOverlay
    LS.Window.anchors: LS.Window.AnchorTop | LS.Window.AnchorLeft
    LS.Window.margins: Qt.margins(bannerMarginLeft, 12, 0, 0)
    LS.Window.exclusionZone: 0
    LS.Window.keyboardInteractivity: LS.Window.KeyboardInteractivityNone
    LS.Window.activateOnShow: false
    LS.Window.scope: "gablue-assistance"
    LS.Window.screen: bannerScreen
    Rectangle {
        anchors.fill: parent
        radius: 8
        color: win.bannerColor
        Text {
            anchors.left: parent.left
            anchors.leftMargin: 14
            anchors.right: button.left
            anchors.rightMargin: 10
            anchors.verticalCenter: parent.verticalCenter
            text: win.bannerText
            color: "#ffffff"
            font.bold: true
            font.pixelSize: 15
            elide: Text.ElideRight
        }
        Rectangle {
            id: button
            anchors.right: parent.right
            anchors.rightMargin: 10
            anchors.verticalCenter: parent.verticalCenter
            width: 84
            height: 30
            radius: 6
            color: "#ffffff"
            Text {
                anchors.centerIn: parent
                text: "Arrêter"
                color: "#1a1a1a"
                font.bold: true
                font.pixelSize: 13
            }
            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: assistBanner.stop()
            }
        }
    }
    Component.onCompleted: win.visible = true
}
"""

    @staticmethod
    def _create_layer_shell(app, text: str, stop_callback, color: str):
        from PySide6.QtCore import QObject, QUrl, Slot
        from PySide6.QtGui import QGuiApplication
        from PySide6.QtQml import QQmlApplicationEngine, QQmlComponent

        class _Bridge(QObject):
            @Slot()
            def stop(self):
                stop_callback()

        banners = []
        try:
            engine = QQmlApplicationEngine(app)
            bridge = _Bridge()
            engine._assist_bridge = bridge  # garde la référence Python
            engine.rootContext().setContextProperty("assistBanner", bridge)
            component = QQmlComponent(engine)
            component.setData(_Banner._QML.encode("utf-8"), QUrl("qrc:/assist-banner.qml"))
            engine._assist_component = component  # le composant doit vivre
            if component.status() != QQmlComponent.Status.Ready:
                return []
            for screen in QGuiApplication.screens():
                width = min(760, max(360, screen.geometry().width() - 40))
                window = component.createWithInitialProperties({
                    "bannerScreen": screen,
                    "bannerWidth": width,
                    "bannerMarginLeft": max(0, (screen.geometry().width() - width) // 2),
                    "bannerText": text,
                    "bannerColor": color,
                })
                if window is None:
                    for created in banners:
                        created.close()
                    return []
                window.setVisible(True)
                banners.append(window)
            kept = getattr(app, "_assist_banner_engines", None)
            if kept is None:
                kept = []
                app._assist_banner_engines = kept
            kept.append(engine)
            return banners
        except Exception:
            for created in banners:
                try:
                    created.close()
                except Exception:
                    pass
            return []

    @staticmethod
    def _create_widgets(app, text: str, stop_callback, color: str = "#e01b24"):
        """Repli si layer-shell/QML manque : fenêtre plein écran masquée."""
        from PySide6.QtCore import Qt, QTimer
        from PySide6.QtGui import QGuiApplication, QRegion
        from PySide6.QtWidgets import QHBoxLayout, QLabel, QPushButton, QVBoxLayout, QWidget

        banners = []
        for screen in QGuiApplication.screens():
            widget = QWidget(
                None,
                Qt.WindowStaysOnTopHint | Qt.FramelessWindowHint | Qt.Tool
                | Qt.WindowDoesNotAcceptFocus,
            )
            widget.setAttribute(Qt.WA_TranslucentBackground, True)
            widget.setAttribute(Qt.WA_ShowWithoutActivating, True)
            try:
                widget.setScreen(screen)
            except Exception:
                pass
            outer = QVBoxLayout(widget)
            outer.setContentsMargins(0, 12, 0, 0)
            outer.setSpacing(0)
            bar = QWidget(widget)
            bar.setObjectName("assistBanner")
            bar.setStyleSheet(f"#assistBanner {{ background:{color}; border-radius:8px; }}")
            layout = QHBoxLayout(bar)
            layout.setContentsMargins(14, 8, 10, 8)
            label = QLabel(text, bar)
            label.setStyleSheet("color:#fff; font-weight:700;")
            button = QPushButton("Arrêter", bar)
            button.setStyleSheet(
                "background:#fff; color:#1a1a1a; border:0; border-radius:6px;"
                "padding:5px 12px; font-weight:700;"
            )
            button.clicked.connect(stop_callback)
            layout.addWidget(label)
            layout.addStretch(1)
            layout.addWidget(button)
            geom = screen.geometry()
            width = min(760, max(360, geom.width() - 40))
            bar.setFixedSize(width, 46)
            outer.addWidget(bar, 0, Qt.AlignHCenter)
            outer.addStretch(1)

            def apply_mask(w=widget, b=bar):
                try:
                    w.setMask(QRegion(b.geometry()))
                except Exception:
                    pass

            widget.showFullScreen()
            QTimer.singleShot(0, apply_mask)
            QTimer.singleShot(150, apply_mask)
            widget._assist_bar = bar  # garde la référence pour les tests
            banners.append(widget)
        return banners

    @staticmethod
    def create(app, text: str, stop_callback, color: str = "#e01b24"):
        banners = _Banner._create_layer_shell(app, text, stop_callback, color)
        if banners:
            return banners
        return _Banner._create_widgets(app, text, stop_callback, color)


class _ConsentOverlay:
    """Boîte modale plein écran sur chaque sortie (Accepter / Refuser)."""

    @staticmethod
    def create(app, title: str, body: str, accept_callback, refuse_callback):
        from PySide6.QtCore import Qt
        from PySide6.QtGui import QGuiApplication
        from PySide6.QtWidgets import QLabel, QPushButton, QVBoxLayout, QWidget

        class _Overlay(QWidget):
            def __init__(self, refuse_cb):
                super().__init__(None, Qt.WindowStaysOnTopHint | Qt.FramelessWindowHint | Qt.Tool)
                self._refuse_cb = refuse_cb

            def keyPressEvent(self, event):
                if event.key() in (Qt.Key_Escape, Qt.Key_Return, Qt.Key_Enter):
                    self._refuse_cb()
                    event.accept()
                    return
                super().keyPressEvent(event)

        overlays = []
        for index, screen in enumerate(QGuiApplication.screens()):
            widget = _Overlay(refuse_callback)
            widget.setStyleSheet("background:rgba(8,10,16,235); color:#fff;")
            outer = QVBoxLayout(widget)
            outer.setContentsMargins(60, 60, 60, 60)
            outer.addStretch(1)
            title_label = QLabel(title, widget)
            title_label.setStyleSheet("font-size:22px; font-weight:800; color:#fff;")
            title_label.setAlignment(Qt.AlignCenter)
            outer.addWidget(title_label)
            body_label = QLabel(body, widget)
            body_label.setStyleSheet("font-size:15px; color:#e8edf5;")
            body_label.setWordWrap(True)
            body_label.setAlignment(Qt.AlignCenter)
            outer.addWidget(body_label)
            row = QVBoxLayout()
            accept = QPushButton("Accepter", widget)
            accept.setStyleSheet(
                "background:#2ec27e; color:#fff; border:0; border-radius:8px;"
                "padding:10px 22px; font-size:16px; font-weight:700;"
            )
            refuse = QPushButton("Refuser (par défaut)", widget)
            refuse.setStyleSheet(
                "background:#e01b24; color:#fff; border:0; border-radius:8px;"
                "padding:10px 22px; font-size:16px; font-weight:700;"
            )
            accept.clicked.connect(accept_callback)
            refuse.clicked.connect(refuse_callback)
            row.addWidget(accept, 0, Qt.AlignCenter)
            row.addWidget(refuse, 0, Qt.AlignCenter)
            outer.addLayout(row)
            outer.addStretch(1)
            refuse.setDefault(True)
            refuse.setAutoDefault(True)
            accept.setAutoDefault(False)
            if index > 0:
                body_label.setText(body + "\n(Répondre sur l'écran principal)")
                accept.hide()
                refuse.hide()
            else:
                refuse.setFocus(Qt.OtherFocusReason)
            widget.showFullScreen()
            widget.raise_()
            overlays.append(widget)
        return overlays


class _BusyBar:
    """Barre d'activité animée (démarrage tunnel / attente DNS)."""

    @staticmethod
    def create(parent):
        from PySide6.QtCore import QTimer, Qt
        from PySide6.QtGui import QColor, QPainter
        from PySide6.QtWidgets import QWidget

        class _Bar(QWidget):
            def __init__(self):
                super().__init__(parent)
                self.setFixedHeight(10)
                self._phase = 0
                self._active = False
                self._timer = QTimer(self)
                self._timer.setInterval(30)
                self._timer.timeout.connect(self._tick)

            def set_active(self, active: bool) -> None:
                self._active = active
                if active:
                    if not self._timer.isActive():
                        self._timer.start()
                else:
                    self._timer.stop()
                self.update()

            def _tick(self) -> None:
                span = max(1, self.width() + 160)
                self._phase = (self._phase + 12) % span
                self.update()

            def paintEvent(self, _event) -> None:
                painter = QPainter(self)
                painter.setRenderHint(QPainter.Antialiasing)
                painter.setPen(Qt.NoPen)
                painter.setBrush(QColor("#263044"))
                painter.drawRoundedRect(self.rect(), 5, 5)
                if not self._active:
                    return
                width = max(60, self.width() // 4)
                span = max(1, self.width() + width)
                pos = (self._phase * span // max(1, self.width() + 160)) - width
                painter.setBrush(QColor("#5b8def"))
                painter.drawRoundedRect(int(pos), 0, width, self.height(), 5, 5)

        return _Bar()


class AssistanceApp:
    """Contrôleur d'une session d'assistance (un seul processus, mode bureau)."""

    def __init__(self, app):
        self.app = app
        self.log_path = default_log_path()
        self.state_file: Path | None = None
        self.server: subprocess.Popen | None = None
        self.tunnel: subprocess.Popen | None = None
        self.port = 0
        self.bind_ip = "127.0.0.1"
        self.base_url = ""
        self.link = ""
        self.link_token = ""
        self.admin_token = ""
        self.cloudflare = False
        self.peer_consent = ""
        self.pending_seen = False
        self.accepted_seen = False
        self.finished = False
        self.cleaning = False
        self.stop_requested = threading.Event()
        self.combo_hit = threading.Event()
        self.notify_stop = threading.Event()
        self.notify_lock = threading.Lock()
        self.notify_procs: list[subprocess.Popen] = []
        self.notify_ids: list[str] = []
        self.server_tail: list[str] = []
        self.ready_info: dict | None = None
        self.ready_event = threading.Event()
        self.panel = None
        self.panel_link_row = None
        self.panel_note = None
        self.panel_busy = None
        self.panel_provider_buttons: dict = {}
        self.panel_sound = None
        self.share_audio = False
        self.overlays: list = []
        self.banners: list = []
        self.consent_deadline = 0.0
        self.pending_finish_at = 0.0
        self.admin_http = ""
        self.state_machine = AssistanceState(time.time())
        # Démarrage asynchrone : la fenêtre est visible tout de suite avec une
        # animation pendant l'ouverture du tunnel et l'attente DNS.
        self.provider = ""
        self.phase = "idle"            # idle | choice | starting | ready | error
        self.startup_message = "Préparation…"
        self.startup_error = ""
        self._ui_lock = threading.Lock()
        self._ui_last: tuple | None = None
        self._ui_ready_applied = False
        self._startup_gen = 0
        self.cancel_startup = threading.Event()
        self._proc_lock = threading.Lock()
        self._startup_lock = threading.Lock()

    # -- état partagé avec la boucle graphique (thread startup) -------------
    def _set_ui(self, **values) -> None:
        with self._ui_lock:
            for key, value in values.items():
                setattr(self, key, value)

    def _set_startup_message(self, message: str) -> None:
        self._set_ui(startup_message=message)

    # -- journalisation (jamais de jeton complet) ---------------------------
    def log(self, event: str, detail: str = "") -> None:
        log_event(self.log_path, event, detail)
        safe = detail
        journal.log(f"assistance: {event}" + (f" ({safe})" if safe else ""),
                    journal.PRIORITY_INFO)

    def notify(self, title: str, body: str, critical: bool = False,
               action_stop: bool = False) -> None:
        if self.cleaning or self.finished:
            return
        args = [
            "notify-send",
            "--app-name=Gablue Manager",
            "--icon=gablue-remote",
            "--urgency=" + ("critical" if critical else "normal"),
            "--hint=int:transient:1",
        ]
        if critical:
            args.append("--hint=string:sound-name:message-new-instant")
        if action_stop:
            args.extend(["--wait", "--action=stop=Arrêter"])
        else:
            args.append("--print-id")
        args.extend([title, body])

        def run() -> None:
            proc = None
            try:
                proc = subprocess.Popen(
                    args, stdin=subprocess.DEVNULL,
                    stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
                )
                with self.notify_lock:
                    if self.cleaning:
                        proc.terminate()
                    else:
                        self.notify_procs.append(proc)
                if action_stop:
                    out, _ = proc.communicate(timeout=TTL_SECONDS)
                    if (out or "").strip() == "stop":
                        self.notify_stop.set()
                else:
                    out, _ = proc.communicate(timeout=5)
                    ident = (out or "").strip()
                    if ident.isdigit():
                        with self.notify_lock:
                            if not self.cleaning:
                                self.notify_ids.append(ident)
            except (OSError, subprocess.SubprocessError):
                pass
            finally:
                if proc is not None:
                    with self.notify_lock:
                        if proc in self.notify_procs:
                            self.notify_procs.remove(proc)
        threading.Thread(target=run, daemon=True, name="assist-notify").start()

    def _notify_end(self, title: str, body: str) -> None:
        """Notification de fin : détachée, jamais tuée par `_finish`.

        `notify()` vérifie `cleaning` et ses processus sont arrêtés par
        `_stop_notifications()` ; une notification de fin lancée juste avant
        `_finish` pouvait donc disparaître sans jamais s'afficher.
        """
        args = [
            "notify-send", "--app-name=Gablue Manager",
            "--icon=gablue-remote", "--urgency=normal",
            "--expire-time=10000", title, body,
        ]
        try:
            # Synchrone : la notification est émise sur D-Bus avant la sortie
            # du processus ; non transitoire (visible et gardée dans
            # l'historique KDE), expiration normale 10 s.
            subprocess.run(
                args, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL, timeout=3,
            )
        except (OSError, subprocess.SubprocessError):
            pass

    def _remote_closed(self) -> bool:
        """Le journal du serveur signale-t-il la fermeture du navigateur ?"""
        joined = "\n".join(list(self.server_tail[-30:])).lower()
        return "déconnecté" in joined or "deconnecte" in joined

    def _stop_notifications(self) -> None:
        """Termine les `notify-send` en attente (aucun orphelin)."""
        with self.notify_lock:
            procs = list(self.notify_procs)
            self.notify_procs.clear()
        for proc in procs:
            try:
                proc.terminate()
                proc.wait(timeout=1)
            except (OSError, subprocess.SubprocessError):
                try:
                    proc.kill()
                except OSError:
                    pass

    def _close_notifications(self) -> None:
        """Ferme dans le serveur de notifications les notifications émises.

        KDE garde les notifications urgentes affichées/historisées même après
        la fin du processus émetteur ; on demande explicitement leur fermeture
        via CloseNotification (id récupéré par `notify-send --print-id`).
        """
        with self.notify_lock:
            ids = list(self.notify_ids)
            self.notify_ids.clear()
        for ident in ids:
            for argv in (
                ["busctl", "--user", "call", "org.freedesktop.Notifications",
                 "/org/freedesktop/Notifications",
                 "org.freedesktop.Notifications", "CloseNotification",
                 "u", ident],
                ["gdbus", "call", "--session",
                 "--dest", "org.freedesktop.Notifications",
                 "--object-path", "/org/freedesktop/Notifications",
                 "--method", "org.freedesktop.Notifications.CloseNotification",
                 ident],
            ):
                try:
                    done = subprocess.run(
                        argv, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL, timeout=1,
                    )
                    if done.returncode == 0:
                        break
                except (OSError, subprocess.SubprocessError):
                    continue

    # -- démarrage du serveur / tunnel --------------------------------------
    def _launch_server(self, bind_ip: str, stop_evt: threading.Event | None = None,
                       tls: bool = False) -> int:
        self.bind_ip = bind_ip
        gremote = _gremote_path()
        streamd = _streamd_path()
        if not gremote:
            raise RuntimeError("gremote introuvable sur ce poste")
        if not streamd:
            raise RuntimeError("gremote-streamd introuvable sur ce poste")
        port = _free_port(bind_ip)
        env = dict(os.environ)
        env.update({
            "GREMOTE_STREAMD_BIN": streamd,
            "GREMOTE_ASSISTANCE_ADMIN": self.admin_token,
            "GREMOTE_ASSISTANCE_BIND": bind_ip,
            "GREMOTE_STREAM_REMOTE_PORT": str(port),
            "GREMOTE_ASSISTANCE_CONSENT_SECS": str(CONSENT_SECONDS),
            "GREMOTE_ASSISTANCE_TTL_SECS": str(TTL_SECONDS),
        })
        if tls:
            env["GREMOTE_ASSISTANCE_TLS"] = "1"
        else:
            env.pop("GREMOTE_ASSISTANCE_TLS", None)
        env.setdefault("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")
        with self._ui_lock:
            self.server_tail = []
            self.ready_event.clear()
            self.ready_info = None
        serve_args = ["/usr/bin/bash", gremote, "--serve", "--assistance"]
        if not self.share_audio:
            serve_args.append("--no-audio")
        proc = subprocess.Popen(
            serve_args,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, text=True, bufsize=1, env=env,
            start_new_session=True,
        )
        with self._proc_lock:
            self.server = proc
        assert proc.stdin is not None and proc.stdout is not None
        try:
            proc.stdin.write(self.link_token + "\n")
            proc.stdin.flush()
            proc.stdin.close()
        except OSError:
            pass
        reader = threading.Thread(target=self._read_server, args=(proc,), daemon=True,
                                  name="assist-server-read")
        reader.start()
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            if stop_evt is not None and stop_evt.is_set():
                raise RuntimeError("démarrage annulé")
            if self.ready_event.is_set():
                break
            if proc.poll() is not None:
                with self._ui_lock:
                    tail = list(self.server_tail[-4:])
                raise RuntimeError("serveur d'assistance arrêté : " + " | ".join(tail))
            self.ready_event.wait(0.05)
        if not self.ready_event.is_set() or not self.ready_info:
            raise RuntimeError("serveur d'assistance sans réponse (délais)")
        self.port = int(self.ready_info.get("port") or port)
        self.admin_http = f"http://{bind_ip}:{self.port}"
        return self.port

    def _read_server(self, proc: subprocess.Popen) -> None:
        if proc.stdout is None:
            return
        for raw in proc.stdout:
            line = raw.rstrip("\n")
            if line.startswith("GREMOTE-STREAM-READY"):
                parts = line.split()
                info = {"line": line}
                if len(parts) >= 2 and parts[1].isdigit():
                    info["port"] = int(parts[1])
                if len(parts) >= 3:
                    info["kind"] = parts[2]
                if len(parts) >= 4 and "x" in parts[3]:
                    try:
                        info["width"], info["height"] = (int(v) for v in parts[3].split("x", 1))
                    except ValueError:
                        pass
                if self.server is proc:
                    self.ready_info = info
                    self.ready_event.set()
            elif self.server is proc:
                self.server_tail.append(line)
                if len(self.server_tail) > 80:
                    self.server_tail = self.server_tail[-80:]

    def _start_tunnel(self, provider: str, port: int, stop_evt: threading.Event) -> str:
        cloudflared = find_cloudflared() if provider == "cloudflare" else ""
        ssh_bin = find_ssh_bin() if provider in ("pinggy", "tunnl") else ""
        if provider == "cloudflare" and not cloudflared:
            raise RuntimeError("cloudflared introuvable sur ce poste")
        if provider in ("pinggy", "tunnl") and not ssh_bin:
            raise RuntimeError("ssh introuvable sur ce poste")
        known = ssh_known_hosts_path()
        if provider in ("pinggy", "tunnl"):
            known.parent.mkdir(parents=True, exist_ok=True)
        argv = tunnel_command(provider, port, cloudflared or "", ssh_bin or "", known)
        proc = subprocess.Popen(
            argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, text=True, bufsize=1,
            start_new_session=True,
        )
        with self._proc_lock:
            self.tunnel = proc
        found = threading.Event()
        result: dict[str, str] = {}
        tail: list[str] = []

        def read() -> None:
            if proc.stdout is None:
                return
            for raw in proc.stdout:
                line = raw.rstrip("\n")
                tail.append(line)
                if len(tail) > 20:
                    del tail[0]
                url = (parse_tunnel_url(line) if provider == "cloudflare"
                       else parse_provider_url(provider, line))
                if url and "url" not in result:
                    result["url"] = url
                    found.set()
        threading.Thread(target=read, daemon=True, name="assist-tunnel-read").start()
        try:
            wait_secs = float(os.environ.get("GREMOTE_TUNNEL_URL_WAIT_SECS") or 45)
        except ValueError:
            wait_secs = 45.0
        deadline = time.monotonic() + wait_secs
        while time.monotonic() < deadline:
            if stop_evt.is_set():
                raise RuntimeError("démarrage annulé")
            if found.is_set():
                return result["url"]
            if proc.poll() is not None:
                break
            found.wait(0.1)
        detail = " | ".join(tail[-4:])
        raise RuntimeError(
            f"tunnel {provider_label(provider)} sans URL"
            + (f" : {detail}" if detail else " (délai dépassé)")
        )

    def _signal_group(self, proc: subprocess.Popen, sig: int) -> None:
        try:
            os.killpg(proc.pid, sig)
        except OSError:
            try:
                proc.send_signal(sig)
            except OSError:
                pass

    def _stop_tunnel(self) -> None:
        with self._proc_lock:
            proc = self.tunnel
            self.tunnel = None
        if proc is None:
            return
        try:
            self._signal_group(proc, signal.SIGTERM)
            proc.wait(timeout=3)
        except (OSError, subprocess.SubprocessError):
            try:
                self._signal_group(proc, signal.SIGKILL)
                proc.wait(timeout=2)
            except (OSError, subprocess.SubprocessError):
                pass

    def _stop_server(self) -> None:
        with self._proc_lock:
            proc = self.server
            self.server = None
        if proc is None:
            return
        kids = _descendants(proc.pid)
        try:
            self._signal_group(proc, signal.SIGTERM)
            proc.wait(timeout=3)
        except (OSError, subprocess.SubprocessError):
            pass
        for pid in kids + _descendants(proc.pid):
            try:
                os.kill(pid, signal.SIGKILL)
            except OSError:
                pass
        if proc.poll() is None:
            try:
                self._signal_group(proc, signal.SIGKILL)
                proc.wait(timeout=2)
            except (OSError, subprocess.SubprocessError):
                pass

    # -- cycle de vie -------------------------------------------------------
    def start(self, provider: str | None = None) -> bool:
        if not self.app:
            raise RuntimeError("mode assistance : affichage requis")
        self.link_token = secrets.token_urlsafe(24)
        self.admin_token = secrets.token_urlsafe(24)
        self._build_panel()
        self._start_evdev()
        self._timer()
        if provider is None:
            # Aucun relais par défaut : l'utilisateur clique le sien (Cloudflare
            # a souvent un DNS lent à se publier).
            self._set_ui(
                phase="choice",
                startup_error="",
                startup_message="Choisissez un relais ci-dessous pour démarrer "
                                "l'assistance.",
            )
            return True
        if provider not in PROVIDERS:
            provider = "cloudflare"
        self._begin_provider(provider)
        return True

    def _begin_provider(self, provider: str) -> None:
        """Relance serveur + relais dans un thread ; la fenêtre reste animée."""
        self._startup_gen += 1
        gen = self._startup_gen
        stop_evt = threading.Event()
        self.cancel_startup.set()
        self.cancel_startup = stop_evt
        self.provider = provider
        self._ui_ready_applied = False
        self.pending_seen = False
        self.accepted_seen = False
        self.pending_finish_at = 0.0
        self._close_overlays()
        self._close_banners()
        self._set_ui(
            phase="starting",
            startup_error="",
            startup_message=f"Démarrage du relais {provider_label(provider)}…",
        )
        threading.Thread(
            target=self._startup_worker, args=(gen, provider, stop_evt),
            daemon=True, name="assist-startup",
        ).start()

    def _startup_worker(self, gen: int, provider: str, stop_evt: threading.Event) -> None:
        # Un seul démarrage à la fois : un relais précédent est arrêté et son
        # processus nettoyé avant d'en lancer un autre.
        with self._startup_lock:
            self._startup_worker_locked(gen, provider, stop_evt)

    def _startup_worker_locked(self, gen: int, provider: str,
                               stop_evt: threading.Event) -> None:
        def current() -> bool:
            return (not stop_evt.is_set() and gen == self._startup_gen
                    and not self.finished and not self.cleaning)

        try:
            self._stop_tunnel()
            self._stop_server()
            if not current():
                return
            if provider == "cloudflare":
                if not find_cloudflared():
                    raise RuntimeError("cloudflared introuvable sur ce poste")
                bind = "127.0.0.1"
            elif provider in ("pinggy", "tunnl"):
                if not find_ssh_bin():
                    raise RuntimeError("ssh introuvable sur ce poste")
                bind = "127.0.0.1"
            elif provider == "tailscale":
                bind = tailscale_address()
                if not bind:
                    raise RuntimeError("adresse Tailscale introuvable sur ce poste")
            else:
                bind = lan_address()
                if not bind or bind == "127.0.0.1":
                    raise RuntimeError("adresse réseau local introuvable sur ce poste")
            self._set_startup_message(f"Démarrage du serveur local ({provider_label(provider)})…")
            direct = provider in ("local", "tailscale")
            port = self._launch_server(bind, stop_evt, tls=direct)
            if not current():
                return
            self.cloudflare = provider == "cloudflare"
            if direct:
                # WebCodecs (VideoDecoder) exige un contexte sécurisé : HTTPS,
                # même auto-signé, sinon Zen/Firefox et Chromium le masquent.
                base = f"https://{bind}:{port}"
                self._set_ui(base_url=base)
            else:
                self._set_startup_message(
                    f"Ouverture du tunnel {provider_label(provider)}…"
                )
                base = self._start_tunnel(provider, port, stop_evt)
                if not current():
                    return
                self._set_ui(base_url=base)
            host = host_from_url(base)
            self._set_startup_message(
                f"Attente de la publication DNS de {host or base}…"
            )
            probe = (
                (lambda b, t: probe_tunnel_ready(b, t, insecure=True))
                if direct else probe_tunnel_ready
            )
            ok = wait_tunnel_ready(
                base, self.link_token, stop_evt,
                progress=self._set_startup_message, probe=probe,
            )
            if not current():
                return
            if not ok:
                raise RuntimeError(
                    "tunnel non publié (DNS) ou lien injoignable dans le délai "
                    "— choisissez un autre relais"
                )
            self.link = link_url(base, self.link_token)
            self._set_ui(
                base_url=base, provider=provider,
                phase="ready",
                startup_error="",
                startup_message="Lien prêt — en attente d'un utilisateur distant.",
            )
        except Exception as exc:
            if not current():
                return
            self.log("echec_demarrage", f"{provider_label(provider)} : {str(exc)[:180]}")
            self._stop_tunnel()
            self._stop_server()
            self._set_ui(
                phase="error",
                startup_error=str(exc),
                startup_message=f"Relais {provider_label(provider)} indisponible",
                provider=provider,
            )
        finally:
            # Annulation pendant le démarrage (fermeture de la fenêtre ou
            # changement de relais) : tuer le serveur/tunnel déjà lancés par
            # ce thread, même si `_finish` est passé avant leur création.
            if not current():
                self._stop_tunnel()
                self._stop_server()

    def _on_link_ready(self) -> None:
        self.state_machine = AssistanceState(time.time())
        # État partagé tray/Manager (kind assistance) si chef de groupe.
        pie = proc_starttime(os.getpid())
        if pie is not None and pie[0] == os.getpid():
            path = default_state_dir() / f"assistance-{os.getpid()}.json"
            if write_state_file(path, os.getpid(), pie[1], time.time()):
                self.state_file = path
        self.log(
            "session_prete",
            ("tunnel Cloudflare" if self.cloudflare
             else f"tunnel {provider_label(self.provider)}"
             if self.provider not in ("local", "tailscale")
             else f"lien {provider_label(self.provider)}"),
        )

    def _toggle_audio(self, checked: bool) -> None:
        if self.finished or self.cleaning or self.accepted_seen:
            self.panel_sound.setChecked(self.share_audio)
            return
        self.share_audio = bool(checked)
        self.log("son", "partagé" if self.share_audio else "coupé")
        if self.phase in ("starting", "ready", "error") and self.provider:
            self._begin_provider(self.provider)

    def _choose_provider(self, provider: str) -> None:
        if self.accepted_seen or self.finished or self.cleaning:
            return
        if provider == self.provider and self.phase in ("starting", "ready"):
            return
        self.log("relais_choisi", provider)
        self._begin_provider(provider)

    def _build_panel(self) -> None:
        from PySide6.QtCore import Qt
        from PySide6.QtWidgets import (
            QCheckBox, QHBoxLayout, QLabel, QLineEdit, QPushButton, QVBoxLayout,
            QWidget,
        )

        class _Panel(QWidget):
            def __init__(self, stop_cb):
                super().__init__(None, Qt.WindowStaysOnTopHint)
                self._stop_cb = stop_cb

            def closeEvent(self, event):
                self._stop_cb()
                event.ignore()

        panel = _Panel(self.stop)
        panel.setWindowTitle("Assistance à distance — Gablue Manager")
        panel.setStyleSheet("background:#121722; color:#e8edf5;")
        layout = QVBoxLayout(panel)
        layout.setContentsMargins(18, 14, 18, 14)
        title = QLabel("Assistance à distance", panel)
        title.setStyleSheet("font-size:17px; font-weight:700; color:#e8edf5;")
        layout.addWidget(title)
        note = QLabel("Aucun accès sans votre acceptation.", panel)
        note.setWordWrap(True)
        note.setStyleSheet("color:#9aa7bd;")
        layout.addWidget(note)
        status = QLabel("Choisissez un relais.", panel)
        status.setStyleSheet("color:#9aa7bd;")
        layout.addWidget(status)
        busy = _BusyBar.create(panel)
        busy.set_active(True)
        layout.addWidget(busy)
        sound = QCheckBox("Partager le son du poste", panel)
        sound.setChecked(self.share_audio)
        sound.setToolTip(
            "Coché : le son du poste est envoyé à l'utilisateur distant. "
            "Modifier après le démarrage relance le partage avec un nouveau lien."
        )
        sound.toggled.connect(self._toggle_audio)
        layout.addWidget(sound)
        providers_row = QHBoxLayout()
        providers_label = QLabel("Relais :", panel)
        providers_label.setStyleSheet("color:#9aa7bd;")
        providers_row.addWidget(providers_label)
        for provider in PROVIDERS:
            button = QPushButton(provider_label(provider), panel)
            button.setToolTip(
                "Relais tiers public (le trafic passe par ce service)"
                if provider in ("pinggy", "tunnl")
                else ("Quick tunnel Cloudflare" if provider == "cloudflare"
                      else "Adresse Tailscale ou LAN de ce poste")
            )
            button.clicked.connect(lambda _=False, p=provider: self._choose_provider(p))
            providers_row.addWidget(button)
            self.panel_provider_buttons[provider] = button
        providers_row.addStretch(1)
        layout.addLayout(providers_row)
        link_row_widget = QWidget(panel)
        row = QHBoxLayout(link_row_widget)
        row.setContentsMargins(0, 0, 0, 0)
        field = QLineEdit("", link_row_widget)
        field.setReadOnly(True)
        field.setStyleSheet(
            "background:#0b0e14; color:#e8edf5; border:1px solid #263044;"
            "border-radius:6px; padding:6px;"
        )
        row.addWidget(field, 1)
        copy = QPushButton("Copier le lien d'assistance", link_row_widget)
        copy.setStyleSheet(
            "background:#5b8def; color:#fff; border:0; border-radius:6px;"
            "padding:7px 12px; font-weight:700;"
        )
        copy.clicked.connect(self._copy_link)
        row.addWidget(copy)
        link_row_widget.setVisible(False)
        layout.addWidget(link_row_widget)
        stop = QPushButton("Arrêter l'assistance", panel)
        stop.setStyleSheet(
            "background:#e01b24; color:#fff; border:0; border-radius:6px;"
            "padding:7px 12px; font-weight:700;"
        )
        stop.clicked.connect(self.stop)
        layout.addWidget(stop, 0, Qt.AlignRight)
        self.panel = panel
        self.panel_status = status
        self.panel_field = field
        self.panel_note = note
        self.panel_busy = busy
        self.panel_link_row = link_row_widget
        self.panel_sound = sound
        panel.show()

    def _apply_ui(self) -> None:
        """Reporte l'état du thread de démarrage sur la fenêtre (animée)."""
        if self.panel is None:
            return
        with self._ui_lock:
            phase = self.phase
            message = self.startup_message
            error = self.startup_error
            provider = self.provider
        key = (phase, message, error, provider)
        if key == self._ui_last:
            return
        self._ui_last = key
        busy = phase == "starting"
        if phase == "choice":
            self.panel_note.setText(
                "Aucun accès sans votre acceptation. Relais tiers = trafic "
                "via un service public ; Réseau local et Tailscale restent privés."
            )
        if self.panel_busy is not None:
            self.panel_busy.set_active(busy)
            self.panel_busy.setVisible(busy)
        self.panel_link_row.setVisible(phase == "ready")
        for name, button in self.panel_provider_buttons.items():
            button.setEnabled(phase != "ready" or not self.accepted_seen)
            active = name == provider
            button.setStyleSheet(
                "background:#5b8def; color:#fff; border:0; border-radius:6px;"
                "padding:5px 10px; font-weight:700;" if active else
                "background:#171d2b; color:#c9d4e6; border:1px solid #263044;"
                "border-radius:6px; padding:5px 10px;"
            )
        if phase == "choice":
            self.panel_status.setStyleSheet("color:#e8edf5;")
            self.panel_status.setText("Choisissez un relais :")
        elif phase == "starting":
            self.panel_status.setStyleSheet("color:#9aa7bd;")
            self.panel_status.setText(message)
        elif phase == "error":
            self.panel_status.setStyleSheet("color:#f6a5a5;")
            self.panel_status.setText(
                message + (f" : {error}" if error else "")
                + " — choisissez un autre relais."
            )
        elif phase == "ready":
            self.panel_field.setText(self.link)
            if not self._ui_ready_applied:
                self._ui_ready_applied = True
                if self.provider == "cloudflare":
                    trafic = "Trafic via Cloudflare."
                elif self.provider == "local":
                    trafic = ("Trafic via le réseau local (LAN). Certificat "
                              "auto-signé : accepter l'avertissement dans le navigateur.")
                elif self.provider == "tailscale":
                    trafic = ("Trafic via Tailscale. Certificat auto-signé : "
                              "accepter l'avertissement dans le navigateur.")
                else:
                    trafic = (f"Trafic via {provider_label(self.provider)} "
                              "(relais tiers public).")
                self.panel_note.setText(
                    "Envoyez ce lien à l'utilisateur distant ; vous accepterez "
                    "sa demande ici. " + trafic
                )
                self._on_link_ready()
            if not self.pending_seen and not self.accepted_seen:
                self.panel_status.setStyleSheet("color:#9aa7bd;")
                self.panel_status.setText(message)

    def _copy_link(self) -> None:
        if self.phase != "ready" or not self.link:
            return
        try:
            from PySide6.QtWidgets import QApplication
            QApplication.clipboard().setText(self.link)
            self.panel_status.setText("Lien copié dans le presse-papiers.")
            self.log("lien_copie")
        except Exception:
            pass

    def _error(self, message: str) -> None:
        from PySide6.QtCore import Qt
        from PySide6.QtWidgets import QMessageBox
        box = QMessageBox(None)
        box.setIcon(QMessageBox.Critical)
        box.setWindowTitle("Assistance à distance")
        box.setText("Impossible de démarrer l'assistance.")
        box.setInformativeText(message)
        box.setWindowModality(Qt.ApplicationModal)
        box.exec()

    def _show_consent(self, snippet: str, pending_until: float) -> None:
        from PySide6.QtWidgets import QApplication
        self.pending_seen = True
        self.consent_deadline = pending_until
        when = _dt.datetime.now().strftime("%H:%M:%S")
        title, body = consent_message(snippet, when, self.cloudflare, self.provider)
        for widget in self.overlays:
            widget.close()
        self.overlays = _ConsentOverlay.create(
            QApplication.instance(), title, body, self._accept, self._refuse
        )
        self.log("demande_recue")

    def _close_overlays(self) -> None:
        for widget in self.overlays:
            try:
                widget.close()
                widget.deleteLater()
            except Exception:
                pass
        self.overlays = []

    def _show_banners(self) -> None:
        if self.banners:
            return
        self.banners = _Banner.create(
            self.app, "Assistance en cours — écran contrôlé", self.stop
        )

    def _close_banners(self) -> None:
        for widget in self.banners:
            try:
                widget.close()
                widget.deleteLater()
            except Exception:
                pass
        self.banners = []

    def _decision(self, action: str) -> tuple[int, str]:
        req = urllib.request.Request(
            f"{self.admin_http}/api/assistance/decision?action={action}",
            method="POST", headers={"X-Assist-Admin": self.admin_token},
        )
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        try:
            with opener.open(req, timeout=2) as resp:
                return resp.status, resp.read().decode()
        except urllib.error.HTTPError as exc:
            return exc.code, exc.read().decode()
        except Exception as exc:
            return 0, str(exc)

    def _accept(self) -> None:
        if self.finished or self.accepted_seen:
            return
        if time.time() >= self.consent_deadline:
            self._refuse()
            return
        self._close_overlays()
        status, _body = self._decision("accept")
        if status != 200:
            self.log("acceptation_impossible", f"code {status}")
            self.notify("Assistance à distance", "Impossible d'accepter la demande.")
            self._finish("acceptation_impossible")
            return

    def _refuse(self) -> None:
        if self.finished:
            return
        self._close_overlays()
        status, _body = self._decision("refuse")
        self.log("demande_refusee")
        self.notify("Assistance à distance", "Demande refusée.")
        self.pending_finish_at = time.time() + 1.2

    # -- évènements evdev ---------------------------------------------------
    def _start_evdev(self) -> None:
        self._combo_stop = threading.Event()

        def run() -> None:
            detector = ComboDetector()
            fds: dict[int, object] = {}
            fmt = struct.Struct("qqHHi")
            last_scan = 0.0
            while not self._combo_stop.is_set() and not self.finished:
                now = time.monotonic()
                if now - last_scan > 2.0:
                    last_scan = now
                    try:
                        paths = sorted(Path("/dev/input").glob("event*"))
                    except OSError:
                        paths = []
                    for path in paths:
                        try:
                            fd = os.open(path, os.O_RDONLY | os.O_NONBLOCK)
                        except OSError:
                            continue
                        if fd not in fds:
                            fds[fd] = path
                if not fds:
                    time.sleep(0.3)
                    continue
                try:
                    ready, _, _ = select.select(list(fds), [], [], 0.25)
                except (OSError, ValueError):
                    for fd in list(fds):
                        try:
                            os.close(fd)
                        except OSError:
                            pass
                    fds.clear()
                    time.sleep(0.2)
                    continue
                for fd in ready:
                    try:
                        data = os.read(fd, fmt.size * 16)
                    except OSError:
                        try:
                            os.close(fd)
                        except OSError:
                            pass
                        fds.pop(fd, None)
                        continue
                    for offset in range(0, len(data) - fmt.size + 1, fmt.size):
                        _sec, _usec, ev_type, code, value = fmt.unpack_from(data, offset)
                        if detector.feed(ev_type, code, value):
                            self.combo_hit.set()
                            return

        threading.Thread(target=run, daemon=True, name="assist-evdev").start()

    # -- boucle de surveillance ---------------------------------------------
    def _timer(self) -> None:
        from PySide6.QtCore import QTimer
        self.timer = QTimer(self.app)
        self.timer.setInterval(150)
        self.timer.timeout.connect(self._poll)
        self.timer.start()

    def _poll(self) -> None:
        if self.finished or self.cleaning:
            return
        self._apply_ui()
        now = time.time()
        if self.combo_hit.is_set():
            self.log("arret_combo")
            self.notify("Assistance à distance", "Assistance arrêtée (Ctrl+Alt+Maj+Fin).")
            self.stop()
            return
        if self.stop_requested.is_set() or self.notify_stop.is_set():
            self.log("arret_demande")
            self.notify("Assistance à distance", "Assistance arrêtée.")
            self.stop()
            return
        if self.pending_finish_at and now >= self.pending_finish_at:
            self._finish("refus")
            return
        if self.phase != "ready":
            return
        server = self.server
        if server is not None and server.poll() is not None:
            if self.accepted_seen:
                if self._remote_closed():
                    self.log("utilisateur_deconnecte",
                             "navigateur fermé ou connexion coupée")
                    self._notify_end(
                        "Assistance à distance",
                        "L'utilisateur distant a fermé son navigateur ou s'est "
                        "déconnecté — assistance terminée.",
                    )
                    self._finish("deconnexion")
                else:
                    self._notify_end("Assistance à distance", "Assistance terminée.")
                    self._finish("serveur_arrêté")
            elif self.pending_seen:
                self._notify_end("Assistance à distance", "Assistance terminée.")
                self._finish("serveur_arrêté")
            else:
                self._finish("serveur_arrêté")
            return
        tunnel = self.tunnel
        if tunnel is not None and tunnel.poll() is not None:
            self.log("tunnel_interrompu")
            self._notify_end("Assistance à distance",
                             "Connexion au relais interrompue — assistance terminée.")
            self._finish("tunnel")
            return
        status = self._fetch_status()
        if status is None:
            return
        phase = str(status.get("state") or "")
        if phase == "pending" and not self.pending_seen:
            self._show_consent(str(status.get("snippet") or ""),
                               float(status.get("pending_until") or (now + CONSENT_SECONDS)))
        elif phase == "accepted" and not self.accepted_seen:
            self.accepted_seen = True
            if self.panel_sound is not None:
                self.panel_sound.setEnabled(False)
            self._close_overlays()
            self.panel.hide()
            self._show_banners()
            self.notify(
                "Assistance acceptée",
                "Assistance en cours — écran contrôlé.",
            )
            self.log("acceptee")
        elif phase in ("refused", "expired") and self.pending_seen and not self.pending_finish_at:
            self._close_overlays()
            self.pending_seen = False
            self.log("demande_expiree" if phase == "expired" else "demande_refusee")
            self.notify("Assistance à distance", "Demande d'assistance refusée.")
            self.pending_finish_at = time.time() + 1.2
        elif phase == "ended" and self.accepted_seen:
            self.accepted_seen = False
            if self._remote_closed():
                self.log("utilisateur_deconnecte",
                         "navigateur fermé ou connexion coupée")
                self._notify_end(
                    "Assistance à distance",
                    "L'utilisateur distant a fermé son navigateur ou s'est "
                    "déconnecté — assistance terminée.",
                )
                self._finish("deconnexion")
            else:
                self._notify_end("Assistance à distance", "Assistance terminée.")
                self._finish("deconnexion")
        elif phase in ("ended", "invalid") and not self.accepted_seen and not self.pending_seen:
            self.log("lien_invalide")
            self._finish(phase)
        elif (phase == "pending" and self.pending_seen
              and not self.pending_finish_at and now >= self.consent_deadline):
            self._refuse()
        if self.pending_seen and phase == "pending":
            remaining = max(0, int(round(self.consent_deadline - now)))
            for widget in self.overlays:
                try:
                    widget.setWindowTitle(f"Assistance — {remaining} s")
                except Exception:
                    pass
            if self.panel_status is not None:
                self.panel_status.setText(
                    f"Demande en attente — {remaining} s (répondez dans la boîte modale)."
                )

    def _fetch_status(self) -> dict | None:
        try:
            req = urllib.request.Request(
                f"{self.admin_http}/api/assistance/local-status",
                headers={"X-Assist-Admin": self.admin_token},
            )
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
            with opener.open(req, timeout=0.4) as resp:
                return json.loads(resp.read().decode("utf-8"))
        except Exception:
            return None

    # -- arrêt / nettoyage --------------------------------------------------
    def stop(self) -> None:
        if self.finished or self.cleaning:
            return
        self._finish("arret")

    def _finish_quiet(self) -> None:
        self._stop_tunnel()
        self._stop_server()

    def _finish(self, reason: str) -> None:
        if self.finished:
            return
        self.cleaning = True
        self.finished = True
        self.cancel_startup.set()
        try:
            if hasattr(self, "timer") and self.timer is not None:
                self.timer.stop()
            combo_stop = getattr(self, "_combo_stop", None)
            if combo_stop is not None:
                combo_stop.set()
            self._close_overlays()
            self._close_banners()
            self._stop_notifications()
            self._close_notifications()
            self._stop_tunnel()
            self._stop_server()
            if self.state_file is not None:
                try:
                    self.state_file.unlink()
                except OSError:
                    pass
                self.state_file = None
            if self.panel is not None:
                self.panel.close()
            self.log("fin_session", reason)
        finally:
            try:
                # `quit()` est ignoré tant qu'une fenêtre reste visible sous
                # certains plateforms/versions Qt (constaté en offscreen avec
                # `closeEvent` qui ignore) : `exit(0)` sort toujours de la boucle.
                self.app.exit(0)
            except Exception:
                pass

    def request_signal_stop(self, *_args) -> None:
        self.stop_requested.set()


def run_assistance() -> int:
    """Point d'entrée `gablue-manager --assistance`."""
    from PySide6.QtWidgets import QApplication

    if not (os.environ.get("WAYLAND_DISPLAY") or os.environ.get("DISPLAY")):
        print("gablue-manager : mode assistance : affichage requis (mode bureau).",
              file=sys.stderr)
        return 1
    app = QApplication.instance() or QApplication(sys.argv)
    app.setApplicationName("gablue-manager")
    app.setApplicationDisplayName("Gablue Manager")
    app.setDesktopFileName("gablue-assistance")

    controller = AssistanceApp(app)
    signal.signal(signal.SIGTERM, controller.request_signal_stop)
    signal.signal(signal.SIGINT, controller.request_signal_stop)
    if not controller.start():
        return 1
    app.exec()
    return 0
