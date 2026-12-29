#!/bin/sh
# r3panel POSIX uninstaller/wizard.
#
# Reads the root-owned install manifest written by scripts/install.sh, stops r3panel
# services, removes only manifest-tracked files/directories/system accounts, and
# asks separately before deleting panel data, hosted user accounts or shared
# packages. Shared packages are never removed without explicit confirmation.
set -eu

MANIFEST=/etc/r3panel/install-manifest
CONFIG=/etc/r3panel/r3panel.conf
ASSUME_YES=0
PURGE_DATA=0
PURGE_PACKAGES=0
REMOVE_HOSTING=0
LIST=

usage() {
    cat <<'USAGE'
r3panel uninstaller

Options:
  --manifest PATH       install manifest (default /etc/r3panel/install-manifest)
  --yes                 proceed without the base confirmation prompt
  --purge-data          remove panel state/secrets/verified data (explicit)
  --remove-hosting      remove hosted OS users, homes and MariaDB databases
  --purge-packages      purge packages recorded as newly installed by scripts/install.sh
                        (never removes packages without this explicit option or
                        a separate interactive confirmation)
  --help, -h            show this help

Interactive mode asks before removing panel data, hosted user data and packages.
USAGE
}

fail() {
    echo "r3panel uninstall: $*" >&2
    exit 1
}

cleanup() {
    if [ -n "$LIST" ] && [ -f "$LIST" ]; then
        rm -f "$LIST"
    fi
}
trap cleanup 0 1 2 3 15

while [ "$#" -gt 0 ]; do
    case "$1" in
        --manifest)
            [ "$#" -ge 2 ] || fail "--manifest needs a path"
            MANIFEST=$2
            shift
            ;;
        --yes) ASSUME_YES=1 ;;
        --purge-data) PURGE_DATA=1 ;;
        --remove-hosting) REMOVE_HOSTING=1 ;;
        --purge-packages) PURGE_PACKAGES=1 ;;
        --help|-h) usage; exit 0 ;;
        *) usage >&2; fail "unknown option $1" ;;
    esac
    shift
done

[ "$(id -u)" -eq 0 ] || fail "run as root"
[ -f "$MANIFEST" ] || fail "manifest $MANIFEST not found"
LIST=$(mktemp "${TMPDIR:-/tmp}/r3panel-uninstall.XXXXXX")
cp "$MANIFEST" "$LIST"

ask() {
    prompt=$1
    default=$2
    if [ "$ASSUME_YES" -eq 1 ]; then
        if [ "$default" = y ]; then
            return 0
        fi
        return 1
    fi
    printf '%s [%s] ' "$prompt" "$default"
    IFS= read -r answer || answer=
    [ -n "$answer" ] || answer=$default
    case "$answer" in
        y|Y|yes|YES) return 0 ;;
        *) return 1 ;;
    esac
}

valid_path() {
    case "$1" in
        /*) ;;
        *) return 1 ;;
    esac
    case "$1" in
        */../*|*/..|*/./*|*/.) return 1 ;;
    esac
    return 0
}

manifest_has() {
    kind=$1
    value=$2
    if grep -qxF "$kind|$value" "$LIST" 2>/dev/null; then
        return 0
    fi
    return 1
}

# Show a compact summary before touching anything.
files_count=$(grep -c '^file|' "$LIST" 2>/dev/null || true)
dirs_count=$(grep -c '^dir|' "$LIST" 2>/dev/null || true)
packages=$(awk -F'|' '$1 == "package" { print $2 }' "$LIST" | tr '\n' ' ')
users=$(awk -F'|' '$1 == "user" { print $2 }' "$LIST" | tr '\n' ' ')
groups=$(awk -F'|' '$1 == "group" { print $2 }' "$LIST" | tr '\n' ' ')
echo "r3panel installation manifest: $MANIFEST"
echo "  files: $files_count, directories: $dirs_count"
[ -n "$users" ] && echo "  system users: $users"
[ -n "$groups" ] && echo "  groups: $groups"
[ -n "$packages" ] && echo "  recorded packages: $packages"

if [ "$ASSUME_YES" -ne 1 ]; then
    if ! ask "Proceed with r3panel uninstall?" n; then
        echo "cancelled"
        exit 0
    fi
fi

# Optional prompts for destructive extras (defaults are safe).
if [ "$PURGE_DATA" -eq 0 ] && ask "Remove panel state, encrypted secrets, rename backups, update backups and verified DNS data? [y/N]" n; then
    PURGE_DATA=1
fi
if [ "$REMOVE_HOSTING" -eq 0 ] && ask "Remove hosted OS users, /home directories and MariaDB databases? [y/N]" n; then
    REMOVE_HOSTING=1
fi
if [ "$PURGE_PACKAGES" -eq 0 ] && [ -n "$packages" ]; then
    if ask "Purge packages installed by r3panel (may remove shared nginx/MariaDB/PHP)? [y/N]" n; then
        PURGE_PACKAGES=1
    fi
fi

# Stop and disable all r3panel units, including per-user Dufs/files instances.
if command -v systemctl >/dev/null 2>&1; then
    units=$(systemctl list-units --all --no-legend 'r3panel-*' 2>/dev/null | awk '{ print $1 }' || true)
    for unit in $units; do
        systemctl disable --now "$unit" >/dev/null 2>&1 || true
    done
    for unit in r3panel.service r3panel-queue.path r3panel-cron.path r3panel-helper.timer \
        r3panel-helper-boot.service r3panel-helper.service; do
        systemctl disable --now "$unit" >/dev/null 2>&1 || true
    done
    systemctl reset-failed 'r3panel-*' >/dev/null 2>&1 || true
fi

panel_cli() {
    if id r3panel >/dev/null 2>&1 && command -v runuser >/dev/null 2>&1; then
        runuser -u r3panel -- /usr/local/bin/r3panel --config "$CONFIG" "$@"
    else
        /usr/local/bin/r3panel --config "$CONFIG" "$@"
    fi
}

remove_hosting_users() {
    [ -f "$CONFIG" ] || return 0
    [ -x /usr/local/bin/r3panel ] || { echo "r3panel binary missing; skipping hosted account cleanup" >&2; return 0; }
    universe=$(panel_cli user list 2>/dev/null | awk '$1 ~ /^[0-9]+$/ && $1 >= 30000 && $1 <= 59999 { print $1 ":" $2 }' || true)
    [ -n "$universe" ] || return 0
    mysql_bin=$(command -v mariadb 2>/dev/null || command -v mysql 2>/dev/null || true)
    printf '%s\n' "$universe" | while IFS=: read -r uid username; do
        case "$username" in
            [a-z][a-z0-9_]*) ;;
            *) echo "skipping unexpected hosted username: $username" >&2; continue ;;
        esac
        echo "removing hosted user $username ($uid)"
        if command -v systemctl >/dev/null 2>&1; then
            systemctl disable --now "r3panel-dufs@$username.service" \
                "r3panel-files@$username.socket" "r3panel-files@$username.service" \
                >/dev/null 2>&1 || true
        fi
        for pool in /etc/php/*/fpm/pool.d/"$username".conf; do
            [ -f "$pool" ] && rm -f -- "$pool"
        done
        if command -v pkill >/dev/null 2>&1; then
            pkill -KILL -u "$username" >/dev/null 2>&1 || true
        fi
        rm -rf -- "/run/r3panel/$username"
        if command -v crontab >/dev/null 2>&1; then
            crontab -u "$username" -r >/dev/null 2>&1 || true
        fi
        rm -f -- "/etc/r3panel/authorized_keys/$username"
        if [ -n "$mysql_bin" ]; then
            dbs=$(panel_cli database list "$uid" 2>/dev/null | awk '$1 ~ /^[0-9]+$/ { print $3 }' || true)
            for db in $dbs; do
                case "$db" in
                    [a-z0-9_]*) ;;
                    *) echo "skipping unexpected database name: $db" >&2; continue ;;
                esac
                "$mysql_bin" --protocol=socket -uroot <<SQL >/dev/null 2>&1 || true
DROP USER IF EXISTS '$username'@'localhost';
DROP USER IF EXISTS 'r3panel_db_$db'@'localhost';
DROP DATABASE IF EXISTS \`$db\`;
SQL
            done
            "$mysql_bin" --protocol=socket -uroot \
                -e "DROP USER IF EXISTS '$username'@'localhost';" >/dev/null 2>&1 || true
        fi
        if id "$username" >/dev/null 2>&1; then
            userdel -r "$username" >/dev/null 2>&1 || userdel -f "$username" >/dev/null 2>&1 || true
        fi
        if [ -d "/home/$username" ]; then
            rm -rf -- "/home/$username"
        fi
        if getent group "$username" >/dev/null 2>&1; then
            groupdel "$username" >/dev/null 2>&1 || true
        fi
    done
}

if [ "$REMOVE_HOSTING" -eq 1 ]; then
    remove_hosting_users
fi

# Remove manifest-tracked files and restore nginx default site changes.
nginx_touched=0
while IFS='|' read -r kind value extra; do
    [ "$kind" = "file" ] || continue
    if ! valid_path "$value"; then
        echo "skipping unsafe manifest path: $value" >&2
        continue
    fi
    case "$value" in
        /etc/nginx/*) nginx_touched=1 ;;
    esac
    rm -f -- "$value"
done < "$LIST"

while IFS='|' read -r kind value extra; do
    case "$kind" in
        removed_link)
            if valid_path "$value" && valid_path "$extra" && [ ! -e "$value" ] && [ -e "$extra" ]; then
                ln -s "$extra" "$value" || true
                nginx_touched=1
            fi
            ;;
        moved_file)
            if valid_path "$value" && valid_path "$extra" && [ ! -e "$value" ] && [ -e "$extra" ]; then
                mv "$extra" "$value" || true
                nginx_touched=1
            fi
            ;;
    esac
done < "$LIST"

while IFS='|' read -r kind value extra; do
    if [ "$kind" = "edit_sshd" ] && valid_path "$value" && [ -f "$value" ]; then
        sshd_tmp=$(mktemp "${TMPDIR:-/tmp}/r3panel-sshd-rm.XXXXXX")
        grep -v '^[[:space:]]*Include[[:space:]]*/etc/ssh/r3panel\.conf[[:space:]]*$' "$value" > "$sshd_tmp" || true
        cat "$sshd_tmp" > "$value"
        rm -f "$sshd_tmp"
        sshd_bin=$(command -v sshd 2>/dev/null || true)
        if [ -n "$sshd_bin" ] && "$sshd_bin" -t; then
            if command -v systemctl >/dev/null 2>&1; then
                systemctl reload ssh >/dev/null 2>&1 || systemctl reload sshd >/dev/null 2>&1 || true
            fi
        fi
    fi
done < "$LIST"

# Remove helper-generated cron dispatcher include before the daemon reload.
rm -f -- /etc/cron.d/r3panel /etc/cron.d/.r3panel.tmp

# Remove helper-generated per-user resource drop-ins and legacy slices.
for dir in /etc/systemd/system/user-*.slice.d \
    /etc/systemd/system/r3panel-dufs@*.service.d \
    /etc/systemd/system/r3panel-files@*.service.d; do
    [ -d "$dir" ] && [ ! -L "$dir" ] || continue
    rm -f -- "$dir/50-r3panel.conf" "$dir/50-r3panel.conf.tmp"
    rmdir -- "$dir" 2>/dev/null || true
done
for slice in /etc/systemd/system/r3panel-user-*.slice; do
    [ -e "$slice" ] || [ -L "$slice" ] || continue
    rm -f -- "$slice"
done
if command -v systemctl >/dev/null 2>&1; then
    systemctl daemon-reload >/dev/null 2>&1 || true
fi
if [ "$nginx_touched" -eq 1 ] && command -v nginx >/dev/null 2>&1; then
    if nginx -t >/dev/null 2>&1; then
        if command -v systemctl >/dev/null 2>&1; then
            systemctl reload nginx >/dev/null 2>&1 || true
        fi
    else
        echo "warning: nginx -t failed after removing r3panel config" >&2
    fi
fi

if [ "$PURGE_DATA" -eq 1 ]; then
    while IFS='|' read -r kind value extra; do
        [ "$kind" = "data_dir" ] || continue
        if valid_path "$value"; then
            rm -rf -- "$value"
        fi
    done < "$LIST"
    if [ -d /etc/r3panel/authorized_keys ]; then
        rm -rf /etc/r3panel/authorized_keys
    fi
fi

# Remove installer-created system users/groups after optional hosting cleanup.
while IFS='|' read -r kind value extra; do
    [ "$kind" = "user" ] || continue
    case "$value" in
        r3panel)
            if id r3panel >/dev/null 2>&1; then
                userdel r3panel >/dev/null 2>&1 || true
            fi
            ;;
    esac
done < "$LIST"
while IFS='|' read -r kind value extra; do
    [ "$kind" = "group" ] || continue
    case "$value" in
        r3panel-web)
            for member in www-data nginx; do
                if id "$member" >/dev/null 2>&1; then
                    gpasswd -d "$member" r3panel-web >/dev/null 2>&1 || true
                fi
            done
            if getent group r3panel-web >/dev/null 2>&1; then
                groupdel r3panel-web >/dev/null 2>&1 || true
            fi
            ;;
    esac
done < "$LIST"

if [ "$PURGE_PACKAGES" -eq 1 ] && command -v apt-get >/dev/null 2>&1; then
    pkg_list=
    while IFS='|' read -r kind value extra; do
        [ "$kind" = "package" ] || continue
        case "$value" in
            *[!a-z0-9+.-]*|'') continue ;;
        esac
        pkg_list="$pkg_list $value"
    done < "$LIST"
    if [ -n "$pkg_list" ]; then
        # Explicit confirmation (flag or interactive prompt above) allows this.
        # shellcheck disable=SC2086
        DEBIAN_FRONTEND=noninteractive apt-get purge -y $pkg_list || true
    fi
fi

# Remove manifest, then empty manifest-created directories bottom-up.
rm -f "$MANIFEST"
while IFS='|' read -r kind value extra; do
    [ "$kind" = "dir" ] || continue
    if ! valid_path "$value"; then
        continue
    fi
    rmdir -- "$value" 2>/dev/null || true
done < "$LIST"

echo "r3panel uninstalled."
if [ "$PURGE_DATA" -eq 0 ]; then
    echo "  preserved panel data directories unless explicitly removed."
fi
if [ "$PURGE_PACKAGES" -eq 0 ] && [ -n "$packages" ]; then
    echo "  preserved shared packages; purge manually if desired."
fi
