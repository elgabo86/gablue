#!/bin/bash

################################################################################
# offline.sh - Préparation du cache et mode offline
################################################################################

download_missing_components() {
    echo "Téléchargement des composants manquants..."
    
    local MONO_VER="11.3.0"
    local GECKO_VER="2.47.4"
    local WINE_CACHE_DIR="$COMPONENTS_DIR/wine-cache"
    local MONO_FILE="$WINE_CACHE_DIR/wine-mono-${MONO_VER}-x86.msi"
    local GECKO64_FILE="$WINE_CACHE_DIR/wine-gecko-${GECKO_VER}-x86_64.msi"
    local GECKO32_FILE="$WINE_CACHE_DIR/wine-gecko-${GECKO_VER}-x86.msi"
    
    # .msi présent mais corrompu (téléchargement interrompu) = traité comme
    # manquant : purge de tous les .msi puis re-téléchargement
    if [ ! -f "$MONO_FILE" ] || ! validate_archive "$MONO_FILE" || \
       [ ! -f "$GECKO64_FILE" ] || ! validate_archive "$GECKO64_FILE" || \
       [ ! -f "$GECKO32_FILE" ] || ! validate_archive "$GECKO32_FILE"; then
        echo "Téléchargement de Wine Mono et Wine Gecko..."
        local MONO_URL="https://dl.winehq.org/wine/wine-mono/${MONO_VER}/wine-mono-${MONO_VER}-x86.msi"
        local GECKO_URL="https://dl.winehq.org/wine/wine-gecko/${GECKO_VER}/wine-gecko-${GECKO_VER}-x86_64.msi"
        local GECKO32_URL="https://dl.winehq.org/wine/wine-gecko/${GECKO_VER}/wine-gecko-${GECKO_VER}-x86.msi"
        
        mkdir -p "$WINE_CACHE_DIR"

        rm -f "$WINE_CACHE_DIR"/wine-mono-*.msi "$WINE_CACHE_DIR"/wine-gecko-*.msi

        download_archive "$MONO_URL" "$MONO_FILE" "Wine Mono" || echo "Warning: Échec du téléchargement de Wine Mono"
        download_archive "$GECKO_URL" "$GECKO64_FILE" "Wine Gecko (x64)" || echo "Warning: Échec du téléchargement de Wine Gecko (x64)"
        download_archive "$GECKO32_URL" "$GECKO32_FILE" "Wine Gecko (x86)" || echo "Warning: Échec du téléchargement de Wine Gecko (x86)"
    fi
    
    ensure_dirs "$DXVK_CACHE_DIR" "$VKD3D_CACHE_DIR"
    
    # Dossier présent mais incomplet (extraction partielle) = purgé puis
    # re-téléchargé, sinon il passerait inaperçu et s'installerait avec des
    # DLLs manquantes (copy_dll_files skippe silencieusement les fichiers absents)
    local has_dxvk=false
    local dxvk_dir
    dxvk_dir=$(find "$DXVK_CACHE_DIR" -mindepth 1 -maxdepth 1 -type d -name "dxvk-*" 2>/dev/null | grep -v "gplasync\|nvapi" | sort -V | tail -1)
    if [ -n "$dxvk_dir" ]; then
        if component_dir_complete "$dxvk_dir" "dxgi.dll d3d11.dll"; then
            has_dxvk=true
        else
            echo "Dossier DXVK incomplet dans le cache ($(basename "$dxvk_dir")), purge..."
            rm -rf "$dxvk_dir"
        fi
    fi
    
    local has_vkd3d=false
    local vkd3d_dir
    vkd3d_dir=$(find_component_dir "$VKD3D_CACHE_DIR" "vkd3d-proton-*")
    if [ -n "$vkd3d_dir" ]; then
        if component_dir_complete "$vkd3d_dir" "d3d12.dll"; then
            has_vkd3d=true
        else
            echo "Dossier VKD3D-Proton incomplet dans le cache ($(basename "$vkd3d_dir")), purge..."
            rm -rf "$vkd3d_dir"
        fi
    fi
    
    if [ "$has_dxvk" = false ]; then
        echo "Téléchargement de DXVK..."
        
        local DXVK_VERSION
        _DXVK_SOURCE=""
        read -r DXVK_VERSION _DXVK_SOURCE < <(get_latest_dxvk_version) || true
        if [ -z "$DXVK_VERSION" ]; then
            echo "Warning: Impossible de récupérer la dernière version de DXVK"
        else
            local DXVK_TAG DXVK_URL
            if [ "${_DXVK_SOURCE:-official}" = "bottles" ]; then
                DXVK_TAG="dxvk-${DXVK_VERSION}"
                DXVK_URL="https://github.com/bottlesdevs/components/releases/download/${DXVK_TAG}/${DXVK_TAG}.tar.gz"
            else
                DXVK_TAG="v${DXVK_VERSION}"
                DXVK_URL="https://github.com/doitsujin/dxvk/releases/download/${DXVK_TAG}/dxvk-${DXVK_VERSION}.tar.gz"
            fi
            local DXVK_TEMP="$DXVK_CACHE_DIR/dxvk.tar.gz"
            local DXVK_DIR="$DXVK_CACHE_DIR/dxvk-${DXVK_VERSION}"
            
            download_archive "$DXVK_URL" "$DXVK_TEMP" "DXVK" || echo "Warning: Échec du téléchargement de DXVK"
            if [ -f "$DXVK_TEMP" ]; then
                ensure_dir -s "$DXVK_DIR"
                local temp_extract="$DXVK_CACHE_DIR/.temp_dxvk"
                rm -rf "$temp_extract"
                ensure_dir -s "$temp_extract"
                tar -xzf "$DXVK_TEMP" -C "$temp_extract" 2>/dev/null || true
                local extracted_dir
                extracted_dir=$(find "$temp_extract" -mindepth 1 -maxdepth 1 -type d | head -1)
                if [ -n "$extracted_dir" ]; then
                    cp -r "$extracted_dir"/* "$DXVK_DIR/" 2>/dev/null || true
                fi
                rm -rf "$temp_extract" "$DXVK_TEMP"
            fi
        fi
    fi
    
    if [ "$has_vkd3d" = false ]; then
        echo "Téléchargement de VKD3D-Proton..."
        
        local old_vkd3d_dir
        old_vkd3d_dir=$(find "$VKD3D_CACHE_DIR" -mindepth 1 -maxdepth 1 -type d -name "vkd3d-proton-*" | head -1)
        if [ -n "$old_vkd3d_dir" ]; then
            echo "Suppression de l'ancienne version VKD3D-Proton: $(basename "$old_vkd3d_dir")"
            rm -rf "$old_vkd3d_dir"
        fi
        
        local VKD3D_VERSION
        _VKD3D_SOURCE=""
        read -r VKD3D_VERSION _VKD3D_SOURCE < <(get_latest_vkd3d_version) || true
        if [ -z "$VKD3D_VERSION" ]; then
            echo "Warning: Impossible de récupérer la dernière version de VKD3D-Proton"
        else
            local VKD3D_TAG VKD3D_URL VKD3D_FALLBACK_URL
            if [ "${_VKD3D_SOURCE:-official}" = "bottles" ]; then
                VKD3D_TAG="vkd3d-proton-${VKD3D_VERSION}"
                VKD3D_URL="https://github.com/bottlesdevs/components/releases/download/${VKD3D_TAG}/${VKD3D_TAG}.tar.gz"
                VKD3D_FALLBACK_URL=""
            else
                VKD3D_TAG="v${VKD3D_VERSION}"
                # v3.0.1+ utilise .tar.zst, versions antérieures .tar.gz
                VKD3D_URL="https://github.com/HansKristian-Work/vkd3d-proton/releases/download/${VKD3D_TAG}/vkd3d-proton-${VKD3D_VERSION}.tar.zst"
                VKD3D_FALLBACK_URL="https://github.com/HansKristian-Work/vkd3d-proton/releases/download/${VKD3D_TAG}/vkd3d-proton-${VKD3D_VERSION}.tar.gz"
            fi
            local VKD3D_TEMP="$VKD3D_CACHE_DIR/vkd3d.tar"
            local VKD3D_DIR="$VKD3D_CACHE_DIR/vkd3d-proton-${VKD3D_VERSION}"
            
            if ! download_archive "$VKD3D_URL" "$VKD3D_TEMP" "VKD3D-Proton"; then
                if [ -n "$VKD3D_FALLBACK_URL" ]; then
                    echo "Format .tar.zst indisponible, tentative .tar.gz..."
                    download_archive "$VKD3D_FALLBACK_URL" "$VKD3D_TEMP" "VKD3D-Proton" || echo "Warning: Échec du téléchargement de VKD3D-Proton"
                else
                    echo "Warning: Échec du téléchargement de VKD3D-Proton"
                fi
            fi
            if [ -f "$VKD3D_TEMP" ]; then
                ensure_dir -s "$VKD3D_DIR"
                local temp_extract="$VKD3D_CACHE_DIR/.temp_vkd3d"
                rm -rf "$temp_extract"
                ensure_dir -s "$temp_extract"
                tar -xf "$VKD3D_TEMP" -C "$temp_extract" 2>/dev/null || true
                local extracted_dir
                extracted_dir=$(find "$temp_extract" -mindepth 1 -maxdepth 1 -type d | head -1)
                if [ -n "$extracted_dir" ]; then
                    cp -r "$extracted_dir"/* "$VKD3D_DIR/" 2>/dev/null || true
                fi
                rm -rf "$temp_extract" "$VKD3D_TEMP"
            fi
        fi
    fi

    local has_d7vk=false
    local d7vk_dir
    d7vk_dir=$(find_component_dir "$D7VK_CACHE_DIR" "d7vk-*")
    if [ -n "$d7vk_dir" ]; then
        if component_dir_complete "$d7vk_dir" "ddraw.dll"; then
            has_d7vk=true
        else
            echo "Dossier D7VK incomplet dans le cache ($(basename "$d7vk_dir")), purge..."
            rm -rf "$d7vk_dir"
        fi
    fi

    if [ "$has_d7vk" = false ]; then
        echo "Téléchargement de D7VK..."
        download_d7vk --no-confirm || echo "Warning: Échec du téléchargement de D7VK"
    fi

    if ! find_linuwux_so >/dev/null 2>&1; then
        echo "Téléchargement du runtime de profil CPU..."
        download_linuwux --no-confirm || echo "Warning: Échec du téléchargement du runtime de profil CPU"
    fi

    if ! find_artitux_so >/dev/null 2>&1; then
        echo "Téléchargement d'Artitux (releases Artifact)..."
        download_artitux --no-confirm || echo "Warning: Échec du téléchargement d'Artitux"
    fi
}

# Indique si le cache local est incomplet (mono/gecko, dxvk ou vkd3d manquant).
# Les fichiers/dossiers présents sont aussi vérifiés en intégrité : un .msi
# corrompu (validate_archive) ou un dossier de composant partiellement extrait
# (component_dir_complete) est traité comme manquant → re-téléchargement.
local_cache_incomplete() {
    local MONO_VER="11.3.0"
    local GECKO_VER="2.47.4"
    local WINE_CACHE="$COMPONENTS_DIR/wine-cache"
    local mono_msi="$WINE_CACHE/wine-mono-${MONO_VER}-x86.msi"
    local gecko64_msi="$WINE_CACHE/wine-gecko-${GECKO_VER}-x86_64.msi"
    local gecko32_msi="$WINE_CACHE/wine-gecko-${GECKO_VER}-x86.msi"
    if [ ! -f "$mono_msi" ] || ! validate_archive "$mono_msi" || \
       [ ! -f "$gecko64_msi" ] || ! validate_archive "$gecko64_msi" || \
       [ ! -f "$gecko32_msi" ] || ! validate_archive "$gecko32_msi"; then
        return 0
    fi

    local dxvk_dir
    dxvk_dir=$(find "$DXVK_CACHE_DIR" -mindepth 1 -maxdepth 1 -type d -name "dxvk-*" 2>/dev/null | grep -v "gplasync\|nvapi" | sort -V | tail -1)
    if [ -z "$dxvk_dir" ] || ! component_dir_complete "$dxvk_dir" "dxgi.dll d3d11.dll"; then
        return 0
    fi

    local vkd3d_dir
    vkd3d_dir=$(find_component_dir "$VKD3D_CACHE_DIR" "vkd3d-proton-*")
    if [ -z "$vkd3d_dir" ] || ! component_dir_complete "$vkd3d_dir" "d3d12.dll"; then
        return 0
    fi

    local d7vk_dir
    d7vk_dir=$(find_component_dir "$D7VK_CACHE_DIR" "d7vk-*")
    if [ -z "$d7vk_dir" ] || ! component_dir_complete "$d7vk_dir" "ddraw.dll"; then
        return 0
    fi

    return 1
}

# Indique si le cache gwine est essentiellement vide (vrai premier lancement) :
# ni runner, ni mono/gecko, ni wincomponents. Dans ce cas, télécharger le pack
# cache complet est pertinent plutôt que tout récupérer composant par composant.
gwine_cache_essentially_empty() {
    if [ -n "$(ls -A "$COMPONENTS_DIR/gwine"/gwine-*.tar.xz 2>/dev/null)" ]; then
        return 1
    fi
    if [ -n "$(ls "$COMPONENTS_DIR/wine-cache"/wine-*.msi 2>/dev/null)" ]; then
        return 1
    fi
    if [ -d "$CACHE_DIR/wincomponents" ]; then
        return 1
    fi
    return 0
}

# Télécharge le pack cache pré-construit (repo gwine-cache, release hebdomadaire)
# au lieu de télécharger chaque composant individuellement. L'archive contient
# l'arborescence complète de $CACHE_DIR (components/ + wincomponents/).
# Retourne 0 si le pack a été déployé, 1 sinon (l'appelant bascule alors
# sur le téléchargement unitaire, comportement historique).
download_cache_bundle() {
    local bundle_base="${GWINE_CACHE_BUNDLE_URL:-https://github.com/elgabo86/gwine-cache/releases/download/latest}"
    local temp_dir
    temp_dir=$(mktemp -d)
    local archive="$temp_dir/gwine-cache.tar.xz"

    echo "Téléchargement du pack cache gwine pré-construit..."

    # --tries/--timeout : ~1,1 Go depuis le CDN GitHub, une coupure transitoire
    # ne doit pas faire basculer sur le téléchargement unitaire complet
    if ! wget -q --show-progress --tries=3 --timeout=30 --waitretry=10 \
            "$bundle_base/gwine-cache.tar.xz" -O "$archive" 2>&1; then
        echo "  ⚠️ Pack cache indisponible, téléchargement unitaire..."
        rm -rf "$temp_dir"
        return 1
    fi

    # Vérification d'intégrité : le checksum est publié à côté de l'archive,
    # une archive non vérifiable est refusée
    if ! wget -q --tries=3 --timeout=15 \
            "$bundle_base/gwine-cache.tar.xz.sha256" -O "$temp_dir/gwine-cache.tar.xz.sha256" 2>/dev/null; then
        echo "  ⚠️ Checksum introuvable, téléchargement unitaire..."
        rm -rf "$temp_dir"
        return 1
    fi
    echo "  Vérification du checksum..."
    if ! (cd "$temp_dir" && sha256sum -c gwine-cache.tar.xz.sha256 >/dev/null 2>&1); then
        echo "  ⚠️ Checksum invalide, téléchargement unitaire..."
        rm -rf "$temp_dir"
        return 1
    fi

    # Extraction dans un dossier temporaire puis copie (évite un cache
    # corrompu si l'archive est tronquée ou l'extraction interrompue)
    echo "  Extraction du pack cache..."
    local extract_dir="$temp_dir/extract"
    mkdir -p "$extract_dir"
    if ! tar -xJf "$archive" -C "$extract_dir"; then
        echo "  ⚠️ Archive invalide, téléchargement unitaire..."
        rm -rf "$temp_dir"
        return 1
    fi

    ensure_dir "$CACHE_DIR"
    cp -a "$extract_dir/." "$CACHE_DIR/"
    rm -rf "$temp_dir"
    echo "  ✓ Pack cache déployé"
    return 0
}

prepare_local_cache() {
    ensure_dirs "$CACHE_DIR" "$COMPONENTS_DIR" "$SHADER_CACHE_DIR"

    if local_cache_incomplete; then
        if [ "$OFFLINE_MODE" = "true" ]; then
            error_exit "Mode offline: composants manquants dans le cache. Lancez 'gwine --download-components' avec une connexion internet pour préparer le cache."
        fi

        # Vrai premier lancement (cache vide) : tenter le pack cache
        # pré-construit (un seul download CDN) avant l'unitaire
        if gwine_cache_essentially_empty && download_cache_bundle; then
            if local_cache_incomplete; then
                # Bundle plus ancien que les versions attendues : compléter
                # par le téléchargement unitaire des éléments manquants
                download_missing_components
            fi
        else
            echo ""
            echo "Certains composants sont manquants dans ~/.cache/gwine/components/"
            echo "Ils seront téléchargés automatiquement..."
            echo ""
            download_missing_components
        fi
    fi
}

# Liste les composants gwine en retard, sans rien télécharger ni installer.
# Une ligne par composant : `component|clé|version_actuelle|version_disponible`
# (version actuelle vide = composant absent). Utilisé par `gwine --init --check`
# et par Gablue Manager pour annoncer les mises à jour sans les appliquer.
# Retourne 0 si au moins un composant est en retard, 1 si tout est à jour,
# 2 si le réseau (ou une version publiée) ne peut pas être obtenu.
components_outdated_list() {
    if ! curl -s --max-time 5 https://github.com > /dev/null 2>&1; then
        return 2
    fi

    local found=1

    # Cache de base incomplet (runner, Mono/Gecko, wincomponents, dossiers
    # extraits partiels) : une init reste nécessaire même sans version neuve.
    if [ ! -f "$WINE_DIR/bin/wine" ]; then
        echo "component|runner||"
        found=0
    fi
    if local_cache_incomplete 2>/dev/null || \
       ! check_wincomponents_cache >/dev/null 2>&1; then
        echo "component|cache||"
        found=0
    fi

    # Runner gwine
    if [ -f "$WINE_DIR/bin/wine" ]; then
        local latest_runner current_runner
        latest_runner=$(get_latest_gwine_version 2>/dev/null) || return 2
        [ -n "$latest_runner" ] || return 2
        current_runner=$(cat "$GWINE_DIR/.version" 2>/dev/null || echo "")
        if [ -z "$current_runner" ] || \
           compare_versions "$latest_runner" "$current_runner"; then
            echo "component|runner|${current_runner}|${latest_runner}"
            found=0
        fi
    fi

    # DXVK (standard ou GPLAsync selon le mode configuré)
    local dxvk_mode dxvk_dir current_dxvk=""
    dxvk_mode=$(get_current_dxvk_mode)
    if [ "$dxvk_mode" = "dxvk-async" ]; then
        local latest_dxvk_async
        latest_dxvk_async=$(get_latest_dxvk_async_version 2>/dev/null) || return 2
        [ -n "$latest_dxvk_async" ] || return 2
        dxvk_dir=$(find_component_dir "$DXVK_ASYNC_CACHE_DIR" "dxvk*gplasync*")
        [ -n "$dxvk_dir" ] && current_dxvk=$(basename "$dxvk_dir" | sed 's/^dxvk-gplasync-//')
        if [ -z "$current_dxvk" ] || [ "$current_dxvk" != "$latest_dxvk_async" ]; then
            echo "component|dxvk|${current_dxvk}|${latest_dxvk_async}"
            found=0
        fi
    else
        local latest_dxvk
        read -r latest_dxvk _ < <(get_latest_dxvk_version) || true
        [ -n "$latest_dxvk" ] || return 2
        dxvk_dir=$(find "$DXVK_CACHE_DIR" -mindepth 1 -maxdepth 1 -type d -name "dxvk-*" 2>/dev/null | grep -v "gplasync\|nvapi" | sort -V | tail -1)
        [ -n "$dxvk_dir" ] && current_dxvk=$(basename "$dxvk_dir" | sed 's/^dxvk-//')
        if [ -z "$current_dxvk" ] || compare_versions "$latest_dxvk" "$current_dxvk"; then
            echo "component|dxvk|${current_dxvk}|${latest_dxvk}"
            found=0
        fi
    fi

    # VKD3D-Proton
    local latest_vkd3d current_vkd3d="" vkd3d_dir
    read -r latest_vkd3d _ < <(get_latest_vkd3d_version) || true
    [ -n "$latest_vkd3d" ] || return 2
    vkd3d_dir=$(find_component_dir "$VKD3D_CACHE_DIR" "vkd3d-proton-*")
    [ -n "$vkd3d_dir" ] && current_vkd3d=$(basename "$vkd3d_dir" | sed 's/^vkd3d-proton-//')
    if [ -z "$current_vkd3d" ] || compare_versions "$latest_vkd3d" "$current_vkd3d"; then
        echo "component|vkd3d|${current_vkd3d}|${latest_vkd3d}"
        found=0
    fi

    # D7VK
    local latest_d7vk current_d7vk="" d7vk_dir
    latest_d7vk=$(get_latest_d7vk_version 2>/dev/null) || return 2
    [ -n "$latest_d7vk" ] || return 2
    d7vk_dir=$(find_component_dir "$D7VK_CACHE_DIR" "d7vk-*")
    [ -n "$d7vk_dir" ] && current_d7vk=$(basename "$d7vk_dir" | sed 's/^d7vk-//')
    if [ -z "$current_d7vk" ] || compare_versions "$latest_d7vk" "$current_d7vk"; then
        echo "component|d7vk|${current_d7vk}|${latest_d7vk}"
        found=0
    fi

    # Runtime de profil CPU
    local latest_linuwux current_linuwux=""
    latest_linuwux=$(get_latest_linuwux_version 2>/dev/null) || return 2
    [ -n "$latest_linuwux" ] || return 2
    current_linuwux=$(get_linuwux_cached_version)
    if [ -z "$current_linuwux" ] || compare_versions "$latest_linuwux" "$current_linuwux"; then
        echo "component|linuwux|${current_linuwux}|${latest_linuwux}"
        found=0
    fi

    # DXVK-NVAPI (NVIDIA uniquement)
    if is_nvidia_gpu; then
        local latest_nvapi current_nvapi="" nvapi_dir
        latest_nvapi=$(get_latest_dxvk_nvapi_version 2>/dev/null) || return 2
        [ -n "$latest_nvapi" ] || return 2
        nvapi_dir=$(find_component_dir "$DXVK_NVAPI_CACHE_DIR" "dxvk-nvapi-*")
        [ -n "$nvapi_dir" ] && current_nvapi=$(basename "$nvapi_dir" | sed 's/^dxvk-nvapi-v//; s/^dxvk-nvapi-//')
        if [ -z "$current_nvapi" ] || compare_versions "$latest_nvapi" "$current_nvapi"; then
            echo "component|nvapi|${current_nvapi}|${latest_nvapi}"
            found=0
        fi
    fi

    return $found
}

# Indique si un composant est absent ou plus récent que ce qui est en cache :
# runner gwine, DXVK (ou GPLAsync selon le mode), VKD3D-Proton, D7VK,
# DXVK-NVAPI (NVIDIA), Mono/Gecko et wincomponents.
# Sert à `gwine --init` : sans nouveau composant, réinitialiser le préfixe est
# inutile (seul `--force` le fait explicitement).
# Retourne 0 si une init est nécessaire, 1 si tout est à jour.
# Pas de réseau ou version non résolue : retourne 0 (impossible de conclure,
# comportement historique de --init).
components_update_available() {
    if ! curl -s --max-time 5 https://github.com > /dev/null 2>&1; then
        return 0
    fi

    # Runner ou cache incomplets : il y a quelque chose à (re)télécharger
    [ -f "$WINE_DIR/bin/wine" ] || return 0
    local_cache_incomplete && return 0
    check_wincomponents_cache >/dev/null 2>&1 || return 0

    # Runner gwine
    local latest_runner current_runner
    latest_runner=$(get_latest_gwine_version)
    current_runner=$(cat "$GWINE_DIR/.version" 2>/dev/null || echo "")
    if [ -z "$latest_runner" ] || [ -z "$current_runner" ] || \
       compare_versions "$latest_runner" "$current_runner"; then
        return 0
    fi

    # DXVK (standard ou GPLAsync selon le mode configuré)
    local dxvk_mode dxvk_dir current_dxvk=""
    dxvk_mode=$(get_current_dxvk_mode)
    if [ "$dxvk_mode" = "dxvk-async" ]; then
        local latest_dxvk_async
        latest_dxvk_async=$(get_latest_dxvk_async_version)
        dxvk_dir=$(find_component_dir "$DXVK_ASYNC_CACHE_DIR" "dxvk*gplasync*")
        [ -n "$dxvk_dir" ] && current_dxvk=$(basename "$dxvk_dir" | sed 's/^dxvk-gplasync-//')
        if [ -z "$latest_dxvk_async" ] || [ "$current_dxvk" != "$latest_dxvk_async" ]; then
            return 0
        fi
    else
        local latest_dxvk
        # Format de sortie : "version source" (source ignorée ici)
        read -r latest_dxvk _ < <(get_latest_dxvk_version) || true
        dxvk_dir=$(find "$DXVK_CACHE_DIR" -mindepth 1 -maxdepth 1 -type d -name "dxvk-*" 2>/dev/null | grep -v "gplasync\|nvapi" | sort -V | tail -1)
        [ -n "$dxvk_dir" ] && current_dxvk=$(basename "$dxvk_dir" | sed 's/^dxvk-//')
        if [ -z "$latest_dxvk" ] || compare_versions "$latest_dxvk" "$current_dxvk"; then
            return 0
        fi
    fi

    # VKD3D-Proton
    local latest_vkd3d current_vkd3d="" vkd3d_dir
    read -r latest_vkd3d _ < <(get_latest_vkd3d_version) || true
    vkd3d_dir=$(find_component_dir "$VKD3D_CACHE_DIR" "vkd3d-proton-*")
    [ -n "$vkd3d_dir" ] && current_vkd3d=$(basename "$vkd3d_dir" | sed 's/^vkd3d-proton-//')
    if [ -z "$latest_vkd3d" ] || compare_versions "$latest_vkd3d" "$current_vkd3d"; then
        return 0
    fi

    # D7VK
    local latest_d7vk current_d7vk="" d7vk_dir
    latest_d7vk=$(get_latest_d7vk_version)
    d7vk_dir=$(find_component_dir "$D7VK_CACHE_DIR" "d7vk-*")
    [ -n "$d7vk_dir" ] && current_d7vk=$(basename "$d7vk_dir" | sed 's/^d7vk-//')
    if [ -z "$latest_d7vk" ] || compare_versions "$latest_d7vk" "$current_d7vk"; then
        return 0
    fi

    # Runtime de profil CPU
    local latest_linuwux current_linuwux=""
    latest_linuwux=$(get_latest_linuwux_version)
    current_linuwux=$(get_linuwux_cached_version)
    if [ -z "$latest_linuwux" ] || [ -z "$current_linuwux" ] || \
       compare_versions "$latest_linuwux" "$current_linuwux"; then
        return 0
    fi

    # DXVK-NVAPI (NVIDIA uniquement)
    if is_nvidia_gpu; then
        local latest_nvapi current_nvapi="" nvapi_dir
        latest_nvapi=$(get_latest_dxvk_nvapi_version)
        nvapi_dir=$(find_component_dir "$DXVK_NVAPI_CACHE_DIR" "dxvk-nvapi-*")
        [ -n "$nvapi_dir" ] && current_nvapi=$(basename "$nvapi_dir" | sed 's/^dxvk-nvapi-v//; s/^dxvk-nvapi-//')
        if [ -z "$latest_nvapi" ] || compare_versions "$latest_nvapi" "$current_nvapi"; then
            return 0
        fi
    fi

    return 1
}

auto_update_components() {
    local need_download=false
    local has_network=false
    
    local has_runner=false
    local has_dxvk=false
    local has_vkd3d=false
    local has_d7vk=false
    local has_linuwux=false
    local needs_d7vk_update=false
    local latest_d7vk=""
    
    # Obtenir le mode DXVK actuel (standard ou async)
    local dxvk_mode
    dxvk_mode=$(get_current_dxvk_mode)
    
    [ -d "$WINE_DIR" ] && [ -f "$WINE_DIR/bin/wine" ] && has_runner=true
    # Dossier présent mais incomplet (extraction partielle) = purgé pour forcer
    # le re-téléchargement, même si la version est déjà la dernière
    local dxvk_dir=""
    if [ "$dxvk_mode" = "dxvk-async" ]; then
        dxvk_dir=$(find_component_dir "$DXVK_ASYNC_CACHE_DIR" "dxvk*gplasync*")
    else
        dxvk_dir=$(find "$DXVK_CACHE_DIR" -mindepth 1 -maxdepth 1 -type d -name "dxvk-*" 2>/dev/null | grep -v "gplasync\|nvapi" | sort -V | tail -1)
    fi
    if [ -n "$dxvk_dir" ]; then
        if component_dir_complete "$dxvk_dir" "dxgi.dll d3d11.dll"; then
            has_dxvk=true
        else
            echo "Dossier DXVK incomplet dans le cache ($(basename "$dxvk_dir")), purge..."
            rm -rf "$dxvk_dir"
        fi
    fi
    
    local vkd3d_dir
    vkd3d_dir=$(find_component_dir "$VKD3D_CACHE_DIR" "vkd3d-proton-*")
    if [ -n "$vkd3d_dir" ]; then
        if component_dir_complete "$vkd3d_dir" "d3d12.dll"; then
            has_vkd3d=true
        else
            echo "Dossier VKD3D-Proton incomplet dans le cache ($(basename "$vkd3d_dir")), purge..."
            rm -rf "$vkd3d_dir"
        fi
    fi

    # D7VK est absent de la détection de version historique : une version en
    # retard n'y déclenchait aucun téléchargement, `--init` réinstallait le
    # cache existant et Gablue Manager continuait d'annoncer « D7VK 2.3 → 2.4 »
    # après chaque init (vécu 02/12/2026).
    local d7vk_dir
    d7vk_dir=$(find_component_dir "$D7VK_CACHE_DIR" "d7vk-*")
    if [ -n "$d7vk_dir" ]; then
        if component_dir_complete "$d7vk_dir" "ddraw.dll"; then
            has_d7vk=true
        else
            echo "Dossier D7VK incomplet dans le cache ($(basename "$d7vk_dir")), purge..."
            rm -rf "$d7vk_dir"
        fi
    fi

    if find_linuwux_so >/dev/null 2>&1; then
        has_linuwux=true
    else
        local linuwux_dir
        linuwux_dir=$(find_component_dir "$LINUWUX_CACHE_DIR" "linuwux-*" 2>/dev/null || true)
        if [ -n "$linuwux_dir" ]; then
            echo "Runtime de profil CPU incomplet dans le cache ($(basename "$linuwux_dir")), purge..."
            rm -rf "$linuwux_dir"
        fi
    fi

    if curl -s --max-time 5 https://github.com > /dev/null 2>&1; then
        has_network=true
    fi

    # D7VK : absent ou plus récent que le cache → téléchargement. Évalué hors
    # du bloc « tout est présent » ci-dessous pour que le mode DXVK async
    # (qui ne passe pas par download_updated_dxvk_vkd3d) le prenne aussi.
    if [ "$has_network" = true ] && [ "$has_d7vk" = true ]; then
        local current_d7vk=""
        d7vk_dir=$(find_component_dir "$D7VK_CACHE_DIR" "d7vk-*")
        [ -n "$d7vk_dir" ] && current_d7vk=$(basename "$d7vk_dir" | sed 's/^d7vk-//')
        latest_d7vk=$(get_latest_d7vk_version)
        if [ -n "$latest_d7vk" ] && compare_versions "$latest_d7vk" "$current_d7vk"; then
            needs_d7vk_update=true
        fi
    fi

    if [ "$has_runner" = false ] || [ "$has_dxvk" = false ] || \
       [ "$has_vkd3d" = false ] || [ "$has_d7vk" = false ] || \
       [ "$needs_d7vk_update" = true ]; then
        need_download=true
        
        if [ "$has_network" = false ]; then
            error_exit "Composants manquants et pas de connexion réseau disponible"
        fi
    fi
    
    if [ "$need_download" = false ] && [ "$has_network" = true ]; then
        local latest_runner
        local current_runner_version
        
        latest_runner=$(get_latest_gwine_version)
        current_runner_version=$(cat "$GWINE_DIR/.version" 2>/dev/null || echo "")
        
        if [ "$dxvk_mode" = "dxvk-async" ]; then
            local latest_dxvk
            latest_dxvk=$(get_latest_dxvk_async_version)
            local current_dxvk=""
            local dxvk_folder
            dxvk_folder=$(find "$DXVK_ASYNC_CACHE_DIR" -maxdepth 1 -type d -name "dxvk*gplasync*" 2>/dev/null | sort -V | tail -1)
            [ -n "$dxvk_folder" ] && current_dxvk=$(basename "$dxvk_folder" | sed 's/^dxvk-gplasync-//')
        else
            local latest_dxvk
            # Format de sortie : "version source" (source ignorée ici)
            read -r latest_dxvk _ < <(get_latest_dxvk_version) || true
            local current_dxvk=""
            local dxvk_folder
            dxvk_folder=$(find "$DXVK_CACHE_DIR" -maxdepth 1 -type d -name "dxvk-*" 2>/dev/null | grep -v "gplasync\|nvapi" | sort -V | tail -1)
            [ -n "$dxvk_folder" ] && current_dxvk=$(basename "$dxvk_folder" | sed 's/^dxvk-//')
        fi
        
        local latest_vkd3d
        # Format de sortie : "version source" (source ignorée ici)
        read -r latest_vkd3d _ < <(get_latest_vkd3d_version) || true
        
        local current_vkd3d=""
        local vkd3d_folder
        vkd3d_folder=$(find "$VKD3D_CACHE_DIR" -maxdepth 1 -type d -name "vkd3d-proton-*" 2>/dev/null | sort -V | tail -1)
        [ -n "$vkd3d_folder" ] && current_vkd3d=$(basename "$vkd3d_folder" | sed 's/^vkd3d-proton-//')
        
        if [ -n "$latest_runner" ] && [ -n "$current_runner_version" ]; then
            if compare_versions "$latest_runner" "$current_runner_version"; then
                need_download=true
            fi
        elif [ -z "$current_runner_version" ]; then
            need_download=true
        fi
        
        if [ -n "$latest_dxvk" ]; then
            if [ "$dxvk_mode" = "dxvk-async" ]; then
                if [ -z "$current_dxvk" ] || [ "$current_dxvk" != "$latest_dxvk" ]; then
                    need_download=true
                fi
            else
                if [ -z "$current_dxvk" ] || compare_versions "$latest_dxvk" "$current_dxvk"; then
                    need_download=true
                fi
            fi
        fi
        
        if [ -n "$latest_vkd3d" ]; then
            if [ -z "$current_vkd3d" ] || compare_versions "$latest_vkd3d" "$current_vkd3d"; then
                need_download=true
            fi
        fi
        
        local latest_linuwux current_linuwux=""
        latest_linuwux=$(get_latest_linuwux_version)
        current_linuwux=$(get_linuwux_cached_version)
        if [ -n "$latest_linuwux" ]; then
            if [ -z "$current_linuwux" ] || compare_versions "$latest_linuwux" "$current_linuwux"; then
                need_download=true
            fi
        fi

        # Runtime Artifact (Artitux) : même logique que LinUwUx, deux
        # composants distincts cohabitent dans le cache.
        local latest_artitux current_artitux=""
        latest_artitux=$(get_latest_artitux_version)
        current_artitux=$(get_artitux_cached_version)
        if [ -n "$latest_artitux" ]; then
            if [ -z "$current_artitux" ] || compare_versions "$latest_artitux" "$current_artitux"; then
                need_download=true
            fi
        fi

        if is_nvidia_gpu; then
            local latest_nvapi
            latest_nvapi=$(get_latest_dxvk_nvapi_version)
            local current_nvapi=""
            local nvapi_folder
            nvapi_folder=$(find "$DXVK_NVAPI_CACHE_DIR" -maxdepth 1 -type d -name "dxvk-nvapi-*" 2>/dev/null | sort -V | tail -1)
            [ -n "$nvapi_folder" ] && current_nvapi=$(basename "$nvapi_folder" | sed 's/^dxvk-nvapi-v//; s/^dxvk-nvapi-//')
            
            if [ -n "$latest_nvapi" ]; then
                if [ -z "$current_nvapi" ] || compare_versions "$latest_nvapi" "$current_nvapi"; then
                    need_download=true
                fi
            fi
        fi
    fi
    
    if [ "$need_download" = true ]; then
        echo "Téléchargement des composants..."
        
        if [ "$has_runner" = false ]; then
                echo "  - Installation de gwine..."
                download_gwine "force" "true" || error_exit "Échec du téléchargement de gwine"
        elif [ "$has_network" = true ]; then
                download_gwine "false" "true"
        fi
        
        if [ "$dxvk_mode" = "dxvk-async" ]; then
            if [ "$has_dxvk" = false ] || [ "$has_vkd3d" = false ]; then
                echo "  - Installation de DXVK-GPLAsync/VKD3D..."
                download_dxvk_async "force" "true" || error_exit "Échec du téléchargement de DXVK-GPLAsync"
                download_vkd3d "force" || error_exit "Échec du téléchargement de VKD3D"
            elif [ "$has_network" = true ]; then
                download_dxvk_async "false" "true"
                download_vkd3d "false"
            fi
        else
            if [ "$has_dxvk" = false ] || [ "$has_vkd3d" = false ]; then
                echo "  - Installation de DXVK/VKD3D..."
                download_updated_dxvk_vkd3d --no-confirm || error_exit "Échec du téléchargement de DXVK/VKD3D"
            elif [ "$has_network" = true ]; then
                download_updated_dxvk_vkd3d --no-confirm
            fi
        fi

        # D7VK est aussi géré par download_updated_dxvk_vkd3d en mode standard ;
        # l'appel reste nécessaire en mode DXVK async et pour un D7VK seul en
        # retard. Idempotent : version déjà en cache = no-op.
        if [ "$has_d7vk" = false ] || [ "$needs_d7vk_update" = true ]; then
            echo "  - Installation de D7VK..."
            if [ -n "$latest_d7vk" ]; then
                download_d7vk "$latest_d7vk" || error_exit "Échec du téléchargement de D7VK"
            else
                download_d7vk --no-confirm || error_exit "Échec du téléchargement de D7VK"
            fi
        fi
    else
        echo "Composants à jour, utilisation des versions locales"
    fi

    # Le runtime de profil CPU n'est pas un composant du préfixe : il est
    # récupéré dans le cache même quand aucun autre téléchargement n'est requis.
    if [ "$has_linuwux" = false ] || [ "$need_download" = true ]; then
        if [ "$has_network" = true ]; then
            download_linuwux --no-confirm || true
        fi
    fi

    # Idem pour Artitux (releases Artifact) : composant séparé, téléchargé
    # seulement s'il manque ou qu'une version plus récente existe.
    local has_artitux_now=false
    find_artitux_so >/dev/null 2>&1 && has_artitux_now=true
    if [ "$has_artitux_now" = false ] || [ "$need_download" = true ]; then
        if [ "$has_network" = true ]; then
            download_artitux --no-confirm || true
        fi
    fi
}

prepare_full_offline_cache() {
    echo "Préparation du cache complet pour le mode offline..."
    echo ""

    # Tenter d'abord le pack cache pré-construit (repo gwine-cache, release
    # hebdomadaire) : un seul download remplace la majorité du téléchargement
    # unitaire. Les étapes suivantes ne retéléchargent que les composants
    # plus récents que le pack (ou absents si le pack est indisponible).
    download_cache_bundle || true
    echo ""

    local failed=false

    echo "1. Préparation du runner gwine..."
    echo ""
    
    # Seul le runner gwine est pré-caché.
    if ! download_gwine "false" "true"; then
        echo "      ⚠️ Échec du téléchargement/mise à jour de gwine"
        failed=true
    fi
    echo ""
    
    echo "2. Préparation de Wine Mono et Gecko..."
    local WINE_CACHE="$COMPONENTS_DIR/wine-cache"
    ensure_dir "$WINE_CACHE"
    
    local MONO_VER="11.3.0"
    local GECKO_VER="2.47.4"
    local MONO_URL="https://dl.winehq.org/wine/wine-mono/${MONO_VER}/wine-mono-${MONO_VER}-x86.msi"
    local GECKO_URL="https://dl.winehq.org/wine/wine-gecko/${GECKO_VER}/wine-gecko-${GECKO_VER}-x86_64.msi"
    local GECKO32_URL="https://dl.winehq.org/wine/wine-gecko/${GECKO_VER}/wine-gecko-${GECKO_VER}-x86.msi"
    
    local mono_file="$WINE_CACHE/wine-mono-${MONO_VER}-x86.msi"
    local gecko64_file="$WINE_CACHE/wine-gecko-${GECKO_VER}-x86_64.msi"
    local gecko32_file="$WINE_CACHE/wine-gecko-${GECKO_VER}-x86.msi"
    
    # Supprimer les anciennes versions pour éviter l'accumulation
    shopt -s nullglob
    for old in "$WINE_CACHE"/wine-mono-*.msi; do
        [ "$(basename "$old")" != "wine-mono-${MONO_VER}-x86.msi" ] && rm -f "$old"
    done
    for old in "$WINE_CACHE"/wine-gecko-*.msi; do
        [ "$(basename "$old")" != "wine-gecko-${GECKO_VER}-x86_64.msi" ] && \
        [ "$(basename "$old")" != "wine-gecko-${GECKO_VER}-x86.msi" ] && \
        rm -f "$old"
    done
    shopt -u nullglob

    # Purger les .msi corrompus d'un téléchargement interrompu (force le re-téléchargement)
    local msi
    for msi in "$mono_file" "$gecko64_file" "$gecko32_file"; do
        if [ -f "$msi" ] && ! validate_archive "$msi"; then
            echo "   ⚠️ $(basename "$msi") corrompu, re-téléchargement..."
            rm -f "$msi"
        fi
    done

    if [ ! -f "$mono_file" ]; then
        echo "   Téléchargement de Wine Mono..."
        if download_archive "$MONO_URL" "$mono_file" "Wine Mono"; then
            echo "   ✓ Wine Mono téléchargé"
        else
            echo "   ⚠️ Échec du téléchargement de Wine Mono"
            failed=true
        fi
    else
        echo "   ✓ Wine Mono déjà en cache"
    fi

    if [ ! -f "$gecko64_file" ]; then
        echo "   Téléchargement de Wine Gecko (x64)..."
        if download_archive "$GECKO_URL" "$gecko64_file" "Wine Gecko (x64)"; then
            echo "   ✓ Wine Gecko (x64) téléchargé"
        else
            echo "   ⚠️ Échec du téléchargement de Wine Gecko (x64)"
            failed=true
        fi
    else
        echo "   ✓ Wine Gecko (x64) déjà en cache"
    fi

    if [ ! -f "$gecko32_file" ]; then
        echo "   Téléchargement de Wine Gecko (x86)..."
        if download_archive "$GECKO32_URL" "$gecko32_file" "Wine Gecko (x86)"; then
            echo "   ✓ Wine Gecko (x86) téléchargé"
        else
            echo "   ⚠️ Échec du téléchargement de Wine Gecko (x86)"
            failed=true
        fi
    else
        echo "   ✓ Wine Gecko (x86) déjà en cache"
    fi
    echo ""
    
    echo "3. Préparation de DXVK et VKD3D-Proton..."
    echo "   3a. DXVK standard..."
    if ! download_updated_dxvk_vkd3d --no-confirm; then
        echo "   ⚠️ Échec du téléchargement de DXVK/VKD3D-Proton"
        failed=true
    fi
    
    echo "   3b. DXVK-GPLAsync..."
    if ! download_dxvk_async "false" "true"; then
        echo "   ⚠️ Échec du téléchargement de DXVK-GPLAsync"
        failed=true
    fi
    echo ""
    
    echo "4. Préparation de DXVK-NVAPI..."
    
    # Toujours télécharger DXVK-NVAPI pour un cache portable (pack offline / ISO)
    # déployable sur une machine NVIDIA, indépendamment du GPU de la machine
    # qui construit le cache. L'installation dans le préfixe reste conditionnée
    # au GPU (voir install_dxvk_nvapi).
    echo "   Téléchargement/mise à jour de DXVK-NVAPI..."
    if ! download_dxvk_nvapi --no-confirm 2>/dev/null; then
        echo "   ⚠️ Échec du téléchargement de DXVK-NVAPI"
        failed=true
    fi
    echo ""
    
    echo "5. Préparation des runtimes de profil (LinUwUx, Artitux)..."
    if ! download_linuwux --no-confirm 2>/dev/null; then
        echo "   ⚠️ Échec du téléchargement du runtime de profil CPU"
        failed=true
    fi
    if ! download_artitux --no-confirm 2>/dev/null; then
        echo "   ⚠️ Échec du téléchargement d'Artitux"
        failed=true
    fi
    echo ""

    echo "6. Préparation des composants Windows..."
    if ! prepare_wincomponents_cache; then
        echo "   ⚠️ Échec du téléchargement des composants Windows"
        failed=true
    fi
    echo ""
    
    echo "=========================================="
    if [ "$failed" = true ]; then
        echo "⚠️  Certains composants n'ont pas pu être téléchargés"
        echo "Le mode offline pourrait ne pas fonctionner correctement"
        return 1
    else
        echo "✓ Tous les composants sont prêts pour le mode offline"
        echo "Vous pouvez maintenant utiliser 'gwine --init --offline'"
        return 0
    fi
}

# =============================================================================
# Détection automatique du mode offline (first-run sans connexion)
# =============================================================================

# Vérifie si le cache local contient le minimum requis pour un --init --offline
# complet : runner archive + mono/gecko + wincomponents.
# Retourne 0 si le cache est prêt pour l'offline, 1 sinon.
gablue_offline_cache_ready() {
    # Runner gwine (archive .tar.xz dans le cache)
    if [ ! -d "$COMPONENTS_DIR/gwine" ] || \
       [ -z "$(ls -A "$COMPONENTS_DIR/gwine"/gwine-*.tar.xz 2>/dev/null)" ]; then
        return 1
    fi

    # Wine Mono et Gecko (archives .msi)
    local WINE_CACHE="$COMPONENTS_DIR/wine-cache"
    local mono_count gecko64_count gecko32_count
    mono_count=$(find "$WINE_CACHE" -maxdepth 1 -name "wine-mono-*-x86.msi" 2>/dev/null | wc -l)
    gecko64_count=$(find "$WINE_CACHE" -maxdepth 1 -name "wine-gecko-*-x86_64.msi" 2>/dev/null | wc -l)
    gecko32_count=$(find "$WINE_CACHE" -maxdepth 1 -name "wine-gecko-*-x86.msi" 2>/dev/null | wc -l)
    if [ "$mono_count" -eq 0 ] || [ "$gecko64_count" -eq 0 ] || [ "$gecko32_count" -eq 0 ]; then
        return 1
    fi

    # Composants Windows (wincomponents)
    if [ ! -d "$CACHE_DIR/wincomponents" ]; then
        return 1
    fi
    if command -v check_wincomponents_cache &>/dev/null; then
        if ! check_wincomponents_cache 2>/dev/null; then
            return 1
        fi
    else
        # Fonction absente = pas de vérification fine, on accepte
        :
    fi

    return 0
}
