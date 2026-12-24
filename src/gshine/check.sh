#!/usr/bin/bash
# Porte du projet Gshine : tests statiques + syntaxe JS.
set -euo pipefail
cd "$(dirname "$0")"

PY=".venv/bin/python"
if [ ! -x "$PY" ]; then
    PY="/usr/bin/python3"
fi

"$PY" -m unittest discover -s tests -p 'test_*.py' -v

if command -v node >/dev/null 2>&1; then
    node --check web/app.js
else
    echo "check: node introuvable dans PATH" >&2
    exit 1
fi

echo "check: OK"
