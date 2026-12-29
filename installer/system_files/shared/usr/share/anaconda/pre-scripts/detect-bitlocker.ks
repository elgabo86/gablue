%pre --erroronfail --log=/tmp/anaconda_custom_logs/detect_bitlocker.log
# Détection d'une partition Windows BitLocker : Anaconda peut se bloquer ou
# échouer dessus (partition illisible). On prévient AVANT le partitionnement et
# on laisse l'utilisateur annuler proprement.
# Aligné Bazzite d784bf73 (12/2026) : yad borné à 10 s avec 3 tentatives puis
# poursuite — avant, un dialogue qui ne répondait pas bouclait indéfiniment.
DOCS_QR=/tmp/detect_bitlocker_qr.png
IS_BITLOCKER=$(lsblk -o FSTYPE --json | jq '.blockdevices | map(select(.fstype == "BitLocker")) | . != []')
{ WARNING_MSG="$(</dev/stdin)"; } << 'WARNINGEOF'
<span size="x-large">Partition Windows BitLocker détectée</span>

L'installation peut être interrompue par cette partition.
Dans ce cas, faites <b>une</b> des actions suivantes :
    a) Débrancher le disque concerné.
    b) Désactiver BitLocker dans Windows.
    c) Supprimer la partition avec GNOME Disks.

Voulez-vous continuer ?
WARNINGEOF

if [[ $IS_BITLOCKER =~ true ]]; then
    qrencode -o $DOCS_QR "https://www.wikihow.com/Turn-Off-BitLocker"
    _EXITLOCK=1
    _RETCODE=0
    _DIALOG_ATTEMPTS=0
    while [[ $_EXITLOCK -ne 0 ]]; do
        _DIALOG_ATTEMPTS=$((_DIALOG_ATTEMPTS + 1))
        if run0 --user=liveuser yad \
            --on-top --center --skip-taskbar \
            --timeout=10 \
            --image=$DOCS_QR \
            --text="$WARNING_MSG" \
            --button="Oui, continuer":0 --button="Annuler l'installation":10; then
            _RETCODE=0
        else
            _RETCODE=$?
        fi
        case $_RETCODE in
            0) _EXITLOCK=0 ;;
            10) _EXITLOCK=0; pkill liveinst; exit 0 ;;
            *)
                if [[ $_DIALOG_ATTEMPTS -ge 3 ]]; then
                    echo "Dialogue BitLocker en échec après $_DIALOG_ATTEMPTS tentatives (code $_RETCODE) ; poursuite de l'installation." >&2
                    _EXITLOCK=0
                else
                    sleep 2
                fi
                ;;
        esac
    done
fi
%end
