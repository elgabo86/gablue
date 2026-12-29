#!/usr/bin/bash
# Porte du projet Gablue : compilation + tests unitaires de glauncher.
# Un « OK » à la fin = tout est vert.
set -euo pipefail
cd "$(dirname "$0")"

cargo test --manifest-path src/glauncher/Cargo.toml 2>&1 | tail -n 20
echo OK
