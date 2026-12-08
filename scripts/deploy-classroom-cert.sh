#!/bin/sh
set -eu

if [ "$#" -ne 2 ]; then
    printf 'Usage: %s CERT_DIR SSH_TARGET\n' "$0" >&2
    exit 2
fi

install=$(cat <<'REMOTE'
set -eu
umask 077
cd "$HOME/.local/share/easytier-classroom/ingress"
exec 9>.cert.lock
flock 9

next=$(mktemp -d tls.XXXXXX)
trap 'rm -rf -- "$next"' EXIT
set -a
. ./caddy.env
set +a

tar -xf - -C "$next" fullchain.pem privkey.pem
chmod 600 "$next/privkey.pem"
openssl verify -purpose sslserver -verify_hostname "$CLASSROOM_HOST" \
    -untrusted "$next/fullchain.pem" "$next/fullchain.pem"
CLASSROOM_TLS_CERT="$PWD/$next/fullchain.pem" CLASSROOM_TLS_KEY="$PWD/$next/privkey.pem" \
    ../bin/caddy validate --config Caddyfile --adapter caddyfile

old=$(readlink tls || true)
ln -s "$next" "$next/link"
mv -Tf "$next/link" tls
if ! systemctl --user restart easytier-classroom-https; then
    if [ -n "$old" ]; then
        ln -s "$old" "$next/link"
        mv -Tf "$next/link" tls
        systemctl --user restart easytier-classroom-https || true
    else
        rm -f tls
    fi
    exit 1
fi
trap - EXIT
if printf '%s\n' "$old" | grep -Eq '^tls\.[a-zA-Z0-9]{6}$'; then
    rm -rf -- "$old"
fi
REMOTE
)

tar -cf - -C "$1" fullchain.pem privkey.pem |
    ssh -F /dev/null -o BatchMode=yes -o StrictHostKeyChecking=yes -- "$2" "$install"
