#!/bin/sh
set -eu

if [ "$#" -ne 4 ]; then
    printf 'Usage: %s UI_BINARY CORE_BINARY CLI_BINARY OUTPUT.app\n' "$0" >&2
    exit 2
fi
: "${SIGN_IDENTITY:?Set SIGN_IDENTITY to the selected code-signing fingerprint}"
ui=$1 core=$2 cli=$3 app=$4
case "$app" in *.app) ;; *) exit 2 ;; esac
if [ -e "$app" ] || [ -L "$app" ]; then
    printf 'Destination already exists: %s\n' "$app" >&2
    exit 1
fi
/usr/bin/security find-identity -v -p codesigning |
    awk -v id="$SIGN_IDENTITY" 'length(id)==40 && $2==id {ok=1} END {exit !ok}'

icon="$(dirname "$0")/../assets/icon.svg"
stage=$(mktemp -d "$(dirname "$app")/.easytier-ui.XXXXXX")
trap 'rm -rf "$stage"' EXIT
bundle="$stage/EasyTier UI.app"
bin="$bundle/Contents/MacOS"
resources="$bundle/Contents/Resources"
iconset="$stage/AppIcon.iconset"

write_icon() {
    mkdir -p "$iconset" "$resources"
    for size in 16 32 128 256 512; do
        pixels=$((size * 2))
        /usr/bin/sips -s format png -z "$size" "$size" "$icon" \
            --out "$iconset/icon_${size}x${size}.png" >/dev/null
        /usr/bin/sips -s format png -z "$pixels" "$pixels" "$icon" \
            --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
    done
    /usr/bin/iconutil -c icns "$iconset" -o "$resources/AppIcon.icns"
}

mkdir -p "$bin"
/usr/bin/install -m 755 "$ui" "$bin/easytier-ui"
/usr/bin/install -m 755 "$core" "$bin/easytier-core"
/usr/bin/install -m 755 "$cli" "$bin/easytier-cli"
write_icon
if [ -n "${LOCAL_PROFILE:-}" ]; then
    /usr/bin/install -m 600 "$LOCAL_PROFILE" "$resources/network.toml"
fi
if [ -n "${CLASSROOM_API_FILE:-}" ]; then
    /usr/bin/install -m 644 "$CLASSROOM_API_FILE" "$resources/classroom-api.txt"
fi
cat > "$bundle/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "https://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
    <key>CFBundleIdentifier</key><string>org.course-assistant.easytier-ui</string>
    <key>CFBundleExecutable</key><string>easytier-ui</string>
    <key>CFBundleName</key><string>EasyTier UI</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>0.1.0</string>
    <key>CFBundleVersion</key><string>1</string>
    <key>CFBundleIconFile</key><string>AppIcon.icns</string>
</dict></plist>
PLIST

sign() {
    /usr/bin/codesign --force --options runtime --timestamp=none --sign "$SIGN_IDENTITY" "$@"
}
for name in easytier-core easytier-cli; do
    sign --identifier "org.course-assistant.easytier-ui.$name" "$bin/$name"
done
sign "$bundle"
/usr/bin/codesign --verify --deep --strict "$bundle"
/bin/mv "$bundle" "$app"
