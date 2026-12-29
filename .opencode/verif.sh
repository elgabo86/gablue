#!/usr/bin/bash
# La porte du projet : magasin sain, tests verts, ET plus aucun ticket actionnable.
# Actionnable = statut open|in_progress, sans label reporte/echec/question, et pour
# un open sans blocked_by encore ouvert — c'est la définition `ready` du plugin. Un
# ticket parqué, en attente de réponse humaine (`question`) ou bloqué par un ticket
# parqué n'empêche donc pas la porte de passer : il attend une décision et
# statut.sh le montre.
set -uo pipefail
cd "$(dirname "$0")/.." || { echo "verif: racine du projet introuvable"; exit 1; }

[ -x ./check.sh ] || { echo "verif: check.sh absent ou non exécutable"; exit 1; }

exec /usr/bin/python3 - <<'PY'
import glob, os, re, subprocess, sys

STORE = ".opencode/tickets"
INACTIFS = {"reporte", "echec", "question"}
CLES = {"id", "title", "status", "labels", "parent", "blocked_by"}
STATUTS = {"open", "in_progress", "closed"}

def fail(msg):
    print(f"verif: {msg}")
    sys.exit(1)

def scalar(v):
    v = v.strip()
    if len(v) >= 2 and v[0] == v[-1] and v[0] in "\"'":
        return v[1:-1]
    return v

def flow_list(v):
    inner = v.strip()[1:-1].strip()
    return [scalar(x) for x in inner.split(",")] if inner else []

def parse(path):
    try:
        with open(path, encoding="utf8") as f:
            text = f.read()
    except OSError as e:
        fail(f"lecture impossible {path} : {e}")
    lines = text.replace("\r\n", "\n").split("\n")
    if lines[0].strip() != "---":
        fail(f"fichier sans frontmatter (magasin invalide) : {path}")
    try:
        fin = lines.index("---", 1)
    except ValueError:
        fail(f"frontmatter non fermé (magasin invalide) : {path}")

    champs, courant = {}, None
    for raw in lines[1:fin]:
        ligne = raw.rstrip()
        if not ligne.strip() or ligne.lstrip().startswith("#"):
            continue
        m = re.match(r"^([A-Za-z_][A-Za-z0-9_]*):(?:\s*(.*))?$", ligne)
        if m:
            cle, valeur = m.group(1), (m.group(2) or "").strip()
            if cle not in CLES:
                fail(f"champ inconnu « {cle} » (magasin invalide) : {path}")
            if cle in champs:
                fail(f"champ « {cle} » en double (magasin invalide) : {path}")
            if valeur.startswith("[") and valeur.endswith("]"):
                champs[cle] = flow_list(valeur)
            elif valeur == "":
                champs[cle] = []
            else:
                champs[cle] = scalar(valeur)
            courant = cle
            continue
        m = re.match(r"^\s*-\s+(.*)$", ligne)
        if m and courant in ("labels", "blocked_by") and isinstance(champs.get(courant), list):
            champs[courant].append(scalar(m.group(1)))
            continue
        fail(f"ligne illisible dans le frontmatter (magasin invalide) : {path} → {ligne!r}")

    tid = champs.get("id")
    if not isinstance(tid, str) or not re.fullmatch(r"TK-[1-9][0-9]*", tid):
        fail(f"id invalide (magasin invalide) : {path}")
    if os.path.basename(path) != f"{tid}.md":
        fail(f"nom de fichier ≠ id {tid} (magasin invalide) : {path}")
    statut = champs.get("status")
    if statut not in STATUTS:
        fail(f"statut invalide « {statut} » (magasin invalide) : {path}")
    for cle in ("labels", "blocked_by"):
        if not isinstance(champs.get(cle, []), list):
            fail(f"« {cle} » doit être une liste (magasin invalide) : {path}")
    return {
        "id": tid,
        "status": statut,
        "labels": champs.get("labels", []),
        "blocked_by": champs.get("blocked_by", []),
        "path": path,
    }

tickets = [parse(p) for p in sorted(glob.glob(os.path.join(STORE, "*.md")))]
par_id = {t["id"]: t for t in tickets}
for t in tickets:
    for b in t["blocked_by"]:
        if b not in par_id:
            fail(f"{t['id']} référence un bloqueur absent : {b} (magasin invalide)")

# Tests APRÈS validation du magasin : un magasin cassé se dit tout de suite, sans
# payer un build complet pour l'apprendre.
if subprocess.run(["./check.sh"]).returncode != 0:
    print("verif: check.sh a échoué")
    sys.exit(1)

actionnables = []
for t in tickets:
    if t["status"] not in ("open", "in_progress"):
        continue
    if INACTIFS & set(t["labels"]):
        continue
    if t["status"] == "open" and any(par_id[b]["status"] != "closed" for b in t["blocked_by"]):
        continue
    actionnables.append(t["path"])

if actionnables:
    print("verif: tickets encore actionnables :")
    for p in actionnables:
        print(f"  {p}")
    sys.exit(1)

print("verif: rien d'actionnable, les tests passent")
PY
