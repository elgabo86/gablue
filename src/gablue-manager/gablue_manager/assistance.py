"""Mode assistance à distance à la demande (TK-17).

Lancé par Gablue Manager (`--assistance`) ou par l'icône de barre d'état :
- demande une confirmation explicite (écran + clavier/souris, pas de shell) ;
- démarre `gremote --serve --assistance` sur 127.0.0.1 (ou l'adresse
  Tailscale/LAN si Cloudflare est indisponible) et un tunnel Cloudflare quick
  éphémère (`cloudflared`), avec un jeton de lien à usage unique ;
- affiche le lien copiable, la boîte modale d'acceptation et le bandeau
  permanent « Assistance en cours — écran contrôlé » avec bouton Arrêter ;
- notifie (KDE, urgence critique + action Arrêter) demande, acceptation,
  refus/expiration et fin ;
- écoute le combo physique Ctrl+Alt+Shift+End sur l'evdev réel (jamais
  transmis à la session) et surveille la perte de connexion du dépanneur ;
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

def confirmation_message() -> tuple[str, str]:
    """Texte de la confirmation explicite avant toute activation."""
    return (
        "Autoriser l'assistance à distance",
        "Un dépanneur pourra voir votre écran et contrôler le clavier et la "
        "souris de ce poste.\n\n"
        "Aucun accès n'est donné à l'ouverture du lien : vous devrez "
        "accepter explicitement sa demande dans une boîte locale "
        "(Accepter / Refuser), et vous "
        "pourrez arrêter à tout moment (bouton Arrêter, icône de barre "
        "d'état, notification ou Ctrl+Alt+Shift+Fin).\n\n"
        "Aucun shell ni terminal distant n'est ouvert. Le trafic passe par "
        "un tunnel Cloudflare (ou le réseau local/Tailscale en repli) : "
        "pour des données sensibles, préférez un accès via Tailscale/VPN.",
    )


def consent_message(snippet: str, when: str = "", cloudflare: bool = True) -> tuple[str, str]:
    """Texte de la boîte modale d'acceptation (heure, tronçon du jeton)."""
    title = "Un dépanneur demande à prendre la main"
    lieu = (
        "Le trafic passe par Cloudflare."
        if cloudflare
        else "Le trafic passe par le réseau local / Tailscale."
    )
    lines = []
    if when:
        lines.append(f"Heure : {when}")
    if snippet:
        lines.append(f"Jeton : {snippet}")
    lines.append(lieu)
    lines.append(
        "L'identité du dépanneur n'est pas vérifiée (IP et navigateur ne "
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


def fallback_address(run=subprocess.run) -> str:
    """Adresse de repli si Cloudflare est indisponible : Tailscale, puis LAN."""
    try:
        out = run(["tailscale", "ip", "-4"], capture_output=True, text=True,
                  timeout=3)
        if out.returncode == 0:
            ip = parse_tailscale_ip(out.stdout)
            if ip:
                return ip
    except (OSError, subprocess.SubprocessError):
        pass
    try:
        out = run(["ip", "-4", "route", "get", "1.1.1.1"], capture_output=True,
                  text=True, timeout=3)
        if out.returncode == 0:
            ip = parse_ip_route_src(out.stdout)
            if ip:
                return ip
    except (OSError, subprocess.SubprocessError):
        pass
    return "127.0.0.1"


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
    """Bandeau toujours-au-dessus (un par écran) avec bouton Arrêter."""

    @staticmethod
    def create(app, text: str, stop_callback, color: str = "#e01b24"):
        from PySide6.QtCore import Qt
        from PySide6.QtGui import QGuiApplication
        from PySide6.QtWidgets import QHBoxLayout, QLabel, QPushButton, QWidget

        banners = []
        for screen in QGuiApplication.screens():
            widget = QWidget(None, Qt.WindowStaysOnTopHint | Qt.FramelessWindowHint | Qt.Tool)
            widget.setAttribute(Qt.WA_ShowWithoutActivating, True)
            widget.setStyleSheet(
                f"background:{color}; color:#fff; border-radius:8px;"
            )
            layout = QHBoxLayout(widget)
            layout.setContentsMargins(14, 8, 10, 8)
            label = QLabel(text, widget)
            label.setStyleSheet("color:#fff; font-weight:700;")
            button = QPushButton("Arrêter", widget)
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
            widget.setGeometry(geom.x() + (geom.width() - width) // 2, geom.y() + 12, width, 46)
            widget.show()
            banners.append(widget)
        return banners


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
        self.server_tail: list[str] = []
        self.ready_info: dict | None = None
        self.ready_event = threading.Event()
        self.panel = None
        self.overlays: list = []
        self.banners: list = []
        self.consent_deadline = 0.0
        self.pending_finish_at = 0.0
        self.admin_http = ""
        self.state_machine = AssistanceState(time.time())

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
        ]
        if critical:
            args.append("--hint=string:sound-name:message-new-instant")
        if action_stop:
            args.extend(["--wait", "--action=stop=Arrêter"])
        args.extend([title, body])

        def run() -> None:
            proc = None
            try:
                proc = subprocess.Popen(
                    args, stdin=subprocess.DEVNULL,
                    stdout=subprocess.PIPE if action_stop else subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL, text=True,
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
                    proc.wait(timeout=5)
            except (OSError, subprocess.SubprocessError):
                pass
            finally:
                if proc is not None:
                    with self.notify_lock:
                        if proc in self.notify_procs:
                            self.notify_procs.remove(proc)
        threading.Thread(target=run, daemon=True, name="assist-notify").start()

    def _stop_notifications(self) -> None:
        """Termine les `notify-send --wait` encore en attente (aucun orphelin)."""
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

    # -- démarrage du serveur / tunnel --------------------------------------
    def _launch_server(self, bind_ip: str) -> int:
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
        env.setdefault("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")
        self.server_tail = []
        self.ready_event.clear()
        self.ready_info = None
        self.server = subprocess.Popen(
            ["/usr/bin/bash", gremote, "--serve", "--assistance", "--no-audio"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, text=True, bufsize=1, env=env,
        )
        assert self.server.stdin is not None and self.server.stdout is not None
        try:
            self.server.stdin.write(self.link_token + "\n")
            self.server.stdin.flush()
            self.server.stdin.close()
        except OSError:
            pass
        reader = threading.Thread(target=self._read_server, daemon=True,
                                  name="assist-server-read")
        reader.start()
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            self.app.processEvents()
            if self.ready_event.is_set():
                break
            if self.server.poll() is not None:
                raise RuntimeError("serveur d'assistance arrêté : " +
                                   " | ".join(self.server_tail[-4:]))
            time.sleep(0.05)
        if not self.ready_event.is_set() or not self.ready_info:
            raise RuntimeError("serveur d'assistance sans réponse (délais)")
        self.port = int(self.ready_info.get("port") or port)
        self.admin_http = f"http://{bind_ip}:{self.port}"
        return self.port

    def _read_server(self) -> None:
        assert self.server is not None and self.server.stdout is not None
        for raw in self.server.stdout:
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
                self.ready_info = info
                self.ready_event.set()
            else:
                self.server_tail.append(line)
                if len(self.server_tail) > 80:
                    self.server_tail = self.server_tail[-80:]

    def _start_tunnel(self, port: int, binary: str) -> str | None:
        self.tunnel = subprocess.Popen(
            [binary, "tunnel", "--url", f"http://127.0.0.1:{port}",
             "--no-autoupdate"],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, text=True, bufsize=1,
        )
        found = threading.Event()
        result: dict[str, str] = {}

        def read() -> None:
            assert self.tunnel is not None and self.tunnel.stdout is not None
            for raw in self.tunnel.stdout:
                url = parse_tunnel_url(raw)
                if url and "url" not in result:
                    result["url"] = url
                    found.set()
        threading.Thread(target=read, daemon=True, name="assist-tunnel-read").start()
        deadline = time.monotonic() + 25
        while time.monotonic() < deadline:
            self.app.processEvents()
            if found.is_set():
                return result.get("url")
            if self.tunnel.poll() is not None:
                return None
            time.sleep(0.1)
        return None

    def _stop_tunnel(self) -> None:
        proc = self.tunnel
        self.tunnel = None
        if proc is None:
            return
        try:
            proc.terminate()
            proc.wait(timeout=3)
        except (OSError, subprocess.SubprocessError):
            try:
                proc.kill()
            except OSError:
                pass

    def _stop_server(self) -> None:
        proc = self.server
        self.server = None
        if proc is None:
            return
        kids = _descendants(proc.pid)
        try:
            proc.terminate()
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
                proc.kill()
                proc.wait(timeout=2)
            except (OSError, subprocess.SubprocessError):
                pass

    # -- cycle de vie -------------------------------------------------------
    def start(self) -> bool:
        if not self.app:
            raise RuntimeError("mode assistance : affichage requis")
        self.link_token = secrets.token_urlsafe(24)
        self.admin_token = secrets.token_urlsafe(24)
        cloudflared = find_cloudflared()
        try:
            if cloudflared:
                self._launch_server("127.0.0.1")
                url = self._start_tunnel(self.port, cloudflared)
                if url:
                    self.cloudflare = True
                    self.base_url = url
                else:
                    self._stop_tunnel()
                    self._stop_server()
                    self._finish_quiet()
                    # Repli LAN/Tailscale : le serveur écoute sur cette adresse.
                    ip = fallback_address()
                    self._launch_server(ip)
                    self.cloudflare = False
                    self.base_url = f"http://{ip}:{self.port}"
            else:
                ip = fallback_address()
                self._launch_server(ip)
                self.cloudflare = False
                self.base_url = f"http://{ip}:{self.port}"
        except Exception as exc:
            self.log("echec_demarrage", str(exc)[:200])
            self._finish_quiet()
            self._error(str(exc))
            return False

        self.link = link_url(self.base_url, self.link_token)
        self.state_machine = AssistanceState(time.time())
        # État partagé tray/Manager (kind assistance) si chef de groupe.
        pie = proc_starttime(os.getpid())
        if pie is not None and pie[0] == os.getpid():
            path = default_state_dir() / f"assistance-{os.getpid()}.json"
            if write_state_file(path, os.getpid(), pie[1], time.time()):
                self.state_file = path
        self.log(
            "session_prete",
            ("tunnel Cloudflare" if self.cloudflare else "repli réseau local/Tailscale"),
        )
        self._build_panel()
        self._start_evdev()
        self._timer()
        return True

    def _build_panel(self) -> None:
        from PySide6.QtCore import Qt
        from PySide6.QtWidgets import (
            QHBoxLayout, QLabel, QLineEdit, QPushButton, QVBoxLayout, QWidget,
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
        note = QLabel(
            "Aucun accès n'est donné avant votre acceptation. Envoyez ce lien "
            "à votre dépanneur : il l'ouvre dans son navigateur, votre poste "
            "affiche alors une demande Accepter / Refuser.\n"
            + ("Trafic via Cloudflare." if self.cloudflare
               else "Trafic via le réseau local / Tailscale."),
            panel,
        )
        note.setWordWrap(True)
        note.setStyleSheet("color:#9aa7bd;")
        layout.addWidget(note)
        row = QHBoxLayout()
        field = QLineEdit(self.link, panel)
        field.setReadOnly(True)
        field.setStyleSheet(
            "background:#0b0e14; color:#e8edf5; border:1px solid #263044;"
            "border-radius:6px; padding:6px;"
        )
        row.addWidget(field, 1)
        copy = QPushButton("Copier le lien pour mon dépanneur", panel)
        copy.setStyleSheet(
            "background:#5b8def; color:#fff; border:0; border-radius:6px;"
            "padding:7px 12px; font-weight:700;"
        )
        copy.clicked.connect(self._copy_link)
        row.addWidget(copy)
        layout.addLayout(row)
        status = QLabel("Lien prêt — en attente d'un dépanneur.", panel)
        status.setStyleSheet("color:#9aa7bd;")
        layout.addWidget(status)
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
        panel.show()

    def _copy_link(self) -> None:
        try:
            from PySide6.QtWidgets import QApplication
            QApplication.clipboard().setText(self.link)
            self.panel_status.setText("Lien copié dans le presse-papiers.")
            self.log("lien_copie")
        except Exception:
            pass

    def _error(self, message: str) -> None:
        from PySide6.QtWidgets import QMessageBox
        box = QMessageBox(None)
        box.setIcon(QMessageBox.Critical)
        box.setWindowTitle("Assistance à distance")
        box.setText("Impossible de démarrer l'assistance.")
        box.setInformativeText(message)
        box.setWindowModality(QMessageBox.ApplicationModal)
        box.exec()

    def _show_consent(self, snippet: str, pending_until: float) -> None:
        from PySide6.QtWidgets import QApplication
        self.pending_seen = True
        self.consent_deadline = pending_until
        when = _dt.datetime.now().strftime("%H:%M:%S")
        title, body = consent_message(snippet, when, self.cloudflare)
        for widget in self.overlays:
            widget.close()
        self.overlays = _ConsentOverlay.create(
            QApplication.instance(), title, body, self._accept, self._refuse
        )
        self.notify(
            "Demande d'assistance",
            "Un dépanneur demande à prendre la main — Accepter / Refuser sur le poste aidé.",
            critical=True, action_stop=True,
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
        try:
            with urllib.request.urlopen(req, timeout=2) as resp:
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
        if self.server is not None and self.server.poll() is not None:
            if self.accepted_seen or self.pending_seen:
                self.notify("Assistance à distance", "Assistance terminée.")
            self._finish("serveur_arrêté")
            return
        if self.tunnel is not None and self.tunnel.poll() is not None:
            self.log("tunnel_interrompu")
            self.notify("Assistance à distance", "Tunnel interrompu — assistance arrêtée.")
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
            self._close_overlays()
            self.panel.hide()
            self._show_banners()
            self.notify(
                "Assistance acceptée",
                "Assistance en cours — écran contrôlé. Cliquez sur Arrêter pour terminer.",
                critical=True, action_stop=True,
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
            self.notify("Assistance à distance", "Assistance terminée.")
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
                    f"Demande d'un dépanneur en attente — {remaining} s (réponse sur la boîte modale)."
                )

    def _fetch_status(self) -> dict | None:
        req = urllib.request.Request(
            f"{self.admin_http}/api/assistance/local-status",
            headers={"X-Assist-Admin": self.admin_token},
        )
        try:
            with urllib.request.urlopen(req, timeout=0.4) as resp:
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
        try:
            if hasattr(self, "timer") and self.timer is not None:
                self.timer.stop()
            combo_stop = getattr(self, "_combo_stop", None)
            if combo_stop is not None:
                combo_stop.set()
            self._close_overlays()
            self._close_banners()
            self._stop_notifications()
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
                self.app.quit()
            except Exception:
                pass

    def request_signal_stop(self, *_args) -> None:
        self.stop_requested.set()


def run_assistance() -> int:
    """Point d'entrée `gablue-manager --assistance`."""
    from PySide6.QtWidgets import QApplication, QMessageBox

    if not (os.environ.get("WAYLAND_DISPLAY") or os.environ.get("DISPLAY")):
        print("gablue-manager : mode assistance : affichage requis (mode bureau).",
              file=sys.stderr)
        return 1
    app = QApplication.instance() or QApplication(sys.argv)
    app.setApplicationName("gablue-manager")
    app.setApplicationDisplayName("Gablue Manager")
    app.setDesktopFileName("gablue-manager")

    title, text = confirmation_message()
    box = QMessageBox(None)
    box.setIcon(QMessageBox.Question)
    box.setWindowTitle(title)
    box.setText("Autoriser l'assistance à distance ?")
    box.setInformativeText(text)
    accept = box.addButton("Autoriser l'assistance", QMessageBox.AcceptRole)
    cancel = box.addButton("Annuler", QMessageBox.RejectRole)
    box.setDefaultButton(cancel)
    box.setWindowModality(QMessageBox.ApplicationModal)
    box.exec()
    if box.clickedButton() is not accept:
        return 0

    controller = AssistanceApp(app)
    signal.signal(signal.SIGTERM, controller.request_signal_stop)
    signal.signal(signal.SIGINT, controller.request_signal_stop)
    if not controller.start():
        return 1
    app.exec()
    return 0
