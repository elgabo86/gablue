#!/usr/bin/bash
# tunnel.sh — expose Gshine local sur Internet via un tunnel HTTPS/WSS
# (Cloudflare Tunnel ; aucun secret dans le dépôt).
#
# Côté Gshine, lancer le serveur en transport WS+WebCodecs, écoute locale et
# mot de passe recommandé (le tunnel rend le serveur public) :
#   .venv/bin/python server.py --transport ws --bind 127.0.0.1 --port 8090 --password secret
# Puis dans un autre terminal :
#   ./tunnel.sh --port 8090
# L'URL https://…trycloudflare.com est affichée par cloudflared ; l'ouvrir sur
# le client distant : HTTPS/WSS fournit le contexte sécurisé requis par la
# Gamepad API, et le média WS+WebCodecs passe dans le WebSocket (pas de TURN).
#
# Tunnel nommé (domaine + credentials dans ~/.cloudflared, ou jeton via
# l'environnement CLOUDFLARE_TUNNEL_TOKEN — jamais sur la ligne de commande) :
#   ./tunnel.sh --named gshine
# Binaire personnalisé : --bin /chemin/cloudflared ou CLOUDFLARED_BIN=…
set -euo pipefail

port="${GSHINE_PORT:-8090}"
bin="${CLOUDFLARED_BIN:-cloudflared}"
name="${GSHINE_TUNNEL_NAME:-}"
proto="http"

usage() {
  cat <<'EOF'
Usage : ./tunnel.sh [options]
  --port N        port local de Gshine (défaut GSHINE_PORT ou 8090)
  --named NAME    tunnel nommé Cloudflare au lieu d'un quick tunnel
  --bin CHEMIN    binaire cloudflared (défaut CLOUDFLARED_BIN ou cloudflared)
  --https         origine locale HTTPS (--tls, certificat auto-signé accepté)
  -h, --help      affiche cette aide

Prérequis : lancer Gshine avec --transport ws (et --bind 127.0.0.1 en général ;
le tunnel se connecte sortant), sans TURN ni ouverture de port. Pour un tunnel
nommé avec jeton, exporter CLOUDFLARE_TUNNEL_TOKEN dans l'environnement, ou
utiliser ~/.cloudflared.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --port)
      [[ $# -ge 2 ]] || { echo "tunnel.sh: --port attend un numéro" >&2; exit 2; }
      port="$2"; shift 2 ;;
    --named)
      [[ $# -ge 2 ]] || { echo "tunnel.sh: --named attend un nom" >&2; exit 2; }
      name="$2"; shift 2 ;;
    --bin)
      [[ $# -ge 2 ]] || { echo "tunnel.sh: --bin attend un chemin" >&2; exit 2; }
      bin="$2"; shift 2 ;;
    --https)
      proto="https"; shift ;;
    -h|--help)
      usage; exit 0 ;;
    *)
      echo "tunnel.sh: option inconnue : $1" >&2
      usage >&2
      exit 2 ;;
  esac
done

case "$port" in
  ''|*[!0-9]*)
    echo "tunnel.sh: port invalide : $port" >&2
    exit 2 ;;
esac

if [[ "$bin" == */* ]]; then
  [[ -x "$bin" ]] || { echo "tunnel.sh: binaire introuvable ou non exécutable : $bin" >&2; exit 1; }
else
  command -v "$bin" >/dev/null 2>&1 || {
    echo "tunnel.sh: '$bin' introuvable. Installer cloudflared ou passer --bin /chemin/cloudflared (ou CLOUDFLARED_BIN)." >&2
    exit 1
  }
fi

if [[ -n "$name" ]]; then
  if [[ -n "${CLOUDFLARE_TUNNEL_TOKEN:-}" ]]; then
    # Jeton passé par variable d'environnement TUNNEL_TOKEN (pas dans argv).
    TUNNEL_TOKEN="$CLOUDFLARE_TUNNEL_TOKEN" exec "$bin" tunnel --no-autoupdate run
  fi
  exec "$bin" tunnel --no-autoupdate run "$name"
fi

# --protocol http2 : le transport QUIC par défaut (auto) subissait des rafales
# de ~100–200 ms toutes les 5–10 s à 16 Mbit/s sur le quick tunnel (STUTTER
# client `age ≈ trou` alors que le serveur écrivait régulièrement) ; le même
# flux sonde Playwright à 16 Mbit/s en http2 ne dépasse pas ~26 ms (RTT 20 ms
# contre ~30 ms en QUIC, 0 trou >60 ms sur 16 s). TCP 7844 passe partout où
# le tunnel fonctionne déjà ; cloudflared préconise http2 quand UDP/QUIC est
# dégradé.
tunnel_proto="${GSHINE_TUNNEL_PROTOCOL:-http2}"
if [[ "$proto" == "https" ]]; then
  exec "$bin" tunnel --no-autoupdate --metrics 127.0.0.1:0 --protocol "$tunnel_proto" --no-tls-verify --url "https://127.0.0.1:${port}"
fi
exec "$bin" tunnel --no-autoupdate --metrics 127.0.0.1:0 --protocol "$tunnel_proto" --url "http://127.0.0.1:${port}"
