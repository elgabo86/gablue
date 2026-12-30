"""Historique du terminal : intégration atuin + ble.sh dans le shell.

Atuin n'est pas un service : c'est une intégration du shell Linux qui vit dans
`~/.bashrc` (bloc balisé) et `~/.local/share` pour ble.sh. Le réglage est donc
sorti de la page Services — un dialogue dédié, local ou distant, lit l'état par
le helper `/usr/bin/gablue-atuin` et l'applique sans privilège.
"""

from PySide6.QtCore import Qt
from PySide6.QtWidgets import (
    QCheckBox, QDialog, QFrame, QHBoxLayout, QLabel, QMessageBox, QPushButton,
    QVBoxLayout,
)

from ..constants import ATUIN_HELPER
from ..local import atuin_active, atuin_available
from ..ssh import ssh_capture
from ..tasks import LocalTaskDialog, RemoteTaskDialog, start_task
from ..uiutil import fit_dialog_height
from ..util import address_text, display_name

REMOTE_STATE_SCRIPT = (
    f"printf 'atuin=%s\\n' \"$(grep -q 'atuin init bash' \"$HOME/.bashrc\" "
    "2>/dev/null && echo 1 || echo 0)\"\n"
    f"printf 'helper=%s\\n' \"$([ -f {ATUIN_HELPER} ] && echo 1 || echo 0)\"\n"
)


class TerminalHistoryDialog(QDialog):
    """Activer ou désactiver l'historique atuin dans le shell du poste."""

    def __init__(self, parent=None, host: dict | None = None):
        super().__init__(parent)
        self.host = dict(host or {})
        remote = bool(self.host)
        self.setWindowTitle(
            "Historique du terminal"
            + (f" — {display_name(self.host)}" if remote else "")
        )
        self.setModal(True)
        self.setMinimumWidth(660)

        root_layout = QVBoxLayout(self)
        root_layout.setContentsMargins(24, 22, 24, 20)
        root_layout.setSpacing(10)

        heading = QLabel("Historique du terminal", self)
        heading.setObjectName("title")
        root_layout.addWidget(heading)

        note = QLabel(
            f"Réglage de {address_text(self.host)}, par SSH. Effet à sa "
            "nouvelle session."
            if remote else
            "Intégration d'atuin et de ble.sh dans le shell. Effet à la "
            "nouvelle session.",
            self,
        )
        note.setObjectName("subtitle")
        note.setWordWrap(True)
        root_layout.addWidget(note)

        frame = QFrame(self)
        frame.setObjectName("hostCard")
        frame_layout = QVBoxLayout(frame)
        frame_layout.setContentsMargins(16, 12, 16, 12)
        frame_layout.setSpacing(6)
        self.check = QCheckBox("Historique atuin", frame)
        self.check.setCursor(Qt.PointingHandCursor)
        self.check.toggled.connect(self._update_apply)
        frame_layout.addWidget(self.check)
        detail = QLabel(
            "Historique commun à vos terminaux, avec ble.sh et Ctrl-R pour "
            "l'ouvrir. Modifie ~/.bashrc ; désactiver retire l'intégration "
            "sans toucher à l'historique (~/.local/share/atuin) ni à sa "
            "configuration.",
            frame,
        )
        detail.setObjectName("hostDetail")
        detail.setWordWrap(True)
        frame_layout.addWidget(detail)
        frame_layout.addStretch(1)
        root_layout.addWidget(frame, 1)

        buttons = QHBoxLayout()
        buttons.setSpacing(10)
        self.hint_label = QLabel(self)
        self.hint_label.setObjectName("hostStatus")
        buttons.addWidget(self.hint_label)
        buttons.addStretch(1)
        self.close_button = QPushButton("Fermer", self)
        self.close_button.setObjectName("ghost")
        self.close_button.setCursor(Qt.PointingHandCursor)
        self.close_button.clicked.connect(self.reject)
        buttons.addWidget(self.close_button)
        self.apply_button = QPushButton("Appliquer", self)
        self.apply_button.setObjectName("accent")
        self.apply_button.setCursor(Qt.PointingHandCursor)
        self.apply_button.clicked.connect(self.apply_changes)
        buttons.addWidget(self.apply_button)
        root_layout.addLayout(buttons)

        self.state: dict = {"ok": False}
        self.initial = False
        self.refresh()
        fit_dialog_height(self, 660)

    # -- état ---------------------------------------------------------------
    def read_state(self) -> dict:
        if self.host:
            code, output = ssh_capture(self.host, REMOTE_STATE_SCRIPT)
            if code != 0 and not output.strip():
                return {"ok": False}
            flags = {}
            for line in output.splitlines():
                key, sep, value = line.partition("=")
                if sep:
                    flags[key.strip()] = value.strip()
            return {
                "ok": True,
                "enabled": flags.get("atuin") == "1",
                "available": flags.get("helper") == "1",
            }
        return {
            "ok": True,
            "enabled": atuin_active(),
            "available": atuin_available(),
        }

    def refresh(self) -> None:
        self.state = self.read_state()
        ok = bool(self.state.get("ok"))
        available = ok and bool(self.state.get("available"))
        self.initial = bool(self.state.get("enabled")) if available else False
        self.check.blockSignals(True)
        self.check.setChecked(self.initial)
        self.check.blockSignals(False)
        self.check.setEnabled(available)
        if ok and not available:
            self.check.setToolTip(
                "Helper absent de cette image — reconstruction requise."
            )
        self._update_apply()

    def changed(self) -> bool:
        return self.check.isEnabled() and self.check.isChecked() != self.initial

    def _update_apply(self) -> None:
        if not self.state.get("ok"):
            self.apply_button.setEnabled(False)
            self.hint_label.setText("État illisible — réglage non modifiable.")
            return
        if not self.state.get("available"):
            self.apply_button.setEnabled(False)
            self.hint_label.setText(
                "Helper absent de cette image — reconstruction requise."
            )
            return
        dirty = self.changed()
        self.apply_button.setEnabled(dirty)
        self.hint_label.setText(
            "Réglage à appliquer" if dirty else "Aucun changement."
        )

    # -- application --------------------------------------------------------
    def apply_changes(self) -> None:
        if not self.changed():
            return
        enabled = self.check.isChecked()
        answer = QMessageBox.question(
            self, "Historique du terminal",
            ("Activer l'historique atuin dans le shell ?" if enabled
             else "Désactiver l'historique atuin dans le shell ?") + "\n\n"
            + ("ble.sh et Ctrl-R seront disponibles à la nouvelle session."
               if enabled else
               "L'intégration est retirée de ~/.bashrc ; l'historique est "
               "conservé."),
            QMessageBox.Yes | QMessageBox.No, QMessageBox.No,
        )
        if answer != QMessageBox.Yes:
            return
        action = "on" if enabled else "off"
        subtitle = (
            "Historique atuin activé à la nouvelle session."
            if enabled else
            "Historique atuin désactivé ; historique conservé."
        )
        if self.host:
            dialog = RemoteTaskDialog(
                self, host=self.host, title="Historique du terminal",
                subtitle=subtitle, command=f"{ATUIN_HELPER} {action}",
                progress_mode="busy",
                progress_text="Application du réglage…",
            )
        else:
            dialog = LocalTaskDialog(
                self, title="Historique du terminal", subtitle=subtitle,
                argv=[ATUIN_HELPER, action],
                progress_mode="busy",
                progress_text="Application du réglage…",
                reveal_log_on_error=True,
            )
        start_task(self, dialog)
        self.accept()

    def reject(self) -> None:
        if self.changed():
            answer = QMessageBox.question(
                self, "Réglage non appliqué",
                "Fermer sans appliquer le réglage modifié ?",
                QMessageBox.Yes | QMessageBox.No, QMessageBox.No,
            )
            if answer != QMessageBox.Yes:
                return
        super().reject()
