#!/bin/sh
# r3panel safe control-plane updater.
#
# Replaces only the r3panel/helper binaries, the static WebUI and the updater
# itself, then runs r3panel init against the live panel state. It never touches
# nginx, php-fpm, MariaDB, cron, sshd, Dufs/files units, hosted sites,
# r3panel.conf, systemd unit files or nginx configuration.
#
# Every release artifact is verified against a SHA256SUMS file signed by the
# pinned Ed25519 release key before anything is staged. The update stops only
# the r3panel control-plane units, drains the helper queue, takes a root-only
# backup, preflights migrations against a copy of state, activates atomically,
# checks /v1/health and rolls back automatically on failure.
#
# In a source checkout this entry point sources update-lib.sh. Release/install
# builds concatenate update-lib.sh + this file into one standalone script so
# existing updaters can replace it without adding a host layout dependency.
set -eu
umask 022

UPDATE_LIB_LOADED=${UPDATE_LIB_LOADED:-0}
if [ "$UPDATE_LIB_LOADED" -ne 1 ]; then
    script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
    for candidate in "$script_dir/update-lib.sh" /usr/local/libexec/r3panel-update-lib.sh; do
        if [ -r "$candidate" ]; then
            . "$candidate"
            break
        fi
    done
    [ "$UPDATE_LIB_LOADED" -eq 1 ] || {
        echo "r3panel-update: helper library update-lib.sh is missing" >&2
        exit 1
    }
fi

usage() {
    cat <<'USAGE'
r3panel safe updater

Usage:
  r3panel-update --version X.Y.Z [--dry-run] [--allow-downgrade]
                 [--base-url URL] [--trusted-key FILE]
  r3panel-update --package FILE [--checksums FILE --signature FILE]
                 [--dry-run] [--allow-downgrade] [--trusted-key FILE]
  r3panel-update --rollback [--backup DIR]
  r3panel-update --help

Sources:
  --version X.Y.Z     download the signed target package from GitHub Releases
                      (default base: https://github.com/padidnet/r3panel/releases/download)
  --package FILE      use a local release tarball plus SHA256SUMS/SHA256SUMS.sig
                      sidecars (override paths with --checksums/--signature)

Options:
  --dry-run           verify the package and print the plan; change nothing
  --allow-downgrade   permit installing an older release version
  --rollback          restore the newest (or --backup DIR) update backup
  --backup DIR        select a specific backup directory for --rollback
  --trusted-key FILE  override the pinned release public key (root/staging)
  --base-url URL      override the GitHub release mirror base URL (https only)
  --helper-job ID     internal: run a queued update job claimed by the root helper
  --checksums FILE    SHA256SUMS file for a local --package
  --signature FILE    detached Ed25519 signature for the checksums file
  --help, -h          show this help

What is replaced: /usr/local/bin/r3panel, /usr/local/libexec/r3panel-helper,
/usr/local/sbin/r3panel-update and /usr/share/r3panel/web. The operator-owned
r3panel.conf, nginx config, systemd units and hosted-site services are never
modified or restarted. Backups are kept root-only under /var/backups/r3panel.
USAGE
}


while [ "$#" -gt 0 ]; do
    case "$1" in
        --version)
            [ "$#" -ge 2 ] || fail "--version needs a version"
            TARGET_VERSION=$2
            shift
            ;;
        --package)
            [ "$#" -ge 2 ] || fail "--package needs a file"
            PACKAGE_PATH=$2
            shift
            ;;
        --checksums)
            [ "$#" -ge 2 ] || fail "--checksums needs a file"
            CHECKSUMS_PATH=$2
            shift
            ;;
        --signature)
            [ "$#" -ge 2 ] || fail "--signature needs a file"
            SIGNATURE_PATH=$2
            shift
            ;;
        --trusted-key)
            [ "$#" -ge 2 ] || fail "--trusted-key needs a file"
            TRUSTED_KEY_PATH=$2
            shift
            ;;
        --base-url)
            [ "$#" -ge 2 ] || fail "--base-url needs a URL"
            BASE_URL=$2
            shift
            ;;
        --backup)
            [ "$#" -ge 2 ] || fail "--backup needs a directory"
            BACKUP_INPUT=$2
            shift
            ;;
        --helper-job)
            [ "$#" -ge 2 ] || fail "--helper-job needs a job id"
            HELPER_JOB_ID=$2
            shift
            ;;
        --dry-run) DRY_RUN=1 ;;
        --allow-downgrade) ALLOW_DOWNGRADE=1 ;;
        --rollback) MODE_ROLLBACK=1 ;;
        --help|-h) usage; exit 0 ;;
        *) usage >&2; fail "unknown option $1" ;;
    esac
    shift
done

case "$HEALTH_TIMEOUT" in
    ''|*[!0-9]*) fail "R3PANEL_UPDATE_HEALTH_TIMEOUT must be an integer" ;;
esac
[ "$HEALTH_TIMEOUT" -ge 1 ] && [ "$HEALTH_TIMEOUT" -le 600 ] \
    || fail "R3PANEL_UPDATE_HEALTH_TIMEOUT must be between 1 and 600"

if [ -n "$HELPER_JOB_ID" ]; then
    case "$HELPER_JOB_ID" in
        *[!0-9]*|0|'') fail "--helper-job id must be a positive integer" ;;
    esac
fi
if [ "$MODE_ROLLBACK" -eq 1 ]; then
    [ -z "$TARGET_VERSION" ] && [ -z "$PACKAGE_PATH" ] && [ -z "$HELPER_JOB_ID" ] \
        || fail "--rollback cannot be combined with --version/--package/--helper-job"
    [ "$DRY_RUN" -eq 0 ] || fail "--dry-run is only supported for updates"
    if [ -n "$CHECKSUMS_PATH" ] || [ -n "$SIGNATURE_PATH" ] || [ -n "$TRUSTED_KEY_PATH" ] || [ -n "$BASE_URL" ]; then
        fail "package/source options cannot be combined with --rollback"
    fi
    MODE_UPDATE=0
else
    [ -z "$BACKUP_INPUT" ] || fail "--backup requires --rollback"
    if [ -n "$TARGET_VERSION" ] && [ -n "$PACKAGE_PATH" ]; then
        fail "choose one source: --version or --package"
    fi
    if [ -z "$TARGET_VERSION" ] && [ -z "$PACKAGE_PATH" ]; then
        usage >&2
        fail "specify --version X.Y.Z, --package FILE or --rollback"
    fi
    if [ -n "$HELPER_JOB_ID" ]; then
        [ -n "$TARGET_VERSION" ] && [ -z "$PACKAGE_PATH" ] \
            || fail "--helper-job requires --version and cannot use --package"
        FROM_HELPER=1
    fi
    if [ -n "$TARGET_VERSION" ]; then
        TARGET_VERSION=${TARGET_VERSION#v}
        is_version "$TARGET_VERSION" || fail "invalid version $TARGET_VERSION (expected X.Y.Z)"
        if [ -n "$CHECKSUMS_PATH" ] || [ -n "$SIGNATURE_PATH" ]; then
            fail "--checksums/--signature require --package"
        fi
    fi
    MODE_UPDATE=1
fi

if [ ! -d /run/lock ]; then
    install -d -m 0755 -o root -g root /run/lock || fail "cannot create /run/lock"
fi
exec 9>"$LOCK_FILE"
chmod 0600 "$LOCK_FILE" || fail "cannot secure update lock"
if ! flock -n 9; then
    fail "another r3panel update is already running"
fi

trap on_exit EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

if [ "$MODE_ROLLBACK" -eq 1 ]; then
    main_rollback
else
    main_update
fi
