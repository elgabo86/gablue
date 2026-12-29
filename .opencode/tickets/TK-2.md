---
id: TK-2
title: "glauncher : écran réseau (choisir un Wi-Fi et s'y connecter, ou le filaire)"
status: open
labels: []
parent: null
blocked_by: []
---

## Je veux

Dans glauncher, une interface graphique dédiée au réseau, pilotable au clavier et à la manette (clavier visuel `gpad-clavier` en session console pour la saisie du mot de passe Wi-Fi) :

- afficher l'état du réseau : interfaces **filaire** et **Wi-Fi** (connectée / déconnectée), adresse IP et nom du réseau actif ;
- **choisir le réseau filaire** (l'activer / le reconnecter) quand un câble est branché ;
- **lister les réseaux Wi-Fi** disponibles avec leur niveau de signal et leur état (sécurisé, déjà connu, connecté), avec rafraîchissement du scan ;
- **se connecter** à un réseau Wi-Fi choisi : saisie du mot de passe si nécessaire, retour d'état clair (connexion en cours, connecté, échec avec la raison), et possibilité de se déconnecter / changer de réseau.

Géré via NetworkManager (DBus ou `nmcli`, droits polkit existants), sans demander de privilèges root absurdement : l'utilisateur en session peut gérer ses connexions.

## Fini quand

- L'écran est atteignable au clavier et à la manette depuis glauncher (icône réseau / Réglages) et on en revient de la même façon.
- La logique (parsing des réseaux, états de connexion, erreurs) est couverte par des tests et `./check.sh` est vert.
- `src/glauncher/AGENTS.md` documente l'écran, les commandes utilisées et la gestion des mots de passe.

## Ne pas

- Ne pas stocker les mots de passe Wi-Fi dans la config ou le cache de glauncher : les confier à NetworkManager.
- Ne pas lancer de scan Wi-Fi en boucle permanente (coût radio) : scan à la demande / à l'ouverture de l'écran.
- Ne pas casser l'indicateur réseau existant (`src/status.rs`) ni ajouter de démon.
