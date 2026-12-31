# Instructions pour les agents - Gablue

## Vue d'ensemble du projet

Gablue est une distribution immuable personnalisée basée sur **Fedora Kinoite** (KDE Plasma), construite avec des Containerfiles et utilisant le processus de build **Universal Blue (uBlue)**. Le projet utilise buildah/podman pour la construction d'images container et rpm-ostree pour le déploiement immuable.

### Caractéristiques principales

- **Base** : Fedora Kinoite 45 (KDE Plasma)
- **Kernel** : OGC kernel depuis ublue-os/akmods (optimisé pour le gaming)
- **Mesa** : Terra Mesa (version plus récente pour meilleures performances, multilib fc45)
- **NVIDIA** : Support des pilotes NVIDIA closed et open-source via akmods
- **Virtualisation** : Mode DX avec Docker, Libvirt, QEMU
- **Gaming** : Optimisations poussées (Gamescope, MangoHud, schedulers)
- **gremote** : bureau Plasma distant d'un poste Gablue — serveur `gremote-streamd` (screencast KWin + VAAPI/Opus) et client natif `gremote-client` sur un même cœur de streaming que Gshine (`src/gshine/core`), tunnel SSH et machinerie de session conservée ; mode assistance à la demande (lien Cloudflare éphémère, jeton à usage unique, consentement local, bandeau/arrêt d'urgence) et transfert de fichiers (dépôt Wayland natif, presse-papiers `text/uri-list`, téléchargement inverse) (détail → `files/system/AGENTS.md`)
- **Gshine** : serveur de streaming de jeux local (`.lgp`/`.wgp`) dans un navigateur — gamescope headless, PipeWire + H.264 VAAPI + Opus, WebSocket/WebCodecs, manettes virtuelles uinput, clavier/souris XTest, tunnel HTTPS à la demande, `.desktop` et icône (détail → `src/gshine/AGENTS.md`)

## Variantes d'images

Le projet construit 6 variantes distinctes :

| Variante | Description | Kernel | NVIDIA | Trigger tag |
|----------|-------------|--------|--------|-------------|
| `gablue-main` | Image standard sans NVIDIA | OGC | - | `[main]`, `[all]` |
| `gablue-nvidia` | Pilotes NVIDIA closed-source | OGC LTS | nvidia-lts | `[nvidia]`, `[all]` |
| `gablue-nvidia-open` | Pilotes NVIDIA open-source | OGC | nvidia-open | `[nvidia]`, `[all]` |
| `gablue-main-dx` | Mode développement (DX) avec virtualisation + ROCm | OGC | - | `[dx]`, `[all]` |
| `gablue-nvidia-open-dx` | Mode DX NVIDIA Open (virtualisation + GPU NVIDIA) | OGC | nvidia-open | `[dx]`, `[nvidia]`, `[all]` |
| ~~`gablue-main-test`~~ | Image de test avec OpenGamepadUI (fc44) — **désactivé** | OGC | - | `[test]`, `[all]` |
| ~~`gablue-nvidia-open-test`~~ | Test NVIDIA Open avec OpenGamepadUI (fc44) — **désactivé** | OGC | nvidia-open | `[test]`, `[nvidia]`, `[all]` |

### Différences entre variantes

**Main vs NVIDIA** :
- NVIDIA installe les pilotes depuis `ghcr.io/ublue-os/akmods-${NVIDIA_FLAVOR}`
- `NVIDIA_FLAVOR=nvidia-lts` pour les pilotes closed, `NVIDIA_FLAVOR=nvidia-open` pour les open
- Installation via `nvidia-install.sh` de ublue-os (gère driver, kmod, container-toolkit, supergfxctl, SELinux, dracut)
- Paquets additionnels gérés par nvidia-install.sh : `supergfxctl`, `supergfxctl-plasmoid` (Kinoite)

**Main vs DX** :
- DX inclut Docker CE, Libvirt, QEMU, virt-manager
- Activation automatique des services Docker et libvirt
- Groupes utilisateurs supplémentaires configurés

**Images de test (branche `test`)** :
- Les anciennes variantes `-test` (gablue-main-test, gablue-nvidia-open-test) avec OpenGamepadUI sont **obsolètes** — les Containerfiles et scripts `-test` restent dans le dépôt pour référence mais ne sont plus buildés
- La nouvelle approche utilise une **branche `test`** : pousser des modifs sur `refs/heads/test` déclenche le build de `gablue-main-test` et `gablue-nvidia-open-test` (packages GHCR séparés, tag `latest`) — les modifs sont testées sur les packages `-test` sans toucher aux packages stables
- Le schedule hebdomadaire (vendredi) ne build que `main` → `latest` n'est jamais pollué par les modifs de test
- `update-readme` est exclu sur la branche `test` (pour ne pas écraser le README avec des versions de test)
- Seules 2 variantes sont buildées sur `test` : `gablue-main-test` et `gablue-nvidia-open-test` (les autres jobs restreignent leur condition à `github.ref == 'refs/heads/main'`)
- Côté client : `rpm-ostree rebase ostree-unverified-registry:ghcr.io/elgabo86/gablue-main-test:latest` pour tester, puis `gablue-main:latest` pour revenir
- Quand les modifs sont validées, merger `test` dans `main` (le schedule propage sur `latest`)

## Structure du projet

```
.
├── Containerfile-gablue                   # Containerfile principal (toutes variantes, stable et test)
├── cosign.pub                             # Clé publique pour signature
├── src/
│   ├── artitux-kmod/                       # Module kernel Artitux (XCR0/UMIP par processus)
│   │   ├── main.c                          # Source amont Lumice/artitux (AGPL-3.0)
│   │   ├── Makefile                        # Compilation kernel (Kbuild)
│   │   └── NOTICE                          # Provenance, commit et SHA256
│   ├── bluez/                              # Patch BlueZ (cable pairing DualSense/DS4, option pad-usb)
│   ├── composefs-fix/                      # Correction espace libre Dolphin sur composefs
│   │   ├── composefs-fix.c                 # Hook LD_PRELOAD (intercepte statfs/statvfs)
│   │   └── Makefile                        # Compilation (.so)
│   ├── cpuid-fault/                         # Module kernel CPUID faulting (AMD)
│   │   ├── inc/                            # En-têtes (vmcb_layout.h, host_state.h)
│   │   ├── src/                            # Sources assembleur + C
│   │   └── Makefile                        # Compilation kernel (Kbuild)
│   ├── dscolor/                            # Couleurs vocales pour la lightbar DualSense (/usr/bin/dscolor)
│   │   ├── AGENTS.md                      # Commandes vocales, hidraw, micro DualSense, tests
│   │   ├── dscolor                        # Script principal Python (stdlib uniquement)
│   │   └── tests/                         # Parseur, rapports hidraw, E2E TinyASR
│   ├── ds2xbox/                           # Sources C du convertisseur DualSense → Xbox
│   │   ├── ds2xbox.c                      # Programme principal (evdev, uinput)
│   │   └── Makefile                       # Compilation
│   ├── dualsense-neo/                     # Driver audio DualSense Bluetooth (Rust, sink HP/jack + source micro)
│   │   ├── AGENTS.md                      # Contrat, patchs Gablue (mute kernel, priorité BT)
│   │   └── NOTICE                         # Provenance, commit, licences
│   ├── hid-playstation-kmod/              # Module kernel hid-playstation patché (micro BT DualSense)
│   │   ├── hid-playstation.c              # Source stable v7.3.9 + filtre des rapports micro BT 0x31
│   │   ├── Makefile                       # Compilation kernel (Kbuild)
│   │   └── NOTICE                         # Provenance, SHA256, modification Gablue
│   ├── gablue-pad/                        # Overlay manette + appairage USB/Bluetooth (BlueZ patché)
│   │   ├── gpad/                          # Overlay Wayland (Rust, layer-shell, shm)
│   │   ├── trigger/                       # Déclencheur Home / combos / menu système (C)
│   │   ├── gate/                          # Gate BPF LSM + démon root (coupe les manettes)
│   │   ├── kbd/ mouse/ inhibit/ rumble/   # Clavier virtuel, souris, inhibition écran, vibration
│   │   ├── kwin/ scripts/ sounds/         # Scripts KWin, lancements du menu, sons
│   │   ├── AGENTS.md                      # Contrat, services, options, installation
│   │   └── Makefile                       # Compilation C + installation des données
│   ├── gablue-pads/                       # Logique BlueZ partagée gpad + glauncher (Rust, bluetoothctl sans démon)
│   ├── gablue-rec/                         # Enregistreur / replay écran (KMS + VAAPI)
│   │   ├── AGENTS.md                       # Contrat : config, socket, pièges, mesures
│   │   ├── gpad-rec.c                      # Capture KMS + encodage VAAPI + anneau replay
│   │   └── banc/                           # Client de socket pour le banc
│   ├── gablue-apk-installer/               # Installateur APK (Python modulaire)
│   │   ├── AGENTS.md                        # Paquet, appareils, installation
│   │   ├── gablue-apk-installer            # Lanceur /usr/bin (sys.path + main)
│   │   └── gablue_apk_installer/           # Paquet : app, window, device, install, dialogs/
│   ├── gablue-dualsense/                   # Sources C de l'outil firmware DualSense / Edge
│   │   ├── AGENTS.md                       # Protocole, détection de famille, invariants
│   │   ├── dualsense-ctl.c                # État + flash (hidapi, rapports 0xF4/0xF5)
│   │   └── Makefile                       # Compilation (hidapi-devel)
│   ├── gablue-isomount/                    # Sources C du monteur d'images disque
│   │   ├── gablue-isomount.c              # Programme principal (UDisks2 DBus, Dolphin)
│   │   └── Makefile                       # Compilation
│   ├── gablue-manager/                     # Sources de Gablue Manager (Python modulaire)
│   │   ├── AGENTS.md                       # Paquet, dialogues, privilèges
│   │   ├── gablue-manager                  # Lanceur /usr/bin (sys.path + main)
│   │   └── gablue_manager/                 # Paquet : app, window, dialogs/, local, ssh…
│   ├── glauncher/                          # Lanceur de jeux (Rust, iced)
│   │   ├── AGENTS.md                       # Contrat : vues, manette, cache, KWin
│   │   ├── src/                            # app, library, covers, gamepad, kwin…
│   │   └── assets/                         # Visuels embarqués (include_bytes!)
│   ├── gablue-share/                       # Partage de dossiers LAN/Tailscale
│   │   ├── AGENTS.md                       # Protocole, découverte, invariants
│   │   ├── gablue_share/                   # GUI PySide6 (découverte, navigation, transferts)
│   │   └── daemon/                         # Démon Rust `gablue-shared` (src/, tests/)
│   ├── gshine/                             # Gshine : streaming de jeux local dans le navigateur
│   │   ├── AGENTS.md                       # Contrat : pipeline, WS+WebCodecs, intégration image
│   │   ├── src/                            # Serveur Rust, helper GStreamer embarqué
│   │   ├── web/                            # Client WebSocket + WebCodecs + manette tactile
│   │   ├── assets/                         # Icône ruby du tray (embarquée)
│   │   └── tests/                          # Harnais d'intégration/headless
│   ├── gwine-launcher/                     # Sources du lanceur gwine (Bash modulaire)
│   │   ├── AGENTS.md                        # Contrat du lanceur (CLI, structure, build)
│   │   ├── gwine                           # Script point d'entrée
│   │   ├── build.sh                        # Assemblage du fichier standalone
│   │   ├── completions/                    # Completions bash et zsh
│   │   └── lib/                            # Bibliothèques modulaires (~60 fichiers)
│   │       └── AGENTS.md                    # Architecture, modules, points techniques
│   ├── lgplaunch/                          # Sources de lgplaunch (Bash modulaire)
│   │   ├── AGENTS.md                        # Modules, montage LGP, overlays
│   │   ├── lgplaunch                       # Lanceur de développement (source lib/)
│   │   ├── build.sh                        # Assemblage lib/*.sh → standalone
│   │   └── lib/                            # Modules (core, lgp, saves, exe, modes…)
│   ├── tinyasr/                           # Surcharge Gablue de TinyASR (paquet image, sans PyAV)
│   │   ├── AGENTS.md                      # Modèle fr-de, cache système, décodage ffmpeg
│   │   └── _audio.py                      # Décodage fichiers par ffmpeg système
│   ├── gablue-tts/                        # Synthèse vocale locale (/usr/bin/gablue-tts, Piper)
│   │   ├── AGENTS.md                      # Contrat, voix Piper medium int8, build
│   │   ├── gablue-tts                     # Wrapper Bash (WAV/lecture pw-play)
│   │   ├── VOICE-NOTICE                   # Attribution voix (CC-BY 4.0) et moteur
│   │   └── COPYING                        # Licence GPL-3.0 de piper1-gpl
│   └── tvqt/                               # Sources de Gablue TV (Python modulaire)
│       ├── AGENTS.md                        # Paquet, vues, manettes, EPG
│       ├── tvqt                            # Lanceur /usr/bin (sys.path + main)
│       └── gablue_tv/                      # Paquet : app, window, grid, guide…
├── files/
│   ├── AGENTS.md                          # Conventions Bash/Containerfile, build, dépannage
│   ├── scripts/                           # Scripts d'installation bash
│   │   ├── AGENTS.md                      # Détail des scripts de build (copr → cpuid-fault)
│   │   ├── artitux-kmod                   # Compilation module kernel Artitux (XCR0/UMIP)
│   │   ├── bluez                         # Compilation bluetoothd patché Gablue (étape jetable)
│   │   ├── bluez-install                 # Installation du bluetoothd patché dans l'image
│   │   ├── build-c                       # Compilation sources C
│   │   ├── build-dscolor                  # Installation de la commande dscolor
│   │   ├── build-gablue-tts               # Compilation piper1-gpl + voix Piper (étape jetée)
│   │   ├── gablue-tts-install             # Commande gablue-tts + test de fumée WAV
│   │   ├── build-gwine                    # Assemblage script gwine standalone
│   │   ├── build-tinyasr                  # TinyASR + modèles fr-de dans l'image
│   │   ├── build-vgmstream                # vgmstream-cli épinglé (sets .txtp/.fsb)
│   │   ├── cleanup                        # Nettoyage intermédiaire
│   │   ├── copr                           # Configuration dépôts COPR
│   │   ├── cpuid-fault                    # Compilation module kernel CPUID faulting
│   │   ├── finalize                       # Finalisation de l'image
│   │   ├── initramfs                      # Génération initramfs
│   │   ├── install-kmods                 # Helper installation kmods (vérification existence RPMs)
│   │   ├── kernel                        # Installation kernel OGC + akmods
│   │   ├── mesa                           # Installation Mesa Terra (multilib fc44)
│   │   ├── nvidia                         # Installation pilotes NVIDIA via akmods
│   │   ├── post-install                   # Post-installation principale
│   │   ├── rpm                            # Paquets RPM (avec libs 32-bit Wine/Proton)
│   │   └── systemd                        # Activation services systemd
│   └── system/                            # Fichiers système à copier
│       ├── AGENTS.md                      # Docs des fichiers système (/etc, usr/bin, ujust…)
│       ├── all/                           # Fichiers communs à toutes les variantes
│       │   ├── etc/xdg/                   # Configs XDG système (kwinrulesrc VRR, autostart, blacklist)
│       │   └── usr/                       # Binaires, scripts, configurations, services
│       ├── main/                          # Réservé variante main (actuellement vide)
│       └── nvidia-common/                 # Fichiers communs nvidia + nvidia-open (modprobe, udev PM, SELinux, CDI, distrobox)
├── installer/                             # Build ISO live (Containerfile payload, build.sh, hooks Titanoboa)
│   └── AGENTS.md                          # Fonctionnement du live + build local
├── local-build/                           # Build ISO local (build-iso.sh)
├── .github/
│   ├── AGENTS.md                          # Docs workflows CI
│   ├── actions/                           # Composite actions locales
│   │   └── mount-btrfs-storage/           # Montage loopback BTRFS compressé sur "/"
│   │       └── action.yml
│   ├── workflows/                         # Workflows GitHub Actions
│   │   ├── gablue-builds.yml              # Workflow principal de build (job `retry` inclus)
│   │   ├── reusable-gablue-image.yml      # Workflow réutilisable (une image)
│   │   ├── build-gablue-live-isos.yml     # ISOs live : planifiée, dispatch, appels tagués
│   │   ├── reusable-gablue-iso.yml        # Workflow réutilisable (build ISO)
│   │   ├── clean-gablue-images.yml        # Nettoyage anciennes images
│   │   └── bump-image-digests.yml         # Bump hebdo digests images pinnées (PR auto)
│   └── dependabot.yml                     # Configuration Dependabot
└── README.md
```

## Build et conventions de code

Conventions transverses : scripts Bash en français (`#!/usr/bin/bash`,
`set -eoux pipefail`, indentation 4 espaces, variables entre guillemets),
Containerfile une instruction par ligne (mounts cache/bind/tmpfs, `/ctx/cleanup`
en fin de RUN), appels aux scripts via `/ctx/<script>`.

Commandes de build, vérification de l'image, conventions détaillées
(Bash/Containerfile), gestion des erreurs, tests et dépannage →
`files/AGENTS.md`.

## Messages de commit et tags

**Les messages de commit doivent être rédigés en anglais.**

Les tags dans les messages de commit déclenchent les builds :

| Tag | Images déclenchées |
|-----|-------------------|
| `[iso]` | gablue-main, gablue-main-dx, gablue-nvidia, gablue-nvidia-open, gablue-nvidia-open-dx (ISOs live) |
| `[all]` | Toutes les images |
| `[all-iso]` | Toutes les images **puis** les ISOs live automatiquement (chaînage via `workflow_run` une fois les images publiées) |
| `[main]` | gablue-main |
| `[nvidia]` | gablue-nvidia, gablue-nvidia-open |
| `[dx]` | gablue-main-dx |
| ~~`[test]`~~ | ~~gablue-main-test, gablue-nvidia-open-test~~ (désactivé — utiliser la branche `test`, voir ci-dessous) |

**Branche `test`** : un push sur `refs/heads/test` déclenche `build-main` et `build-nvidia-open` qui construisent les packages séparés `gablue-main-test` et `gablue-nvidia-open-test` (tag `latest`). Aucun tag de commit nécessaire — n'importe quel push sur la branche `test` déclenche le build. Le schedule (hebdomadaire, vendredi 02:00 UTC) ne build que `main` → `latest` n'est jamais pollué.

**Exemples** :
```bash
# Branche main (avec tags de commit)
git commit -m "[main] Update KDE packages"
git commit -m "[nvidia] Update NVIDIA drivers to 550"
git commit -m "[iso] Trigger live ISO build"
git commit -m "[all] Migrate to fc44 and OGC kernel"

# Branche test (pas de tag nécessaire)
git checkout test
git commit -m "test: experimental feature"
git push origin test
```

## Plusieurs sessions en parallèle

**Le dépôt est partagé par plusieurs sessions (et par des éditions à la main)
en même temps : l'arbre de travail peut contenir du travail d'autrui, modifié
ET non suivi.** Un commit est public et déclenche un build `[all]` de 5 images
avec ce qu'il contient — y glisser du code inachevé d'une autre session casse
le build pour tout le monde (vécu 21/11/2026 : `git add -A` a embarqué du
retroplayer en cours).

- **Avant toute session de travail : `git pull --rebase`** sur la branche
  courante — d'autres sessions poussent sur `main` ; sans pull on lit et on
  modifie une base périmée (conflit, fichier déjà corrigé ailleurs, build `[all]`
  déclenché sur un état ancien). Si l'arbre contient du travail d'autrui, le
  pull refuse : ne pas le contourner (`stash`/`clean` interdits ci-dessous),
  le signaler et traiter d'abord les chemins non concernés.
- **Jamais `git add -A`, `git add .`, `git commit -a`, `git commit --all`** :
  indexer uniquement les chemins de la tâche, explicitement
  (`git add files/scripts/build-c src/gablue-pad/...`).
- **Avant chaque commit, `git status --short`** : tout fichier qu'on n'a pas
  touché soi-même appartient à une autre session et reste hors du commit
  (fichiers suivis modifiés comme nouveaux fichiers non suivis).
- **Après le commit, `git show --stat HEAD`** : la liste doit correspondre
  exactement à la tâche ; vérifier aussi avant un `push`.
- Si un commit déjà poussé contient du travail étranger : le corriger
  **immédiatement** (`git reset --soft HEAD~1`, re-commit des seuls chemins de
  la tâche, `--force-with-lease`) et le signaler ; annuler le run déclenché.
- **Ne jamais** `git stash`, `git checkout --`, `git restore` ni `git clean`
  sur des chemins qu'on n'a pas soi-même modifiés.

## Sécurité

### Clés et signatures

- **cosign.pub** : Clé publique pour vérification des images
- **gablue-kmod.der** : Certificat Secure Boot pour les modules kernel customs (signé par `GABLUE_KMOD_KEY`, enrollé via `ujust secureboot`)
- **gablue-secure-boot.der** : Certificat Secure Boot pour les kmods ublue-os (enrollé via `ujust secureboot`)
- Ne jamais commiter les clés privées (`cosign.key`, `gablue-kmod.key`)
- Les images sont signées automatiquement dans le workflow

### Bonnes pratiques

- Secrets par variables d'environnement, jamais en clair ; ne jamais commiter de clé privée
- Vérifier les signatures des dépôts ajoutés et désactiver chaque dépôt après installation ; `|| true` réservé aux commandes optionnelles
- Limiter les permissions des fichiers exécutables ; actions CI épinglées par SHA → `.github/AGENTS.md`

### SELinux

- Modules personnalisés compilés depuis `.te` dans post-install
- Module NVIDIA container installé par nvidia-install.sh (`nvidia-container.pp` dans `files/system/nvidia-common/`)
- Configuration pour les conteneurs avec accès GPU

## Langue et internationalisation

- **Documentation** : Français
- **Commentaires de code** : Français
- **Messages utilisateur** : Français (alias, scripts, etc.)
- **Variables** : Anglais ou français cohérent
- **Commits** : Anglais (avec tags obligatoires)

## Ressources et liens

- **Universal Blue** : https://universal-blue.org/
- **Bazzite** : https://github.com/ublue-os/bazzite
- **Fedora Kinoite** : https://fedoraproject.org/kinoite/
- **Terra** : https://github.com/terrapkg
- **Documentation uBlue** : https://docs.universal-blue.org/
- **RetroPlayer** : dépôt séparé `https://github.com/elgabo86/retroplayer` (recréé le 30/12/2026 ; image OCI `ghcr.io/elgabo86/retroplayer` épinglée par digest dans `Containerfile-gablue`, bump hebdo par `bump-image-digests.yml`) — zxtune et `libretrozxtune.so` sont compilés là-bas, plus dans Gablue
- **Gshine** : `src/gshine/` (migré depuis `~/Projets/gshine` le 24/12/2026)

## Architecture documentaire (AGENTS.md)

OpenCode ne charge au démarrage que le AGENTS.md global + racine ; les
AGENTS.md des sous-dossiers sont chargés automatiquement quand l'agent
lit/travaille dans ces dossiers. La racine = contrat global ; le détail par
domaine vit dans le sous-dossier concerné. Zéro duplication entre docs.

**RÈGLE** : chaque AGENTS.md (racine et sous-dossiers) DOIT être mis à jour
avant chaque commit qui modifie ce qu'il couvre. Ne jamais committer sans
vérifier que la doc du domaine reflète l'état exact. Un domaine qui grossit →
son propre AGENTS.md de sous-dossier + pointeur dans l'index ci-dessous.

### Index des documents

| Domaine | Document | À lire AVANT de... |
|---------|----------|--------------------|
| Conventions d'écriture (Bash, Containerfile), build/vérification, erreurs, tests, dépannage | `files/AGENTS.md` | modifier le `Containerfile-gablue`, une étape RUN ou écrire un script |
| Scripts de build (détail copr → cpuid-fault, post-install, systemd) | `files/scripts/AGENTS.md` | modifier ou ajouter un script appelé par un RUN |
| Fichiers système (/etc, /usr/bin, binfmt, ujust, plasmoid) | `files/system/AGENTS.md` | modifier `files/system/` |
| Workflows CI | `.github/AGENTS.md` | modifier `.github/` ou un tag de commit |
| ISO live / installateur | `installer/AGENTS.md` | modifier `installer/` ou `local-build/` |
| Lanceur gwine (CLI, structure, build) | `src/gwine-launcher/AGENTS.md` | modifier `gwine`, `build.sh` ou `completions/` |
| gwine — modules `lib/` (architecture, composants, overlays, shims) | `src/gwine-launcher/lib/AGENTS.md` | modifier un fichier de `src/gwine-launcher/lib/` |
| Gablue Manager (GUI, paquet `gablue_manager`) | `src/gablue-manager/AGENTS.md` | modifier `src/gablue-manager/` ou un dialogue |
| TV Gablue (tvqt, paquet `gablue_tv`) | `src/tvqt/AGENTS.md` | modifier `src/tvqt/` ou une vue |
| Partage de fichiers (GUI `gablue-share` + démon Rust `gablue-shared`) | `src/gablue-share/AGENTS.md` | modifier `src/gablue-share/` |
| Installateur APK (paquet `gablue_apk_installer`) | `src/gablue-apk-installer/AGENTS.md` | modifier `src/gablue-apk-installer/` |
| Firmware DualSense / Edge (`gablue-dualsense`) | `src/gablue-dualsense/AGENTS.md` | modifier `dualsense-ctl.c`, le script `/usr/bin/gablue-dualsense` ou la détection de famille |
| dscolor (couleurs vocales lightbar DualSense) | `src/dscolor/AGENTS.md` | modifier `src/dscolor/` ou `build-dscolor` |
| Synthèse vocale `gablue-tts` (piper1-gpl, voix Piper française dans l'image) | `src/gablue-tts/AGENTS.md` | modifier `src/gablue-tts/`, `build-gablue-tts`/`gablue-tts-install` ou la voix |
| TinyASR (paquet image, surcharge `_audio.py` ffmpeg, modèle fr-de) | `src/tinyasr/AGENTS.md` | modifier `src/tinyasr/`, `build-tinyasr` ou le cache système des modèles |
| Audio des manettes (`dualsense-neo` DualSense BT, `gablue-ds4bt` DS4 BT, `hid-playstation-kmod`, WirePlumber USB) | `src/dualsense-neo/AGENTS.md` et `files/system/AGENTS.md` | modifier l'audio DualSense/DS4, leurs services, la règle WirePlumber ou le module `hid-playstation` |
| lgplaunch (modules Bash `lib/`) | `src/lgplaunch/AGENTS.md` | modifier `src/lgplaunch/` |
| RetroPlayer (dépôt séparé : source, zxtune, image OCI) | `elgabo86/retroplayer` (`AGENTS.md` là-bas) | modifier RetroPlayer côté Gablue : `Containerfile-gablue`, `bump-image-digests.yml`, `.desktop`/icône |
| Gshine (streaming de jeux local, capture PipeWire/H.264, tunnel, `.desktop`) | `src/gshine/AGENTS.md` | modifier `src/gshine/` ou son intégration image |
| Manette : overlay, déclencheur, gate BPF, options | `src/gablue-pad/AGENTS.md` | modifier `src/gablue-pad/`, un geste, une unité ou un réglage du pad |
| BlueZ partagé (`gablue-pads`) : inventaire, scan, appairage, oublier | `src/gablue-pad/AGENTS.md` | modifier `src/gablue-pads/` (gpad et glauncher en dépendent) |
| Enregistreur / replay écran (KMS + VAAPI, socket d'état) | `src/gablue-rec/AGENTS.md` | modifier `src/gablue-rec/`, brancher capture/replay dans l'overlay ou toucher aux privilèges DRM |

Changements suivant la racine :
- Ajout d'une nouvelle variante d'image
- Modification de la structure du projet ou des conventions transverses
- Changement des dépôts ou sources, ajout de nouvelles conventions
- Nouveau/déplacement d'un AGENTS.md de sous-dossier (index ci-dessus)

<!-- tickets:start -->
## Suivi par tickets

Les demandes vivent en tickets (plugin `@ceski23/opencode-tickets`), dans
`.opencode/tickets/TK-n.md`. Statuts : `open`, `in_progress`, `closed`. Un ticket
n'est *ready* que si tous ses `blocked_by` sont `closed`.

Boucle d'un tour :

1. `.opencode/verrou.sh boucle` — renouvelle le verrou de boucle. Échec = une autre
   boucle travaille : s'arrêter.
2. `ticket.search { status: "in_progress" }` → un ticket déjà commencé est **repris**
   (sinon il devient invisible : on ne le retrouve pas par `ready`).
3. Sinon `ticket.search { ready: true }` en **une passe**, en écartant les labels
   `reporte`, `echec` et `question` : un ticket parqué n'est jamais repris par la
   boucle (décision humaine via `statut.sh`), `question` attend une réponse.
4. `.opencode/verrou.sh claim TK-n` — échec = un autre agent l'a déjà : prendre le suivant.
5. `ticket.update { status: "in_progress" }` **avant** de toucher au code.
6. Lire le ticket en entier (`## Je veux`, `## Fini quand`, `## Ne pas`) et faire
   exactement ça, rien de plus.
7. `./check.sh` ; vert → `ticket.update { status: "closed", append_body: "## Rapport"
   + sortie brute }`, `.opencode/verrou.sh libere TK-n`, puis
   `git add -A && git commit -m "TK-n: <titre>"`.
8. **Parquer un ticket** — après **trois `check.sh` rouges consécutifs** (aucun vert
   entre eux ; un rouge suivi d'un vert est normal) OU plus de 45 min dessus
   (`.opencode/verrou.sh etat` donne l'âge depuis la première prise) : remettre
   l'arbre au dernier commit (`git reset --hard HEAD && git clean -fd -e
   .opencode/tickets/` — annule la tentative non prouvée, garde les tickets), puis
   `status: "open"`, `add_labels: ["reporte"]` (plus `echec` si c'était un vrai échec),
   `## Échec` ou `## Report` avec la raison, `verrou.sh libere TK-n`, puis le suivant.
   Un ticket parqué n'est jamais repris par la boucle : il attend une décision humaine.
   **Besoin d'une réponse humaine** (choix, accès, contenu, arbitrage) : parquer avec
   `add_labels: ["reporte", "question"]` et écrire la question précise dans
   `## Report` en une ligne terminée par « réponse attendue : ». Sous goal, l'outil
   `question` est refusé : on ne demande jamais, on parque et on continue.
9. Un seul ticket par tour. Une idée en passant devient un ticket, elle ne s'applique pas.

La boucle s'arrête quand `.opencode/verif.sh` sort 0 ; la preuve finale cite sa sortie **et**
la liste des tickets restés en `question`/`reporte` (`ticket.search { labels: ["question"] }`).

Ne jamais écrire dans `.opencode/tickets/` à la main. Ne pas modifier `check.sh` ni
`.opencode/verif.sh`, ni affaiblir un test existant pour le faire passer. Annuler un ticket :
`closed` + label `annule`. Les interdits propres au projet, s'il en a, priment sur
ce bloc.
<!-- tickets:end -->
