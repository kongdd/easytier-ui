#!/bin/sh
set -eu

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
    printf 'Usage: %s INPUT.app rustdesk-1.5.4-aarch64.dmg [OUTPUT.pkg]\n' "$0" >&2
    exit 2
fi
script_dir=$(dirname "$0")
app=$1 dmg=$2 pkg=${3:-"$script_dir/../dist/EasyTier-UI-Setup-arm64.pkg"}
case "$pkg" in *.pkg) ;; *) exit 2 ;; esac
if [ -e "$pkg" ] || [ -L "$pkg" ]; then
    printf 'Destination already exists: %s\n' "$pkg" >&2
    exit 1
fi

hash=$(/usr/bin/shasum -a 256 < "$dmg")
if [ "${hash%% *}" != efac60042299af7e924c2fb0f1139cfee94bce05bd5e073a2e7cbc423af598ab ]; then
    printf 'Unexpected RustDesk DMG checksum. Use the official 1.5.4 Apple Silicon release.\n' >&2
    exit 1
fi
/usr/bin/codesign --verify --deep --strict -R='identifier "org.course-assistant.easytier-ui"' "$app"
for name in easytier-ui easytier-core easytier-cli; do
    /usr/bin/lipo -verify_arch arm64 "$app/Contents/MacOS/$name"
done

output_dir=$(dirname "$pkg")
mkdir -p "$output_dir"
stage=$(mktemp -d "$output_dir/.easytier-installer.XXXXXX")
mount="$stage/image"
scripts="$stage/scripts"
attached=false
cleanup() {
    if "$attached"; then
        /usr/bin/hdiutil detach "$mount" -quiet || return
    fi
    rm -rf "$stage"
}
trap cleanup EXIT
mkdir "$mount" "$scripts"
/usr/bin/hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$dmg" -quiet
attached=true
/usr/bin/lipo -verify_arch arm64 "$mount/RustDesk.app/Contents/MacOS/RustDesk"
/usr/bin/ditto "$mount/RustDesk.app" "$scripts/RustDesk.app"
/usr/bin/hdiutil detach "$mount" -quiet
attached=false
/usr/bin/install -m 755 "$script_dir/macos/preinstall" "$scripts/preinstall"
version=$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$app/Contents/Info.plist")

set -- --component "$app" --install-location /Applications --scripts "$scripts" --version "$version"
if [ -n "${INSTALLER_SIGN_IDENTITY:-}" ]; then
    set -- "$@" --sign "$INSTALLER_SIGN_IDENTITY"
fi
/usr/bin/pkgbuild "$@" "$stage/EasyTier UI.pkg"
if [ -n "${INSTALLER_SIGN_IDENTITY:-}" ]; then
    /usr/sbin/pkgutil --check-signature "$stage/EasyTier UI.pkg"
fi
/bin/mv -n "$stage/EasyTier UI.pkg" "$pkg"
[ ! -e "$stage/EasyTier UI.pkg" ]
