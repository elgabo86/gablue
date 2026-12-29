# Enable docker
docker-enable:
    #!/usr/bin/bash
    sudo systemctl enable --now docker.service &&
    clear &&
    echo "Docker is now activated" ||
    echo "Error..."

# Disable docker
docker-disable:
    #!/usr/bin/bash
    sudo systemctl disable --now docker.service &&
    clear &&
    echo "Docker is now disabled" ||
    echo "Error..."

# Activer Gshine au démarrage (même sans session ouverte)
gshine-enable:
    #!/usr/bin/bash
    /usr/bin/gablue-gshine enable

# Désactiver Gshine
gshine-disable:
    #!/usr/bin/bash
    /usr/bin/gablue-gshine disable

# Activer OpenCode au démarrage (même sans session ouverte)
opencode-enable:
    #!/usr/bin/bash
    /usr/bin/gablue-opencode enable

# Désactiver OpenCode au démarrage (ne coupe pas la session en cours)
opencode-disable:
    #!/usr/bin/bash
    /usr/bin/gablue-opencode disable

# Add dx-group to user
dx-group:
    #!/usr/bin/env bash

    # Sauvegarder le nom d'utilisateur avant d'exécuter les commandes privilégiées
    CURRENT_USER=$(logname)

    # Script temporaire pour les opérations privilégiées
    TEMP_SCRIPT=$(mktemp)
    cat > "$TEMP_SCRIPT" << 'EOF'
    #!/bin/bash
    setup_privileged_groups() {
        local current_user="$1"
        shift
        local groups_to_add=("$@")

        for group_name in "${groups_to_add[@]}"; do
            if ! grep -q "^$group_name:" /etc/group; then
                if grep -q "^$group_name:" /usr/lib/group; then
                    echo "Appending $group_name to /etc/group"
                    grep "^$group_name:" /usr/lib/group >> /etc/group
                else
                    echo "Warning: Group $group_name does not exist in /usr/lib/group"
                    continue
                fi
            fi

            # Ajouter l'utilisateur au groupe
            usermod -aG "$group_name" "$current_user"
            echo "Added $current_user to group $group_name"
        done
    }

    setup_privileged_groups "$@"
    EOF

    # Rendre le script exécutable
    chmod +x "$TEMP_SCRIPT"

    # Exécuter toutes les opérations privilégiées via pkexec
    pkexec "$TEMP_SCRIPT" "$CURRENT_USER" "docker" "incus-admin" "libvirt" "dialout"

    # Nettoyer
    rm "$TEMP_SCRIPT"

    echo "Reboot system and log back in to use docker, libvirt, incus, and serial connections."

# Enable displaylink
displaylink-enable:
    #!/usr/bin/bash
    sudo systemctl enable --now displaylink.service &&
    clear &&
    echo "Displaylink is now activated" ||
    echo "Error..."

# Disable displaylink
displaylink-disable:
    #!/usr/bin/bash
    sudo systemctl disable --now displaylink.service &&
    clear &&
    echo "Displaylink is now disabled" ||
    echo "Error..."

# Configure grub bootmenu visibility. pass action 'help' for more info.
configure-grub ACTION="":
    #!/usr/bin/bash
    source /usr/libexec/bazzite-boot-remount
    source /usr/lib/ujust/ujust.sh
    # Function to display usage/help with some color
    print_help() {
      echo -e "Usage: ujust configure-grub <option>"
      echo
      echo -e "Where <option> can be:"
      echo -e "  ${bold}${cyan}hide${normal} = GRUB is hidden after a successful boot, even for dual-boot setups."
      echo -e "  ${bold}${yellow}unhide${normal} = GRUB is hidden after a successful boot, but it will show if dual-booting."
      echo -e "  ${bold}${green}show${normal} = GRUB always shows on boot."
      echo
      echo "If <option> is omitted, you will be prompted to choose interactively."
    }
    # Function to get the current GRUB menu_auto_hide setting and explain it
    get_current_setting() {
      local CURRENT_SETTING
      if sudo grub2-editenv - list | grep -q '^menu_auto_hide='; then
        CURRENT_SETTING=$(sudo grub2-editenv - list | awk -F= '/menu_auto_hide/ {print $2}')
      else
        CURRENT_SETTING=""
      fi
      if [ -z "$CURRENT_SETTING" ]; then
        echo "Current GRUB menu_auto_hide setting: ${bold}${green}Not Set (Always Show)${normal}"
        echo "Explanation:"
        echo "  - When unset, GRUB always shows on boot."
        return 0
      else
        case "$CURRENT_SETTING" in
          0)
            echo "Current GRUB menu_auto_hide setting: ${bold}${green}0 (Always Show)${normal}"
            echo "Explanation:"
            echo "  - ${bold}0${normal}: GRUB always shows on boot."
            ;;
          1)
            echo "Current GRUB menu_auto_hide setting: ${bold}${yellow}1 (Hide After Successful Boot, except when Dual Booting)${normal}"
            echo "Explanation:"
            echo "  - ${bold}1${normal}: GRUB is hidden after a successful boot, but it will show if dual-booting."
            ;;
          2)
            echo "Current GRUB menu_auto_hide setting: ${bold}${cyan}2 (Hide After Successful Boot)${normal}"
            echo "Explanation:"
            echo "  - ${bold}2${normal}: GRUB is hidden after a successful boot, even for dual-boot setups."
            ;;
          *)
            echo "Current GRUB menu_auto_hide setting: ${bold}${red}Unknown${normal}"
            echo "Explanation:"
            echo "  - This setting is unrecognized. Reset it to 0, 1, or 2."
            ;;
        esac
      fi
    }
    # Interactive menu for choosing the new behavior
    interactive_menu() {
      local options=(
        "Hide After Successful Boot (menu_auto_hide=2)"
        "Same except when Dual Booting (menu_auto_hide=1)"
        "Always Show Grub (unset menu_auto_hide)"
        "Exit without changes"
      )
      local choice
      choice=$(ugum choose "${options[@]}")
      echo "$choice"
    }
    # Function to apply the selected setting
    apply_setting() {
      local selected_option="$1"
      remount_boot_rw
      # Support the interactive strings as well as short commands
      case "$(echo "$selected_option" | tr '[:upper:]' '[:lower:]')" in
        *"(menu_auto_hide=2)"*|hide)
          sudo grub2-editenv - set menu_auto_hide=2
          echo "GRUB menu is now set to ${bold}${cyan}Hide After Successful Boot${normal}."
          ;;
        *"(menu_auto_hide=1)"*|unhide)
          sudo grub2-editenv - set menu_auto_hide=1
          echo "GRUB menu is now set to ${bold}${yellow}Hide After Successful Boot except when Dual Booting${normal}."
          ;;
        *"(unset menu_auto_hide)"*|show)
          sudo grub2-editenv - unset menu_auto_hide
          echo "GRUB menu is now set to ${bold}${green}Always Show${normal}."
          ;;
        *"exit without changes"*|exit)
          echo "${bold}No changes were made. Exiting...${normal}"
          ;;
        help)
          print_help
          ;;
        *)
          echo "${bold}${red}Invalid option selected. No changes were made.${normal}"
          ;;
      esac
      remount_boot_ro
    }
    OPTION="{{ ACTION }}"   # from “configure-grub ACTION=...”
    if [ "$OPTION" == "help" ]; then
      print_help
      exit 0
    fi
    get_current_setting
    echo
    # If no ACTION was passed, go interactive
    if [ -z "$OPTION" ]; then
      NEW_SETTING=$(interactive_menu)
      if [ -n "$NEW_SETTING" ]; then
        apply_setting "$NEW_SETTING"
      else
        echo "${bold}No changes were made.${normal}"
      fi
    else
      apply_setting "$OPTION"
    fi

# Configure AMD HDMI 2.1 (default: disabled, enables additional HDMI 2.1 features on AMD GPUs)
configure-amd-hdmi21 ACTION="":
    #!/usr/bin/bash
    source /usr/lib/ujust/ujust.sh
    OPTION={{ ACTION }}
    get_status_token() {
      if [[ "$(cat /proc/cmdline)" =~ amdgpu\.dcfeaturemask=0x402 ]]; then
        echo "enable"
      else
        echo "disable"
      fi
    }
    get_current_status() {
      AMD_HDMI21_STATE="$(rpm-ostree kargs)"
      if [[ "$AMD_HDMI21_STATE" =~ amdgpu\.dcfeaturemask=0x402 ]]; then
        echo "${green}${bold}Enabled${normal}"
      else
        echo "${yellow}${bold}Disabled${normal}"
      fi
    }
    if [ "$OPTION" == "help" ]; then
      echo "Usage: ujust configure-amd-hdmi21 <option>"
      echo "  <option>: Specify the quick option to skip the prompt"
      echo "  Use 'status' to print the current status"
      echo "  Use 'enable' to select Enable AMD HDMI 2.1"
      echo "  Use 'disable' to select Disable AMD HDMI 2.1"
      exit 0
    elif [ "$OPTION" == "status" ]; then
      get_status_token
      exit 0
    elif [ "$OPTION" == "" ]; then
      echo "${bold}AMD HDMI 2.1 configuration${normal}"
      echo "Enabling this sets amdgpu.dcfeaturemask=0x402, which unlocks additional FreeSync"
      echo "functionality on AMD GPUs, however it may cause flickering or instability on some displays"
      echo "AMD HDMI 2.1 is $(get_current_status)"
      OPTION=$(Choose "Enable AMD HDMI 2.1" "Disable AMD HDMI 2.1")
    fi
    if [[ "${OPTION,,}" =~ ^enable ]]; then
      rpm-ostree kargs --append-if-missing=amdgpu.dcfeaturemask=0x402
    elif [[ "${OPTION,,}" =~ ^disable ]]; then
      rpm-ostree kargs --delete-if-present=amdgpu.dcfeaturemask=0x402
    fi

# Désactiver les mitigations CPU pour gagner en performance
mitigations-off:
    #!/usr/bin/bash
    rpm-ostree kargs --append-if-missing=mitigations=off
    echo "ALL DONE!!!"

# Enable cpu security, more secure
mitigations-on:
    #!/usr/bin/bash
    rpm-ostree kargs --delete-if-present=mitigations=off
    echo "ALL DONE!!!"

# Enable fix id cpu for games like Hogwarts
cpuid-fix-on:
    #!/usr/bin/bash
    rpm-ostree kargs --append-if-missing=clearcpuid=514
    echo "ALL DONE!!!"

# Disable fix id cpu for games like Hogwarts
cpuid-fix-off:
    #!/usr/bin/bash
    rpm-ostree kargs --delete-if-present=clearcpuid=514
    echo "ALL DONE!!!"

# Activer l'émulation CPUID fault (AMD AM4/Steam Deck uniquement, persistant après reboot)
cpuid-emu-on:
    #!/usr/bin/bash
    if ! grep -qw svm /proc/cpuinfo; then
        echo "CPU sans SVM (AMD-V), module cpuid_fault_emulation inutile"
        exit 1
    fi
    if lsmod | grep -q kvm_amd; then
        echo "KVM détecté, déchargement de kvm_amd et kvm..."
        sudo modprobe -r kvm_amd kvm
    fi
    # Test de chargement avant d'écrire la persistance (pas d'échec au boot si BIOS récalcitrant)
    if ! sudo modprobe cpuid_fault_emulation; then
        echo "Échec du chargement du module (SVM désactivé dans le BIOS ?), rien de persisté"
        exit 1
    fi
    # Blacklist kvm_amd : bloque l'auto-charge udev au boot (le module ému requiert SVM libre),
    # un 'modprobe kvm_amd' explicite reste possible (le blacklist ne bloque que l'auto-charge)
    sudo mkdir -p /etc/modprobe.d
    echo "blacklist kvm_amd" | sudo tee /etc/modprobe.d/gablue-cpuid-emu.conf > /dev/null
    # Charge du module à chaque boot via systemd-modules-load.service
    sudo mkdir -p /etc/modules-load.d
    echo "cpuid_fault_emulation" | sudo tee /etc/modules-load.d/gablue-cpuid-emu.conf > /dev/null
    echo "Module cpuid_fault_emulation chargé (persistant, KVM indisponible tant que l'émulation est active)"

# Désactiver l'émulation CPUID fault et restaurer KVM
cpuid-emu-off:
    #!/usr/bin/bash
    sudo rm -f /etc/modules-load.d/gablue-cpuid-emu.conf /etc/modprobe.d/gablue-cpuid-emu.conf
    if lsmod | grep -q cpuid_fault_emulation; then
        sudo modprobe -r cpuid_fault_emulation
    fi
    sudo modprobe kvm_amd
    echo "KVM restauré (déjà effectif maintenant, définitif après reboot)"

# Remove grub double entry
fix-grub-double-entry:
    #!/usr/bin/bash
    if [ -d /sys/firmware/efi ]; then
      sudo grub2-switch-to-blscfg
      sudo grub2-mkconfig -o /boot/efi/EFI/fedora/grub.cfg
    else
      block_device=$(lsblk -spnlo name $(grub2-probe --target=device /boot/grub2) | tail -n1)
      sudo grub2-install $block_device
      sudo touch /boot/grub2/.grub2-blscfg-supported
      sudo grub2-mkconfig -o /boot/grub2/grub.cfg
    fi

# Corriger le home /home/<user> en /var/home/<user> (anciennes installations)
fix-user-home:
    #!/usr/bin/bash
    # Corrige le champ home de /etc/passwd pour les installations antérieures au
    # fix installateur (Anaconda écrivait /home/<user> alors que /home est un
    # lien vers /var/home). N'utilise pas usermod, qui refuse si l'utilisateur a
    # des processus en cours ; écrit en place (contexte SELinux et inode gardés),
    # sans déplacer aucun fichier. Reconnexion nécessaire pour HOME.
    set -euo pipefail

    if [ ! -d /var/home ] || [ "$(readlink -f /home)" != "/var/home" ]; then
        echo "/home n'est pas un lien vers /var/home : aucune modification."
        exit 1
    fi

    sudo /usr/bin/python3 - <<'PY'
    import ctypes
    import os
    import sys

    if os.geteuid() != 0:
        sys.exit("root requis")

    libc = ctypes.CDLL("libc.so.6", use_errno=True)
    if libc.lckpwdf() != 0:
        sys.exit(f"lckpwdf impossible (errno {ctypes.get_errno()})")
    try:
        chemin = "/etc/passwd"
        with open(chemin, "r", encoding="utf-8") as fichier:
            original = fichier.read()

        lignes = original.splitlines(keepends=True)
        modifie = False
        for i, ligne in enumerate(lignes):
            champs = ligne.rstrip("\n").split(":")
            if len(champs) != 7:
                continue
            utilisateur, _, uid, _, _, home, _ = champs
            if not uid.isdigit() or not (1000 <= int(uid) < 65534):
                continue
            if not home.startswith("/home/"):
                continue
            nouveau = "/var/home/" + home[len("/home/"):]
            champs[5] = nouveau
            lignes[i] = ":".join(champs) + ("\n" if ligne.endswith("\n") else "")
            print(f"{utilisateur} (UID {uid}) : {home} -> {nouveau}")
            modifie = True

        if not modifie:
            print("Aucun compte local avec un home sous /home/ : rien à faire.")
        else:
            nouveau_contenu = "".join(lignes)
            with open(chemin, "r+", encoding="utf-8") as fichier:
                fichier.seek(0)
                fichier.write(nouveau_contenu)
                fichier.truncate()
                fichier.flush()
                os.fsync(fichier.fileno())
            print("/etc/passwd mis à jour. Déconnecte-toi complètement et reconnecte-toi")
            print("pour que HOME utilise /var/home/<user> (aucun fichier déplacé).")
    finally:
        libc.ulckpwdf()
    PY

# Set recommended kernel parameters
kernel-setup:
    #!/usr/bin/bash
    rpm-ostree kargs --delete-if-present=preempt=full --append-if-missing=bluetooth.disable_ertm=1 &&
    echo "Done!"

# Enable tailscale + firewall rules & connect to private network
tailscale-up:
    #!/usr/bin/bash
    sudo systemctl enable --now tailscaled.service &&
    sudo firewall-cmd --add-masquerade --zone=FedoraWorkstation --permanent &&
    sudo firewall-cmd --add-interface=tailscale0 --zone=trusted --permanent &&
    sudo tailscale up --operator=$USER --login-server https://headscale.gabserv.duckdns.org &&
    clear &&
    echo "Tailscale is ready!" ||
    echo "Error..."

# Enable ssh remote connection
ssh-on:
    #!/usr/bin/bash
    sudo systemctl enable sshd.service --now
    echo "ALL DONE!!!"

# Disable ssh remote connection
ssh-off:
    #!/usr/bin/bash
    sudo systemctl disable sshd.service --now
    echo "ALL DONE!!!"

# enable or disable wake-on-lan functionality
toggle-wol ACTION="":
    #!/usr/bin/bash
    source /usr/lib/ujust/ujust.sh
    INTERFACE=$(ip link show | awk '/state UP/ {print $2}' | tr -d ':' | grep -E '^(en|eth)')
    if [[ -z "$INTERFACE" ]]; then
      echo -e "${bold}No active Ethernet interface found.${normal}"
      echo "Please ensure your Ethernet connection is enabled or connected."
      echo "Exiting without making any changes."
      exit 0
    fi
    CONFIG_FILE="/etc/udev/rules.d/81-wol.rules"
    SERVICE_FILE="/etc/systemd/system/force-wol.service"
    WOL_STATUS=$(sudo ethtool $INTERFACE | grep -P "^\s+Wake-on" | awk '{print $2}')
    CURRENT_STATE="Disabled"
    if [[ "$WOL_STATUS" == "g" ]]; then
      CURRENT_STATE="Enabled"
    fi
    OPTION="{{ ACTION }}"
    if [ "$OPTION" == "help" ]; then
      echo "Usage: ujust toggle-wol <option>"
      echo "  <option>: Specify the quick option to skip the prompt"
      echo "  Use 'enable' to enable Wake-on-LAN"
      echo "  Use 'disable' to disable Wake-on-LAN"
      echo "  Use 'force-enable' to force-enable Wake-on-LAN (persists across reboots)"
      exit 0
    elif [ -z "$OPTION" ]; then
      echo "Wake-on-LAN is currently: ${bold}${CURRENT_STATE}${normal}"
      echo "Enable, Disable Wake-on-LAN, Force-Enable, or Exit without saving?"
      echo "Note: Force-Enable will make WOL persist across reboots"
      OPTION=$(ugum choose Enable Disable Force-Enable Exit)
    fi
    if [[ "${OPTION,,}" == "enable" ]]; then
      echo "You chose to enable Wake-on-LAN."
      echo "Requesting root privileges..."
      sudo ethtool -s $INTERFACE wol g
      if ! grep -q "$INTERFACE" "$CONFIG_FILE" 2>/dev/null; then
        echo "Creating udev rule to make this setting persistent..."
        echo "ACTION==\"add\", SUBSYSTEM==\"net\", NAME==\"$INTERFACE\", RUN+=\"/usr/bin/ethtool -s \$name wol g\"" | sudo tee "$CONFIG_FILE" > /dev/null
      fi
      echo "Wake-on-LAN has been ${green}${bold}enabled${normal}."
    elif [[ "${OPTION,,}" == "disable" ]]; then
      echo "You chose to disable Wake-on-LAN."
      echo "Requesting root privileges..."
      sudo ethtool -s $INTERFACE wol d
      if [[ -f "$CONFIG_FILE" ]]; then
        echo "Removing udev rule to disable persistence..."
        sudo rm -f "$CONFIG_FILE"
      fi
      if systemctl is-enabled force-wol.service &>/dev/null; then
        sudo systemctl disable force-wol.service
        echo "Force-WOL service has been disabled."
      fi
      echo "Wake-on-LAN has been ${red}${bold}disabled${normal}."
    elif [[ "${OPTION,,}" == "force-enable" ]]; then
      echo "You chose to force-enable wake on LAN."
      echo "Requesting root privileges..."
      if [ -f "/etc/systemd/system/force-wol.service" ]; then
        echo "Removing deprecated service file"
        sudo rm "/etc/systemd/system/force-wol.service"
      fi
      sudo systemctl daemon-reload
      sudo systemctl enable --now force-wol.service
      echo "Wake on LAN force-enabled: ${green}${bold}force-wol.service${normal}"
    else
      echo "No changes were made."
    fi

# enable or disable a fix for 7th and 8th generation Intel chips not being able to sleep
toggle-i915-sleep-fix:
    #!/usr/bin/bash
    # Explain the purpose of the script
    echo -e "This script manages the i915.enable_dc kernel parameter, which controls a power-saving feature for Intel graphics"
    echo -e "Enabling this setting can reduce power consumption, but may cause issues like random reboots or failed suspend on certain devices"
    echo -e "Disabling it ensures stability at the cost of slightly higher power usage"
    # Get the current i915.enable_dc setting
    get_current_status() {
      local karg_status
      karg_status=$(cat /proc/cmdline | grep -o 'i915.enable_dc=[-0-9]' | cut -d= -f2)
      if [[ -z "$karg_status" ]]; then
        echo "Not Set"
      else
        echo "$karg_status"
      fi
    }
    # Toggle i915.enable_dc kernel parameter
    update_karg() {
      local new_value=$1
      if [[ $new_value -ge 0 && $new_value -le 4 ]]; then
        echo -e "\nYou are setting power-saving mode (i915.enable_dc=$new_value).\n"
        if [[ $new_value -eq 0 ]]; then
          echo -e "This disables power-saving mode and prioritizes stability.\n"
        elif [[ $new_value -eq 1 ]]; then
          echo -e "This enables basic power-saving mode but may cause minor stability issues.\n"
        elif [[ $new_value -ge 2 ]]; then
          echo -e "This enables higher levels of power-saving mode, which may impact stability further.\n"
        fi
      elif [[ $new_value -eq -1 ]]; then
        echo -e "\nYou are setting power-saving mode to auto (i915.enable_dc=-1).\n"
      else
        echo -e "\nInvalid value for i915.enable_dc. Please choose a valid value.\n"
        return
      fi
      rpm-ostree kargs --replace "i915.enable_dc=$new_value"
      echo -e "Kernel parameter updated. Reboot required to apply changes."
    }
    # Display current status
    current_status=$(get_current_status)
    echo -e "\nCurrent i915.enable_dc setting: $current_status\n"
    # Prompt user for action
    CHOICE=$(ugum choose "Set to Auto (i915.enable_dc=-1)" "Disable Power Saving (i915.enable_dc=0)" "Set to Level 1 (i915.enable_dc=1)" "Set to Level 2 (i915.enable_dc=2)" "Set to Level 3 (i915.enable_dc=3)" "Set to Level 4 (i915.enable_dc=4)" "Unset Parameter" "Exit without changes")
    case "$CHOICE" in
      "Set to Auto (i915.enable_dc=-1)")
        echo "Setting power-saving mode to auto (i915.enable_dc=-1)..."
        update_karg -1
        ;;
      "Disable Power Saving (i915.enable_dc=0)"
        echo "Disabling power-saving mode (i915.enable_dc=0)..."
        update_karg 0
        ;;
      "Set to Level 1 (i915.enable_dc=1)"
        echo "Setting power-saving mode to level 1 (i915.enable_dc=1)..."
        update_karg 1
        ;;
      "Set to Level 2 (i915.enable_dc=2)"
        echo "Setting power-saving mode to level 2 (i915.enable_dc=2)..."
        update_karg 2
        ;;
      "Set to Level 3 (i915.enable_dc=3)"
        echo "Setting power-saving mode to level 3 (i915.enable_dc=3)..."
        update_karg 3
        ;;
      "Set to Level 4 (i915.enable_dc=4)"
        echo "Setting power-saving mode to level 4 (i915.enable_dc=4)..."
        update_karg 4
        ;;
      "Unset Parameter")
        echo "Unsetting i915.enable_dc..."
        rpm-ostree kargs --delete "i915.enable_dc=[-0-9]"
        echo -e "Kernel parameter unset. Reboot required to apply changes."
        ;;
      "Exit without changes")
        echo "No changes made."
        ;;
      *)
        echo "Invalid choice. Exiting without changes."
        ;;
    esac

# Enable proprietary Broadcom wl driver for legacy WiFi chips (BCM4360 on old MacBooks)
# Blacklists open-source drivers (b43, bcma, brcmfmac) so wl can take over
configure-broadcom-wl:
    #!/usr/bin/bash
    printf '%s\n' \
        'install wl /sbin/modprobe --ignore-install wl' \
        'blacklist b43' \
        'blacklist bcma' \
        'blacklist brcmfmac' \
        | sudo tee /etc/modprobe.d/wl-enable.conf > /dev/null
    echo "Driver Broadcom wl activé. Redémarrage requis."
    echo "Pour revenir en arrière : ujust revert-broadcom-wl"

# Disable proprietary Broadcom wl driver, restore open-source defaults
revert-broadcom-wl:
    #!/usr/bin/bash
    sudo rm -f /etc/modprobe.d/wl-enable.conf
    echo "Driver Broadcom wl désactivé (drivers open-source par défaut). Redémarrage requis."

# Install ble and atuin, for history bash sync and more
atuin-setup:
    #!/usr/bin/bash
    curl -L -o ble-nightly.tar.xz https://github.com/akinomyoga/ble.sh/releases/download/nightly/ble-nightly.tar.xz &&
    tar xJf ble-nightly.tar.xz &&
    bash ble-nightly/ble.sh --install ~/.local/share &&
    rm -rf ble-nightly &&
    rm -f ble-nightly.tar.xz &&
    echo 'source ~/.local/share/blesh/ble.sh' >> ~/.bashrc &&
    echo 'eval "$(atuin init bash --disable-up-arrow)"' >> ~/.bashrc &&
    echo "Atuin is ready!" ||
    echo "Error..."

# Remove pyenv
pyenv-remove:
    #!/usr/bin/bash
    rm -rf ~/.pyenv &&
    echo "ALL DONE!!!"

# Reset brew installation
brew-reset:
    #!/usr/bin/bash
    if [[ -d "${HOME}/cache/Homebrew/" ]]; then
        echo "Removing '$HOME/cache/Homebrew/' directory"
        rm -r "${HOME}/cache/Homebrew/"
    else
        echo "'${HOME}/cache/Homebrew/' directory is already removed"
    fi
    if [[ -d "/var/lib/homebrew/" ]]; then
        echo "Removing '/var/lib/homebrew/' directory"
        sudo rm -rf "/var/lib/homebrew/"
    else
        echo "/var/lib/homebrew/' directory is already removed"
    fi
    if [[ -d "/var/cache/homebrew/" ]]; then
        echo "Removing '/var/cache/homebrew/' directory"
        sudo rm -rf "/var/cache/homebrew/"
    else
        echo "/var/cache/homebrew/' directory is already removed"
    fi
    ## This is the main directory where brew is located
    if [[ -d "/var/home/linuxbrew/" ]]; then
        echo "Removing '/home/linuxbrew/' directory"
        sudo rm -rf "/var/home/linuxbrew/"
    else
        echo "/home/linuxbrew/' directory is already removed"
    fi
    if [[ -f "/etc/.linuxbrew" ]]; then
        echo "Removing empty '/etc/.linuxbrew' file"
        sudo rm -f "/etc/.linuxbrew"
    else
        echo "/etc/.linuxbrew' file is already removed"
    fi
    echo "ALL DONE!!!"
    echo "Restart computer to reuse brew"

# Remove default bottle but keep user data
windows-remove:
    #!/usr/bin/bash
    pgrep -f bottles |xargs -n1 kill -9 &
    sleep 2 &&
    rm -rf ~/.var/app/com.usebottles.bottles/data/bottles/bottles/def* &&
    rm ~/Windows/WinDrive &&
    rm ~/.local/share/applications/com.usebottles.bottles.desktop &&
    rm ~/.local/share/applications/Windows.desktop &&
    rm ~/.local/share/applications/WindowsFix.desktop &&
    rm ~/.local/share/applications/WindowsTerminal.desktop &&
    rm ~/.local/share/applications/KillWindows.desktop &&
    rm ~/.local/share/kio/servicemenus/CreateWinShortcut.desktop &&
    rm ~/.local/share/kio/servicemenus/InstallWinReg.desktop &&
    update-desktop-database ~/.local/share/applications &&
    echo "ALL DONE!!!"

# Enable TPM CRB polling mode (fix slow boot on AMD fTPM)
tpm-polling-enable:
    #!/usr/bin/bash
    rpm-ostree kargs --append-if-missing=tpm_crb.interrupts=0
    echo "TPM CRB polling mode enabled. Reboot required."

# Disable TPM CRB polling mode
tpm-polling-disable:
    #!/usr/bin/bash
    rpm-ostree kargs --delete-if-present=tpm_crb.interrupts=0
    echo "TPM CRB polling mode disabled. Reboot required."

# Enable special scheduler for gaming (experimental)
scx-enable:
    sudo systemctl enable scx.service --now

# Disable special scheduler for gaming
scx-disable:
    sudo systemctl disable scx.service --now

# Enable foreground booster (CPU weight boost for focused window + VRAM priority)
foreground-booster-enable:
    #!/usr/bin/bash
    kwriteconfig6 --file kcgroupsrc --group "Foreground Booster" --key autostart true
    systemctl --user restart plasma-foreground-booster.service 2>/dev/null &&
    echo "Foreground booster enabled." ||
    echo "Config saved. Relog for changes to take effect."

# Disable foreground booster (recommended for multitasking: compilation + video, etc.)
foreground-booster-disable:
    #!/usr/bin/bash
    kwriteconfig6 --file kcgroupsrc --group "Foreground Booster" --key autostart false
    systemctl --user stop plasma-foreground-booster.service 2>/dev/null
    echo "Foreground booster disabled."

# Enable or disable ALL automatic updates (system, flatpaks and brew)
toggle-updates-all ACTION="":
    #!/usr/bin/bash
    source /usr/lib/ujust/ujust.sh
    CURRENT_STATE="Disabled"
    if systemctl -q is-enabled rpm-ostreed-automatic.timer; then
      CURRENT_STATE="Enabled"
    fi
    OPTION="{{ ACTION }}"
    if [ "$OPTION" == "help" ]; then
      echo "Usage: ujust toggle-updates-all <option>"
      echo "  <option>: Specify the quick option to skip the prompt"
      echo "  Use 'enable' to enable automatic updates for system, flatpaks and brew."
      echo "  Use 'disable' to disable automatic updates for system, flatpaks and brew."
      exit 0
    elif [ -z "$OPTION" ]; then
      echo "Automatic updates are currently: ${bold}${CURRENT_STATE}${normal}"
      echo "Enable or Disable ALL automatic updates (system, flatpaks and brew)?"
      OPTION=$(ugum choose Enable Disable)
    fi
    if [ "${OPTION,,}" == "enable" ]; then
      sudo systemctl enable --now flatpak-system-update.timer rpm-ostreed-automatic.timer brew-update.timer brew-upgrade.timer
      echo "All automatic updates have been ${green}${bold}enabled${normal}."
    elif [ "${OPTION,,}" == "disable" ]; then
      sudo systemctl disable --now flatpak-system-update.timer rpm-ostreed-automatic.timer brew-update.timer brew-upgrade.timer
      systemctl disable --now --user flatpak-user-update.timer
      echo "All automatic updates have been ${red}${bold}disabled${normal}."
    else
      echo "No changes were made."
    fi

# Rebase Gablue to another variant
gablue-rebase:
    #!/usr/bin/bash
    set -euo pipefail
    variant=$(ugum choose main main-dx nvidia nvidia-open nvidia-open-dx)
    [ -z "$variant" ] && exit 0
    rpm-ostree rebase "ostree-image-signed:docker://ghcr.io/elgabo86/gablue-${variant}:latest"

# Create gablue install iso
create-iso-main:
    #!/usr/bin/bash
    sudo podman run --rm --rmi --privileged --volume $(xdg-user-dir DOWNLOAD):/build-container-installer/build --security-opt label=disable ghcr.io/jasonn3/build-container-installer:latest VERSION=42 IMAGE_REPO=ghcr.io/elgabo86 IMAGE_NAME=gablue-main IMAGE_TAG=latest VARIANT=Kinoite ISO_NAME=build/gablue-main.iso &&
    echo "The gablue iso is ready in your download folder"

# Create gablue install iso (nvidia)
create-iso-nvidia:
    #!/usr/bin/bash
    sudo podman run --rm --rmi --privileged --volume $(xdg-user-dir DOWNLOAD):/build-container-installer/build --security-opt label=disable ghcr.io/jasonn3/build-container-installer:latest VERSION=42 IMAGE_REPO=ghcr.io/elgabo86 IMAGE_NAME=gablue-nvidia IMAGE_TAG=latest VARIANT=Kinoite ISO_NAME=build/gablue-nvidia.iso &&
    echo "The gablue iso is ready in your download folder"

# Enable vulkan-low-latency-layer globally (Anti-Lag 2 / Reflex 2 on any GPU)
low-latency-enable:
    #!/usr/bin/bash
    sudo tee /etc/profile.d/vulkan-low-latency.sh > /dev/null << 'EOF'
    export LOW_LATENCY_LAYER=1
    EOF
    echo "Vulkan low-latency layer enabled globally. Reboot or relog for changes to take effect."

# Disable vulkan-low-latency-layer globally
low-latency-disable:
    #!/usr/bin/bash
    sudo rm -f /etc/profile.d/vulkan-low-latency.sh
    echo "Vulkan low-latency layer disabled globally. Reboot or relog for changes to take effect."

# Enable btrfs snapshots on /var/home with snapper
snapshots-enable:
    #!/usr/bin/bash
    if sudo snapper get-config &>/dev/null; then
        echo "Snapper est déjà configuré."
        echo "Utilisez btrfs-assistant pour gérer les paramètres."
        exit 0
    fi
    echo "Configuration de snapper pour /var/home..."
    sudo snapper create-config /var/home
    sudo snapper set-config "TIMELINE_MIN_AGE=1800"
    sudo snapper set-config "TIMELINE_LIMIT_HOURLY=0"
    sudo snapper set-config "TIMELINE_LIMIT_DAILY=7"
    sudo snapper set-config "TIMELINE_LIMIT_WEEKLY=4"
    sudo snapper set-config "TIMELINE_LIMIT_MONTHLY=2"
    sudo snapper set-config "TIMELINE_LIMIT_QUARTERLY=0"
    sudo snapper set-config "TIMELINE_LIMIT_YEARLY=0"
    sudo snapper set-config "SPACE_LIMIT=0.5"
    sudo snapper set-config "FREE_LIMIT=0.2"
    sudo systemctl enable --now snapper-timeline.timer
    sudo systemctl enable --now snapper-cleanup.timer
    echo ""
    echo "Snapshots BTRFS activés !"
    echo "  - Rétention : 7 quotidiens, 4 hebdomadaires, 2 mensuels"
    echo "  - Limite espace : 50% max, 20% libre minimum"
    echo "  - Snapshots automatiques activés (timeline)"
    echo "  - Nettoyage automatique activé (cleanup)"
    echo ""
    echo "Utilisez btrfs-assistant pour gérer visuellement vos snapshots."

# Disable btrfs snapshots (snapper)
snapshots-disable:
    #!/usr/bin/bash
    if ! sudo snapper get-config &>/dev/null; then
        echo "Snapper n'est pas configuré."
        exit 0
    fi
    echo "Désactivation de snapper..."
    sudo systemctl disable --now snapper-timeline.timer
    sudo systemctl disable --now snapper-cleanup.timer
    sudo snapper delete-config
    echo ""
    echo "Snapshots BTRFS désactivés et configuration supprimée."

# Enroll Gablue Secure Boot keys - Enter password "gablue" if prompted
secureboot:
    #!/usr/bin/bash
    ENROLLMENT_PASSWORD="gablue"
    SECUREBOOT_KEY=/etc/pki/akmods/certs/gablue-secure-boot.der
    CPUID_FAULT_KEY=/etc/pki/akmods/certs/gablue-kmod.der
    sudo mokutil --timeout -1
    echo -e "$ENROLLMENT_PASSWORD\n$ENROLLMENT_PASSWORD" | sudo mokutil --import "$SECUREBOOT_KEY"
    echo -e "$ENROLLMENT_PASSWORD\n$ENROLLMENT_PASSWORD" | sudo mokutil --import "$CPUID_FAULT_KEY"
    echo "Au prochain démarrage, le menu MokManager s'ouvre avant Linux (clavier du firmware)."
    echo "Choisir « Enroll MOK » → « Continue », puis le mot de passe « gablue »."
    echo "Le mot de passe ne contient que des lettres à la même position en QWERTY et en suisse français."

# Configure beesd for BTRFS deduplication (pas active par defaut)
configure-beesd ACTION="":
    #!/usr/bin/bash
    source /usr/lib/ujust/ujust.sh
    # Constants for bees hash table sizing
    readonly MIN_FS_TB=1
    readonly MAX_FS_TB=4
    readonly HASH_SIZE_MB_PER_TB=512
    remove_beesd_config() {
        local uuid="$1"
        echo "Removing configuration..."
        sudo systemctl disable --now "beesd@${uuid}.timer"
        sudo systemctl stop "beesd@${uuid}.service" 2>/dev/null || true
        sudo rm "/etc/bees/${uuid}.conf"
        sudo rm -f "/etc/systemd/system/beesd@${uuid}.service.d/override.conf"
        sudo rmdir "/etc/systemd/system/beesd@${uuid}.service.d" 2>/dev/null || true
        echo "Configuration removed and timer disabled."
        echo "Cleaning leftover data"
        fs_root=$(findmnt --source UUID="$uuid" -o TARGET,OPTIONS | grep "subvolid=5" | awk '{print $1}')
        is_manual_mount=false
        if [[ -z "$fs_root" ]]; then
            fs_root="/run/bees/mnt/${uuid}"
            sudo mkdir -p "$fs_root"
            if ! sudo mount -o subvolid=5 UUID="$uuid" "$fs_root"; then
                fs_root=""
            else
                is_manual_mount=true
            fi
        fi
        if [[ -n "$fs_root" ]]; then
            beeshome_id=$(sudo btrfs subvolume list "$fs_root" -t | grep "\.beeshome" | awk '{print $1}')
            if [[ -n "$beeshome_id" ]]; then
                echo "Found .beeshome subvolume with ID: $beeshome_id"
                sudo btrfs subvolume delete -i "$beeshome_id" "$fs_root"
                echo "Deleted .beeshome subvolume"
            else
                echo "No .beeshome subvolume found"
            fi
            if [[ "$is_manual_mount" == true ]]; then
                sudo umount "$fs_root"
                sleep 1
                # Device might still be busy
                # Not critical if this fails
                sudo rmdir "$fs_root" >/dev/null 2>&1
            fi
        fi
        sudo systemctl daemon-reload
    }
    while true; do
        # Get btrfs filesystem info
        mapfile -t raw_btrfs_output < <(sudo lsblk --fs --list --noheadings --output "NAME,UUID,SIZE" --filter 'FSTYPE == "btrfs"' --bytes)
        if [[ ${#raw_btrfs_output[@]} -eq 0 ]]; then
            echo "No BTRFS filesystems found."
            exit 0
        fi
        # Check for existing configurations and timer status
        unset configured_uuids
        declare -A configured_uuids
        if [[ -d "/etc/bees" ]]; then
            for config in /etc/bees/*.conf; do
                if [[ -f "$config" ]] && [[ "$config" != *"/beesd.conf.sample" ]]; then
                    filename=$(basename "$config" .conf)
                    if systemctl is-enabled "beesd@${filename}.timer" >/dev/null 2>&1; then
                        configured_uuids["$filename"]="enabled"
                    else
                        configured_uuids["$filename"]="disabled"
                    fi
                fi
            done
        fi
        # Create menu options and size map
        menu_options=()
        unset filesystem_size_map
        declare -A filesystem_size_map
        for line in "${raw_btrfs_output[@]}"; do
            read -r name uuid size_bytes <<< "$line"
            # Convert bytes to human readable for display
            size_human=$(numfmt --to=iec-i --suffix=B "$size_bytes")
            filesystem_size_map["$uuid"]="$size_bytes"
            if [[ "${configured_uuids[$uuid]:-}" == "disabled" ]]; then
                menu_options+=("$name $uuid $size_human (Configuré - Timer désactivé)")
            elif [[ "${configured_uuids[$uuid]:-}" == "enabled" ]]; then
                menu_options+=("$name $uuid $size_human (Configuré)")
            else
                menu_options+=("$name $uuid $size_human")
            fi
        done
        menu_options+=("Exit")
        echo "Select a BTRFS filesystem:"
        CHOICE=$(ugum choose "${menu_options[@]}")
        if [[ "$CHOICE" == "Exit" ]] || [[ -z "$CHOICE" ]]; then
            exit 0
        fi
        UUID=$(echo "$CHOICE" | awk '{print $2}')
        SIZE_BYTES="${filesystem_size_map[$UUID]}"
        if [[ -f "/etc/bees/${UUID}.conf" ]]; then
            echo "Configuration déjà présente pour UUID : ${UUID}"
            if [[ "${configured_uuids[$UUID]}" == "disabled" ]]; then
                ACTION=$(ugum choose "Activer le timer" "Supprimer la configuration" "Reinstaller/Écraser" "Retour")
            else
                ACTION=$(ugum choose "Supprimer la configuration" "Reinstaller/Écraser" "Retour")
            fi
        else
            ACTION=$(ugum choose "Créer la configuration" "Retour")
        fi
        case "$ACTION" in
            "Activer le timer")
                echo "Activation du timer beesd@${UUID}.timer..."
                sudo systemctl enable --now "beesd@${UUID}.timer"
                echo "Timer activé."
                continue
                ;;
            "Supprimer la configuration")
                remove_beesd_config "$UUID"
                continue
                ;;
            "Retour")
                continue
                ;;
            "")
                exit 0
                ;;
        esac
        # Round up to nearest TB by adding 0.5TB-->B and flooring
        size_tb=$(((SIZE_BYTES + 500000000000) / 1000**4))
        # Clamp filesystem size between min/max for hash table calculation
        # Avoid eating too much memory when bees starts
        size_tb=$(($size_tb < $MIN_FS_TB ? $MIN_FS_TB : $size_tb))
        size_tb=$(($size_tb > $MAX_FS_TB ? $MAX_FS_TB : $size_tb))
        # Bees Hash Table Sizing
        # Size MUST be multiple of 128KB
        # DB_SIZE=$((1024*1024*1024)) # 1G in bytes
        db_size=$((size_tb * $HASH_SIZE_MB_PER_TB * 1024**2))
        # Convert db_size from bytes to MB for memory threshold
        mem_thresh_mb=$((db_size / 1024**2))
        sudo mkdir -p /etc/bees
        sudo cp /usr/etc/bees/beesd.conf.sample "/etc/bees/${UUID}.conf"
        # https://github.com/Zygo/bees/blob/master/docs/options.md#load-management-options
        sudo sed -i "s/^UUID=.*/UUID=${UUID}/" "/etc/bees/${UUID}.conf"
        sudo sed -i "s/# DB_SIZE=.*/DB_SIZE=${db_size}/" "/etc/bees/${UUID}.conf"
        sudo sed -i "s/# OPTIONS=.*/OPTIONS=\"--strip-paths --no-timestamps --thread-factor 0.125 --thread-min 1 --throttle-factor 100\"/" "/etc/bees/${UUID}.conf"
        echo "Created /etc/bees/${UUID}.conf with DB_SIZE=${db_size} bytes"
        # Only start the service if enough memory is free
        # Per service as hash table size may differ in each configuration
        sudo mkdir -p "/etc/systemd/system/beesd@${UUID}.service.d"
        {
            echo "[Service]"
            echo "ExecCondition=/bin/sh -c \"test \$(free -m | awk '/^Mem:/ {print \$7}') -gt ${mem_thresh_mb}\""
        } | sudo tee "/etc/systemd/system/beesd@${UUID}.service.d/override.conf" > /dev/null
        sudo systemctl daemon-reload
        sudo systemctl enable --now "beesd@${UUID}.timer"
    done

# Setup kvmfr module for Looking Glass (GPU passthrough, 2 GPUs requis)
setup-kvmfr:
    #!/usr/bin/bash
    source /usr/lib/ujust/ujust.sh
    echo "Ce module (Looking Glass/kvmfr) est expérimental !"
    echo "Nécessite 2 GPUs (ou iGPU + dGPU)."
    echo ""
    # Modprobe config (128 Mo par défaut, suffisant jusqu'à 4K SDR)
    if [ ! -f /etc/modprobe.d/kvmfr.conf ]; then
        echo 'options kvmfr static_size=128' | sudo tee /etc/modprobe.d/kvmfr.conf > /dev/null
        echo "Configuration modprobe créée (/etc/modprobe.d/kvmfr.conf)"
    else
        echo "Configuration modprobe existante, inchangée."
    fi
    # Udev rule
    if [ ! -f /etc/udev/rules.d/99-kvmfr.rules ]; then
        echo 'KERNEL=="kvmfr0", OWNER="root", GROUP="kvm", MODE="0660"' | sudo tee /etc/udev/rules.d/99-kvmfr.rules > /dev/null
        sudo udevadm control --reload-rules
        echo "Règle udev créée."
    fi
    # SELinux context
    sudo semanage fcontext -a -t svirt_image_t /dev/kvmfr0 2>/dev/null || true
    sudo restorecon /dev/kvmfr0 2>/dev/null || true
    # Charger le module (sans reboot)
    if ! lsmod | grep -q kvmfr; then
        sudo modprobe kvmfr 2>/dev/null && echo "Module kvmfr chargé." || echo "Erreur chargement module (image non-DX ?)"
    else
        echo "Module kvmfr déjà chargé."
    fi
    echo ""
    echo "Configuration terminée. Consulte la doc Looking Glass pour la suite."

# Activer/désactiver la compression BTRFS zstd sur un filesystem
btrfs-compress ACTION="":
    #!/usr/bin/bash
    source /usr/lib/ujust/ujust.sh

    # Récolter les filesystems BTRFS avec leur label/UUID pour un affichage lisible
    declare -A fs_label
    declare -A fs_mount
    declare -A fs_seen
    while read -r target uuid label; do
        [[ -z "$target" ]] && continue
        [[ "$target" == /run/bees/* ]] && continue
        [[ "$target" == /sysroot* ]] && continue
        [[ "$target" == /etc ]] && continue
        if [[ -z "${fs_seen[$uuid]:-}" ]] || [[ ${#target} -gt ${#fs_mount[$uuid]} ]]; then
            fs_seen[$uuid]=1
            fs_mount[$uuid]="$target"
            [[ -n "$label" ]] && fs_label[$uuid]="$label"
        fi
    done < <(sudo findmnt -t btrfs -o TARGET,UUID,LABEL -n -l)

    if [[ ${#fs_mount[@]} -eq 0 ]]; then
        echo "Aucun filesystem BTRFS trouvé."
        exit 1
    fi

    menu_options=()
    declare -A menu_uuid
    for uuid in "${!fs_mount[@]}"; do
        label="${fs_label[$uuid]:-}"
        mountpoint="${fs_mount[$uuid]}"
        if [[ -n "$label" ]]; then
            menu_options+=("$label ($mountpoint)")
        else
            menu_options+=("$mountpoint")
        fi
        menu_uuid["$uuid"]="$mountpoint"
    done

    if [[ ${#menu_options[@]} -eq 0 ]]; then
        echo "Aucun filesystem BTRFS monté trouvé."
        exit 1
    fi

    menu_options+=("Annuler")
    echo "Choisir le filesystem BTRFS :"
    CHOICE=$(ugum choose "${menu_options[@]}")
    [[ "$CHOICE" == "Annuler" ]] || [[ -z "$CHOICE" ]] && exit 0

    # Retrouver l'UUID à partir du choix
    SELECTED_UUID=""
    for uuid in "${!menu_uuid[@]}"; do
        mp="${menu_uuid[$uuid]}"
        if [[ "$CHOICE" == *"($mp)"* ]] || [[ "$CHOICE" == "$mp" ]]; then
            SELECTED_UUID="$uuid"
            break
        fi
    done
    [[ -z "$SELECTED_UUID" ]] && exit 1

    # Lister tous les mountpoints BTRFS de cet UUID (sauf exclusions)
    mapfile -t all_mounts < <(sudo findmnt -t btrfs -o TARGET,UUID -n -l | \
        while read -r tgt uid; do
            [[ "$uid" == "$SELECTED_UUID" ]] || continue
            [[ "$tgt" == /run/bees/* || "$tgt" == /sysroot* || "$tgt" == /etc ]] && continue
            echo "$tgt"
        done | grep -v -E '(beeshome|/root[0-9]|\.snapshots)' || true)

    # Si un seul mount (ex: T5), utiliser btrfs subvolume list pour trouver les sous-volumes
    if [[ ${#all_mounts[@]} -le 1 ]]; then
        BASE_MOUNT="${all_mounts[0]:-}"
        [[ -z "$BASE_MOUNT" ]] && exit 1

        mapfile -t subvol_paths < <(sudo btrfs subvolume list "$BASE_MOUNT" 2>/dev/null | \
            awk '{print $NF}' | grep -v -E '^\.beeshome$|^root|\.snapshots$' || true)

        if [[ ${#subvol_paths[@]} -gt 0 ]]; then
            declare -a all_paths=()
            for sv in "${subvol_paths[@]}"; do
                all_paths+=("${BASE_MOUNT%/}/${sv#/}")
            done
            all_mounts=( "${all_paths[@]}" )
        fi
    fi

    if [[ ${#all_mounts[@]} -le 1 ]]; then
        TARGETS=( "${all_mounts[@]}" )
    else
        sub_options=("${all_mounts[@]}" "Tous" "Annuler")
        echo "Points de montage détectés, sur lesquels appliquer la compression ?"
        SUB_CHOICE=$(ugum choose "${sub_options[@]}")
        [[ "$SUB_CHOICE" == "Annuler" ]] || [[ -z "$SUB_CHOICE" ]] && exit 0

        if [[ "$SUB_CHOICE" == "Tous" ]]; then
            TARGETS=( "${all_mounts[@]}" )
        else
            TARGETS=( "$SUB_CHOICE" )
        fi
    fi

    # Détecter l'état actuel sur le premier mountpoint
    CURRENT_COMPRESSION=$(sudo btrfs property get "${TARGETS[0]}" compression 2>/dev/null | cut -d= -f2)
    [[ -z "$CURRENT_COMPRESSION" ]] && CURRENT_COMPRESSION="none"

    if [[ "$CURRENT_COMPRESSION" == "zstd" ]]; then
        ACTION=$(ugum choose "Désactiver la compression" "Annuler")
    else
        ACTION=$(ugum choose "Activer la compression zstd" "Annuler")
    fi

    case "$ACTION" in
        "Activer la compression zstd")
            for target in "${TARGETS[@]}"; do
                echo "→ Activation zstd sur $target..."
                sudo btrfs property set "$target" compression zstd
            done
            ;;
        "Désactiver la compression")
            for target in "${TARGETS[@]}"; do
                echo "→ Désactivation compression sur $target..."
                sudo btrfs property set "$target" compression ""
            done
            ;;
        *)
            exit 0
            ;;
    esac

# Sélectionner un disque sur lequel booter (efibootmgr --bootnext)
boot-select:
    #!/usr/bin/bash
    source /usr/lib/ujust/ujust.sh

    if ! command -v efibootmgr &>/dev/null; then
        echo "efibootmgr non installé."
        exit 1
    fi

    if [[ ! -d /sys/firmware/efi ]]; then
        echo "Système non démarré en mode UEFI."
        exit 1
    fi

    # Parser les entrées EFI : BootXXXX* Label\TDescription
    mapfile -t boot_lines < <(efibootmgr 2>/dev/null | grep '^Boot[0-9]')
    if [[ ${#boot_lines[@]} -eq 0 ]]; then
        echo "Aucune entrée de boot EFI trouvée."
        exit 1
    fi

    # Construction du menu : extraire le numéro, le label et le nom du disque
    menu_options=()
    declare -A boot_nums
    while IFS=$'\t' read -r first_part rest; do
        boot_num=$(echo "$first_part" | grep -oP '^Boot\K[0-9A-F]{4}')
        boot_label=$(echo "$first_part" | sed 's/^Boot[0-9A-F]\{4\}\* //')
        [[ -z "$boot_num" || -z "$boot_label" ]] && continue
        # Résoudre PARTUUID → nom du disque (ex: nvme0n1, sdd)
        part_uuid=$(echo "$rest" | grep -oP 'HD\([^,]+,[^,]+,\K[^,]+' || true)
        disk_name=""
        if [[ -n "$part_uuid" ]]; then
            part_dev=$(findfs PARTUUID="$part_uuid" 2>/dev/null || true)
            if [[ -n "$part_dev" ]]; then
                disk_name=$(lsblk -no PKNAME "$part_dev" 2>/dev/null || true)
            fi
        fi
        if [[ -n "$disk_name" ]]; then
            menu_options+=("$boot_label ($disk_name)")
        else
            menu_options+=("$boot_label")
        fi
        boot_nums["${menu_options[-1]}"]="$boot_num"
    done < <(printf '%s\n' "${boot_lines[@]}")

    if [[ ${#menu_options[@]} -eq 0 ]]; then
        echo "Impossible de parser les entrées EFI."
        exit 1
    fi

    menu_options+=("Annuler")
    echo "Choisir le disque sur lequel booter (bootnext, une seule fois) :"
    CHOICE=$(ugum choose "${menu_options[@]}")
    [[ "$CHOICE" == "Annuler" ]] || [[ -z "$CHOICE" ]] && exit 0

    BOOT_NUM="${boot_nums[$CHOICE]}"
    echo "Configuration du bootnext sur $CHOICE..."

    if sudo efibootmgr --bootnext "$BOOT_NUM"; then
        ugum confirm "Redémarrer maintenant ?" && systemctl reboot
    else
        echo "Erreur lors de la configuration du bootnext."
        exit 1
    fi

# Changer l'ordre de boot EFI de façon permanente
boot-order:
    #!/usr/bin/bash
    source /usr/lib/ujust/ujust.sh

    if ! command -v efibootmgr &>/dev/null; then
        echo "efibootmgr non installé."
        exit 1
    fi

    if [[ ! -d /sys/firmware/efi ]]; then
        echo "Système non démarré en mode UEFI."
        exit 1
    fi

    # Parser les entrées EFI (même logique que boot-select)
    mapfile -t boot_lines < <(efibootmgr 2>/dev/null | grep '^Boot[0-9]')
    if [[ ${#boot_lines[@]} -eq 0 ]]; then
        echo "Aucune entrée de boot EFI trouvée."
        exit 1
    fi

    declare -A boot_labels
    declare -A boot_nums
    all_options=()
    while IFS=$'\t' read -r first_part rest; do
        boot_num=$(echo "$first_part" | grep -oP '^Boot\K[0-9A-F]{4}')
        boot_label=$(echo "$first_part" | sed 's/^Boot[0-9A-F]\{4\}\* //')
        [[ -z "$boot_num" || -z "$boot_label" ]] && continue
        part_uuid=$(echo "$rest" | grep -oP 'HD\([^,]+,[^,]+,\K[^,]+' || true)
        disk_name=""
        if [[ -n "$part_uuid" ]]; then
            part_dev=$(findfs PARTUUID="$part_uuid" 2>/dev/null || true)
            [[ -n "$part_dev" ]] && disk_name=$(lsblk -no PKNAME "$part_dev" 2>/dev/null || true)
        fi
        if [[ -n "$disk_name" ]]; then
            entry="$boot_label ($disk_name)"
        else
            entry="$boot_label"
        fi
        all_options+=("$entry")
        boot_labels["$entry"]="$boot_num"
        boot_nums["$entry"]="$boot_num"
    done < <(printf '%s\n' "${boot_lines[@]}")

    # Afficher l'ordre actuel
    current_order=$(efibootmgr 2>/dev/null | grep '^BootOrder:' | sed 's/^BootOrder: //')
    echo "Ordre actuel : $current_order"
    echo ""

    # Sélectionner le nouvel ordre un par un
    echo "Sélectionnez les entrées dans l'ordre de priorité souhaité."
    echo "Choisissez « Terminé » pour placer automatiquement les entrées restantes à la fin."
    echo ""
    declare -a new_order=()
    declare -a chosen_labels=()
    remaining=( "${all_options[@]}" )
    for i in $(seq 1 ${#all_options[@]}); do
        [[ $i -gt 1 ]] && remaining+=("Terminé")
        echo "Entrée n°$i :"
        CHOICE=$(ugum choose "${remaining[@]}")
        if [[ "$CHOICE" == "Terminé" ]] || [[ -z "$CHOICE" ]]; then
            break
        fi
        echo "  → $CHOICE"
        new_order+=("${boot_nums[$CHOICE]}")
        chosen_labels+=("$CHOICE")
        # Retirer l'entrée choisie des options restantes
        declare -a new_remaining=()
        for opt in "${remaining[@]}"; do
            [[ "$opt" == "Terminé" ]] && continue
            [[ "$opt" != "$CHOICE" ]] && new_remaining+=("$opt")
        done
        remaining=( "${new_remaining[@]}" )
    done

    if [[ ${#new_order[@]} -eq 0 ]]; then
        echo "Aucun changement effectué."
        exit 0
    fi

    # Ajouter les entrées non sélectionnées à la fin (préserve toutes les entrées)
    for opt in "${remaining[@]}"; do
        [[ "$opt" == "Terminé" ]] && continue
        new_order+=("${boot_nums[$opt]}")
        chosen_labels+=("$opt (non modifié)")
    done

    NEW_ORDER=$(printf '%s,' "${new_order[@]}")
    NEW_ORDER="${NEW_ORDER%,}"

    echo ""
    echo "Nouvel ordre de boot : $NEW_ORDER"
    printf '  %s\n' "${chosen_labels[@]}"
    echo ""
    if ugum confirm "Appliquer ce nouvel ordre de boot ?"; then
        if sudo efibootmgr --bootorder "$NEW_ORDER"; then
            echo "Ordre de boot modifié avec succès."
        else
            echo "Erreur lors du changement d'ordre de boot."
            exit 1
        fi
    else
        echo "Aucun changement effectué."
        exit 0
    fi
btrfs-compress-defrag:
    #!/usr/bin/bash
    source /usr/lib/ujust/ujust.sh

    # Récolter les filesystems BTRFS avec leur label pour un affichage lisible
    declare -A fs_label
    declare -A fs_mount
    declare -A fs_seen
    while read -r target uuid label; do
        [[ -z "$target" ]] && continue
        [[ "$target" == /run/bees/* ]] && continue
        [[ "$target" == /sysroot* ]] && continue
        [[ "$target" == /etc ]] && continue
        if [[ -z "${fs_seen[$uuid]:-}" ]] || [[ ${#target} -gt ${#fs_mount[$uuid]} ]]; then
            fs_seen[$uuid]=1
            fs_mount[$uuid]="$target"
            [[ -n "$label" ]] && fs_label[$uuid]="$label"
        fi
    done < <(sudo findmnt -t btrfs -o TARGET,UUID,LABEL -n -l)

    if [[ ${#fs_mount[@]} -eq 0 ]]; then
        echo "Aucun filesystem BTRFS trouvé."
        exit 1
    fi

    menu_options=()
    declare -A menu_uuid
    for uuid in "${!fs_mount[@]}"; do
        label="${fs_label[$uuid]:-}"
        if [[ -n "$label" ]]; then
            menu_options+=("$label (${fs_mount[$uuid]})")
        else
            menu_options+=("${fs_mount[$uuid]}")
        fi
        menu_uuid["$uuid"]="${fs_mount[$uuid]}"
    done

    if [[ ${#menu_options[@]} -eq 0 ]]; then
        echo "Aucun filesystem BTRFS monté trouvé."
        exit 1
    fi

    menu_options+=("Annuler")
    echo "Choisir le filesystem BTRFS à compresser :"
    CHOICE=$(ugum choose "${menu_options[@]}")
    [[ "$CHOICE" == "Annuler" ]] || [[ -z "$CHOICE" ]] && exit 0

    # Retrouver l'UUID à partir du choix
    SELECTED_UUID=""
    for uuid in "${!menu_uuid[@]}"; do
        mp="${menu_uuid[$uuid]}"
        if [[ "$CHOICE" == *"($mp)"* ]] || [[ "$CHOICE" == "$mp" ]]; then
            SELECTED_UUID="$uuid"
            break
        fi
    done
    [[ -z "$SELECTED_UUID" ]] && exit 1

    # Lister tous les mountpoints BTRFS de cet UUID (sauf exclusions)
    mapfile -t all_mounts < <(sudo findmnt -t btrfs -o TARGET,UUID -n -l | \
        while read -r tgt uid; do
            [[ "$uid" == "$SELECTED_UUID" ]] || continue
            [[ "$tgt" == /run/bees/* || "$tgt" == /sysroot* || "$tgt" == /etc ]] && continue
            echo "$tgt"
        done | grep -v -E '(beeshome|/root[0-9]|\.snapshots)' | grep -v '^/var$' || true)

    # Si un seul mount (ex: T5), utiliser btrfs subvolume list pour trouver les sous-volumes
    if [[ ${#all_mounts[@]} -le 1 ]]; then
        BASE_MOUNT="${all_mounts[0]:-}"
        [[ -z "$BASE_MOUNT" ]] && exit 1

        mapfile -t subvol_paths < <(sudo btrfs subvolume list "$BASE_MOUNT" 2>/dev/null | \
            awk '{print $NF}' | grep -v -E '^\.beeshome$|^root|\.snapshots$' | grep -v '^var[0-9]*$' || true)

        if [[ ${#subvol_paths[@]} -gt 0 ]]; then
            declare -a all_paths=()
            for sv in "${subvol_paths[@]}"; do
                all_paths+=("${BASE_MOUNT%/}/${sv#/}")
            done
            all_mounts=( "${all_paths[@]}" )
        fi
    fi

    if [[ ${#all_mounts[@]} -le 1 ]]; then
        TARGETS=( "${all_mounts[@]}" )
    else
        sub_options=("${all_mounts[@]}" "Tous" "Annuler")
        echo "Points de montage détectés, lesquels compresser ?"
        echo "Cela peut prendre plusieurs heures selon la taille des données."
        SUB_CHOICE=$(ugum choose "${sub_options[@]}")
        [[ "$SUB_CHOICE" == "Annuler" ]] || [[ -z "$SUB_CHOICE" ]] && exit 0

        if [[ "$SUB_CHOICE" == "Tous" ]]; then
            TARGETS=( "${all_mounts[@]}" )
        else
            TARGETS=( "$SUB_CHOICE" )
        fi
    fi

    for target in "${TARGETS[@]}"; do
        echo "→ Compression de $target..."
        sudo btrfs -v filesystem defrag -czstd -r "$target"
    done

    echo "Défragmentation et compression terminées."

# Configurer la limite thermique des SSD NVMe (throttle automatique HCTM)
ssd-thermal-limit:
    #!/usr/bin/bash
    source /usr/lib/ujust/ujust.sh

    # Striper les séquences ANSI (fuites de fzf/ble.sh) et espaces de fin des retours de ugum
    strip_ansi() {
        local ESC=$'\x1b'
        sed -E "s/${ESC}\\[[0-9;]*[a-zA-Z]//g; s/[[:space:]]+$//"
    }

    # Vérifier que nvme-cli est installé
    if ! command -v nvme &>/dev/null; then
        echo "${red}nvme-cli n'est pas installé.${normal}"
        exit 1
    fi

    # Lister les contrôleurs NVMe (pas les namespaces /dev/nvmeXnY)
    mapfile -t nvme_devs < <(ls /dev/nvme[0-9] 2>/dev/null)
    if [[ ${#nvme_devs[@]} -eq 0 ]]; then
        echo "${red}Aucun SSD NVMe détecté.${normal}"
        exit 1
    fi

    # Récupérer les infos de chaque device en une seule fois (JSON = pas de fuite de texte)
    declare -A dev_model dev_hctma dev_mntmt
    for dev in "${nvme_devs[@]}"; do
        JSON=$(sudo nvme id-ctrl "$dev" -o json 2>/dev/null)
        dev_model["$dev"]=$(echo "$JSON" | jq -r '.mn // "Modèle inconnu"' | sed 's/[[:space:]]*$//')
        dev_hctma["$dev"]=$(echo "$JSON" | jq -r '.hctma // 0')
        dev_mntmt["$dev"]=$(echo "$JSON" | jq -r '.mntmt // 0')
    done

    # Sélection du device si plusieurs
    if [[ ${#nvme_devs[@]} -eq 1 ]]; then
        NVME_DEV="${nvme_devs[0]}"
    else
        menu_options=()
        for dev in "${nvme_devs[@]}"; do
            menu_options+=("$dev - ${dev_model[$dev]}")
        done
        menu_options+=("Annuler")
        echo "Sélectionner le SSD NVMe :"
        CHOICE=$(ugum choose "${menu_options[@]}" | strip_ansi)
        [[ "$CHOICE" == "Annuler" || -z "$CHOICE" ]] && exit 0
        # Extraire le device /dev/nvmeN du début de la chaîne (robuste vs bruit ANSI/espaces)
        NVME_DEV=$(echo "$CHOICE" | grep -oP '^/dev/nvme[0-9]+')
        if [[ -z "$NVME_DEV" ]] || [[ ! -e "$NVME_DEV" ]]; then
            echo "${red}Sélection invalide : $CHOICE${normal}"
            exit 1
        fi
    fi

    # Vérifier le support HCTM (bit hctma dans id-ctrl)
    HCTMA="${dev_hctma[$NVME_DEV]}"
    if [[ "$HCTMA" != "1" ]]; then
        echo "${red}Ce SSD ne supporte pas le Host Controlled Thermal Management (HCTM).${normal}"
        exit 1
    fi

    # Récupérer le modèle et mntmt depuis les valeurs cachées
    MODEL="${dev_model[$NVME_DEV]}"
    MNTMT_K="${dev_mntmt[$NVME_DEV]}"
    MNTMT_K=${MNTMT_K:-0}
    MNTMT_C=$(( MNTMT_K - 273 ))
    echo "${bold}SSD : $NVME_DEV - $MODEL${normal}"
    if (( MNTMT_C > 0 )); then
        echo "  Température minimum TMT1 (mntmt) : ${MNTMT_C} °C ($MNTMT_K K)"
    fi
    echo ""

    # Fonction : afficher l'état actuel et la température
    show_status() {
        echo "=== État actuel ==="
        CURRENT=$(sudo nvme get-feature "$NVME_DEV" -f 0x10 --verbose 2>/dev/null)
        CURRENT_VAL=$(echo "$CURRENT" | grep "Current value" | awk '{print $NF}')
        if [[ "$CURRENT_VAL" == "0x00000000" ]] || [[ -z "$CURRENT_VAL" ]]; then
            echo "  HCTM : ${yellow}désactivé${normal} (contrôle firmware par défaut)"
        else
            TMT1_K=$(echo "$CURRENT" | grep "TMT1" | grep -oP '\d+ K' | awk '{print $1}')
            TMT2_K=$(echo "$CURRENT" | grep "TMT2" | grep -oP '\d+ K' | awk '{print $1}')
            if [[ -z "$TMT1_K" ]] || [[ "$TMT1_K" == "0" ]]; then
                echo "  HCTM : ${yellow}activé mais non configuré${normal} (TMT1/TMT2 à 0 K)"
            else
                TMT1_C=$(( TMT1_K - 273 ))
                TMT2_C=$(( TMT2_K - 273 ))
                echo "  HCTM : ${green}activé${normal}"
                echo "  TMT1 (throttle doux)    : $TMT1_C °C ($TMT1_K K)"
                echo "  TMT2 (throttle agressif): $TMT2_C °C ($TMT2_K K)"
            fi
        fi
        echo ""
        echo "Températures actuelles :"
        sudo nvme smart-log "$NVME_DEV" 2>/dev/null | grep -E "^temperature|^Temperature Sensor" | sed 's/^/  /'
    }

    # Afficher l'état actuel
    show_status
    echo ""

    # Construire la liste des presets : ne proposer que ceux où TMT1 >= mntmt
    PRESETS=()
    if (( MNTMT_C <= 65 )); then
        PRESETS+=("Activer 65/70 °C (conservatif)")
    fi
    if (( MNTMT_C <= 70 )); then
        PRESETS+=("Activer 70/75 °C (recommandé)")
    fi
    if (( MNTMT_C <= 75 )); then
        PRESETS+=("Activer 75/80 °C (permissif)")
    fi
    # Preset dynamique pour les SSD avec mntmt élevé (au-dessus des presets standards)
    # TMT1 = mntmt (minimum absolu), TMT2 = mntmt+5 (clampé à 90 max)
    DYN_PRESET=""
    if (( MNTMT_C > 75 )) && (( MNTMT_C <= 85 )); then
        DYN_T1=$MNTMT_C
        DYN_T2=$(( MNTMT_C + 5 ))
        (( DYN_T2 > 90 )) && DYN_T2=90
        DYN_PRESET="Activer ${DYN_T1}/${DYN_T2} °C (minimum supporté)"
        PRESETS+=("$DYN_PRESET")
    fi
    PRESETS+=("Activer avec températures custom")
    PRESETS+=("Désactiver (contrôle firmware)")
    PRESETS+=("Annuler")

    # Menu principal
    ACTION=$(ugum choose "${PRESETS[@]}" | strip_ansi)
    [[ -z "$ACTION" || "$ACTION" == "Annuler" ]] && exit 0

    case "$ACTION" in
        "Activer 70/75 °C (recommandé)")
            T1_C=70; T2_C=75 ;;
        "Activer 65/70 °C (conservatif)")
            T1_C=65; T2_C=70 ;;
        "Activer 75/80 °C (permissif)")
            T1_C=75; T2_C=80 ;;
        *" (minimum supporté)")
            T1_C=$DYN_T1; T2_C=$DYN_T2 ;;
        "Activer avec températures custom")
            MIN_T1=$(( MNTMT_C > 40 ? MNTMT_C : 40 ))
            read -r -p "TMT1 (throttle doux) en °C [$MIN_T1-85] : " T1_C
            read -r -p "TMT2 (throttle agressif) en °C [45-90] : " T2_C
            if [[ ! "$T1_C" =~ ^[0-9]+$ ]] || [[ ! "$T2_C" =~ ^[0-9]+$ ]]; then
                echo "${red}Températures invalides.${normal}"
                exit 1
            fi
            if (( T1_C < MIN_T1 || T1_C > 85 )); then
                echo "${red}TMT1 doit être entre $MIN_T1 et 85 °C.${normal}"
                exit 1
            fi
            if (( T2_C < 45 || T2_C > 90 )); then
                echo "${red}TMT2 doit être entre 45 et 90 °C.${normal}"
                exit 1
            fi
            if (( T1_C >= T2_C )); then
                echo "${red}TMT1 doit être inférieur à TMT2.${normal}"
                exit 1
            fi
            ;;
        "Désactiver (contrôle firmware)")
            if ugum confirm "Désactiver le HCTM ? Les seuils firmware par défaut reprendront le contrôle."; then
                if sudo nvme set-feature "$NVME_DEV" -f 0x10 -V 0 -s 2>&1; then
                    echo ""
                    echo "${green}✓ HCTM désactivé.${normal}"
                else
                    echo "${red}✗ Erreur lors de la désactivation.${normal}"
                    exit 1
                fi
            fi
            exit 0
            ;;
        *)
            exit 0
            ;;
    esac

    # Conversion °C → K et encodage NVMe
    T1_K=$(( T1_C + 273 ))
    T2_K=$(( T2_C + 273 ))
    VALUE=$(printf '0x%04x%04x' "$T1_K" "$T2_K")

    echo ""
    echo "${bold}Configuration à appliquer :${normal}"
    echo "  TMT1 : $T1_C °C ($T1_K K) — throttle doux"
    echo "  TMT2 : $T2_C °C ($T2_K K) — throttle agressif"
    echo "  Valeur NVMe : $VALUE"
    echo "  Persistant : oui (survit au reboot)"
    echo ""

    if ugum confirm "Appliquer cette configuration ?"; then
        if sudo nvme set-feature "$NVME_DEV" -f 0x10 -V "$VALUE" -s 2>&1; then
            echo ""
            echo "${green}✓ HCTM configuré avec succès.${normal}"
            echo "  Le SSD throttlera ses écritures à partir de $T1_C °C."
            echo ""
            show_status
        else
            echo "${red}✗ Erreur lors de la configuration.${normal}"
            exit 1
        fi
    fi

# Réinitialiser le cache capabilities de libvirt (corrige "video model 'virtio' unsupported" dans virt-manager)
libvirt-reset-cache:
    #!/usr/bin/bash
    # Ce cache est généré par libvirt au premier démarrage du daemon. S'il est créé
    # avant l'installation des modules QEMU display (virtio-gpu, qxl...), virt-manager
    # refuse les modèles virtio/qxl avec l'erreur "domain configuration does not
    # support video model 'virtio'".
    # Cache system (qemu:///system)
    if [ -d /var/cache/libvirt/qemu/capabilities ]; then
        sudo rm -rf /var/cache/libvirt/qemu/capabilities
        echo "Cache system effacé."
    fi
    # Cache user (qemu:///session)
    USER_CACHE="${HOME}/.cache/libvirt/qemu/cache/capabilities"
    if [ -d "$USER_CACHE" ]; then
        rm -rf "$USER_CACHE"
        echo "Cache user effacé."
    fi
    # Redémarrer le daemon system pour régénérer le cache
    if systemctl is-active --quiet virtqemud 2>/dev/null; then
        sudo systemctl restart virtqemud
        echo "Daemon virtqemud redémarré."
    elif systemctl is-active --quiet libvirtd 2>/dev/null; then
        sudo systemctl restart libvirtd
        echo "Daemon libvirtd redémarré."
    fi
    # Forcer la régénération du cache user
    virsh -c qemu:///session domcapabilities --virttype kvm --arch x86_64 --machine q35 >/dev/null 2>&1 || true
    echo ""
    echo "Cache capabilities libvirt réinitialisé."
    echo "Relance virt-manager : virtio et qxl sont maintenant disponibles."

# Migrer le runner gwine de l'ancien emplacement (~/.local/share/gwine/wine-proton)
# vers le nouveau (~/.local/share/gwine/runner)
gwine-migrate:
    #!/usr/bin/bash
    set -euo pipefail
    GWINE_DIR="${HOME}/.local/share/gwine"
    OLD_RUNNER="$GWINE_DIR/wine-proton"
    NEW_RUNNER="$GWINE_DIR/runner"
    OLD_VERSION="$GWINE_DIR/.version-proton"
    NEW_VERSION="$GWINE_DIR/.version"
    OLD_WINE="$GWINE_DIR/wine"
    CACHE_DIR="${HOME}/.cache/gwine/components"
    OLD_CACHE="$CACHE_DIR/gwine-proton"
    NEW_CACHE="$CACHE_DIR/gwine"

    echo "=== Migration du runner gwine ==="

    # 1. Vérifier que l'ancien runner existe
    if [ ! -d "$OLD_RUNNER" ] || [ ! -f "$OLD_RUNNER/bin/wine" ]; then
        echo "Aucun ancien runner trouvé dans $OLD_RUNNER"
        echo "Rien à migrer."
        exit 0
    fi

    # 2. Vérifier que le nouveau n'existe pas déjà
    if [ -d "$NEW_RUNNER" ] && [ -f "$NEW_RUNNER/bin/wine" ]; then
        echo "Le nouveau runner existe déjà : $NEW_RUNNER"
        echo "Migration déjà effectuée."
        exit 0
    fi

    echo "Ancien runner détecté : $OLD_RUNNER"

    # 3. Déplacer le runner vers le nouvel emplacement
    echo "→ Déplacement de $OLD_RUNNER vers $NEW_RUNNER..."
    mkdir -p "$(dirname "$NEW_RUNNER")"
    mv "$OLD_RUNNER" "$NEW_RUNNER"

    # 4. Migrer le fichier de version (normaliser gwine-proton-* -> gwine-*,
    # sinon sort -V considère l'ancien nom comme plus récent et bloque --update)
    if [ -f "$OLD_VERSION" ]; then
        echo "→ Migration du fichier de version..."
        sed 's/^gwine-proton-/gwine-/' "$OLD_VERSION" > "$NEW_VERSION"
        rm -f "$OLD_VERSION"
    fi

    # 5. Supprimer l'ancien runner TKG (wine standard) s'il existe
    if [ -d "$OLD_WINE" ]; then
        echo "→ Suppression de l'ancien runner TKG : $OLD_WINE..."
        rm -rf "$OLD_WINE"
    fi

    # 6. Migrer le cache (components/gwine-proton -> components/gwine)
    if [ -d "$OLD_CACHE" ]; then
        echo "→ Migration du cache : $OLD_CACHE → $NEW_CACHE..."
        if [ -d "$NEW_CACHE" ] && [ -n "$(ls -A "$NEW_CACHE" 2>/dev/null)" ]; then
            # Si les deux existent, copier les archives manquantes
            cp -n "$OLD_CACHE"/* "$NEW_CACHE/" 2>/dev/null || true
            rm -rf "$OLD_CACHE"
        else
            mkdir -p "$(dirname "$NEW_CACHE")"
            mv "$OLD_CACHE" "$NEW_CACHE"
        fi
        # Normaliser les noms d'archives (gwine-proton-*.tar.xz -> gwine-*.tar.xz)
        for archive in "$NEW_CACHE"/gwine-proton-*.tar.xz; do
            [ -f "$archive" ] || continue
            new_name="$NEW_CACHE/gwine-${archive##*/gwine-proton-}"
            echo "→ Renommage de l'archive : $(basename "$archive") → $(basename "$new_name")..."
            mv -n "$archive" "$new_name"
        done
    fi

    # 7. Nettoyer l'ancien fichier options (supprimer la ligne runner=)
    OPTIONS_FILE="$GWINE_DIR/options"
    if [ -f "$OPTIONS_FILE" ]; then
        echo "→ Nettoyage de la configuration runner..."
        sed -i '/^runner=/d' "$OPTIONS_FILE"
    fi

    echo ""
    echo "✓ Migration terminée !"
    echo "  Runner : $NEW_RUNNER"
    if [ -f "$NEW_VERSION" ]; then
        echo "  Version : $(cat "$NEW_VERSION")"
    fi

# Détails : utile en cas d'écran noir ou "hors portée" au login, quand KWin
# force un mode (résolution/fréquence) sauvegardé que l'écran ne supporte plus.
# Les fichiers sont mis de côté avec horodatage, KWin redétectera les écrans.
# Réinitialiser la configuration d'affichage KWin sauvegardée (session + greeter)
kwin-display-reset:
    #!/usr/bin/bash
    TIMESTAMP=$(date +%Y%m%d-%H%M%S)
    USER_CONFIG="${HOME}/.config/kwinoutputconfig.json"
    GREETER_CONFIG="/var/lib/plasmalogin/.config/kwinoutputconfig.json"
    MOVED=0

    # Configuration de la session utilisateur
    if [ -f "$USER_CONFIG" ]; then
        mv "$USER_CONFIG" "${USER_CONFIG}.bak-${TIMESTAMP}"
        echo "→ Config session mise de côté : ${USER_CONFIG}.bak-${TIMESTAMP}"
        MOVED=1
    fi

    # Configuration du greeter (écran de connexion), nécessite les droits root
    if sudo test -f "$GREETER_CONFIG"; then
        sudo mv "$GREETER_CONFIG" "${GREETER_CONFIG}.bak-${TIMESTAMP}"
        echo "→ Config greeter mise de côté : ${GREETER_CONFIG}.bak-${TIMESTAMP}"
        MOVED=1
    fi

    if [ "$MOVED" -eq 0 ]; then
        echo "Aucune configuration d'affichage sauvegardée trouvée, rien à faire."
    else
        echo ""
        echo "✓ Configuration d'affichage réinitialisée."
        echo "  Redémarre le PC : KWin redétectera les écrans au prochain démarrage."
    fi
