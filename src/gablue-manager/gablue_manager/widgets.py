"""Barre d'activité, pastille d'état, cartes des postes et menus de configuration.
"""

import getpass
import math
import socket

from PySide6.QtCore import QEvent, QPointF, QRectF, QSize, Qt, QTimer, Signal
from PySide6.QtGui import (
    QColor, QIcon, QPainter, QPainterPath, QPalette, QPen,
)
from PySide6.QtWidgets import (
    QButtonGroup, QFrame, QGridLayout, QHBoxLayout, QLabel, QMenu, QProgressBar,
    QPushButton, QSizePolicy, QTabWidget, QToolButton, QVBoxLayout, QWidget,
)

from .constants import (
    COLOR_AUTH, COLOR_OFFLINE, COLOR_ONLINE, KEY_STATES, STATE_COLOR,
    STATE_TEXT,
)
from .local import (
    SMART_MARKS, format_disk_totals, local_distro, ryzenadj_available,
    temperature_measures,
)
from .style import accent_color
from .updates import (
    DOMAINS, days_text, domain_count, staged_image, summary_lines,
    total_updates, unverified_domains,
)
from .uiutil import restyle_label
from .util import active_kind, address_text, display_name, dolphin_url, ssh_target

class ClickLabel(QLabel):
    """Libellé cliquable : ouvre Filelight sur le disque qu'il décrit.

    Le bouton « Libérer de l'espace » ajoutait une ligne de boutons par
    disque, doublait la hauteur de la section et écartait les disques les uns
    des autres. Le chiffre lui-même (« 7,7 Gio libres sur 3,6 Tio ») est la
    cible naturelle, et la ligne reste une simple ligne de texte.
    """

    clicked = Signal()

    def __init__(self, text: str, parent=None):
        super().__init__(text, parent)
        self.setCursor(Qt.PointingHandCursor)
        self.setAttribute(Qt.WA_Hover, True)

    def mouseReleaseEvent(self, event) -> None:
        if (event.button() == Qt.LeftButton
                and self.rect().contains(event.position().toPoint())):
            self.clicked.emit()
        super().mouseReleaseEvent(event)

class ClickFrame(QFrame):
    """Cadre cliquable : toute la zone ouvre le dialogue associé.

    Les libellés enfants n'acceptent pas la souris : le clic remonte au cadre.
    Les textes sélectionnables (kargs bruts) gardent leur propre geste.
    """

    clicked = Signal()

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setCursor(Qt.PointingHandCursor)
        self.setAttribute(Qt.WA_Hover, True)

    def mouseReleaseEvent(self, event) -> None:
        if (event.button() == Qt.LeftButton
                and self.rect().contains(event.position().toPoint())):
            self.clicked.emit()
        super().mouseReleaseEvent(event)

class CenteredTabs(QTabWidget):
    """QTabWidget à deux onglets, centrés, avec un en-tête maison.

    Ni Qt ni la feuille de style ne centrent une `QTabBar` : le seul conseil
    prévu (`SH_TabBar_Alignment`) est ignoré dès qu'un QSS est appliqué, et
    un `QProxyStyle` posé sur la barre fait planter Qt à la fermeture
    (segfault constaté 07/11/2026). On masque donc la barre native et on
    affiche nos propres boutons d'onglet, dans un `header()` que la fenêtre
    pose au-dessus du widget. Même API pour le reste du code (`addTab`,
    `setCurrentIndex`, `setTabText`, `currentChanged`).

    `reclicked` distingue le clic sur l'onglet **déjà** courant : QTabWidget
    n'émet rien dans ce cas, et c'est ainsi qu'on referme la page d'un poste.
    """

    reclicked = Signal(int)

    def __init__(self, parent=None):
        super().__init__(parent)
        self.tabBar().hide()
        self._buttons: list[QPushButton] = []
        self._group = QButtonGroup(self)
        self._group.setExclusive(True)
        self._header = QWidget()
        header = QHBoxLayout(self._header)
        header.setContentsMargins(0, 6, 0, 0)
        header.setSpacing(4)
        # Un ressort de chaque côté : les onglets restent centrés.
        header.addStretch(1)
        header.addStretch(1)
        self.currentChanged.connect(self._sync_buttons)

    def header(self) -> QWidget:
        """La rangée de boutons, à poser au-dessus du QTabWidget."""
        return self._header

    def addTab(self, widget, icon, label) -> int:
        index = super().addTab(widget, icon, label)
        row = self._header.layout()
        button = QPushButton(label, self._header)
        button.setObjectName("tabButton")
        button.setCheckable(True)
        button.setCursor(Qt.PointingHandCursor)
        if not icon.isNull():
            button.setIcon(icon)
        button.clicked.connect(
            lambda checked=False, i=index: self._tab_clicked(i)
        )
        # Insérer avant le ressort de droite pour garder le centrage.
        row.insertWidget(index + 1, button)
        self._buttons.append(button)
        self._group.addButton(button, index)
        self._sync_buttons()
        return index

    def setTabText(self, index: int, text: str) -> None:
        super().setTabText(index, text)
        if 0 <= index < len(self._buttons):
            self._buttons[index].setText(text)

    def _tab_clicked(self, index: int) -> None:
        if index == self.currentIndex():
            self.reclicked.emit(index)
            return
        self.setCurrentIndex(index)

    def _sync_buttons(self, index: int = 0) -> None:
        for position, button in enumerate(self._buttons):
            button.setChecked(position == index)


class BusyProgressBar(QProgressBar):
    """Barre qui balaie de gauche à droite quand le total est inconnu.

    `QProgressBar` en mode indéterminé (minimum == maximum) s'en remet au style
    Qt : sous une feuille de style maison, l'animation ne part pas et la barre
    reste inerte — or c'est justement la phase où l'on veut montrer que ça
    travaille (téléchargements de brew, bootc sans total). On peint donc
    nous-mêmes un segment qui traverse la piste, à 60 images/s ; le mode
    déterminé garde le rendu natif (texte du pourcentage compris).
    """

    # Un balayage complet (sortie à droite, réentrée à gauche) par 1,2 s.
    PERIOD_MS = 1200
    STEP_MS = 16

    def __init__(self, parent=None, track: bool = True):
        super().__init__(parent)
        self._phase = 0.0
        self._track = track
        self._active = True
        self._timer = QTimer(self)
        self._timer.setInterval(self.STEP_MS)
        self._timer.timeout.connect(self._advance)

    def _indeterminate(self) -> bool:
        return self.maximum() == self.minimum()

    def set_active(self, active: bool) -> None:
        """Allume/éteint le balayage sans changer la visibilité.

        Le bandeau de la fenêtre garde ainsi sa place dans la mise en page au
        repos : l'afficher/masquer faisait descendre l'interface de 3 px à
        chaque vérification (constaté 07/11/2026).
        """
        self._active = bool(active)
        self._sync_timer()
        self.update()

    def setRange(self, minimum: int, maximum: int) -> None:
        was_busy = self._indeterminate()
        super().setRange(minimum, maximum)
        if self._indeterminate() and not was_busy:
            self._phase = 0.0          # départ à gauche, jamais au milieu
        self._sync_timer()
        self.update()

    def showEvent(self, event) -> None:
        super().showEvent(event)
        self._sync_timer()

    def hideEvent(self, event) -> None:
        # Un timer qui tourne sur une barre cachée ne fait que du calcul.
        self._timer.stop()
        super().hideEvent(event)

    def _sync_timer(self) -> None:
        if self._indeterminate() and self.isVisible() and self._active:
            if not self._timer.isActive():
                self._timer.start()
        else:
            self._timer.stop()

    def _advance(self) -> None:
        self._phase = (self._phase + self.STEP_MS / self.PERIOD_MS) % 1.0
        self.update()

    def paintEvent(self, event) -> None:
        if not self._active:
            return
        if not self._indeterminate():
            super().paintEvent(event)
            return

        painter = QPainter(self)
        painter.setRenderHint(QPainter.Antialiasing)
        rect = QRectF(self.rect()).adjusted(0.5, 0.5, -0.5, -0.5)
        if rect.width() <= 0 or rect.height() <= 0:
            return
        radius = min(rect.height() / 2.0, 5.0)
        track = QPainterPath()
        track.addRoundedRect(rect, radius, radius)

        # QProgressBar ne peint son fond QSS que dans son propre paintEvent :
        # ici on le remplace, la piste est donc à redessiner, avec les mêmes
        # teintes que @barTrack@ (thème clair comme sombre). Le bandeau de la
        # fenêtre s'en passe : seul le segment doit se voir, sans boîte.
        if self._track:
            window = self.palette().color(QPalette.Window)
            tint = (QColor(255, 255, 255, 26) if window.lightness() < 128
                    else QColor(0, 0, 0, 22))
            painter.fillPath(track, tint)

        width = max(rect.width() * 0.32, min(48.0, rect.width()))
        x = rect.left() + (rect.width() + width) * self._phase - width
        segment = QPainterPath()
        segment.addRoundedRect(
            QRectF(x, rect.top(), width, rect.height()), radius, radius
        )
        painter.setClipPath(track)     # pas de débordement des coins arrondis
        painter.fillPath(segment, accent_color())
        painter.end()

class StatusDot(QWidget):
    """Pastille colorée ; halo qui respire quand le poste est en ligne."""

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setFixedSize(26, 26)
        self._state = "unknown"
        self._phase = 0.0

    def set_state(self, state: str) -> None:
        if state == self._state:
            return
        self._state = state
        self.update()

    def animated(self) -> bool:
        return self._state in ("online", "checking")

    def tick(self) -> None:
        if self.animated():
            self._phase += 0.14
            self.update()

    def paintEvent(self, event) -> None:
        painter = QPainter(self)
        painter.setRenderHint(QPainter.Antialiasing)
        center = QPointF(self.width() / 2.0, self.height() / 2.0)
        color = QColor(STATE_COLOR.get(self._state, COLOR_OFFLINE))

        if self._state == "online":
            halo = QColor(color)
            halo.setAlpha(int(40 + 55 * (0.5 + 0.5 * math.sin(self._phase))))
            painter.setPen(Qt.NoPen)
            painter.setBrush(halo)
            painter.drawEllipse(center, 9.5, 9.5)
        elif self._state == "checking":
            halo = QColor(color)
            halo.setAlpha(55)
            painter.setPen(Qt.NoPen)
            painter.setBrush(halo)
            radius = 6.5 + 2.5 * (0.5 + 0.5 * math.sin(self._phase))
            painter.drawEllipse(center, radius, radius)
        elif self._state in ("auth", "hostkey", "nokey"):
            halo = QColor(color)
            halo.setAlpha(45)
            painter.setPen(Qt.NoPen)
            painter.setBrush(halo)
            painter.drawEllipse(center, 8.5, 8.5)

        painter.setPen(QPen(QColor(0, 0, 0, 60), 1))
        painter.setBrush(color)
        painter.drawEllipse(center, 5.0, 5.0)
        painter.end()

def _make_tool_button(parent, icon_name: str, fallback: str) -> QToolButton:
    """Bouton-icône compact, avec repli texte si le thème n'a pas l'icône."""
    button = QToolButton(parent)
    button.setObjectName("more")
    button.setCursor(Qt.PointingHandCursor)
    button.setIconSize(QSize(18, 18))
    icon = QIcon.fromTheme(icon_name)
    if icon.isNull():
        button.setText(fallback)
    else:
        button.setIcon(icon)
    return button

# Infobulle du bouton de relecture du panneau « Matériel et système » : elle
# nomme ce que la passe de 30 s ne refait pas (lectures root, sonde Vulkan).
REFRESH_INFO_TIP = "Relire le matériel de ce poste (barrettes, GPU, SMART)"

# L'ordre fait la lecture : matériel d'abord, puis le système.
INFO_FIELDS = (
    ("model", "Modèle"),
    ("bios", "BIOS"),
    ("cpu", "Processeur"),
    ("gpu", "Carte graphique"),
    ("memory", "Mémoire"),
    ("modules", "Barrettes"),
    ("kernel", "Noyau"),
    ("image", "Image Gablue"),
    ("system", "Système"),
    ("uptime", "Démarrage"),
)

# Hors grille : « Secure Boot » passe en tête du bloc de droite, pour que les
# deux colonnes se remplissent sur la même hauteur (11 champs laissaient la
# dernière rangée à moitié vide, d'où un trou sous « Démarrage »).
EXTRA_FIELDS = (
    ("secure_boot", "Secure Boot"),
    # « Partage de fichiers » : renseigné seulement si ce poste partage
    # quelque chose (voir `local.share_state_label`).
    ("shares", "Partage de fichiers"),
)

#: Champs qui n'apparaissent que sur certaines configurations.
OPTIONAL_FIELDS = frozenset({"shares"})

class InfoPanel(QFrame):
    """Résumé matériel et système de la machine courante, en deux colonnes."""

    filelight_requested = Signal(str)
    refresh_requested = Signal()
    kernel_requested = Signal()

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setObjectName("panel")
        layout = QVBoxLayout(self)
        layout.setContentsMargins(18, 14, 18, 16)
        layout.setSpacing(12)

        title = QLabel("Matériel et système", self)
        title.setObjectName("panelTitle")
        # Relecture à la demande : /sys et l'uptime sont gratuits, mais les
        # barrettes, le nom Vulkan et le SMART passent par le helper en root.
        # Ces lectures restent au démarrage et sur ce clic, jamais dans la
        # passe de 30 s.
        header = QHBoxLayout()
        header.setContentsMargins(0, 0, 0, 0)
        header.setSpacing(6)
        header.addWidget(title)
        header.addStretch(1)
        self.refresh_button = _make_tool_button(self, "view-refresh", "↻")
        self.refresh_button.setToolTip(REFRESH_INFO_TIP)
        self.refresh_button.clicked.connect(self.refresh_requested.emit)
        header.addWidget(self.refresh_button)
        layout.addLayout(header)

        grid = QGridLayout()
        grid.setHorizontalSpacing(28)
        grid.setVerticalSpacing(10)
        self._values: dict[str, QLabel] = {}
        self._labels: dict[str, QLabel] = {}
        for index, (key, label) in enumerate(INFO_FIELDS):
            row, column = divmod(index, 2)
            cell = self._field_cell(key, label)
            grid.addLayout(cell, row, column)

        # Températures : bloc sous la colonne de gauche, dans le prolongement
        # du tableau (même étiquette au-dessus, même largeur). Le bloc entier
        # disparaît quand aucun capteur n'est lisible sans privilège.
        self._temps_cell = QWidget(self)
        temps_layout = QVBoxLayout(self._temps_cell)
        temps_layout.setContentsMargins(0, 0, 0, 0)
        temps_layout.setSpacing(1)
        self._temps_title = QLabel("Températures", self._temps_cell)
        self._temps_title.setObjectName("specLabel")
        # Une ligne par famille, empilées : deux colonnes mettaient le SSD en
        # face du CPU, ce qui se lisait comme une seule ligne (vécu 08/11/2026).
        # Chaque ligne est une rangée de libellés (nom + mesure), pas un seul
        # texte : voir `set_temperatures`.
        self._temps_lines: list[QWidget] = []
        temps_layout.addWidget(self._temps_title)
        # Ressort final : sans lui, la cellule étirée par le bloc voisin
        # répartissait la hauteur entre les lignes et les écartait.
        temps_layout.addStretch(1)
        self._temps_cell.setVisible(False)

        grid.setColumnStretch(0, 1)
        grid.setColumnStretch(1, 1)
        layout.addLayout(grid)

        # Sous la grille, deux blocs côte à côte : disques à gauche,
        # températures à droite. Empilés, ils laissaient un trou sous « Secure
        # Boot » ou repoussaient « Disques » de plusieurs lignes (vécu
        # 08/11/2026) ; côte à côte, chacun prend la hauteur de l'autre.
        bottom = QHBoxLayout()
        bottom.setSpacing(28)

        # Colonne de gauche : les champs hors grille (« Secure Boot ») puis
        # les disques, continus sous la dernière ligne du tableau.
        self._left_block = QWidget(self)
        left_layout = QVBoxLayout(self._left_block)
        left_layout.setContentsMargins(0, 0, 0, 0)
        left_layout.setSpacing(10)
        for key, label in EXTRA_FIELDS:
            left_layout.addLayout(self._field_cell(key, label))
        # Un champ facultatif masqué ne doit pas laisser d'étiquette en l'air :
        # libellé et valeur disparaissent ensemble.
        for key in OPTIONAL_FIELDS:
            self._set_field_visible(key, False)

        self._disks_block = QWidget(self._left_block)
        disks_layout = QVBoxLayout(self._disks_block)
        disks_layout.setContentsMargins(0, 0, 0, 0)
        disks_layout.setSpacing(1)
        self._disks_title = QLabel("Disques", self._disks_block)
        self._disks_title.setObjectName("specLabel")
        self._disks_title.setVisible(False)
        disks_layout.addWidget(self._disks_title)
        self._disks_box = QVBoxLayout()
        self._disks_box.setContentsMargins(0, 0, 0, 0)
        self._disks_box.setSpacing(1)
        disks_layout.addLayout(self._disks_box)
        self._disk_lines: list[QWidget] = []
        # Ligne de synthèse collée à la dernière ligne de disque, dans le même
        # empilement serré — pas de ligne vide avant elle.
        self._disks_total = QLabel("", self._disks_block)
        self._disks_total.setObjectName("specLabel")
        self._disks_total.setTextInteractionFlags(Qt.TextSelectableByMouse)
        self._disks_total.setVisible(False)
        disks_layout.addWidget(self._disks_total)
        left_layout.addWidget(self._disks_block)

        bottom.addWidget(self._left_block, 1)
        bottom.addWidget(self._temps_cell, 1)

        layout.addLayout(bottom)

        # Récap des services Gablue (activé au démarrage / tourne maintenant).
        # Bloc entier masqué tant qu'aucun service n'est fourni (poste distant,
        # qui n'a pas de récap).
        self._services_block = QWidget(self)
        services_layout = QVBoxLayout(self._services_block)
        services_layout.setContentsMargins(0, 0, 0, 0)
        services_layout.setSpacing(1)
        self._services_title = QLabel("Services", self._services_block)
        self._services_title.setObjectName("specLabel")
        self._services_title.setToolTip(
            "Activé : démarre avec la session ou au boot du poste.\n"
            "Tourne : service en cours d'exécution."
        )
        services_layout.addWidget(self._services_title)
        self._services_grid = QGridLayout()
        self._services_grid.setContentsMargins(0, 0, 0, 0)
        self._services_grid.setHorizontalSpacing(28)
        self._services_grid.setVerticalSpacing(1)
        services_layout.addLayout(self._services_grid)
        self._services_lines: list[QWidget] = []
        self._services_block.setVisible(False)
        layout.addWidget(self._services_block)

        # Section « Noyau » : les réglages Gablue activés/désactivés, l'état
        # lu pour le prochain démarrage et les paramètres bruts. Toute la
        # zone est cliquable (curseur main + lien « Configurer… ») et ouvre
        # le dialogue « Noyau et matériel » du poste affiché.
        self._kernel_state: dict | None = None
        self._kernel_raw_open = False
        self._kernel_block = ClickFrame(self)
        self._kernel_block.setObjectName("kernelSection")
        self._kernel_block.clicked.connect(self.kernel_requested.emit)
        kernel_layout = QVBoxLayout(self._kernel_block)
        kernel_layout.setContentsMargins(12, 9, 12, 10)
        kernel_layout.setSpacing(4)
        kernel_header = QHBoxLayout()
        kernel_header.setContentsMargins(0, 0, 0, 0)
        kernel_header.setSpacing(8)
        kernel_title = QLabel("Noyau", self._kernel_block)
        kernel_title.setObjectName("specLabel")
        kernel_header.addWidget(kernel_title)
        kernel_header.addStretch(1)
        kernel_link = ClickLabel("Configurer…", self._kernel_block)
        kernel_link.setObjectName("link")
        kernel_link.setToolTip(
            "Ouvrir « Noyau et matériel… » pour modifier ces réglages"
        )
        kernel_link.clicked.connect(self.kernel_requested.emit)
        kernel_header.addWidget(kernel_link)
        kernel_layout.addLayout(kernel_header)
        self._kernel_note = QLabel("", self._kernel_block)
        self._kernel_note.setObjectName("hint")
        self._kernel_note.setWordWrap(True)
        kernel_layout.addWidget(self._kernel_note)
        self._kernel_grid = QGridLayout()
        self._kernel_grid.setContentsMargins(0, 0, 0, 0)
        self._kernel_grid.setHorizontalSpacing(28)
        self._kernel_grid.setVerticalSpacing(1)
        kernel_layout.addLayout(self._kernel_grid)
        self._kernel_lines: list[QWidget] = []
        self._kernel_raw_toggle = ClickLabel(
            "Paramètres bruts ▸", self._kernel_block
        )
        self._kernel_raw_toggle.setObjectName("hint")
        self._kernel_raw_toggle.setToolTip(
            "Kargs du prochain démarrage, /proc/cmdline et module d'émulation"
        )
        self._kernel_raw_toggle.clicked.connect(self._toggle_kernel_raw)
        kernel_layout.addWidget(self._kernel_raw_toggle)
        self._kernel_raw = QLabel("", self._kernel_block)
        self._kernel_raw.setObjectName("hint")
        self._kernel_raw.setWordWrap(True)
        self._kernel_raw.setTextInteractionFlags(Qt.TextSelectableByMouse)
        self._kernel_raw.setVisible(False)
        kernel_layout.addWidget(self._kernel_raw)
        self._kernel_block.setVisible(False)
        layout.addWidget(self._kernel_block)

    def _field_cell(self, key: str, label: str) -> QVBoxLayout:
        """Libellé au-dessus de sa valeur, avec un ressort qui les garde serrés."""
        cell = QVBoxLayout()
        cell.setSpacing(1)
        name = QLabel(label, self)
        name.setObjectName("specLabel")
        value = QLabel("—", self)
        value.setObjectName("specValue")
        # Copier une ligne (modèle de barrette, version) sans ouvrir un
        # terminal est le geste attendu sur un résumé.
        value.setTextInteractionFlags(Qt.TextSelectableByMouse)
        cell.addWidget(name)
        cell.addWidget(value)
        # Sans ce ressort, une case voisine plus haute étire la case et écarte
        # le libellé de sa valeur — « Secure Boot » se retrouvait à 40 px de
        # « Secure Boot désactivé » (vécu 08/11).
        cell.addStretch(1)
        self._values[key] = value
        self._labels[key] = name
        return cell

    def set_values(self, values: dict[str, str]) -> None:
        """Met à jour les champs fournis ; un champ vide garde l'ancienne valeur."""
        for key, text in (values or {}).items():
            label = self._values.get(key)
            if label is not None and text:
                label.setText(str(text))

    def _set_field_visible(self, key: str, visible: bool) -> None:
        for widget in (self._labels.get(key), self._values.get(key)):
            if widget is not None:
                widget.setVisible(visible)

    def set_optional(self, key: str, text: str) -> None:
        """Champ facultatif : affiché seulement quand il a quelque chose à dire."""
        value = self._values.get(key)
        if value is None:
            return
        présent = bool(str(text).strip())
        value.setText(str(text) if présent else "—")
        self._set_field_visible(key, présent)

    def set_label(self, key: str, text: str) -> None:
        """Renomme un champ (« Modèle » → « Carte mère » selon la machine)."""
        label = self._labels.get(key)
        if label is not None and text:
            label.setText(text)

    def set_refreshing(self, active: bool) -> None:
        """Bouton de relecture grisé pendant la sonde : aucun double clic."""
        self.refresh_button.setEnabled(not active)
        self.refresh_button.setToolTip(
            "Lecture du matériel…" if active else REFRESH_INFO_TIP
        )

    def set_temperatures(self, text: str) -> None:
        """Bloc sous la colonne de gauche ; rien à afficher sans capteur.

        L'étiquette suit ce qu'on sait montrer : « Températures » quand il n'y
        a que des mesures, « Températures et SMART » dès qu'un verdict (✓/✗)
        figure dans la case — un poste sans disque SATA n'a pas de verdict à
        annoncer. Les lignes arrivent une par famille (séparées par `\n`),
        empilées et serrées.
        """
        text = (text or "").strip()
        rows = temperature_measures(text)
        for row in self._temps_lines:
            row.setParent(None)
            row.deleteLater()
        self._temps_lines.clear()
        for measures in rows:
            line = QWidget(self._temps_cell)
            line_layout = QHBoxLayout(line)
            line_layout.setContentsMargins(0, 0, 0, 0)
            line_layout.setSpacing(6)
            detail = None
            for index, (name, value) in enumerate(measures):
                if index:
                    # Mesure suivante un peu détachée, comme les colonnes
                    # d'une ligne de disque.
                    line_layout.addSpacing(12)
                # Nom et mesure sur le même modèle qu'un disque : le nom au
                # corps des valeurs (13 px, clair), la mesure en gris (11 px).
                label = QLabel(name, line)
                label.setObjectName("specValue")
                label.setTextInteractionFlags(Qt.TextSelectableByMouse)
                line_layout.addWidget(label)
                if value:
                    detail = QLabel(value, line)
                    detail.setObjectName("specLabel")
                    detail.setTextInteractionFlags(Qt.TextSelectableByMouse)
                    line_layout.addWidget(detail)
            line_layout.addStretch(1)
            # Même hauteur de ligne que les disques : le grand corps du nom ne
            # doit pas élargir la rangée.
            if detail is not None:
                line.setFixedHeight(detail.sizeHint().height())
            layout = self._temps_cell.layout()
            # Inséré avant le ressort final, qui doit rester en dernier.
            layout.insertWidget(layout.count() - 1, line)
            self._temps_lines.append(line)
        verdict = any(mark in text for mark in SMART_MARKS.values())
        self._temps_title.setText(
            "Températures et SMART" if verdict else "Températures"
        )
        self._temps_cell.setVisible(bool(rows))

    def _toggle_kernel_raw(self) -> None:
        self._kernel_raw_open = not self._kernel_raw_open
        self._kernel_raw.setVisible(self._kernel_raw_open)
        self._kernel_raw_toggle.setText(
            "Paramètres bruts ▾" if self._kernel_raw_open
            else "Paramètres bruts ▸"
        )

    def set_kernel(self, state: dict | None) -> None:
        """Section « Noyau » : options activées/désactivées + kargs bruts.

        `state` vient de `local.kernel_state` (local : `HardwareWorker`, une
        lecture au démarrage et sur ↻ ; distant : `remote_hardware.parse_hardware`,
        même connexion SSH que le résumé matériel). Un état identique à
        l'affiché ne reconstruit rien, donc la passe locale de 30 s peut
        rappeler `set_kernel` sans nouvelle sonde ni replier les détails.
        """
        state = dict(state or {})
        if state == self._kernel_state:
            return
        self._kernel_state = state
        if not state:
            self._kernel_block.setVisible(False)
            return
        for widget in self._kernel_lines:
            self._kernel_grid.removeWidget(widget)
            widget.deleteLater()
        self._kernel_lines.clear()
        ok = bool(state.get("ok", True))
        rows = list(state.get("rows") or []) if ok else []
        for index, row in enumerate(rows):
            line = QWidget(self._kernel_block)
            line_layout = QHBoxLayout(line)
            line_layout.setContentsMargins(0, 0, 0, 0)
            line_layout.setSpacing(6)
            enabled = bool(row.get("enabled"))
            dot = QLabel("●", line)
            dot.setStyleSheet(
                f"color: {COLOR_ONLINE if enabled else COLOR_OFFLINE};"
            )
            name = QLabel(str(row.get("label") or ""), line)
            name.setObjectName("specValue")
            detail = QLabel(str(row.get("state") or ""), line)
            detail.setObjectName("specLabel")
            line_layout.addWidget(dot)
            line_layout.addWidget(name)
            line_layout.addWidget(detail)
            line_layout.addStretch(1)
            line.setFixedHeight(detail.sizeHint().height())
            self._kernel_grid.addWidget(line, index // 2, index % 2)
            self._kernel_lines.append(line)
        self._kernel_grid.setColumnStretch(0, 1)
        self._kernel_grid.setColumnStretch(1, 1)

        pending_change = bool(state.get("pending_change"))
        reboot_required = bool(state.get("reboot_required"))
        if not ok:
            note = "État du noyau illisible (kargs et /proc/cmdline)."
        elif reboot_required:
            parts = []
            if pending_change:
                parts.append("kargs du prochain démarrage différents du noyau "
                             "en cours")
            if bool(state.get("emu_active")) != bool(state.get("module_loaded")):
                parts.append("émulation CPUID fault en attente")
            note = ("Redémarrage requis : " + " · ".join(parts)
                    + " — un changement de réglages du noyau demande un "
                    "redémarrage.")
        else:
            note = ("État lu pour le prochain démarrage (kargs) · un "
                    "changement demande un redémarrage.")
        self._kernel_note.setText(note)
        restyle_label(
            self._kernel_note,
            "warn" if (ok and reboot_required) else "hint",
        )

        pending = state.get("pending_kargs") or "—"
        current = state.get("current_kargs") or "—"
        module = "chargé" if state.get("module_loaded") else "absent"
        emu = "activée" if state.get("emu_active") else "désactivée"
        raw = (
            f"Kargs du prochain démarrage : {pending}\n"
            f"Kargs du noyau en cours (/proc/cmdline) : {current}\n"
            f"Module cpuid_fault_emulation : {module} · configuration : {emu}"
        )
        self._kernel_raw.setText(raw)
        self._kernel_block.setToolTip(
            "Ouvrir « Noyau et matériel… » pour modifier ces réglages.\n\n"
            + raw
        )
        self._kernel_raw.setVisible(self._kernel_raw_open)
        self._kernel_raw_toggle.setText(
            "Paramètres bruts ▾" if self._kernel_raw_open
            else "Paramètres bruts ▸"
        )
        self._kernel_block.setVisible(True)

    def set_services(self, rows: list[dict]) -> None:
        """Récap des services : point coloré, nom, « activé · tourne ».

        Deux colonnes de lignes serrées, sur le modèle des températures et des
        disques. `rows` vient de `local.services_recap()` : chaque entrée porte
        `label`, `state`, `enabled` et `active` (le point : vert si le service
        tourne, orange s'il est activé mais arrêté, gris sinon).
        """
        for line in self._services_lines:
            self._services_grid.removeWidget(line)
            line.deleteLater()
        self._services_lines.clear()
        rows = [row for row in (rows or []) if row]
        for index, row in enumerate(rows):
            line = QWidget(self._services_block)
            line_layout = QHBoxLayout(line)
            line_layout.setContentsMargins(0, 0, 0, 0)
            line_layout.setSpacing(6)
            active = bool(row.get("active"))
            enabled = bool(row.get("enabled"))
            color = (
                COLOR_ONLINE if active
                else COLOR_AUTH if enabled
                else COLOR_OFFLINE
            )
            dot = QLabel("●", line)
            dot.setStyleSheet(f"color: {color};")
            name = QLabel(str(row.get("label") or ""), line)
            name.setObjectName("specValue")
            name.setTextInteractionFlags(Qt.TextSelectableByMouse)
            detail = QLabel(str(row.get("state") or ""), line)
            detail.setObjectName("specLabel")
            detail.setTextInteractionFlags(Qt.TextSelectableByMouse)
            line_layout.addWidget(dot)
            line_layout.addWidget(name)
            line_layout.addWidget(detail)
            line_layout.addStretch(1)
            line.setFixedHeight(detail.sizeHint().height())
            self._services_grid.addWidget(line, index // 2, index % 2)
            self._services_lines.append(line)
        self._services_grid.setColumnStretch(0, 1)
        self._services_grid.setColumnStretch(1, 1)
        self._services_block.setVisible(bool(rows))

    def set_disks(self, rows: list[dict], links: bool = True) -> None:
        """Une ligne par disque : nom, tailles, pourcentage, Filelight.

        `links=False` pour un poste distant : Filelight ne lit que la machine
        locale, un bouton y ouvrirait le disque local du même nom.
        """
        for line in self._disk_lines:
            self._disks_box.removeWidget(line)
            line.deleteLater()
        self._disk_lines.clear()
        rows = [row for row in (rows or []) if row]
        self._disks_title.setVisible(bool(rows))
        self._disks_block.setVisible(bool(rows))
        for row in rows:
            line = QWidget(self)
            line_layout = QHBoxLayout(line)
            line_layout.setContentsMargins(0, 0, 0, 0)
            line_layout.setSpacing(8)
            name = QLabel(f"{row.get('label') or row.get('mount') or ''} :", line)
            name.setObjectName("specValue")
            text = str(row.get("text") or "")
            if links and row.get("path"):
                path = str(row["path"])
                detail = ClickLabel(text, line)
                detail.setToolTip(
                    f"Ouvrir Filelight sur {path} pour voir ce qui occupe "
                    "le disque"
                )
                detail.clicked.connect(
                    lambda p=path: self.filelight_requested.emit(p)
                )
            else:
                detail = QLabel(text, line)
                detail.setTextInteractionFlags(Qt.TextSelectableByMouse)
            detail.setObjectName("specLabel")
            percent_value = int(row.get("percent") or 0)
            # Le pourcentage est celui de l'espace **utilisé** (comme `df` et
            # Dolphin) : la ligne parle de Gio libres, un « 100 % » nu se
            # lisait à l'envers — « tout est libre ? » (question 08/11/2026).
            percent = QLabel(f"{percent_value} % utilisé", line)
            percent.setObjectName("specLabel")
            if percent_value >= 90:
                percent.setStyleSheet(f"color: {COLOR_OFFLINE};")
            line_layout.addWidget(name)
            line_layout.addWidget(detail)
            line_layout.addWidget(percent)
            # Serré comme les lignes de températures : une ligne par disque,
            # sans bouton ni hauteur de commande.
            line_layout.addStretch(1)
            line.setFixedHeight(detail.sizeHint().height())
            self._disks_box.addWidget(line)
            self._disk_lines.append(line)
        # La synthèse reste la dernière ligne du bloc, collée aux disques.
        self._disks_box.removeWidget(self._disks_total)
        self._disks_box.addWidget(self._disks_total)
        totals = format_disk_totals(rows)
        self._disks_total.setText(totals)
        self._disks_total.setVisible(bool(totals))

class UpdatesPanel(QFrame):
    """Détail des mises à jour disponibles, comme les lignes du tray.

    Le statut tient en une phrase (« 2 disponibles », « À jour · image
    déployée aujourd'hui ») ; ici on montre ce que le tray affiche : versions
    avant → après des composants gwine, image téléchargée, noms des Flatpaks
    et formules en retard. Les lignes « à jour » sont écartées (le statut le
    dit déjà), tout le reste est repris de `updates.summary_lines` — une seule
    source pour les deux affichages.
    """

    check_requested = Signal()

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setObjectName("panel")
        layout = QVBoxLayout(self)
        layout.setContentsMargins(18, 12, 18, 14)
        layout.setSpacing(6)

        header = QHBoxLayout()
        header.setSpacing(10)
        title = QLabel("Mises à jour", self)
        title.setObjectName("panelTitle")
        header.addWidget(title)
        self.status = QLabel("Pas encore vérifié", self)
        self.status.setObjectName("specLabel")
        header.addWidget(self.status)
        header.addStretch(1)
        self.check_button = QPushButton("Vérifier", self)
        self.check_button.setObjectName("ghost")
        self.check_button.setCursor(Qt.PointingHandCursor)
        self.check_button.setIcon(QIcon.fromTheme("view-refresh"))
        self.check_button.setToolTip(
            "Vérifier les mises à jour de ce poste maintenant"
        )
        self.check_button.clicked.connect(self.check_requested.emit)
        header.addWidget(self.check_button)
        # Mise à jour au même endroit que « Vérifier » : la carte du poste
        # n'a plus à porter ce bouton, elle ne garde que son identité.
        self.update_button = QPushButton("Mettre à jour", self)
        self.update_button.setObjectName("accent")
        self.update_button.setCursor(Qt.PointingHandCursor)
        self.update_button.setIcon(QIcon.fromTheme("system-software-update"))
        self.update_button.setToolTip("Mettre à jour ce poste")
        header.addWidget(self.update_button)
        layout.addLayout(header)

        self.body = QVBoxLayout()
        self.body.setSpacing(2)
        layout.addLayout(self.body)
        self._lines: list[QLabel] = []

    def set_checking(self) -> None:
        self.check_button.setEnabled(False)
        self.status.setText("Vérification en cours…")

    def end_checking(self) -> None:
        self.check_button.setEnabled(True)

    def set_update_menu(self, entries: list) -> None:
        """Remplit le menu de « Mettre à jour » (None = séparateur).

        Les entrées sont fournies par la fenêtre : elle seule sait si le
        poste est local ou distant, et quelles actions existent.
        """
        menu = QMenu(self.update_button)
        for entry in entries or []:
            if entry is None:
                menu.addSeparator()
                continue
            label, callback = entry
            menu.addAction(label, callback)
        self.update_button.setMenu(menu)

    def set_updates(self, state: dict | None) -> None:
        self.check_button.setEnabled(True)
        total = total_updates(state)
        self.update_button.setText(
            f"Mettre à jour ({total})" if total else "Mettre à jour"
        )
        self.status.setText(self._status_text(state))
        if state is None:
            self._clear()
            return
        # Une ligne par domaine ; « à jour » est déjà dans le statut, inutile
        # de remplir le panneau de bonnes nouvelles. L'âge du déploiement ne
        # figure nulle part ici : il est dans « Matériel et système » et dans
        # le statut (« image déployée aujourd'hui »), demandé le 08/11/2026.
        lines = [
            line for line in summary_lines(state)
            if not line.endswith(" : à jour")
        ]
        self._clear()
        for text in lines:
            label = QLabel(f"• {text}", self)
            label.setObjectName("updateLine")
            label.setWordWrap(True)
            label.setTextInteractionFlags(Qt.TextSelectableByMouse)
            self.body.addWidget(label)
            self._lines.append(label)

    def _status_text(self, state: dict | None) -> str:
        """Verdict court, sans répéter le titre « Mises à jour ».

        « 2 disponibles » sous « Mises à jour » ; à jour, l'âge de l'image
        tient dans la même phrase — avant, le panneau disait « aucune mise à
        jour disponible · Gablue mis à jour aujourd'hui » puis répétait la
        date en dessous (vécu 07/11/2026).
        """
        if state is None:
            return "Pas encore vérifié"
        domains = state.get("domains") or {}
        total = total_updates(state)
        if total:
            return f"{total} disponible{'s' if total > 1 else ''}"
        if staged_image(state):
            # Une image téléchargée n'est pas une mise à jour à faire : le
            # geste restant est un redémarrage, et le corps du panneau nomme
            # déjà la version en attente.
            return "Redémarrage requis"
        if domains and all(
            (result or {}).get("state") == "skipped"
            for result in domains.values()
        ):
            return "Vérifications désactivées"
        if not state.get("online", True):
            return "Hors ligne — vérification impossible"
        unknown = [
            domain for domain in DOMAINS
            if (domains.get(domain) or {}).get("state")
            in ("unknown", "unavailable")
        ]
        if unknown and len(unknown) == len(DOMAINS):
            return "Vérification impossible"
        unverified = unverified_domains(state)
        if unverified:
            # Une sonde qui a échoué ne se couvre pas d'un « À jour » : le
            # corps du panneau nomme le domaine, le statut ne le noie plus.
            if len(unverified) == 1:
                return "À jour, sauf 1 domaine non vérifié"
            return f"À jour, sauf {len(unverified)} domaines non vérifiés"
        age = (domains.get("image") or {}).get("days")
        text = "À jour"
        if age is not None:
            text += f" · image déployée {days_text(age)}"
        return text

    def _clear(self) -> None:
        for label in self._lines:
            label.deleteLater()
        self._lines.clear()

class AccessPanel(QFrame):
    """Serveur SSH et annonce locale, en une rangée compacte.

    Ce que les autres postes peuvent joindre de celui-ci : les deux réglages
    vivent dans l'onglet « Postes SSH », à côté de la liste, et aussi dans
    **Configuration ▸ Réseau** de la carte « Ce poste » — même état, deux
    chemins. Une seule ligne, parce que ce sont deux interrupteurs, pas un
    formulaire.
    """

    sshd_requested = Signal()
    avahi_requested = Signal()

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setObjectName("panel")
        layout = QHBoxLayout(self)
        layout.setContentsMargins(18, 10, 14, 10)
        layout.setSpacing(10)

        title = QLabel("Accès à ce poste", self)
        title.setObjectName("panelTitle")
        layout.addWidget(title)
        layout.addSpacing(10)

        self._sshd = self._cluster(layout, "Serveur SSH")
        self._sshd["button"].clicked.connect(self.sshd_requested.emit)
        layout.addSpacing(18)
        self._avahi = self._cluster(layout, "Annonce locale")
        self._avahi["button"].clicked.connect(self.avahi_requested.emit)
        layout.addStretch(1)

    def _cluster(self, layout: QHBoxLayout, title: str) -> dict:
        name = QLabel(title, self)
        name.setObjectName("specValue")
        detail = QLabel("—", self)
        detail.setObjectName("specLabel")
        button = QPushButton("Activer", self)
        button.setObjectName("ghost")
        button.setCursor(Qt.PointingHandCursor)
        layout.addWidget(name)
        layout.addWidget(detail)
        layout.addWidget(button, 0, Qt.AlignVCenter)
        return {"detail": detail, "button": button}

    # -- serveur SSH ---------------------------------------------------------
    def set_sshd(self, active: bool, enabled: bool) -> None:
        row = self._sshd
        row["detail"].setText("Activé" if active else "Désactivé")
        row["detail"].setStyleSheet(
            f"color: {COLOR_ONLINE if active else COLOR_OFFLINE};"
        )
        row["button"].setText("Désactiver" if active else "Activer")
        row["button"].setEnabled(True)
        boot = ("démarre avec le poste" if enabled
                else "ne démarre pas avec le poste")
        row["button"].setToolTip(
            f"Serveur SSH de cette machine ({boot}).\n"
            + ("Cliquer pour le couper : bureau distant, fichiers et "
               "terminal depuis un autre poste cesseront de fonctionner."
               if active else
               "Cliquer pour accepter les connexions SSH entrantes : bureau "
               "distant, fichiers et terminal depuis un autre poste.")
        )

    def set_sshd_pending(self) -> None:
        self._sshd["button"].setEnabled(False)
        self._sshd["button"].setText("Autorisation…")

    # -- annonce locale ------------------------------------------------------
    def set_avahi(self, published: bool, daemon: bool) -> None:
        row = self._avahi
        if not daemon:
            detail = "Service arrêté"
            color = COLOR_AUTH
        elif published:
            detail = "Activée"
            color = COLOR_ONLINE
        else:
            detail = "Désactivée"
            color = COLOR_OFFLINE
        row["detail"].setText(detail)
        row["detail"].setStyleSheet(f"color: {color};")
        row["button"].setText("Désactiver" if published else "Annoncer")
        row["button"].setEnabled(True)
        row["button"].setToolTip(
            "Publication mDNS de ce poste sur le réseau local (nom d'hôte, "
            "adresse IP, port 22 — aucun compte ni clé).\n"
            + ("Cliquer pour ne plus l'annoncer ; SSH reste possible en "
               "saisissant l'adresse à la main." if published else
               "Cliquer pour que les autres postes du réseau local le "
               "trouvent tout seuls.")
        )

    def set_avahi_pending(self) -> None:
        self._avahi["button"].setEnabled(False)
        self._avahi["button"].setText("Autorisation…")

class NoticeBar(QFrame):
    """Bandeau d'alerte actionnable, en haut d'un onglet."""

    action_requested = Signal()

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setObjectName("notice")
        layout = QHBoxLayout(self)
        layout.setContentsMargins(16, 10, 12, 10)
        layout.setSpacing(12)
        self.label = QLabel("", self)
        self.label.setObjectName("noticeText")
        self.label.setWordWrap(True)
        layout.addWidget(self.label, 1)
        self.button = QPushButton("", self)
        self.button.setObjectName("ghost")
        self.button.setCursor(Qt.PointingHandCursor)
        self.button.clicked.connect(self.action_requested.emit)
        layout.addWidget(self.button, 0, Qt.AlignVCenter)

    def set_message(self, text: str, tooltip: str = "",
                    action: str = "Redémarrer…") -> None:
        self.label.setText(text)
        self.label.setToolTip(tooltip)
        self.button.setVisible(bool(action))
        self.button.setText(action)
        self.button.setToolTip(tooltip)
        self.setVisible(True)

    def clear(self) -> None:
        self.label.setText("")
        self.setVisible(False)

class HostCard(QFrame):
    """Une ligne graphique : état, identité, actions."""

    remote_requested = Signal(str)
    remote_stop_requested = Signal(str)
    files_requested = Signal(str)
    edit_requested = Signal(str)
    delete_requested = Signal(str)
    key_requested = Signal(str)
    terminal_requested = Signal(str)
    open_requested = Signal(str)          # clic : ouvrir la page du poste
    update_requested = Signal(str, str)   # id du poste, type de mise à jour
    check_requested = Signal(str)         # id du poste : vérifier ses mises à jour
    settings_requested = Signal(str)
    clean_requested = Signal(str)
    btrfs_requested = Signal(str)
    thermal_requested = Signal(str)
    gwine_requested = Signal(str)
    mangohud_requested = Signal(str)
    booster_requested = Signal(str)
    tailscale_requested = Signal(str)
    wifi_powersave_requested = Signal(str)
    apps_requested = Signal(str)
    reboot_requested = Signal(str)
    shutdown_requested = Signal(str)

    def __init__(self, host: dict, parent=None):
        super().__init__(parent)
        self.host = host
        self.setObjectName("hostCard")
        self.setAttribute(Qt.WA_Hover, True)
        self.setMinimumHeight(92)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)

        layout = QHBoxLayout(self)
        layout.setContentsMargins(18, 14, 16, 14)
        layout.setSpacing(14)
        # Rangée des actions : la page d'un poste y ajoute sa croix.
        self.row = layout

        self.dot = StatusDot(self)
        layout.addWidget(self.dot, 0, Qt.AlignVCenter)

        texts = QVBoxLayout()
        texts.setSpacing(2)
        self.name_label = QLabel(display_name(host), self)
        self.name_label.setObjectName("hostName")
        self.name_label.setToolTip("Ouvrir la page de ce poste")
        self.detail_label = QLabel(address_text(host), self)
        self.detail_label.setObjectName("hostDetail")
        self.status_label = QLabel(STATE_TEXT["unknown"], self)
        self.status_label.setObjectName("hostStatus")
        texts.addWidget(self.name_label)
        texts.addWidget(self.detail_label)
        texts.addSpacing(3)
        texts.addWidget(self.status_label)
        layout.addLayout(texts, 1)

        self.key_button = QPushButton("Installer la clé", self)
        self.key_button.setObjectName("ghost")
        self.key_button.setCursor(Qt.PointingHandCursor)
        self.key_button.setVisible(False)
        self.key_button.clicked.connect(
            lambda: self.key_requested.emit(self.host["id"])
        )
        layout.addWidget(self.key_button, 0, Qt.AlignVCenter)

        # Ordre : l'action la plus fréquente d'abord. « Mettre à jour » ouvre un
        # menu (vérification à la demande, tout mettre à jour, domaines) ;
        # terminal et fichiers sont des icônes compactes, sinon la rangée
        # débordait avec cinq libellés.
        self.update_button = QPushButton("Mettre à jour", self)
        self.update_button.setObjectName("accent")
        self.update_button.setCursor(Qt.PointingHandCursor)
        self.update_button.setIcon(QIcon.fromTheme("system-software-update"))
        self.update_button.setToolTip("Mettre à jour ce poste")
        update_menu = QMenu(self.update_button)
        self.check_action = update_menu.addAction(
            "Vérifier les mises à jour",
            lambda: self.check_requested.emit(self.host["id"]),
        )
        update_menu.addAction(
            "Tout mettre à jour…",
            lambda: self.update_requested.emit(self.host["id"], "all"),
        )
        update_menu.addSeparator()
        self.update_actions: dict[str, tuple[object, str, str]] = {}
        for kind, domain, label in (
            ("gablue", "image", "Gablue…"),
            ("flatpak", "flatpak", "Flatpaks…"),
            ("gwine", "gwine", "Gwine…"),
            ("apps", "apps", "Applications…"),
            ("brew", "brew", "Brew…"),
        ):
            action = update_menu.addAction(label)
            action.triggered.connect(
                lambda _checked=False, k=kind: self.update_requested.emit(
                    self.host["id"], k
                )
            )
            self.update_actions[kind] = (action, label, domain)
        self.update_button.setMenu(update_menu)
        self.updates_state: dict | None = None
        layout.addWidget(self.update_button, 0, Qt.AlignVCenter)

        self.remote_button = QPushButton("Bureau distant", self)
        self.remote_button.setCursor(Qt.PointingHandCursor)
        self.remote_button.setIcon(QIcon.fromTheme("computer"))
        self.remote_button.setToolTip("Ouvrir le bureau distant de ce poste")
        self.remote_button.clicked.connect(
            lambda: self.remote_requested.emit(self.host["id"])
        )
        layout.addWidget(self.remote_button, 0, Qt.AlignVCenter)
        self._remote_active = False

        self.files_button = QPushButton("Fichiers", self)
        self.files_button.setCursor(Qt.PointingHandCursor)
        self.files_button.setIcon(QIcon.fromTheme("folder-remote"))
        self.files_button.setToolTip(f"Parcourir {dolphin_url(host)}")
        self.files_button.clicked.connect(
            lambda: self.files_requested.emit(self.host["id"])
        )
        layout.addWidget(self.files_button, 0, Qt.AlignVCenter)

        self.terminal_button = QPushButton("Terminal", self)
        self.terminal_button.setCursor(Qt.PointingHandCursor)
        self.terminal_button.setIcon(QIcon.fromTheme("utilities-terminal"))
        self.terminal_button.setToolTip(
            f"Ouvrir un terminal SSH sur {ssh_target(host)}"
        )
        self.terminal_button.clicked.connect(
            lambda: self.terminal_requested.emit(self.host["id"])
        )
        layout.addWidget(self.terminal_button, 0, Qt.AlignVCenter)

        # Un bouton libellé, comme « Configuration » dans l'onglet local : le
        # ⋯ seul ne disait pas ce qu'il ouvrait (constaté 07/11/2026). Tout
        # ce qui agit sur le poste (session distante, redémarrer, éteindre,
        # clé, modifier, supprimer) est rangé dans « Actions ▸ », pour ne pas
        # le mélanger avec la configuration du système.
        self.config_button = QPushButton("Configuration", self)
        self.config_button.setObjectName("ghost")
        self.config_button.setCursor(Qt.PointingHandCursor)
        self.config_button.setIcon(QIcon.fromTheme("settings-configure"))
        self.config_button.setToolTip("Configuration et gestion de ce poste")
        menu = QMenu(self.config_button)
        settings_menu = menu.addMenu("Réglages")
        settings_menu.addAction(
            "Noyau et matériel…",
            lambda: self.settings_requested.emit(self.host["id"]),
        )
        games_menu = settings_menu.addMenu("Jeux")
        games_menu.addAction(
            "Options de gwine…",
            lambda: self.gwine_requested.emit(self.host["id"]),
        )
        games_menu.addAction(
            "MangoHud…",
            lambda: self.mangohud_requested.emit(self.host["id"]),
        )
        games_menu.addAction(
            "Optimiser au premier plan…",
            lambda: self.booster_requested.emit(self.host["id"]),
        )
        network_menu = settings_menu.addMenu("Réseau")
        network_menu.addAction(
            "Tailscale…",
            lambda: self.tailscale_requested.emit(self.host["id"]),
        )
        network_menu.addAction(
            "Veille Wi-Fi…",
            lambda: self.wifi_powersave_requested.emit(self.host["id"]),
        )
        # Compression et limite thermique sont des réglages du matériel,
        # pas de l'entretien : ils rejoignent « Réglages », comme sur le
        # poste local. GRUB, Secure Boot et le BIOS restent strictement
        # locaux (firmware et console).
        for label, signal in (
            ("Compression Btrfs…", self.btrfs_requested),
            ("Limite thermique NVMe…", self.thermal_requested),
        ):
            settings_menu.addAction(
                label,
                lambda _checked=False, target=signal: target.emit(
                    self.host["id"]
                ),
            )
        menu.addAction(
            "Nettoyer le système…",
            lambda: self.clean_requested.emit(self.host["id"]),
        )
        apps_action = menu.addAction("Applications…")
        apps_action.triggered.connect(
            lambda: self.apps_requested.emit(self.host["id"])
        )
        menu.addSeparator()
        host_menu = menu.addMenu("Actions")
        # Fermer la session ouverte d'abord : c'est l'action la plus
        # fréquente, et elle n'a de sens que tant qu'une session tourne.
        self.remote_stop_action = host_menu.addAction(
            "Fermer la session de bureau distant"
        )
        self.remote_stop_action.setEnabled(False)
        self.remote_stop_action.triggered.connect(
            lambda: self.remote_stop_requested.emit(self.host["id"])
        )
        host_menu.addSeparator()
        reboot_action = host_menu.addAction("Redémarrer…")
        reboot_action.triggered.connect(
            lambda: self.reboot_requested.emit(self.host["id"])
        )
        shutdown_action = host_menu.addAction("Éteindre…")
        shutdown_action.triggered.connect(
            lambda: self.shutdown_requested.emit(self.host["id"])
        )
        host_menu.addSeparator()
        self.key_action = host_menu.addAction("Installer la clé SSH…")
        self.key_action.triggered.connect(
            lambda: self.key_requested.emit(self.host["id"])
        )
        edit_action = host_menu.addAction("Modifier…")
        edit_action.triggered.connect(
            lambda: self.edit_requested.emit(self.host["id"])
        )
        host_menu.addSeparator()
        delete_action = host_menu.addAction("Supprimer…")
        delete_action.triggered.connect(
            lambda: self.delete_requested.emit(self.host["id"])
        )
        self.config_button.setMenu(menu)
        layout.addWidget(self.config_button, 0, Qt.AlignVCenter)

        self.set_state("unknown", "")

    def add_action_button(self, button: QWidget) -> None:
        """Ajoute un bouton à la fin de la rangée (croix de fermeture)."""
        self.row.addWidget(button, 0, Qt.AlignVCenter)

    # -- état ---------------------------------------------------------------
    @property
    def remote_active(self) -> bool:
        return self._remote_active

    def set_remote_active(self, active: bool) -> None:
        """État de la session suivie : active l'entrée « Fermer » de Configuration.

        Le bouton, lui, relance toujours une connexion (nouvelle fenêtre) :
        c'est le comportement attendu, un second client RDP coupant le
        précédent côté KRdp.
        """
        self._remote_active = active
        self.remote_stop_action.setEnabled(active)

    def set_state(self, state: str, detail: str = "",
                  latency: float = 0.0) -> None:
        self.dot.set_state(state)
        self._state = state
        self._state_detail = detail
        self._latency = latency
        self._refresh_status()
        color = STATE_COLOR.get(state, COLOR_OFFLINE)
        self.status_label.setStyleSheet(f"color: {color};")
        self.key_button.setVisible(state in KEY_STATES)
        # Adresse réellement utilisée : elle change quand le LAN ne répond plus
        # et que la sonde bascule sur Tailscale (ou l'inverse).
        detail_text = address_text(self.host)
        kind = active_kind(self.host)
        if kind:
            detail_text += f" · {kind}"
        self.detail_label.setText(detail_text)
        if state == "nokey":
            self.key_button.setText("Créer la clé")
        elif state == "hostkey":
            self.key_button.setText("Accepter et installer")
        else:
            self.key_button.setText("Installer la clé")
        self.key_action.setText(
            "Réinstaller la clé SSH…" if self.host.get("key_added")
            else "Installer la clé SSH…"
        )
        if detail:
            self.setToolTip(f"{display_name(self.host)}\n{detail}")
        else:
            self.setToolTip("")

    def _refresh_status(self) -> None:
        """Ligne d'état : joignabilité, puis résultat de la vérification.

        Les mises à jour d'un poste distant ne sont connues qu'après un clic
        sur « Vérifier les mises à jour » : tant que rien n'a été demandé, la
        ligne ne dit rien de plus que l'état du poste.
        """
        state = getattr(self, "_state", "unknown")
        detail = getattr(self, "_state_detail", "")
        latency = getattr(self, "_latency", 0.0)
        text = STATE_TEXT.get(state, state)
        if state == "error" and detail:
            text = f"Erreur : {detail}"
        if state == "online" and latency:
            text = f"{text} · {latency:.0f} ms"
        if self.updates_state is not None:
            total = total_updates(self.updates_state)
            if total:
                text += f" · {total} mise{'s' if total > 1 else ''} à jour"
            elif staged_image(self.updates_state):
                # Image déjà téléchargée : rien à faire depuis la carte, sinon
                # redémarrer — ne pas la lire comme « à jour ».
                text += " · redémarrage requis"
            elif self.updates_state.get("online", True):
                text += " · à jour"
            else:
                text += " · mises à jour : hors ligne"
        self.status_label.setText(text)

    def set_updates(self, state: dict | None) -> None:
        """Résultat d'une vérification demandée (`None` = jamais vérifié)."""
        self.updates_state = state
        total = total_updates(state)
        self.update_button.setText(
            f"Mettre à jour ({total})" if total else "Mettre à jour"
        )
        lines = summary_lines(state) if state else []
        if total:
            lines.append("Vérifier à nouveau depuis le menu.")
        self.update_button.setToolTip(
            "\n".join(lines) or "Mettre à jour ce poste"
        )
        self.check_action.setEnabled(True)
        domains = (state or {}).get("domains") or {}
        for key, (action, label, domain) in self.update_actions.items():
            count = domain_count(domain, domains.get(domain) or {})
            action.setText(f"{label} — {count}" if count else label)
        self._refresh_status()

    def set_checking(self) -> None:
        """Vérification en cours : aucun verdict avant la réponse du poste."""
        self.check_action.setEnabled(False)
        self.update_button.setText("Vérification…")

    # -- survol -------------------------------------------------------------
    def _set_hover(self, hovered: bool) -> None:
        self.setProperty("hover", hovered)
        self.style().unpolish(self)
        self.style().polish(self)

    def enterEvent(self, event) -> None:
        self._set_hover(True)
        super().enterEvent(event)

    def leaveEvent(self, event) -> None:
        self._set_hover(False)
        super().leaveEvent(event)

    def mouseReleaseEvent(self, event) -> None:
        """Clic sur la carte : ouvre la page de ce poste.

        Les boutons de la carte gardent leur propre clic (ils consomment
        l'événement) ; seul le fond, le nom ou la ligne d'état déclenchent
        l'ouverture. Un simple clic suffit : la carte est une entrée de
        liste, pas une icône à double-cliquer.
        """
        if event.button() == Qt.LeftButton:
            self.open_requested.emit(self.host["id"])
            event.accept()
            return
        super().mouseReleaseEvent(event)

class LocalConfigMenu(QMenu):
    """Configuration de la machine courante, menu du bouton de la carte.

    Il porte toutes les actions du poste local : la carte n'a qu'un bouton
    « Configuration » et aucune action à plat, comme celle d'un poste
    distant. Même vocabulaire de part et d'autre (« Réglages »,
    « Maintenance »).
    """

    apps_requested = Signal()
    kernel_requested = Signal()
    updates_requested = Signal()
    services_requested = Signal()
    variant_requested = Signal()
    btrfs_requested = Signal()
    thermal_requested = Signal()
    ryzen_requested = Signal()
    clean_requested = Signal()
    grub_requested = Signal()
    secureboot_requested = Signal()
    bootselect_requested = Signal()
    firmware_requested = Signal()
    gwine_requested = Signal()
    mangohud_requested = Signal()
    capture_requested = Signal()
    glauncher_requested = Signal()
    booster_requested = Signal()
    login_screen_requested = Signal()
    session_mode_requested = Signal()
    tailscale_requested = Signal()
    share_requested = Signal()
    wifi_powersave_requested = Signal()
    sshd_requested = Signal()
    avahi_requested = Signal()

    def __init__(self, parent=None):
        super().__init__("Configuration", parent)

        settings_menu = self.addMenu("Réglages")
        settings_menu.addAction(
            "Noyau et matériel…", self.kernel_requested.emit
        )
        settings_menu.addAction(
            "Services et pilotes…", self.services_requested.emit
        )
        settings_menu.addAction(
            "Mises à jour automatiques…", self.updates_requested.emit
        )
        settings_menu.addAction(
            "Variante de l'image…", self.variant_requested.emit
        )
        settings_menu.addAction(
            "Session graphique…", self.session_mode_requested.emit
        )
        settings_menu.addAction(
            "Écran de connexion…", self.login_screen_requested.emit
        )

        # Tout ce qui se règle vit dans « Réglages », comme sur une carte de
        # poste distant (qui y met déjà Jeux et Réseau) : le démarrage n'est
        # pas une catégorie concurrente, c'est un réglage de la machine.
        boot_menu = settings_menu.addMenu("Démarrage")
        boot_menu.addAction("Menu GRUB…", self.grub_requested.emit)
        boot_menu.addAction("Secure Boot…", self.secureboot_requested.emit)


        games_menu = settings_menu.addMenu("Jeux")
        games_menu.addAction(
            "Lanceur de jeux…", self.glauncher_requested.emit
        )
        games_menu.addAction("Options de gwine…", self.gwine_requested.emit)
        games_menu.addAction("MangoHud…", self.mangohud_requested.emit)
        games_menu.addAction(
            "Enregistreur et replay…", self.capture_requested.emit
        )
        games_menu.addAction(
            "Optimiser au premier plan…", self.booster_requested.emit
        )

        network_menu = settings_menu.addMenu("Réseau")
        network_menu.addAction("Tailscale…", self.tailscale_requested.emit)
        network_menu.addAction(
            "Veille Wi-Fi…", self.wifi_powersave_requested.emit
        )
        network_menu.addAction("Partage local…", self.share_requested.emit)
        network_menu.addSeparator()
        # Même état que le panneau « Accès à ce poste » : le libellé dit le
        # geste, jamais une case à cocher qui se désynchronise.
        self.sshd_action = network_menu.addAction("Activer le serveur SSH")
        self.sshd_action.triggered.connect(self.sshd_requested.emit)
        self.avahi_action = network_menu.addAction("Annoncer ce poste en SSH")
        self.avahi_action.triggered.connect(self.avahi_requested.emit)

        # Compression, limites thermiques : ce sont des réglages du matériel,
        # pas de l'entretien. Ils ferment « Réglages », comme sur un poste
        # distant ; « Nettoyer le système » reste seul, en action directe
        # (un sous-menu à une entrée n'apprenait rien).
        settings_menu.addAction(
            "Compression Btrfs…", self.btrfs_requested.emit
        )
        settings_menu.addAction(
            "Limite thermique NVMe…", self.thermal_requested.emit
        )
        # Uniquement là où ryzenadj agit : un CPU Ryzen avec l'outil présent.
        # Sur les autres postes, l'entrée n'a aucun sens et n'est pas proposée.
        if ryzenadj_available():
            settings_menu.addAction(
                "Limite de température CPU…", self.ryzen_requested.emit
            )

        # Même ordre et mêmes séparateurs qu'un poste distant : Réglages,
        # Nettoyer le système…, Applications…, puis Actions à part.
        self.addAction(
            "Nettoyer le système…", self.clean_requested.emit
        )
        self.addAction("Applications…", self.apps_requested.emit)
        self.addSeparator()
        actions_menu = self.addMenu("Actions")
        actions_menu.addAction(
            "Démarrer sur un autre système…",
            self.bootselect_requested.emit,
        )
        actions_menu.addAction(
            "Redémarrer dans le BIOS…", self.firmware_requested.emit
        )

    def set_access_state(self, sshd: tuple[bool, bool],
                         avahi: tuple[bool, bool]) -> None:
        """Reflète serveur SSH et annonce locale dans le menu Réseau."""
        active, _enabled = sshd
        self.sshd_action.setText(
            "Désactiver le serveur SSH" if active else "Activer le serveur SSH"
        )
        published, _daemon = avahi
        self.avahi_action.setText(
            "Ne plus annoncer ce poste" if published
            else "Annoncer ce poste en SSH"
        )


class LocalCard(QFrame):
    """La machine courante : identité et configuration, comme une carte de poste.

    Même hauteur et mêmes marges qu'une carte de poste (92 px, icône dans un
    emplacement de 26 px comme la pastille d'état), et le même bouton
    **Configuration** libellé : les deux onglets se ressemblent. La carte ne
    porte ni mise à jour ni applications — le panneau « Mises à jour » et le
    menu de configuration les portent déjà.
    """

    def __init__(self, config_menu: QMenu, parent=None):
        super().__init__(parent)
        self.setObjectName("hostCard")
        self.setMinimumHeight(92)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)

        layout = QHBoxLayout(self)
        layout.setContentsMargins(18, 14, 16, 14)
        layout.setSpacing(14)

        icon = QLabel(self)
        icon.setFixedSize(26, 26)
        icon.setAlignment(Qt.AlignCenter)
        pixmap = QIcon.fromTheme("computer").pixmap(QSize(20, 20))
        if not pixmap.isNull():
            icon.setPixmap(pixmap)
        layout.addWidget(icon, 0, Qt.AlignVCenter)

        texts = QVBoxLayout()
        texts.setSpacing(2)
        host = socket.gethostname()
        self.name_label = QLabel(host, self)
        self.name_label.setObjectName("hostName")
        detail = f"{getpass.getuser()}@{host}"
        distro = local_distro()
        if distro:
            detail += f" · {distro}"
        self.detail_label = QLabel(detail, self)
        self.detail_label.setObjectName("hostDetail")
        # Troisième ligne comme sur une carte de poste (nom, adresse, état) :
        # la hauteur de la carte reste la même d'un onglet à l'autre.
        self.state_label = QLabel("Ce poste", self)
        self.state_label.setObjectName("hostStatus")
        texts.addWidget(self.name_label)
        texts.addWidget(self.detail_label)
        texts.addSpacing(3)
        texts.addWidget(self.state_label)
        layout.addLayout(texts, 1)

        self.config_button = QPushButton("Configuration", self)
        self.config_button.setObjectName("ghost")
        self.config_button.setCursor(Qt.PointingHandCursor)
        self.config_button.setIcon(QIcon.fromTheme("settings-configure"))
        self.config_button.setToolTip("Configuration de ce poste")
        self.config_button.setMenu(config_menu)
        layout.addWidget(self.config_button, 0, Qt.AlignVCenter)
