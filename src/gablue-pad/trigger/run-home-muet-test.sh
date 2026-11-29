#!/usr/bin/bash
# Banc de la règle « Home + une autre touche n'ouvre RIEN » (29/11/2026).
#
# Home seul ouvre le panneau au relâchement, Home maintenu ouvre le menu
# système ; accompagné d'une autre touche, Home ne doit plus rien ouvrir — dans
# les DEUX ordres d'appui (touche déjà tenue quand Home arrive, touche pressée
# pendant que Home est tenu).
#
# Aucune fenêtre, aucun Wayland : l'overlay est un faux résident Python qui
# journalise ce qu'il reçoit sur son socket. `gpad-trigger` et `vpad` sont les
# vrais binaires, les scripts sont des stubs. Tout est isolé (HOME,
# XDG_RUNTIME_DIR, VPAD_NOM neutre) pour ne rien voler à la session de
# l'utilisateur : aucun overlay ne s'affiche, aucune manette réelle n'est lue
# (le node de vpad est passé en argument).
set -uo pipefail

HERE="$(dirname "$(readlink -f "$0")")"
EVG="$HERE/../evgrab"
BAC=/tmp/opencode/home-muet
LOG="$BAC/journal.log"
OVL="$BAC/overlay.log"

echec=0
scen=0
ok() { echo "  OK    $*"; }
ko() { echo "  ECHEC $*"; echec=1; }

rm -rf "$BAC"
mkdir -p "$BAC/bin" "$BAC/home" "$BAC/run" "$BAC/stubs"

# --- stubs ------------------------------------------------------------------
cat > "$BAC/stubs/overlay" <<'PY'
#!/usr/bin/python3
# Faux overlay : journalise chaque lancement, et sert le socket --ipc en
# répondant « closed » à un `state` (le déclencheur interroge le panneau).
import os, socket, sys
log = os.environ["BANC_OVL_LOG"]


def note(txt):
    with open(log, "a") as f:
        f.write(txt + "\n")


args = sys.argv[1:]
note("LANCEMENT " + " ".join(args))
if "--ipc" in args:
    chemin = args[args.index("--ipc") + 1]
    try:
        os.unlink(chemin)
    except FileNotFoundError:
        pass
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.bind(chemin)
    s.listen(4)
    while True:
        c, _ = s.accept()
        data = c.recv(4096).decode(errors="replace").strip()
        note("IPC " + data)
        if data.startswith("state"):
            c.sendall(b"closed\n")
        c.close()
PY
chmod +x "$BAC/stubs/overlay"
# Inhibiteur factice : il tient son stdin (comme gpad-inhibit) — un /bin/true
# qui sort tout de suite ferait relancer l'inhibition à chaque tour de boucle.
printf '#!/usr/bin/bash\nexec cat > /dev/null\n' > "$BAC/stubs/inhibit"
chmod +x "$BAC/stubs/inhibit"
# Enregistreur factice : prouve que les combos mappés partent toujours (la
# branche « toute autre touche » ne doit pas les avaler).
cat > "$BAC/stubs/recorder" <<'SH'
#!/usr/bin/bash
echo "$*" >> "$BANC_REC_LOG"
SH
chmod +x "$BAC/stubs/recorder"

# --- compilation (hors du dépôt : rien à nettoyer dans l'arbre) --------------
gcc -w -O2 -std=c11 -D_GNU_SOURCE -o "$BAC/bin/vpad" "$EVG/vpad.c" || exit 1
gcc -w -O2 -std=c11 -D_GNU_SOURCE -o "$BAC/bin/gpad-trigger" \
    "$HERE/gpad-trigger.c" || exit 1

nettoyage() {
    [[ -n ${TRIG_PID:-} ]] && kill "$TRIG_PID" 2>/dev/null
    [[ -n ${VPAD_PID:-} ]] && kill "$VPAD_PID" 2>/dev/null
    [[ -n ${TRIG_PID:-} ]] && wait "$TRIG_PID" 2>/dev/null
    [[ -n ${VPAD_PID:-} ]] && wait "$VPAD_PID" 2>/dev/null
}
trap 'nettoyage' EXIT INT TERM

# --- manette virtuelle + déclencheur ---------------------------------------
# Nom de manette UNIQUE par lancement : `vpad` se retrouve dans /sys par son
# nom, donc un vpad resté vivant d'un run précédent ferait lire SON node à la
# place du nôtre (vécu 29/11/2026 : deux triggers et deux vpads en vie, banc
# faux-positif). Le nom reste neutre pour que le gpad-trigger de la session de
# l'utilisateur (qui filtre « gamepad »/« controller ») reste aveugle.
NOM_VPAD="banc muet $$"
demarrer() {
    : > "$LOG"
    : > "$OVL"
    VPAD_NOM="$NOM_VPAD" setsid "$BAC/bin/vpad" \
        > "$BAC/vpad.out" 2>/dev/null < /dev/null &
    VPAD_PID=$!
    local attente=0
    while ! grep -q '^PAD_EVENT=' "$BAC/vpad.out" 2>/dev/null; do
        sleep 0.05
        attente=$((attente + 1))
        ((attente > 60)) && { echo "ECHEC: vpad muet"; exit 1; }
    done
    EV=$(sed -n 's/^PAD_EVENT=//p' "$BAC/vpad.out")
    attente=0
    while [[ ! -r $EV ]]; do
        sleep 0.05
        attente=$((attente + 1))
        ((attente > 60)) && { echo "ECHEC: node $EV illisible"; exit 1; }
    done

    env -u WAYLAND_DISPLAY \
        HOME="$BAC/home" XDG_RUNTIME_DIR="$BAC/run" \
        BANC_OVL_LOG="$OVL" BANC_REC_LOG="$BAC/recorder.log" \
        PADNODES=/bin/true RECORDER="$BAC/stubs/recorder" SCREENSHOT=/bin/true \
        REPLAY=/bin/true MOUSE=/bin/true INHIBIT="$BAC/stubs/inhibit" \
        GPAD_GATE="$BAC/stubs/aucun.sock" KILLTHEMALL=/bin/true \
        setsid "$BAC/bin/gpad-trigger" "$EV" "$BAC/stubs/overlay" \
        > "$LOG" 2>&1 < /dev/null &
    TRIG_PID=$!
    attente=0
    while ! grep -q "en attente de Home" "$LOG" 2>/dev/null; do
        sleep 0.05
        attente=$((attente + 1))
        ((attente > 120)) && { echo "ECHEC: déclencheur muet"; cat "$LOG"; exit 1; }
    done
}

# Signaux vpad par numéro réel (bash ne connaît pas « RTMIN+20 » comme nom).
sig() { python3 -c 'import os, signal, sys
os.kill(int(sys.argv[1]), signal.SIGRTMIN + int(sys.argv[2]))' "$VPAD_PID" "$1"; }

arreter() {
    local p
    for p in "${TRIG_PID:-}" "${VPAD_PID:-}"; do
        [[ -n $p ]] || continue
        kill "$p" 2>/dev/null
        for _ in $(seq 1 40); do
            kill -0 "$p" 2>/dev/null || break
            sleep 0.05
        done
        if kill -0 "$p" 2>/dev/null; then
            kill -9 "$p" 2>/dev/null
            ko "processus $p survivant (SIGKILL)"
        fi
    done
    wait 2>/dev/null
    TRIG_PID=""
    VPAD_PID=""
}

panneau_ouvert() { grep -q '^IPC open' "$OVL"; }
console_lancee() { grep -q -- '--console' "$OVL"; }
muet() { grep -q 'COMBO Home+touche 0x130' "$LOG"; }

verifier() { # $1 = nom, $2 = attendu (ouvert|rien)
    local nom=$1 attendu=$2
    scen=$((scen + 1))
    cp "$LOG" "$BAC/journal-$scen.log"
    cp "$OVL" "$BAC/overlay-$scen.log"
    case $attendu in
    ouvert)
        panneau_ouvert && ok "$nom : panneau ouvert" || ko "$nom : panneau NON ouvert"
        console_lancee && ko "$nom : menu système lancé (inattendu)"
        ;;
    rien)
        panneau_ouvert && ko "$nom : panneau ouvert (inattendu)" || ok "$nom : aucun panneau"
        console_lancee && ko "$nom : menu système lancé (inattendu)" || ok "$nom : aucun menu système"
        muet && ok "$nom : combo détecté (journal)" || ko "$nom : combo absent du journal"
        ;;
    l3)
        panneau_ouvert && ko "$nom : panneau ouvert (inattendu)" || ok "$nom : aucun panneau"
        console_lancee && ko "$nom : menu système lancé (inattendu)" || ok "$nom : aucun menu système"
        ;;
    esac
}

echo "=== 1. Home seul -> panneau (témoin)"
demarrer
kill -HUP "$VPAD_PID"
sleep 0.6
verifier "Home seul" ouvert
arreter

echo "=== 2. Home tenu, Croix pressée pendant -> rien"
demarrer
sig 20            # Home appui
sleep 0.2
kill -USR1 "$VPAD_PID" # Croix (BTN_SOUTH) appui+relâche
sleep 0.3
sig 21            # Home relâche
sleep 0.4
verifier "Home+Croix (pendant)" rien
arreter

echo "=== 3. Croix tenue AVANT Home -> rien"
demarrer
sig 24            # Croix appui (BTN_SOUTH 1)
sleep 0.2
kill -HUP "$VPAD_PID"  # Home appui+relâche
sleep 0.4
sig 25            # Croix relâche
sleep 0.2
verifier "Home+Croix (avant)" rien
arreter

echo "=== 4. Home+Croix maintenu 1,6 s -> ni panneau ni menu système"
demarrer
sig 24
sleep 0.2
sig 20
sleep 1.6
sig 21
sleep 0.3
sig 25
sleep 0.3
verifier "Home+Croix (maintien)" rien
arreter

echo "=== 5. Home+L3 -> rien (non-régression du geste existant)"
demarrer
sig 23
sleep 0.5
verifier "Home+L3" l3
arreter

echo "=== 6. shortcuts=off -> Home+Croix vaut Home seul (panneau)"
mkdir -p "$BAC/home/.config/gablue"
echo "shortcuts=off" > "$BAC/home/.config/gablue/gpad-options"
demarrer
sig 20
sleep 0.2
kill -USR1 "$VPAD_PID"
sleep 0.3
sig 21
sleep 0.4
verifier "shortcuts=off Home+Croix" ouvert
arreter
rm -f "$BAC/home/.config/gablue/gpad-options"

echo "=== 7. Home+gauche (combo mappé) -> enregistrement, pas de panneau"
: > "$BAC/recorder.log"
demarrer
sig 1             # SIGRTMIN+1 = Home+gauche (enregistrement)
sleep 0.6
grep -q toggle "$BAC/recorder.log" && ok "Home+gauche : enregistreur appelé" \
    || ko "Home+gauche : enregistreur NON appelé"
panneau_ouvert && ko "Home+gauche : panneau ouvert (inattendu)" || ok "Home+gauche : aucun panneau"
arreter

echo
reste=$(pgrep -f "$BAC/" 2>/dev/null || true)
[[ -n $reste ]] && ko "processus laissés vivants : $reste"

if ((echec)); then
    echo "BANC EN ECHEC"
    for f in "$BAC"/journal-*.log; do
        echo "--- $f"
        grep -v "ecran non verrouille" "$f"
    done
    for f in "$BAC"/overlay-*.log; do
        echo "--- $f"
        cat "$f"
    done
    exit 1
fi
echo "BANC OK (7 scénarios, aucun processus laissé)"
