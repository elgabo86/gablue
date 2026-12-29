"""Services et pilotes de la machine (locale ou distante).

Une seule page réunit l'**état** des services Gablue (même récap que la
section « Services » de « Matériel et système », source unique
`services_recap_from`) et leurs **actions** existantes : bascules Docker,
DisplayLink, Gshine, OpenCode, options de la manette Gablue, pilotes/options
(Vulkan low-latency, Wi-Fi Broadcom wl, historique atuin), et actions directes
Serveur SSH / Annonce locale, Tailscale et Partage local (dialogues existants).

En local, tout passe par les helpers `/usr/libexec` en `sudo -n` ; sur un poste
distant, par la **même** sonde `services_probe_script` et le **même** script
`system_apply_script` exécutés par SSH (aucun helper différent, mot de passe
demandé seulement si la règle NOPASSWD manque).
"""

from PySide6.QtCore import Qt
from PySide6.QtWidgets import (
    QApplication, QCheckBox, QDialog, QFrame, QHBoxLayout, QLabel, QMessageBox,
    QPushButton, QScrollArea, QVBoxLayout, QWidget,
)

from ..constants import COLOR_OFFLINE, COLOR_ONLINE
from ..local import (
    docker_available, parse_gablue_progress, parse_services_probe,
    remote_helpers_nopasswd, services_probe_script, services_state_local,
    system_apply_script,
)
from ..ssh import (
    ask_remote_password, remote_sudo_prefix, ssh_capture,
)
from ..tasks import LocalTaskDialog, RemoteTaskDialog, start_task
from ..uiutil import recommendation_badge, set_recommendation
from ..util import address_text, display_name
from .share import ShareDialog
from .tailscale import TailscaleDialog

# Libellé de la case, puis description affichée dessous.
CHOICE_LABELS = {
    "displaylink": (
        "DisplayLink",
        "Pour les docks et adaptateurs d'écran en USB.",
    ),
    "docker": (
        "Docker",
        "Démarre le service Docker au boot.",
    ),
    "low_latency": (
        "Vulkan low-latency",
        "Réduit la latence des jeux Vulkan (nouvelle session).",
    ),
    "broadcom_wl": (
        "Wi-Fi Broadcom wl",
        "Pilote propriétaire pour vieux MacBooks.",
    ),
    "atuin": (
        "Historique atuin",
        "Historique commun à vos terminaux. Ctrl-R pour l'ouvrir.",
    ),
    "gshine": (
        "Gshine",
        "Streaming de jeux local dans le navigateur (port 8090) ; démarre "
        "au boot même sans session ouverte. Le groupe input (manettes "
        "virtuelles) est pris en compte au redémarrage.",
    ),
    "opencode": (
        "OpenCode",
        "Serveur de fond des sessions et des automatisations ; démarre au "
        "boot même sans session ouverte. Décocher ne coupe pas la session "
        "en cours.",
    ),
    "pad_menu": (
        "Menu Home",
        "Home ouvre le panneau de jeu et le menu système.",
    ),
    "pad_shortcuts": (
        "Raccourcis manette",
        "Captures, enregistrement et clavier virtuel depuis la manette.",
    ),
    "pad_inhibit": (
        "Blocage de la veille",
        "L'écran ne se verrouille pas tant qu'une manette est connectée.",
    ),
    "pad_usb": (
        "Appairer les manettes au branchement USB",
        "Prépare l'appairage Bluetooth d'une manette Sony branchée en USB, "
        "sans redémarrage Bluetooth ; elle reste jouable en USB. Désactivé : "
        "aucune lecture/écriture de la manette ni demande d'appairage.",
    ),
}

# Mot affiché dans la confirmation, selon l'état de la case.
CHOICE_STATE = {
    "displaylink": {True: "activé", False: "désactivé"},
    "docker": {True: "activé", False: "désactivé"},
    "low_latency": {True: "activée", False: "désactivée"},
    "broadcom_wl": {True: "activé", False: "désactivé"},
    "atuin": {True: "activée", False: "désactivée — historique conservé"},
    "gshine": {True: "activé", False: "désactivé"},
    "opencode": {True: "activé", False: "désactivé"},
    "pad_menu": {True: "le menu : activé", False: "le menu : désactivé"},
    "pad_shortcuts": {
        True: "les raccourcis : activés", False: "les raccourcis : désactivés",
    },
    "pad_inhibit": {
        True: "la veille bloquée", False: "la veille autorisée",
    },
    "pad_usb": {
        True: "l'appairage USB : activé", False: "l'appairage USB : désactivé",
    },
}

# Valeur recommandée pour la machine : les réglages de confort Gablue allumés.
# DisplayLink et le Wi-Fi Broadcom n'en ont pas : ils dépendent du matériel
# présent, pas d'un « bon » réglage — une pastille y dirait « décochez » à
# quelqu'un qui a justement le dock ou la carte.
CHOICE_RECOMMENDED = {
    "low_latency": True,    # réglage Gablue
}


class ServicesDialog(QDialog):
    """Page Services : état des services + réglages/actions, local ou distant."""

    ROWS = (
        "displaylink", "docker", "low_latency", "broadcom_wl", "atuin",
        "gshine", "opencode", "pad_menu", "pad_shortcuts", "pad_inhibit",
        "pad_usb",
    )

    def __init__(self, parent=None, host: dict | None = None):
        super().__init__(parent)
        self.host = dict(host or {})
        remote = bool(self.host)
        self.setWindowTitle(
            "Services" + (f" — {display_name(self.host)}" if remote else "")
        )
        self.setModal(True)
        self.setMinimumWidth(700)

        root_layout = QVBoxLayout(self)
        root_layout.setContentsMargins(24, 22, 24, 20)
        root_layout.setSpacing(10)

        heading = QLabel("Services", self)
        heading.setObjectName("title")
        root_layout.addWidget(heading)

        note = QLabel(
            f"État et réglages de {address_text(self.host)}, par SSH. "
            "Vulkan et atuin prennent effet à sa nouvelle session."
            if remote else
            "État des services et réglages de cette machine. Vulkan et "
            "atuin prennent effet à la nouvelle session.",
            self,
        )
        note.setObjectName("subtitle")
        note.setWordWrap(True)
        root_layout.addWidget(note)

        self.rows_widget = QWidget(self)
        self.rows_layout = QVBoxLayout(self.rows_widget)
        self.rows_layout.setContentsMargins(0, 0, 0, 0)
        self.rows_layout.setSpacing(8)

        # Section 1 : l'état de chaque service, identique au récap de
        # « Matériel et système » (même fonction d'analyse).
        self.status_title = QLabel("État des services", self.rows_widget)
        self.status_title.setObjectName("specLabel")
        self.rows_layout.addWidget(self.status_title)
        self.status_box = QWidget(self.rows_widget)
        self.status_layout = QVBoxLayout(self.status_box)
        self.status_layout.setContentsMargins(0, 0, 0, 0)
        self.status_layout.setSpacing(2)
        self.rows_layout.addWidget(self.status_box)
        self._status_lines: list[QWidget] = []

        # Section 2 : les actions existantes (cases à cocher, un seul
        # « Appliquer » groupé).
        self.actions_title = QLabel("Réglages et pilotes", self.rows_widget)
        self.actions_title.setObjectName("specLabel")
        self.rows_layout.addWidget(self.actions_title)

        # Défilement : l'état des services + les rangées d'actions ne tiennent
        # pas sur un écran 720p (Steam Deck exceptée, 800 px). Le dialogue
        # garde sa hauteur naturelle quand le contenu est plus court.
        self.scroll = QScrollArea(self)
        self.scroll.setWidgetResizable(True)
        self.scroll.setFrameShape(QFrame.NoFrame)
        self.scroll.setWidget(self.rows_widget)
        root_layout.addWidget(self.scroll, 1)
        self.frames: dict[str, QFrame] = {}
        self.checks: dict[str, QCheckBox] = {}
        self.recommendations: dict[str, QLabel] = {}
        for key in self.ROWS:
            self._add_row(key)

        buttons = QHBoxLayout()
        buttons.setSpacing(10)
        self.hint_label = QLabel(self)
        self.hint_label.setObjectName("hostStatus")
        buttons.addWidget(self.hint_label)
        buttons.addStretch(1)
        self.close_button = QPushButton("Fermer", self)
        self.close_button.setObjectName("ghost")
        self.close_button.setCursor(Qt.PointingHandCursor)
        # « Fermer » passe par reject() : avec des cases modifiées, il demande
        # confirmation au lieu de jeter les choix en silence.
        self.close_button.clicked.connect(self.reject)
        buttons.addWidget(self.close_button)
        self.apply_button = QPushButton("Appliquer", self)
        self.apply_button.setObjectName("accent")
        self.apply_button.setCursor(Qt.PointingHandCursor)
        self.apply_button.clicked.connect(self.apply_changes)
        buttons.addWidget(self.apply_button)
        root_layout.addLayout(buttons)

        self.state: dict = {"ok": False}
        self.initial: dict[str, bool] = {}
        self.refresh()
        self._fit_rows()

    # -- présentation -------------------------------------------------------
    def _fit_rows(self) -> None:
        """Hauteur des cartes, plafonnée à l'écran (le reste défile)."""
        self.rows_widget.adjustSize()
        content = self.rows_widget.minimumSizeHint().height()
        screen = QApplication.primaryScreen()
        available = screen.availableGeometry().height() if screen else 900
        limit = max(240, available - 190)
        self.scroll.setMinimumHeight(min(content, limit))
        slack = max(0, self.rows_widget.sizeHint().height() - content)
        self.resize(
            700, min(self.sizeHint().height() - slack, available - 40)
        )

    def _add_row(self, key: str) -> None:
        label, description = CHOICE_LABELS[key]
        frame = QFrame(self)
        frame.setObjectName("hostCard")
        layout = QVBoxLayout(frame)
        layout.setContentsMargins(16, 12, 16, 12)
        layout.setSpacing(6)

        top = QHBoxLayout()
        top.setSpacing(8)
        check = QCheckBox(label, frame)
        check.setCursor(Qt.PointingHandCursor)
        check.toggled.connect(self._update_apply)
        top.addWidget(check)
        if key in CHOICE_RECOMMENDED:
            badge = recommendation_badge(frame)
            top.addWidget(badge)
            self.recommendations[key] = badge
        top.addStretch(1)
        layout.addLayout(top)
        self.checks[key] = check

        detail = QLabel(description, frame)
        detail.setObjectName("hostDetail")
        detail.setWordWrap(True)
        layout.addWidget(detail)

        layout.addStretch(1)

        self.frames[key] = frame
        self.rows_layout.addWidget(frame)

    # -- état ---------------------------------------------------------------
    def _read_state(self) -> dict:
        """Lit l'état (local ou SSH) et le normalise pour le dialogue."""
        if self.host:
            code, output = ssh_capture(self.host, services_probe_script())
            if code != 0 and not (output or "").strip():
                return {"ok": False}
            raw = parse_services_probe(output)
        else:
            raw = services_state_local()
        caps = raw.get("caps") or {}
        return {
            "ok": bool(caps.get("ok")),
            "variant": str(caps.get("variant") or ""),
            "pad": bool(caps.get("pad")),
            "pad_usb": bool(caps.get("pad_usb")),
            "gshine": bool(caps.get("gshine")),
            "opencode": bool(caps.get("opencode")),
            "opencode_bin": bool(caps.get("opencode_installed")),
            "choices": raw.get("choices") or {},
            "rows": raw.get("rows") or [],
            "caps": caps,
            "avahi_daemon": bool(raw.get("avahi_daemon")),
        }

    def _refresh_status(self) -> None:
        """Lignes « État des services » : même état que le récap du panneau."""
        for line in self._status_lines:
            self.status_layout.removeWidget(line)
            line.deleteLater()
        self._status_lines.clear()
        rows = self.state.get("rows") or []
        caps = self.state.get("caps") or {}
        for row in rows:
            line = QWidget(self.status_box)
            line_layout = QHBoxLayout(line)
            line_layout.setContentsMargins(0, 0, 0, 0)
            line_layout.setSpacing(6)
            active = bool(row.get("active"))
            enabled = bool(row.get("enabled"))
            color = (
                COLOR_ONLINE if active
                else ("#e5a50a" if enabled else COLOR_OFFLINE)
            )
            dot = QLabel("●", line)
            dot.setStyleSheet(f"color: {color};")
            name = QLabel(str(row.get("label") or ""), line)
            name.setObjectName("specValue")
            detail = QLabel(str(row.get("state") or ""), line)
            detail.setObjectName("specLabel")
            line_layout.addWidget(dot)
            line_layout.addWidget(name)
            line_layout.addWidget(detail)
            line_layout.addStretch(1)
            key = row.get("key")
            if key == "ssh":
                button = QPushButton(
                    "Désactiver" if active else "Activer", line
                )
                button.setObjectName("ghost")
                button.setCursor(Qt.PointingHandCursor)
                button.clicked.connect(self._toggle_ssh)
                line_layout.addWidget(button)
            elif key == "avahi":
                published = bool(caps.get("avahi_published"))
                button = QPushButton(
                    "Ne plus annoncer" if published else "Annoncer", line
                )
                button.setObjectName("ghost")
                button.setCursor(Qt.PointingHandCursor)
                daemon = bool(self.state.get("avahi_daemon"))
                button.setEnabled(daemon)
                button.setToolTip(
                    "Le service d'annonce locale (avahi-daemon) n'est pas "
                    "actif sur ce poste."
                    if not daemon else
                    "Publier ou retirer l'annonce SSH en mDNS"
                )
                button.clicked.connect(self._toggle_avahi)
                line_layout.addWidget(button)
            elif key == "tailscale":
                button = QPushButton("Configurer…", line)
                button.setObjectName("ghost")
                button.setCursor(Qt.PointingHandCursor)
                button.setToolTip("Ouvrir le dialogue Tailscale de ce poste")
                button.clicked.connect(self._open_tailscale)
                line_layout.addWidget(button)
            elif key == "share" and not self.host:
                button = QPushButton("Configurer…", line)
                button.setObjectName("ghost")
                button.setCursor(Qt.PointingHandCursor)
                button.setToolTip("Ouvrir le dialogue Partage local")
                button.clicked.connect(self._open_share)
                line_layout.addWidget(button)
            line.setFixedHeight(max(detail.sizeHint().height(), 22))
            self.status_layout.addWidget(line)
            self._status_lines.append(line)
        self.status_title.setVisible(bool(rows))
        self.status_box.setVisible(bool(rows))

    def refresh(self) -> None:
        self.state = self._read_state()
        helpers = bool(self.state.get("ok"))
        variant = str(self.state.get("variant", ""))
        pad = bool(self.state.get("pad"))
        pad_usb = bool(self.state.get("pad_usb"))
        gshine = bool(self.state.get("gshine"))
        opencode = bool(self.state.get("opencode"))
        opencode_bin = bool(self.state.get("opencode_bin"))
        choices = self.state.get("choices") or {}
        self.initial = dict(choices)
        self._refresh_status()
        # Docker n'existe que sur une variante DX : ailleurs, la case n'est pas
        # affichée du tout (pas de paquet, pas de service).
        self.frames["docker"].setVisible(docker_available(variant))
        for key, check in self.checks.items():
            check.blockSignals(True)
            check.setChecked(bool(choices.get(key)))
            check.blockSignals(False)
            # Le helper utilisateur du pad a son propre contrôle : absent
            # (image antérieure), ses trois cases sont grisées ensemble sans
            # condamner le reste ; l'option système USB a le sien.
            is_pad = key in ("pad_menu", "pad_shortcuts", "pad_inhibit")
            is_pad_usb = key == "pad_usb"
            is_gshine = key == "gshine"
            is_opencode = key == "opencode"
            check.setEnabled(
                helpers and (not is_pad or pad)
                and (not is_pad_usb or pad_usb)
                and (not is_gshine or gshine)
                and (not is_opencode or (opencode and opencode_bin))
            )
            if is_pad and helpers and not pad:
                check.setToolTip(
                    "Helper absent de cette image — reconstruction requise."
                )
            if is_pad_usb and helpers and not pad_usb:
                check.setToolTip(
                    "Helper absent de cette image — reconstruction requise."
                )
            if is_gshine and helpers and not gshine:
                check.setToolTip(
                    "Helper absent de cette image — reconstruction requise."
                )
            if is_opencode and helpers:
                if not opencode:
                    check.setToolTip(
                        "Helper absent de cette image — reconstruction requise."
                    )
                elif not opencode_bin:
                    check.setToolTip(
                        "OpenCode n'est pas installé sur ce poste "
                        "(Applications → OpenCode 2)."
                    )
        self._update_apply()

    def changed(self) -> list[str]:
        """Clés dont la case diffère de l'état courant.

        État illisible (helpers absents) : `initial` est vide, et comparer une
        case décochée à une clé absente ferait croire à un changement sur
        chaque ligne. Rien n'est modifiable dans ce cas, donc rien n'est
        « à appliquer ».
        """
        if not self.state.get("ok"):
            return []
        return [
            key for key, check in self.checks.items()
            if self.frames[key].isVisibleTo(self)
            and check.isChecked() != bool(self.initial.get(key))
        ]

    def _update_recommendations(self) -> None:
        ok = bool(self.state.get("ok"))
        for key, badge in self.recommendations.items():
            recommended = CHOICE_RECOMMENDED[key]
            differs = ok and self.checks[key].isChecked() != recommended
            set_recommendation(
                badge,
                "à activer" if recommended else "à désactiver",
                differs, ok,
                advice=CHOICE_STATE[key][recommended],
            )

    def _update_apply(self) -> None:
        self._update_recommendations()
        if not self.state.get("ok"):
            self.apply_button.setEnabled(False)
            self.hint_label.setText(
                "Helpers absents de cette image — reconstruction requise."
            )
            return
        changed = self.changed()
        self.apply_button.setEnabled(bool(changed))
        if changed:
            count = len(changed)
            self.hint_label.setText(
                f"{count} réglage{'s' if count > 1 else ''} à appliquer"
            )
        else:
            self.hint_label.setText("Aucun changement.")

    # -- actions directes (page Services) -----------------------------------
    def _row(self, key: str) -> dict:
        for row in self.state.get("rows") or []:
            if row.get("key") == key:
                return row
        return {}

    def _toggle_ssh(self) -> None:
        active = bool(self._row("ssh").get("active"))
        if active:
            text = (
                "Couper le serveur SSH de ce poste ?\n\n"
                "Les connexions entrantes seront refusées : bureau distant, "
                "fichiers et terminal depuis un autre poste cesseront de "
                "fonctionner."
            )
        else:
            text = (
                "Activer le serveur SSH de ce poste ?\n\n"
                "Ce poste acceptera les connexions SSH entrantes (avec la clé "
                "publique de l'autre poste) et pourra servir de cible au "
                "bureau distant et au partage de fichiers."
            )
        if QMessageBox.question(
            self, "Serveur SSH", text,
            QMessageBox.Yes | QMessageBox.No, QMessageBox.No,
        ) != QMessageBox.Yes:
            return
        if self._apply_script({"sshd": not active}):
            self.accept()

    def _toggle_avahi(self) -> None:
        if not self.state.get("avahi_daemon"):
            QMessageBox.information(
                self, "Annonce locale",
                "Le service d'annonce locale n'est pas actif sur ce poste : "
                "l'annonce ne servirait à rien.",
            )
            return
        published = bool((self.state.get("caps") or {}).get("avahi_published"))
        if published:
            text = (
                "Ne plus annoncer ce poste en SSH sur le réseau local ?\n\n"
                "La recherche automatique depuis les autres postes ne le "
                "trouvera plus ; l'accès SSH reste possible en saisissant "
                "l'adresse à la main."
            )
        else:
            text = (
                "Annoncer ce poste en SSH sur le réseau local ?\n\n"
                "Les autres postes du même réseau verront son nom d'hôte, son "
                "adresse IP et le port 22. Aucun compte ni clé n'est publié."
            )
        if QMessageBox.question(
            self, "Annonce locale", text,
            QMessageBox.Yes | QMessageBox.No, QMessageBox.No,
        ) != QMessageBox.Yes:
            return
        if self._apply_script({"avahi": not published}):
            self.accept()

    def _open_tailscale(self) -> None:
        TailscaleDialog(self, self.host or None).exec()
        self.refresh()

    def _open_share(self) -> None:
        ShareDialog(self).exec()
        self.refresh()

    # -- application --------------------------------------------------------
    def _apply_script(self, changes: dict[str, bool]) -> bool:
        """Lance le script d'application (local ou SSH, mêmes helpers)."""
        script = system_apply_script(changes)
        if self.host:
            password = ""
            if not remote_helpers_nopasswd(self.host):
                password = ask_remote_password(self, self.host)
                if password is None:
                    return False
            command = remote_sudo_prefix(password) + script
            dialog = RemoteTaskDialog(
                self, host=self.host, title="Services",
                subtitle="Application des réglages…",
                command=command, password=password,
                progress_mode="busy",
                progress_text="Application des réglages…",
            )
        else:
            dialog = LocalTaskDialog(
                self, title="Services",
                subtitle="Journal des opérations.",
                argv=["/usr/bin/bash", "-c", script],
                progress_parser=parse_gablue_progress,
                progress_text="Application des réglages…",
                reveal_log_on_error=True,
            )
        start_task(self, dialog)
        return True

    def apply_changes(self) -> None:
        keys = self.changed()
        if not keys:
            return
        details = "\n".join(
            f"• {CHOICE_LABELS[key][0]} : "
            f"{CHOICE_STATE[key][self.checks[key].isChecked()]}"
            for key in keys
        )
        answer = QMessageBox.question(
            self, "Services",
            f"Appliquer ces réglages ?\n\n{details}\n\n"
            "Vulkan et atuin : nouvelle session.",
            QMessageBox.Yes | QMessageBox.No, QMessageBox.No,
        )
        if answer != QMessageBox.Yes:
            return
        changes = {key: self.checks[key].isChecked() for key in keys}
        if self._apply_script(changes):
            self.accept()

    def reject(self) -> None:
        # Fermer avec des cases modifiées ne doit pas jeter les choix en
        # silence : l'application se fait uniquement par « Appliquer ».
        if self.changed():
            answer = QMessageBox.question(
                self, "Réglages non appliqués",
                "Fermer sans appliquer les réglages modifiés ?",
                QMessageBox.Yes | QMessageBox.No, QMessageBox.No,
            )
            if answer != QMessageBox.Yes:
                return
        super().reject()
