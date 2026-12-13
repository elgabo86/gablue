#!/usr/bin/bash
# session-start.sh — (re)lance l'overlay manette dans la session Plasma qui
# démarre.
#
# Pourquoi un redémarrage et pas un simple `start` : `gablue-pad.service` vit
# dans le gestionnaire UTILISATEUR, partagé par toutes les sessions du compte.
# En revenant de la session console vers Plasma par le login, l'unité tourne
# encore — avec l'environnement de la session console (`WAYLAND_DISPLAY=
# gablue-gaming`) — et `WantedBy=graphical-session.target` ne redémarre JAMAIS
# une unité déjà active. Résultat constaté le 27/11/2026 sur gen1 : Home
# ouvrait un panneau dessiné sur un compositeur mort (rien à l'écran), et
# `kscreen-doctor` lancé par le script VRR héritait du vieil environnement,
# tombait sur le greffon Qt « xcb » absent et laissait une notification de
# crash (drkonqi).
#
# L'aller desktop → console est déjà couvert par `gablue-gaming-session`
# (`restart` aussi) ; c'est le retour qui manquait.
#
# Second rôle, indépendant de la manette : RÉARMER L'AUDIO HDMI au retour de la
# session console. En quittant, la console rend l'écran au compositeur de
# Plasma et le moniteur perd sa poignée de main audio : plus aucun son par
# l'écran, alors que tout est sain côté logiciel (PCM ALSA `RUNNING` en 48 kHz,
# codec HDA programmé, ELD valide, volumes à 100 %, aucun flux muet) et qu'un
# simple modeset ne change rien. Seul un cycle d'alimentation de l'écran rendait
# le son (mesuré le 13/12/2026 sur gen1 + AOC 24G2WG3) ; `--dpms off/on` est
# l'équivalent en logiciel. `gablue-gaming-session` pose un drapeau dans
# `$XDG_RUNTIME_DIR/gablue/` (vidé à chaque démarrage), consommé ici : le cycle
# n'a donc lieu qu'APRÈS une session console, jamais à un login ordinaire.
set -u

RT=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}

# --- Réarmement audio HDMI au retour de la session console -------------------
DRAPEAU=$RT/gablue/session-console
if [ -e "$DRAPEAU" ]; then
    rm -f "$DRAPEAU"
    # Seulement si l'écoute passe par l'écran : sur une sortie analogique, le
    # cycle ne réarmerait rien et ferait clignoter l'écran pour rien.
    if pactl get-default-sink 2>/dev/null | grep -q 'hdmi'; then
        kscreen-doctor --dpms off >/dev/null 2>&1 || true
        sleep 2   # le moniteur doit atteindre la veille, sinon rien ne change
        kscreen-doctor --dpms on >/dev/null 2>&1 || true
    fi
fi
# ---------------------------------------------------------------------------

# `gablue-pad off` (masque utilisateur) : ne rien relancer.
systemctl --user is-enabled --quiet gablue-pad.service || exit 0

# Le gestionnaire utilisateur ne connaît le nouveau compositeur qu'une fois
# `WAYLAND_DISPLAY` importé par Plasma : attendre que le socket existe, borné à
# 5 s (au-delà, on redémarre quand même — l'unité se relancera d'elle-même au
# prochain login).
for _ in $(seq 1 50); do
    wd=$(systemctl --user show-environment 2>/dev/null | sed -n 's/^WAYLAND_DISPLAY=//p')
    [[ -n "$wd" && -S "$RT/$wd" ]] && break
    sleep 0.1
done

systemctl --user restart gablue-pad.service 2>/dev/null || true
