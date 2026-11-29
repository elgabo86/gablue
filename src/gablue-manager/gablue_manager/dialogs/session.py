"""Session graphique : celle que plasmalogin ouvre au démarrage.

Trois choix, écrits par `/usr/libexec/gablue-session-mode` :

- « Écran de connexion » n'autologine personne (`User=` vide, exprès) : au
  démarrage — et après une déconnexion —, le greeter demande qui se connecte ;
- « Bureau » autologin la session Plasma ;
- « Mode jeu » autologin la session console (KWin nu + launcher + overlay
  manette), ce qui est exactement ce que fait `MODE JEU` depuis le canapé.

DEUX NIVEAUX depuis le 27/11/2026 :

- ce dialogue règle la session **par défaut**, la seule qui survit à un
  redémarrage (`defaut …`) ;
- `MODE JEU` / `MODE BUREAU` / `FERMER LA SESSION` de la manette ne font
  qu'une bascule **ponctuelle** (`console|bureau|greeter`) : elle change la
  session maintenant, et `gablue-session-reset.service` rétablit le défaut au
  démarrage suivant. Sans ça, un « mode jeu » d'une soirée restait le défaut
  du poste (vécu 27/11/2026).

Le fichier est **commun à tous les comptes** de la machine : chacun ne peut y
mettre que SON nom (le helper le prend dans `PKEXEC_UID`, aucun argument ne
permet de nommer quelqu'un d'autre), mais le dernier qui bascule prend
l'autologin. Le dialogue affiche donc **pour qui** il est armé : c'est la seule
chose qui empêche de croire qu'on règle « le mode » alors qu'on règle « qui
démarre sans mot de passe » (25/11/2026).

Le choix APPLIQUE TOUT DE SUITE : le helper redémarre plasmalogin, donc la
session en cours est arrêtée. L'écran de connexion (ou la session choisie)
revient une seconde plus tard. Gablue Manager meurt avec la session, c'est
annoncé avant d'appliquer.
"""

import os
import pwd

from PySide6.QtCore import QProcess, Qt
from PySide6.QtWidgets import (
    QButtonGroup, QDialog, QFrame, QHBoxLayout, QLabel, QMessageBox,
    QPushButton, QRadioButton, QVBoxLayout,
)

from ..constants import _which
from ..local import (
    session_default_command, session_mode_available, session_mode_etat,
)
from ..tasks import LocalTaskDialog, start_task
from ..uiutil import fit_dialog_height

CHOIX = (
    (
        "greeter",
        "Écran de connexion",
        "Aucune session automatique : plasmalogin demande qui se connecte, "
        "puis la session choisie dans le menu du greeter.",
    ),
    (
        "bureau",
        "Bureau (Plasma)",
        "Démarre directement sur le bureau : c'est le choix pour un poste "
        "qui sert aussi à tout le reste.",
    ),
    (
        "console",
        "Mode jeu (session console)",
        "Démarre directement sur l'accueil des jeux : KWin nu, lanceur plein "
        "écran et overlay manette, sans bureau dessous.",
    ),
)


# Portefeuille KDE : le changement de mot de passe n'est PAS programmable.
# L'API D-Bus n'expose que `changePassword(portefeuille, wId, appid)`, qui
# affiche la fenêtre KDE (ancien mot de passe, puis le nouveau deux fois) —
# aucun `(ancien, nouveau)` sur le bus, et pas de « définir le mot de passe ».
# On adresse `ksecretd`, le démon qui tient le Secret Service de la session
# (Chromium, Electron, OpenCode, libsecret), et PAS `org.kde.kwalletd6` :
# c'est un second démon possible sur le même fichier `.kwl`, les deux
# interfaces portent la même signature, et changer la clé par l'un pendant que
# l'autre a le portefeuille ouvert risquait de réécrire l'ancienne dans son dos
# (constaté ici le 29/11/2026 : les deux tournent en même temps).
KWALLET_WALLET = "kdewallet"
KWALLET_SERVICE = "org.kde.secretservicecompat"
KWALLET_PATH = "/ksecretd"
KWALLET_INTERFACE = "org.kde.kwalletcompat"


def _libelle(mode: str) -> str:
    for cle, titre, _detail in CHOIX:
        if cle == mode:
            return titre
    return mode


class SessionModeDialog(QDialog):
    """La session par défaut, celle que chaque démarrage ouvrira."""

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setWindowTitle("Session graphique")
        self.setModal(True)
        self.setMinimumWidth(680)

        root = QVBoxLayout(self)
        root.setContentsMargins(24, 22, 24, 20)
        root.setSpacing(10)

        heading = QLabel("Session graphique", self)
        heading.setObjectName("title")
        root.addWidget(heading)

        note = QLabel(
            "La session qui s'ouvre à chaque démarrage. Une bascule faite avec "
            "MODE JEU / MODE BUREAU de la manette, elle, ne vaut que pour la "
            "session en cours : le démarrage suivant revient à ce choix-ci.",
            self,
        )
        note.setObjectName("subtitle")
        note.setWordWrap(True)
        root.addWidget(note)

        # qui démarre sans mot de passe — l'information qui manquait : le
        # fichier est commun aux comptes, chacun n'y met que son nom
        self.autologin_note = QLabel("", self)
        self.autologin_note.setObjectName("hostStatus")
        self.autologin_note.setWordWrap(True)
        root.addWidget(self.autologin_note)

        card = QFrame(self)
        card.setObjectName("hostCard")
        card_layout = QVBoxLayout(card)
        card_layout.setContentsMargins(16, 12, 16, 12)
        card_layout.setSpacing(8)

        self.group = QButtonGroup(self)
        self.radios: dict[str, QRadioButton] = {}
        for cle, titre, detail in CHOIX:
            radio = QRadioButton(titre, card)
            radio.setCursor(Qt.PointingHandCursor)
            self.group.addButton(radio)
            card_layout.addWidget(radio)
            sous = QLabel(detail, card)
            sous.setObjectName("hostDetail")
            sous.setWordWrap(True)
            sous.setContentsMargins(24, 0, 0, 6)
            card_layout.addWidget(sous)
            self.radios[cle] = radio
            radio.toggled.connect(lambda _v: self._update_apply())
        root.addWidget(card)

        self.change_note = QLabel("", self)
        self.change_note.setObjectName("hostDetail")
        self.change_note.setWordWrap(True)
        root.addWidget(self.change_note)

        # Portefeuille : il vit ICI parce que l'autologin est la seule raison
        # pour laquelle KWallet réclame son mot de passe — PAM n'a aucun mot
        # de passe à transmettre en démarrage automatique (pile
        # `plasmalogin-autologin` : pam_permit, pas de pam_kwallet5 en auth).
        # L'encart n'écrit JAMAIS dans le portefeuille : il ouvre la fenêtre
        # KDE de changement de mot de passe et laisse l'utilisateur décider.
        self.wallet_card = QFrame(self)
        self.wallet_card.setObjectName("hostCard")
        wallet_layout = QVBoxLayout(self.wallet_card)
        wallet_layout.setContentsMargins(16, 12, 16, 12)
        wallet_layout.setSpacing(6)

        wallet_title = QLabel("Portefeuille KDE (KWallet)", self.wallet_card)
        wallet_layout.addWidget(wallet_title)

        self.wallet_note = QLabel("", self.wallet_card)
        self.wallet_note.setObjectName("hostDetail")
        self.wallet_note.setWordWrap(True)
        wallet_layout.addWidget(self.wallet_note)

        wallet_buttons = QHBoxLayout()
        wallet_buttons.setSpacing(10)
        self.wallet_button = QPushButton(
            "Changer le mot de passe du portefeuille…", self.wallet_card
        )
        self.wallet_button.setCursor(Qt.PointingHandCursor)
        self.wallet_button.clicked.connect(self.change_wallet_password)
        wallet_buttons.addWidget(self.wallet_button)
        wallet_buttons.addStretch(1)
        wallet_layout.addLayout(wallet_buttons)
        root.addWidget(self.wallet_card)

        buttons = QHBoxLayout()
        buttons.setSpacing(10)
        self.hint = QLabel(self)
        self.hint.setObjectName("hostStatus")
        self.hint.setWordWrap(True)
        buttons.addWidget(self.hint)
        buttons.addStretch(1)
        fermer = QPushButton("Fermer", self)
        fermer.setObjectName("ghost")
        fermer.setCursor(Qt.PointingHandCursor)
        fermer.clicked.connect(self.accept)
        buttons.addWidget(fermer)
        self.apply_button = QPushButton("Appliquer", self)
        self.apply_button.setObjectName("accent")
        self.apply_button.setCursor(Qt.PointingHandCursor)
        self.apply_button.clicked.connect(self.apply_changes)
        buttons.addWidget(self.apply_button)
        root.addLayout(buttons)

        self.disponible = session_mode_available()
        self.initial = ""
        for radio in self.radios.values():
            radio.setEnabled(self.disponible)
        self.apply_button.setEnabled(False)
        self.hint.setText(
            "Appliquer redémarre la session : l'écran de connexion (ou la "
            "session choisie) revient aussitôt."
        )
        self._reload()
        fit_dialog_height(self, 640)

    # -- état ---------------------------------------------------------------
    def _reload(self) -> None:
        etat = session_mode_etat()
        # les radios portent le DÉFAUT : c'est lui que ce dialogue écrit
        self.initial = etat.get("defaut", "")
        self.autologin = etat.get("autologin_defaut", "")
        self.effectif = etat.get("session", "")
        if self.initial in self.radios:
            self.radios[self.initial].setChecked(True)
        self._update_autologin_note()
        self._update_wallet_note()
        if not self.disponible:
            self.hint.setText(
                "Helper absent (image antérieure) : la session ne peut pas "
                "être réglée ici."
            )
        moi = pwd.getpwuid(os.getuid()).pw_name
        if self.initial == "greeter":
            self.change_note.setText("")
        else:
            self.change_note.setText(
                "Aucune demande de mot de passe au démarrage : la session par "
                f"défaut s'ouvre directement pour {moi} (ton compte est écrit "
                "dans le fichier, il n'y a pas de choix d'un autre compte "
                "depuis ici)."
            )
        # bascule ponctuelle en cours : elle ne sera PAS la session du prochain
        # démarrage, le dire évite de croire que le réglage a été perdu
        if (self.effectif and self.initial
                and self.effectif != self.initial):
            self.change_note.setText(
                f"En cours : bascule ponctuelle vers « {_libelle(self.effectif)} » "
                f"(MODE JEU / MODE BUREAU de la manette). Le prochain démarrage "
                f"reviendra à « {_libelle(self.initial)} »."
                + (" " + self.change_note.text() if self.change_note.text() else "")
            )
        self._update_apply()

    def _update_autologin_note(self) -> None:
        """Dit à qui profite l'autologin, et à qui il profitera après coup."""
        moi = pwd.getpwuid(os.getuid()).pw_name
        if not self.disponible:
            self.autologin_note.setText("")
        elif not self.autologin:
            self.autologin_note.setText(
                "Démarrage automatique : personne — l'écran de connexion "
                "s'affiche et chacun choisit son compte."
            )
        elif self.autologin == moi:
            self.autologin_note.setText(
                f"Démarrage automatique : toi ({moi}), sans mot de passe."
            )
        else:
            self.autologin_note.setText(
                f"Démarrage automatique : {self.autologin}, sans mot de "
                f"passe — un autre compte que le tien. Appliquer écrira ton "
                f"nom ({moi}) : c'est toi qui démarreras ensuite."
            )

    def _update_wallet_note(self) -> None:
        """Pourquoi KWallet redemande son mot de passe — et ce qu'on peut y faire.

        Le portefeuille est chiffré avec le mot de passe de session : PAM le
        transmet à la connexion (`pam_kwallet5` → `ksecretd`). En démarrage
        automatique il n'y a pas de mot de passe, donc rien à transmettre, et
        la première application qui demande un secret (Chromium, Electron,
        OpenCode, `gh`, `git`) déclenche la demande. Ce n'est pas un défaut de
        la session console : elle subit la même chose, sans même l'autostart
        `pam_kwallet_init` qui, lui, ne sert qu'aux connexions avec mot de
        passe.
        """
        self.wallet_card.setVisible(self.disponible)
        if not self.disponible:
            self.wallet_button.setEnabled(False)
            return
        moi = pwd.getpwuid(os.getuid()).pw_name
        if not self.autologin:
            self.wallet_note.setText(
                "Le mot de passe est demandé à la connexion : PAM le transmet "
                "au portefeuille, qui s'ouvre alors tout seul. Rien à faire ici."
            )
            self.wallet_button.setEnabled(False)
        elif self.autologin != moi:
            self.wallet_note.setText(
                f"Démarrage automatique de {self.autologin}, pas de toi : ton "
                "portefeuille n'est pas concerné par cette session."
            )
            self.wallet_button.setEnabled(False)
        else:
            self.wallet_note.setText(
                "La session démarre sans mot de passe : PAM n'en a aucun à "
                "donner, donc le portefeuille reste verrouillé après chaque "
                "redémarrage — Chromium, Electron, OpenCode, gh ou git peuvent "
                "le réclamer. Le vider (champs vides dans la fenêtre KDE) "
                "supprime cette demande, mais les secrets enregistrés ne sont "
                "alors plus chiffrés. Le retour n'est pas automatique : si tu "
                "remets un mot de passe au démarrage, il faudra en redonner un "
                "au portefeuille à la main."
            )
            self.wallet_button.setEnabled(True)

    def change_wallet_password(self) -> None:
        """Ouvre la fenêtre KDE de changement de mot de passe du portefeuille.

        `busctl` en processus séparé : la méthode D-Bus ne rend la main qu'à
        la fermeture de la fenêtre, un appel bloquant gèlerait Gablue Manager
        derrière elle — et QtDBus maréchalait le `wId` en `i` alors que la
        méthode attend un `x` (int64), d'où la signature explicite `sxs`.
        Aucune écriture depuis ce programme : on ne connaît ni l'ancien ni le
        nouveau mot de passe, et le démon ne les accepte pas sur le bus.
        """
        answer = QMessageBox.question(
            self, "Portefeuille KDE",
            "La fenêtre KDE va demander le mot de passe actuel du portefeuille "
            "(« kdewallet »), puis le nouveau — laisse les DEUX champs vides "
            "pour ne plus être dérangé.\n\n"
            "Conséquence : les secrets enregistrés (clés de chiffrement de "
            "Chromium, d'Electron et d'OpenCode, identifiants git/gh) ne sont "
            "plus chiffrés. Le fichier reste lisible par ton compte seul.\n\n"
            "Le retour n'est pas automatique : un démarrage avec mot de passe "
            "rétablira la demande, et il faudra redonner un mot de passe au "
            "portefeuille depuis KWalletManager.",
            QMessageBox.Yes | QMessageBox.No, QMessageBox.No,
        )
        if answer != QMessageBox.Yes:
            return
        busctl = _which("busctl")
        if busctl is None:
            QMessageBox.warning(
                self, "Portefeuille KDE",
                "busctl (systemd) est absent : ouvre KWalletManager et change "
                "le mot de passe du portefeuille « kdewallet » à la main.",
            )
            return
        self.wallet_button.setEnabled(False)
        self.wallet_call = QProcess(self)
        self.wallet_call.finished.connect(self._wallet_call_finished)
        # wId = 0 : la fenêtre KDE n'est pas rendue modale à celle-ci. Sous
        # Wayland, un identifiant de fenêtre Qt n'est pas un X11 window id,
        # et KWallet ne sait de toute façon pas le rattacher.
        self.wallet_call.start(busctl, [
            "--user", "call", KWALLET_SERVICE, KWALLET_PATH,
            KWALLET_INTERFACE, "changePassword",
            "sxs", KWALLET_WALLET, "0", "gablue-manager",
        ])

    def _wallet_call_finished(self, code: int, _status) -> None:
        self.wallet_button.setEnabled(True)
        if code == 0:
            return
        detail = bytes(self.wallet_call.readAllStandardError()).decode(
            "utf-8", "replace").strip().splitlines()
        QMessageBox.warning(
            self, "Portefeuille KDE",
            "Le portefeuille n'a pas pu être ouvert : ksecretd n'a pas répondu "
            "à la demande de changement de mot de passe."
            + (f"\n\n{detail[-1]}" if detail else "")
            + "\n\nOuvre KWalletManager, choisis le portefeuille « kdewallet » "
            "et utilise « Changer le mot de passe… » : même fenêtre, même effet.",
        )

    def chosen(self) -> str:
        for cle, radio in self.radios.items():
            if radio.isChecked():
                return cle
        return ""

    def changed(self) -> bool:
        return self.disponible and self.chosen() not in ("", self.initial)

    def _update_apply(self) -> None:
        if not self.disponible:
            self.apply_button.setEnabled(False)
            return
        self.apply_button.setEnabled(self.chosen() not in ("", self.initial))

    # -- application --------------------------------------------------------
    def apply_changes(self) -> None:
        mode = self.chosen()
        if not self.disponible or not mode or mode == self.initial:
            return
        libelle = _libelle(mode)
        answer = QMessageBox.question(
            self, "Changer de session",
            f"Faire de « {libelle} » la session par défaut ?\n\n"
            "La session en cours est arrêtée maintenant : Gablue Manager se "
            "ferme avec elle et la nouvelle session apparaît une seconde plus "
            "tard.\n\n"
            "C'est ce choix que chaque démarrage ouvrira. Une bascule faite "
            "avec MODE JEU / MODE BUREAU de la manette reste ponctuelle et "
            "revient ici au démarrage suivant.",
            QMessageBox.Yes | QMessageBox.No, QMessageBox.No,
        )
        if answer != QMessageBox.Yes:
            return
        # pkexec EXPLICITE : la règle polkit de l'image autorise le groupe
        # wheel sans mot de passe pour ce helper exact. `root=True` passerait
        # par `sudo -n`, et le sudoers de l'image n'ouvre pas ce programme — la
        # bascule échouerait silencieusement.
        pkexec = _which("pkexec")
        if pkexec is None:
            QMessageBox.warning(
                self, "Session graphique",
                "PolicyKit (pkexec) est absent : la session ne peut pas être "
                "changée depuis Gablue Manager.",
            )
            return
        dialog = LocalTaskDialog(
            self, title="Session graphique",
            subtitle="Nouvelle session par défaut.",
            argv=[pkexec, *session_default_command(mode)[1:]],
            progress_mode="busy",
            progress_text="Bascule de session…",
            reveal_log_on_error=True,
        )
        start_task(self, dialog)
        self.accept()
