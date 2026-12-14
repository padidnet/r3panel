#!/bin/sh
# Fetch the pinned upstream Adminer release, verify its SHA-256, and install it
# root-owned beside the r3panel wrapper. Run as root in deployment.
set -eu

VERSION=6.3.2
URL="https://github.com/vrana/adminer/releases/download/v${VERSION}/adminer-${VERSION}.php"
SHA256="ce483970a327d069b1e07e979b1e5fe201f5ba831a6f133b16edb8e404fc8ee3"
DEST="${1:-/usr/share/r3panel/adminer.php}"

if [ "$(id -u)" -ne 0 ]; then
    echo "fetch.sh: run as root (installs root-owned Adminer at $DEST)" >&2
    exit 1
fi

tmp="$(mktemp "${TMPDIR:-/tmp}/r3panel-adminer.XXXXXX")"
trap 'rm -f "$tmp"' EXIT INT TERM

if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$URL" -o "$tmp"
elif command -v wget >/dev/null 2>&1; then
    wget -qO "$tmp" "$URL"
else
    echo "fetch.sh: curl or wget is required" >&2
    exit 1
fi

printf '%s  %s\n' "$SHA256" "$tmp" | sha256sum -c - >/dev/null

install -d -m 0755 "$(dirname "$DEST")"
install -m 0644 "$tmp" "$DEST"
printf 'installed Adminer %s at %s\n' "$VERSION" "$DEST"
