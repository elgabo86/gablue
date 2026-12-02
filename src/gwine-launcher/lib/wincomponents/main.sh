#!/bin/bash

################################################################################
# main.sh - Installation de tous les composants Windows
################################################################################

install_all_wincomponents() {
    echo "Installation des composants Windows..."

    WINCOMPONENTS_FAILED=()
    
    if [ "${OFFLINE_MODE:-false}" = "true" ]; then
        if ! check_wincomponents_cache; then
            echo "Erreur: Mode offline activé mais certains composants sont manquants"
            echo "Lancez 'gwine --init' sans l'option --offline pour télécharger les composants"
            return 1
        fi
    fi
    
    install_corefonts
    
    install_vcrun 2010 both
    install_vcrun 2012 both
    install_vcrun 2013 both
    install_vcrun 2022 both
    
    install_dotnet 6 both
    install_dotnet 7 both
    install_dotnet 8 both
    
    install_d3dx9
    
    install_d3dcompiler 42
    install_d3dcompiler 43
    install_d3dcompiler_47
    
    install_xact

    if [ "$WINEARCH" = "win64" ]; then
        install_xact_x64
    fi
    
    install_msls31
    
    install_vb6run
    
    install_vcrun6
    
    install_openal
    
    install_physx
    
    install_wmp9
    
    # Le préfixe doit finir sur la version de Windows PAR DÉFAUT : une valeur de
    # compatibilité laissée en global (winxp…) fait croire à chaque jeu qu'il
    # tourne sur un vieux Windows (UE5 : « This OS does not support a required
    # feature »). Les installateurs n'écrivent plus cette clé (AppDefaults),
    # ceci répare les préfixes déjà cassés.
    reset_stray_winver || true
    
    echo "✓ Installation des composants Windows terminée"

    # .NET installe SA copie du runtime VC++ (clés Runtimes plus anciennes —
    # 14.42 constatée sur un préfixe neuf, 29/11/2026) : on ré-enregistre le 14.x
    # APRÈS tout le reste, sinon un jeu UE5 réclame encore le redistribuable
    # (il compare Major/Minor/Bld). Le code retour du redist est IGNORÉ : quand
    # il est déjà installé il sort 1 (« rien à faire »), ce qui est le cas
    # nominal ici ; seule la version enregistrée fait foi.
    local _bits _ver _try
    for _bits in x86 x64; do
        [ "$_bits" = "x64" ] && [ "$WINEARCH" != "win64" ] && continue
        _vcrun_register 2022 "$_bits" "$(component_cache_file "vcrun2022_$_bits")" \
            >/dev/null 2>&1 || true
        _ver=""
        # Wine n'écrit son registre qu'à l'extinction de ses clients : la 1re
        # lecture peut retomber sur l'ancien fichier. La 2e (qui suit une
        # extinction) le voit — deux essais bornés, aucun sleep.
        for _try in 1 2; do
            _ver=$(_vcrun_registered_version "$_bits")
            [ -n "$_ver" ] && break
        done
        if [ -n "$_ver" ]; then
            echo "  ✓ VC++ 2022 $_bits enregistré : $_ver"
        else
            echo "  ⚠ VC++ 2022 $_bits : aucune clé de détection (un jeu UE5 redemandera le redist)"
        fi
    done

    # Un échec ne bloque pas l'init (un préfixe utilisable vaut mieux qu'un
    # rollback), mais il doit être visible : les jeux qui dépendent de la DLL
    # manquante sortiront sinon avec une erreur incompréhensible côté jeu.
    if [ ${#WINCOMPONENTS_FAILED[@]} -gt 0 ]; then
        echo ""
        echo "⚠ Composants Windows incomplets : ${WINCOMPONENTS_FAILED[*]}"
        echo "  Voir les lignes ✗ ci-dessus ; les jeux qui en dépendent échoueront."
    fi
    return 0
}
