"""Copie de la clé SSH vers un poste.

Le poste n'entre dans la liste qu'une fois la clé acceptée **et** l'empreinte
d'hôte épinglée : ce dialogue ne porte donc plus de bouton « Installer la
clé ». Il demande le mot de passe seulement quand il en faut un (Entrée lance
la copie) et démarre seul l'épinglage quand la clé est déjà acceptée.

L'empreinte est demandée et épinglée **ici, avant de lancer la copie** : posée
par le worker (signal `confirm_host_key`), la question pouvait rester en file,
la fenêtre se fermer entre-temps et l'accord arriver dans le vide — empreinte
jamais épinglée, poste écarté avec « empreinte d'hôte non acceptée » alors
qu'elle venait d'être acceptée (vécu 28/11/2026, gigafed).
"""

from PySide6.QtCore import Qt, QTimer, Signal
from PySide6.QtWidgets import (
    QDialog, QHBoxLayout, QLabel, QLineEdit, QMessageBox, QPlainTextEdit,
    QPushButton, QVBoxLayout, QWidget,
)

from ..ssh import (
    error_summary, host_key_state, key_ready, replace_host_key, trust_host_key,
)
from ..uiutil import restyle_label
from ..util import address_text, display_name
from ..workers import KeyInstallWorker, KeyProbeWorker
from .host import HostDialog

# Workers détachés d'un dialogue fermé pendant leur passe. Un QThread détruit
# au vol fait tomber le processus : on le laisse finir seul (sa sonde est
# bornée par les délais ssh) et on le détruit sur `finished`.
_ORPHAN_WORKERS: set = set()

def _orphan(worker) -> None:
    worker.setParent(None)
    _ORPHAN_WORKERS.add(worker)
    worker.finished.connect(
        lambda w=worker: (_ORPHAN_WORKERS.discard(w), w.deleteLater())
    )

class KeyInstallDialog(QDialog):
    """Copie la clé publique, avec invite de mot de passe et journal."""

    installed = Signal()

    def __init__(self, parent=None, host: dict | None = None,
                 password: str = "", prescan: dict | None = None):
        super().__init__(parent)
        self._host = dict(host or {})
        # Mot de passe éventuellement saisi dans le dialogue d'ajout : il sert
        # à lancer la copie sans redemander quoi que ce soit.
        self._initial_password = password
        self._auto_started = False
        self._worker: KeyInstallWorker | None = None
        self._probe_worker: KeyProbeWorker | None = None
        self._prescan = prescan
        self._success = False
        self._message = ""
        # Sonde déjà conclue ? Une sonde RATÉE (poste muet) n'est jamais
        # réutilisée : elle ne prouve rien et condamnait le dialogue à échouer
        # même après le retour du poste (vécu 09/12/2026, bdc/IdeaPad7).
        self._probed = prescan is not None
        self._start_after_probe = False
        self._copy_started = False
        self._closed = False

        self.setWindowTitle(f"Clé SSH — {display_name(self._host)}")
        self.setModal(True)
        # Assez large pour que l'adresse et la consigne tiennent sur une ligne,
        # et pour que le champ de mot de passe ne soit pas écrasé.
        self.setMinimumWidth(640)

        root = QVBoxLayout(self)
        root.setContentsMargins(24, 22, 24, 20)
        root.setSpacing(12)

        self.title = QLabel(f"Copier la clé vers {display_name(self._host)}")
        self.title.setObjectName("title")
        root.addWidget(self.title)

        self.explanation = QLabel(
            f"Votre clé publique sera ajoutée sur {address_text(self._host)}. "
            "Ensuite, plus de mot de passe."
        )
        self.explanation.setObjectName("subtitle")
        self.explanation.setWordWrap(True)
        root.addWidget(self.explanation)
        root.addSpacing(4)

        # Rien n'est demandé tant qu'on ne sait pas si la clé est déjà là : un
        # poste qui l'accepte déjà n'a besoin d'aucun mot de passe, et le
        # champ n'apparaît qu'une fois la vérification terminée.
        self.status_label = QLabel("Vérification de la clé sur le poste…", self)
        self.status_label.setObjectName("hint")
        self.status_label.setWordWrap(True)
        root.addWidget(self.status_label)

        self.form_box = QWidget(self)
        form = QVBoxLayout(self.form_box)
        form.setContentsMargins(0, 0, 0, 0)
        form.setSpacing(6)
        form.addWidget(HostDialog._field_label("Mot de passe SSH"))
        # La consigne est AU-DESSUS du champ : sous le champ, elle se lisait
        # comme une légende des boutons.
        hint = QLabel(
            "Sert une fois, jamais enregistré. Entrée lance la copie.",
            self.form_box,
        )
        hint.setObjectName("hint")
        hint.setWordWrap(True)
        form.addWidget(hint)
        self.password_edit = QLineEdit(self.form_box)
        self.password_edit.setEchoMode(QLineEdit.Password)
        self.password_edit.setMinimumHeight(34)
        self.password_edit.setMinimumWidth(480)
        self.password_edit.setPlaceholderText(
            "mot de passe du compte distant (jamais enregistré)"
        )
        self.password_edit.setText(password)
        form.addWidget(self.password_edit)
        self.form_box.setVisible(False)
        root.addWidget(self.form_box)

        self.result_label = QLabel(self)
        self.result_label.setWordWrap(True)
        self.result_label.setVisible(False)
        root.addWidget(self.result_label)

        self.log_view = QPlainTextEdit(self)
        self.log_view.setReadOnly(True)
        self.log_view.setFixedHeight(150)
        self.log_view.setVisible(False)
        root.addWidget(self.log_view)

        buttons = QHBoxLayout()
        buttons.addStretch(1)
        self.replace_button = QPushButton("Remplacer l'empreinte…", self)
        self.replace_button.setObjectName("accent")
        self.replace_button.setVisible(False)
        self.replace_button.clicked.connect(self._on_replace_clicked)
        buttons.addWidget(self.replace_button)
        self.retry_button = QPushButton("Réessayer", self)
        self.retry_button.setObjectName("accent")
        self.retry_button.clicked.connect(self._retry_probe)
        self.retry_button.setVisible(False)
        buttons.addWidget(self.retry_button)
        self.close_button = QPushButton("Fermer", self)
        self.close_button.setObjectName("ghost")
        self.close_button.clicked.connect(self.reject)
        buttons.addWidget(self.close_button)
        root.addLayout(buttons)

        self.password_edit.returnPressed.connect(self._start)
        if self._prescan is not None:
            # Sonde déjà faite par l'appelant (import, carte) : on réutilise
            # son résultat au lieu d'ouvrir une connexion de plus.
            QTimer.singleShot(0, lambda: self._probe_done(self._prescan))
        elif self._initial_password:
            # Le mot de passe vient du dialogue d'ajout : la sonde préalable
            # serait une connexion de plus, donc une offense de plus pour un
            # sshd qui limite les essais. `install_key` vérifie déjà si la clé
            # est acceptée avant de demander quoi que ce soit.
            self.form_box.setVisible(True)
            self.status_label.setText("Copie de la clé en cours…")
            self._auto_started = True
            QTimer.singleShot(0, self._start)
        else:
            QTimer.singleShot(60, self._probe)

    # -- vérification préalable ---------------------------------------------
    def _probe(self) -> None:
        # La vérification est bornée par les délais de ssh (8 s) : laisser la
        # fenêtre se fermer pendant ce temps détruirait le thread en vol.
        self.close_button.setEnabled(False)
        self.retry_button.setEnabled(False)
        worker = KeyProbeWorker(self._host, self)
        worker.done.connect(self._probe_done)
        self._probe_worker = worker
        worker.start()

    def _retry_probe(self) -> None:
        """Resonde le poste avant toute nouvelle tentative.

        Le pré-scan d'un poste muet est jeté : réutilisé, il faisait échouer
        chaque essai même une fois le poste revenu — le dialogue devenait une
        impasse, à fermer et rouvrir depuis l'ajout (vécu 09/12/2026,
        IdeaPad7 injoignable un instant puis joignable).
        """
        if self._worker is not None and self._worker.isRunning():
            return
        if self._probe_worker is not None and self._probe_worker.isRunning():
            return
        self._prescan = None
        self._probed = False
        self.retry_button.setVisible(False)
        self.replace_button.setVisible(False)
        self.result_label.setVisible(False)
        self.log_view.setVisible(False)
        self.form_box.setVisible(False)
        restyle_label(self.status_label, "hint")
        self.status_label.setText("Vérification de la clé sur le poste…")
        self._probe()

    def _probe_done(self, info: dict) -> None:
        self._probe_worker = None
        if self._closed:
            # Sonde détachée d'un dialogue déjà fermé : son résultat ne doit
            # ni installer le poste ni rouvrir une boîte.
            return
        # Gardé pour l'installation : une seule connexion aura servi à la fois
        # à connaître l'empreinte et à savoir que la clé est refusée.
        self._prescan = info
        self._probed = True
        self.close_button.setEnabled(True)
        self.retry_button.setEnabled(True)
        authenticated = bool(info.get("authenticated"))
        if key_ready(info):
            self.retry_button.setVisible(False)
            self.title.setText(
                f"Clé déjà installée sur {display_name(self._host)}"
            )
            self.explanation.setVisible(False)
            self.status_label.setText(
                "Clé déjà acceptée et empreinte enregistrée : rien à faire."
            )
            restyle_label(self.status_label, "ok")
            self.form_box.setVisible(False)
            self.close_button.setDefault(True)
            self.close_button.setFocus()
            self._success = True
            self.installed.emit()
            self.adjustSize()
            return
        restyle_label(self.status_label, "hint")
        self.retry_button.setVisible(False)
        self.replace_button.setVisible(False)
        state = info.get("state", "")
        error = (info.get("error") or "").strip()
        low = error.lower()
        last = error_summary(error)
        if state == "unknown":
            # Empreinte jamais vue. Deux cas très différents : la clé passe
            # déjà (il ne reste que la confiance) ou sshd la refuse (il faut le
            # mot de passe). Le motif d'échec du pré-scan ne dit donc PAS que
            # l'empreinte bloque — c'était le texte affiché à tort pour un
            # poste dont la clé manquait aussi.
            if authenticated:
                self.status_label.setText(
                    "Empreinte d'hôte inconnue : elle sera vérifiée et "
                    "enregistrée avant toute copie."
                )
            else:
                self.status_label.setText(
                    "Clé pas encore acceptée par ce poste. Son empreinte sera "
                    "demandée avant la copie."
                )
            self._message = "copie de la clé non effectuée"
        elif state == "changed":
            old = "\n".join(
                f"    {item}" for item in (info.get("stored") or [])
            ) or "    (aucune)"
            new = "\n".join(
                f"    {item}" for item in (
                    info.get("fingerprints") or info.get("scanned") or []
                )
            ) or "    (aucune)"
            self.status_label.setText(
                "L'empreinte enregistrée ne correspond plus à celle du poste : "
                "copie refusée par sécurité.\n"
                f"Ancienne empreinte :\n{old}\n"
                f"Nouvelle empreinte :\n{new}\n"
                "Vérifiez la machine ; si vous l'avez réinstallée ou si la "
                "nouvelle clé est confirmée, remplacez l'entrée de "
                "~/.ssh/known_hosts."
            )
            restyle_label(self.status_label, "warn")
            self._message = "empreinte d'hôte changée"
            self.replace_button.setVisible(True)
        elif "not allowed at this time" in low or "connection reset" in low:
            self.status_label.setText(
                "Le poste limite temporairement les connexions de cette "
                "machine (sshd). Patientez une minute, puis « Réessayer »."
            )
            self._message = "poste temporairement limité (sshd)"
            self.retry_button.setVisible(True)
        elif state == "unreachable":
            # Le vrai motif de ssh vaut mieux qu'un « réessayez dans un
            # instant » : il dit *quoi* corriger (adresse, port, sshd, réseau).
            self.status_label.setText(
                "Le poste ne répond pas"
                + (f" ({last})" if last else "") + ".\n"
                "Vérifiez l'adresse, le port et que le serveur SSH du poste "
                "est démarré, puis « Réessayer »."
            )
            restyle_label(self.status_label, "warn")
            self._message = "poste injoignable" + (f" — {last}" if last else "")
            self.retry_button.setVisible(True)
            # Aucun mot de passe ne fera répondre la machine : le champ reste
            # masqué et rien ne part tant que la sonde n'a pas abouti.
            self.form_box.setVisible(False)
            self._start_after_probe = False
            self.adjustSize()
            return
        else:
            self.status_label.setText(
                f"La clé n'est pas encore acceptée ({last})." if last else
                "La clé n'est pas encore acceptée par ce poste."
            )
            self._message = last or "clé refusée par le poste"
            # Clé refusée alors que le poste répond : après avoir corrigé le
            # poste (droits ou SELinux de ~/.ssh), « Réessayer » recopie sans
            # fermer le dialogue.
            self.retry_button.setVisible(not authenticated)
        # La clé déjà acceptée n'a besoin d'aucun mot de passe : seul
        # l'épinglage reste à faire, il démarre tout seul. Sinon le champ
        # apparaît et Entrée lance la copie.
        self.form_box.setVisible(not authenticated)
        if self._start_after_probe:
            # L'utilisateur avait demandé la copie alors que la sonde était
            # muette : la sonde refaite aboutit, on reprend son geste.
            self._start_after_probe = False
            QTimer.singleShot(0, self._start)
        elif authenticated:
            self._auto_start()
        else:
            self.password_edit.setEnabled(True)
            self.password_edit.setFocus()
            # Le mot de passe vient du dialogue d'ajout : l'utilisateur a déjà
            # demandé la copie en ajoutant le poste.
            if self._initial_password:
                self._auto_start()
        self.adjustSize()

    def _auto_start(self) -> None:
        """Démarre la copie une seule fois, sans clic supplémentaire."""
        if self._auto_started:
            return
        self._auto_started = True
        QTimer.singleShot(0, self._start)

    def _start(self) -> None:
        if self._worker is not None and self._worker.isRunning():
            return
        if self._probe_worker is not None and self._probe_worker.isRunning():
            return
        info = self._prescan or {}
        if not (info.get("raw") or info.get("authenticated")):
            # Sonde muette : la copie ne peut pas aboutir, et le résultat figé
            # condamnait le dialogue. On resonde, puis on reprend le geste.
            self._start_after_probe = True
            self._retry_probe()
            return
        password = self.password_edit.text()
        authenticated = bool(info.get("authenticated"))
        if not authenticated and not password:
            # Le motif doit être VRAI : sans mot de passe, ce n'est pas
            # l'empreinte qui bloque (le pré-scan laissait son texte traîner).
            self._message = "mot de passe SSH non saisi"
            self._show_result("Mot de passe requis pour copier la clé.", False)
            self.password_edit.setFocus()
            return
        self.result_label.setVisible(False)
        self.log_view.setVisible(True)
        self.log_view.clear()
        self.log_view.appendPlainText(
            f"→ {address_text(self._host)}\n"
        )
        if not self._confirm_host_key():
            self.password_edit.setEnabled(True)
            self.form_box.setVisible(not authenticated)
            self.password_edit.setFocus()
            return
        self.password_edit.setEnabled(False)
        self.status_label.setText("Copie de la clé en cours…")
        restyle_label(self.status_label, "hint")

        worker = KeyInstallWorker(
            self._host, password, self, self._prescan,
            on_copy=self._mark_copy,
        )
        worker.log.connect(self._append_log)
        worker.confirm_host_key.connect(self._ask_host_key)
        worker.done.connect(self._finished)
        self._worker = worker
        worker.start()

    def _mark_copy(self) -> None:
        """La copie a réellement démarré (appelé depuis le thread du worker)."""
        self._copy_started = True

    def _confirm_host_key(self) -> bool:
        """Empreinte : question et épinglage AVANT la copie, sur ce thread.

        Le worker ne tranche plus la confiance : sa question passait par un
        signal, donc par la file d'événements ; une fenêtre fermée entre-temps
        laissait l'accord sans effet (rien n'était écrit dans known_hosts) et
        le poste était écarté avec le motif du pré-scan. Ici la réponse est
        utilisée par l'appelant même, puis `install_key` trouve l'empreinte
        déjà connue et ne redemande rien.
        """
        raw = (self._prescan or {}).get("raw") or ""
        if not raw:
            return True             # rien de scanné : le worker tranchera
        state, scanned, _stored = host_key_state(self._host, raw)
        if state == "changed":
            # Vraie empreinte changée (machine réinstallée, clé régénérée) :
            # l'utilisateur peut remplacer explicitement l'entrée de
            # known_hosts après confirmation ; un refus reste le défaut.
            if not self._replace_known_host_key():
                return False
            return True
        if state != "unknown":
            return True             # déjà épinglée sous une adresse du poste
        if not self._ask_host_key(display_name(self._host), scanned):
            self._message = "empreinte refusée"
            self.status_label.setText(
                "Empreinte refusée : le poste n'est pas ajouté."
            )
            restyle_label(self.status_label, "warn")
            return False
        if not trust_host_key(raw, self._host):
            self._message = "impossible d'enregistrer l'empreinte dans known_hosts"
            self.status_label.setText(
                "L'empreinte n'a pas pu être enregistrée dans "
                "~/.ssh/known_hosts."
            )
            restyle_label(self.status_label, "warn")
            return False
        self._append_log("Empreinte acceptée et enregistrée dans known_hosts.\n")
        return True

    def _replace_known_host_key(self) -> bool:
        """Remplace l'entrée known_hosts du poste après confirmation explicite.

        Une vraie empreinte changée n'est jamais acceptée en silence : les
        anciennes et nouvelles empreintes sont montrées, le refus est le
        bouton par défaut, et seules les entrées du poste sont retirées avant
        d'épingler la nouvelle clé (aucune impasse après suppression du poste).
        """
        raw = (self._prescan or {}).get("raw") or ""
        if not raw:
            return False
        state, scanned, stored = host_key_state(self._host, raw)
        if state != "changed":
            self.replace_button.setVisible(False)
            return state != "unreachable"
        if not self._ask_replace_host_key(stored, scanned):
            self._message = "empreinte d'hôte changée"
            self.status_label.setText(
                "Entrée conservée : la copie reste refusée par sécurité."
            )
            restyle_label(self.status_label, "warn")
            return False
        if not replace_host_key(raw, self._host):
            self._message = "impossible de remplacer l'empreinte dans known_hosts"
            self.status_label.setText(
                "L'entrée de ~/.ssh/known_hosts n'a pas pu être remplacée."
            )
            restyle_label(self.status_label, "warn")
            return False
        self._append_log(
            "Entrée de known_hosts remplacée par la nouvelle empreinte.\n"
        )
        self._message = ""
        self.replace_button.setVisible(False)
        self.status_label.setText(
            "Entrée de ~/.ssh/known_hosts remplacée : la nouvelle empreinte "
            "est enregistrée."
        )
        restyle_label(self.status_label, "ok")
        return True

    def _on_replace_clicked(self) -> None:
        if self._worker is not None and self._worker.isRunning():
            return
        if self._probe_worker is not None and self._probe_worker.isRunning():
            return
        if not self._replace_known_host_key():
            return
        authenticated = bool((self._prescan or {}).get("authenticated"))
        self.password_edit.setEnabled(True)
        self.form_box.setVisible(not authenticated)
        if authenticated:
            self._auto_start()
        else:
            self.password_edit.setFocus()
        self.adjustSize()

    def _ask_replace_host_key(self, stored: list, scanned: list) -> bool:
        old = "\n".join(f"    {item}" for item in stored) or "    (aucune)"
        new = "\n".join(f"    {item}" for item in scanned) or "    (aucune)"
        text = (
            f"L'empreinte d'hôte de « {display_name(self._host)} » ne "
            "correspond plus à celle enregistrée dans ~/.ssh/known_hosts.\n\n"
            f"Ancienne empreinte :\n{old}\n\n"
            f"Nouvelle empreinte :\n{new}\n\n"
            "Si vous n'avez pas réinstallé ce poste ou régénéré sa clé "
            "d'hôte, refusez : c'est peut-être une attaque de l'homme du "
            "milieu.\n\n"
            "Remplacer l'entrée de ~/.ssh/known_hosts par la nouvelle "
            "empreinte ?"
        )
        box = QMessageBox(self)
        box.setWindowTitle("Empreinte d'hôte changée — vérifier la machine")
        box.setIcon(QMessageBox.Warning)
        box.setText(text)
        replace = box.addButton(
            "Remplacer l'empreinte", QMessageBox.DestructiveRole
        )
        refuse = box.addButton("Refuser", QMessageBox.RejectRole)
        box.setDefaultButton(refuse)
        box.setWindowModality(Qt.ApplicationModal)
        box.exec()
        return box.clickedButton() is replace

    def _ask_host_key(self, name: str, fingerprints: list) -> bool:
        """Premier contact : montrer l'empreinte, ne jamais l'accepter en douce.

        Le bouton dit ce qu'il fait (« Accepter l'empreinte ») : un « Oui »
        générique dans une boîte posée par-dessus un journal se lisait mal, et
        l'empreinte doit être épinglée sous TOUTES les adresses du poste (LAN
        et Tailscale), sinon un changement d'adresse redemande la confiance.

        Rend la réponse : `_start` s'en sert directement, et le worker (repli
        quand le pré-scan n'a rien scanné) reçoit la même par événement.
        """
        details = "\n".join(f"    {item}" for item in fingerprints) or "    (aucune)"
        text = (
            f"Le poste « {name} » n'est pas encore dans ~/.ssh/known_hosts.\n\n"
            f"Empreintes annoncées par la machine :\n{details}\n\n"
            "Vérifiez-les sur le poste, par exemple :\n"
            "    ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub\n\n"
            "Accepter ces empreintes pour les prochaines connexions ?"
        )
        box = QMessageBox(self)
        box.setWindowTitle("Premier contact — vérifier l'empreinte")
        box.setIcon(QMessageBox.Question)
        box.setText(text)
        accept = box.addButton("Accepter l'empreinte", QMessageBox.AcceptRole)
        refuse = box.addButton("Refuser", QMessageBox.RejectRole)
        box.setDefaultButton(refuse)
        box.setWindowModality(Qt.ApplicationModal)
        box.exec()
        answer = box.clickedButton() is accept
        worker = self._worker
        if worker is not None:
            worker.trust_answer = answer
            worker.trust_event.set()
        return answer

    def _append_log(self, text: str) -> None:
        self.log_view.insertPlainText(text)
        bar = self.log_view.verticalScrollBar()
        bar.setValue(bar.maximum())

    def _show_result(self, text: str, ok: bool) -> None:
        self.result_label.setObjectName("ok" if ok else "warn")
        self.result_label.setText(text)
        self.result_label.setVisible(True)
        self.result_label.style().unpolish(self.result_label)
        self.result_label.style().polish(self.result_label)

    def _finished(self, ok: bool, message: str) -> None:
        if self._closed:
            # Copie annulée par la fermeture : ne rien installer, ne rien
            # afficher (le poste est déjà écarté par le motif de fermeture).
            return
        self._success = ok
        self._message = message
        authenticated = bool((self._prescan or {}).get("authenticated"))
        if ok:
            self._show_result(f"Clé installée — {message}.", True)
            self.status_label.setText(
                "Clé installée, empreinte enregistrée : plus de mot de passe "
                "ni de question au prochain contact."
            )
            restyle_label(self.status_label, "ok")
            self.password_edit.setText("")
            self.form_box.setVisible(False)
            self.close_button.setDefault(True)
            self.close_button.setFocus()
            self.installed.emit()
        else:
            self._show_result(f"Échec — {message}.", False)
            self.status_label.setText(
                "Corrigez si besoin, puis Entrée pour réessayer."
            )
            restyle_label(self.status_label, "hint")
            self.password_edit.setEnabled(True)
            self.form_box.setVisible(not authenticated)
            self.password_edit.setFocus()

    def failure_text(self) -> str:
        """Dernière raison d'échec, pour l'appelant qui écarte le poste."""
        return self._message or "clé SSH non installée"

    def abort(self) -> None:
        """Annule et ferme sans demander (fermeture de la fenêtre principale)."""
        self._closed = True
        if self._probe_worker is not None and self._probe_worker.isRunning():
            self._probe_worker.wait(5000)
        self._cancel_worker()
        self.accept()

    def reject(self) -> None:
        self._closed = True
        # La croix / Échap ferment le dialogue même quand la sonde tourne : la
        # détacher évite de détruire un QThread en vol (celui-ci fait tomber le
        # processus). Sa sonde est bornée par les délais ssh.
        probe = self._probe_worker
        if probe is not None and probe.isRunning():
            if not self._probed and not self._message:
                self._message = "vérification de la clé interrompue"
            _orphan(probe)
            self._probe_worker = None
        self._cancel_worker()
        super().reject()

    def _cancel_worker(self) -> None:
        """Arrête la copie en cours et consigne l'interruption.

        Une copie interrompue n'est ni une empreinte refusée ni un mot de
        passe faux : le motif rapporté (« Postes non ajoutés ») doit le dire,
        et seulement si la copie avait vraiment commencé.
        """
        if self._worker is not None and self._worker.isRunning():
            self._worker.cancel.set()
            self._worker.trust_event.set()   # débloque l'attente d'empreinte
            if not self._worker.wait(3000):
                _orphan(self._worker)
        elif self._worker is None and not self._success:
            # Fermé avant toute tentative, sonde comprise.
            if not self._message and not self._probed:
                self._message = "vérification de la clé interrompue"
            return
        else:
            return
        if not self._success:
            self._message = (
                "ajout interrompu avant la fin de la copie"
                if self._copy_started else
                "vérification interrompue avant la copie"
            )

    def key_installed(self) -> bool:
        return self._success
