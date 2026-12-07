#!/bin/sh
set -eu

preinstall="$(dirname "$0")/../scripts/macos/preinstall"
target=$(mktemp -d)
trap 'rm -rf "$target"' EXIT
app="$target/Applications/RustDesk.app"
mkdir -p "$app/Contents/MacOS"
printf 'existing\n' > "$app/Contents/MacOS/RustDesk"
chmod +x "$app/Contents/MacOS/RustDesk"
sh "$preinstall" '' '' "$target"
[ "$(cat "$app/Contents/MacOS/RustDesk")" = existing ]

rm "$app/Contents/MacOS/RustDesk"
if sh "$preinstall" '' '' "$target" 2>/dev/null; then
    printf 'An incomplete existing installation must not be overwritten.\n' >&2
    exit 1
fi
[ -d "$app" ]
rmdir "$app/Contents/MacOS" "$app/Contents" "$app"
ln -s "$target/missing" "$app"
if sh "$preinstall" '' '' "$target" 2>/dev/null; then
    printf 'A dangling RustDesk path must not be overwritten.\n' >&2
    exit 1
fi
[ -L "$app" ]
rm "$app"
if sh "$preinstall" '' '' "$target" 2>/dev/null; then
    printf 'The installer must stop without a verified RustDesk bundle.\n' >&2
    exit 1
fi
[ ! -e "$app" ]
