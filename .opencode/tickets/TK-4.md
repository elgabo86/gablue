---
id: TK-4
title: "Gablue Manager : section Noyau (paramètres activés/désactivés) dans « Matériel et système »"
status: closed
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

## Rapport

Ajout de la section « Noyau » dans `InfoPanel` (« Matériel et système », local et distant), cliquable et ouvrant le dialogue « Noyau et matériel » du bon poste.

- **Analyse pure** : `local.kernel_state(kargs, emu_active, current, module_loaded)` réutilise `kargs_pending`, `cpuid_emu_active`, `kargs_choices`, `kargs_pending_change`, `kernel_cmdline`, `loaded_modules`. Une ligne par option Gablue (protections, correctif CPUID, ERTM Bluetooth, HDMI 2.1 AMD, émulation CPUID fault) avec point vert/gris et état activé/désactivé ; kargs bruts du prochain démarrage, kargs en cours et présence du module `cpuid_fault_emulation` ; note « prochain démarrage » et passage en orange « Redémarrage requis » si les kargs diffèrent de `/proc/cmdline` ou si l'émulation configurée diffère du module chargé. Libellés/états/conseils mutualisés dans `local.py` (`KERNEL_CHOICE_*`) et réutilisés par `dialogs/kernel.py` (aucune duplication).
- **Sources sans sonde supplémentaire** : en local, `HardwareWorker` lit les kargs hors thread GUI au démarrage et sur ↻ ; la passe locale de 30 s réapplique l'état en cache via `InfoPanel.set_kernel` (aucun `rpm-ostree kargs` de plus). À distance, `HARDWARE_SCRIPT` ramène `::gablue:cmdline`, `::gablue:kargs` (repli `/proc/cmdline`) et `::gablue:cpuid_emu` dans la même connexion SSH ; `parse_hardware` pose `kernel_state`, retiré des valeurs de grille par `_fill_info_pane`.
- **Interaction** : cadre cliquable (`ClickFrame`, curseur main, lien « Configurer… ») → `open_settings` (local, `LocalSettingsDialog`) ou `open_remote_settings(host_id)` (distant, `RemoteSettingsDialog`) ; dépliage « Paramètres bruts » + infobulle ; affichage sans écriture ni case à cocher.
- **Tests** : `test_kernel_state_rows_et_etats` et `test_kernel_state_section_distante` dans `tests/test_pure.py` ; 244 tests manager OK. Vérification hors écran de `InfoPanel` (5 lignes, clic cadre, dépliage brut, état identique non reconstruit) et du dialogue local OK.
- `src/gablue-manager/AGENTS.md` mis à jour (section, sources, cadence, tests, constantes partagées).

```
test updates::tests::etape_compte_en_n_moins_un ... ok
test updates::tests::lignes_ignorees ... ok
test updates::tests::pourcentage_borne ... ok
test watch::tests::un_dossier_qui_apparait_ou_change_d_inode_est_signale ... ok
test library::tests::parcours_recursif_et_index ... ok
test kwin::tests::game_pids_contient_le_processus_courant ... ok
test kwin::tests::game_pids_ne_prend_pas_toute_la_session ... ok
test kwin::tests::descendants_d_un_processus_reel ... ok
test thumbs::tests::pas_d_agrandissement ... ok
test sparkles::tests::les_particules_restent_dans_le_cadre ... ok
test copy::tests::copie_ecrit_le_fichier_et_supprime_le_part ... ok
test gallery::tests::copie_avec_logo_d_un_jpeg_nomme_png ... ok
test thumbs::tests::reduit_et_cache ... ok
test thumbs::tests::refaite_si_la_cover_change ... ok
test covers::tests::une_image_perso_remplit_le_format_du_type ... ok
test music::tests::une_position_indisponible_ne_bloque_pas ... ok
test covers::tests::normalisation_allege_et_respecte_le_format ... ok

test result: ok. 181 passed; 0 failed; 9 ignored; 0 measured; 0 filtered out; finished in 0.82s

OK
```

Suite Gablue Manager : `Ran 244 tests in 0.068s — OK`.
