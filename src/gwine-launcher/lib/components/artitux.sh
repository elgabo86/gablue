#!/bin/bash

################################################################################
# component-artitux.sh - Runtime Artifact (fork de LinUwUx)
#
# Artitux (Lumice/artitux) est un fork de LinUwUx ciblant les releases
# « Artifact » : là où LinUwUx ne présente qu'un profil CPU Windows, Artitux
# gère en plus le manifeste `artifact.json`, les tokens Artifact et l'émulation
# VBS 1.9/2.0. Ces jeux refusent de démarrer avec LinUwUx (constaté Rayman
# Legends Retold, 04/12/2026).
#
# Comme LinUwUx, il ne s'installe pas dans le préfixe : il est téléchargé dans
# le cache (`components/artitux/artitux-<version>/Artitux.so`) et chargé par
# le lanceur via LD_PRELOAD (lib/linuwux.sh, répartiteur). Le pack offline le
# transporte, `--init`/`--update` le répare/actualise.
#
# Source : Lumice/artitux, asset unique Artitux.so par release (tag vX.Y.Z).
################################################################################

# Chemin du .so de la version en cache la plus récente (vide si absent).
find_artitux_so() {
    local dir
    dir=$(find_component_dir "$ARTITUX_CACHE_DIR" "artitux-*" 2>/dev/null) || return 1
    [ -n "$dir" ] || return 1
    local so="$dir/Artitux.so" size
    size=$(stat -c %s "$so" 2>/dev/null || echo 0)
    # ~162 Ko en v1.1.2 : plancher large, juste de quoi refuser un fichier
    # tronqué ou une page d'erreur HTML.
    [ "$size" -gt 50000 ] || return 1
    echo "$so"
}

# Version en cache (sans préfixe), vide si absente.
get_artitux_cached_version() {
    local dir
    dir=$(find_component_dir "$ARTITUX_CACHE_DIR" "artitux-*" 2>/dev/null) || return 0
    [ -n "$dir" ] || return 0
    basename "$dir" | sed 's/^artitux-//'
}

# Télécharge le runtime dans le cache (binaire brut, écriture atomique).
# Usage: download_artitux [--no-confirm] [version]
download_artitux() {
    local target_version=""
    if [ "${1:-}" != "--no-confirm" ] && [ -n "${1:-}" ]; then
        target_version="$1"
    fi

    if [ -z "$target_version" ]; then
        target_version=$(get_latest_artitux_version)
    fi
    if [ -z "$target_version" ]; then
        echo "Warning: Impossible de récupérer la version d'Artitux"
        return 1
    fi

    local current
    current=$(get_artitux_cached_version)
    if [ "$current" = "$target_version" ] && find_artitux_so >/dev/null 2>&1; then
        echo "Artitux $target_version déjà en cache"
        return 0
    fi

    local dest_dir="$ARTITUX_CACHE_DIR/artitux-${target_version}"
    local url="https://github.com/Lumice/artitux/releases/download/v${target_version}/Artitux.so"
    local tmp="$ARTITUX_CACHE_DIR/.artitux-${target_version}.part"

    echo "Téléchargement d'Artitux $target_version..."
    ensure_dir -s "$ARTITUX_CACHE_DIR"
    rm -f "$tmp" 2>/dev/null
    if ! curl -fsSL --retry 3 --retry-delay 5 --max-time 120 -o "$tmp" "$url" 2>/dev/null; then
        rm -f "$tmp" 2>/dev/null
        echo "✗ Échec du téléchargement d'Artitux"
        return 1
    fi

    # Binaire ELF et taille plancher (~162 Ko) : un téléchargement tronqué ou
    # une page d'erreur ne doit jamais entrer dans le cache.
    local magic size
    magic=$(od -An -tx1 -N4 "$tmp" 2>/dev/null | tr -d ' \n')
    size=$(stat -c %s "$tmp" 2>/dev/null || echo 0)
    if [ "$magic" != "7f454c46" ] || [ "$size" -lt 50000 ]; then
        rm -f "$tmp" 2>/dev/null
        echo "✗ Artitux invalide (magic=${magic:-vide} taille=$size)"
        return 1
    fi
    echo "  SHA256: $(sha256sum "$tmp" | cut -d' ' -f1)"

    ensure_dir -s "$dest_dir"
    mv -f "$tmp" "$dest_dir/Artitux.so"

    # Une seule version en cache (le pack et --update ne doivent pas empiler).
    local old
    for old in "$ARTITUX_CACHE_DIR"/artitux-*; do
        [ -e "$old" ] || continue
        [ "$old" = "$dest_dir" ] || rm -rf "$old"
    done

    echo "✓ Artitux $target_version en cache"
    return 0
}
