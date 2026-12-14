#!/bin/sh
# Fetch the pinned upstream Dufs release for this architecture, verify both the
# tarball and extracted binary SHA-256, and install it root-owned.
set -eu

VERSION=0.47.0
DEST="${1:-/usr/bin/dufs}"

if [ "$(id -u)" -ne 0 ]; then
    echo "fetch.sh: run as root (installs root-owned Dufs at $DEST)" >&2
    exit 1
fi

case "$(uname -m)" in
    x86_64)
        ASSET="dufs-v${VERSION}-x86_64-unknown-linux-musl.tar.gz"
        TAR_SHA256="c715c44b195f6133ca0f47e6fdc8d6015ec64b7fd9ac8e1c578ca23a92206aa4"
        BIN_SHA256="25d56e3feecf14face7b3216abcfafdf327800177a74b1e47e3e4e06df1483d7"
        ;;
    aarch64|arm64)
        ASSET="dufs-v${VERSION}-aarch64-unknown-linux-musl.tar.gz"
        TAR_SHA256="faf1c961ad47c5d636b14956b6279e1278453517cd5d3c274d21d522b495800a"
        BIN_SHA256="c9b6d24f7c81e73813b80c38ece3d8d2d13383bf353ecbf7811582f061716f5a"
        ;;
    *)
        echo "fetch.sh: unsupported architecture $(uname -m); pin a Dufs release for it in fetch.sh" >&2
        exit 1
        ;;
esac

URL="https://github.com/sigoden/dufs/releases/download/v${VERSION}/${ASSET}"
tmpdir="$(mktemp -d "${TMPDIR:-/tmp}/r3panel-dufs.XXXXXX")"
trap 'rm -rf "$tmpdir"' EXIT INT TERM
archive="$tmpdir/$ASSET"

if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$URL" -o "$archive"
elif command -v wget >/dev/null 2>&1; then
    wget -qO "$archive" "$URL"
else
    echo "fetch.sh: curl or wget is required" >&2
    exit 1
fi

printf '%s  %s\n' "$TAR_SHA256" "$archive" | sha256sum -c - >/dev/null
tar -xzf "$archive" -C "$tmpdir" dufs
if [ ! -f "$tmpdir/dufs" ] || [ -L "$tmpdir/dufs" ]; then
    echo "fetch.sh: archive did not contain a regular dufs binary" >&2
    exit 1
fi
printf '%s  %s\n' "$BIN_SHA256" "$tmpdir/dufs" | sha256sum -c - >/dev/null

install -d -m 0755 "$(dirname "$DEST")"
install -m 0755 "$tmpdir/dufs" "$DEST"
printf 'installed Dufs %s at %s\n' "$VERSION" "$DEST"
