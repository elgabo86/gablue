%post --erroronfail --nochroot --interpreter=/bin/bash --log=/tmp/anaconda_custom_logs/set-vconsole-keymap.log
# La commande bootc du kickstart ne configure pas encore le clavier de l'invite
# LUKS (https://github.com/get-aurora-dev/iso/issues/131). On lit la disposition
# choisie dans vconsole.conf et on l'ajoute en karg vconsole.keymap.
# Aligné Bazzite 4f5789bf / Aurora iso.
set -euo pipefail

vconsole_conf=/mnt/sysroot/etc/vconsole.conf
if [[ ! -e "$vconsole_conf" ]]; then
    echo "Pas de $vconsole_conf ; karg clavier ignoré."
    exit 0
fi

KEYMAP=
source "$vconsole_conf"
if [[ -z "$KEYMAP" ]]; then
    echo "Pas de KEYMAP dans $vconsole_conf ; karg clavier ignoré."
    exit 0
fi

# bootc laisse la racine physique et /boot en lecture seule : on remonte
# temporairement en rw pour ostree admin instutil set-kargs, puis on restaure.
mounts=$(findmnt -rn -o TARGET,OPTIONS -R /mnt/sysimage)
ro_mounts=()
while read -r target options; do
    if [[ ",$options," == *,ro,* ]]; then
        ro_mounts+=("$target")
    fi
done <<< "$mounts"

restore_ro() {
    local status=$? target
    trap - EXIT
    for target in "${ro_mounts[@]}"; do
        if ! mount -o remount,ro "$target"; then
            echo "Échec du remontage ro de $target" >&2
            status=1
        fi
    done
    exit "$status"
}
trap restore_ro EXIT

for target in "${ro_mounts[@]}"; do
    mount -o remount,rw "$target"
done

ostree admin --sysroot=/mnt/sysimage instutil set-kargs --merge "vconsole.keymap=$KEYMAP"
%end
