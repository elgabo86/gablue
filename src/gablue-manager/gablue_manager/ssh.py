"""Connexions ssh : empreintes, copie de clé, exécution distante.
"""

import fcntl
import getpass
import os
import pty
import select
import signal
import socket
import subprocess
import tempfile
import termios
import threading
import time
from pathlib import Path

from .constants import (
    CHECK_DEADLINE, CPUID_EMU_HELPER, KNOWN_HOSTS, PASSWORD_RE, PRIVATE_KEY,
    PUBLIC_KEY, SSH, SSH_COPY_ID, SSH_DIR, SSH_KEYGEN,
)
from .util import (
    _ssh_opts, address_text, display_name, host_addresses, parse_findmnt,
    ssh_target, useful_mounts,
)

def ensure_local_key() -> tuple[bool, str]:
    """Crée ~/.ssh/id_ed25519 (sans passphrase) si elle manque."""
    if PRIVATE_KEY.exists() and PUBLIC_KEY.exists():
        return True, ""
    try:
        SSH_DIR.mkdir(parents=True, exist_ok=True)
        os.chmod(SSH_DIR, 0o700)
    except OSError as exc:
        return False, f"~/.ssh inaccessible ({exc})"
    try:
        result = subprocess.run(
            [SSH_KEYGEN, "-t", "ed25519", "-N", "", "-q",
             "-C", f"{getpass.getuser()}@{socket.gethostname()}",
             "-f", str(PRIVATE_KEY)],
            capture_output=True, text=True, timeout=30,
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        return False, f"ssh-keygen a échoué ({exc})"
    if result.returncode != 0 or not PUBLIC_KEY.exists():
        detail = (result.stderr or result.stdout or "").strip()
        return False, f"création de la clé impossible : {detail}"
    return True, ""

def probe_key(host: dict) -> tuple[bool, str]:
    """La connexion sans mot de passe avec notre clé fonctionne-t-elle ?

    Toujours stricte (`StrictHostKeyChecking=yes`) : on ne teste que notre clé,
    et on n'écrit jamais dans known_hosts ici — l'épinglage est un geste
    explicite de l'utilisateur (`trust_host_key`).
    """
    if not (PRIVATE_KEY.exists() and PUBLIC_KEY.exists()):
        return False, "aucune clé locale"
    try:
        result = subprocess.run(
            [SSH, *_ssh_opts(host),
             ssh_target(host), "true"],
            capture_output=True, text=True, timeout=12,
        )
    except subprocess.TimeoutExpired:
        return False, "délai dépassé"
    except OSError as exc:
        return False, f"ssh introuvable ({exc})"
    if result.returncode == 0:
        return True, ""
    detail = (result.stderr or "").strip().splitlines()
    return False, detail[-1] if detail else f"ssh a retourné {result.returncode}"

def error_summary(text: str, limit: int = 140) -> str:
    """Dernière ligne utile d'une sortie ssh, sans les avertissements.

    `ssh` préfixe ses vraies erreurs d'un « Warning: Permanently added … to the
    list of known hosts » : garder la dernière ligne brute aurait affiché un
    message d'accueil rassurant à la place de « Connection refused ».
    """
    for line in reversed((text or "").splitlines()):
        line = line.strip()
        if not line or line.lower().startswith("warning:"):
            continue
        return line[:limit]
    return ""

def _fingerprints(keys_text: str) -> list[str]:
    """Empreintes SHA256 lisibles à partir de lignes known_hosts (-F)."""
    if not keys_text.strip():
        return []
    try:
        result = subprocess.run(
            [SSH_KEYGEN, "-lf", "-"], input=keys_text,
            capture_output=True, text=True, timeout=10,
        )
    except (OSError, subprocess.TimeoutExpired):
        return []
    prints = []
    for line in result.stdout.splitlines():
        parts = line.split()
        if len(parts) < 2:
            continue
        kind = line.rsplit("(", 1)[1].rstrip(")") if "(" in line else "clé"
        prints.append(f"{kind:<10} {parts[1]}")
    return prints

# Type de clé (tel que rendu par `ssh-keygen -lf`, ex. `ECDSA`) → algorithmes
# OpenSSH à proposer. Forcer le type stocké dans `known_hosts` évite de
# comparer une empreinte ECDSA/RSA avec une clé ED25519 négociée par défaut :
# c'est la source du faux « empreinte d'hôte changée » (TK-23).
HOSTKEY_ALGORITHMS = {
    "ED25519": "ssh-ed25519",
    "ECDSA": ("ecdsa-sha2-nistp256,ecdsa-sha2-nistp384,"
              "ecdsa-sha2-nistp521"),
    "RSA": "rsa-sha2-512,rsa-sha2-256,ssh-rsa",
}

def _fingerprint_kind(item: str) -> str:
    """Type d'une empreinte formatée par `_fingerprints` (``ECDSA``, …)."""
    parts = (item or "").strip().split()
    return parts[0].upper() if parts else ""

def _fingerprint_pair(item: str) -> tuple[str, str]:
    """(type, empreinte) d'une ligne rendue par `_fingerprints`."""
    parts = (item or "").strip().split()
    if len(parts) >= 2:
        return parts[0].upper(), parts[1]
    return "", (item or "").strip()

def _stored_kinds(host: dict) -> list[str]:
    """Types de clés déjà épinglés pour ce poste (connus ou hachés)."""
    kinds: list[str] = []
    for address in host_addresses(host):
        for item in _stored_fingerprints(address, host["port"]):
            kind = _fingerprint_kind(item)
            if kind and kind not in kinds:
                kinds.append(kind)
    return kinds

def _hostkey_algorithms(host: dict) -> str | None:
    """Restreint la négociation au type déjà épinglé, s'il y en a un.

    Sans clé connue, on laisse OpenSSH négocier normalement (premier contact).
    Si ED25519 est épinglé, la négociation par défaut le choisit déjà ; sinon on
    force ECDSA ou RSA pour comparer la clé stockée à la même famille.
    """
    kinds = _stored_kinds(host)
    if not kinds or "ED25519" in kinds:
        return None
    for kind in ("ECDSA", "RSA"):
        if kind in kinds:
            return HOSTKEY_ALGORITHMS[kind]
    return None

PENALTY_MARKS = (
    "not allowed at this time",
    "connection reset by",
)

def looks_penalized(text: str) -> bool:
    """Le poste a-t-il bloqué temporairement cette machine ?

    OpenSSH 9.8+ (`PerSourcePenalties`, actif par défaut) compte chaque
    connexion fermée AVANT authentification et bloque la source : sshd répond
    alors « Not allowed at this time » ou coupe la connexion pendant le délai.
    Une rafale de sondes et de `ssh-keyscan` en fabrique assez pour se faire
    bannir soi-même — d'où ce diagnostic explicite, au lieu d'un
    « injoignable » qui laissait croire à un problème réseau.
    """
    low = (text or "").lower()
    return any(mark in low for mark in PENALTY_MARKS)

def scan_host_keys(host: dict, address: str = "") -> tuple[str, bool, str]:
    """Clés d'hôte de la machine, en UNE connexion (known_hosts jetable).

    `ssh-keyscan` ouvre une connexion PAR type de clé — six d'affilée — et
    chacune compte comme une offense pour `PerSourcePenalties` (authfail 5 s,
    blocage à partir de 15 s accumulées). Une seule connexion ssh avec un
    known_hosts temporaire donne les mêmes clés pour une seule offense ; le
    fichier temporaire reçoit exactement les clés annoncées, qu'on épingle
    ensuite (jamais `accept-new` sur le vrai fichier).

    La même connexion teste l'authentification : code 0 = notre clé est DÉJÀ
    acceptée, inutile de refaire une sonde (chaque échec de plus rapproche du
    blocage). Retourne (clés brutes, clé acceptée, erreur ssh).

    `address` vise une adresse précise du poste (LAN, Tailscale) ; vide =
    l'adresse active.
    """
    handle, path = tempfile.mkstemp(prefix="gablue-hostkey-")
    os.close(handle)

    def _scan_once(algorithms: str | None) -> tuple[str, bool, str]:
        command = [
            SSH,
            "-T",
            "-i", str(PRIVATE_KEY),
            "-o", "IdentitiesOnly=yes",
            "-o", "BatchMode=yes",
            "-o", "StrictHostKeyChecking=no",
            "-o", f"UserKnownHostsFile={path}",
            "-o", "GlobalKnownHostsFile=/dev/null",
            "-o", "UpdateHostKeys=no",
            # Plus large que la sonde de fond (4 s) : un portable qui
            # sort de veille met plusieurs secondes à répondre, et cette
            # connexion-là est interactive (elle décide de l'ajout).
            "-o", "ConnectTimeout=8",
        ]
        if algorithms:
            command.extend(["-o", f"HostKeyAlgorithms={algorithms}"])
        command.extend(["-p", str(host["port"]), ssh_target(host, address), "true"])
        try:
            result = subprocess.run(
                command, capture_output=True, text=True, timeout=25,
            )
        except (OSError, subprocess.TimeoutExpired) as exc:
            return "", False, str(exc)
        authenticated = result.returncode == 0
        error = (result.stderr or "").strip()
        try:
            raw = Path(path).read_text(encoding="utf-8", errors="replace")
        except OSError:
            raw = ""
        return raw, authenticated, error

    try:
        algorithms = _hostkey_algorithms(host)
        raw, authenticated, error = _scan_once(algorithms)
        low = error.lower()
        # Le type stocké n'est plus proposé par le poste (machine réinstallée
        # avec un autre type, algorithme retiré) : une seule reprise en
        # négociation par défaut pour obtenir la clé réellement annoncée, au
        # lieu de conclure « unreachable » ou « changé » dans le vide.
        if (not raw and algorithms
                and ("no matching host key" in low
                     or "unable to negotiate" in low)):
            raw, authenticated, error = _scan_once(None)
        return raw, authenticated, error
    finally:
        try:
            os.unlink(path)
        except OSError:
            pass

def _stored_fingerprints(address: str, port: int) -> list[str]:
    """Empreintes connues pour cette adresse (forme simple et `[hôte]:port`)."""
    names = [address] if port == 22 else [f"[{address}]:{port}"]
    if port == 22:
        names.append(f"[{address}]:22")
    found: list[str] = []
    for name in names:
        try:
            result = subprocess.run(
                [SSH_KEYGEN, "-F", name, "-f", str(KNOWN_HOSTS)],
                capture_output=True, text=True, timeout=10,
            )
        except (OSError, subprocess.TimeoutExpired):
            continue
        if result.returncode == 0:
            found.extend(_fingerprints(result.stdout))
    return found

def host_key_state(host: dict, raw_keys: str) -> tuple[str, list[str], list[str]]:
    """« known », « unknown », « changed » ou « unreachable » + empreintes.

    On compare les clés annoncées à `~/.ssh/known_hosts` — pour TOUTES les
    adresses du poste, LAN comme Tailscale — afin de distinguer un premier
    contact (à faire valider) d'une empreinte qui a CHANGÉ (possible attaque de
    l'homme du milieu : on refuse).
    """
    stored = sorted({
        item for address in host_addresses(host)
        for item in _stored_fingerprints(address, host["port"])
    })
    scanned = sorted(set(_fingerprints(raw_keys)))
    if stored and scanned:
        stored_pairs = {_fingerprint_pair(item) for item in stored}
        scanned_pairs = {_fingerprint_pair(item) for item in scanned}
        if stored_pairs & scanned_pairs:
            return "known", scanned, stored
        stored_kinds = {kind for kind, _ in stored_pairs if kind}
        scanned_kinds = {kind for kind, _ in scanned_pairs if kind}
        if stored_kinds & scanned_kinds:
            # Même type de clé, empreinte différente : possible MITM.
            return "changed", scanned, stored
        # Types différents uniquement (known_hosts ECDSA/RSA, scan ED25519
        # négocié par défaut) : aucune contradiction possible entre les deux
        # familles ; la clé annoncée reste à accepter explicitement.
        return "unknown", scanned, stored
    if stored:
        return "known", stored, stored
    if scanned:
        return "unknown", scanned, stored
    return "unreachable", [], stored

def key_status(host: dict) -> dict:
    """État de la clé en UNE connexion (empreinte + clé déjà acceptée ?).

    Sert de sonde au dialogue : le résultat est réutilisé par l'installation
    (`prescan`), pour ne pas payer une deuxième connexion fermée sans
    authentification — c'est ce qui déclenchait le blocage `PerSourcePenalties`.
    """
    raw, authenticated, error = scan_host_keys(host)
    state, scanned, stored = host_key_state(host, raw)
    return {
        "authenticated": authenticated,
        "state": state,
        "raw": raw,
        "fingerprints": scanned,
        "stored": stored,
        "error": error,
    }

def key_ready(info: dict) -> bool:
    """Clé acceptée ET empreinte d'hôte épinglée ?

    `scan_host_keys`/`key_status` travaillent sur un `known_hosts` jetable :
    `authenticated` prouve seulement que la clé publique est dans
    `authorized_keys`, jamais que l'empreinte du poste est dans le vrai
    `~/.ssh/known_hosts`. Un poste dont la clé était déjà copiée (autre
    machine, ancienne session) repondait donc « clé installée » sans jamais
    épingler l'empreinte, et la carte restait « Clé d'hôte inconnue »
    (vécu 08/11/2026). Les deux conditions sont nécessaires.
    """
    info = info or {}
    return bool(info.get("authenticated")) and info.get("state") == "known"

def pinned_entries(raw_keys: str, addresses: list[str], port: int) -> list[str]:
    """Lignes known_hosts à écrire : les clés annoncées, sous chaque adresse.

    Fonction pure (testable) : on reprend le type et la clé tels qu'affichés,
    et on ne garde du champ hôte que ce qu'on maîtrise — un known_hosts haché
    (`HashKnownHosts yes`) est donc réécrit en clair pour nos adresses.
    """
    entries: list[str] = []
    seen: set[str] = set()
    for line in (raw_keys or "").splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split()
        if len(parts) < 3:
            continue
        keytype, keydata = parts[1], parts[2]
        for address in addresses:
            name = address if port == 22 else f"[{address}]:{port}"
            entry = f"{name} {keytype} {keydata}"
            if entry not in seen:
                seen.add(entry)
                entries.append(entry)
    return entries

def _stored_entries() -> set[tuple[str, str, str]]:
    """Triplets (hôte, type, clé) déjà présents dans `known_hosts`."""
    found: set[tuple[str, str, str]] = set()
    try:
        text = KNOWN_HOSTS.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return found
    for line in text.splitlines():
        parts = line.split()
        if len(parts) >= 3 and not parts[0].startswith("#"):
            found.add((parts[0], parts[1], parts[2]))
    return found

def trust_host_key(raw_keys: str, host: dict) -> bool:
    """Épingle les clés EXACTES affichées, sous toutes les adresses du poste.

    On écrit les clés montrées à l'utilisateur (pas celles d'une nouvelle
    connexion) : si une autre clé se présente ensuite, ssh la refuse. C'est ce
    qui évite le `accept-new` silencieux et sa fenêtre d'attaque. Elles sont
    épinglées sous chaque adresse connue — même machine, même clé — pour que
    passer du LAN à Tailscale ne redéclenche pas une demande de confiance.

    Une clé déjà écrite n'est pas répétée : l'appel est idempotent, ce qui rend
    l'adoption d'une nouvelle adresse (`adopt_address_key`) sûre à répéter.
    """
    entries = pinned_entries(raw_keys, host_addresses(host), host["port"])
    if not entries:
        return False
    present = _stored_entries()
    entries = [
        entry for entry in entries
        if tuple(entry.split()[:3]) not in present
    ]
    if not entries:
        return True

    try:
        SSH_DIR.mkdir(parents=True, exist_ok=True)
        os.chmod(SSH_DIR, 0o700)
        mode = "a" if KNOWN_HOSTS.exists() else "w"
        with open(KNOWN_HOSTS, mode, encoding="utf-8") as handle:
            if mode == "a" and KNOWN_HOSTS.stat().st_size:
                handle.write("\n")
            handle.write("\n".join(entries) + "\n")
        os.chmod(KNOWN_HOSTS, 0o600)
    except OSError:
        return False
    return True

def replace_host_key(raw_keys: str, host: dict) -> bool:
    """Remplace les entrées `known_hosts` du poste par les clés annoncées.

    Recours explicite après confirmation quand la clé d'hôte a réellement
    changé (machine réinstallée, clé régénérée) : sans cela, supprimer puis
    ré-ajouter le poste retombait indéfiniment sur le refus « empreinte
    changée » puisque `delete_host` ne touche pas à `known_hosts`. Les entrées
    du poste — y compris hachées (`HashKnownHosts`) et `[hôte]:port` — sont
    retirées, les clés annoncées sont épinglées sous toutes ses adresses.
    """
    addresses = host_addresses(host)
    entries = pinned_entries(raw_keys, addresses, host["port"])
    if not entries:
        return False

    names: list[str] = []
    for address in addresses:
        names.append(address if host["port"] == 22
                     else f"[{address}]:{host['port']}")
        if host["port"] == 22:
            names.append(f"[{address}]:22")
    matched: set[str] = set()
    for name in dict.fromkeys(names):
        try:
            result = subprocess.run(
                [SSH_KEYGEN, "-F", name, "-f", str(KNOWN_HOSTS)],
                capture_output=True, text=True, timeout=10,
            )
        except (OSError, subprocess.TimeoutExpired):
            continue
        if result.returncode == 0:
            matched.update(
                line.strip() for line in result.stdout.splitlines()
                if line.strip()
            )

    remaining: list[str] = []
    if KNOWN_HOSTS.exists():
        try:
            kept = KNOWN_HOSTS.read_text(encoding="utf-8", errors="replace")
        except OSError:
            return False
        remaining = [
            line for line in kept.splitlines()
            if line.strip() not in matched
        ]

    parent = KNOWN_HOSTS.parent
    try:
        parent.mkdir(parents=True, exist_ok=True)
        if parent == SSH_DIR:
            os.chmod(parent, 0o700)
        handle, tmp = tempfile.mkstemp(prefix=".known_hosts-", dir=str(parent))
        with os.fdopen(handle, "w", encoding="utf-8") as stream:
            if remaining:
                stream.write("\n".join(remaining) + "\n")
            stream.write("\n".join(entries) + "\n")
        os.chmod(tmp, 0o600)
        os.replace(tmp, KNOWN_HOSTS)
    except OSError:
        try:
            os.unlink(tmp)
        except (NameError, OSError):
            pass
        return False
    return True

def adopt_address_key(host: dict, address: str) -> bool:
    """Épingle l'empreinte d'une adresse quand c'est la MÊME clé qu'ailleurs.

    Un poste ajouté par son nom — ou dont les adresses LAN/Tailscale ont été
    demandées au poste APRÈS l'accord sur l'empreinte — n'a ses clés épinglées
    que sous ce nom. Dès que le nom ne résout plus (mDNS qui traîne), la sonde
    bascule sur l'adresse IP, que `StrictHostKeyChecking=yes` refuse : la carte
    annonçait « Clé d'hôte inconnue » alors que la machine était parfaitement
    connue, puis revenait « En ligne » au rafraîchissement suivant (vécu
    13/11/2026, sucina : `sucina` épinglé, `100.64.0.2` absent, et la carte
    violette dès que le nom manquait).

    On n'accepte ici QUE la clé déjà épinglée pour une autre adresse du même
    poste : une clé différente reste un refus (empreinte changée, MITM), elle
    n'est jamais écrite. Une connexion au plus, et seulement dans ce cas de
    figure — sans empreinte connue, rien n'est scanné (aucune offense inutile
    pour `PerSourcePenalties`).
    """
    if not any(_stored_fingerprints(item, host["port"])
               for item in host_addresses(host)):
        return False
    raw, _authenticated, _error = scan_host_keys(host, address)
    if not raw:
        return False
    _state, scanned, stored = host_key_state(host, raw)
    if not scanned or not set(scanned) & set(stored):
        return False
    return trust_host_key(raw, host)

def _probe_address(host: dict, address: str,
                   stop: threading.Event) -> tuple[str, str, float]:
    """État du poste vu par une adresse précise (état, détail, latence ms)."""
    command = [SSH, *_ssh_opts(host), ssh_target(host, address), "true"]
    started = time.monotonic()
    try:
        proc = subprocess.Popen(
            command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
        )
    except OSError as exc:
        return "error", f"ssh introuvable ({exc})", 0.0

    deadline = time.monotonic() + CHECK_DEADLINE
    while proc.poll() is None:
        if stop.is_set():
            proc.kill()
            proc.wait()
            return "unknown", "", 0.0
        if time.monotonic() > deadline:
            proc.kill()
            try:
                proc.communicate(timeout=2)
            except subprocess.TimeoutExpired:
                pass
            return "timeout", "délai dépassé", 0.0
        time.sleep(0.08)

    try:
        _, err = proc.communicate(timeout=2)
    except subprocess.TimeoutExpired:
        proc.kill()
        _, err = proc.communicate()
    latency = (time.monotonic() - started) * 1000.0
    if proc.returncode == 0:
        return "online", "", latency

    text = (err or "").strip()
    low = text.lower()
    if "host key verification failed" in low:
        return "hostkey", "empreinte inconnue ou changée", 0.0
    if looks_penalized(text):
        return "penalty", "le poste bloque temporairement cette machine", 0.0
    if "permission denied" in low:
        return "auth", "clé refusée", 0.0
    if "connection refused" in low:
        return "refused", "connexion refusée", 0.0
    if "no route to host" in low:
        return "noroute", "réseau injoignable", 0.0
    if "could not resolve" in low or "name or service not known" in low:
        return "dns", "nom introuvable", 0.0
    if "timed out" in low or "timeout" in low:
        return "timeout", "délai dépassé", 0.0
    first = text.splitlines()[0] if text else f"code {proc.returncode}"
    return "error", first, 0.0

# États qui prouvent qu'on a bien atteint le poste : inutile d'essayer son
# adresse de secours (le LAN répond « clé refusée », ce n'est pas une panne).
REACHED_STATES = ("online", "auth", "penalty")

def check_host(host: dict, stop: threading.Event) -> tuple[str, str, float, str]:
    """État d'un poste, sans bloquer la GUI.

    Retourne (état, détail, latence ms, adresse utilisée). Les adresses sont
    essayées dans l'ordre — principale puis secours — pour qu'un poste
    enregistré en LAN reste joignable par Tailscale en déplacement (et
    inversement). La latence est celle du handshake SSH complet : pas de
    connexion TCP nue en plus, sinon sshd verrait une sonde vide de plus.
    """
    if not (PRIVATE_KEY.exists() and PUBLIC_KEY.exists()):
        return "nokey", "la clé locale sera créée à l'installation", 0.0, ""

    addresses = host_addresses(host)
    last = ("timeout", "délai dépassé", 0.0, addresses[0])
    first_hostkey = None
    deadline = time.monotonic() + CHECK_DEADLINE * max(1, len(addresses))
    for address in addresses:
        if time.monotonic() > deadline:
            break
        state, detail, latency = _probe_address(host, address, stop)
        if state == "unknown":          # vérification annulée
            return "unknown", "", 0.0, ""
        if state == "hostkey":
            # Adresse de secours jamais épinglée alors que la clé du poste est
            # connue sous son nom : on l'épingle et on resonde, au lieu
            # d'afficher « Clé d'hôte inconnue » pour une machine connue.
            if adopt_address_key(host, address):
                state, detail, latency = _probe_address(host, address, stop)
                if state == "unknown":
                    return "unknown", "", 0.0, ""
        if state == "hostkey":
            # Une vieille clé épinglée sur une ancienne IP ne doit pas masquer
            # l'adresse de secours (Tailscale) du même poste : on garde la
            # première réponse hostkey pour le rapport, mais on essaie les
            # suivantes au lieu de s'arrêter net.
            if first_hostkey is None:
                first_hostkey = (state, detail, latency, address)
            last = (state, detail, latency, address)
            continue
        last = (state, detail, latency, address)
        if state in REACHED_STATES:
            break
    if first_hostkey is not None and last[0] not in REACHED_STATES:
        return first_hostkey
    return last

def _kill_group(proc: subprocess.Popen) -> None:
    try:
        os.killpg(os.getpgid(proc.pid), signal.SIGTERM)
    except OSError:
        return
    try:
        proc.wait(timeout=3)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
        except OSError:
            pass

def _run_with_password(command: list[str], password: str,
                       log, cancel: threading.Event | None = None) -> tuple[int, str]:
    """Lance une commande interactive dans un pty et répond aux invites.

    ssh-copy-id demande le mot de passe sur le terminal : on lui donne un vrai
    pty (session + terminal de contrôle) et on écrit le secret dès qu'une invite
    « password: » apparaît. Mot de passe jamais dans argv, donc invisible dans ps.
    """
    master, slave = pty.openpty()

    def _attach_tty() -> None:
        os.setsid()
        try:
            fcntl.ioctl(0, termios.TIOCSCTTY, 0)
        except OSError:
            pass

    try:
        proc = subprocess.Popen(
            command, stdin=slave, stdout=slave, stderr=slave,
            preexec_fn=_attach_tty, close_fds=True,
            env={**os.environ, "TERM": "dumb"},
        )
    except OSError as exc:
        os.close(master)
        os.close(slave)
        return 127, f"{command[0]} introuvable ({exc})"
    os.close(slave)

    output = ""
    answered_at = -1
    deadline = time.monotonic() + 60
    try:
        while True:
            if cancel is not None and cancel.is_set():
                _kill_group(proc)
                output += "\n[annulé]\n"
                break
            if time.monotonic() > deadline:
                _kill_group(proc)
                output += "\n[délai dépassé]\n"
                break
            ready, _, _ = select.select([master], [], [], 0.2)
            if ready:
                try:
                    chunk = os.read(master, 4096)
                except OSError:
                    chunk = b""
                if not chunk:
                    break
                text = chunk.decode("utf-8", "replace")
                output += text
                log(text)
                tail = output[-8192:]
                matches = list(PASSWORD_RE.finditer(tail))
                if matches:
                    end = len(output) - len(tail) + matches[-1].end()
                    if end > answered_at:
                        os.write(master, (password + "\n").encode())
                        answered_at = end
            elif proc.poll() is not None:
                while True:
                    more, _, _ = select.select([master], [], [], 0)
                    if not more:
                        break
                    try:
                        chunk = os.read(master, 4096)
                    except OSError:
                        chunk = b""
                    if not chunk:
                        break
                    text = chunk.decode("utf-8", "replace")
                    output += text
                    log(text)
                break
    finally:
        try:
            os.close(master)
        except OSError:
            pass

    try:
        code = proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        _kill_group(proc)
        code = proc.returncode if proc.returncode is not None else 1
    return code, output

def install_key(host: dict, password: str, log, cancel=None,
                ask_trust=None, prescan: dict | None = None,
                on_copy=None) -> tuple[bool, str]:
    """Crée la clé si besoin, la copie avec ssh-copy-id, puis vérifie.

    `ask_trust(empreintes)` est appelé au premier contact : la GUI affiche les
    empreintes et attend l'accord de l'utilisateur. Une empreinte qui a CHANGÉ
    n'est jamais acceptée ici, même si l'appelant dirait oui : c'est le signe
    classique d'une attaque de l'homme du milieu.

    `prescan` est le résultat de `key_status()` déjà obtenu par le dialogue :
    il porte les clés brutes ET le fait que notre clé est refusée. Le réutiliser
    évite une seconde connexion sans authentification, chaque échec comptant
    pour `PerSourcePenalties` (blocage du client à partir de 15 s accumulées).
    """
    ok, error = ensure_local_key()
    if not ok:
        return False, error
    log(f"Clé locale : {PRIVATE_KEY}\n")

    info = prescan if prescan is not None else key_status(host)
    raw = info.get("raw", "")
    state = info.get("state", "unreachable")
    scanned = list(info.get("fingerprints") or [])
    stored = list(info.get("stored") or [])

    if raw:
        # L'empreinte a pu être épinglée depuis le pré-scan (nouvel essai après
        # « Réessayer ») : la comparaison est locale et gratuite, on la refait
        # pour ne pas redemander une confiance déjà donnée.
        state, scanned, stored = host_key_state(host, raw)

    if state == "changed":
        log("Empreinte d'hôte DIFFÉRENTE de celle enregistrée.\n")
        log("  connue   : " + (", ".join(stored) or "?") + "\n")
        log("  annoncée : " + (", ".join(scanned) or "?") + "\n")
        return False, ("l'empreinte de l'hôte a changé — possible attaque ; "
                       "vérifiez la machine avant de continuer")
    if state == "unknown":
        log("Premier contact : empreintes annoncées par l'hôte\n")
        for item in scanned:
            log(f"  {item}\n")
        if ask_trust is None:
            return False, "empreinte d'hôte inconnue : acceptation explicite requise"
        if not ask_trust(scanned):
            return False, "empreinte refusée"
        if not trust_host_key(raw, host):
            return False, "impossible d'enregistrer l'empreinte dans ~/.ssh/known_hosts"
        log("Empreinte acceptée et enregistrée dans known_hosts.\n")
    elif state == "unreachable":
        log("Empreinte d'hôte indisponible (aucune clé annoncée).\n")
        # Ne pas relancer une connexion de diagnostic : c'est justement la
        # rafale de connexions qui fait bloquer la source par sshd.
        if looks_penalized(info.get("error", "")):
            return False, ("le poste a temporairement bloqué cette machine "
                           "(limite sshd) — attendez une minute, puis réessayez")
        detail = error_summary(info.get("error", ""))
        return False, ("le poste ne répond pas"
                       + (f" ({detail})" if detail else
                          " — injoignable, ou connexions temporairement "
                          "limitées (sshd)"))

    # Une clé déjà acceptée ne dispense PAS de l'épinglage ci-dessus : le
    # `known_hosts` jetable du pré-scan ne dit rien du vrai fichier. Le succès
    # n'est donc prononcé qu'une fois `state == "known"`.
    if info.get("authenticated"):
        log("Cette clé est déjà acceptée par le poste.\n")
        return True, "clé déjà installée"

    if not password:
        return False, "mot de passe requis pour copier la clé"

    log(f"Copie de {PUBLIC_KEY.name} vers {address_text(host)}…\n")
    if on_copy is not None:
        on_copy()               # la copie commence vraiment : pour l'annulation
    command = [
        SSH_COPY_ID,
        # `-f` : sans lui, ssh-copy-id ouvre une connexion de plus pour tester
        # si la clé est déjà en place — or le scan vient de prouver qu'elle est
        # refusée, et chaque connexion en échec compte pour
        # `PerSourcePenalties` (blocage du client). Au pire, une clé présente
        # mais inopérante (mauvais droits) est réécrite une seconde fois.
        "-f",
        "-i", str(PUBLIC_KEY),
        "-p", str(host["port"]),
        "-o", "StrictHostKeyChecking=yes",
        "-o", "ConnectTimeout=10",
        "-o", "NumberOfPasswordPrompts=2",
        ssh_target(host),
    ]
    code, output = _run_with_password(command, password, log, cancel)

    low = (output or "").lower()
    if code != 0:
        if looks_penalized(output):
            # Le poste a coupé la connexion : ce n'est ni le mot de passe ni
            # la clé, inutile d'ajouter une sonde de plus.
            return False, ("le poste a temporairement bloqué cette machine "
                           "(limite sshd) — attendez une minute, puis réessayez")
        if ("permission denied" in low or "authentication failed" in low
                or "no supported authentication" in low):
            return False, "mot de passe refusé par le poste"

    # Le code retour de ssh-copy-id n'est pas fiable : seule la sonde muette
    # dit si la copie a réellement pris. Elle réussit dans le cas nominal,
    # donc elle n'ajoute aucune offense.
    ok, detail = probe_key(host)
    if ok:
        return True, "clé installée, connexion sans mot de passe vérifiée"
    if looks_penalized(detail):
        return False, ("le poste a temporairement bloqué cette machine (limite "
                       "sshd) — attendez une minute, puis réessayez")
    if detail:
        return False, f"la clé n'est pas acceptée après la copie ({detail})"
    return False, f"ssh-copy-id a échoué (code {code})"

def ssh_capture(host: dict, command: str,
                timeout: float = 12.0) -> tuple[int, str]:
    """Exécute une commande distante et rend (code, sortie)."""
    try:
        result = subprocess.run(
            [SSH, *_ssh_opts(host), ssh_target(host), command],
            capture_output=True, text=True, timeout=timeout,
        )
    except (OSError, subprocess.TimeoutExpired):
        return 255, ""
    return result.returncode, result.stdout

MOUNTS_COMMAND = "LC_ALL=C findmnt -J -o TARGET,SOURCE,FSTYPE,LABEL,AVAIL"


def remote_mounts(host: dict, timeout: float = 8.0) -> list[dict]:
    """Disques montés utiles du poste distant, en UNE commande non interactive.

    Une seule connexion, bornée par les timeouts SSH et `timeout` ; tout échec
    (poste muet, clé refusée, sortie illisible) rend une liste vide : l'appelant
    retombe silencieusement sur le dossier personnel.
    """
    code, output = ssh_capture(host, MOUNTS_COMMAND, timeout=timeout)
    if code != 0:
        return []
    return useful_mounts(parse_findmnt(output))


def remote_sudo_nopasswd(host: dict) -> bool:
    """`sudo -n` passe-t-il sur ce poste (image Gablue) ?

    On sonde un helper autorisé en NOPASSWD (`gablue-cpuid-emu status`), PAS
    `sudo -n true` : aucune règle sudoers ne vise `true`, même sur Gablue, donc
    la sonde échouait toujours et TOUTE action root distante (redémarrage,
    extinction, `bootc upgrade` pourtant autorisé) réclamait le mot de passe.
    Même piège et même remède que `privileged_prefix()` en local. `status` de
    `gablue-cpuid-emu` se contente d'imprimer on/off et sort 0 ; celui de
    `gablue-auto-update` sort 1 dès qu'un timer est désactivé, ce qui faisait
    croire à une règle absente (donc mot de passe) sur un poste dont les mises
    à jour automatiques étaient coupées — vécu 07/11/2026.
    """
    code, _ = ssh_capture(
        host, f"sudo -n {CPUID_EMU_HELPER} status", timeout=10
    )
    return code == 0

def remote_sudo_prefix(password: str) -> str:
    """Ligne qui valide sudo une fois pour toutes (mot de passe sur stdin)."""
    if not password:
        return ""
    return "sudo -S -p '' -v || exit 1\n"

def ask_remote_password(parent, host: dict) -> str | None:
    """Mot de passe sudo du poste distant ; jamais enregistré, jamais en argv."""
    # Import local, jamais au niveau module : `ssh` est une couche basse, lue
    # par `local` donc par tout `--tray-state`/`--check` qui n'affichera rien.
    # QtWidgets en tête de fichier chargeait Qt entier (~27 Mo mesurés) dans
    # ces processus sans écran (vécu 15/11/2026).
    from PySide6.QtWidgets import QInputDialog, QLineEdit

    text, ok = QInputDialog.getText(
        parent, "Autorisation root",
        f"Mot de passe de « {host['user']} » sur {display_name(host)} :\n"
        "sudo le demande sur ce poste ; il n'est ni affiché ni enregistré.",
        QLineEdit.Password,
    )
    return text if ok else None
