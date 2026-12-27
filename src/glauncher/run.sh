#!/usr/bin/env bash
# glauncher — lance la version du dépôt (git) avec TA config utilisateur.
#
# Différence avec test.sh : test.sh lit `./config.toml` (config de dev, sans
# `/var/ssdtemp/windows/games/` par exemple). Ici on force la vraie config
# `~/.config/glauncher/config.toml`, comme le launcher installé : bibliothèque
# et cache réels, mais binaire compilé depuis les sources du dépôt.
#
#   ./run.sh                    launcher (ta config réelle), lancement réel
#   ./run.sh --windowed         en fenêtre
#   ./run.sh --list             liste numérotée de TES jeux
#   ./run.sh --reindex          reconstruit l'index puis quitte
#   ./run.sh --simulate 5       lancement simulé
#
# Surcharges : `GLAUNCHER_CONFIG` pour une autre config, arguments transmis
# tels quels au launcher après `--config`.

set -euo pipefail
cd "$(dirname "$0")"

CONFIG="${GLAUNCHER_CONFIG:-${XDG_CONFIG_HOME:-$HOME/.config}/glauncher/config.toml}"
if [[ ! -f "$CONFIG" ]]; then
    echo "run.sh : config introuvable : $CONFIG" >&2
    exit 1
fi

# Toujours la version optimisée (mêmes raisons que test.sh : décodage d'images).
cargo build --release

BIN="$(
    cargo metadata --format-version 1 --no-deps |
        python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])'
)/release/glauncher"

exec "$BIN" --config "$CONFIG" "$@"
