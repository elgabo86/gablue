---
id: TK-4
title: "Gablue Manager : section Noyau (paramètres activés/désactivés) dans « Matériel et système »"
status: open
labels: []
parent: null
blocked_by: []
---

## Je veux

Dans la page d'un poste (locale et distante), le panneau **« Matériel et système »** (`InfoPanel`) affiche aujourd'hui une ligne « Noyau » avec sa version. Ajouter une **section « Noyau »** qui montre l'état des paramètres noyau de Gablue, lisible d'un coup d'œil :

- une ligne par paramètre avec son **nom lisible** et son état **activé / désactivé** (point coloré ou pastille cohérente avec le reste du panneau), par exemple : protections du processeur (`mitigations`), correctif CPUID (`clearcpuid=514`), mode ERTM Bluetooth (`bluetooth.disable_ertm=1`), HDMI 2.1 AMD (`amdgpu.dcfeaturemask=0x402`), émulation CPUID fault (`cpuid_fault_emulation`) ;
- afficher aussi les **paramètres bruts** réellement posés (kargs du prochain démarrage / `/proc/cmdline` et présence du module d'émulation) pour les paramètres hors des options Gablue, ou au moins un dépliage/une infobulle qui les montre ;
- signaler clairement si l'état lu est celui du **prochain démarrage** (kargs en attente) et rappeler qu'un changement demande un redémarrage ; réutiliser les sources et helpers existants de `dialogs/kernel.py` / `local.py` (`kargs_choices`, `kargs_pending`, `cpuid_emu_active`), sans nouvelle sonde lourde (lecture hors thread GUI, rafraîchie par le bouton ↻ du panneau et à chaque passe locale comme le reste de « Matériel et système ») ;
- sur un poste distant, la même section vient de la sonde matériel existante (`remote_hardware.py`, une seule connexion SSH), pas d'une connexion supplémentaire.
- **la section « Noyau » est cliquable** (curseur main, zone entière ou lien « Configurer… » visible) et ouvre directement les **options noyau** : le dialogue « Noyau et matériel… » (`dialogs/kernel.py`, `LocalSettingsDialog` en local, `RemoteSettingsDialog` sur un poste distant), exactement comme l'entrée du menu Configuration, pré-rempli avec l'état du poste affiché.

## Fini quand

- La section apparaît dans « Matériel et système » en local et à distance, avec les mêmes libellés et états que le dialogue « Noyau et matériel ».
- Un clic sur la section « Noyau » ouvre le dialogue « Noyau et matériel » du bon poste (local ou distant), où les paramètres peuvent effectivement être modifiés.
- Les fonctions d'analyse (kargs → état activé/désactivé, kargs en attente) sont testées dans `src/gablue-manager/tests/` et la suite de tests passe.
- `src/gablue-manager/AGENTS.md` décrit la section, ses sources et sa cadence de rafraîchissement.

## Ne pas

- Ne pas modifier les paramètres directement dans le panneau (pas de cases à cocher ni d'écriture) : la section reste un affichage, mais son clic ouvre le dialogue « Noyau et matériel » où se font les changements.
- Ne pas lancer de commande root ni de `rpm-ostree kargs` supplémentaire à chaque passe de 30 s : réutiliser la lecture unique déjà prévue au ↻ / au chargement du résumé matériel.
- Ne pas dupliquer le dialogue d'options : réutiliser `LocalSettingsDialog` / `RemoteSettingsDialog` existants, jamais une seconde fenêtre.
