#!/bin/sh
# r3panel POSIX installer.
#
# Installs r3panel, embedded units/configuration/Adminer wrapper, pinned
# upstream Dufs/Adminer downloads with SHA-256 verification, a self-signed
# HTTPS panel endpoint on :8443, and records everything it creates in
# /etc/r3panel/install-manifest for scripts/uninstall.sh.
#
# Usage: ./scripts/install.sh [--bin-dir DIR] [--no-packages]
#                     [--cert FILE --key FILE] [--help]
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
CONFIG_PATH=/etc/r3panel/r3panel.conf
MANIFEST=/etc/r3panel/install-manifest
BIN_DIR=
WEB_DIR=
NO_PACKAGES=0
CERT_SRC=
KEY_SRC=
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
  --help, -h        show this help

Defaults: installs required apt packages, downloads pinned Adminer and Dufs
with verified SHA-256 checksums, writes all embedded configs and units, and
serves the panel over HTTPS on :8443 with a self-signed certificate when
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
        --help|-h) usage; exit 0 ;;
        *) usage >&2; fail "unknown option $1" ;;
    esac
    shift
done

[ "$(id -u)" -eq 0 ] || fail "run as root"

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
    php_packages=${R3PANEL_PHP_PACKAGES:-"php-fpm php-cli php-mysql"}
    packages="nginx mariadb-server cron openssh-server curl wget tar openssl ca-certificates bind9-dnsutils $php_packages"
    newly_installed=
    for pkg in $packages; do
        if ! dpkg-query -W -f='${Status}' "$pkg" 2>/dev/null | grep -q 'install ok installed'; then
            newly_installed="$newly_installed $pkg"
        fi
    done
    DEBIAN_FRONTEND=noninteractive apt-get update
    # shellcheck disable=SC2086
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends $packages
    for pkg in $newly_installed; do
        record package "$pkg"
    done
}

stage "checking host tools and packages"
install_packages
stage "installing system account and embedded assets"

for cmd in install systemctl useradd groupadd usermod getent sha256sum tar openssl; do
    command -v "$cmd" >/dev/null 2>&1 || fail "required command $cmd is missing"
done
if ! command -v curl >/dev/null 2>&1 && ! command -v wget >/dev/null 2>&1; then
    fail "curl or wget is required for pinned downloads"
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
    install -d -m 0755 /home
    record dir /home
fi
if [ ! -d /etc/r3panel ]; then
    install -d -m 0751 /etc/r3panel
    record dir /etc/r3panel
fi
chmod 0751 /etc/r3panel
ensure_dir /etc/r3panel/authorized_keys 0711 root:root dir
ensure_dir /etc/r3panel/tls 0700 root:root dir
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
ensure_dir /var/lib/r3panel-verified 0700 root:root dir
chown root:root /var/lib/r3panel-verified
record_line "data_dir|/var/lib/r3panel-verified"
ensure_dir /var/lib/r3panel-acme 0700 root:root dir
chown root:root /var/lib/r3panel-acme
record_line "data_dir|/var/lib/r3panel-acme"
ensure_dir /var/lib/r3panel-acme-www 0755 root:root dir
chown root:root /var/lib/r3panel-acme-www
record_line "data_dir|/var/lib/r3panel-acme-www"
ensure_dir /run/r3panel 0751 r3panel:r3panel-web dir
ensure_dir /run/r3panel/queue 0700 r3panel:r3panel-web dir
if [ ! -d /usr/local/libexec ]; then
    install -d -m 0755 /usr/local/libexec
    record dir /usr/local/libexec
fi

# Stop existing panel units before replacing binaries/config/state so a
# queued helper or timer cannot race the upgrade mid-write.
stage "stopping existing r3panel units"
if command -v systemctl >/dev/null 2>&1; then
    systemctl stop r3panel-queue.path r3panel-helper.timer \
        r3panel-helper.service r3panel.service r3panel-helper-boot.service \
        >/dev/null 2>&1 || true
fi

# Binaries and the pinned release trust anchor for r3panel-update.
stage "downloading pinned upstream assets"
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
[ -f "$SCRIPT_DIR/adminer.css" ] && [ ! -L "$SCRIPT_DIR/adminer.css" ] || fail "Adminer theme $SCRIPT_DIR/adminer.css is missing"
install -m 0644 -o root -g root "$SCRIPT_DIR/release-key.pub.pem" /etc/r3panel/release-key.pub.pem
record file /etc/r3panel/release-key.pub.pem

# Pinned upstream downloads: Dufs and Adminer.
download() {
    url=$1
    dest=$2
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$url" -o "$dest"
    else
        wget -qO "$dest" "$url"
    fi
}
verify_sha() {
    expected=$1
    file=$2
    actual=$(sha256sum "$file" | awk '{print $1}')
    [ "$actual" = "$expected" ] || fail "SHA-256 mismatch for $file"
}

DUFS_VERSION=0.47.0
case "$(uname -m)" in
    x86_64)
        DUFS_ASSET="dufs-v${DUFS_VERSION}-x86_64-unknown-linux-musl.tar.gz"
        DUFS_TAR_SHA=c715c44b195f6133ca0f47e6fdc8d6015ec64b7fd9ac8e1c578ca23a92206aa4
        DUFS_BIN_SHA=25d56e3feecf14face7b3216abcfafdf327800177a74b1e47e3e4e06df1483d7
        ;;
    aarch64|arm64)
        DUFS_ASSET="dufs-v${DUFS_VERSION}-aarch64-unknown-linux-musl.tar.gz"
        DUFS_TAR_SHA=faf1c961ad47c5d636b14956b6279e1278453517cd5d3c274d21d522b495800a
        DUFS_BIN_SHA=c9b6d24f7c81e73813b80c38ece3d8d2d13383bf353ecbf7811582f061716f5a
        ;;
    *) fail "unsupported architecture $(uname -m)" ;;
esac
download "https://github.com/sigoden/dufs/releases/download/v${DUFS_VERSION}/${DUFS_ASSET}" "$DL_TMP/$DUFS_ASSET"
verify_sha "$DUFS_TAR_SHA" "$DL_TMP/$DUFS_ASSET"
mkdir "$DL_TMP/dufs"
tar -xzf "$DL_TMP/$DUFS_ASSET" -C "$DL_TMP/dufs" dufs
[ -f "$DL_TMP/dufs/dufs" ] && [ ! -L "$DL_TMP/dufs/dufs" ] || fail "Dufs archive did not contain a regular binary"
verify_sha "$DUFS_BIN_SHA" "$DL_TMP/dufs/dufs"
install -m 0755 "$DL_TMP/dufs/dufs" /usr/bin/dufs
record file /usr/bin/dufs

ADMINER_VERSION=6.3.2
ADMINER_SHA=ce483970a327d069b1e07e979b1e5fe201f5ba831a6f133b16edb8e404fc8ee3
download "https://github.com/vrana/adminer/releases/download/v${ADMINER_VERSION}/adminer-${ADMINER_VERSION}.php" "$DL_TMP/adminer.php"
verify_sha "$ADMINER_SHA" "$DL_TMP/adminer.php"
install -m 0644 "$DL_TMP/adminer.php" /usr/share/r3panel/adminer.php
record file /usr/share/r3panel/adminer.php
install -m 0644 -o root -g root "$SCRIPT_DIR/adminer.css" /usr/share/r3panel/adminer.css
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
write_file /usr/share/r3panel/index.php 0644 root:root <<'__R3PANEL_EOF__'
<?php
/**
 * Root-owned r3panel Adminer wrapper.
 *
 * nginx authenticates the panel session (or Basic credentials) with
 * auth_request and sets R3PANEL_DB_USER from the username in the URL. The
 * user PHP-FPM pool runs as that Unix uid, so MariaDB's unix_socket
 * authentication accepts the account with an empty password. The wrapper
 * pins Adminer's login to that account and submits the prefilled login form
 * automatically, giving the panel a passwordless hand-off to Adminer.
 */

$r3panel_user = $_SERVER['R3PANEL_DB_USER'] ?? getenv('R3PANEL_DB_USER');
if (!is_string($r3panel_user) || !preg_match('/^[a-z][a-z0-9_]{1,31}$/', $r3panel_user)) {
    http_response_code(500);
    header('Content-Type: text/plain; charset=utf-8');
    exit("r3panel Adminer configuration error\n");
}

// Server-side block for panel-managed or unavailable Adminer actions. The
// stylesheet also hides these controls, and MariaDB grants remain the final
// security boundary (for example arbitrary SQL is still checked by MariaDB).
$r3panel_method = strtoupper((string) ($_SERVER['REQUEST_METHOD'] ?? 'GET'));
$r3panel_blocked = false;
foreach (['privileges', 'processlist', 'variables', 'status', 'user'] as $r3panel_key) {
    if (isset($_GET[$r3panel_key])) {
        $r3panel_blocked = true;
        break;
    }
}
if (isset($_GET['database']) && !isset($_GET['db'])) {
    $r3panel_blocked = true;
}
if ($r3panel_method === 'POST') {
    foreach (['kill', 'grant', 'revoke'] as $r3panel_key) {
        if (!empty($_POST[$r3panel_key])) {
            $r3panel_blocked = true;
            break;
        }
    }
    // Database deletion is a database-list/database-page POST; the same
    // parameter on a db/table page is a table/view/event drop.
    if (!empty($_POST['drop']) && (!isset($_GET['db']) || isset($_GET['database']))) {
        $r3panel_blocked = true;
    }
}
if ($r3panel_blocked) {
    http_response_code(403);
    header('Content-Type: text/plain; charset=utf-8');
    exit("r3panel: this Adminer action is disabled\n");
}

// Pin the login form and auth URL to the account derived from the panel URL.
$_GET['username'] = $r3panel_user;
if (isset($_GET['db'])) {
    if (!is_string($_GET['db']) || !preg_match('/^[a-z0-9][a-z0-9_]{0,63}$/', $_GET['db'])) {
        unset($_GET['db']);
    }
}

// Fetch a full explorer page of rows for the client-side table pagination.
if (isset($_GET['select']) && !isset($_GET['limit'])) {
    $_GET['limit'] = '100';
}

// Default new tables to InnoDB (the MySQL/MariaDB default storage engine)
// instead of Adminer's ambiguous "(engine)" placeholder.
if (empty($_COOKIE['adminer_engine'])) {
    $_COOKIE['adminer_engine'] = 'InnoDB';
}

function adminer_object()
{
    $user = $GLOBALS['r3panel_user'];
    return new class ($user) extends \Adminer\Adminer {
        private string $r3panel_user;

        public function __construct(string $user)
        {
            $this->r3panel_user = $user;
        }

        public function credentials()
        {
            return ['localhost', $this->r3panel_user, ''];
        }

        public function login($login, $password)
        {
            return $login === $this->r3panel_user;
        }

        public function loginForm(): void
        {
            parent::loginForm();
            echo \Adminer\script(
                "var f=document.querySelector('form[method=post]');"
                . "if(f&&!sessionStorage.getItem('r3panel_adminer_autologin')){"
                . "sessionStorage.setItem('r3panel_adminer_autologin','1');f.submit();}"
            );
        }

        public function head($dark = null)
        {
            echo \Adminer\script(<<<'JS'
(function () {
  var r3DocListeners = [];
  var r3WinListeners = [];
  var r3NavSeq = 0;
  var r3Prefetch = {};
  var r3LoadedScripts = {};
  var r3BaseGlobalsReady = false;
  var r3BootTimer = 0;
  var r3BootRoot = document.documentElement;
  r3BootRoot.classList.add('r3-booting');
  r3BootTimer = window.setTimeout(function () {
    r3BootRoot.classList.remove('r3-booting');
    r3BootTimer = 0;
  }, 2500);
  var r3CurrentScript = document.currentScript;
  var r3PageNonce = r3CurrentScript && r3CurrentScript.nonce ? r3CurrentScript.nonce : '';
  if (!r3PageNonce) {
    var r3NonceSource = document.querySelector('script[nonce]');
    r3PageNonce = r3NonceSource ? (r3NonceSource.nonce || r3NonceSource.getAttribute('nonce') || '') : '';
  }
  function r3OnDoc(type, fn, opts) {
    document.addEventListener(type, fn, opts);
    r3DocListeners.push([type, fn, opts]);
  }
  function r3OnWin(type, fn, opts) {
    window.addEventListener(type, fn, opts);
    r3WinListeners.push([type, fn, opts]);
  }
  function r3ClearUiListeners() {
    for (var i = 0; i < r3DocListeners.length; i++) {
      document.removeEventListener(r3DocListeners[i][0], r3DocListeners[i][1], r3DocListeners[i][2]);
    }
    r3DocListeners = [];
    for (var j = 0; j < r3WinListeners.length; j++) {
      window.removeEventListener(r3WinListeners[j][0], r3WinListeners[j][1], r3WinListeners[j][2]);
    }
    r3WinListeners = [];
  }
  function r3RecordLoadedScripts() {
    var scripts = document.scripts;
    for (var i = 0; i < scripts.length; i++) {
      if (scripts[i].src) r3LoadedScripts[scripts[i].src] = true;
    }
  }
  function r3IsAdminerUrl(url) {
    var base = location.pathname.substring(0, location.pathname.lastIndexOf('/') + 1);
    return url.origin === location.origin && url.pathname.indexOf(base) === 0;
  }
  function r3EligibleLink(link) {
    if (!link || link.nodeType !== 1) return null;
    if (link.target && link.target !== '_self') return null;
    if (link.hasAttribute('download') || link.hasAttribute('onclick') || link.hasAttribute('data-onclick')) return null;
    var href = link.getAttribute('href');
    if (!href || href.charAt(0) === '#' || /^(javascript|mailto|tel):/i.test(href)) return null;
    var url;
    try { url = new URL(link.href, location.href); } catch (error) { return null; }
    if (!r3IsAdminerUrl(url)) return null;
    if (url.pathname === location.pathname && url.search === location.search && url.hash) return null;
    return url;
  }
  function r3FetchPage(url) {
    var now = Date.now();
    var cached = r3Prefetch[url];
    if (cached && now - cached.time < 10000) return cached.promise;
    for (var key in r3Prefetch) {
      if (now - r3Prefetch[key].time > 10000) delete r3Prefetch[key];
    }
    var promise = fetch(url, {
      credentials: 'same-origin',
      headers: { 'X-Requested-With': 'r3panel-adminer' }
    }).then(function (response) {
      var type = response.headers.get('content-type') || '';
      if (!response.ok || type.indexOf('text/html') === -1) {
        return { ok: false, url: response.url || url, html: '' };
      }
      return response.text().then(function (html) {
        return { ok: true, url: response.url || url, html: html };
      });
    }).catch(function (error) {
      delete r3Prefetch[url];
      throw error;
    });
    r3Prefetch[url] = { time: now, promise: promise };
    return promise;
  }
  function r3ExecuteBodyScripts() {
    var scripts = Array.prototype.slice.call(document.body.querySelectorAll('script'));
    for (var i = 0; i < scripts.length; i++) {
      var old = scripts[i];
      if (!old.parentNode) continue;
      if (old.src) {
        if (r3LoadedScripts[old.src]) {
          old.parentNode.removeChild(old);
          continue;
        }
        var external = document.createElement('script');
        for (var a = 0; a < old.attributes.length; a++) {
          var attr = old.attributes[a];
          if (attr.name.toLowerCase() === 'nonce') continue;
          try { external.setAttribute(attr.name, attr.value); } catch (error) {}
        }
        external.src = old.src;
        external.async = false;
        external.nonce = r3PageNonce;
        r3LoadedScripts[old.src] = true;
        old.parentNode.replaceChild(external, old);
      } else {
        var inline = document.createElement('script');
        for (var b = 0; b < old.attributes.length; b++) {
          var inlineAttr = old.attributes[b];
          if (inlineAttr.name.toLowerCase() === 'nonce') continue;
          try { inline.setAttribute(inlineAttr.name, inlineAttr.value); } catch (error) {}
        }
        inline.nonce = r3PageNonce;
        var source = old.textContent;
        if (source.indexOf('const offlineMessage') !== -1 && r3BaseGlobalsReady) {
          old.parentNode.removeChild(old);
          continue;
        }
        if (source.indexOf('indexColumns') !== -1 && /^const indexColumns\s*=/m.test(source)) {
          var parsed = source.match(/^const indexColumns\s*=\s*([\s\S]*);\s*selectFieldChange\.call\(([\s\S]*)\);\s*$/m);
          if (parsed) {
            source = '(function(){var v=' + parsed[1] + ';try{if(typeof indexColumns!=="undefined"&&indexColumns&&typeof indexColumns==="object"){for(var k in indexColumns)delete indexColumns[k];for(var n in v)indexColumns[n]=v[n];}else{window.indexColumns=v;}}catch(e){window.indexColumns=v;}selectFieldChange.call(' + parsed[2] + ');})();';
          } else {
            source = '(function(){\n' + source + '\n})();';
          }
        } else if (/^(?:const|let)\s+/m.test(source)) {
          source = '(function(){\n' + source.replace(/^((?:const|let)\s+)(?=[A-Za-z_$])/gm, 'var ') + '\n})();';
        }
        inline.textContent = source;
        old.parentNode.replaceChild(inline, old);
      }
    }
  }
  function r3SwapDocument(doc, finalUrl, opts) {
    if (opts.push) {
      try {
        var currentState = Object.assign({}, history.state || {}, { r3Scroll: window.scrollY });
        history.replaceState(currentState, '', location.href);
        history.pushState({ r3Scroll: opts.scroll || 0 }, '', finalUrl);
      } catch (error) {}
    }
    r3ClearUiListeners();
    r3BootRoot.classList.remove('r3-sidebar-open');
    var cleanClass = (doc.body.className || '').split(/\s+/).filter(function (name) {
      return name && name.indexOf('r3-') !== 0;
    }).join(' ');
    document.body.className = cleanClass;
    while (document.body.firstChild) document.body.removeChild(document.body.firstChild);
    var fragment = document.createDocumentFragment();
    for (var i = 0; i < doc.body.childNodes.length; i++) {
      fragment.appendChild(document.importNode(doc.body.childNodes[i], true));
    }
    document.body.appendChild(fragment);
    document.title = doc.title;
    r3ExecuteBodyScripts();
    r3EnhanceUi();
    r3InitCreateTable();
    r3EnhanceTablePage();
    r3EnhanceDataGrid();
    r3RecordLoadedScripts();
    if (r3BootTimer) {
      window.clearTimeout(r3BootTimer);
      r3BootTimer = 0;
    }
    r3BootRoot.classList.remove('r3-booting');
    window.scrollTo(0, typeof opts.scroll === 'number' ? opts.scroll : 0);
  }
  function r3SoftNavigate(url, opts) {
    opts = opts || {};
    var seq = ++r3NavSeq;
    r3BootRoot.classList.add('r3-navigating');
    return r3FetchPage(url).then(function (page) {
      if (seq !== r3NavSeq) return true;
      if (!page.ok || !page.html) return false;
      var finalUrl;
      try { finalUrl = new URL(page.url); } catch (error) { return false; }
      if (!r3IsAdminerUrl(finalUrl)) return false;
      var doc = new DOMParser().parseFromString(page.html, 'text/html');
      if (!doc.getElementById('content') || !doc.getElementById('foot')) return false;
      r3SwapDocument(doc, finalUrl.href, opts);
      return true;
    }).then(function (ok) {
      if (seq === r3NavSeq) r3BootRoot.classList.remove('r3-navigating');
      if (ok === false) location.href = url;
    }).catch(function () {
      if (seq === r3NavSeq) r3BootRoot.classList.remove('r3-navigating');
      location.href = url;
    });
  }
  function r3HandleLinkClick(event) {
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    var target = event.target;
    var link = target && target.closest ? target.closest('a[href]') : null;
    var url = r3EligibleLink(link);
    if (!url) return;
    if (url.href === location.href) {
      event.preventDefault();
      return;
    }
    event.preventDefault();
    r3SoftNavigate(url.href, { push: true, scroll: 0 });
  }
  function r3HandlePrefetch(event) {
    var target = event.target;
    var link = target && target.closest ? target.closest('a[href]') : null;
    var url = r3EligibleLink(link);
    if (!url) return;
    r3FetchPage(url.href).catch(function () {});
  }
  function r3HandlePopState(event) {
    var url;
    try { url = new URL(location.href); } catch (error) { return; }
    if (!r3IsAdminerUrl(url)) {
      location.reload();
      return;
    }
    var scroll = event.state && typeof event.state.r3Scroll === 'number' ? event.state.r3Scroll : 0;
    r3SoftNavigate(location.href, { push: false, scroll: scroll });
  }

  document.addEventListener('click', r3HandleLinkClick);
  document.addEventListener('pointerdown', r3HandlePrefetch);
  document.addEventListener('focusin', r3HandlePrefetch);
  window.addEventListener('popstate', r3HandlePopState);
  function r3SimplifyTables(tables) {
    var items = tables.querySelectorAll('li');
    var count = 0;
    for (var i = 0; i < items.length; i++) {
      var select = items[i].querySelector('a.select');
      var structure = items[i].querySelector('a.structure');
      if (!select && !structure) continue;
      count++;
      var active = (select && select.classList.contains('active')) || (structure && structure.classList.contains('active'));
      if (select && structure) {
        var name = structure.textContent.trim();
        var structureActive = structure.classList.contains('active');
        select.textContent = name;
        select.title = 'Browse ' + name;
        select.className = 'r3-table-link' + (active ? ' active' : '');
        select.setAttribute('aria-label', 'Browse table ' + name);
        var editHref = structure.getAttribute('href') || '';
        try {
          var editUrl = new URL(editHref, location.href);
          editUrl.searchParams.delete('table');
          editUrl.searchParams.set('create', name);
          structure.setAttribute('href', editUrl.pathname + editUrl.search);
        } catch (error) {}
        structure.textContent = '';
        structure.title = 'Edit table ' + name;
        structure.setAttribute('aria-label', 'Edit table ' + name);
        structure.className = 'r3-table-structure r3-table-edit' + (structureActive ? ' active' : '');
      } else if (select) {
        select.className = 'r3-table-link' + (select.classList.contains('active') ? ' active' : '');
      } else if (structure) {
        structure.className = 'r3-table-link' + (structure.classList.contains('active') ? ' active' : '');
      }
    }
    return count;
  }

  function r3CreateSelect(select, options) {
    options = options || {};
    var wrap = document.createElement('div');
    wrap.className = 'r3-select' + (options.className ? ' ' + options.className : '');
    var button = document.createElement('button');
    button.type = 'button';
    button.className = 'r3-select-button';
    button.setAttribute('aria-haspopup', 'listbox');
    button.setAttribute('aria-expanded', 'false');
    if (options.label) button.setAttribute('aria-label', options.label);
    var valueSpan = document.createElement('span');
    valueSpan.className = 'r3-select-value';
    var chevron = document.createElement('span');
    chevron.className = 'r3-select-chevron';
    chevron.setAttribute('aria-hidden', 'true');
    button.appendChild(valueSpan);
    button.appendChild(chevron);
    var menu = document.createElement('div');
    menu.className = 'r3-select-menu';
    menu.setAttribute('role', 'listbox');
    menu.hidden = true;

    var placeholder = options.placeholder || '—';
    function labelOf(option) {
      var text = option ? (option.textContent || '').trim() : '';
      return text || placeholder;
    }
    function updateValue() {
      var option = select.options[select.selectedIndex];
      valueSpan.textContent = labelOf(option);
    }
    function close() {
      menu.hidden = true;
      button.setAttribute('aria-expanded', 'false');
      wrap.classList.remove('open');
    }
    function choose(value) {
      if (select.value !== value) {
        select.value = value;
        updateValue();
        select.dispatchEvent(new Event('change', { bubbles: true }));
      }
      close();
    }
    function appendOption(option) {
      if (options.skipEmpty && option.value === '') return;
      var item = document.createElement('button');
      item.type = 'button';
      item.className = 'r3-select-option';
      item.setAttribute('role', 'option');
      item.dataset.value = option.value;
      item.textContent = labelOf(option);
      if (option.value === select.value) {
        item.classList.add('selected');
        item.setAttribute('aria-selected', 'true');
      }
      item.addEventListener('click', function (event) {
        event.stopPropagation();
        choose(option.value);
      });
      menu.appendChild(item);
    }
    for (var i = 0; i < select.children.length; i++) {
      var child = select.children[i];
      if (child.tagName === 'OPTGROUP') {
        var group = document.createElement('div');
        group.className = 'r3-select-group';
        group.textContent = child.label;
        menu.appendChild(group);
        for (var j = 0; j < child.children.length; j++) appendOption(child.children[j]);
      } else if (child.tagName === 'OPTION') {
        appendOption(child);
      }
    }
    updateValue();
    button.addEventListener('click', function (event) {
      event.stopPropagation();
      var open = menu.hidden;
      var others = document.querySelectorAll('.r3-select.open');
      for (var k = 0; k < others.length; k++) {
        if (others[k] === wrap) continue;
        others[k].classList.remove('open');
        var otherMenu = others[k].querySelector('.r3-select-menu');
        if (otherMenu) otherMenu.hidden = true;
        var otherButton = others[k].querySelector('.r3-select-button');
        if (otherButton) otherButton.setAttribute('aria-expanded', 'false');
      }
      menu.hidden = !open;
      button.setAttribute('aria-expanded', open ? 'true' : 'false');
      wrap.classList.toggle('open', open);
    });
    menu.addEventListener('click', function (event) { event.stopPropagation(); });
    r3OnDoc('click', function (event) {
      if (!wrap.contains(event.target)) close();
    });
    r3OnDoc('keydown', function (event) {
      if (event.key === 'Escape') close();
    });
    select.addEventListener('change', updateValue);
    wrap.appendChild(button);
    wrap.appendChild(menu);
    return wrap;
  }

  function r3EnhanceLanguage(langForm) {
    if (!langForm || langForm.dataset.r3Lang === '1') return;
    langForm.dataset.r3Lang = '1';
    var lang = langForm.querySelector('#lang');
    if (!lang) return;
    var select = lang.querySelector('select[name="lang"]');
    if (!select) return;
    var nativeLabel = select.closest('label');
    if (nativeLabel) nativeLabel.classList.add('r3-native-select');
    lang.classList.add('r3-lang-row');
    var label = document.createElement('span');
    label.className = 'r3-dropdown-label';
    label.textContent = 'Language';
    lang.appendChild(label);
    lang.appendChild(r3CreateSelect(select, { className: 'r3-lang-select', label: 'Language', placeholder: 'Language' }));
  }

  function r3EnhanceDbForm(dbForm) {
    if (!dbForm || dbForm.dataset.r3Db === '1') return;
    dbForm.dataset.r3Db = '1';
    dbForm.classList.add('r3-db-form');
    var select = dbForm.querySelector('select[name="db"]');
    if (!select) return;
    var label = select.closest('label');
    if (label) label.classList.add('r3-native-select');
    var prefix = document.createElement('span');
    prefix.className = 'r3-db-label';
    prefix.textContent = 'Database:';
    dbForm.appendChild(prefix);
    dbForm.appendChild(r3CreateSelect(select, { className: 'r3-db-select', label: 'Database', placeholder: 'Select database', skipEmpty: true }));
  }

  function r3BuildSidebar(foot, content, actions, tables, logins) {
    var sidebar = document.createElement('aside');
    sidebar.id = 'r3-sidebar';
    sidebar.className = 'r3-sidebar';
    sidebar.setAttribute('aria-label', 'Database navigation');

    var tools = document.createElement('div');
    tools.className = 'r3-sidebar-tools';
    var searchBox = document.createElement('div');
    searchBox.className = 'r3-sidebar-search';
    var searchIcon = document.createElement('span');
    searchIcon.className = 'r3-sidebar-search-icon';
    searchIcon.setAttribute('aria-hidden', 'true');
    var searchInput = document.createElement('input');
    searchInput.type = 'search';
    searchInput.placeholder = 'Search tables';
    searchInput.setAttribute('aria-label', 'Search tables');
    searchBox.appendChild(searchIcon);
    searchBox.appendChild(searchInput);

    var refresh = document.createElement('button');
    refresh.type = 'button';
    refresh.className = 'r3-icon-button r3-sidebar-refresh';
    refresh.title = 'Refresh';
    refresh.setAttribute('aria-label', 'Refresh');
    refresh.addEventListener('click', function () { location.reload(); });
    searchBox.appendChild(refresh);

    var actionLinks = actions ? Array.prototype.slice.call(actions.querySelectorAll('a')) : [];
    var newLinks = [];
    actionLinks.forEach(function (link) {
      var href = link.getAttribute('href') || '';
      var label = link.textContent.trim();
      if (href.indexOf('create=') !== -1) label = 'New table';
      else if (href.indexOf('sql=') !== -1) label = 'New query';
      else if (href.indexOf('import=') !== -1) label = 'Import';
      else if (href.indexOf('dump=') !== -1 || href.indexOf('export=') !== -1) label = 'Export';
      link.textContent = label;
      link.classList.add('r3-action-link');
      newLinks.push(link);
    });

    if (newLinks.length) {
      var newMenu = document.createElement('div');
      newMenu.className = 'r3-new-menu';
      var newButton = document.createElement('button');
      newButton.type = 'button';
      newButton.className = 'r3-new-button';
      newButton.setAttribute('aria-haspopup', 'menu');
      newButton.setAttribute('aria-expanded', 'false');
      newButton.setAttribute('aria-label', 'More actions');
      newButton.title = 'Actions';
      newButton.innerHTML = '<span class="r3-new-ellipsis" aria-hidden="true">…</span>';
      var newList = document.createElement('div');
      newList.className = 'r3-new-menu-list';
      newList.setAttribute('role', 'menu');
      newList.hidden = true;
      newLinks.forEach(function (link) { newList.appendChild(link); });
      newButton.addEventListener('click', function (event) {
        event.stopPropagation();
        var open = newList.hidden;
        newList.hidden = !open;
        newButton.setAttribute('aria-expanded', open ? 'true' : 'false');
        newMenu.classList.toggle('open', open);
      });
      r3OnDoc('click', function (event) {
        if (!newMenu.contains(event.target)) {
          newList.hidden = true;
          newButton.setAttribute('aria-expanded', 'false');
          newMenu.classList.remove('open');
        }
      });
      r3OnDoc('keydown', function (event) {
        if (event.key === 'Escape') {
          newList.hidden = true;
          newButton.setAttribute('aria-expanded', 'false');
          newMenu.classList.remove('open');
        }
      });
      newMenu.appendChild(newButton);
      newMenu.appendChild(newList);
      searchBox.appendChild(newMenu);
    }
    tools.appendChild(searchBox);
    sidebar.appendChild(tools);

    var tableCount = tables ? r3SimplifyTables(tables) : 0;
    var empty = document.createElement('div');
    empty.className = 'r3-sidebar-empty';
    empty.hidden = true;
    if (tables) {
      if (tableCount === 0) {
        tables.hidden = true;
        empty.textContent = 'No tables in this database.';
        empty.hidden = false;
      }
      var section = document.createElement('div');
      section.className = 'r3-sidebar-section';
      var sectionToggle = document.createElement('button');
      sectionToggle.type = 'button';
      sectionToggle.className = 'r3-sidebar-section-toggle';
      sectionToggle.setAttribute('aria-expanded', 'true');
      sectionToggle.innerHTML = '<span>Tables</span><span class="r3-count">' + tableCount + '</span>';
      var sectionBody = document.createElement('div');
      sectionBody.className = 'r3-sidebar-section-body';
      sectionBody.appendChild(tables);
      sectionBody.appendChild(empty);
      sectionToggle.addEventListener('click', function () {
        var collapsed = section.classList.toggle('collapsed');
        sectionToggle.setAttribute('aria-expanded', collapsed ? 'false' : 'true');
      });
      section.appendChild(sectionToggle);
      section.appendChild(sectionBody);
      sidebar.appendChild(section);
    }
    if (logins) {
      var loginSection = document.createElement('div');
      loginSection.className = 'r3-sidebar-section r3-sidebar-logins';
      var loginToggle = document.createElement('button');
      loginToggle.type = 'button';
      loginToggle.className = 'r3-sidebar-section-toggle';
      loginToggle.setAttribute('aria-expanded', 'true');
      loginToggle.innerHTML = '<span>Logins</span>';
      var loginBody = document.createElement('div');
      loginBody.className = 'r3-sidebar-section-body';
      loginBody.appendChild(logins);
      loginToggle.addEventListener('click', function () {
        var collapsed = loginSection.classList.toggle('collapsed');
        loginToggle.setAttribute('aria-expanded', collapsed ? 'false' : 'true');
      });
      loginSection.appendChild(loginToggle);
      loginSection.appendChild(loginBody);
      sidebar.appendChild(loginSection);
    }

    if (tables) {
      searchInput.addEventListener('input', function () {
        var query = searchInput.value.trim().toLowerCase();
        var items = tables.querySelectorAll('li');
        var shown = 0;
        for (var i = 0; i < items.length; i++) {
          var match = !query || (items[i].textContent || '').toLowerCase().indexOf(query) !== -1;
          items[i].hidden = !match;
          if (match) shown++;
        }
        if (tableCount === 0) {
          empty.textContent = 'No tables in this database.';
        } else if (shown === 0) {
          empty.textContent = 'No matching tables.';
        }
        empty.hidden = tableCount !== 0 && shown !== 0;
      });
    }

    var backdrop = document.createElement('div');
    backdrop.className = 'r3-sidebar-backdrop';
    backdrop.addEventListener('click', function () {
      document.body.classList.remove('r3-sidebar-open');
    });
    document.body.appendChild(backdrop);
    document.body.insertBefore(sidebar, content);
    document.body.classList.add('r3-has-sidebar');
  }

  function r3BuildUserMenu(menu, logout, langForm, donation) {
    if (!logout) return;
    var userWrap = document.createElement('div');
    userWrap.className = 'r3-user-menu';
    logout.classList.add('r3-user-trigger');
    logout.setAttribute('role', 'button');
    logout.setAttribute('tabindex', '0');
    logout.setAttribute('aria-haspopup', 'menu');
    logout.setAttribute('aria-expanded', 'false');
    var logoutInput = logout.querySelector('#logout');
    if (logoutInput) logoutInput.remove();
    var hiddenInputs = logout.querySelectorAll('input[type="hidden"]');
    for (var i = 0; i < hiddenInputs.length; i++) hiddenInputs[i].remove();
    var dropdown = document.createElement('div');
    dropdown.className = 'r3-user-dropdown';
    dropdown.setAttribute('role', 'menu');
    dropdown.hidden = true;
    if (langForm) {
      langForm.classList.add('r3-dropdown-row');
      dropdown.appendChild(langForm);
    }
    if (donation) {
      donation.classList.add('r3-dropdown-link');
      donation.textContent = '♥ Donate to Adminer';
      dropdown.appendChild(donation);
    }
    userWrap.appendChild(logout);
    userWrap.appendChild(dropdown);
    menu.appendChild(userWrap);
    var toggleUser = function (open) {
      var next = typeof open === 'boolean' ? open : dropdown.hidden;
      dropdown.hidden = !next;
      logout.setAttribute('aria-expanded', next ? 'true' : 'false');
      userWrap.classList.toggle('open', next);
    };
    logout.addEventListener('click', function () { toggleUser(); });
    logout.addEventListener('keydown', function (event) {
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        toggleUser();
      }
    });
    r3OnDoc('click', function (event) {
      if (!userWrap.contains(event.target)) toggleUser(false);
    });
    r3OnDoc('keydown', function (event) {
      if (event.key === 'Escape') toggleUser(false);
    });
  }

  function r3EnhanceUi() {
    var menu = document.getElementById('menu');
    var foot = document.getElementById('foot');
    var content = document.getElementById('content');
    if (!menu || !foot || !content || menu.dataset.r3Ready === '1') return;
    menu.dataset.r3Ready = '1';
    var h1 = menu.querySelector('h1');
    if (h1) {
      var logoLink = h1.querySelector('#h1');
      if (logoLink) {
        logoLink.removeAttribute('href');
        logoLink.removeAttribute('target');
        logoLink.removeAttribute('rel');
        logoLink.setAttribute('role', 'img');
      }
      var versionLink = h1.querySelector('#version');
      if (versionLink) {
        versionLink.removeAttribute('href');
        versionLink.removeAttribute('target');
        versionLink.removeAttribute('rel');
      }
    }
    var dbForm = null;
    var langForm = null;
    var actions = menu.querySelector('p.links');
    var forms = menu.querySelectorAll(':scope > form');
    for (var i = 0; i < forms.length; i++) {
      if (forms[i].querySelector('#lang')) langForm = forms[i];
      else if (forms[i].querySelector('#dbs')) dbForm = forms[i];
    }
    var tables = document.getElementById('tables');
    var logins = document.getElementById('logins');
    if (logins && !logins.querySelector('a')) logins = null;
    var logoutForm = null;
    for (var j = 0; j < foot.children.length; j++) {
      if (foot.children[j].tagName === 'FORM') {
        logoutForm = foot.children[j];
        break;
      }
    }
    var logout = logoutForm ? logoutForm.querySelector('.logout') : null;
    var donation = logoutForm ? logoutForm.querySelector('#donation') : null;

    if (langForm) r3EnhanceLanguage(langForm);
    if (dbForm) r3EnhanceDbForm(dbForm);
    if (logoutForm && logoutForm.querySelector('#logout')) logoutForm.querySelector('#logout').remove();

    var hasSidebar = !!(dbForm || tables || actions || logins);
    if (hasSidebar) r3BuildSidebar(foot, content, actions, tables, logins);

    while (menu.firstChild) menu.removeChild(menu.firstChild);
    var headerLeft = document.createElement('div');
    headerLeft.className = 'r3-header-left';
    if (hasSidebar) {
      var toggle = document.createElement('button');
      toggle.type = 'button';
      toggle.className = 'r3-sidebar-toggle';
      toggle.title = 'Toggle sidebar';
      toggle.setAttribute('aria-label', 'Toggle sidebar');
      toggle.setAttribute('aria-controls', 'r3-sidebar');
      toggle.innerHTML = '<span class="r3-sidebar-toggle-icon" aria-hidden="true"></span>';
      var applyToggleState = function () {
        var mobile = window.matchMedia('(max-width: 900px)').matches;
        var open = mobile ? document.body.classList.contains('r3-sidebar-open') : !document.body.classList.contains('r3-sidebar-collapsed');
        toggle.setAttribute('aria-expanded', open ? 'true' : 'false');
      };
      try {
        if (localStorage.getItem('r3AdminerSidebarCollapsed') === '1') {
          document.body.classList.add('r3-sidebar-collapsed');
        }
      } catch (error) {}
      toggle.addEventListener('click', function () {
        if (window.matchMedia('(max-width: 900px)').matches) {
          document.body.classList.toggle('r3-sidebar-open');
        } else {
          var collapsed = document.body.classList.toggle('r3-sidebar-collapsed');
          try { localStorage.setItem('r3AdminerSidebarCollapsed', collapsed ? '1' : '0'); } catch (error) {}
        }
        applyToggleState();
      });
      r3OnWin('resize', applyToggleState);
      r3OnDoc('keydown', function (event) {
        if (event.key === 'Escape' && document.body.classList.contains('r3-sidebar-open')) {
          document.body.classList.remove('r3-sidebar-open');
          applyToggleState();
        }
      });
      headerLeft.appendChild(toggle);
      applyToggleState();
    }
    if (h1) headerLeft.appendChild(h1);
    if (dbForm) headerLeft.appendChild(dbForm);
    menu.appendChild(headerLeft);

    if (logout) {
      r3BuildUserMenu(menu, logout, langForm, donation);
    } else if (langForm) {
      langForm.classList.add('r3-login-lang');
      menu.appendChild(langForm);
    }
    if (logoutForm) logoutForm.remove();
    if (actions && actions.parentNode) actions.parentNode.removeChild(actions);
  }

  function r3EnhanceTablePage() {
    var content = document.getElementById('content');
    if (!content || content.dataset.r3TablePage === '1') return;
    var actionBar = null;
    var children = Array.prototype.slice.call(content.children);
    for (var i = 0; i < children.length; i++) {
      if (children[i].tagName === 'P' && children[i].classList.contains('links')) {
        actionBar = children[i];
        break;
      }
    }
    if (!actionBar) return;
    var links = Array.prototype.slice.call(actionBar.querySelectorAll(':scope > a'));
    if (!links.length) return;
    var selectLink = null;
    var structureLink = null;
    var addRowLink = null;
    links.forEach(function (link) {
      var href = link.getAttribute('href') || '';
      if (!selectLink && /[?&]select=/.test(href)) selectLink = link;
      else if (!structureLink && /[?&]table=/.test(href)) structureLink = link;
      else if (!addRowLink && /[?&]edit=/.test(href)) addRowLink = link;
    });
    if (!selectLink && !structureLink) return;
    content.dataset.r3TablePage = '1';
    content.r3AddRowHref = addRowLink ? (addRowLink.getAttribute('href') || '') : '';

    var h2 = content.querySelector(':scope > h2');
    if (h2 && h2.parentNode) h2.parentNode.removeChild(h2);
    actionBar.parentNode.removeChild(actionBar);

    var sectionPanels = [];
    var structurePanel = null;
    children = Array.prototype.slice.call(content.children);
    for (var j = 0; j < children.length; j++) {
      var child = children[j];
      if (child.tagName !== 'DIV') continue;
      if (child.classList.contains('scrollable') && !structurePanel) {
        structurePanel = child;
        continue;
      }
      var h3 = child.querySelector(':scope > h3');
      if (!h3) continue;
      var key = h3.id === 'foreign-keys' ? 'foreign' : h3.id;
      if (key === 'indexes' || key === 'foreign' || key === 'checks' || key === 'triggers') {
        sectionPanels.push({ key: key, panel: child, heading: h3 });
      }
    }
    if (!sectionPanels.length || !structurePanel) return;

    structurePanel.classList.add('r3-structure-panel', 'r3-structure-section-panel');
    var structureTable = structurePanel.querySelector('table');
    var columnCount = structureTable ? structureTable.querySelectorAll('tbody tr').length : 0;
    if (structureTable) structureTable.classList.add('r3-structure-grid');

    var labels = {
      indexes: 'Indexes',
      foreign: 'Foreign keys',
      checks: 'Checks',
      triggers: 'Triggers'
    };
    var empties = {
      indexes: 'No secondary indexes defined.',
      foreign: 'No foreign keys defined.',
      checks: 'No checks defined.',
      triggers: 'No triggers defined.'
    };
    var sectionLabels = {
      indexes: 'Manage indexes',
      foreign: 'Add foreign key',
      checks: 'Add check',
      triggers: 'Add trigger'
    };
    var allPanels = [{ key: 'columns', label: 'Columns', count: columnCount, panel: structurePanel }];
    sectionPanels.forEach(function (item) {
      var count = item.panel.querySelectorAll('table tr, ul li').length;
      item.panel.classList.add('r3-structure-section-panel');
      item.heading.hidden = true;
      var panelLinks = item.panel.querySelectorAll('p.links a');
      for (var k = 0; k < panelLinks.length; k++) {
        panelLinks[k].textContent = sectionLabels[item.key] || panelLinks[k].textContent;
        panelLinks[k].classList.add('r3-panel-action');
      }
      if (!item.panel.querySelector('table, ul, ol')) {
        var empty = document.createElement('p');
        empty.className = 'r3-panel-empty';
        empty.textContent = empties[item.key] || 'No entries.';
        item.panel.insertBefore(empty, item.panel.firstChild);
      }
      allPanels.push({ key: item.key, label: labels[item.key], count: count, panel: item.panel });
    });

    var subTabs = document.createElement('div');
    subTabs.className = 'r3-section-tabs';
    subTabs.setAttribute('role', 'tablist');
    subTabs.setAttribute('aria-label', 'Table structure sections');
    var activeKey = 'columns';
    for (var h = 0; h < allPanels.length; h++) {
      if (location.hash === '#' + (allPanels[h].key === 'foreign' ? 'foreign-keys' : allPanels[h].key)) {
        activeKey = allPanels[h].key;
      }
    }
    function selectSection(key) {
      activeKey = key;
      for (var p = 0; p < allPanels.length; p++) {
        var entry = allPanels[p];
        var isActive = entry.key === key;
        entry.panel.hidden = !isActive;
        var btn = subTabs.querySelector('button[data-r3-section="' + entry.key + '"]');
        if (btn) {
          btn.classList.toggle('active', isActive);
          btn.setAttribute('aria-selected', isActive ? 'true' : 'false');
        }
      }
    }
    allPanels.forEach(function (entry) {
      var btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'r3-section-tab';
      btn.dataset.r3Section = entry.key;
      btn.setAttribute('role', 'tab');
      btn.appendChild(document.createTextNode(entry.label));
      var badge = document.createElement('span');
      badge.className = 'r3-count';
      badge.textContent = String(entry.count);
      btn.appendChild(badge);
      btn.addEventListener('click', function () { selectSection(entry.key); });
      subTabs.appendChild(btn);
    });
    structurePanel.parentNode.insertBefore(subTabs, structurePanel);
    selectSection(activeKey);
  }

  function r3EnhanceFilterForm(form, addRowHref) {
    if (!form || form.dataset.r3Filter === '1') return;
    form.dataset.r3Filter = '1';
    var fieldsets = Array.prototype.slice.call(form.querySelectorAll(':scope > fieldset'));
    var submit = form.querySelector('input[type="submit"]');
    if (submit) {
      submit.value = 'Apply';
      submit.classList.add('r3-apply-button');
    }
    var limitInput = form.querySelector('input[name="limit"]');
    var limitFieldset = limitInput ? limitInput.closest('fieldset') : null;
    var submitFieldset = submit ? submit.closest('fieldset') : null;
    var params = new URLSearchParams(location.search);
    var active = 0;
    params.forEach(function (value, key) {
      if (/^where\[.*\]\[val\]$/.test(key) && value.trim() !== '') active++;
      else if (/^order\[/.test(key) && value.trim() !== '') active++;
      else if (/^columns\[/.test(key) && value.trim() !== '') active++;
    });
    if (params.get('text_length') && params.get('text_length') !== '100') active++;

    var advanced = [];
    fieldsets.forEach(function (fs) {
      if (submit && fs.contains(submit)) return;
      if (limitFieldset && fs === limitFieldset) return;
      advanced.push(fs);
    });

    var toolbar = document.createElement('div');
    toolbar.className = 'r3-data-toolbar';
    var searchWrap = document.createElement('label');
    searchWrap.className = 'r3-data-search';
    var searchIcon = document.createElement('span');
    searchIcon.className = 'r3-data-search-icon';
    searchIcon.setAttribute('aria-hidden', 'true');
    var searchInput = document.createElement('input');
    searchInput.type = 'search';
    searchInput.className = 'r3-data-search-input';
    searchInput.placeholder = 'Search all columns';
    searchInput.setAttribute('aria-label', 'Search all columns');
    searchInput.autocomplete = 'off';
    searchWrap.appendChild(searchIcon);
    searchWrap.appendChild(searchInput);
    toolbar.appendChild(searchWrap);

    if (addRowHref) {
      var addRow = document.createElement('a');
      addRow.className = 'r3-add-row-button';
      addRow.href = addRowHref;
      addRow.textContent = 'Add row';
      addRow.title = 'Insert a new row';
      toolbar.appendChild(addRow);
    }

    var spacer = document.createElement('span');
    spacer.className = 'r3-data-toolbar-spacer';
    toolbar.appendChild(spacer);

    var toggleButton = null;
    if (advanced.length) {
      toggleButton = document.createElement('button');
      toggleButton.type = 'button';
      toggleButton.className = 'r3-filter-toggle';
      toggleButton.setAttribute('aria-expanded', 'false');
      toggleButton.innerHTML = '<span class="r3-filter-toggle-icon" aria-hidden="true"></span><span>Filters</span>';
      if (active > 0) {
        toggleButton.classList.add('active');
        var badge = document.createElement('span');
        badge.className = 'r3-filter-badge';
        badge.textContent = String(active);
        toggleButton.appendChild(badge);
      }
      toolbar.appendChild(toggleButton);
    }
    if (submit) toolbar.appendChild(submit);
    form.appendChild(toolbar);
    if (submitFieldset && submitFieldset.parentNode) submitFieldset.parentNode.removeChild(submitFieldset);

    if (limitInput) {
      limitInput.type = 'hidden';
      if (limitFieldset && limitFieldset.parentNode) limitFieldset.parentNode.removeChild(limitFieldset);
      form.appendChild(limitInput);
    }

    var panel = null;
    if (advanced.length) {
      panel = document.createElement('div');
      panel.className = 'r3-filter-panel';
      panel.hidden = active === 0;
      advanced.forEach(function (fs) {
        var link = fs.querySelector('legend a.toggle');
        if (link && link.textContent.trim() === 'Select') link.textContent = 'Columns';
        panel.appendChild(fs);
      });
      form.appendChild(panel);
    }

    var nativeSearch = form.querySelector('input[name="where[0][val]"]');
    var nativeCol = form.querySelector('select[name="where[0][col]"]');
    var nativeOp = form.querySelector('select[name="where[0][op]"]');
    if (nativeSearch) searchInput.value = nativeSearch.value || '';
    function applyAllColumnSearch() {
      if (!nativeSearch) return;
      nativeSearch.value = searchInput.value;
      if (nativeCol) nativeCol.value = '';
      if (nativeOp) {
        for (var i = 0; i < nativeOp.options.length; i++) {
          if (nativeOp.options[i].value === 'LIKE %%') {
            nativeOp.value = 'LIKE %%';
            break;
          }
        }
      }
    }
    if (nativeOp && (!nativeSearch || !nativeSearch.value)) {
      if (nativeCol) nativeCol.value = '';
      for (var j = 0; j < nativeOp.options.length; j++) {
        if (nativeOp.options[j].value === 'LIKE %%') {
          nativeOp.value = 'LIKE %%';
          break;
        }
      }
    }
    if (nativeSearch) {
      searchInput.addEventListener('input', function () {
        if (searchInput.value.trim() === '') nativeSearch.value = '';
        else applyAllColumnSearch();
      });
      nativeSearch.addEventListener('input', function () {
        searchInput.value = nativeSearch.value || '';
      });
    }
    if (toggleButton && panel) {
      toggleButton.setAttribute('aria-expanded', panel.hidden ? 'false' : 'true');
      toggleButton.addEventListener('click', function () {
        var open = panel.hidden;
        panel.hidden = !open;
        toggleButton.setAttribute('aria-expanded', open ? 'true' : 'false');
      });
    }
    form.addEventListener('submit', function (event) {
      if (searchInput.value.trim() !== '') applyAllColumnSearch();
      if ((form.getAttribute('method') || '').toLowerCase() === 'post') return;
      event.preventDefault();
      var query = new URLSearchParams(new FormData(form)).toString();
      var target = new URL(location.href);
      target.search = query;
      target.hash = '';
      r3SoftNavigate(target.href, { push: true, scroll: 0 });
    });
  }

  function r3EnhanceDataGrid() {
    var content = document.getElementById('content');
    if (!content || content.dataset.r3DataWorkspace === '1') return;
    var filterForm = null;
    var resultForm = null;
    var queryLine = null;
    var children = Array.prototype.slice.call(content.children);
    for (var i = 0; i < children.length; i++) {
      var node = children[i];
      if (node.tagName === 'FORM' && node.id === 'form') filterForm = node;
      else if (node.tagName === 'P' && node.querySelector(':scope > code.sql')) queryLine = node;
      else if (node.tagName === 'FORM' && (node.getAttribute('method') || '').toLowerCase() === 'post' &&
        (node.querySelector('#table') || node.querySelector('.footer') || node.querySelector('.message'))) {
        resultForm = node;
      }
    }
    if (!filterForm || !resultForm) return;
    content.dataset.r3DataWorkspace = '1';

    var workspace = document.createElement('div');
    workspace.className = 'r3-data-workspace';
    content.insertBefore(workspace, filterForm);
    filterForm.classList.add('r3-filter-form');
    r3EnhanceFilterForm(filterForm, content.r3AddRowHref || '');
    workspace.appendChild(filterForm);
    if (queryLine && queryLine.parentNode) queryLine.parentNode.removeChild(queryLine);
    resultForm.classList.add('r3-result-form');
    workspace.appendChild(resultForm);

    var paragraphs = resultForm.querySelectorAll('p');
    for (var p = 0; p < paragraphs.length; p++) {
      if (paragraphs[p].querySelector('a[href="#import"]')) {
        paragraphs[p].parentNode.removeChild(paragraphs[p]);
      }
    }
    var footer = resultForm.querySelector('.footer');
    if (footer) {
      var fieldsets = Array.prototype.slice.call(footer.querySelectorAll('fieldset'));
      var kept = 0;
      for (var f = 0; f < fieldsets.length; f++) {
        if (fieldsets[f].querySelector('input[name="edit"], input[name="clone"], input[name="delete"]')) {
          kept++;
        } else {
          fieldsets[f].parentNode.removeChild(fieldsets[f]);
        }
      }
      if (kept) footer.classList.add('r3-result-footer');
      else {
        footer.parentNode.removeChild(footer);
        footer = null;
      }
    }

    var table = document.getElementById('table');
    if (!table || !table.querySelector('tbody td[id^="val["]')) {
      var message = resultForm.querySelector('.message');
      if (message) {
        message.classList.add('r3-data-empty');
        if (/^No rows\.?$/i.test(message.textContent.trim())) message.textContent = 'No rows in this table.';
      }
      return;
    }

    table.classList.add('r3-data-grid');
    var wrap = table.closest('.scrollable');
    if (wrap) wrap.classList.add('r3-data-grid-wrap');
    var rows = Array.prototype.slice.call(table.querySelectorAll('tbody tr'));
    for (var r = 0; r < rows.length; r++) {
      var row = rows[r];
      var firstCell = row.querySelector('td:first-child');
      if (firstCell) firstCell.dataset.r3Row = String(r + 1);
      var edit = row.querySelector('a.edit');
      var href = edit ? edit.getAttribute('href') : '';
      var cells = row.children;
      for (var c = 0; c < cells.length; c++) {
        var cell = cells[c];
        if (cell.tagName !== 'TD') continue;
        if (!cell.id || cell.id.indexOf('val[') !== 0) continue;
        cell.classList.add('r3-data-cell');
        cell.title = 'Click to edit row';
        if (href) {
          cell.setAttribute('data-r3-edit-href', href);
          cell.tabIndex = 0;
        }
      }
    }
    table.addEventListener('click', function (event) {
      var cell = event.target && event.target.closest ? event.target.closest('td.r3-data-cell') : null;
      if (!cell) return;
      if (event.target.closest('a, button, input, select, textarea, label')) return;
      if (window.getSelection && String(window.getSelection()).length) return;
      if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      var href = cell.getAttribute('data-r3-edit-href');
      if (href) r3SoftNavigate(new URL(href, location.href).href, { push: true, scroll: 0 });
    });
    table.addEventListener('keydown', function (event) {
      if (event.key !== 'Enter') return;
      var cell = event.target && event.target.closest ? event.target.closest('td.r3-data-cell') : null;
      if (!cell) return;
      var href = cell.getAttribute('data-r3-edit-href');
      if (href) {
        event.preventDefault();
        r3SoftNavigate(new URL(href, location.href).href, { push: true, scroll: 0 });
      }
    });

    var pageSize = 25;
    var currentPage = 0;
    var pagination = document.createElement('div');
    pagination.className = 'r3-data-pagination';
    var info = document.createElement('span');
    info.className = 'r3-pagination-info';
    var controls = document.createElement('div');
    controls.className = 'r3-pagination-controls';
    var sizeLabel = document.createElement('label');
    sizeLabel.className = 'r3-page-size';
    sizeLabel.appendChild(document.createTextNode('Rows per page'));
    var sizeSelect = document.createElement('select');
    sizeSelect.setAttribute('aria-label', 'Rows per page');
    [25, 50, 100].forEach(function (size) {
      var option = document.createElement('option');
      option.value = String(size);
      option.textContent = String(size);
      sizeSelect.appendChild(option);
    });
    sizeLabel.appendChild(sizeSelect);
    var nav = document.createElement('span');
    nav.className = 'r3-page-nav';
    var prev = document.createElement('button');
    prev.type = 'button';
    prev.className = 'r3-page-button r3-page-prev';
    prev.title = 'Previous page';
    prev.setAttribute('aria-label', 'Previous page');
    prev.innerHTML = '<span aria-hidden="true">\u2039</span>';
    var pageNumbers = document.createElement('span');
    pageNumbers.className = 'r3-page-numbers';
    var next = document.createElement('button');
    next.type = 'button';
    next.className = 'r3-page-button r3-page-next';
    next.title = 'Next page';
    next.setAttribute('aria-label', 'Next page');
    next.innerHTML = '<span aria-hidden="true">\u203a</span>';
    nav.appendChild(prev);
    nav.appendChild(pageNumbers);
    nav.appendChild(next);
    controls.appendChild(sizeLabel);
    controls.appendChild(nav);
    pagination.appendChild(info);
    pagination.appendChild(controls);
    if (footer && footer.parentNode === resultForm) resultForm.insertBefore(pagination, footer);
    else resultForm.appendChild(pagination);

    function addPageButton(page) {
      var btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'r3-page-number' + (page === currentPage ? ' active' : '');
      btn.textContent = String(page + 1);
      if (page === currentPage) btn.setAttribute('aria-current', 'page');
      btn.addEventListener('click', function () {
        currentPage = page;
        renderPage();
      });
      pageNumbers.appendChild(btn);
    }
    function addEllipsis() {
      var span = document.createElement('span');
      span.className = 'r3-page-ellipsis';
      span.textContent = '\u2026';
      pageNumbers.appendChild(span);
    }
    function renderPageNumbers(pages) {
      while (pageNumbers.firstChild) pageNumbers.removeChild(pageNumbers.firstChild);
      if (pages <= 7) {
        for (var n = 0; n < pages; n++) addPageButton(n);
        return;
      }
      addPageButton(0);
      var start = Math.max(1, currentPage - 1);
      var end = Math.min(pages - 2, currentPage + 1);
      if (start > 1) addEllipsis();
      for (var p = start; p <= end; p++) addPageButton(p);
      if (end < pages - 2) addEllipsis();
      addPageButton(pages - 1);
    }
    function renderPage() {
      var total = rows.length;
      var pages = Math.max(1, Math.ceil(total / pageSize));
      if (currentPage >= pages) currentPage = pages - 1;
      if (currentPage < 0) currentPage = 0;
      var start = currentPage * pageSize;
      var end = Math.min(total, start + pageSize);
      for (var rowIndex = 0; rowIndex < rows.length; rowIndex++) {
        rows[rowIndex].hidden = rowIndex < start || rowIndex >= end;
      }
      info.textContent = total === 0 ? 'No rows' : 'Showing ' + (start + 1) + '\u2013' + end + ' of ' + total + ' rows';
      renderPageNumbers(pages);
      prev.disabled = currentPage === 0;
      next.disabled = currentPage >= pages - 1;
    }
    sizeSelect.value = String(pageSize);
    sizeSelect.addEventListener('change', function () {
      pageSize = Number(sizeSelect.value) || 25;
      currentPage = 0;
      renderPage();
    });
    prev.addEventListener('click', function () {
      if (currentPage > 0) {
        currentPage--;
        renderPage();
      }
    });
    next.addEventListener('click', function () {
      var pages = Math.max(1, Math.ceil(rows.length / pageSize));
      if (currentPage < pages - 1) {
        currentPage++;
        renderPage();
      }
    });
    renderPage();
  }

  function r3InitCreateTable() {
    var params = new URLSearchParams(location.search);
    if (params.get('create') !== '' || params.has('table')) return;
    var form = document.getElementById('form');
    if (!form || form.dataset.r3CreateReady === '1') return;
    if (!form.querySelector('input[name^="fields["][name$="][field]"]')) return;
    form.dataset.r3CreateReady = '1';
    var engine = form.querySelector('select[name="Engine"]');
    if (engine) {
      for (var i = 0; i < engine.options.length; i++) {
        if (engine.options[i].value === 'InnoDB') {
          engine.options[i].textContent = 'InnoDB (MySQL default)';
          if (!engine.value) engine.value = 'InnoDB';
          break;
        }
      }
    }
    var hint = document.createElement('p');
    hint.className = 'r3-create-hint';
    hint.textContent = 'InnoDB is selected by default (MySQL-compatible storage engine). Add at least one column before saving.';
    form.insertBefore(hint, form.firstChild);
    var error = document.createElement('p');
    error.id = 'r3-create-column-error';
    error.className = 'r3-create-error';
    error.setAttribute('role', 'alert');
    error.hidden = true;
    form.insertBefore(error, hint.nextSibling);
    form.addEventListener('submit', function (event) {
      if (engine && !engine.value) engine.value = 'InnoDB';
      var inputs = form.querySelectorAll('input[name^="fields["][name$="][field]"]');
      var hasColumn = false;
      for (var i = 0; i < inputs.length; i++) {
        if (inputs[i].value.trim() !== '') {
          hasColumn = true;
          break;
        }
      }
      if (!hasColumn) {
        event.preventDefault();
        event.stopImmediatePropagation();
        error.textContent = 'Add at least one column name before saving the table.';
        error.hidden = false;
        if (inputs.length) inputs[0].focus();
      }
    }, true);
  }

  function r3Init() {
    r3BaseGlobalsReady = true;
    r3EnhanceUi();
    r3InitCreateTable();
    r3EnhanceTablePage();
    r3EnhanceDataGrid();
    r3RecordLoadedScripts();
    if (r3BootTimer) {
      window.clearTimeout(r3BootTimer);
      r3BootTimer = 0;
    }
    r3BootRoot.classList.remove('r3-booting');
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', r3Init);
  } else {
    r3Init();
  }
})();
JS
            );
            return true;
        }
    };
}

require __DIR__ . '/adminer.php';
__R3PANEL_EOF__

write_file /etc/r3panel/files.env 0644 root:root <<'__R3PANEL_EOF__'
R3PANEL_DUFS_BIN=/usr/bin/dufs
R3PANEL_TENANT_ROOT=/home
R3PANEL_RUN_DIR=/run/r3panel
R3PANEL_DUFS_ASSETS=
__R3PANEL_EOF__


# Embedded nginx routing/configuration.
write_file /etc/nginx/r3panel/generated/tenants.map 0644 root:root <<'__R3PANEL_EOF__'
# generated by r3panel-helper; do not edit
map $host $r3panel_known { default 0; }
map $host $r3panel_root { default "/nonexistent"; }
map $host $r3panel_socket { default ""; }
map $host $r3panel_ready { default ""; }
map $host $r3panel_bw_limit { default ""; }
map $host $r3panel_rate { default 0; }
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
# Requires the generated maps and the $r3panel_* variables.

location / {
    if ($r3panel_known = 0) { return 421; }
    if (!-f $r3panel_ready) { return 503; }
    if (-f $r3panel_bw_limit) { return 503; }
    limit_rate $r3panel_rate;
    try_files $uri $uri/ =404;
    error_page 404 = /index.php?$query_string;
}

location ~ \.php$ {
    if ($r3panel_known = 0) { return 421; }
    if (!-f $r3panel_ready) { return 503; }
    if (-f $r3panel_bw_limit) { return 503; }
    limit_rate $r3panel_rate;
    try_files $uri =404;
    include fastcgi_params;
    fastcgi_param SCRIPT_FILENAME $document_root$fastcgi_script_name;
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
    fastcgi_pass unix:/run/r3panel/$r3panel_adminer_user/web.sock;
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
include /etc/nginx/r3panel/generated/*.map;
include /etc/nginx/r3panel/site.conf;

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
ExecStart=/usr/local/libexec/r3panel-helper reconcile

# The helper is the only privileged code in the project. It needs /etc for
# useradd and php-fpm pools, /home for user home trees, /run for readiness and
# sockets, and /var/lib for panel state. It never listens on the network.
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
# Tenant trees are setgid (2750) so files inherit the r3panel-web group and
# nginx can read them; RestrictSUIDSGID would block that chmod.
RestrictSUIDSGID=no
LockPersonality=yes
RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6
SystemCallFilter=@system-service
SystemCallErrorNumber=EPERM
ProtectSystem=strict
# The helper also runs the verified updater worker in a fixed-argv child; it
# writes replacement control-plane artifacts, root-only backups and staging.
ReadWritePaths=/etc /home /run/r3panel /run/lock /var/lib/r3panel /var/lib/r3panel-verified /var/log /var/spool/cron/crontabs /var/tmp /var/backups/r3panel /usr/local/bin /usr/local/libexec /usr/local/sbin /usr/share/r3panel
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

# Runtime directories and readiness files live under /run and are recreated
# before php-fpm/nginx start. The state database is opened read-only in intent
# but remains writable for SQLite WAL bookkeeping.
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
RestrictSUIDSGID=no
LockPersonality=yes
RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6
SystemCallFilter=@system-service
SystemCallErrorNumber=EPERM
ProtectSystem=strict
ReadWritePaths=/home /run/r3panel /var/lib/r3panel /etc/cron.d /var/spool/cron/crontabs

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
Unit=r3panel-helper.service

[Install]
WantedBy=paths.target
__R3PANEL_EOF__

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
MYSQL_BIN=$(command -v mariadb 2>/dev/null || command -v mysql 2>/dev/null || true)
[ -n "$MYSQL_BIN" ] || fail "mariadb or mysql client not found"
MYSQLDUMP_BIN=$(command -v mariadb-dump 2>/dev/null || command -v mysqldump 2>/dev/null || true)
[ -n "$MYSQLDUMP_BIN" ] || fail "mariadb-dump or mysqldump not found"
NGINX_BIN=$(command -v nginx 2>/dev/null || printf '/usr/sbin/nginx')
SSHD_BIN=$(command -v sshd 2>/dev/null || printf '/usr/sbin/sshd')
CRONTAB_BIN=$(command -v crontab 2>/dev/null || printf '/usr/bin/crontab')
TIMEOUT_BIN=$(command -v timeout 2>/dev/null || printf '/usr/bin/timeout')
SYSTEMD_RUN_BIN=$(command -v systemd-run 2>/dev/null || printf '/usr/bin/systemd-run')
CHPASSWD_BIN=$(command -v chpasswd 2>/dev/null || true)
case "$CHPASSWD_BIN" in
    /*) ;;
    *) CHPASSWD_BIN=/usr/sbin/chpasswd ;;
esac
DNS_TXT_BIN=${R3PANEL_DNS_TXT_BIN:-dig}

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
php_versions    = $PHP_VERSIONS
nginx_bin       = $NGINX_BIN
nginx_service   = nginx
authorized_keys_dir = /etc/r3panel/authorized_keys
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
quota_backend   = auto
verified_db     = /var/lib/r3panel-verified/verified.db
dns_txt_bin     = $DNS_TXT_BIN
domain_verify_interval = 300
domain_reverify_days = 30
domain_reverify_grace_hours = 24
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
systemctl enable --now r3panel-helper.timer
systemctl enable --now r3panel.service
systemctl start r3panel-helper.service

echo "r3panel installed."
echo "  panel HTTPS : https://$(hostname -f 2>/dev/null || hostname):8443/"
echo "  config      : $CONFIG_PATH"
echo "  manifest    : $MANIFEST (use scripts/uninstall.sh to remove)"
echo '  next        : sudo r3panel user add siteadmin --role root   # prompts for the password'
