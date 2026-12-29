#!/usr/bin/bash
# Banc du scan Bluetooth auto (TK-15) : stub bluetoothctl + vrai gpad-trigger,
# sans manette réelle, sans Wayland et sans toucher la radio de l'utilisateur.
# Couvre : filtrage strict (téléphone/casque/souris ignorés une fois, seule la
# manette est appairée/connectée), état publié, scan auto du mode jeu (aucun
# hors mode jeu, lancement sans manette, arrêt propre à la sortie du trigger).
#
# GPAD_BIN : chemin du binaire gpad (défaut ../gpad/target/release/gpad).
set -uo pipefail

HERE="$(dirname "$(readlink -f "$0")")"
GPAD_BIN=${GPAD_BIN:-"$HERE/../gpad/target/release/gpad"}
[[ -x $GPAD_BIN ]] || { echo "GPAD_BIN absent : $GPAD_BIN (cargo build --manifest-path ../gpad/Cargo.toml)"; exit 2; }

BAC=/tmp/opencode/bt-scan-test
rm -rf "$BAC"
mkdir -p "$BAC/bin" "$BAC/home/.config/gablue" "$BAC/run/gablue"
printf 'menu=off\n' > "$BAC/home/.config/gablue/gpad-options"

echec=0
scen=0
ok() { echo "  OK    $*"; }
ko() { echo "  ECHEC $*"; echec=1; }

# --- stub bluetoothctl -------------------------------------------------------
cat > "$BAC/bin/bluetoothctl" <<'PY'
#!/usr/bin/python3
import os, sys, time
log = os.environ["STUB_LOG"]
args = sys.argv[1:]
with open(log, "a") as f:
    f.write("APPEL " + " ".join(args) + "\n")

def info(mac):
    if mac == "AA:BB:CC:DD:EE:01":
        print(f"Device {mac}\n\tName: Galaxy S24\n\tClass: 0x00020c\n\tIcon: phone\n\tPaired: no")
    elif mac == "AA:BB:CC:DD:EE:02":
        print(f"Device {mac}\n\tName: WH-1000XM5\n\tClass: 0x240404\n\tIcon: audio-headphones\n\tPaired: no")
    elif mac == "AA:BB:CC:DD:EE:03":
        print(f"Device {mac}\n\tName: MX Master 3\n\tClass: 0x000580\n\tIcon: input-mouse\n\tPaired: no")
    elif mac == "AA:BB:CC:DD:EE:04":
        print(f"Device {mac}\n\tName: DualSense Wireless Controller\n\tClass: 0x00002508\n\tIcon: input-gaming\n\tPaired: no\n\tUUID: Human Interface Device (00001124-0000-1000-8000-00805f9b34fb)")
    else:
        print(f"Device {mac} not available")

def scan_lines():
    for mac, nom in [
        ("AA:BB:CC:DD:EE:01", "Galaxy S24"),
        ("AA:BB:CC:DD:EE:02", "WH-1000XM5"),
        ("AA:BB:CC:DD:EE:03", "MX Master 3"),
        ("AA:BB:CC:DD:EE:04", "DualSense Wireless Controller"),
    ]:
        print(f"[NEW] Device {mac} {nom}", flush=True)
        time.sleep(0.05)

if not args:
    for ligne in sys.stdin:
        if ligne.strip() == "scan on":
            scan_lines()
            for _ in sys.stdin:
                pass
            break
    sys.exit(0)
if "scan" in args and "on" in args:
    scan_lines()
    time.sleep(float(os.environ.get("STUB_SCAN_SLEEP", "2")))
    sys.exit(0)
if args[:1] == ["info"]:
    info(args[1]); sys.exit(0)
if "pair" in args:
    print("Pairing successful", args[-1]); sys.exit(0)
if args[:1] == ["trust"]:
    print("Changing trust succeeded"); sys.exit(0)
if "connect" in args:
    print("Connection successful", args[-1]); sys.exit(0)
sys.exit(0)
PY
chmod +x "$BAC/bin/bluetoothctl"
cat > "$BAC/attente" <<'SH'
#!/usr/bin/bash
echo "ATTENTE $*" >> "$BANC_ATTENTE_LOG"
exec sleep 30
SH
chmod +x "$BAC/attente"
cat > "$BAC/inhibit" <<'SH'
#!/usr/bin/bash
exec cat >/dev/null
SH
chmod +x "$BAC/inhibit"

gcc -w -O2 -std=c11 -D_GNU_SOURCE -o "$BAC/gpad-trigger" "$HERE/gpad-trigger.c" || exit 2

nettoyage() {
    [[ -n ${TRIG_PID:-} ]] && kill "$TRIG_PID" 2>/dev/null
    [[ -n ${HELP_PID:-} ]] && kill "$HELP_PID" 2>/dev/null
    wait 2>/dev/null
}
trap nettoyage EXIT INT TERM

# --- 1. helper manuel : filtrage strict + appairage/connexion ----------------
scen=$((scen + 1))
: > "$BAC/bt.log"
STUB_LOG="$BAC/bt.log" BLUETOOTHCTL="$BAC/bin/bluetoothctl" \
GPAD_BT_STATE="$BAC/state" GPAD_BT_GRACE_MS=100 \
    "$GPAD_BIN" --bt-scan --manual --state "$BAC/state" \
    > "$BAC/helper.log" 2>&1 &
HELP_PID=$!
for _ in $(seq 1 80); do
    grep -q '^phase=connected' "$BAC/state" 2>/dev/null && break
    sleep 0.1
done
if grep -q '^phase=connected' "$BAC/state" 2>/dev/null \
    && grep -q '^mac=AA:BB:CC:DD:EE:04' "$BAC/state"; then
    ok "scan manuel : manette trouvée, appairée et connectée"
else
    ko "scan manuel : état connected absent"; cat "$BAC/state" "$BAC/helper.log" 2>/dev/null
fi
if grep -q 'pair AA:BB:CC:DD:EE:04' "$BAC/bt.log" \
    && ! grep -Eq 'pair AA:BB:CC:DD:EE:0[123]' "$BAC/bt.log" \
    && ! grep -Eq 'connect AA:BB:CC:DD:EE:0[123]' "$BAC/bt.log"; then
    ok "filtrage : seule la DualSense est appairée/connectée"
else
    ko "filtrage : un appareil non-manette a été appairé/connecté"; cat "$BAC/bt.log"
fi
refus=$(grep -c 'IGNORE' "$BAC/helper.log" 2>/dev/null || true)
if [[ $refus -eq 3 ]]; then
    ok "3 appareils ignorés, chacun une seule fois"
else
    ko "refus journalisés : $refus (attendu 3)"; cat "$BAC/helper.log"
fi
kill "$HELP_PID" 2>/dev/null; wait "$HELP_PID" 2>/dev/null; HELP_PID=""

# --- 2. trigger : aucun scan auto hors mode jeu ------------------------------
lancer_trigger() {
    local mode=$1 log=$2
    : > "$BAC/bt-trigger.log"
    STUB_LOG="$BAC/bt-trigger.log" BLUETOOTHCTL="$BAC/bin/bluetoothctl" \
    GPAD_BT_STATE="$BAC/state-trigger" GPAD_BT_SCAN="$GPAD_BIN" \
    GPAD_ATTENTE="$BAC/attente" BANC_ATTENTE_LOG="$BAC/attente.log" \
    GPAD_MODE="$mode" GPAD_BT_GRACE_MS=100 GPAD_BT_SCAN_SECS=5 \
    HOME="$BAC/home" XDG_RUNTIME_DIR="$BAC/run" \
    PADNODES=/bin/true INHIBIT="$BAC/inhibit" GPAD_GATE="$BAC/aucun.sock" \
        "$BAC/gpad-trigger" /dev/input/eventNOPE "$GPAD_BIN" \
        > "$log" 2>&1 &
    TRIG_PID=$!
}
scen=$((scen + 1))
rm -f "$BAC/state-trigger" "$BAC/attente.log"
lancer_trigger desktop "$BAC/desktop.log"
sleep 1.5
if ! pgrep -f -- "$GPAD_BIN --bt-scan --auto" >/dev/null \
    && ! grep -q 'scan Bluetooth auto lance' "$BAC/desktop.log"; then
    ok "desktop : aucun scan Bluetooth automatique"
else
    ko "desktop : scan automatique lancé"; cat "$BAC/desktop.log"
fi
kill "$TRIG_PID" 2>/dev/null; wait "$TRIG_PID" 2>/dev/null; TRIG_PID=""

# --- 3. trigger : mode jeu sans manette -> scan + overlay, puis sortie propre
scen=$((scen + 1))
lancer_trigger console "$BAC/console.log"
for _ in $(seq 1 50); do
    grep -q 'scan Bluetooth auto lance' "$BAC/console.log" 2>/dev/null && break
    sleep 0.1
done
for _ in $(seq 1 50); do
    grep -q '^phase=connected' "$BAC/state-trigger" 2>/dev/null && break
    sleep 0.1
done
if grep -q 'scan Bluetooth auto lance' "$BAC/console.log" \
    && grep -q '^ATTENTE --attente' "$BAC/attente.log" 2>/dev/null \
    && grep -q '^phase=connected' "$BAC/state-trigger" 2>/dev/null; then
    ok "mode jeu : scan auto + overlay d'attente + connexion"
else
    ko "mode jeu : lancement incomplet"; cat "$BAC/console.log" "$BAC/attente.log" "$BAC/state-trigger" 2>/dev/null
fi
HELP_PIDS=$(pgrep -f -- "$GPAD_BIN --bt-scan --auto" || true)
kill "$TRIG_PID" 2>/dev/null; wait "$TRIG_PID" 2>/dev/null; TRIG_PID=""
sleep 0.5
reste=0
for p in $HELP_PIDS; do kill -0 "$p" 2>/dev/null && reste=1; done
if grep -q -- '--attente' "$BAC/attente.log" 2>/dev/null; then :; fi
if [[ $reste -eq 0 ]] && ! pgrep -f -- "$GPAD_BIN --bt-scan --auto" >/dev/null; then
    ok "sortie du trigger : plus aucun helper de scan"
else
    ko "processus restant après sortie du trigger"
    pkill -f -- "$GPAD_BIN --bt-scan --auto" 2>/dev/null || true
fi

echo
if [[ $echec -eq 0 ]]; then
    echo "OK : $scen scénarios passent"
else
    echo "ECHEC : au moins un scénario rouge"
fi
exit "$echec"
