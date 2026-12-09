#!/usr/bin/bash
# Vérification du lecteur : tests des deux crates, rien à interpréter.
# Un « OK » à la fin = tout est vert.
set -euo pipefail
cd "$(dirname "$0")"

# cpal a besoin des en-têtes ALSA de brew + du libasound du système
export PKG_CONFIG_PATH="$PWD/.build/alsa/pkgconfig:${PKG_CONFIG_PATH:-}"
if [[ ! -f .build/alsa/pkgconfig/alsa.pc ]]; then
    ./build.sh >/dev/null
fi

tests=$(cargo test -q -p retroplayer-core -p retroplayer 2>&1) || {
    echo "$tests" | tail -20
    echo "ÉCHEC : tests rouges"
    exit 1
}
echo "$tests" | grep -E "test result: ok" | tail -4
# deux crates testés = deux lignes de résultat ; une seule signifie qu'un
# crate n'a pas tourné (ou a été filtré) et ne prouve rien
n=$(grep -c "test result: ok" <<<"$tests")
[[ $n -ge 2 ]] || { echo "ÉCHEC : un seul crate a été testé ($n résultats)"; exit 1; }

echo OK
