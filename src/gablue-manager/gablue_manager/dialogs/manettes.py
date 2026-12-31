"""Audio Bluetooth des manettes : activation / désactivation par famille.

Deux cases, activées par défaut, qui pilotent les path units utilisateur
`dualsense-neo.path` (audio DualSense BT) et `ds4bt.path` (audio du DualShock 4
BT : haut-parleur interne ou jack). L'USB n'est pas concerné : les cartes snd-usb-audio du kernel restent
toujours disponibles. L'état persiste dans ~/.config/gablue/*.off (marqueur
relu par ConditionPathExists dans les unités), sans redémarrage ni root.
"""

from PySide6.QtCore import Qt
from PySide6.QtWidgets import (
    QCheckBox, QDialog, QFrame, QHBoxLayout, QLabel, QMessageBox, QPushButton,
    QVBoxLayout,
)

from ..local import manette_audio_apply, manette_audio_state
from ..uiutil import fit_dialog_height


class ManettesAudioDialog(QDialog):
    """Activer/couper l'audio Bluetooth du DualSense et du DualShock 4."""

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setWindowTitle("Audio des manettes")
        self.setModal(True)
        self.setMinimumWidth(660)

        root_layout = QVBoxLayout(self)
        root_layout.setContentsMargins(24, 22, 24, 20)
        root_layout.setSpacing(10)

        heading = QLabel("Audio des manettes", self)
        heading.setObjectName("title")
        root_layout.addWidget(heading)

        note = QLabel(
            "Audio Bluetooth (haut-parleur, jack, micro) — appliqué tout de "
            "suite. L'USB reste toujours disponible (carte son du kernel).",
            self,
        )
        note.setObjectName("subtitle")
        note.setWordWrap(True)
        root_layout.addWidget(note)

        frame = QFrame(self)
        frame.setObjectName("hostCard")
        frame_layout = QVBoxLayout(frame)
        frame_layout.setContentsMargins(16, 12, 16, 12)
        frame_layout.setSpacing(10)

        self.dualsense_check = self._add_row(
            frame_layout,
            "DualSense (Bluetooth)",
            "Sortie haut-parleur / jack 3.5 mm et micro via PipeWire.",
        )
        self.ds4_check = self._add_row(
            frame_layout,
            "DualShock 4 (Bluetooth)",
            "Haut-parleur / jack 3.5 mm via PipeWire ; l'USB reste natif.",
        )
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
        self.close_button.clicked.connect(self.accept)
        buttons.addWidget(self.close_button)
        self.apply_button = QPushButton("Appliquer", self)
        self.apply_button.setObjectName("accent")
        self.apply_button.setCursor(Qt.PointingHandCursor)
        self.apply_button.clicked.connect(self.apply_changes)
        buttons.addWidget(self.apply_button)
        root_layout.addLayout(buttons)

        self.state: dict = {"ok": False}
        self.initial = {"dualsense": True, "ds4": True}
        self.refresh()
        fit_dialog_height(self, 660)

    def _add_row(self, layout, title: str, detail_text: str) -> QCheckBox:
        check = QCheckBox(title, self)
        check.setCursor(Qt.PointingHandCursor)
        check.toggled.connect(self._update_apply)
        layout.addWidget(check)
        detail = QLabel(detail_text, self)
        detail.setObjectName("hostDetail")
        detail.setWordWrap(True)
        layout.addWidget(detail)
        return check

    def read_state(self) -> dict:
        return manette_audio_state()

    def refresh(self) -> None:
        self.state = self.read_state()
        ok = bool(self.state.get("ok"))
        self.initial = {
            "dualsense": bool(self.state.get("dualsense", True)),
            "ds4": bool(self.state.get("ds4", True)),
        }
        for key, check in (("dualsense", self.dualsense_check),
                           ("ds4", self.ds4_check)):
            check.blockSignals(True)
            check.setChecked(self.initial[key] if ok else True)
            check.blockSignals(False)
            check.setEnabled(ok)
        self._update_apply()

    def current(self) -> dict:
        return {
            "dualsense": self.dualsense_check.isChecked(),
            "ds4": self.ds4_check.isChecked(),
        }

    def changed(self) -> bool:
        return bool(self.state.get("ok")) and self.current() != self.initial

    def _update_apply(self) -> None:
        if not self.state.get("ok"):
            self.apply_button.setEnabled(False)
            self.hint_label.setText("État illisible — réglage non modifiable.")
            return
        dirty = self.changed()
        self.apply_button.setEnabled(dirty)
        self.hint_label.setText(
            "Réglage à appliquer" if dirty else "Aucun changement."
        )

    def apply_changes(self) -> None:
        if not self.changed():
            return
        settings = self.current()
        ok, error = manette_audio_apply(settings)
        if not ok:
            QMessageBox.warning(
                self, "Audio des manettes",
                "Le réglage n'a pas pu être appliqué :\n" + error,
            )
            self.refresh()
            return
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
