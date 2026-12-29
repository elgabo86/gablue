#!/usr/bin/bash
# Script principal de construction du Live ISO Gablue
# Inspiré de Bazzite (ublue-os/bazzite) - adapté pour Gablue
#
# Étapes :
# 1. Pré-cache des Flatpaks (Firefox, VLC, Audacious)
# 2. Pull de l'image à installer dans le stockage local
# 3. Copie des fichiers système Gablue
# 4. Swap kernel OGC → vanilla Fedora (Secure Boot)
# 5. Régénération initramfs avec dracut-live
# 6. Installation livesys-scripts (session live KDE)
# 7. Installation Anaconda + configuration kickstart
# 8. Tweaks session live (services, NVIDIA, etc.)
# 9. Overrides branding Gablue
# 10. Configuration EFI + ISO

set -eoux pipefail

{ export PS4='+( ${BASH_SOURCE}:${LINENO} ): ${FUNCNAME[0]:+${FUNCNAME[0]}(): }'; } 2>/dev/null

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BASE_IMAGE=${BASE_IMAGE:?}
INSTALL_IMAGE_PAYLOAD=${INSTALL_IMAGE_PAYLOAD:?}

# =============================================================================
# PRÉPARATION
# =============================================================================

# Créer le répertoire que /root symlink
mkdir -p "$(realpath /root)"

# bwrap tente d'écrire dans /proc/sys/user/max_user_namespaces (monté ro)
# On le remonte en rw
mount -o remount,rw /proc/sys

# =============================================================================
# FLATPAKS - PRÉ-CACHE POUR INSTALLATION OFFLINE
# =============================================================================

if [ "${SKIP_FLATPAKS:-}" = "true" ]; then
    echo "SKIP_FLATPAKS=true : flatpaks ignorés (build de test)"
    FREEDESKTOP_BRANCH="skipped"
else

echo "Installation des Flatpaks dans l'image live..."
curl --retry 3 -Lo /etc/flatpak/remotes.d/flathub.flatpakrepo https://dl.flathub.org/repo/flathub.flatpakrepo

# MangoHud flatpak (couche Vulkan, requis pour l'overlay dans les jeux flatpak)
# Détection dynamique de la dernière branche freedesktop Platform disponible
FREEDESKTOP_BRANCH=$(flatpak remote-ls flathub --runtime 2>/dev/null | awk -F'\t' '$2 == "org.freedesktop.Platform" && $4 ~ /^[0-9]+\.[0-9]+$/ {print $4}' | sort -V | tail -1)
FREEDESKTOP_BRANCH="${FREEDESKTOP_BRANCH:-25.08}"
flatpak install -y --noninteractive "org.freedesktop.Platform.VulkanLayer.MangoHud//${FREEDESKTOP_BRANCH}"
echo "MangoHud flatpak (${FREEDESKTOP_BRANCH}) installé"

# OBS VkCapture (couche Vulkan pour capture OBS, optionnel)
# Détection dynamique de la dernière branche OBSVkCapture (peut être en retard sur
# freedesktop : ex. 25.08 publié quand MangoHud est déjà en 26.08)
OBSVKCAPTURE_BRANCH=$(flatpak remote-ls flathub --runtime 2>/dev/null | awk -F'\t' '$2 == "org.freedesktop.Platform.VulkanLayer.OBSVkCapture" && $4 ~ /^[0-9]+\.[0-9]+$/ {print $4}' | sort -V | tail -1)
OBSVKCAPTURE_BRANCH="${OBSVKCAPTURE_BRANCH:-25.08}"
flatpak install -y --noninteractive "org.freedesktop.Platform.VulkanLayer.OBSVkCapture//${OBSVKCAPTURE_BRANCH}"
echo "OBS VkCapture flatpak (${OBSVKCAPTURE_BRANCH}) installé"

# Proton-GE (compatibilité Steam, lié à Steam)
flatpak install -y --noninteractive com.valvesoftware.Steam.CompatibilityTool.Proton-GE
echo "Proton-GE flatpak installé"

xargs -r flatpak install -y --noninteractive < <(cat /src/flatpaks /src/flatpaks-optional)
# Nettoyer le cache de téléchargement flatpak pour libérer de l'espace disque
rm -rf /root/.cache /var/tmp/*

fi  # SKIP_FLATPAKS

# =============================================================================
# PULL DE L'IMAGE À INSTALLER DANS LE STOCKAGE LOCAL
# =============================================================================

echo "Récupération de l'image à installer..."
if mountpoint -q /usr/lib/containers/storage || mountpoint -q /var/lib/containers/storage; then
    # Si le stockage est un mountpoint, on utilise save/load local
    podman save --format oci-archive "$INSTALL_IMAGE_PAYLOAD" | podman load --storage-opt additionalimagestore=''
else
    podman pull "$INSTALL_IMAGE_PAYLOAD"
fi
# Nettoyer le cache de téléchargement podman avant la suite du build
rm -rf /var/tmp/* /root/.cache

# =============================================================================
# FICHIERS SYSTÈME GABLUE
# =============================================================================

echo "Copie des fichiers système partagés..."
cp -a /src/system_files/shared/. /

# Copier les listes de flatpaks pour le post-install
mkdir -p /usr/share/gablue
cp /src/flatpaks /usr/share/gablue/flatpaks-required
cp /src/flatpaks-optional /usr/share/gablue/flatpaks-optional

# Ajouter les runtimes NVIDIA flatpak pour les variantes NVIDIA (64 et 32 bits)
if [[ "${BASE_IMAGE:-}" == *nvidia* ]]; then
    NVIDIA_VER=$(rpm -q nvidia-driver --qf '%{VERSION}' 2>/dev/null || true)
    if [ -n "$NVIDIA_VER" ]; then
        echo "runtime/org.freedesktop.Platform.GL.nvidia-${NVIDIA_VER//./-}/x86_64/1.4" >> /usr/share/gablue/flatpaks-required
        echo "runtime/org.freedesktop.Platform.GL32.nvidia-${NVIDIA_VER//./-}/x86_64/1.4" >> /usr/share/gablue/flatpaks-required
        echo "Runtimes NVIDIA $NVIDIA_VER (64+32 bits) ajoutés à la liste flatpak"
    fi
fi

# Ajouter MangoHud à la liste requise (sauf en mode skip)
if [ "${SKIP_FLATPAKS:-}" != "true" ]; then
echo "runtime/org.freedesktop.Platform.VulkanLayer.MangoHud/x86_64/${FREEDESKTOP_BRANCH}" >> /usr/share/gablue/flatpaks-required
echo "MangoHud flatpak (${FREEDESKTOP_BRANCH}) ajouté à la liste requise"
fi

# =============================================================================
# HOOK PRE-INITRAMFS : SWAP KERNEL OGC → VANILLA FEDORA
# =============================================================================

"$SCRIPT_DIR/titanoboa_hook_preinitramfs.sh"

# =============================================================================
# INITRAMFS LIVE (dracut-live)
# =============================================================================

echo "Génération de l'initramfs live..."
dnf install -y dracut-live
kernel=$(kernel-install list --json pretty | jq -r '.[] | select(.has_kernel == true) | .version')
DRACUT_NO_XATTR=1 dracut -v --force --reproducible --no-hostonly \
    --add "dmsquash-live dmsquash-live-autooverlay" \
    "/usr/lib/modules/${kernel}/initramfs.img" "${kernel}"

# =============================================================================
# LIVESYS-SCRIPTS (SESSION LIVE KDE)
# =============================================================================

echo "Installation de livesys-scripts et yad..."
dnf install -y livesys-scripts yad
sed -i "s/^livesys_session=.*/livesys_session=kde/" /etc/sysconfig/livesys
systemctl enable livesys.service livesys-late.service

# =============================================================================
# HOOK POST-ROOTFS : ANACONDA + LIVE TWEAKS
# =============================================================================

"$SCRIPT_DIR/titanoboa_hook_postrootfs.sh"

# =============================================================================
# OVERRIDES BRANDING GABLUE
# =============================================================================

echo "Copie des overrides Gablue..."
if [ -d /src/system_files/overrides ]; then
    cp -af /src/system_files/overrides/. /
fi

# =============================================================================
# PACK CACHE GWINE (OFFLINE) → /extra
# =============================================================================

# Télécharge le pack cache gwine pré-construit (repo elgabo86/gwine-cache,
# publié et validé chaque semaine via gwine --cachepack) directement dans
# /extra. Plus de téléchargement composant par composant ni de re-génération
# de l'archive : le pack publié EST le dossier installer (tar.xz validé par
# le cachepack en amont + install-cache.sh + README.txt).
# /extra n'existe que dans le rootfs live : l'installation sur disque redéploie
# l'image container propre (commande bootc d'Anaconda), donc /extra ne se
# retrouve jamais sur l'OS installé.
echo "Téléchargement du pack cache gwine pré-construit..."
if ! command -v gwine > /dev/null 2>&1; then
    echo "ERREUR : gwine introuvable, impossible d'initialiser le préfixe Wine" >&2
    exit 1
fi
GWINE_CACHE_BUNDLE_URL="${GWINE_CACHE_BUNDLE_URL:-https://github.com/elgabo86/gwine-cache/releases/download/latest}"
gwine_pack_tmp="$(mktemp -d)"

# Retry local : évite de recommencer tout le build (flatpaks, kernel swap...)
# sur un échec réseau transitoire
for gwine_attempt in 1 2 3; do
    echo "Téléchargement du pack cache gwine — tentative $gwine_attempt/3"
    gwine_dl_ok=true
    for gwine_asset in gwine-cache.tar.xz gwine-cache.tar.xz.sha256 install-cache.sh README.txt; do
        if ! curl -fsSL --retry 3 --retry-delay 5 "$GWINE_CACHE_BUNDLE_URL/$gwine_asset" -o "$gwine_pack_tmp/$gwine_asset"; then
            gwine_dl_ok=false
            break
        fi
    done
    if [ "$gwine_dl_ok" = "true" ] && ( cd "$gwine_pack_tmp" && sha256sum -c gwine-cache.tar.xz.sha256 > /dev/null ); then
        break
    fi
    if [ "$gwine_attempt" -eq 3 ]; then
        echo "ERREUR : échec du téléchargement du pack cache gwine après 3 tentatives" >&2
        exit 1
    fi
    echo "Échec tentative $gwine_attempt — nouvelle tentative dans 10s..."
    sleep 10
done

# Fail-fast : jamais d'ISO avec un pack anormalement petit (< 100 Mo)
gwine_pack_size=$(stat -c%s "$gwine_pack_tmp/gwine-cache.tar.xz")
if [ "$gwine_pack_size" -lt 100000000 ]; then
    echo "ERREUR : pack cache gwine anormalement petit ($gwine_pack_size octets)" >&2
    exit 1
fi

mkdir -p /extra/gwine-cache-installer
mv "$gwine_pack_tmp/gwine-cache.tar.xz" \
   "$gwine_pack_tmp/install-cache.sh" \
   "$gwine_pack_tmp/README.txt" \
   /extra/gwine-cache-installer/
chmod +x /extra/gwine-cache-installer/install-cache.sh
rm -rf "$gwine_pack_tmp"
echo "Pack cache gwine déployé dans /extra/gwine-cache-installer"

# =============================================================================
# PRÉFIXE WINE + RUNNER DANS LE LIVE
# =============================================================================

mkdir -p /var/home/liveuser/{.cache/gwine,.local/share} \
         /usr/share/gablue/{wine-home,wine-runner}

# Symlinks : ~/Windows → /usr/share/gablue/wine-home, runner idem
ln -sf /usr/share/gablue/wine-home /var/home/liveuser/Windows
ln -sf /usr/share/gablue/wine-runner /var/home/liveuser/.local/share/gwine

# Extraire le cache de l'archive pour l'init (sera supprimé après)
tar -xf /extra/gwine-cache-installer/gwine-cache.tar.xz -C /var/home/liveuser/.cache/gwine/
# Le runner est installé dans /usr/share/gablue/wine-runner par l'--init
# --offline ci-dessous (install_gwine_from_cache, via le symlink
# /var/home/liveuser/.local/share/gwine)

# Init du préfixe (Xvfb pour PhysX/OpenAL, cache dans ~/.cache/gwine)
# GWINE_INIT_KEEP_DISPLAY=1 empêche init-main.sh d'effacer DISPLAY : sinon
# run_installer_quiet bascule sur `gamescope --backend headless`, qui échoue
# dans le conteneur de build sans GPU/Vulkan et fait attendre 900 s par
# installateur à fenêtre (vécu 29/12/2026 : payload coupé au timeout de 3 h).
# Sur les images NVIDIA, Xvfb crashe car le serveur X charge son propre
# module GLX via libglxserver_nvidia.so, et libnvidia-egl-gbm.so.1 tente
# d'initialiser le GPU absent. Les variables GLVND (__GLX_VENDOR_LIBRARY_NAME,
# __EGL_VENDOR_LIBRARY_FILENAMES) n'affectent que le client GL, pas le serveur X.
# On déplace temporairement les .so NVIDIA pour que Xvfb utilise le fallback Mesa.
for nv_lib in \
    /usr/lib64/xorg/modules/extensions/libglxserver_nvidia.so \
    /usr/lib64/libnvidia-egl-gbm.so.1; do
    [ -f "$nv_lib" ] && mv "$nv_lib" "${nv_lib}.gablue-bak"
done
xvfb-run -a -s "-screen 0 1024x768x24 -ac -nolisten tcp -noreset" \
    env __GLX_VENDOR_LIBRARY_NAME=mesa \
        __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json \
        LIBGL_ALWAYS_SOFTWARE=1 \
        HOME=/home/liveuser \
        GWINE_INIT_KEEP_DISPLAY=1 \
        gwine --init --offline
# Restaurer les libs NVIDIA
for nv_lib in \
    /usr/lib64/xorg/modules/extensions/libglxserver_nvidia.so \
    /usr/lib64/libnvidia-egl-gbm.so.1; do
    [ -f "${nv_lib}.gablue-bak" ] && mv "${nv_lib}.gablue-bak" "$nv_lib"
done

# L'init est finie : supprimer le cache (doublon, déjà dans /extra)
rm -rf /var/home/liveuser/.cache/gwine

# Permissions : sans -all-root Titanoboa, UID 1000 = liveuser au boot
# find au lieu de chown -R : résiste aux fichiers temporaires Wine (.tmp)
# supprimés entre la lecture du dossier et l'appel à chown()
find /usr/share/gablue/wine-home /usr/share/gablue/wine-runner \
     -exec chown 1000:1000 {} + 2>/dev/null || true

echo "Préfixe Wine prêt"

# =============================================================================
# CONTENU EXTRA PERSONNALISÉ (BUILD LOCAL) → /extra
# =============================================================================

# Copie le contenu du dossier installer/extra/ (bind-monté sur /src/extra) dans
# /extra du live. Permet d'embarquer des fichiers/dossiers arbitraires pour les
# builds locaux. Le dossier est gitignore : absent ou vide en CI → section
# ignorée. /extra n'existe que dans le live, jamais sur l'OS installé.
if [ -d /src/extra ] && [ -n "$(ls -A /src/extra 2>/dev/null | grep -v '^.gitkeep$')" ]; then
    echo "Copie du contenu extra personnalisé dans /extra..."
    mkdir -p /extra
    cp -a /src/extra/. /extra/
    rm -f /extra/.gitkeep
fi

# =============================================================================
# CONFIGURATION EFI POUR L'ISO
# =============================================================================

# image-builder a besoin de gcdx64.efi
dnf install -y grub2-efi-x64-cdboot

# image-builder attend le répertoire EFI dans /boot/efi
mkdir -p /boot/efi
cp -av /usr/lib/efi/*/*/EFI /boot/efi/

# Remplacer le fallback efi
cp -v /boot/efi/EFI/fedora/grubx64.efi /boot/efi/EFI/BOOT/fbx64.efi

# =============================================================================
# FUSEAU HORAIRE EUROPE/ZURICH
# =============================================================================

rm -f /etc/localtime
systemd-firstboot --timezone Europe/Zurich

# =============================================================================
# /var/tmp SUR TMPFS PLUS LARGE
# =============================================================================

# / dans un ISO live est un overlayfs avec upperdir sous /run
# /var/tmp est donc sous /run (tmpfs petit)
# ostree a besoin de beaucoup d'espace dans /var/tmp
# On monte un tmpfs plus large à la place
rm -rf /var/tmp
mkdir /var/tmp
cat > /etc/systemd/system/var-tmp.mount << 'UNITEOF'
[Unit]
Description=Tmpfs large pour /var/tmp sur le système live

[Mount]
What=tmpfs
Where=/var/tmp
Type=tmpfs
Options=size=50%,nr_inodes=1m,x-systemd.graceful-option=usrquota

[Install]
WantedBy=local-fs.target
UNITEOF
systemctl enable var-tmp.mount

# =============================================================================
# /var/lib/flatpak EN LECTURE SEULE
# =============================================================================

cat > /etc/systemd/system/var-lib-flatpak.mount << 'UNITEOF'
[Mount]
Type=none
What=/var/lib/flatpak
Where=/var/lib/flatpak
Options=bind,ro

[Install]
WantedBy=multi-user.target
UNITEOF
systemctl enable var-lib-flatpak.mount

# =============================================================================
# CONFIG ISO POUR IMAGE-BUILDER
# =============================================================================

# systemd-tmpfiles n'etiquette pas la cible d'installation quand /mnt est un
# symlink vers var/mnt (Bazzite eea6eb03) : en faire un vrai repertoire.
rm -f /mnt
mkdir -p /mnt

mkdir -p /usr/lib/bootc-image-builder
cp /src/iso.yaml /usr/lib/bootc-image-builder/iso.yaml

# =============================================================================
# NETTOYAGE FINAL
# =============================================================================

dnf clean all
