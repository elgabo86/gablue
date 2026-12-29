"""Sessions de contrôle à distance (gremote) partagées entre Manager et tray.

Chaque session écrit **son propre** fichier JSON dans
`$XDG_RUNTIME_DIR/gablue/gremote/` (surcharge `GREMOTE_STATE_DIR` pour le banc) :

```json
{"version": 1, "kind": "bureau-distant", "role": "sortant",
 "pid": 1234, "pgid": 1234, "starttime": 987654,
 "since": 1767000000.0, "target": "gab@gen1"}
```

- `kind` : `bureau-distant` (session gremote classique, sortante ou serveur
  entrant) ou `assistance` (mode assistance à la demande, TK-17) — le tray
  n'a pas d'autre vocabulaire à connaître ;
- `pid` == `pgid` == `starttime` : le processus est **chef de son groupe** et
  identifié par son heure de démarrage dans `/proc/<pid>/stat` (champ 22), ce
  qui évite de tuer un PID réutilisé après un plantage ;
- `since` : epoch de début de session (infobulle « depuis … ») ;
- `target` : cible SSH pour un bureau distant sortant, facultatif.

L'auteur (`gremote` côté client, `gremote-streamd` côté poste aidé en mode
assistance) écrit son fichier atomiquement au démarrage effectif et le retire
à la sortie propre (trap). Un fichier laissé par un `SIGKILL`/plantage n'est
**jamais** cru sur parole : chaque lecteur vérifie que le PID vit, n'est pas
zombie, que le groupe est bien le sien et que `starttime` correspond — sinon la
session est ignorée (aucun faux positif, aucun état fantôme). Aucune sonde
réseau ni SSH ici, juste des lectures de `/proc` et du dossier d'état.

Gablue Manager et le binaire tray (via `traystate.py` et `--tray-stop-remote`)
partagent ce dossier : une session ouverte ou arrêtée par l'un est vue par
l'autre sans état dupliqué. `GREMOTE_STATE_DIR` surcharge le dossier (bancs).
"""

from __future__ import annotations

import json
import os
import signal
import threading
import time
from pathlib import Path

KIND_BUREAU = "bureau-distant"
KIND_ASSISTANCE = "assistance"
KIND_LABELS = {
    KIND_BUREAU: "Bureau distant",
    KIND_ASSISTANCE: "Assistance",
}

#: Délai entre SIGTERM et SIGKILL du groupe (même grâce que Gablue Manager).
GRACE_SECONDS = 3.0


def state_dir() -> Path:
    """Dossier des sessions : `$XDG_RUNTIME_DIR/gablue/gremote` par défaut."""
    override = os.environ.get("GREMOTE_STATE_DIR")
    if override:
        return Path(override)
    runtime = os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}"
    return Path(runtime) / "gablue" / "gremote"


def _proc_stat(pid: int) -> tuple[str, int, int, int] | None:
    """(état, ppid, pgrp, starttime) depuis `/proc/<pid>/stat`, ou None.

    On coupe après le **dernier** `)` : le champ `comm` peut contenir des
    espaces ou des parenthèses, un `split()` naïf décalait les champs.
    """
    if not isinstance(pid, int) or isinstance(pid, bool) or pid <= 1:
        return None
    try:
        text = Path(f"/proc/{pid}/stat").read_text(encoding="utf-8")
        rest = text[text.rindex(")") + 1:].split()
    except (OSError, ValueError):
        return None
    if len(rest) < 20:
        return None
    try:
        state = rest[0]
        ppid = int(rest[1])
        pgrp = int(rest[2])
        starttime = int(rest[19])
    except ValueError:
        return None
    return state, ppid, pgrp, starttime


def session_live(document: object) -> dict | None:
    """Normalise une session si son processus est réellement vivant, sinon None."""
    if not isinstance(document, dict):
        return None
    kind = document.get("kind")
    if kind not in KIND_LABELS:
        return None
    pid = document.get("pid")
    starttime = document.get("starttime")
    since = document.get("since")
    if not isinstance(pid, int) or isinstance(pid, bool):
        return None
    if not isinstance(starttime, int) or isinstance(starttime, bool):
        return None
    if not isinstance(since, (int, float)) or isinstance(since, bool):
        return None
    info = _proc_stat(pid)
    if info is None:
        return None
    state, _ppid, pgrp, vrai_start = info
    if state in ("Z", "X"):
        return None
    if starttime != vrai_start:
        return None
    # Groupe dédié obligatoire : `os.killpg(pid, ...)` ne doit jamais viser le
    # shell ou le terminal de l'utilisateur.
    if pgrp != pid:
        return None
    pgid = document.get("pgid", pid)
    if not isinstance(pgid, int) or isinstance(pgid, bool) or pgid != pid:
        return None
    target = document.get("target")
    if not isinstance(target, str):
        target = ""
    return {
        "pid": pid,
        "pgid": pid,
        "starttime": starttime,
        "kind": kind,
        "label": KIND_LABELS[kind],
        "role": str(document.get("role") or ""),
        "target": target.strip(),
        "since": float(since),
    }


def lire_sessions(dossier: str | Path | None = None) -> list[dict]:
    """Sessions vivantes du dossier d'état, triées par début puis PID."""
    root = Path(dossier) if dossier is not None else state_dir()
    try:
        fichiers = sorted(root.glob("*.json"))
    except OSError:
        return []
    vues: dict[int, dict] = {}
    for fichier in fichiers:
        try:
            document = json.loads(fichier.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            continue
        session = session_live(document)
        if session is not None and session["pid"] not in vues:
            vues[session["pid"]] = session
    return sorted(vues.values(), key=lambda item: (item["since"], item["pid"]))


def pour_cibles(liste: list[dict], cibles: set[str]) -> list[dict]:
    """Sessions d'un poste : cible SSH exacte, ou adresse sans le compte."""
    if not cibles:
        return []
    hotes = {cible.split("@", 1)[-1] for cible in cibles}
    gardees = []
    for session in liste:
        cible = session.get("target") or ""
        if not cible:
            continue
        if cible in cibles or cible.split("@", 1)[-1] in hotes:
            gardees.append(session)
    return gardees


def duree_depuis(secondes: float) -> str:
    """« depuis 12 s », « depuis 3 min », « depuis 1 h 05 min »…"""
    total = max(0, int(secondes))
    if total < 60:
        return f"depuis {total} s"
    if total < 3600:
        return f"depuis {total // 60} min"
    if total < 86400:
        heures, minutes = divmod(total // 60, 60)
        return f"depuis {heures} h {minutes:02d} min"
    jours, heures = divmod(total // 3600, 24)
    return f"depuis {jours} j {heures} h"


def resume(liste: list[dict], maintenant: float | None = None) -> dict:
    """Phrases prêtes pour l'infobulle et le menu du tray (et tests JSON)."""
    maintenant = time.time() if maintenant is None else maintenant
    lignes: list[str] = []
    menu: list[str] = []
    details: list[dict] = []
    unique = len(liste) == 1
    for session in liste:
        label = session.get("label") or KIND_LABELS.get(
            session.get("kind", ""), "Session distante"
        )
        cible = session.get("target") or ""
        depuis = duree_depuis(maintenant - session.get("since", maintenant))
        morceaux = [label]
        if cible:
            morceaux.append(cible)
        morceaux.append(depuis)
        ligne = " · ".join(morceaux)
        lignes.append(ligne)
        if unique:
            arret = "Arrêter la session distante"
        else:
            suffixe = label + (f" ({cible})" if cible else "")
            arret = f"Arrêter la session distante — {suffixe}"
        menu.append(arret)
        details.append({
            "pid": session["pid"],
            "kind": session["kind"],
            "label": label,
            "target": cible,
            "since": session["since"],
            "depuis": depuis,
            "ligne": ligne,
            "arret": arret,
        })
    if unique:
        titre = f"{lignes[0]}" if lignes else ""
    elif liste:
        titre = f"{len(liste)} sessions distantes"
    else:
        titre = ""
    return {
        "active": bool(liste),
        "count": len(liste),
        "title": titre,
        "icon": "gablue-remote" if liste else "",
        "lines": lignes,
        "menu": menu,
        "sessions": details,
    }


def _vivante(pid: int, starttime: object, session: dict) -> dict | None:
    """Relit la session juste avant un signal (PID + starttime vérifiés)."""
    return session_live({
        "pid": pid, "pgid": pid, "starttime": starttime,
        "kind": session.get("kind"), "since": session.get("since", 0.0),
    })


def arreter(session: dict, grace: float = GRACE_SECONDS,
            attendre: bool = False) -> bool:
    """SIGTERM au groupe de la session, puis SIGKILL après `grace` secondes.

    Le processus est relu juste avant chaque envoi (PID + starttime) : un PID
    réutilisé entre-temps n'est jamais tué. `False` si la session avait déjà
    disparu. Même nettoyage que la fermeture depuis Gablue Manager.

    `attendre=True` (mode CLI éphémère du tray) : le processus Python attend la
    mort du groupe (ou la fin de la grâce) avant de rendre la main, car un
    thread daemon serait tué avec l'interpréteur à la sortie du CLI.
    """
    pid = int(session.get("pid") or 0)
    starttime = session.get("starttime")
    if _vivante(pid, starttime, session) is None:
        return False
    try:
        os.killpg(pid, signal.SIGTERM)
    except ProcessLookupError:
        return False
    except PermissionError:
        return False

    def forcer() -> None:
        time.sleep(max(0.0, grace))
        if _vivante(pid, starttime, session) is not None:
            try:
                os.killpg(pid, signal.SIGKILL)
            except OSError:
                pass

    if attendre:
        fin = time.monotonic() + max(0.0, grace)
        while time.monotonic() < fin:
            if _vivante(pid, starttime, session) is None:
                return True
            time.sleep(0.05)
        if _vivante(pid, starttime, session) is not None:
            try:
                os.killpg(pid, signal.SIGKILL)
            except OSError:
                pass
        return True
    threading.Thread(target=forcer, daemon=True,
                     name="gablue-session-stop").start()
    return True


def main_stop(raw: str) -> int:
    """Entrée interne `gablue-manager --tray-stop-remote PID` (clic du tray)."""
    try:
        pid = int(str(raw).strip())
    except ValueError:
        return 2
    for session in lire_sessions():
        if session["pid"] == pid:
            return 0 if arreter(session, attendre=True) else 1
    return 1
