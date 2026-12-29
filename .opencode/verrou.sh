#!/usr/bin/bash
# Verrous atomiques pour la file de tickets (mkdir = atomique sur POSIX).
#   verrou.sh boucle [--force]    une seule boucle par projet ; renouvelée à chaque tour
#   verrou.sh claim TK-n          un seul agent par ticket
#   verrou.sh libere boucle|TK-n  libère (--force pour un verrou d'autrui)
#   verrou.sh etat                verrous actifs, âge, propriétaire
# TTL : VERROU_TTL_MIN (défaut 120). Un verrou plus vieux est périmé et repris.
# Un verrou déjà possédé par CETTE session est renouvelé, pas refusé.
set -uo pipefail

base=".opencode/verrous"
ttl="${VERROU_TTL_MIN:-120}"
moi="${OPENCODE_SESSION_ID:-pid-$$}"

age_min() {
    local f="$1/info" ts
    [ -f "$f" ] || { printf '999999'; return; }
    ts=$(sed -n 's/^ts=//p' "$f" | head -1)
    [ -n "$ts" ] || { printf '999999'; return; }
    printf '%s' $(( ($(date +%s) - ts) / 60 ))
}

# âge depuis la PREMIÈRE prise (ts0), pas depuis le dernier renouvellement :
# c'est ce qui dit combien de temps le ticket occupe un agent.
depuis_min() {
    local f="$1/info" ts
    [ -f "$f" ] || { printf '999999'; return; }
    ts=$(sed -n 's/^ts0=//p' "$f" | head -1)
    [ -z "$ts" ] && ts=$(sed -n 's/^ts=//p' "$f" | head -1)
    [ -n "$ts" ] || { printf '999999'; return; }
    printf '%s' $(( ($(date +%s) - ts) / 60 ))
}

proprio() { sed -n 's/^owner=//p' "$1/info" 2>/dev/null | head -1; }

ecrit_info() {
    local d="$1" ts0
    ts0=$(sed -n 's/^ts0=//p' "$d/info" 2>/dev/null | head -1)
    [ -n "$ts0" ] || ts0=$(date +%s)
    printf 'owner=%s\npid=%s\nhost=%s\nts=%s\nts0=%s\n' \
        "$moi" "$$" "$(hostname)" "$(date +%s)" "$ts0" > "$d/info"
}

prise() {
    local nom="$1" force="${2:-}" d="$base/$1" a
    mkdir -p "$base"
    if mkdir "$d" 2>/dev/null; then
        ecrit_info "$d"; return 0
    fi
    if [ "$(proprio "$d")" = "$moi" ]; then
        ecrit_info "$d"; return 0
    fi
    a=$(age_min "$d")
    if [ "$force" = "--force" ] || [ "$a" -ge "$ttl" ]; then
        echo "verrou: '$nom' repris (${a} min, propriétaire $(proprio "$d" 2>/dev/null || echo '?'))" >&2
        rm -rf "$d"
        mkdir "$d" 2>/dev/null && { ecrit_info "$d"; return 0; }
    fi
    echo "verrou: '$nom' tenu par $(proprio "$d" 2>/dev/null || echo '?') depuis ${a} min" >&2
    return 1
}

case "${1:-}" in
    boucle)  prise boucle "${2:-}" && echo "verrou boucle: OK ($moi)" ;;
    claim)
        [ -n "${2:-}" ] || { echo "verrou: claim <TK-n> manquant" >&2; exit 2; }
        prise "ticket-$2" "${3:-}" && echo "verrou ticket $2: OK"
        ;;
    libere)
        [ -n "${2:-}" ] || { echo "verrou: libere <nom> manquant" >&2; exit 2; }
        nom="$2"; [ "$nom" = "boucle" ] || nom="ticket-$2"
        d="$base/$nom"
        if [ ! -d "$d" ]; then echo "verrou: '$nom' absent"; exit 0; fi
        if [ "${3:-}" != "--force" ] && [ "$(proprio "$d")" != "$moi" ]; then
            echo "verrou: '$nom' n'est pas à toi ($(proprio "$d"))" >&2; exit 1
        fi
        rm -rf "$d"; echo "verrou: '$nom' libéré"
        ;;
    etat)
        shopt -s nullglob
        n=0
        for d in "$base"/*/; do
            d="${d%/}"; n=1
            printf '%-22s %4s min  %s\n' "$(basename "$d")" "$(depuis_min "$d")" "$(proprio "$d" 2>/dev/null || echo '?')"
        done
        [ "$n" = 0 ] && echo "aucun verrou"
        exit 0
        ;;
    *)
        sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'
        exit 2
        ;;
esac
