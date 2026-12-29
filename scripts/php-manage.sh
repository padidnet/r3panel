#!/bin/sh
# Root-only PHP platform manager for r3panel hosts.
#
# Inspects actual installed PHP binaries/services/modules and performs fixed
# apt/systemctl actions for PHP versions and extension packages. It never
# writes arbitrary nginx/panel state; update /etc/r3panel/r3panel.conf
# `php_versions` (or re-run the panel installer) after installing/removing a
# version, then restart the helper/panel.
set -eu

BASELINE="bcmath curl exif fileinfo gd imagick intl mbstring mysqli opcache pdo-mysql pdo-sqlite redis soap sockets xml zip"

usage() {
    cat <<'USAGE'
usage: scripts/php-manage.sh <command> [args]

  list                                 show installed PHP binaries, FPM services and modules
  inventory <version>                  show binary/pool/modules for one version
  install-version <version>            install php<ver>-fpm/cli/mysql + baseline extensions
  remove-version <version>             remove installed php<ver> packages
  install-extension <version> <ext>    install php<ver>-<ext> (apt package)
  remove-extension <version> <ext>     remove php<ver>-<ext> package
  enable-extension <version> <ext>     phpenmod -v <ver> <ext> (fpm+cli) and reload FPM
  disable-extension <version> <ext>    phpdismod -v <ver> <ext> and reload FPM
  test [version]                       run php-fpm -t for one/all configured versions
  reload [version]                     reload php<ver>-fpm service(s)
  sync-config                          detect installed FPM versions and update php_versions in r3panel.conf
  help

The script is idempotent for package installs and requires root. It validates
version (`8.2`) and extension (`[a-z0-9_]+`) names before invoking apt/systemctl.
USAGE
}

fail() { echo "php-manage: $*" >&2; exit 1; }
log() { echo "== php-manage: $*"; }

[ "$#" -ge 1 ] || { usage >&2; exit 2; }
cmd=$1
shift
case "$cmd" in
    help|-h|--help) usage; exit 0 ;;
esac
[ "$(id -u)" -eq 0 ] || fail "run as root"

valid_version() {
    printf '%s\n' "$1" | grep -Eq '^[0-9]+\.[0-9]+$' || fail "invalid PHP version: $1"
}
valid_extension() {
    printf '%s\n' "$1" | grep -Eq '^[a-z0-9_]+$' || fail "invalid extension name: $1"
}

php_binary() { printf '/usr/bin/php%s' "$1"; }
fpm_binary() { printf '/usr/sbin/php-fpm%s' "$1"; }
fpm_service() { printf 'php%s-fpm' "$1"; }

configured_versions() {
    config=${R3PANEL_CONFIG:-/etc/r3panel/r3panel.conf}
    if [ -f "$config" ]; then
        sed -n 's/^[[:space:]]*php_versions[[:space:]]*=[[:space:]]*//p' "$config" | head -1 | tr ',' ' '
    fi
}

detect_versions() {
    configured=$(configured_versions)
    if [ -n "$configured" ]; then
        printf '%s\n' $configured
    else
        for bin in /usr/bin/php[0-9]*.[0-9]*; do
            [ -x "$bin" ] || continue
            basename "$bin" | sed 's/^php//'
        done
    fi
}

modules_for() {
    version=$1
    bin=$(php_binary "$version")
    [ -x "$bin" ] || return 0
    "$bin" -m 2>/dev/null | tr 'A-Z' 'a-z' | grep -Ev '^\[|^$' | LC_ALL=C sort -u | tr '\n' ',' | sed 's/,$//'
}

missing_baseline_for() {
    version=$1
    modules=$(modules_for "$version")
    missing=
    for ext in $BASELINE; do
        mod=$(printf '%s' "$ext" | tr '-' '_')
        case ",$modules," in
            *",$mod,"*) ;;
            *) missing="${missing}${missing:+,}$ext" ;;
        esac
    done
    printf '%s' "$missing"
}

ensure_apt() {
    command -v apt-get >/dev/null 2>&1 || fail "apt-get is required"
}

apt_install_packages() {
    ensure_apt
    packages=
    for pkg in "$@"; do
        if apt-cache show "$pkg" >/dev/null 2>&1; then
            packages="$packages $pkg"
        else
            echo "php-manage: package $pkg is not available in apt cache" >&2
        fi
    done
    [ -n "$packages" ] || fail "no installable packages found"
    # shellcheck disable=SC2086
    DEBIAN_FRONTEND=noninteractive apt-get update
    # shellcheck disable=SC2086
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends $packages
}

fpm_test() {
    version=$1
    bin=$(fpm_binary "$version")
    if [ -x "$bin" ]; then
        "$bin" -t
    elif command -v php-fpm >/dev/null 2>&1; then
        php-fpm -t
    else
        fail "php-fpm binary not found for PHP $version"
    fi
}

reload_fpm() {
    version=$1
    service=$(fpm_service "$version")
    if systemctl list-unit-files "${service}.service" 2>/dev/null | grep -q "^${service}.service"; then
        systemctl reload "$service.service" 2>/dev/null || systemctl restart "$service.service"
    fi
}

sync_config() {
    config=${R3PANEL_CONFIG:-/etc/r3panel/r3panel.conf}
    [ -f "$config" ] || fail "config not found: $config"
    installed=
    for dir in /etc/php/*/fpm; do
        [ -d "$dir" ] || continue
        version=$(basename "$(dirname "$dir")")
        printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+$' || continue
        installed="${installed}${installed:+,}${version}"
    done
    [ -n "$installed" ] || fail "no installed PHP FPM configuration directories found"
    tmp=$(mktemp "$(dirname "$config")/.r3panel.conf.XXXXXX") || fail "cannot create config temp"
    awk -v versions="$installed" '
        BEGIN { done=0 }
        /^[[:space:]]*php_versions[[:space:]]*=/ {
            if (!done) { print "php_versions    = " versions; done=1 }
            next
        }
        { print }
        END { if (!done) print "php_versions    = " versions }
    ' "$config" > "$tmp" || { rm -f "$tmp"; fail "cannot rewrite config"; }
    chmod 0640 "$tmp" || { rm -f "$tmp"; fail "cannot chmod config temp"; }
    if getent group r3panel-web >/dev/null 2>&1; then
        chown root:r3panel-web "$tmp" || { rm -f "$tmp"; fail "cannot chown config temp"; }
    else
        chown root:root "$tmp" || { rm -f "$tmp"; fail "cannot chown config temp"; }
    fi
    mv -f "$tmp" "$config" || { rm -f "$tmp"; fail "cannot replace config"; }
    log "php_versions set to $installed; restart r3panel.service and start r3panel-helper.service to apply"
}

case "$cmd" in
    list)
        for version in $(detect_versions); do
            bin=$(php_binary "$version")
            [ -x "$bin" ] || continue
            service=$(fpm_service "$version")
            pool_dir="/etc/php/$version/fpm/pool.d"
            if [ -d "$pool_dir" ]; then pool=present; else pool=missing; fi
            printf '%s binary=present service=%s service_active=%s pool_dir=%s modules=%s missing_baseline=%s\n' \
                "$version" "$service" \
                "$(systemctl is-active "$service" 2>/dev/null || true)" \
                "$pool" "$(modules_for "$version")" "$(missing_baseline_for "$version")"
        done
        ;;
    inventory)
        [ "$#" -eq 1 ] || fail "usage: inventory <version>"
        version=$1
        valid_version "$version"
        bin=$(php_binary "$version")
        printf 'version=%s\nbinary=%s\nbinary_exists=%s\nfpm_service=%s\npool_dir_exists=%s\nmodules=%s\nmissing_baseline=%s\n' \
            "$version" "$bin" "$([ -x "$bin" ] && echo true || echo false)" \
            "$(fpm_service "$version")" \
            "$([ -d "/etc/php/$version/fpm/pool.d" ] && echo true || echo false)" \
            "$(modules_for "$version")" "$(missing_baseline_for "$version")"
        ;;
    install-version)
        [ "$#" -eq 1 ] || fail "usage: install-version <version>"
        version=$1
        valid_version "$version"
        set -- "php${version}-fpm" "php${version}-cli" "php${version}-mysql"
        for ext in $BASELINE; do
            set -- "$@" "php${version}-${ext}"
        done
        log "installing PHP $version package set"
        apt_install_packages "$@"
        fpm_test "$version" || true
        log "update php_versions in /etc/r3panel/r3panel.conf if needed, then reload services"
        ;;
    remove-version)
        [ "$#" -eq 1 ] || fail "usage: remove-version <version>"
        version=$1
        valid_version "$version"
        ensure_apt
        packages=$(dpkg-query -W -f='${Package}\n' "php${version}-*" 2>/dev/null || true)
        [ -n "$packages" ] || { log "no php${version} packages installed"; exit 0; }
        # shellcheck disable=SC2086
        DEBIAN_FRONTEND=noninteractive apt-get remove -y $packages
        log "remember to remove $version from php_versions before re-running panel reconcile"
        ;;
    install-extension)
        [ "$#" -eq 2 ] || fail "usage: install-extension <version> <ext>"
        version=$1
        ext=$2
        valid_version "$version"
        valid_extension "$ext"
        apt_install_packages "php${version}-${ext}"
        fpm_test "$version" || true
        log "installed php${version}-${ext}; use r3panel package/domain PHP policy to enable it"
        ;;
    remove-extension)
        [ "$#" -eq 2 ] || fail "usage: remove-extension <version> <ext>"
        version=$1
        ext=$2
        valid_version "$version"
        valid_extension "$ext"
        ensure_apt
        if dpkg-query -W -f='${Status}' "php${version}-${ext}" 2>/dev/null | grep -q 'install ok installed'; then
            DEBIAN_FRONTEND=noninteractive apt-get remove -y "php${version}-${ext}"
        else
            log "package php${version}-${ext} is not installed"
        fi
        ;;
    enable-extension|disable-extension)
        [ "$#" -eq 2 ] || fail "usage: $cmd <version> <ext>"
        version=$1
        ext=$2
        valid_version "$version"
        valid_extension "$ext"
        tool=phpenmod
        [ "$cmd" = disable-extension ] && tool=phpdismod
        command -v "$tool" >/dev/null 2>&1 || fail "$tool not found (install php-common)"
        "$tool" -v "$version" -s fpm -s cli "$ext"
        fpm_test "$version" || true
        reload_fpm "$version"
        ;;
    test)
        if [ "$#" -gt 1 ]; then fail "usage: test [version]"; fi
        if [ "$#" -eq 1 ]; then
            valid_version "$1"
            fpm_test "$1"
        else
            configured=$(configured_versions)
            [ -n "$configured" ] || configured=$(detect_versions)
            for version in $configured; do
                fpm_test "$version"
            done
        fi
        ;;
    reload)
        if [ "$#" -gt 1 ]; then fail "usage: reload [version]"; fi
        if [ "$#" -eq 1 ]; then
            valid_version "$1"
            reload_fpm "$1"
        else
            configured=$(configured_versions)
            [ -n "$configured" ] || configured=$(detect_versions)
            for version in $configured; do
                reload_fpm "$version"
            done
        fi
        ;;
    sync-config)
        [ "$#" -eq 0 ] || fail "usage: sync-config"
        sync_config
        ;;
    *)
        usage >&2
        fail "unknown command $cmd"
        ;;
esac
