#!/bin/bash

################################################################################
# init-lock.sh - Exclusion entre initialisation du préfixe et jeux
#
# Deux verrous, toujours pris dans cet ordre :
#   1. init-gate.lock   : exclusif pour `--init`, partagé brièvement au
#                         démarrage d'un jeu (attente de la fin d'une init) ;
#   2. active-prefix.lock : partagé pendant toute la vie du jeu, exclusif
#                         pendant la reconstruction du préfixe.
#
# `--init` prend le portail, arrête les jeux qui détiennent le préfixe, puis
# attend l'exclusivité. Les lancements arrivés entre-temps restent bloqués sur
# le portail et repartent automatiquement une fois l'init terminée.
#
# Noms volontairement hors des motifs nettoyés par wineserver (`prefix-*`,
# `master-*`, `wineprefix-*`) : supprimer un fichier verrouillé casserait
# l'exclusion pour les processus qui le détiennent déjà.
################################################################################

GWINE_INIT_GATE_LOCK="$GWINE_LOCK_DIR/init-gate.lock"
GWINE_ACTIVE_PREFIX_LOCK="$GWINE_LOCK_DIR/active-prefix.lock"

_gwine_lock_prepare() {
    ensure_dir -s "$GWINE_LOCK_DIR" || return 1
    chmod 700 "$GWINE_LOCK_DIR" 2>/dev/null || true
}

# PID qui ont le fichier ouvert (le verrou est hérité par les enfants du jeu).
# Repli /proc si fuser n'est pas disponible.
_gwine_lock_holders() {
    local lock_file="$1"
    local fd pid self_pids
    # En substitution de commande, BASHPID est le sous-shell (qui hérite du
    # descripteur) alors que $$ reste le shell principal : exclure les deux.
    self_pids=" $$ ${BASHPID:-$$} "

    if command -v fuser >/dev/null 2>&1; then
        for pid in $(fuser "$lock_file" 2>/dev/null); do
            case "$self_pids" in
                *" $pid "*) continue ;;
            esac
            echo "$pid"
        done
        return 0
    fi

    for fd in /proc/[0-9]*/fd/*; do
        [ -e "$fd" ] || continue
        [ "$(readlink "$fd" 2>/dev/null)" = "$lock_file" ] || continue
        pid=${fd#/proc/}
        pid=${pid%%/*}
        case "$self_pids" in
            *" $pid "*) continue ;;
        esac
        echo "$pid"
    done | sort -u
}

# Attente simple de la fin d'une init, sans conserver le portail. Utilisée
# avant de tester/créer le préfixe (sinon un premier lancement verrait le
# préfixe à moitié reconstruit et pourrait lancer une seconde init).
gwine_wait_init_done() {
    [ "${GWINE_INIT_GATE_FD_OPEN:-false}" = true ] && return 0
    _gwine_lock_prepare || return 1

    exec 204>>"$GWINE_INIT_GATE_LOCK" || return 1
    if ! flock -s -n 204; then
        echo "Initialisation de gwine en cours, attente de sa fin…"
        if ! flock -s 204; then
            exec 204>&-
            return 1
        fi
    fi
    flock -u 204 2>/dev/null || true
    exec 204>&-
    return 0
}

# Côté jeu : prend le portail partagé le temps d'acquérir le préfixe partagé.
# Le portail est relâché tout de suite : une init ultérieure pourra alors
# arrêter ce jeu. Le verrou de préfixe, lui, reste détenu jusqu'à la fin du
# processus gwine (les descripteurs sont fermés à sa sortie).
gwine_game_lock_enter() {
    [ "${GWINE_GAME_PREFIX_FD_OPEN:-false}" = true ] && return 0
    _gwine_lock_prepare || return 1

    exec 202>>"$GWINE_INIT_GATE_LOCK" || return 1
    if ! flock -s -n 202; then
        echo "Initialisation de gwine en cours : lancement mis en attente…"
        if ! flock -s 202; then
            exec 202>&-
            return 1
        fi
    fi

    exec 203>>"$GWINE_ACTIVE_PREFIX_LOCK" || {
        exec 202>&-
        return 1
    }
    if ! flock -s 203; then
        exec 203>&-
        exec 202>&-
        return 1
    fi

    GWINE_GAME_PREFIX_FD_OPEN=true
    flock -u 202 2>/dev/null || true
    exec 202>&-
    return 0
}

# Côté init : prend le portail exclusif, donc bloque les nouveaux lancements.
# N'arrête pas encore les jeux : l'appelant vérifie d'abord qu'une init est
# réellement nécessaire (`--init` déjà à jour = partie conservée).
gwine_init_lock_enter() {
    _gwine_lock_prepare || return 1

    exec 202>>"$GWINE_INIT_GATE_LOCK" || return 1
    GWINE_INIT_GATE_FD_OPEN=true
    if ! flock -x -n 202; then
        echo "Verrou d'initialisation gwine occupé, attente…"
        if ! flock -x 202; then
            gwine_init_lock_release
            return 1
        fi
    fi
    GWINE_INIT_GATE_LOCK_HELD=true

    # Un exit direct (error_exit, sortie « déjà à jour », interruption) doit
    # relâcher les verrous même si un enfant Wine a hérité des descripteurs.
    trap 'gwine_init_lock_release' EXIT
    return 0
}

# Arrête les jeux détenteurs du préfixe puis prend le verrou exclusif.
# TERM d'abord (nettoyage des launchers), KILL après temporisation.
gwine_init_lock_stop_games() {
    [ "${GWINE_INIT_GATE_LOCK_HELD:-false}" = true ] || return 1

    local -a targets=()
    local holders pid
    local lock_was_busy=false

    if ! flock -x -n "$GWINE_ACTIVE_PREFIX_LOCK" true 2>/dev/null; then
        lock_was_busy=true
        holders=$(_gwine_lock_holders "$GWINE_ACTIVE_PREFIX_LOCK")
        for pid in $holders; do
            case "$pid" in
                ''|*[!0-9]*) continue ;;
            esac
            [ "$pid" = "$$" ] && continue
            targets+=("$pid")
        done

        if [ "${#targets[@]}" -gt 0 ]; then
            echo "Arrêt des jeux gwine en cours (PID : ${targets[*]})…"
            for pid in "${targets[@]}"; do
                kill -TERM "$pid" 2>/dev/null || true
            done
        fi
    fi

    exec 203>>"$GWINE_ACTIVE_PREFIX_LOCK" || return 1
    GWINE_INIT_PREFIX_FD_OPEN=true

    if ! flock -x -w 15 203; then
        # Réénumérer : un launcher a pu créer un enfant pendant son nettoyage.
        # _gwine_lock_holders exclut ce shell et son sous-shell.
        targets=()
        for pid in $(_gwine_lock_holders "$GWINE_ACTIVE_PREFIX_LOCK"); do
            case "$pid" in
                ''|*[!0-9]*) continue ;;
            esac
            targets+=("$pid")
        done
        if [ "$lock_was_busy" = true ] && [ "${#targets[@]}" -gt 0 ]; then
            echo "Des processus gwine ne répondent pas, arrêt forcé…"
            for pid in "${targets[@]}"; do
                kill -KILL "$pid" 2>/dev/null || true
            done
        fi
        if ! flock -x -w 5 203; then
            echo "Erreur: le préfixe Wine est toujours utilisé" >&2
            return 1
        fi
    fi

    return 0
}

gwine_init_lock_release() {
    if [ "${GWINE_INIT_PREFIX_FD_OPEN:-false}" = true ]; then
        flock -u 203 2>/dev/null || true
        exec 203>&- 2>/dev/null || true
        GWINE_INIT_PREFIX_FD_OPEN=false
    fi
    if [ "${GWINE_INIT_GATE_FD_OPEN:-false}" = true ]; then
        flock -u 202 2>/dev/null || true
        exec 202>&- 2>/dev/null || true
        GWINE_INIT_GATE_FD_OPEN=false
        GWINE_INIT_GATE_LOCK_HELD=false
    fi
    return 0
}