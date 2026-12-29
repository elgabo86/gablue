%post --erroronfail --log=/tmp/anaconda_custom_logs/set-user-home.log
# Le home de l'utilisateur créé doit être /var/home/<user>, pas /home/<user>
# (chemin symlink). Aligné Bazzite 37834e01 (12/2026) ; TODO à retirer quand
# la version d'Anaconda corrigée (40.22.3.59) sera dans l'image Fedora.
set -eu

users=$(awk -F: '$3 == 1000 { print $1 }' /etc/passwd)
if [ -z "$users" ]; then
    echo "Aucun utilisateur local avec UID 1000 ; home inchangé."
else
    while IFS= read -r user; do
        usermod --home "/var/home/$user" "$user"
    done <<EOF
$users
EOF
fi
%end
