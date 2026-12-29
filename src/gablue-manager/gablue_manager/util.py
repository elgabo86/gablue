"""Petites fonctions de présentation (cible ssh, nom, URL KIO).
"""

import json
import time
import uuid
from urllib.parse import quote

from .constants import COMPOSEFS_FIX_SO, PRIVATE_KEY

def _clean_address(value: object) -> str:
    """Adresse utilisable en argument de ssh, ou chaîne vide."""
    text = str(value or "").strip()
    if not text or any(ch.isspace() for ch in text):
        return ""
    if any(ch in text for ch in "@/"):
        return ""
    return text

def active_address(host: dict) -> str:
    """Adresse à utiliser maintenant : la dernière joignable, sinon la principale.

    Un poste enregistré avec son adresse LAN reste joignable à distance par son
    adresse Tailscale : la dernière adresse qui a répondu est conservée
    (`active`) et sert aux actions, sans redemander à l'utilisateur laquelle
    choisir.
    """
    return str(host.get("active") or "") or host["host"]

def host_addresses(host: dict) -> list[str]:
    """Adresse principale puis les adresses de secours (LAN, Tailscale…)."""
    found = [host["host"]]
    for item in host.get("addresses") or []:
        address = str(item.get("address") or "")
        if address and address not in found:
            found.append(address)
    return found

def has_address_kind(host: dict, kind: str) -> bool:
    """Une adresse de secours de ce type est-elle déjà connue ?

    Sert à décider s'il faut demander ses adresses au poste : tant qu'aucune
    adresse Tailscale n'est connue, un poste enregistré en LAN devient
    injoignable en déplacement — la sonde doit donc tourner même si d'autres
    adresses de secours existent déjà.
    """
    return any(
        str(item.get("kind") or "") == kind
        for item in host.get("addresses") or []
    )

def active_kind(host: dict) -> str:
    """Type de l'adresse active (« LAN », « Tailscale » ou vide)."""
    current = active_address(host)
    for item in host.get("addresses") or []:
        if item.get("address") == current:
            return {"lan": "LAN", "tailscale": "Tailscale"}.get(item.get("kind", ""), "")
    return ""

def ssh_target(host: dict, address: str = "") -> str:
    """Cible ssh : utilisateur@hôte (l'hôte IPv6 garde ses deux-points)."""
    return f'{host["user"]}@{address or active_address(host)}'

def address_text(host: dict, address: str = "") -> str:
    """Adresse lisible : utilisateur@hôte, avec :port si non standard."""
    text = ssh_target(host, address)
    if host["port"] != 22:
        text += f':{host["port"]}'
    return text

def display_name(host: dict) -> str:
    return (host.get("label") or "").strip() or host["host"]

def dolphin_url(host: dict, path: str = "") -> str:
    """URL KIO sftp:// (crochets obligatoires autour d'une IPv6).

    Sans `path`, l'URL pointe sur la racine du compte (comportement historique).
    Avec un chemin (`/home/<user>`, `/run/media/…`), chaque segment est échappé
    pour KIO (`%20`, accents UTF-8, `#`, `?`, `%`…) sans toucher aux `/`.
    """
    addr = active_address(host)
    if ":" in addr and not addr.startswith("["):
        addr = f"[{addr}]"
    url = f'sftp://{host["user"]}@{addr}'
    if host["port"] != 22:
        url += f':{host["port"]}'
    base = url + "/"
    if not path:
        return base
    return base + quote(str(path).lstrip("/"), safe="/")


def dolphin_home_url(host: dict) -> str:
    """Dossier personnel du poste distant, URL KIO échappée."""
    return dolphin_url(host, f"/home/{host['user']}")


# Montages du poste distant (sonde `findmnt -J`) : pseudo-systèmes et montages
# internes écartés, les disques réels (y compris sous /var et /run/media) sont
# gardés ; les bind-mounts d'un même périphérique sont dédoublonnés.
PSEUDO_FILESYSTEMS = frozenset({
    "autofs", "binfmt_misc", "bpf", "cgroup", "cgroup2", "configfs",
    "debugfs", "devpts", "devtmpfs", "efivarfs", "fuse", "fusectl",
    "fuse.portal", "fuse.gvfsd-fuse", "hugetlbfs", "mqueue", "nsfs",
    "overlay", "proc", "pstore", "rpc_pipefs", "securityfs", "selinuxfs",
    "squashfs", "sysfs", "tmpfs", "tracefs",
    # systèmes de fichiers réseau/containers : pas un disque local du poste
    "9p", "ceph", "cifs", "glusterfs", "nfs", "nfs4", "smb3", "sshfs",
    "virtiofs",
})

_SYSTEM_MOUNT_PREFIXES = (
    "/usr", "/etc", "/boot", "/proc", "/sys", "/dev", "/sysroot", "/ostree",
    "/snap", "/run/systemd", "/run/user", "/run/credentials", "/run/lock",
    "/run/containers", "/var/lib/containers",
)


def _under(path: str, prefixes: tuple[str, ...]) -> bool:
    return any(path == prefix or path.startswith(prefix + "/") for prefix in prefixes)


def parse_findmnt(text: str) -> list[dict]:
    """Aplatit le JSON de `findmnt -J` en lignes {target, source, fstype, label, avail}."""
    try:
        payload = json.loads(text or "")
    except (TypeError, ValueError):
        return []
    rows: list[dict] = []

    def walk(items) -> None:
        if not isinstance(items, list):
            return
        for item in items:
            if not isinstance(item, dict):
                continue
            target = str(item.get("target") or "").strip()
            if target:
                rows.append({
                    "target": target,
                    "source": str(item.get("source") or "").strip(),
                    "fstype": str(item.get("fstype") or "").strip().lower(),
                    "label": str(item.get("label") or "").strip(),
                    "avail": str(item.get("avail") or "").strip(),
                })
            walk(item.get("children"))

    walk(payload.get("filesystems"))
    return rows


def useful_mounts(entries: list[dict]) -> list[dict]:
    """Montages proposables à l'utilisateur, triés par point de montage.

    Écarte les pseudo-systèmes, la racine et les montages système internes,
    mais garde les disques réels sous `/var`, `/run/media`, `/media`, `/mnt`…
    Un même périphérique monté plusieurs fois (bind-mounts, sous-volumes)
    n'apparaît qu'une fois — et un bind-mount du disque système est écarté.
    """
    source_base = lambda row: str(row.get("source") or "").split("[", 1)[0]
    system_devices: set[str] = set()
    for row in entries or []:
        target = str(row.get("target") or "").rstrip("/") or "/"
        if target == "/" or _under(target, _SYSTEM_MOUNT_PREFIXES):
            base = source_base(row)
            if base and base != "none":
                system_devices.add(base)

    found: list[dict] = []
    seen: set[str] = set()
    for row in entries or []:
        target = str(row.get("target") or "").rstrip("/") or "/"
        fstype = str(row.get("fstype") or "").strip().lower()
        source = str(row.get("source") or "").strip()
        if target == "/" or _under(target, _SYSTEM_MOUNT_PREFIXES):
            continue
        if _under(target, ("/run",)) and not _under(target, ("/run/media",)):
            continue
        if not fstype or fstype in PSEUDO_FILESYSTEMS or fstype.startswith("fuse."):
            continue
        if not source or source == "none":
            continue
        base = source.split("[", 1)[0]
        if not base or base in system_devices:
            continue
        # dédoublonner les bind-mounts / sous-volumes du même périphérique
        if base in seen:
            continue
        seen.add(base)
        label = str(row.get("label") or "").strip()
        if not label:
            label = target.rstrip("/").rsplit("/", 1)[-1] or target
        found.append({
            "target": target,
            "label": label,
            "avail": str(row.get("avail") or "").strip(),
            "source": base,
            "fstype": fstype,
        })
    found.sort(key=lambda item: item["target"].casefold())
    return found


def mount_label(mount: dict) -> str:
    """Libellé de menu d'un montage : nom lisible, taille libre si connue."""
    label = str(mount.get("label") or mount.get("target") or "").strip()
    avail = str(mount.get("avail") or "").strip()
    if avail:
        return f"{label} — {avail} libres"
    return label

def dolphin_command(target: str) -> list[str]:
    """Commande Dolphin, hook composefs de l'image réinjecté.

    Le `.desktop` de l'image porte déjà `LD_PRELOAD`, mais un Dolphin lancé
    depuis l'application ne passe pas par lui : sans le hook, la barre
    d'espace libre affiche 0 o sur l'overlay composefs de /, et ce processus
    sert ensuite toutes les fenêtres de la session.
    """
    if COMPOSEFS_FIX_SO.exists():
        return ["env", f"LD_PRELOAD={COMPOSEFS_FIX_SO}", "dolphin", target]
    return ["dolphin", target]

def normalize_record(item: object) -> dict | None:
    """Valide une entrée du registre ; None si elle est inutilisable."""
    if not isinstance(item, dict):
        return None
    try:
        user = str(item["user"]).strip()
        name = str(item["host"]).strip()
        port = int(item.get("port", 22))
    except (KeyError, TypeError, ValueError):
        return None
    if not user or not name or not (1 <= port <= 65535):
        return None

    addresses: list[dict] = []
    raw_addresses = item.get("addresses")
    if isinstance(raw_addresses, list):
        for entry in raw_addresses:
            if isinstance(entry, dict):
                address = _clean_address(entry.get("address"))
                kind = str(entry.get("kind") or "").strip()
            else:
                address = _clean_address(entry)
                kind = ""
            if not address or address == name:
                continue
            if any(found["address"] == address for found in addresses):
                continue
            addresses.append({"address": address, "kind": kind})

    known = [name] + [entry["address"] for entry in addresses]
    active = _clean_address(item.get("active"))
    return {
        "id": str(item.get("id") or uuid.uuid4().hex),
        "label": str(item.get("label") or "").strip(),
        "user": user,
        "host": name,
        "port": port,
        "addresses": addresses,
        "active": active if active in known else "",
        "key_added": bool(item.get("key_added", False)),
        "added_at": int(item.get("added_at") or time.time()),
    }


def _ssh_opts(host: dict, batch: bool = True) -> list[str]:
    """Options communes : on teste exactement LA clé gérée par Gablue.

    `StrictHostKeyChecking=yes` partout (jamais `accept-new`) : une clé d'hôte
    inconnue doit être épinglée explicitement, pas acceptée en passant.
    """
    opts = [
        "-T",
        "-i", str(PRIVATE_KEY),
        "-o", "IdentitiesOnly=yes",
        "-o", "ConnectTimeout=4",
        "-o", "ConnectionAttempts=1",
        "-o", "StrictHostKeyChecking=yes",
        "-p", str(host["port"]),
    ]
    if batch:
        opts += ["-o", "BatchMode=yes"]
    return opts
