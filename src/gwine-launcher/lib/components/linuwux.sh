#!/bin/bash

################################################################################
# component-linuwux.sh - Runtime de profil CPU (LinUwUx)
#
# Le runtime ne s'installe pas dans le préfixe : il est téléchargé dans le
# cache (components/linuwux/linuwux-<version>/LinUwUx.so) et chargé par le
# lanceur via LD_PRELOAD (lib/linuwux.sh). Le pack offline le transporte comme
# les autres composants, et `gwine --init` le répare/actualise.
#
# Source : brcly/linuwux-runtime, asset unique LinUwUx.so par release.
################################################################################

# Chemin du .so de la version en cache la plus récente (vide si absent).
find_linuwux_so() {
    local dir
    dir=$(find_component_dir "$LINUWUX_CACHE_DIR" "linuwux-*" 2>/dev/null) || return 1
    [ -n "$dir" ] || return 1
    local so="$dir/LinUwUx.so" size
    size=$(stat -c %s "$so" 2>/dev/null || echo 0)
    [ "$size" -gt 10000 ] || return 1
    echo "$so"
}

# Version en cache (sans préfixe), vide si absente.
get_linuwux_cached_version() {
    local dir
    dir=$(find_component_dir "$LINUWUX_CACHE_DIR" "linuwux-*" 2>/dev/null) || return 0
    [ -n "$dir" ] || return 0
    basename "$dir" | sed 's/^linuwux-//'
}

# Télécharge le runtime dans le cache (binaire brut, écriture atomique).
# Usage: download_linuwux [--no-confirm] [version]
download_linuwux() {
    local target_version=""
    if [ "${1:-}" != "--no-confirm" ] && [ -n "${1:-}" ]; then
        target_version="$1"
    fi

    if [ -z "$target_version" ]; then
        target_version=$(get_latest_linuwux_version)
    fi
    if [ -z "$target_version" ]; then
        echo "Warning: Impossible de récupérer la version du runtime de profil CPU"
        return 1
    fi

    local current
    current=$(get_linuwux_cached_version)
    if [ "$current" = "$target_version" ] && find_linuwux_so >/dev/null 2>&1; then
        echo "Runtime de profil CPU $target_version déjà en cache"
        return 0
    fi

    local dest_dir="$LINUWUX_CACHE_DIR/linuwux-${target_version}"
    local url="https://github.com/brcly/linuwux-runtime/releases/download/v${target_version}/LinUwUx.so"
    local tmp="$LINUWUX_CACHE_DIR/.linuwux-${target_version}.part"

    echo "Téléchargement du runtime de profil CPU $target_version..."
    ensure_dir -s "$LINUWUX_CACHE_DIR"
    rm -f "$tmp" 2>/dev/null
    if ! curl -fsSL --retry 3 --retry-delay 5 --max-time 120 -o "$tmp" "$url" 2>/dev/null; then
        rm -f "$tmp" 2>/dev/null
        echo "✗ Échec du téléchargement du runtime de profil CPU"
        return 1
    fi

    # Binaire ELF et taille plancher (~138 Ko) : un téléchargement tronqué ou
    # une page d'erreur ne doit jamais entrer dans le cache.
    local magic size
    magic=$(od -An -tx1 -N4 "$tmp" 2>/dev/null | tr -d ' \n')
    size=$(stat -c %s "$tmp" 2>/dev/null || echo 0)
    if [ "$magic" != "7f454c46" ] || [ "$size" -lt 10000 ]; then
        rm -f "$tmp" 2>/dev/null
        echo "✗ Runtime de profil CPU invalide (magic=${magic:-vide} taille=$size)"
        return 1
    fi
    echo "  SHA256: $(sha256sum "$tmp" | cut -d' ' -f1)"

    ensure_dir -s "$dest_dir"
    mv -f "$tmp" "$dest_dir/LinUwUx.so"

    # Une seule version en cache (le pack et --update ne doivent pas empiler).
    local old
    for old in "$LINUWUX_CACHE_DIR"/linuwux-*; do
        [ -e "$old" ] || continue
        [ "$old" = "$dest_dir" ] || rm -rf "$old"
    done

    echo "✓ Runtime de profil CPU $target_version en cache"
    return 0
}
