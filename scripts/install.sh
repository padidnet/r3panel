#!/bin/sh
# r3panel POSIX installer.
#
# Installs r3panel, embedded units/configuration/Adminer wrapper, the latest
# upstream Dufs/Adminer releases with GitHub release digest verification, a
# self-signed HTTPS panel endpoint on :8443, and records everything it creates in
# /etc/r3panel/install-manifest for scripts/uninstall.sh.
#
# Usage: ./scripts/install.sh [--bin-dir DIR] [--no-packages]
#                     [--cert FILE --key FILE] [--tls-port PORT] [--help]
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
CONFIG_PATH=/etc/r3panel/r3panel.conf
MANIFEST=/etc/r3panel/install-manifest
BIN_DIR=
WEB_DIR=
NO_PACKAGES=0
CERT_SRC=
KEY_SRC=
TLS_PORT=443
DL_TMP=
SSHD_BACKUP=

usage() {
    cat <<'USAGE'
r3panel installer

Options:
  --bin-dir DIR     directory containing r3panel and r3panel-helper binaries
  --web-dir DIR     built static WebUI directory (default: web/ next to scripts)
  --no-packages     skip apt-get dependency installation (host stack already present)
  --cert FILE       install an operator TLS certificate (requires --key)
  --key FILE        install an operator TLS private key (requires --cert)
  --tls-port PORT   port for generated per-domain HTTPS server blocks (default 443)
  --help, -h        show this help

Defaults: installs required apt packages, resolves and downloads the latest
Adminer and Dufs releases with verified GitHub release asset digests, writes
all embedded configs and units, and serves the panel over HTTPS on :8443 with a self-signed certificate when
--cert/--key are not supplied.
USAGE
}

fail() {
    echo "r3panel install: $*" >&2
    exit 1
}

stage() {
    echo "== r3panel install: $*" >&2
}

cleanup() {
    if [ -n "$DL_TMP" ] && [ -d "$DL_TMP" ]; then
        rm -rf "$DL_TMP"
    fi
    if [ -n "$SSHD_BACKUP" ] && [ -f "$SSHD_BACKUP" ]; then
        rm -f "$SSHD_BACKUP"
    fi
}
trap cleanup 0 1 2 3 15

while [ "$#" -gt 0 ]; do
    case "$1" in
        --no-packages) NO_PACKAGES=1 ;;
        --bin-dir)
            [ "$#" -ge 2 ] || fail "--bin-dir needs a directory"
            BIN_DIR=$2
            shift
            ;;
        --web-dir)
            [ "$#" -ge 2 ] || fail "--web-dir needs a directory"
            WEB_DIR=$2
            shift
            ;;
        --cert)
            [ "$#" -ge 2 ] || fail "--cert needs a file"
            CERT_SRC=$2
            shift
            ;;
        --key)
            [ "$#" -ge 2 ] || fail "--key needs a file"
            KEY_SRC=$2
            shift
            ;;
        --tls-port)
            [ "$#" -ge 2 ] || fail "--tls-port needs a port"
            TLS_PORT=$2
            shift
            ;;
        --help|-h) usage; exit 0 ;;
        *) usage >&2; fail "unknown option $1" ;;
    esac
    shift
done

[ "$(id -u)" -eq 0 ] || fail "run as root"
case "$TLS_PORT" in
    ''|*[!0-9]*) fail "--tls-port must be between 1 and 65535" ;;
esac
[ "$TLS_PORT" -ge 1 ] && [ "$TLS_PORT" -le 65535 ] || fail "--tls-port must be between 1 and 65535"

if [ -n "$CERT_SRC" ] || [ -n "$KEY_SRC" ]; then
    [ -n "$CERT_SRC" ] && [ -n "$KEY_SRC" ] || fail "--cert and --key must be supplied together"
    [ -f "$CERT_SRC" ] || fail "certificate $CERT_SRC does not exist"
    [ -f "$KEY_SRC" ] || fail "private key $KEY_SRC does not exist"
fi

# Manifest is root-owned 0600 outside panel-writable state directories, so the
# unprivileged panel user cannot influence uninstall paths.
ETC_EXISTED=1
if [ ! -d /etc/r3panel ]; then
    install -d -m 0751 /etc/r3panel
    ETC_EXISTED=0
fi
if [ ! -f "$MANIFEST" ]; then
    : > "$MANIFEST"
    chown root:root "$MANIFEST"
    chmod 0600 "$MANIFEST"
fi

record_line() {
    line=$1
    if ! grep -qxF "$line" "$MANIFEST" 2>/dev/null; then
        printf '%s\n' "$line" >> "$MANIFEST"
    fi
}
record() {
    record_line "$1|$2"
}
if [ "$ETC_EXISTED" -eq 0 ]; then
    record dir /etc/r3panel
fi
record version 1

write_file() {
    path=$1
    mode=$2
    owner=$3
    mkdir -p "$(dirname "$path")"
    cat > "$path"
    chmod "$mode" "$path"
    if [ -n "$owner" ]; then
        chown "$owner" "$path"
    fi
    record file "$path"
}

# Generated nginx maps/TLS state are owned by the root helper at runtime. On an
# existing installation a re-run of the installer must keep those live routing
# files intact so the graceful nginx reload never routes live tenants to the
# empty default map. Only seed them when missing or empty (fresh install).
write_generated_default() {
    path=$1
    if [ -f "$path" ] && [ ! -L "$path" ] && [ -s "$path" ]; then
        record file "$path"
        return 0
    fi
    write_file "$path" 0644 root:root
}

ensure_dir() {
    path=$1
    mode=$2
    owner=$3
    kind=${4:-dir}
    if [ ! -d "$path" ]; then
        install -d -m "$mode" "$path"
        record "$kind" "$path"
    fi
    if [ -n "$owner" ]; then
        chown "$owner" "$path"
    fi
    chmod "$mode" "$path"
}

install_packages() {
    [ "$NO_PACKAGES" -eq 1 ] && return 0
    command -v apt-get >/dev/null 2>&1 || fail "apt-get is required unless --no-packages is used"
    packages="nginx mariadb-server cron openssh-server curl wget tar unzip openssl ca-certificates bind9-dnsutils acl composer"
    DEBIAN_FRONTEND=noninteractive apt-get update
    desired_versions=${R3PANEL_PHP_VERSIONS:-"8.2 8.3 8.4 8.5"}
    php_packages=
    extension_packages=
    for version in $desired_versions; do
        if apt-cache show "php${version}-fpm" >/dev/null 2>&1; then
            php_packages="$php_packages php${version}-fpm php${version}-cli php${version}-mysql"
            for extension in bcmath curl exif fileinfo gd imagick intl mbstring mysqli opcache pdo-mysql pdo-sqlite redis soap sockets xml zip; do
                if apt-cache show "php${version}-${extension}" >/dev/null 2>&1; then
                    extension_packages="$extension_packages php${version}-${extension}"
                fi
            done
        fi
    done
    if [ -z "$php_packages" ]; then
        php_packages="php-fpm php-cli php-mysql"
    fi
    newly_installed=
    for pkg in $packages $php_packages; do
        if ! dpkg-query -W -f='${Status}' "$pkg" 2>/dev/null | grep -q 'install ok installed'; then
            newly_installed="$newly_installed $pkg"
        fi
    done
    # shellcheck disable=SC2086
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends $packages $php_packages
    for pkg in $newly_installed; do
        record package "$pkg"
    done
    for pkg in $extension_packages; do
        if ! dpkg-query -W -f='${Status}' "$pkg" 2>/dev/null | grep -q 'install ok installed'; then
            DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends "$pkg" || true
            record package "$pkg"
        fi
    done
}

stage "checking host tools and packages"
install_packages
stage "installing system account and embedded assets"

for cmd in install systemctl useradd groupadd usermod getent sha256sum tar openssl; do
    command -v "$cmd" >/dev/null 2>&1 || fail "required command $cmd is missing"
done
if ! command -v curl >/dev/null 2>&1 && ! command -v wget >/dev/null 2>&1; then
    fail "curl or wget is required for upstream downloads"
fi

if [ -z "$BIN_DIR" ]; then
    for candidate in "$SCRIPT_DIR" "$SCRIPT_DIR/.." "$SCRIPT_DIR/../target/release" "$SCRIPT_DIR/../target/debug"; do
        if [ -x "$candidate/r3panel" ] && [ -x "$candidate/r3panel-helper" ]; then
            BIN_DIR=$candidate
            break
        fi
    done
fi
[ -n "$BIN_DIR" ] || fail "r3panel binaries not found; pass --bin-dir"
[ -x "$BIN_DIR/r3panel" ] || fail "$BIN_DIR/r3panel is not executable"
[ -x "$BIN_DIR/r3panel-helper" ] || fail "$BIN_DIR/r3panel-helper is not executable"

if [ -z "$WEB_DIR" ]; then
    for candidate in "$SCRIPT_DIR/../web" "$SCRIPT_DIR/../web/dist" "$SCRIPT_DIR/web" "$SCRIPT_DIR/web/dist"; do
        if [ -f "$candidate/index.html" ] && [ -d "$candidate/assets" ]; then
            WEB_DIR=$candidate
            break
        fi
    done
fi
[ -n "$WEB_DIR" ] || fail "r3panel WebUI assets not found; pass --web-dir (run 'npm run build' in web/, or use the release package)"
[ -d "$WEB_DIR" ] || fail "$WEB_DIR is not a directory"
[ -f "$WEB_DIR/index.html" ] || fail "$WEB_DIR/index.html is missing; build the WebUI first"
[ -d "$WEB_DIR/assets" ] || fail "$WEB_DIR/assets is missing; build the WebUI first"
WEB_DIR=$(CDPATH= cd -- "$WEB_DIR" && pwd)
if find "$WEB_DIR" -type l | grep -q .; then
    fail "WebUI assets must not contain symlinks"
fi
[ -f "$SCRIPT_DIR/update.sh" ] || fail "updater script $SCRIPT_DIR/update.sh is missing"
[ -f "$SCRIPT_DIR/release-key.pub.pem" ] || fail "release public key $SCRIPT_DIR/release-key.pub.pem is missing"

# System account and shared web group.
if ! getent group r3panel-web >/dev/null 2>&1; then
    groupadd --system r3panel-web
    record group r3panel-web
fi
if ! getent group r3panel-sftp >/dev/null 2>&1; then
    groupadd --system r3panel-sftp
    record group r3panel-sftp
fi
if ! getent group r3panel-ssh >/dev/null 2>&1; then
    groupadd --system r3panel-ssh
    record group r3panel-ssh
fi
if ! id r3panel >/dev/null 2>&1; then
    useradd --system --no-create-home --home-dir /nonexistent \
        --shell /usr/sbin/nologin --gid r3panel-web r3panel
    record user r3panel
fi
for webuser in www-data nginx; do
    if id "$webuser" >/dev/null 2>&1; then
        usermod -aG r3panel-web "$webuser"
    fi
done

# Directories and modes.
if [ ! -d /home ]; then
    install -d -m 0711 /home
    record dir /home
fi
chmod 0711 /home
chown root:root /home
if [ ! -d /etc/r3panel ]; then
    install -d -m 0751 /etc/r3panel
    record dir /etc/r3panel
fi
chmod 0751 /etc/r3panel
ensure_dir /etc/r3panel/ssh 0711 root:root dir
ensure_dir /etc/r3panel/ssh/authorized_keys 0711 root:root dir
ensure_dir /etc/r3panel/php 0711 root:root dir
ensure_dir /etc/r3panel/tls 0700 root:root dir
ensure_dir /etc/r3panel/tls/domains 0700 root:root dir
ensure_dir /etc/nginx/r3panel 0755 root:root dir
ensure_dir /etc/nginx/r3panel/generated 0755 root:root dir
ensure_dir /usr/share/r3panel 0755 root:root dir
ensure_dir /usr/local/sbin 0755 root:root dir
ensure_dir /var/lib/r3panel 0750 r3panel:r3panel-web dir
chown r3panel:r3panel-web /var/lib/r3panel
record_line "data_dir|/var/lib/r3panel"
if [ ! -d /var/backups ]; then
    install -d -m 0755 /var/backups
    record dir /var/backups
fi
ensure_dir /var/backups/r3panel 0700 root:root dir
chown root:root /var/backups/r3panel
record_line "data_dir|/var/backups/r3panel"
ensure_dir /var/backups/r3panel/work 0700 root:root dir
chown root:root /var/backups/r3panel/work
ensure_dir /var/lib/r3panel-verified 0700 root:root dir
chown root:root /var/lib/r3panel-verified
record_line "data_dir|/var/lib/r3panel-verified"
ensure_dir /var/lib/r3panel-acme 0700 root:root dir
chown root:root /var/lib/r3panel-acme
record_line "data_dir|/var/lib/r3panel-acme"
ensure_dir /var/lib/r3panel-acme-www 0755 root:root dir
chown root:root /var/lib/r3panel-acme-www
record_line "data_dir|/var/lib/r3panel-acme-www"
ensure_dir /var/log/r3panel/apps 0711 root:root dir
chown root:root /var/log/r3panel/apps
record_line "data_dir|/var/log/r3panel/apps"
ensure_dir /run/r3panel 0751 r3panel:r3panel-web dir
ensure_dir /run/r3panel/queue 0700 r3panel:r3panel-web dir
ensure_dir /run/r3panel/cron-submit 1733 root:root dir
ensure_dir /run/php 0755 root:root dir
ensure_dir /run/netns 0755 root:root dir
if [ ! -d /usr/local/libexec ]; then
    install -d -m 0755 /usr/local/libexec
    record dir /usr/local/libexec
fi

# Stop existing panel units before replacing binaries/config/state so a
# queued helper or timer cannot race the upgrade mid-write.
stage "stopping existing r3panel units"
if command -v systemctl >/dev/null 2>&1; then
    systemctl stop r3panel-queue.path r3panel-helper.timer r3panel-cron.path \
        r3panel-helper.service r3panel.service r3panel-helper-boot.service \
        >/dev/null 2>&1 || true
fi

# Binaries and the pinned release trust anchor for r3panel-update.
stage "downloading latest upstream assets"
DL_TMP=$(mktemp -d "${TMPDIR:-/tmp}/r3panel-install.XXXXXX")
install -m 0755 "$BIN_DIR/r3panel" /usr/local/bin/r3panel
record file /usr/local/bin/r3panel
install -m 0755 "$BIN_DIR/r3panel-helper" /usr/local/libexec/r3panel-helper
record file /usr/local/libexec/r3panel-helper
install -m 0755 "$SCRIPT_DIR/update.sh" /usr/local/sbin/r3panel-update
record file /usr/local/sbin/r3panel-update
[ -f "$SCRIPT_DIR/acme-deploy.sh" ] || fail "ACME deploy hook $SCRIPT_DIR/acme-deploy.sh is missing"
install -m 0755 "$SCRIPT_DIR/acme-deploy.sh" /usr/local/sbin/r3panel-acme-deploy
record file /usr/local/sbin/r3panel-acme-deploy
[ -f "$SCRIPT_DIR/adminer-wrapper.php" ] && [ ! -L "$SCRIPT_DIR/adminer-wrapper.php" ] \
    || fail "Adminer wrapper $SCRIPT_DIR/adminer-wrapper.php is missing"
install -m 0644 -o root -g root "$SCRIPT_DIR/release-key.pub.pem" /etc/r3panel/release-key.pub.pem
record file /etc/r3panel/release-key.pub.pem

# Latest upstream downloads: Dufs and Adminer, resolved from GitHub Releases.
github_token_for() {
    [ -n "${GITHUB_TOKEN:-}" ] || return 0
    case "$1" in
        https://api.github.com/*|https://github.com/*) printf '%s' "$GITHUB_TOKEN" ;;
    esac
}
download() {
    url=$1
    dest=$2
    token=$(github_token_for "$url")
    if command -v curl >/dev/null 2>&1; then
        if [ -n "$token" ]; then
            curl -fsSL --retry 3 --retry-delay 1 -H 'User-Agent: r3panel-installer' -H "Authorization: Bearer $token" "$url" -o "$dest"
        else
            curl -fsSL --retry 3 --retry-delay 1 -H 'User-Agent: r3panel-installer' "$url" -o "$dest"
        fi
    else
        if [ -n "$token" ]; then
            wget -qO "$dest" --header='User-Agent: r3panel-installer' --header="Authorization: Bearer $token" "$url"
        else
            wget -qO "$dest" --header='User-Agent: r3panel-installer' "$url"
        fi
    fi
}
verify_sha() {
    expected=$1
    file=$2
    actual=$(sha256sum "$file" | awk '{print $1}')
    [ "$actual" = "$expected" ] || fail "SHA-256 mismatch for $file"
}
release_tag() {
    tr -d '[:space:]' < "$1" | sed -n 's/.*"tag_name":"\([^"]*\)".*/\1/p'
}
release_asset_digest() {
    json=$1
    asset=$2
    tr -d '[:space:]' < "$json" | awk -v asset="$asset" '
        {
            needle = "\"name\":\"" asset "\""
            pos = index($0, needle)
            if (pos == 0) exit 1
            rest = substr($0, pos + length(needle))
            nextpos = index(rest, "\"name\":")
            if (nextpos > 0) rest = substr(rest, 1, nextpos - 1)
            dpos = index(rest, "\"digest\":\"sha256:")
            if (dpos == 0) exit 1
            rest = substr(rest, dpos + length("\"digest\":\"sha256:"))
            hash = substr(rest, 1, 64)
            if (length(hash) == 64 && hash ~ /^[0-9a-f]+$/) print hash
        }
    '
}

if [ -n "${R3PANEL_OFFLINE_ASSETS:-}" ]; then
    DUFS_OFFLINE="$R3PANEL_OFFLINE_ASSETS/dufs"
    [ -f "$DUFS_OFFLINE" ] && [ ! -L "$DUFS_OFFLINE" ] || fail "offline Dufs binary $DUFS_OFFLINE is missing"
    [ -s "$DUFS_OFFLINE" ] || fail "offline Dufs binary is empty"
    "$DUFS_OFFLINE" --version >/dev/null 2>&1 || fail "offline Dufs binary cannot run on this host"
    install -m 0755 "$DUFS_OFFLINE" /usr/bin/dufs
else
    DUFS_RELEASE_JSON="$DL_TMP/dufs-release.json"
    download "https://api.github.com/repos/sigoden/dufs/releases/latest" "$DUFS_RELEASE_JSON"
    DUFS_TAG=$(release_tag "$DUFS_RELEASE_JSON") || DUFS_TAG=
    [ -n "$DUFS_TAG" ] || fail "could not resolve the latest Dufs release"
    DUFS_VERSION=${DUFS_TAG#v}
    case "$(uname -m)" in
        x86_64)
            DUFS_ASSET="dufs-v${DUFS_VERSION}-x86_64-unknown-linux-musl.tar.gz"
            ;;
        aarch64|arm64)
            DUFS_ASSET="dufs-v${DUFS_VERSION}-aarch64-unknown-linux-musl.tar.gz"
            ;;
        *) fail "unsupported architecture $(uname -m)" ;;
    esac
    DUFS_TAR_SHA=$(release_asset_digest "$DUFS_RELEASE_JSON" "$DUFS_ASSET") || DUFS_TAR_SHA=
    [ -n "$DUFS_TAR_SHA" ] || fail "latest Dufs release $DUFS_TAG has no SHA-256 digest for $DUFS_ASSET"
    download "https://github.com/sigoden/dufs/releases/download/${DUFS_TAG}/${DUFS_ASSET}" "$DL_TMP/$DUFS_ASSET"
    verify_sha "$DUFS_TAR_SHA" "$DL_TMP/$DUFS_ASSET"
    mkdir "$DL_TMP/dufs"
    tar --no-same-owner -xzf "$DL_TMP/$DUFS_ASSET" -C "$DL_TMP/dufs" dufs
    [ -f "$DL_TMP/dufs/dufs" ] && [ ! -L "$DL_TMP/dufs/dufs" ] || fail "Dufs archive did not contain a regular binary"
    [ -s "$DL_TMP/dufs/dufs" ] || fail "Dufs binary is empty"
    "$DL_TMP/dufs/dufs" --version >/dev/null 2>&1 || fail "downloaded Dufs binary cannot run on this host"
    install -m 0755 "$DL_TMP/dufs/dufs" /usr/bin/dufs
fi
record file /usr/bin/dufs

if [ -n "${R3PANEL_OFFLINE_ASSETS:-}" ]; then
    ADMINER_OFFLINE="$R3PANEL_OFFLINE_ASSETS/adminer.php"
    [ -s "$ADMINER_OFFLINE" ] || fail "offline Adminer file $ADMINER_OFFLINE is missing or empty"
    grep -q 'Adminer' "$ADMINER_OFFLINE" || fail "offline Adminer file is invalid"
    install -m 0644 "$ADMINER_OFFLINE" /usr/share/r3panel/adminer.php
else
    ADMINER_RELEASE_JSON="$DL_TMP/adminer-release.json"
    download "https://api.github.com/repos/vrana/adminer/releases/latest" "$ADMINER_RELEASE_JSON"
    ADMINER_TAG=$(release_tag "$ADMINER_RELEASE_JSON") || ADMINER_TAG=
    [ -n "$ADMINER_TAG" ] || fail "could not resolve the latest Adminer release"
    ADMINER_VERSION=${ADMINER_TAG#v}
    ADMINER_ASSET="adminer-${ADMINER_VERSION}.php"
    ADMINER_SHA=$(release_asset_digest "$ADMINER_RELEASE_JSON" "$ADMINER_ASSET") || ADMINER_SHA=
    [ -n "$ADMINER_SHA" ] || fail "latest Adminer release $ADMINER_TAG has no SHA-256 digest for $ADMINER_ASSET"
    download "https://github.com/vrana/adminer/releases/download/${ADMINER_TAG}/${ADMINER_ASSET}" "$DL_TMP/adminer.php"
    verify_sha "$ADMINER_SHA" "$DL_TMP/adminer.php"
    [ -s "$DL_TMP/adminer.php" ] || fail "downloaded Adminer file is empty"
    grep -q 'Adminer' "$DL_TMP/adminer.php" || fail "downloaded Adminer file is invalid"
    install -m 0644 "$DL_TMP/adminer.php" /usr/share/r3panel/adminer.php
fi
record file /usr/share/r3panel/adminer.php
install -m 0644 -o root -g root "$SCRIPT_DIR/adminer-wrapper.php" /usr/share/r3panel/index.php
record file /usr/share/r3panel/index.php

# The isolated public theme repo rebuilds and validates its root adminer.js /
# adminer.css on main (no GitHub releases); r3panel tracks the latest main.
if [ -n "${R3PANEL_OFFLINE_ASSETS:-}" ]; then
    THEME_JS="$R3PANEL_OFFLINE_ASSETS/adminer.js"
    THEME_CSS="$R3PANEL_OFFLINE_ASSETS/adminer.css"
    [ -s "$THEME_JS" ] || fail "offline Adminer theme JS is missing or empty"
    [ -s "$THEME_CSS" ] || fail "offline Adminer theme CSS is missing or empty"
    grep -q 'at-adminer-header' "$THEME_JS" || fail "offline Adminer theme JS is invalid"
    grep -q 'at-adminer-root' "$THEME_CSS" || fail "offline Adminer theme CSS is invalid"
    install -m 0644 -o root -g root "$THEME_JS" /usr/share/r3panel/adminer.js
    install -m 0644 -o root -g root "$THEME_CSS" /usr/share/r3panel/adminer.css
else
    ADMINER_THEME_REPO=padidnet/adminer-r3panel-theme
    ADMINER_THEME_BRANCH=main
    ADMINER_THEME_BASE_URL="https://raw.githubusercontent.com/${ADMINER_THEME_REPO}/${ADMINER_THEME_BRANCH}"
    download "$ADMINER_THEME_BASE_URL/adminer.js" "$DL_TMP/adminer-theme.js"
    [ -s "$DL_TMP/adminer-theme.js" ] || fail "downloaded Adminer theme JS is empty"
    download "$ADMINER_THEME_BASE_URL/adminer.css" "$DL_TMP/adminer-theme.css"
    [ -s "$DL_TMP/adminer-theme.css" ] || fail "downloaded Adminer theme CSS is empty"
    grep -q 'at-adminer-header' "$DL_TMP/adminer-theme.js" || fail "downloaded Adminer theme JS is invalid"
    grep -q 'at-adminer-root' "$DL_TMP/adminer-theme.css" || fail "downloaded Adminer theme CSS is invalid"
    install -m 0644 -o root -g root "$DL_TMP/adminer-theme.js" /usr/share/r3panel/adminer.js
    install -m 0644 -o root -g root "$DL_TMP/adminer-theme.css" /usr/share/r3panel/adminer.css
fi
record file /usr/share/r3panel/adminer.js
record file /usr/share/r3panel/adminer.css

# Static WebUI assets are built in CI/release and copied root-owned for nginx.
if [ -L /usr/share/r3panel/web ]; then
    fail "/usr/share/r3panel/web must not be a symlink"
fi
rm -rf /usr/share/r3panel/web
ensure_dir /usr/share/r3panel/web 0755 root:root dir
(
    cd "$WEB_DIR" || exit 1
    find . -type d -print
) | while IFS= read -r web_rel; do
    web_rel=${web_rel#./}
    [ -n "$web_rel" ] || continue
    ensure_dir "/usr/share/r3panel/web/$web_rel" 0755 root:root dir
done
(
    cd "$WEB_DIR" || exit 1
    find . -type f -print
) | while IFS= read -r web_rel; do
    web_rel=${web_rel#./}
    [ -n "$web_rel" ] || continue
    web_dest="/usr/share/r3panel/web/$web_rel"
    install -m 0644 -o root -g root "$WEB_DIR/$web_rel" "$web_dest"
    record file "$web_dest"
done

write_file /etc/r3panel/files.env 0644 root:root <<'__R3PANEL_EOF__'
R3PANEL_DUFS_BIN=/usr/bin/dufs
R3PANEL_TENANT_ROOT=/home
R3PANEL_RUN_DIR=/run/r3panel
R3PANEL_DUFS_ASSETS=
__R3PANEL_EOF__


# Embedded nginx routing/configuration.
write_generated_default /etc/nginx/r3panel/generated/tenants.map <<'__R3PANEL_EOF__'
# generated by r3panel-helper; do not edit
map $host $r3panel_known { default 0; }
map $host $r3panel_kind { default "none"; }
map $host $r3panel_root { default "/nonexistent"; }
map $host $r3panel_socket { default ""; }
map $host $r3panel_proxy { default ""; }
map $host $r3panel_spa { default 0; }
map $host $r3panel_php_value { default ""; }
map $host $r3panel_php_admin_value { default ""; }
map $host $r3panel_ready { default ""; }
map $host $r3panel_bw_limit { default ""; }
map $host $r3panel_rate { default 0; }
map "$scheme:$host" $r3panel_https_redirect { default 0; }
map "$host:$uri" $r3panel_route { default ""; }
map "$host:$uri" $r3panel_route_suffix { default ""; }
map $r3panel_route $r3panel_route_kind { default ""; }
map $r3panel_route $r3panel_route_proxy { default ""; }
map $r3panel_route $r3panel_route_root { default ""; }
map $r3panel_adminer_user $r3panel_adminer_socket { default ""; }
__R3PANEL_EOF__
write_generated_default /etc/nginx/r3panel/generated/rewrites.map <<'__R3PANEL_EOF__'
# generated by r3panel-helper; do not edit
map $host $r3panel_front { hostnames; default ""; }
map $host $r3panel_error_404 { hostnames; default ""; }
map "$scheme:$host" $r3panel_rewrite_https { default 0; }
__R3PANEL_EOF__
write_generated_default /etc/nginx/r3panel/generated/tls.conf <<__R3PANEL_EOF__
# generated by r3panel-helper; do not edit
server {
    listen $TLS_PORT ssl default_server;
    server_name _;
    ssl_certificate /etc/r3panel/tls/panel.crt;
    ssl_certificate_key /etc/r3panel/tls/panel.key;
    ssl_protocols TLSv1.2 TLSv1.3;
    ssl_prefer_server_ciphers off;
    ssl_reject_handshake on;
}
__R3PANEL_EOF__
write_file /etc/nginx/r3panel/site.conf 0644 root:root <<'__R3PANEL_EOF__'
# Static r3panel site block.
#
# Install as /etc/nginx/r3panel/site.conf and include it from http{}, after the
# generated map:
#
#   include /etc/nginx/r3panel/generated/*.map;
#   include /etc/nginx/r3panel/site.conf;
#
# The map is the only generated data. Readiness and the bandwidth over-limit
# marker are per-user files, so neither state changes rewrite the map. The
# location blocks are shared with the TLS server in r3panel-locations.conf.

log_format r3panel_bandwidth escape=json
    '{"ts":$msec,"host":"$host","uri":"$request_uri","status":$status,"bytes":$bytes_sent}';

map $http_upgrade $r3panel_connection_upgrade {
    default upgrade;
    '' close;
}

server {
    listen 80 default_server;
    server_name _;

    access_log /var/log/nginx/r3panel-bandwidth.log r3panel_bandwidth;
    root $r3panel_root;
    index index.php index.html;
    client_max_body_size 64m;
    disable_symlinks on;

    # ACME HTTP-01 challenges are served before host-map routing so an IP or
    # not-yet-routed hostname can be validated without touching hosted sites.
    location ^~ /.well-known/acme-challenge/ {
        root /var/lib/r3panel-acme-www;
        default_type text/plain;
        try_files $uri =404;
    }

    include /etc/nginx/r3panel/locations.conf;
}
__R3PANEL_EOF__
write_file /etc/nginx/r3panel/locations.conf 0644 root:root <<'__R3PANEL_EOF__'
# Shared location blocks for r3panel.
#
# Included by both r3panel-site.conf (HTTP) and r3panel-site-tls.conf (HTTPS).
# Requires the generated maps and the $r3panel_* variables. Three routing kinds
# share this static configuration: php (FastCGI), static (direct) and app
# (reverse proxy to the user's netns veth address). Optional per-domain
# sub-path routes are resolved from the generated maps before the main target
# so a path route takes precedence over PHP/static/app dispatch.

# Host-keyed connection/rate limits and bounded request timeouts isolate
# tenants from each other under load.
client_header_timeout 15s;
client_body_timeout 20s;
send_timeout 30s;
keepalive_timeout 15s;
limit_conn r3panel_tenant_conn 32;
limit_req zone=r3panel_tenant_req burst=40 nodelay;
limit_conn_status 503;
limit_req_status 429;

location / {
    if ($r3panel_https_redirect = 1) { return 301 https://$host$request_uri; }
    if ($r3panel_rewrite_https = 1) { return 301 https://$host$request_uri; }
    if ($r3panel_known = 0) { return 421; }
    if (!-f $r3panel_ready) { return 503; }
    if (-f $r3panel_bw_limit) { return 503; }
    limit_rate $r3panel_rate;
    set $r3panel_active_route_kind $r3panel_route_kind;
    set $r3panel_active_route_suffix $r3panel_route_suffix;
    set $r3panel_active_route_root $r3panel_route_root;
    set $r3panel_active_route_proxy $r3panel_route_proxy;
    if ($r3panel_active_route_kind = "app") { rewrite ^ /__r3panel_route_app last; }
    if ($r3panel_active_route_kind = "static") { rewrite ^ /__r3panel_route_static last; }
    if ($r3panel_kind = "app") { rewrite ^ /__r3panel_app last; }
    try_files $uri $uri/ =404;
    error_page 404 = @r3panel_fallback;
}

location @r3panel_fallback {
    if ($r3panel_front != "") { rewrite ^ $r3panel_front?$query_string last; }
    if ($r3panel_error_404 != "") { rewrite ^ $r3panel_error_404 last; }
    if ($r3panel_kind = "php") { rewrite ^ /index.php?$query_string last; }
    if ($r3panel_spa = 1) { rewrite ^ /index.html last; }
    return 404;
}

location = /__r3panel_app {
    internal;
    if (!-f $r3panel_ready) { return 503; }
    if (-f $r3panel_bw_limit) { return 503; }
    limit_rate $r3panel_rate;
    proxy_pass $r3panel_proxy$request_uri;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection $r3panel_connection_upgrade;
    proxy_read_timeout 300s;
    proxy_send_timeout 300s;
}

location = /__r3panel_route_app {
    internal;
    if (!-f $r3panel_ready) { return 503; }
    if (-f $r3panel_bw_limit) { return 503; }
    limit_rate $r3panel_rate;
    proxy_pass $r3panel_active_route_proxy$request_uri;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection $r3panel_connection_upgrade;
    proxy_read_timeout 300s;
    proxy_send_timeout 300s;
}

location = /__r3panel_route_static {
    internal;
    if (!-f $r3panel_ready) { return 503; }
    if (-f $r3panel_bw_limit) { return 503; }
    limit_rate $r3panel_rate;
    rewrite ^ /$r3panel_active_route_suffix break;
    root $r3panel_active_route_root;
    index index.html;
    try_files $uri $uri/ =404;
}

location ~ \.php$ {
    if ($r3panel_https_redirect = 1) { return 301 https://$host$request_uri; }
    if ($r3panel_rewrite_https = 1) { return 301 https://$host$request_uri; }
    if ($r3panel_known = 0) { return 421; }
    set $r3panel_active_route_kind $r3panel_route_kind;
    set $r3panel_active_route_suffix $r3panel_route_suffix;
    set $r3panel_active_route_root $r3panel_route_root;
    set $r3panel_active_route_proxy $r3panel_route_proxy;
    if ($r3panel_active_route_kind = "app") { rewrite ^ /__r3panel_route_app last; }
    if ($r3panel_active_route_kind = "static") { rewrite ^ /__r3panel_route_static last; }
    if ($r3panel_kind != "php") { return 404; }
    if (!-f $r3panel_ready) { return 503; }
    if (-f $r3panel_bw_limit) { return 503; }
    limit_rate $r3panel_rate;
    try_files $uri =404;
    include fastcgi_params;
    fastcgi_param SCRIPT_FILENAME $document_root$fastcgi_script_name;
    fastcgi_param PHP_VALUE $r3panel_php_value;
    fastcgi_param PHP_ADMIN_VALUE $r3panel_php_admin_value;
    fastcgi_param HTTP_PROXY "";
    fastcgi_read_timeout 60s;
    fastcgi_pass $r3panel_socket;
}
__R3PANEL_EOF__
write_file /etc/nginx/r3panel/api.conf 0644 root:root <<'__R3PANEL_EOF__'
# Operator API location.
#
# Include only inside a dedicated panel server block that terminates TLS, for
# example panel.example.com. Never include it in the hosted site block: /v1/
# exposes panel accounts and user control, not application traffic.
#
#   location /v1/ {
#       include /etc/nginx/r3panel/api.conf;
#   }
#
# The unix socket is created by `r3panel serve` with mode 0660, owned by
# r3panel:r3panel-web. Adjust the path if run_dir is not /run/r3panel.

proxy_pass http://unix:/run/r3panel/api.sock;
proxy_http_version 1.1;
proxy_set_header Host $host;
proxy_set_header X-Real-IP $remote_addr;
proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
proxy_set_header X-Forwarded-Proto $scheme;
proxy_set_header Connection "";
proxy_connect_timeout 2s;
proxy_read_timeout 15s;
client_max_body_size 64k;
include /etc/nginx/r3panel/security-headers.conf;
__R3PANEL_EOF__
write_file /etc/nginx/r3panel/adminer.conf 0644 root:root <<'__R3PANEL_EOF__'
# Adminer route for the dedicated panel HTTPS server.
#
# Include alongside r3panel-api.conf. Never include this in the user site
# block. auth_request validates the panel session, Basic panel credentials or an
# account:write scoped API token and account ownership using the panel API; PHP
# then runs in the user's own FPM pool, so MariaDB's unix_socket authentication
# sees the user uid.

location = /v1/adminer/authorize {
    internal;
    proxy_pass http://unix:/run/r3panel/api.sock;
    proxy_http_version 1.1;
    proxy_pass_request_body off;
    proxy_set_header Content-Length "";
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Original-URI $request_uri;
    proxy_set_header Cookie $http_cookie;
    proxy_set_header Authorization $http_authorization;
}

# Optional Adminer theme stylesheet.
location ~ "^/adminer/[a-z][a-z0-9_]{1,31}/adminer\.css$" {
    auth_request /v1/adminer/authorize;
    root /usr/share/r3panel;
    try_files /adminer.css =404;
}

location ~ "^/adminer/(?<r3panel_adminer_user>[a-z][a-z0-9_]{1,31})(/.*)?$" {
    auth_request /v1/adminer/authorize;
    if (!-f /run/r3panel/$r3panel_adminer_user/ready) { return 503; }

    include fastcgi_params;
    fastcgi_param SCRIPT_FILENAME /usr/share/r3panel/index.php;
    fastcgi_param SCRIPT_NAME /adminer/$r3panel_adminer_user/index.php;
    fastcgi_param R3PANEL_DB_USER $r3panel_adminer_user;
    fastcgi_param DOCUMENT_ROOT /usr/share/r3panel;
    fastcgi_param HTTPS on;
    fastcgi_param HTTP_PROXY "";
    fastcgi_pass $r3panel_adminer_socket;
}
__R3PANEL_EOF__
write_file /etc/nginx/r3panel/files.conf 0644 root:root <<'__R3PANEL_EOF__'
# Dufs file manager, HTTP API and WebDAV route for the dedicated panel HTTPS
# server.
#
# Include alongside r3panel-api.conf and r3panel-adminer.conf. Never include
# this in a hosted site block. auth_request accepts a panel session cookie for
# the browser UI, HTTP Basic panel password for WebDAV clients, or a scoped API
# token (`Authorization: Bearer <token>` or Basic `username:<token>`). It
# checks the account ownership and token file scope (read methods need
# files:read; mutating methods need files:write) before nginx connects to the
# user's file socket.

location = /v1/files/authorize {
    internal;
    proxy_pass http://unix:/run/r3panel/api.sock;
    proxy_http_version 1.1;
    proxy_pass_request_body off;
    proxy_set_header Content-Length "";
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Original-URI $request_uri;
    proxy_set_header X-Original-Method $request_method;
    proxy_set_header Cookie $http_cookie;
    proxy_set_header Authorization $http_authorization;
}

location ~ "^/files/(?<r3panel_files_user>[a-z][a-z0-9_]{1,31})(/.*)?$" {
    auth_request /v1/files/authorize;
    proxy_pass http://unix:/run/r3panel/$r3panel_files_user/files.sock;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    # Panel credentials are checked by auth_request and never forwarded to Dufs.
    proxy_set_header Authorization "";
    proxy_set_header Connection "";
    proxy_request_buffering off;
    proxy_buffering off;
    client_max_body_size 1g;
    proxy_read_timeout 300s;
    proxy_send_timeout 300s;
}
__R3PANEL_EOF__

# Strict browser security headers for the static panel UI and JSON API.
# Adminer and Dufs render inline application UI and Adminer sets its own
# nonce-based CSP, so do not include this file in their locations.
write_file /etc/nginx/r3panel/security-headers.conf 0644 root:root <<'__R3PANEL_EOF__'
add_header Content-Security-Policy "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data: https://secure.gravatar.com https://www.gravatar.com; media-src 'self'; frame-src 'self'; font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'" always;
add_header X-Content-Type-Options "nosniff" always;
add_header Referrer-Policy "no-referrer" always;
__R3PANEL_EOF__
# Dedicated panel HTTPS endpoint on :8443 by default.
write_file /etc/nginx/conf.d/r3panel.conf 0644 root:root <<'__R3PANEL_EOF__'
# Per-host hosted-site limits: a noisy tenant cannot exhaust shared nginx
# worker connections or request slots for other tenants.
limit_conn_zone $host zone=r3panel_tenant_conn:10m;
limit_req_zone $host zone=r3panel_tenant_req:10m rate=20r/s;

include /etc/nginx/r3panel/generated/*.map;
include /etc/nginx/r3panel/site.conf;
include /etc/nginx/r3panel/generated/tls.conf;

server {
    listen 8443 ssl default_server;
    server_name _;
    access_log /var/log/nginx/r3panel-bandwidth.log r3panel_bandwidth;
    ssl_certificate /etc/r3panel/tls/panel.crt;
    ssl_certificate_key /etc/r3panel/tls/panel.key;
    ssl_protocols TLSv1.2 TLSv1.3;
    ssl_prefer_server_ciphers off;
    ssl_session_cache shared:r3panel_tls:10m;
    ssl_session_timeout 1d;
    client_max_body_size 64m;
    client_header_timeout 15s;
    client_body_timeout 20s;
    send_timeout 30s;
    keepalive_timeout 15s;
    location /v1/ {
        include /etc/nginx/r3panel/api.conf;
    }
    location = /index.html {
        root /usr/share/r3panel/web;
        include /etc/nginx/r3panel/security-headers.conf;
        add_header Cache-Control "no-store" always;
    }
    location /assets/ {
        root /usr/share/r3panel/web;
        include /etc/nginx/r3panel/security-headers.conf;
        add_header Cache-Control "public, max-age=31536000, immutable" always;
        try_files $uri =404;
    }
    location / {
        root /usr/share/r3panel/web;
        index index.html;
        include /etc/nginx/r3panel/security-headers.conf;
        try_files $uri $uri/ /index.html;
    }
    include /etc/nginx/r3panel/adminer.conf;
    include /etc/nginx/r3panel/files.conf;
}
__R3PANEL_EOF__

write_file /etc/tmpfiles.d/r3panel.conf 0644 root:root <<'__R3PANEL_EOF__'
# Runtime directories for r3panel. Install as /etc/tmpfiles.d/r3panel.conf.
d /run/r3panel       0751 r3panel r3panel-web -
d /run/r3panel/queue 0700 r3panel r3panel-web -
d /run/r3panel/cron-submit 1733 root root -
d /run/php           0755 root root -
d /run/netns         0755 root root -
d /var/lib/r3panel-verified 0700 root root -
d /var/lib/r3panel-acme 0700 root root -
d /var/lib/r3panel-acme-www 0755 root root -
d /var/backups/r3panel 0700 root root -
__R3PANEL_EOF__
write_file /etc/ssh/r3panel.conf 0644 root:root <<'__R3PANEL_EOF__'
# generated by r3panel-helper; do not edit
__R3PANEL_EOF__

# Embedded systemd units.
write_file /etc/systemd/system/r3panel.service 0644 root:root <<'__R3PANEL_EOF__'
[Unit]
Description=r3panel operator API
Documentation=https://github.com/padidnet/r3panel
After=network.target systemd-tmpfiles-setup.service
StartLimitIntervalSec=60
StartLimitBurst=5

[Service]
Type=simple
User=r3panel
Group=r3panel-web
ExecStart=/usr/local/bin/r3panel serve
Restart=on-failure
RestartSec=2s
UMask=0077

# The API is a JSON control plane on a unix socket. It has no TCP or outbound
# network access; nginx is the only client and terminates HTTP/TLS.
NoNewPrivileges=yes
PrivateTmp=yes
ProtectHome=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
ProtectClock=yes
ProtectHostname=yes
RestrictNamespaces=yes
RestrictRealtime=yes
LockPersonality=yes
RestrictAddressFamilies=AF_UNIX
IPAddressDeny=any
SystemCallFilter=@system-service
SystemCallErrorNumber=EPERM
ProtectSystem=strict
ReadWritePaths=/var/lib/r3panel /run/r3panel

[Install]
WantedBy=multi-user.target
__R3PANEL_EOF__

write_file /etc/systemd/system/r3panel-helper.service 0644 root:root <<'__R3PANEL_EOF__'
[Unit]
Description=r3panel privileged reconciler
Documentation=https://github.com/padidnet/r3panel
StartLimitIntervalSec=0
After=network.target mariadb.service
Wants=mariadb.service

[Service]
Type=oneshot
TimeoutStartSec=3600
ExecStart=/usr/local/libexec/r3panel-helper reconcile

# The helper is the only privileged code in the project. It needs /etc for
# useradd and php-fpm pools, /home for user home trees, /run for readiness and
# sockets, and /var/lib for panel state. It never listens on the network.
# Network-namespace bind mounts created here must be visible in the host mount
# namespace, so this unit cannot use PrivateTmp/ProtectSystem/ReadWritePaths/
# ProtectControlGroups/ProtectKernelModules (each creates a private mount
# namespace); syscall/address/namespace filters and capability boundaries stay.
NoNewPrivileges=yes
PrivateTmp=no
ProtectHome=no
ProtectKernelTunables=no
ProtectKernelModules=no
ProtectControlGroups=no
ProtectClock=yes
ProtectHostname=yes
RestrictNamespaces=no
RestrictRealtime=yes
# Tenant trees are setgid (2750) so files inherit the r3panel-web group and
# nginx can read them; RestrictSUIDSGID would block that chmod.
RestrictSUIDSGID=no
LockPersonality=yes
RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK
# `ip netns add` needs the mount syscall (shared-propagation bind mounts).
SystemCallFilter=@system-service @mount
SystemCallErrorNumber=EPERM
ProtectSystem=no
__R3PANEL_EOF__

write_file /etc/systemd/system/r3panel-helper-boot.service 0644 root:root <<'__R3PANEL_EOF__'
[Unit]
Description=r3panel boot runtime convergence
Documentation=https://github.com/padidnet/r3panel
After=local-fs.target systemd-tmpfiles-setup.service
Before=php8.2-fpm.service php8.3-fpm.service php8.4-fpm.service php8.5-fpm.service nginx.service
ConditionPathExists=/etc/r3panel/r3panel.conf

[Service]
Type=oneshot
ExecStart=/usr/local/libexec/r3panel-helper boot

# Runtime directories, readiness files and per-user network namespaces are
# recreated before php-fpm/nginx start. No private mount namespace: netns bind
# mounts must propagate to the host mount namespace.
NoNewPrivileges=yes
PrivateTmp=no
ProtectHome=no
ProtectKernelTunables=no
ProtectKernelModules=no
ProtectControlGroups=no
ProtectClock=yes
ProtectHostname=yes
RestrictNamespaces=no
RestrictRealtime=yes
RestrictSUIDSGID=no
LockPersonality=yes
RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK
# `ip netns add` needs the mount syscall (shared-propagation bind mounts).
SystemCallFilter=@system-service @mount
SystemCallErrorNumber=EPERM
ProtectSystem=no

[Install]
WantedBy=multi-user.target
__R3PANEL_EOF__

write_file /etc/systemd/system/r3panel-helper.timer 0644 root:root <<'__R3PANEL_EOF__'
[Unit]
Description=Periodic r3panel reconcile and purge
Documentation=https://github.com/padidnet/r3panel

[Timer]
OnCalendar=hourly
RandomizedDelaySec=5min
Persistent=true
Unit=r3panel-helper.service

[Install]
WantedBy=timers.target
__R3PANEL_EOF__

write_file /etc/systemd/system/r3panel-queue.path 0644 root:root <<'__R3PANEL_EOF__'
[Unit]
Description=Watch the r3panel queue
Documentation=https://github.com/padidnet/r3panel

[Path]
PathChanged=/run/r3panel/queue
PathExistsGlob=/run/r3panel/queue/*.req
PathExistsGlob=/run/r3panel/queue/*.fop
Unit=r3panel-helper.service

[Install]
WantedBy=paths.target
__R3PANEL_EOF__
write_file /etc/systemd/system/r3panel-cron.path 0644 root:root <<'__R3PANEL_EOF__'
[Unit]
Description=Watch tenant crontab wrapper submissions
Documentation=https://github.com/padidnet/r3panel

[Path]
PathExistsGlob=/run/r3panel/cron-submit/*.crontab
Unit=r3panel-helper.service

[Install]
WantedBy=paths.target
__R3PANEL_EOF__

write_file /usr/local/bin/crontab 0755 root:root <<'__R3PANEL_CRONTAB__'
#!/bin/sh
# Restricted crontab-compatible client for r3panel hosting users.
#
# Tenant submissions are written to the root-helper-managed run spool
# (<run>/cron-submit/<user>.crontab); the helper validates and imports them
# into SQLite so jobs run through the user's systemd slice dispatcher. System
# crontabs under /var/spool/cron are never used for hosting users.
set -u
if [ "$(id -u)" -eq 0 ]; then
    for real_crontab in /usr/bin/crontab /bin/crontab; do
        if [ -x "$real_crontab" ]; then
            exec "$real_crontab" "$@"
        fi
    done
    echo "crontab: system crontab binary not found" >&2
    exit 1
fi
user=$(id -un)
run_dir=${R3PANEL_RUN_DIR:-/run/r3panel}
target=$user
action=
file=
while [ "$#" -gt 0 ]; do
    case "$1" in
        -u)
            [ "$#" -ge 2 ] || { echo "crontab: -u needs a user" >&2; exit 2; }
            target=$2
            shift 2
            ;;
        -l) action=list; shift ;;
        -r) action=remove; shift ;;
        -e) action=edit; shift ;;
        --) shift; break ;;
        -)
            [ -z "$file" ] || { echo "crontab: too many arguments" >&2; exit 2; }
            file=-
            shift
            ;;
        -*) echo "crontab: unsupported option $1" >&2; exit 2 ;;
        *)
            [ -z "$file" ] || { echo "crontab: too many arguments" >&2; exit 2; }
            file=$1
            shift
            ;;
    esac
done
if [ "$target" != "$user" ]; then
    echo "crontab: only your own crontab can be managed" >&2
    exit 1
fi
if [ -n "$file" ] && [ "$action" = list ]; then
    echo "crontab: cannot combine -l with a file" >&2
    exit 2
fi
submit_dir="$run_dir/cron-submit"
submit_file="$submit_dir/$user.crontab"
current="$run_dir/$user/cron/current"
result="$run_dir/$user/cron/result"
if [ "$action" = list ]; then
    if [ -r "$current" ]; then
        cat "$current"
        exit 0
    fi
    echo "no crontab for $user" >&2
    exit 1
fi
if [ ! -d "$submit_dir" ] || [ ! -w "$submit_dir" ]; then
    echo "crontab: cron is disabled for $user" >&2
    exit 1
fi
submit() {
    tmp=$(mktemp "$submit_dir/.crontab-$user.XXXXXX" 2>/dev/null) || {
        echo "crontab: cannot create submission" >&2
        exit 1
    }
    chmod 600 "$tmp" || { rm -f "$tmp"; exit 1; }
    cat > "$tmp" || { rm -f "$tmp"; exit 1; }
    mv -f "$tmp" "$submit_file" || { rm -f "$tmp"; exit 1; }
    attempts=0
    while [ -e "$submit_file" ] && [ "$attempts" -lt 300 ]; do
        sleep 0.1 2>/dev/null || sleep 1
        attempts=$((attempts + 1))
    done
    if [ -e "$submit_file" ]; then
        echo "crontab: helper did not process the request in time" >&2
        exit 1
    fi
    if [ -r "$result" ]; then
        message=$(cat "$result" 2>/dev/null || true)
        case "$message" in
            ok*) exit 0 ;;
            error:*)
                printf 'crontab: %s\n' "${message#error: }" >&2
                exit 1
                ;;
        esac
    fi
    exit 0
}
if [ "$action" = remove ]; then
    submit </dev/null
    exit 0
fi
if [ "$action" = edit ]; then
    tmp=$(mktemp "${TMPDIR:-/tmp}/r3panel-crontab.XXXXXX") || exit 1
    if [ -r "$current" ]; then
        cp "$current" "$tmp" 2>/dev/null || true
    fi
    "${EDITOR:-vi}" "$tmp" || { rm -f "$tmp"; exit 1; }
    submit < "$tmp"
    status=$?
    rm -f "$tmp"
    exit "$status"
fi
if [ -n "$file" ] && [ "$file" != "-" ]; then
    [ -r "$file" ] || { echo "crontab: cannot read $file" >&2; exit 1; }
    submit < "$file"
else
    submit
fi
__R3PANEL_CRONTAB__

write_file /etc/systemd/system/r3panel-dufs@.service 0644 root:root <<'__R3PANEL_EOF__'
[Unit]
Description=r3panel Dufs file manager for user %i
Documentation=https://github.com/padidnet/r3panel
After=local-fs.target

[Service]
Type=simple
User=%i
Group=%i
EnvironmentFile=/etc/r3panel/files.env
# Dufs does not accept systemd LISTEN_FDS. It binds the user-private backend
# socket; the public /run/r3panel/%i/files.sock is owned by the socket unit and
# bridged by systemd-socket-proxyd so nginx can connect without group access to
# the user home tree.
ExecStartPre=+/bin/sh -c 'install -d -m 0510 -o %i -g r3panel-web /run/r3panel/%i && install -d -m 0700 -o %i -g %i /run/r3panel/%i/dufs'
ExecStart=/bin/sh -c 'if [ -n "$R3PANEL_DUFS_ASSETS" ]; then set -- --assets "$R3PANEL_DUFS_ASSETS"; else set --; fi; exec "$R3PANEL_DUFS_BIN" -b "$R3PANEL_RUN_DIR/%i/dufs/dufs.sock" --path-prefix "/files/%i" --hidden ".*.part" --allow-upload --allow-delete --allow-search --allow-archive --allow-hash "$@" "$R3PANEL_TENANT_ROOT/%i"'
Restart=on-failure
RestartSec=2s
UMask=0007

NoNewPrivileges=yes
PrivateTmp=yes
ProtectHome=no
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
ProtectClock=yes
ProtectHostname=yes
RestrictNamespaces=yes
RestrictRealtime=yes
LockPersonality=yes
RestrictAddressFamilies=AF_UNIX
IPAddressDeny=any
SystemCallFilter=@system-service
SystemCallErrorNumber=EPERM
ProtectSystem=strict
ReadWritePaths=/home /run/r3panel
MemoryMax=256M
TasksMax=64
__R3PANEL_EOF__

write_file /etc/systemd/system/r3panel-files@.service 0644 root:root <<'__R3PANEL_EOF__'
[Unit]
Description=r3panel file-access socket proxy for user %i
Documentation=https://github.com/padidnet/r3panel
Requires=r3panel-files@%i.socket
After=r3panel-files@%i.socket r3panel-dufs@%i.service
Wants=r3panel-dufs@%i.service

[Service]
Type=simple
User=%i
Group=%i
EnvironmentFile=/etc/r3panel/files.env
ExecStart=/bin/sh -c 'exec /usr/lib/systemd/systemd-socket-proxyd --exit-idle-time=30s "$R3PANEL_RUN_DIR/%i/dufs/dufs.sock"'

NoNewPrivileges=yes
PrivateTmp=yes
ProtectHome=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
ProtectClock=yes
ProtectHostname=yes
RestrictNamespaces=yes
RestrictRealtime=yes
LockPersonality=yes
RestrictAddressFamilies=AF_UNIX
IPAddressDeny=any
SystemCallFilter=@system-service
SystemCallErrorNumber=EPERM
ProtectSystem=strict
MemoryMax=64M
TasksMax=32
__R3PANEL_EOF__

write_file /etc/systemd/system/r3panel-files@.socket 0644 root:root <<'__R3PANEL_EOF__'
[Unit]
Description=r3panel file-access socket for user %i
Documentation=https://github.com/padidnet/r3panel

[Socket]
ListenStream=/run/r3panel/%i/files.sock
SocketUser=root
SocketGroup=r3panel-web
SocketMode=0660
Accept=no
# Recreate the per-user runtime directories after a reboot or tmpfs wipe.
ExecStartPre=+/bin/sh -c 'install -d -m 0510 -o %i -g r3panel-web /run/r3panel/%i && install -d -m 0700 -o %i -g %i /run/r3panel/%i/dufs'

[Install]
WantedBy=sockets.target
__R3PANEL_EOF__

stage "writing TLS certificate, configuration and sshd include"
# Disable the stock nginx default site so r3panel's site owns :80.
DEFAULT_SITE=/etc/nginx/sites-enabled/default
if [ -L "$DEFAULT_SITE" ]; then
    default_target=$(readlink "$DEFAULT_SITE")
    rm -f "$DEFAULT_SITE"
    record_line "removed_link|$DEFAULT_SITE|$default_target"
elif [ -f "$DEFAULT_SITE" ]; then
    mv "$DEFAULT_SITE" /etc/nginx/r3panel/default-site.disabled
    record_line "moved_file|$DEFAULT_SITE|/etc/nginx/r3panel/default-site.disabled"
fi

# TLS: operator-supplied certificate or self-signed default for :8443.
if [ -n "$CERT_SRC" ]; then
    install -m 0644 "$CERT_SRC" /etc/r3panel/tls/panel.crt
    install -m 0600 "$KEY_SRC" /etc/r3panel/tls/panel.key
    record file /etc/r3panel/tls/panel.crt
    record file /etc/r3panel/tls/panel.key
else
    if [ ! -f /etc/r3panel/tls/panel.crt ] || [ ! -f /etc/r3panel/tls/panel.key ]; then
        tls_host=${R3PANEL_TLS_CN:-$(hostname -f 2>/dev/null || hostname || printf 'r3panel.local')}
        tls_cn=$(printf '%s' "$tls_host" | cut -c1-64)
        tls_san="IP:127.0.0.1"
        if [ "${#tls_host}" -le 253 ]; then
            if printf '%s\n' "$tls_host" | grep -Eq '^([0-9]{1,3}\.){3}[0-9]{1,3}$|^[0-9a-fA-F:]+:[0-9a-fA-F:]*$'; then
                tls_san="IP:$tls_host,$tls_san"
            else
                tls_san="DNS:$tls_host,$tls_san"
            fi
        fi
        # Include this host's non-loopback addresses so an IP-based panel URL
        # matches a SAN even when no DNS name is configured.
        for tls_ip in $(hostname -I 2>/dev/null || true); do
            case "$tls_ip" in
                127.*|::1|fe80:*|*%*) continue ;;
            esac
            if printf '%s\n' "$tls_ip" | grep -Eq '^([0-9]{1,3}\.){3}[0-9]{1,3}$|^[0-9a-fA-F:]+:[0-9a-fA-F:]*$'; then
                case ",$tls_san," in
                    *",IP:$tls_ip,"*) ;;
                    *) tls_san="$tls_san,IP:$tls_ip" ;;
                esac
            fi
        done
        if ! openssl req -x509 -newkey rsa:2048 -nodes -days 825 \
            -subj "/CN=$tls_cn" -addext "subjectAltName=$tls_san" \
            -keyout /etc/r3panel/tls/panel.key -out /etc/r3panel/tls/panel.crt >"$DL_TMP/openssl.log" 2>&1; then
            rm -f /etc/r3panel/tls/panel.key /etc/r3panel/tls/panel.crt
            if ! openssl req -x509 -newkey rsa:2048 -nodes -days 825 \
                -subj "/CN=$tls_cn" \
                -keyout /etc/r3panel/tls/panel.key -out /etc/r3panel/tls/panel.crt >"$DL_TMP/openssl.log" 2>&1; then
                cat "$DL_TMP/openssl.log" >&2
                fail "failed to generate self-signed TLS certificate"
            fi
        fi
        chmod 0600 /etc/r3panel/tls/panel.key
        chmod 0644 /etc/r3panel/tls/panel.crt
        record file /etc/r3panel/tls/panel.crt
        record file /etc/r3panel/tls/panel.key
    fi
fi

# PHP versions are detected from installed php-fpm configuration directories.
PHP_VERSIONS=
if [ -d /etc/php ]; then
    for dir in /etc/php/*/fpm; do
        [ -d "$dir" ] || continue
        version=$(basename "$(dirname "$dir")")
        case "$version" in
            [0-9]*.[0-9]*) ;;
            *) continue ;;
        esac
        if [ -z "$PHP_VERSIONS" ]; then
            PHP_VERSIONS=$version
        else
            PHP_VERSIONS="$PHP_VERSIONS,$version"
        fi
    done
fi
if [ -z "$PHP_VERSIONS" ]; then
    PHP_VERSIONS=8.2,8.3,8.4,8.5
fi
for version in $(printf '%s' "$PHP_VERSIONS" | tr ',' ' '); do
    if [ -d "/etc/php/$version/fpm" ]; then
        write_file "/etc/php/$version/fpm/conf.d/99-r3panel.ini" 0644 root:root <<'__R3PANEL_PHP_INI__'
; generated by r3panel; do not edit
expose_php = Off
disable_functions = exec,passthru,shell_exec,system,proc_open,popen,pcntl_exec,dl
__R3PANEL_PHP_INI__
    fi
done
MYSQL_BIN=$(command -v mariadb 2>/dev/null || command -v mysql 2>/dev/null || true)
[ -n "$MYSQL_BIN" ] || fail "mariadb or mysql client not found"
MYSQLDUMP_BIN=$(command -v mariadb-dump 2>/dev/null || command -v mysqldump 2>/dev/null || true)
[ -n "$MYSQLDUMP_BIN" ] || fail "mariadb-dump or mysqldump not found"
NGINX_BIN=$(command -v nginx 2>/dev/null || printf '/usr/sbin/nginx')
SSHD_BIN=$(command -v sshd 2>/dev/null || printf '/usr/sbin/sshd')
if [ -x /usr/bin/crontab ]; then
    CRONTAB_BIN=/usr/bin/crontab
else
    CRONTAB_BIN=$(command -v crontab 2>/dev/null || printf '/usr/bin/crontab')
fi
TIMEOUT_BIN=$(command -v timeout 2>/dev/null || printf '/usr/bin/timeout')
SYSTEMD_RUN_BIN=$(command -v systemd-run 2>/dev/null || printf '/usr/bin/systemd-run')
CHPASSWD_BIN=$(command -v chpasswd 2>/dev/null || true)
case "$CHPASSWD_BIN" in
    /*) ;;
    *) CHPASSWD_BIN=/usr/sbin/chpasswd ;;
esac
DNS_TXT_BIN=${R3PANEL_DNS_TXT_BIN:-dig}

write_file /etc/mysql/mariadb.conf.d/90-r3panel-netns.cnf 0644 root:root <<'__R3PANEL_MYSQL__'
# generated by r3panel; do not edit
# Listen on the per-user veth subnet used by netns DNAT, in addition to the
# default local socket.
[mysqld]
bind-address = 0.0.0.0
__R3PANEL_MYSQL__

# Generate the current template, then merge recognized keys from an existing
# installation so host-specific settings (for example quota_backend = none)
# survive upgrades. Unknown legacy keys such as tenant_root are dropped.
CONFIG_TEMPLATE="$DL_TMP/r3panel.conf.generated"
CONFIG_MERGED="$DL_TMP/r3panel.conf.merged"
cat > "$CONFIG_TEMPLATE" <<__R3PANEL_CONF__
state_dir       = /var/lib/r3panel
user_root       = /home
run_dir         = /run/r3panel
nginx_map       = /etc/nginx/r3panel/generated/tenants.map
systemd_unit_dir = /etc/systemd/system
id_base         = 30000

php_pool_dir    = /etc/php/{version}/fpm/pool.d
php_extension_dir =
php_fpm_bin     = /usr/sbin/php-fpm{version}
php_fpm_service = php{version}-fpm
php_cli_bin     = /usr/bin/php{version}
php_shell_exec  = false
composer_bin    = /usr/bin/composer
php_versions    = $PHP_VERSIONS
nginx_bin       = $NGINX_BIN
nginx_service   = nginx
authorized_keys_dir = /etc/r3panel/ssh/authorized_keys
sshd_config     = /etc/ssh/r3panel.conf
sshd_bin        = $SSHD_BIN
sshd_service    = ssh
mysql_bin       = $MYSQL_BIN
mysqldump_bin   = $MYSQLDUMP_BIN
crontab_bin     = $CRONTAB_BIN
cron_timeout_bin = $TIMEOUT_BIN
cron_include    = /etc/cron.d/r3panel
systemd_run_bin = $SYSTEMD_RUN_BIN
chpasswd_bin    = $CHPASSWD_BIN
ssh_password_auth = true
db_charset      = utf8mb4
db_collation    = utf8mb4_unicode_ci
retention_days  = 7
log_max_mb      = 10
log_retention_days = 14
quota_backend   = auto
verified_db     = /var/lib/r3panel-verified/verified.db
backup_work_dir = /var/backups/r3panel/work
app_log_dir     = /var/log/r3panel/apps
backup_schedule_hours = 0
backup_offsite_dir =
backup_offsite_keep = 14
dns_txt_bin     = $DNS_TXT_BIN
domain_verify_interval = 300
domain_reverify_days = 30
domain_reverify_grace_hours = 24
acme_enabled    = false
acme_email      =
acme_lego_bin   = /usr/local/bin/lego
acme_server     = https://acme-v02.api.letsencrypt.org/directory
acme_state_dir  = /var/lib/r3panel-acme
acme_www_dir    = /var/lib/r3panel-acme-www
tls_domains_dir = /etc/r3panel/tls/domains
nginx_tls_conf  = /etc/nginx/r3panel/generated/tls.conf
tls_port        = $TLS_PORT
acme_renew_days = 30
openssl_bin     = openssl
nginx_bandwidth_log = /var/log/nginx/r3panel-bandwidth.log
bandwidth_policy = notify
bandwidth_warn_percent = 80
bandwidth_retention_months = 12
brand_title     = r3panel
brand_description = rock-style control panel
brand_logo      =
__R3PANEL_CONF__

CONFIG_BACKUP=/etc/r3panel/r3panel.conf.pre-upgrade
if [ -f "$CONFIG_PATH" ]; then
    install -m 0600 -o root -g root "$CONFIG_PATH" "$CONFIG_BACKUP"
    record file "$CONFIG_BACKUP"
    awk '
        FNR == NR {
            line = $0
            sub(/#.*/, "", line)
            gsub(/^[[:space:]]+|[[:space:]]+$/, "", line)
            pos = index(line, "=")
            if (pos == 0) next
            key = substr(line, 1, pos - 1)
            gsub(/^[[:space:]]+|[[:space:]]+$/, "", key)
            if (key != "") old[key] = line
            next
        }
        {
            original = $0
            line = $0
            sub(/#.*/, "", line)
            gsub(/^[[:space:]]+|[[:space:]]+$/, "", line)
            pos = index(line, "=")
            if (pos > 0) {
                key = substr(line, 1, pos - 1)
                gsub(/^[[:space:]]+|[[:space:]]+$/, "", key)
                if (key in old) {
                    print old[key]
                    next
                }
            }
            print original
        }
    ' "$CONFIG_PATH" "$CONFIG_TEMPLATE" > "$CONFIG_MERGED"
else
    cp "$CONFIG_TEMPLATE" "$CONFIG_MERGED"
fi
write_file "$CONFIG_PATH" 0640 root:r3panel-web < "$CONFIG_MERGED"

# Keep the generated sshd include near the top of the main sshd_config.
if [ -d /run ] && [ ! -d /run/sshd ]; then
    install -d -m 0755 /run/sshd
fi
if [ -f /etc/ssh/sshd_config ]; then
    if ! grep -q '^[[:space:]]*Include[[:space:]]*/etc/ssh/r3panel.conf' /etc/ssh/sshd_config; then
        SSHD_BACKUP=$(mktemp "${TMPDIR:-/tmp}/r3panel-sshd.XXXXXX")
        cp -p /etc/ssh/sshd_config "$SSHD_BACKUP"
        sshd_tmp=$(mktemp "${TMPDIR:-/tmp}/r3panel-sshd-new.XXXXXX")
        {
            printf 'Include /etc/ssh/r3panel.conf\n'
            cat /etc/ssh/sshd_config
        } > "$sshd_tmp"
        cat "$sshd_tmp" > /etc/ssh/sshd_config
        rm -f "$sshd_tmp"
        if ! "$SSHD_BIN" -t; then
            cat "$SSHD_BACKUP" > /etc/ssh/sshd_config
            rm -f "$SSHD_BACKUP"
            SSHD_BACKUP=
            fail "sshd -t failed after adding the r3panel include"
        fi
        rm -f "$SSHD_BACKUP"
        SSHD_BACKUP=
        record edit_sshd /etc/ssh/sshd_config
    fi
fi

stage "initializing panel state"
# Initialize panel state as the unprivileged panel user.
systemd-tmpfiles --create /etc/tmpfiles.d/r3panel.conf
runuser -u r3panel -- /usr/local/bin/r3panel --config "$CONFIG_PATH" init

if ! nginx_dump=$("$NGINX_BIN" -T 2>&1); then
    printf '%s\n' "$nginx_dump" >&2
    fail "nginx -T failed"
fi
if ! printf '%s\n' "$nginx_dump" | grep -q '^# configuration file /etc/nginx/conf\.d/r3panel\.conf:'; then
    fail "nginx does not include /etc/nginx/conf.d/r3panel.conf; ensure /etc/nginx/nginx.conf includes /etc/nginx/conf.d/*.conf once or adjust the custom nginx layout"
fi

stage "enabling services"
systemctl daemon-reload
systemctl enable --now cron
if systemctl list-unit-files mariadb.service 2>/dev/null | grep -q '^mariadb.service'; then
    systemctl enable --now mariadb
fi
if systemctl list-unit-files ssh.service 2>/dev/null | grep -q '^ssh.service'; then
    systemctl enable --now ssh
elif systemctl list-unit-files sshd.service 2>/dev/null | grep -q '^sshd.service'; then
    systemctl enable --now sshd
fi
for version in $(printf '%s' "$PHP_VERSIONS" | tr ',' ' '); do
    service="php${version}-fpm"
    if systemctl list-unit-files "${service}.service" 2>/dev/null | grep -q "^${service}.service"; then
        systemctl enable --now "$service"
    fi
done
systemctl enable --now nginx
systemctl reload nginx
systemctl enable r3panel-helper-boot.service
systemctl enable --now r3panel-queue.path
systemctl enable --now r3panel-cron.path
systemctl enable --now r3panel-helper.timer
systemctl enable --now r3panel.service
systemctl start r3panel-helper.service

echo "r3panel installed."
echo "  panel HTTPS : https://$(hostname -f 2>/dev/null || hostname):8443/"
echo "  config      : $CONFIG_PATH"
echo "  manifest    : $MANIFEST (use scripts/uninstall.sh to remove)"
echo '  next        : sudo r3panel user add siteadmin --role root   # prompts for the password'
