#!/usr/bin/bash
# Tuer les applications Flatpak en cours d'exécution (bwrap), sauf SyncThingy
# et les proxys D-Bus. Lancé par KillFlatpak.desktop.

ps aux | grep 'bwrap' | grep -v 'SyncThingy' | grep -v 'xdg-dbus-proxy' | grep -v 'grep' \
    | awk '{print $2}' | xargs -r kill -9
