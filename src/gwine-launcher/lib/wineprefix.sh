#!/bin/bash

################################################################################
# wineprefix.sh - Gestion du préfixe Wine (création, init, DLLs, configuration)
################################################################################

# =============================================================================
# Gestion du préfixe Wine
# =============================================================================

# Sauvegarde le préfixe Wine existant
# Usage: backup_wineprefix [suffix]
# Paramètres:
#   suffix : Suffixe optionnel pour le nom du backup (défaut: timestamp)
# Définit la variable globale PREFIX_BACKUP_PATH avec le chemin du backup
# Retourne 0 si succès ou si pas de préfixe à sauvegarder, 1 si échec
backup_wineprefix() {
    local suffix="${1:-$(date +%Y%m%d_%H%M%S)}"
    local backup_dir="$HOME_REAL/Windows/Prefix.backup.$suffix"
    
    if [ -d "$WINEPREFIX" ]; then
        if mv "$WINEPREFIX" "$backup_dir" 2>/dev/null; then
            export PREFIX_BACKUP_PATH="$backup_dir"
            return 0
        else
            echo "Erreur: Impossible de sauvegarder le préfixe"
            return 1
        fi
    fi
    
    return 0
}

# Restaure le préfixe Wine depuis le backup
# Usage: restore_wineprefix [backup_path]
# Paramètres:
#   backup_path : Chemin du backup (défaut: utilise PREFIX_BACKUP_PATH)
# Retourne 0 si succès ou si pas de backup, 1 si échec
restore_wineprefix() {
    local backup_path="${1:-${PREFIX_BACKUP_PATH:-}}"
    
    if [ -z "$backup_path" ] || [ ! -d "$backup_path" ]; then
        return 0
    fi
    
    echo ""
    echo "⚠️  Restauration de l'ancien préfixe..."
    
    # Supprimer le préfixe incomplet s'il existe
    if [ -d "$WINEPREFIX" ]; then
        rm -rf "$WINEPREFIX" 2>/dev/null || true
    fi
    
    # Restaurer depuis le backup
    if mv -T "$backup_path" "$WINEPREFIX" 2>/dev/null; then
        echo "Ancien préfixe restauré: $WINEPREFIX"
        return 0
    else
        # Essayer la méthode classique si mv -T échoue
        rm -rf "$WINEPREFIX" 2>/dev/null || true
        if mv "$backup_path" "$WINEPREFIX" 2>/dev/null; then
            echo "Ancien préfixe restauré: $WINEPREFIX"
            return 0
        else
            echo "ERREUR: Impossible de restaurer le backup !"
            echo "Backup disponible dans: $backup_path"
            return 1
        fi
    fi
}

# Initialise un préfixe Wine avec wineboot --init
# Désactive mscoree et mshtml pour éviter les fenêtres de dialogue Mono/Gecko
# Crée le symlink drive_c/users -> ~/Windows/UserData AVANT wineboot pour que
# la structure steamuser (Desktop, Documents, Saved Games...) soit créée directement
# dans ~/Windows/UserData au lieu d'être perdue lors du remplacement ultérieur
wineboot_init_prefix() {
    mkdir -p "$WINEPREFIX"
    
    # Créer le symlink users -> ~/Windows/UserData avant wineboot
    # pour que wineboot peuple UserData directement
    local users_link="$WINEPREFIX/drive_c/users"
    local users_target="$HOME_REAL/Windows/UserData"
    mkdir -p "$users_target" "$WINEPREFIX/drive_c"
    if [ ! -L "$users_link" ] || [ "$(readlink "$users_link")" != "$users_target" ]; then
        merge_profile_dir "$users_link" "$users_target"
        rm -rf "$users_link" 2>/dev/null || true
        ln -sf "$users_target" "$users_link"
    fi
    
    if ! WINEDLLOVERRIDES="mscoree,mshtml=" WINEPREFIX="$WINEPREFIX" "$WINE_BIN" wineboot --init >/dev/null 2>&1; then
        echo "Erreur: échec de wineboot --init pour $WINEPREFIX"
        return 1
    fi
    WINEPREFIX="$WINEPREFIX" "$WINE_BIN" reg add 'HKEY_CURRENT_USER\Software\Wine\DllOverrides' /v "mscoree" /d native,builtin /f >/dev/null 2>&1 || true
    WINEPREFIX="$WINEPREFIX" "$WINE_BIN" reg add 'HKEY_CURRENT_USER\Software\Wine\DllOverrides' /v "winemenubuilder.exe" /d "" /f >/dev/null 2>&1 || true
    # Réparer les symlinks Temp AVANT toute installation (msiexec/advpack écrit dans %TEMP%).
    # Le dossier users est un symlink vers ~/Windows/UserData (souvent sync via Syncthing),
    # un symlink Temp cassé (target ~/.cache/gwine/temp supprimé) survivrait à wineboot et
    # ferait échouer install_wine_mono_gecko avec "Can't get temp ini file path".
    setup_wine_temp_symlinks "$WINEPREFIX"
    install_icu68_dlls
}

# Vérifie que Wine est disponible et exécutable
# Usage: require_wine [custom_message]
require_wine() {
    local custom_msg="${1:-}"
    
    if [ ! -x "$WINE_BIN" ]; then
        if [ -n "$custom_msg" ]; then
            error_exit "$custom_msg"
        else
            error_exit "Wine introuvable: $WINE_BIN"
        fi
    fi
}

# Configure la structure des dossiers Windows avec liens symboliques
# Si USE_BIND_MOUNTS est true, ne crée pas de symlinks (bind mounts gérés par sandbox)
setup_windows_directories() {
    local target_prefix="${1:-$WINEPREFIX}"

    echo "Configuration de la structure des dossiers Windows..."
    
    # Créer les dossiers utilisateur dans ~/Windows/
    for dir in UserData SteamData Games Applications; do
        if [ ! -e "$HOME_REAL/Windows/$dir" ] && [ ! -L "$HOME_REAL/Windows/$dir" ]; then
            if ! mkdir -p "$HOME_REAL/Windows/$dir"; then
                echo "Erreur: Impossible de créer le dossier $HOME_REAL/Windows/$dir"
                return 1
            fi
        fi
    done
    
    # Si on utilise les bind mounts (par défaut) ET le sandbox est activé, 
    # on crée quand même les symlinks comme fallback
    # Les bind mounts dans bwrap masqueront les symlinks, mais si on lance
    # sans bwrap (2ème instance avec wineserver existant), les symlinks fonctionneront
    if [ "${USE_BIND_MOUNTS:-true}" = "true" ] && [ "${nosandbox_mode:-false}" != "true" ]; then
        # Toujours créer les symlinks, même avec bind mounts
        # Les bind mounts sont prioritaires dans bwrap, les symlinks servent de fallback
        echo "Configuration des dossiers Windows..."
    fi
    
    # Créer les liens symboliques depuis le préfixe vers ~/Windows/
    
    # users -> ~/Windows/UserData
    local users_link="$target_prefix/drive_c/users"
    local users_target="$HOME_REAL/Windows/UserData"
    if [ -L "$users_link" ] && [ "$(readlink "$users_link")" = "$users_target" ]; then
        : # déjà correct, ne rien faire
    else
        merge_profile_dir "$users_link" "$users_target"
        rm -rf "$users_link" 2>/dev/null || true
        if ! ln -sf "$users_target" "$users_link"; then
            echo "Erreur: Échec de création du lien symbolique users"
            return 1
        fi
    fi
    
    # ProgramData/Steam -> ~/Windows/SteamData
    if ! mkdir -p "$target_prefix/drive_c/ProgramData/"; then
        echo "Erreur: Impossible de créer ProgramData"
        return 1
    fi
    if [ -e "$target_prefix/drive_c/ProgramData/Steam" ] || [ -L "$target_prefix/drive_c/ProgramData/Steam" ]; then
        merge_profile_dir "$target_prefix/drive_c/ProgramData/Steam" "$HOME_REAL/Windows/SteamData"
        rm -rf "$target_prefix/drive_c/ProgramData/Steam"
    fi
    if ! ln -sf "$HOME_REAL/Windows/SteamData" "$target_prefix/drive_c/ProgramData/Steam"; then
        echo "Erreur: Échec de création du lien symbolique Steam"
        return 1
    fi
    
    # drive_c/Applications -> ~/Windows/Applications
    if [ -e "$target_prefix/drive_c/Applications" ] || [ -L "$target_prefix/drive_c/Applications" ]; then
        merge_profile_dir "$target_prefix/drive_c/Applications" "$HOME_REAL/Windows/Applications"
        rm -rf "$target_prefix/drive_c/Applications"
    fi
    if ! ln -sf "$HOME_REAL/Windows/Applications" "$target_prefix/drive_c/Applications"; then
        echo "Erreur: Échec de création du lien symbolique Applications"
        return 1
    fi
    
    # drive_c/Games -> ~/Windows/Games
    if [ -e "$target_prefix/drive_c/Games" ] || [ -L "$target_prefix/drive_c/Games" ]; then
        merge_profile_dir "$target_prefix/drive_c/Games" "$HOME_REAL/Windows/Games"
        rm -rf "$target_prefix/drive_c/Games"
    fi
    if ! ln -sf "$HOME_REAL/Windows/Games" "$target_prefix/drive_c/Games"; then
        echo "Erreur: Échec de création du lien symbolique Games"
        return 1
    fi
    
    echo "Structure des dossiers configurée avec succès"
    return 0
}

# Copie la configuration MangoHud — amorçage uniquement
#
# Le fichier du user n'est JAMAIS réécrit : `gwine --init` tourne à chaque
# changement de composant, et `cp -f` effaçait la limite fps, la position et
# les couleurs réglées dans MangoJuice (vécu 15/11/2026). Même règle que les
# saves/extras WGP : l'image propose, le user dispose. Les réglages de gwine
# (layout, limite fps) passent par MANGOHUD_CONFIG, pas par ce fichier.
copy_mangohud_config() {
    local MANGOHUD_CONFIG_DIR="$HOME_REAL/.config/MangoHud"
    local MANGOHUD_CONF_USER="$MANGOHUD_CONFIG_DIR/MangoHud.conf"
    local MANGOHUD_CONF_SOURCE="/usr/share/ublue-os/gablue/MangoHud.conf"
    
    # Créer le dossier de config
    ensure_dir "$MANGOHUD_CONFIG_DIR" "Impossible de créer le dossier $MANGOHUD_CONFIG_DIR"
    
    if [ -f "$MANGOHUD_CONF_USER" ]; then
        echo "Configuration MangoHud existante conservée ($MANGOHUD_CONF_USER)"
        return 0
    fi
    
    # Copier la config depuis ublue-os/gablue si elle existe
    if [ -f "$MANGOHUD_CONF_SOURCE" ]; then
        echo "Copie de la configuration MangoHud depuis $MANGOHUD_CONF_SOURCE..."
        if cp -f "$MANGOHUD_CONF_SOURCE" "$MANGOHUD_CONF_USER"; then
            echo "Configuration MangoHud copiée dans $MANGOHUD_CONF_USER"
        else
            echo "Erreur: Échec de la copie de la configuration MangoHud"
            return 1
        fi
    else
        # Créer un config MangoHud par défaut (fichier absent, cf. plus haut)
        cat > "$MANGOHUD_CONF_USER" << 'EOF'
# MangoHud configuration
fps_limit=0
vsync=0
gl_vsync=0
legacy_layout=false
gpu_stats
cpu_stats
ram
vram
fps
frame_timing
EOF
        echo "Configuration MangoHud créée dans ~/.config/MangoHud/"
    fi
    
    return 0
}

# Déclare un chemin « ignoré » dans la folder Syncthing qui contient un symlink gwine.
# Pourquoi : Syncthing refuse de créer un fichier dont un parent est un symlink
# ("checking parent dirs: traverses symlink"). ~/Windows/UserData étant synchronisé,
# tout fichier indexé par une AUTRE machine sous Temp devient une erreur de pull
# définitive, relancée en boucle (vécu 19/11/2026 : load 444 sur 12 cœurs et ~100 %
# de CPU en continu, 203 .sync-conflict-* bloqués sous AppData/Local/Temp).
#
# Détection : on remonte depuis le chemin jusqu'au marqueur `.stfolder` de la folder
# (aucun effet si Syncthing n'est pas là, et le motif reste relatif à la racine
# réelle, même si la folder est enracinée au-dessus de UserData).
# Propagation : `.stignore` est lui-même synchronisé, donc l'ignore arrive sur toutes
# les machines — d'où le nom d'utilisateur remplacé par `*` (bdc, gab…).
# Aucune suppression : volontairement SANS le préfixe (?d), un chemin ignoré n'est
# ni supprimé ni remplacé localement — le seul risque serait de toucher une save.
gwine_syncthing_ignore() {
    local path="$1"
    local dir root rel line file
    dir=$(realpath -- "$(dirname -- "$path")" 2>/dev/null) || return 0
    root="$dir"
    while [ "$root" != "/" ] && [ ! -d "$root/.stfolder" ]; do
        root=$(dirname -- "$root")
    done
    [ -d "$root/.stfolder" ] || return 0

    rel="${dir#"$root"/}/$(basename -- "$path")"
    rel="${rel#/}"
    line=$(printf '%s\n' "$rel" | sed "s#\(^\|/\)$(whoami)#\1*#")
    file="$root/.stignore"

    if [ -f "$file" ] && grep -qxF -- "$line" "$file"; then
        return 0
    fi
    if printf '%s\n' "$line" >>"$file" 2>/dev/null; then
        echo "Syncthing: '$line' ignoré ($file)"
    fi
    return 0
}

# Configure le registre Wine pour rediriger TEMP/TMP vers un chemin Windows standard
# Les vieux installateurs ne gèrent pas bien les chemins Z:\ (comme 3DMark2000)
setup_wine_temp_symlinks() {
    local target_prefix="${1:-$WINEPREFIX}"
    local username
    username=$(whoami)
    
    mkdir -p "$CACHE_DIR/temp"
    
    local temp_paths=(
        "$target_prefix/drive_c/users/$username/AppData/Local/Temp"
        "$target_prefix/drive_c/users/$username/Temp"
    )
    
    for temp_path in "${temp_paths[@]}"; do
        # Dossier réel (pas un symlink) → remplacer par symlink
        if [ -d "$temp_path" ] && [ ! -L "$temp_path" ]; then
            rm -rf "$temp_path"
        # Symlink cassé (target inexistant, ex. cache ~/.cache/gwine nettoyé mais
        # le symlink Temp persiste dans ~/Windows/UserData sync via Syncthing) → supprimer
        elif [ -L "$temp_path" ] && [ ! -d "$temp_path" ]; then
            rm -f "$temp_path"
        fi
        
        # Créer le symlink si absent
        if [ ! -L "$temp_path" ]; then
            ln -sfn "$CACHE_DIR/temp" "$temp_path"
            echo "Symlink Temp créé: $temp_path -> $CACHE_DIR/temp"
        fi
        # Ce symlink est dans une arborescence synchronisée : le déclarer ignoré
        # côté Syncthing, sinon toute entrée indexée ailleurs sous Temp reste une
        # erreur de pull permanente (cf. gwine_syncthing_ignore).
        gwine_syncthing_ignore "$temp_path"
    done
}

# Fonctions de fix manette (DisableHidraw)
apply_padfix_setting() {
    local SYSTEM_REG="$WINEPREFIX/system.reg"
    
    if [ ! -f "$SYSTEM_REG" ]; then
        echo "Warning: system.reg introuvable, skip du fix manette"
        return 0
    fi
    
    if ! grep -q '\[System\\\\CurrentControlSet\\\\Services\\\\WineBus\]' "$SYSTEM_REG" 2>/dev/null; then
        echo '' >> "$SYSTEM_REG"
        echo '[System\\CurrentControlSet\\Services\\WineBus]' >> "$SYSTEM_REG"
    fi
    
    if [ "$fix_mode" = true ]; then
        if grep -q '"DisableHidraw"' "$SYSTEM_REG" 2>/dev/null; then
            sed -i 's/"DisableHidraw"=dword:00000001/"DisableHidraw"=dword:00000000/' "$SYSTEM_REG"
            echo "Mode fix manette: DisableHidraw=0 (hidraw activé)"
        else
            echo '"DisableHidraw"=dword:00000000' >> "$SYSTEM_REG"
            echo "Mode fix manette: DisableHidraw=0 (hidraw activé)"
        fi
    else
        if grep -q '"DisableHidraw"' "$SYSTEM_REG" 2>/dev/null; then
            sed -i 's/"DisableHidraw"=dword:00000000/"DisableHidraw"=dword:00000001/' "$SYSTEM_REG"
            echo "Mode normal: DisableHidraw=1 (hidraw désactivé par défaut)"
        else
            echo '"DisableHidraw"=dword:00000001' >> "$SYSTEM_REG"
            echo "Mode normal: DisableHidraw=1 (hidraw désactivé par défaut)"
        fi
    fi
}

# Restaurer DisableHidraw après le lancement
restore_padfix_setting() {
    [ "$fix_mode" != true ] && return 0
    
    local SYSTEM_REG="$WINEPREFIX/system.reg"
    
    if [ -f "$SYSTEM_REG" ]; then
        sed -i 's/"DisableHidraw"=dword:00000000/"DisableHidraw"=dword:00000001/' "$SYSTEM_REG"
        echo "Mode fix restauré: DisableHidraw=1"
    fi
}

# Répare les liens DeviceClasses des adaptateurs d'affichage
#
# win32u (link_device) crée la sous-clé `#` (avec Control\Linked=1) des
# interfaces display en REG_OPTION_VOLATILE : au boot suivant le GPU est relu
# depuis le registre sans rejouer link_device, la sous-clé a disparu, SetupDi
# n'énumère plus aucun adaptateur display et wbemprox échoue sur
# Win32_VideoController. Les jeux qui interrogent WMI sans gérer l'échec
# crashent (DOOM 64/KEX : page fault après `SELECT VideoProcessor`, vécu
# 22/12/2026, Wine 11.0.485256). On réécrit ces sous-clés dans system.reg
# avant le lancement ; idempotent (seules les manquantes sont ajoutées).
ensure_display_deviceclass_links() {
    local SYSTEM_REG="$WINEPREFIX/system.reg"

    [ -f "$SYSTEM_REG" ] || return 0

    local added
    added="$(awk -v ts="$(date +%s)" '
        function norm(s) { gsub(/\\\\/, "|", s); return s }
        BEGIN {
            bs = "\\"
            # GUID_DEVINTERFACE_DISPLAY_ADAPTER et GUID_DEVINTERFACE_DISPLAY_DEVICE_ARRIVAL
            want["{1CA05180-A699-450A-9A0C-DE4FBE3DDD89}"] = 1
            want["{5B45201D-F2F2-4F3B-85BB-30FF1F953599}"] = 1
        }
        {
            lines[NR] = $0
            if (/^\[/) {
                raw = $0
                sub(/^\[/, "", raw)
                sub(/\].*$/, "", raw)
                paths[NR] = raw
                npaths[NR] = norm(raw)
            }
        }
        END {
            for (i = 1; i <= NR; i++) {
                if (!(i in npaths)) continue
                present[npaths[i]] = 1
                n = split(npaths[i], p, "|")
                # System|ControlSet001|Control|DeviceClasses|{GUID}|<name>
                if (n == 6 && p[1] == "System" && p[3] == "Control" && p[4] == "DeviceClasses" && (p[5] in want))
                    candidates[i] = 1
            }
            for (i = 1; i <= NR; i++) {
                if (!(i in candidates)) continue
                path = npaths[i]
                if (present[path "|#|Control"]) continue
                instance = ""
                for (j = i + 1; j <= NR && lines[j] != ""; j++) {
                    if (lines[j] ~ /^"DeviceInstance"=/) {
                        instance = lines[j]
                        sub(/^"DeviceInstance"="/, "", instance)
                        sub(/"$/, "", instance)
                        break
                    }
                }
                if (instance == "") continue
                split(path, p, "|")
                guid = p[5]
                inst = instance
                gsub(/\\\\/, "#", inst)
                print ""
                if (!present[path "|#"]) {
                    print "[" paths[i] bs bs "#] " ts
                    print "\"SymbolicLink\"=\"" bs bs bs bs "?" bs bs inst "#" guid "\""
                    print ""
                }
                print "[" paths[i] bs bs "#" bs bs "Control] " ts
                print "\"Linked\"=dword:00000001"
            }
        }
    ' "$SYSTEM_REG")"

    if [ -n "$added" ]; then
        printf '%s\n' "$added" >> "$SYSTEM_REG"
        echo "Liens DeviceClasses display réparés"
    fi
}

# Configure les clés de registre pour SDL Input (DInput/XInput mapping)
# Usage: configure_sdl_input_registry
configure_sdl_input_registry() {
    local SYSTEM_REG="$WINEPREFIX/system.reg"
    
    if [ ! -f "$SYSTEM_REG" ]; then
        echo "Warning: system.reg introuvable, skip de la configuration SDL"
        return 0
    fi
    
    # Utiliser wine reg add pour une modification propre (comme Bottles)
    # EnableSDLInput - Active le backend SDL pour les manettes
    if WINEPREFIX="$WINEPREFIX" "$WINE_BIN" reg add 'HKEY_CURRENT_USER\Software\Wine\Drivers' /v EnableSDLInput /t REG_DWORD /d 1 /f >/dev/null 2>&1; then
        echo "Configuration SDL: EnableSDLInput=1"
    else
        echo "Warning: Échec de la configuration EnableSDLInput"
    fi
    
    # EnableSDLInputMapping - Active le mapping SDL pour les manettes
    if WINEPREFIX="$WINEPREFIX" "$WINE_BIN" reg add 'HKEY_CURRENT_USER\Software\Wine\Drivers' /v EnableSDLInputMapping /t REG_DWORD /d 1 /f >/dev/null 2>&1; then
        echo "Configuration SDL: EnableSDLInputMapping=1"
    else
        echo "Warning: Échec de la configuration EnableSDLInputMapping"
    fi
}

restore_windows_symlinks() {
    local target_prefix="${1:-$WINEPREFIX}"
    
    for target in "$target_prefix/drive_c/users" "$target_prefix/drive_c/ProgramData/Steam" "$target_prefix/drive_c/Applications" "$target_prefix/drive_c/Games"; do
        local link_target=""
        case "$target" in
            "$target_prefix/drive_c/users") link_target="$HOME_REAL/Windows/UserData" ;;
            "$target_prefix/drive_c/ProgramData/Steam") link_target="$HOME_REAL/Windows/SteamData" ;;
            "$target_prefix/drive_c/Applications") link_target="$HOME_REAL/Windows/Applications" ;;
            "$target_prefix/drive_c/Games") link_target="$HOME_REAL/Windows/Games" ;;
        esac
        
        if [ -d "$target" ] && [ ! -L "$target" ]; then
            merge_profile_dir "$target" "$link_target"
            rm -rf "$target"
            ln -sf "$link_target" "$target"
        fi
    done
}

install_icu68_dlls() {
    local icu_src_64=""
    local icu_src_32=""
    for d in "$WINE_DIR/lib/wine/x86_64-windows" "$WINE_DIR/lib64/wine/x86_64-windows"; do
        [ -d "$d" ] && { icu_src_64="$d"; break; }
    done
    for d in "$WINE_DIR/lib/wine/i386-windows" "$WINE_DIR/lib/i386-windows" "$WINE_DIR/lib64/wine/i386-windows"; do
        [ -d "$d" ] && { icu_src_32="$d"; break; }
    done
    local prefix_sys32="$WINEPREFIX/drive_c/windows/system32"
    local prefix_syswow64="$WINEPREFIX/drive_c/windows/syswow64"

    [ -f "$icu_src_64/icuuc68.dll" ] || return 0

    for dll in icuuc68.dll icuin68.dll icudt68.dll; do
        cp -a "$icu_src_64/$dll" "$prefix_sys32/" 2>/dev/null || true
        cp -a "$icu_src_32/$dll" "$prefix_syswow64/" 2>/dev/null || true
    done
}
