set -eu
uid=$1
ui=$2
ui_hash=$3
core=$4
core_hash=$5
case "$uid" in ''|0*|*[!0-9]*) exit 1 ;; esac

label=org.course-assistant.easytier-ui
parent=/Library/PrivilegedHelperTools
dest=$parent/$label
plist=/Library/LaunchDaemons/$label.plist
umask 022
[ ! -L "$parent" ]
[ "$(/usr/bin/stat -f '%u:%OLp' "$parent")" = 0:755 ]
/bin/mkdir "$dest"
installed=no
trap 'if [ "$installed" = no ]; then /bin/rm -rf "$dest"; fi' EXIT
[ ! -e "$plist" ] && [ ! -L "$plist" ]

copy_verified() {
    /usr/bin/sudo -n -u "#$uid" -- /bin/cat "$1" > "$3"
    checksum=$(/usr/bin/openssl dgst -sha256 -r "$3")
    [ "${checksum%% *}" = "$2" ]
    /bin/chmod 755 "$3"
}
copy_verified "$ui" "$ui_hash" "$dest/helper"
copy_verified "$core" "$core_hash" "$dest/easytier-core"

/bin/cat > "$dest/job.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
    <key>Label</key><string>$label</string>
    <key>ProgramArguments</key><array>
        <string>$dest/helper</string><string>--tun-service</string><string>$uid</string>
    </array>
    <key>WorkingDirectory</key><string>$dest</string>
    <key>Sockets</key><dict><key>Lease</key><dict>
        <key>SockPathName</key><string>$dest/lease</string>
        <key>SockPathOwner</key><integer>$uid</integer>
        <key>SockPathMode</key><integer>384</integer>
    </dict></dict>
</dict></plist>
PLIST
/bin/mv "$dest/job.plist" "$plist"
if ! /bin/launchctl bootstrap system "$plist"; then
    /bin/rm -f "$plist"
    exit 1
fi
installed=yes
