#!/bin/bash

################################################################################
# linuwux.sh - Profil CPU et mémoire partagée pour les jeux à protection stricte
#
# Charge le runtime LinUwUx via LD_PRELOAD dans le processus Wine : il présente
# un profil CPU plausible (CPUID), la mémoire partagée Windows
# (KUSER_SHARED_DATA), l'identifiant de profil matériel et l'heure de jeu lue
# par le programme. Certains jeux refusent de démarrer sans ça.
#
# Actif à chaque lancement de jeu, sans réglage ni variable : c'est le
# comportement par défaut. `GWINE_NO_LINUWUX=1` le coupe (diagnostic).
#
# Le binaire est embarqué en base64 dans gwine-standalone.sh et extrait au
# premier lancement vers $GWINE_DIR/linuwux/ ; en mode développement il est
# copié depuis lib/ du dépôt. Le runtime est 64 bits uniquement : un jeu
# 32 bits natif ne peut pas le charger (il est donc ignoré pour ceux-là).
################################################################################

LINUWUX_DIR=""
LINUWUX_ID=""
LINUWUX_SO=""

# Chemins calculés à l'usage : dans le standalone, GWINE_LINUWUX_ID est défini
# plus bas dans le fichier que ce module (blob embarqué), une affectation
# au chargement lirait une valeur vide.
linuwux_init_paths() {
    [ -n "$LINUWUX_SO" ] && return 0
    LINUWUX_DIR="$GWINE_DIR/linuwux"
    # Nom versionné : une nouvelle version embarquée (GWINE_LINUWUX_ID)
    # remplace l'ancienne au premier lancement au lieu de rester ignorée.
    LINUWUX_ID="${GWINE_LINUWUX_ID:-dev}"
    LINUWUX_SO="$LINUWUX_DIR/LinUwUx-$LINUWUX_ID.so"

    # Composant en cache prioritaire (mis à jour par --init/--update et
    # transporté par le pack offline) ; le binaire embarqué n'est que le
    # filet pour un premier lancement sans cache.
    local cached=""
    if command -v find_linuwux_so &>/dev/null; then
        cached=$(find_linuwux_so 2>/dev/null || true)
    fi
    if [ -n "$cached" ]; then
        LINUWUX_SO="$cached"
    fi
}

# Machine PE d'un exécutable Windows, en décimal (332 = i386, 34404 = AMD64).
# Vide si le fichier n'est pas un PE lisible (script .bat, .msi, exécutable
# absent…). Lecture directe de l'en-tête : e_lfanew à 0x3C, Machine à +4.
pe_machine() {
    local exe="$1" off mach
    [ -f "$exe" ] || return 0
    off=$(od -An -tu4 -j 60 -N 4 "$exe" 2>/dev/null | tr -d ' \n')
    [ -n "$off" ] || return 0
    # Un en-tête PE tient dans le premier Mo ; au-delà, fichier douteux.
    [ "$off" -gt 0 ] && [ "$off" -lt 1048576 ] || return 0
    mach=$(od -An -tu2 -j $((off + 4)) -N 2 "$exe" 2>/dev/null | tr -d ' \n')
    echo "$mach"
}

# Un binaire tronqué ou vide ne doit jamais être préchargé : glibc le
# signalerait à chaque processus. Taille plancher très en dessous du réel
# (~138 Ko), juste de quoi détecter une écriture interrompue.
linuwux_so_valid() {
    linuwux_init_paths
    local size
    [ -f "$LINUWUX_SO" ] || return 1
    size=$(stat -c %s "$LINUWUX_SO" 2>/dev/null || echo 0)
    [ "$size" -gt 10000 ]
}

# Dépose le runtime dans $GWINE_DIR/linuwux/ s'il n'y est pas déjà valide.
linuwux_ensure() {
    linuwux_init_paths
    if ! linuwux_so_valid; then
        mkdir -p "$LINUWUX_DIR" 2>/dev/null || return 1

        # Mode standalone : binaire embarqué en base64 (build.sh).
        if command -v _gwine_extract_linuwux &>/dev/null; then
            _gwine_extract_linuwux
        fi

        # Mode développement : copie depuis lib/ du dépôt (à chaque lancement,
        # pour suivre les modifications du dépôt).
        if ! linuwux_so_valid; then
            local src
            for src in "${SCRIPT_DIR:-}/lib/LinUwUx.so" "${SCRIPT_DIR:-}/LinUwUx.so"; do
                if [ -f "$src" ]; then
                    cp -f "$src" "$LINUWUX_SO" 2>/dev/null
                    linuwux_so_valid && break
                fi
            done
        fi

        linuwux_so_valid || { rm -f "$LINUWUX_SO" 2>/dev/null; return 1; }
    fi

    # Purge des versions précédentes du runtime (uniquement pour la copie
    # locale ; le composant en cache est géré par download_linuwux).
    case "$LINUWUX_SO" in
        "$LINUWUX_DIR"/*)
            local old
            for old in "$LINUWUX_DIR"/LinUwUx-*.so; do
                [ -e "$old" ] || continue
                [ "$old" = "$LINUWUX_SO" ] || rm -f "$old" 2>/dev/null
            done
            ;;
    esac
    return 0
}

# Le runtime a besoin du faulting CPUID noyau et refuse un UMIP actif
# (désactivation par `clearcpuid=514`, réglage « correctif CPUID » du manager).
linuwux_profil_possible() {
    if grep -qw umip /proc/cpuinfo 2>/dev/null; then
        echo "linuwux: UMIP actif (clearcpuid=514 absent) — profil CPU non appliqué" >&2
        return 1
    fi
    if ! grep -qw cpuid_fault /proc/cpuinfo 2>/dev/null; then
        echo "linuwux: cpuid_fault absent du noyau — profil CPU non appliqué" >&2
        return 1
    fi
    return 0
}

# Pose LD_PRELOAD pour le lancement courant. Appelée par
# setup_wine_environment() une fois le préfixe préparé, donc seuls le jeu et
# ses processus Wine héritent du runtime (pas les installateurs ni wineboot).
linuwux_enable_for_exe() {
    linuwux_init_paths
    local exe="$1"
    [ -z "${GWINE_NO_LINUWUX:-}" ] || return 0

    local machine
    machine=$(pe_machine "$exe")
    # Jeu 32 bits natif : le runtime 64 bits ne peut pas s'y charger.
    if [ "$machine" = "332" ]; then
        return 0
    fi

    linuwux_profil_possible || return 0
    linuwux_ensure || return 0

    export LD_PRELOAD="$LINUWUX_SO${LD_PRELOAD:+:$LD_PRELOAD}"
}
