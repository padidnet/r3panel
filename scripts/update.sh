#!/bin/sh
# r3panel safe control-plane updater.
#
# Replaces the r3panel/helper binaries, updater, static WebUI, Adminer wrapper/
# theme, and latest Adminer/Dufs upstream files, then runs r3panel init against
# the live panel state. It never touches nginx, php-fpm, MariaDB, cron, sshd,
# Dufs/files units, hosted sites,
# r3panel.conf, systemd unit files or nginx configuration.
#
# Every release artifact is verified against a SHA256SUMS file signed by the
# pinned Ed25519 release key before anything is staged. The update stops only
# the r3panel control-plane units, drains the helper queue, takes a root-only
# backup, preflights migrations against a copy of state, activates atomically,
# checks /v1/health and rolls back automatically on failure.
#
# The script is standalone; validation, backup, activation and rollback steps
# live in small functions below so failure paths stay auditable.
set -eu
umask 022

CONFIG_PATH=/etc/r3panel/r3panel.conf
MANIFEST=/etc/r3panel/install-manifest
TRUSTED_KEY=/etc/r3panel/release-key.pub.pem
BIN_PATH=/usr/local/bin/r3panel
HELPER_PATH=/usr/local/libexec/r3panel-helper
UPDATER_PATH=/usr/local/sbin/r3panel-update
WEB_ROOT=/usr/share/r3panel
WEB_PATH=$WEB_ROOT/web
ADMINER_WRAPPER_PATH=$WEB_ROOT/index.php
ADMINER_PHP_PATH=$WEB_ROOT/adminer.php
ADMINER_JS_PATH=$WEB_ROOT/adminer.js
ADMINER_CSS_PATH=$WEB_ROOT/adminer.css
DUFS_BIN_PATH=/usr/bin/dufs
ADMINER_THEME_DIR=
UPSTREAM_DIR=
ADMINER_THEME_REPO=padidnet/adminer-r3panel-theme
ADMINER_THEME_BRANCH=main
BACKUP_ROOT=/var/backups/r3panel/updates
LOCK_FILE=/run/lock/r3panel-update.lock
DEFAULT_RELEASE_BASE=https://github.com/padidnet/r3panel/releases/download
HEALTH_TIMEOUT=${R3PANEL_UPDATE_HEALTH_TIMEOUT:-30}
KEEP_BACKUPS=5

MODE_ROLLBACK=0
MODE_CHECK_LATEST=0
TARGET_VERSION=
PACKAGE_PATH=
CHECKSUMS_PATH=
SIGNATURE_PATH=
TRUSTED_KEY_PATH=
BASE_URL=
BACKUP_INPUT=
HELPER_JOB_ID=
FROM_HELPER=0
DRY_RUN=0
ALLOW_DOWNGRADE=0

STAGE=
TARGET=
PACKAGE_NAME=
PKG_BASENAME=
PKG_FILE=
PKG_SHA=
NEW_ROOT=
NEW_VERSION=
OLD_VERSION=
SCHEMA_AFTER=
STATE_DIR=
RUN_DIR=
USER_ROOT_DIR=
PANEL_UID=
QUEUE_WAS_ACTIVE=0
TIMER_WAS_ACTIVE=0
BACKUP_DIR=
BACKUP_TIMESTAMP=
HAD_UPDATER=0
HAD_WEB=0
META_STATUS=prepared
UNIT_STOPPED=0
SWITCHED=0
COMMITTED=0
ROLLBACK_OK=0
JOB_RECORDED=0
JOB_ERROR=
JOB_STAGE=failed
JOB_PERCENT=0

fail() {
    JOB_ERROR=$*
    record_log "ERROR: $*"
    echo "r3panel-update: $*" >&2
    exit 1
}

stage() {
    echo "== r3panel-update: $*" >&2
    record_log "$*"
}

is_version() {
    printf '%s' "$1" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'
}

version_ge() {
    awk -v left="$1" -v right="$2" 'BEGIN {
        split(left, a, ".")
        split(right, b, ".")
        for (i = 1; i <= 3; i++) {
            if ((a[i] + 0) > (b[i] + 0)) exit 0
            if ((a[i] + 0) < (b[i] + 0)) exit 1
        }
        exit 0
    }'
}

valid_abs_path() {
    case "$1" in
        /*) ;;
        *) return 1 ;;
    esac
    case "$1" in
        */../*|*/..|*/./*|*/.) return 1 ;;
    esac
    return 0
}

config_get() {
    config_key=$1
    config_default=$2
    config_value=$(awk -v want="$config_key" '
        {
            line = $0
            sub(/#.*/, "", line)
            pos = index(line, "=")
            if (pos == 0) next
            key = substr(line, 1, pos - 1)
            gsub(/^[[:space:]]+|[[:space:]]+$/, "", key)
            if (key != want) next
            value = substr(line, pos + 1)
            gsub(/^[[:space:]]+|[[:space:]]+$/, "", value)
            found = value
        }
        END {
            if (found != "") print found
        }
    ' "$CONFIG_PATH")
    if [ -z "$config_value" ]; then
        config_value=$config_default
    fi
    printf '%s' "$config_value"
}

meta_get() {
    meta_file=$1
    meta_key=$2
    awk -v want="$meta_key" '
        {
            pos = index($0, "=")
            if (pos == 0) next
            key = substr($0, 1, pos - 1)
            if (key != want) next
            value = substr($0, pos + 1)
            found = value
        }
        END {
            print found
        }
    ' "$meta_file"
}

root_owned_regular() {
    file=$1
    [ -f "$file" ] && [ ! -L "$file" ] || return 1
    [ "$(stat -c '%u' "$file")" = "0" ] || return 1
    [ -z "$(find "$file" -maxdepth 1 -perm /022 -print 2>/dev/null)" ] || return 1
    return 0
}

github_token_for() {
    [ -n "${GITHUB_TOKEN:-}" ] || return 0
    case "$1" in
        https://api.github.com/*|https://github.com/*) printf '%s' "$GITHUB_TOKEN" ;;
    esac
}
download_file() {
    url=$1
    dest=$2
    token=$(github_token_for "$url")
    if [ -n "$token" ]; then
        curl --proto '=https' --tlsv1.2 -fsSL --retry 3 --retry-delay 2 \
            -H 'User-Agent: r3panel-updater' -H "Authorization: Bearer $token" \
            -o "$dest" "$url" || fail "download failed: $url"
    else
        curl --proto '=https' --tlsv1.2 -fsSL --retry 3 --retry-delay 2 \
            -H 'User-Agent: r3panel-updater' -o "$dest" "$url" || fail "download failed: $url"
    fi
}

release_tag() {
    tr -d '[:space:]' < "$1" | sed -n 's/.*"tag_name":"\([^"]*\)".*/\1/p'
}

# Extract published release tags from the GitHub releases-list JSON while
# skipping draft release objects. Handles both pretty and minified JSON without
# requiring jq. Used by --check-latest.
latest_release_tags() {
    awk '
        { gsub(/\r/, ""); json = json $0 }
        END {
            len = length(json)
            i = 1; curly = 0; square = 0
            tag = ""; draft = ""
            while (i <= len) {
                ch = substr(json, i, 1)
                if (ch == "\"") {
                    j = i + 1; key = ""
                    while (j <= len) {
                        c = substr(json, j, 1)
                        if (c == "\\") { key = key substr(json, j + 1, 1); j += 2; continue }
                        if (c == "\"") break
                        key = key c; j++
                    }
                    k = j + 1
                    while (k <= len && substr(json, k, 1) ~ /[ \t\r\n]/) k++
                    if (substr(json, k, 1) == ":") {
                        v = k + 1
                        while (v <= len && substr(json, v, 1) ~ /[ \t\r\n]/) v++
                        vfirst = substr(json, v, 1)
                        if (vfirst == "\"") {
                            m = v + 1; val = ""
                            while (m <= len) {
                                vc = substr(json, m, 1)
                                if (vc == "\\") { val = val substr(json, m + 1, 1); m += 2; continue }
                                if (vc == "\"") break
                                val = val vc; m++
                            }
                            i = m
                            if (square == 1 && curly == 1) {
                                if (key == "tag_name") tag = val
                            }
                        } else if (vfirst == "{" || vfirst == "[") {
                            i = j
                        } else {
                            m = v; val = ""
                            while (m <= len) {
                                vc = substr(json, m, 1)
                                if (vc == "," || vc == "}" || vc == "]" || vc ~ /[ \t\r\n]/) break
                                val = val vc; m++
                            }
                            i = m - 1
                            if (square == 1 && curly == 1) {
                                if (key == "draft") draft = val
                            }
                        }
                    }
                    i++
                    continue
                }
                if (ch == "[") square++
                else if (ch == "]") square--
                else if (ch == "{") curly++
                else if (ch == "}") {
                    if (square == 1 && curly == 1) {
                        if (tag != "" && draft != "true") print tag
                        tag = ""; draft = ""
                    }
                    curly--
                }
                i++
            }
        }
    ' "$1"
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

install_atomic() {
    src=$1
    dest=$2
    mode=$3
    tmp="${dest}.r3panel-new.$$"
    rm -f -- "$tmp"
    install -m "$mode" -o root -g root "$src" "$tmp" || return 1
    mv -f -- "$tmp" "$dest" || return 1
    return 0
}

sync_web_layout_checks() {
    src=$1
    [ -d "$src" ] && [ ! -L "$src" ] || return 1
    [ -f "$src/index.html" ] && [ ! -L "$src/index.html" ] || return 1
    [ -d "$src/assets" ] && [ ! -L "$src/assets" ] || return 1
    find "$src" -type l -print > "$STAGE/web-symlinks.$$" || return 1
    [ ! -s "$STAGE/web-symlinks.$$" ] || return 1
    if [ -L "$WEB_PATH" ]; then
        return 1
    fi
    if [ ! -d "$WEB_PATH" ]; then
        install -d -m 0755 -o root -g root "$WEB_PATH" || return 1
    fi
    chown root:root "$WEB_PATH" || return 1
    chmod 0755 "$WEB_PATH" || return 1
}

sync_web_directories() {
    src=$1
    (cd "$src" && find . -type d -print) | LC_ALL=C sort > "$STAGE/web-dirs.$$" || return 1
    while IFS= read -r rel; do
        rel=${rel#./}
        [ -n "$rel" ] || continue
        case "$rel" in
            /*|..|../*|*/../*|*/..) return 1 ;;
        esac
        if [ -L "$WEB_PATH/$rel" ]; then
            return 1
        fi
        install -d -m 0755 -o root -g root "$WEB_PATH/$rel" || return 1
    done < "$STAGE/web-dirs.$$"
}

sync_web_files() {
    src=$1
    (cd "$src" && find . -type f -print) | LC_ALL=C sort > "$STAGE/web-files.$$" || return 1
    while IFS= read -r rel; do
        rel=${rel#./}
        [ -n "$rel" ] || continue
        [ "$rel" = "index.html" ] && continue
        case "$rel" in
            /*|..|../*|*/../*|*/..) return 1 ;;
        esac
        dest="$WEB_PATH/$rel"
        if [ -L "$dest" ]; then
            return 1
        fi
        tmp="${dest}.r3panel-new.$$"
        install -m 0644 -o root -g root "$src/$rel" "$tmp" || return 1
        mv -f -- "$tmp" "$dest" || return 1
    done < "$STAGE/web-files.$$"
    tmp="$WEB_PATH/index.html.r3panel-new.$$"
    install -m 0644 -o root -g root "$src/index.html" "$tmp" || return 1
    mv -f -- "$tmp" "$WEB_PATH/index.html" || return 1
}

prune_web_stale() {
    src=$1
    find "$WEB_PATH" -type f -print > "$STAGE/web-existing.$$" || return 1
    while IFS= read -r existing; do
        rel=${existing#"$WEB_PATH"/}
        case "$rel" in
            *.r3panel-new.*) continue ;;
        esac
        if [ ! -f "$src/$rel" ] || [ -L "$src/$rel" ]; then
            rm -f -- "$existing" || return 1
        fi
    done < "$STAGE/web-existing.$$"
    find "$WEB_PATH" -mindepth 1 -type l -print > "$STAGE/web-links.$$" || return 1
    while IFS= read -r link; do
        rm -f -- "$link" || return 1
    done < "$STAGE/web-links.$$"
    find "$WEB_PATH" -mindepth 1 -depth -type d -print > "$STAGE/web-existing-dirs.$$" || return 1
    while IFS= read -r dir; do
        rel=${dir#"$WEB_PATH"/}
        if [ ! -d "$src/$rel" ]; then
            rmdir -- "$dir" 2>/dev/null || true
        fi
    done < "$STAGE/web-existing-dirs.$$"
}

sync_web_dir() {
    src=$1
    sync_web_layout_checks "$src" || return 1
    sync_web_directories "$src" || return 1
    sync_web_files "$src" || return 1
    prune_web_stale "$src" || return 1
    return 0
}

record_manifest() {
    line=$1
    if ! grep -qxF "$line" "$MANIFEST" 2>/dev/null; then
        printf '%s\n' "$line" >> "$MANIFEST" || return 1
    fi
}

update_manifest() {
    [ -f "$MANIFEST" ] && [ ! -L "$MANIFEST" ] || return 1
    record_manifest "file|$UPDATER_PATH" || return 1
    record_manifest "file|$ADMINER_WRAPPER_PATH" || return 1
    record_manifest "file|$ADMINER_PHP_PATH" || return 1
    record_manifest "file|$ADMINER_JS_PATH" || return 1
    record_manifest "file|$ADMINER_CSS_PATH" || return 1
    record_manifest "file|$DUFS_BIN_PATH" || return 1
    record_manifest "dir|$WEB_PATH" || return 1
    record_manifest "data_dir|/var/backups/r3panel" || return 1
    (cd "$NEW_ROOT/web" && find . -type d -print) | LC_ALL=C sort > "$STAGE/manifest-dirs.$$" || return 1
    while IFS= read -r rel; do
        rel=${rel#./}
        [ -n "$rel" ] || continue
        record_manifest "dir|$WEB_PATH/$rel" || return 1
    done < "$STAGE/manifest-dirs.$$"
    (cd "$NEW_ROOT/web" && find . -type f -print) | LC_ALL=C sort > "$STAGE/manifest-files.$$" || return 1
    while IFS= read -r rel; do
        rel=${rel#./}
        [ -n "$rel" ] || continue
        record_manifest "file|$WEB_PATH/$rel" || return 1
    done < "$STAGE/manifest-files.$$"
    return 0
}

queue_has_pending() {
    for req in "$RUN_DIR"/queue/*.req; do
        if [ -e "$req" ]; then
            return 0
        fi
    done
    return 1
}

write_meta() {
    meta_file="$BACKUP_DIR/meta"
    meta_tmp="${meta_file}.tmp.$$"
    {
        printf 'timestamp=%s\n' "$BACKUP_TIMESTAMP"
        printf 'from_version=%s\n' "$OLD_VERSION"
        printf 'to_version=%s\n' "$NEW_VERSION"
        printf 'package_sha256=%s\n' "$PKG_SHA"
        printf 'state_dir=%s\n' "$STATE_DIR"
        printf 'had_updater=%s\n' "$HAD_UPDATER"
        printf 'had_web=%s\n' "$HAD_WEB"
        printf 'schema_after=%s\n' "$SCHEMA_AFTER"
        printf 'status=%s\n' "$META_STATUS"
    } > "$meta_tmp" || return 1
    chown root:root "$meta_tmp" || return 1
    chmod 0600 "$meta_tmp" || return 1
    mv -f -- "$meta_tmp" "$meta_file" || return 1
    return 0
}

record_job_result() {
    [ -n "$HELPER_JOB_ID" ] || return 0
    [ "$JOB_RECORDED" -eq 0 ] || return 0
    if "$BIN_PATH" --config "$CONFIG_PATH" update record "$HELPER_JOB_ID" "$1" \
        --stage "$2" --backup-dir "$3" --error "$4" --json >/dev/null 2>&1; then
        JOB_RECORDED=1
        return 0
    fi
    echo "r3panel-update: warning: could not record update job $HELPER_JOB_ID result" >&2
    return 1
}

record_stage() {
    stage_name=$1
    percent=$2
    message=${3:-}
    [ -n "$HELPER_JOB_ID" ] || return 0
    JOB_STAGE=$stage_name
    JOB_PERCENT=$percent
    if [ -n "$message" ]; then
        "$BIN_PATH" --config "$CONFIG_PATH" update progress "$HELPER_JOB_ID" \
            "$stage_name" --percent "$percent" --message "$message" >/dev/null 2>&1 || true
    else
        "$BIN_PATH" --config "$CONFIG_PATH" update progress "$HELPER_JOB_ID" \
            "$stage_name" --percent "$percent" >/dev/null 2>&1 || true
    fi
}

record_log() {
    [ -n "$HELPER_JOB_ID" ] || return 0
    stage_name=${JOB_STAGE:-preparing}
    percent=${JOB_PERCENT:-0}
    "$BIN_PATH" --config "$CONFIG_PATH" update progress "$HELPER_JOB_ID" \
        "$stage_name" --percent "$percent" --message "$1" >/dev/null 2>&1 || true
}

load_environment() {
    [ "$(id -u)" -eq 0 ] || fail "run as root"
    for tool in awk curl flock grep install mktemp openssl sed sha256sum stat \
        systemctl tar tr uname; do
        command -v "$tool" >/dev/null 2>&1 || fail "required command $tool is missing"
    done
    root_owned_regular "$CONFIG_PATH" || fail "config $CONFIG_PATH must be a root-owned, non-symlink, non-group/world-writable file"
    root_owned_regular "$MANIFEST" || fail "manifest $MANIFEST must be a root-owned, non-symlink, non-group/world-writable file"
    STATE_DIR=$(config_get state_dir /var/lib/r3panel)
    RUN_DIR=$(config_get run_dir /run/r3panel)
    USER_ROOT_DIR=$(config_get user_root /home)
    valid_abs_path "$STATE_DIR" || fail "state_dir in $CONFIG_PATH is not a safe absolute path"
    valid_abs_path "$RUN_DIR" || fail "run_dir in $CONFIG_PATH is not a safe absolute path"
    valid_abs_path "$USER_ROOT_DIR" || fail "user_root in $CONFIG_PATH is not a safe absolute path"
    [ -d "$STATE_DIR" ] && [ ! -L "$STATE_DIR" ] || fail "state directory $STATE_DIR is missing or a symlink"
    [ -d "$RUN_DIR" ] && [ ! -L "$RUN_DIR" ] || fail "run directory $RUN_DIR is missing or a symlink"
    PANEL_UID=$(id -u r3panel 2>/dev/null || true)
    [ -n "$PANEL_UID" ] || fail "r3panel system user is missing"
    [ "$(stat -c '%u' "$STATE_DIR")" = "$PANEL_UID" ] || fail "state directory $STATE_DIR must be owned by r3panel"
    for state_file in state.db state.db-wal state.db-shm secrets.key; do
        [ ! -L "$STATE_DIR/$state_file" ] || fail "refusing symlink in panel state: $STATE_DIR/$state_file"
    done
    [ -f "$STATE_DIR/state.db" ] || fail "panel state database $STATE_DIR/state.db is missing"
    [ -d "$RUN_DIR/queue" ] || fail "panel queue directory $RUN_DIR/queue is missing"
}

load_current_release() {
    [ -f "$BIN_PATH" ] && [ ! -L "$BIN_PATH" ] && [ -x "$BIN_PATH" ] \
        || fail "installed binary $BIN_PATH is missing or a symlink"
    [ -f "$HELPER_PATH" ] && [ ! -L "$HELPER_PATH" ] && [ -x "$HELPER_PATH" ] \
        || fail "installed helper $HELPER_PATH is missing or a symlink"
    old_line=$("$BIN_PATH" version 2>/dev/null) || fail "cannot run installed r3panel binary"
    OLD_VERSION=${old_line#r3panel }
    [ "$old_line" = "r3panel $OLD_VERSION" ] && is_version "$OLD_VERSION" \
        || fail "unexpected installed r3panel version output"
    systemctl is-active --quiet r3panel.service \
        || fail "r3panel.service is not active; repair the installation before updating"
    capture_service_state
}

capture_service_state() {
    QUEUE_WAS_ACTIVE=0
    if systemctl is-active --quiet r3panel-queue.path; then
        QUEUE_WAS_ACTIVE=1
    fi
    TIMER_WAS_ACTIVE=0
    if systemctl is-active --quiet r3panel-helper.timer; then
        TIMER_WAS_ACTIVE=1
    fi
    CRON_WAS_ACTIVE=0
    if systemctl is-active --quiet r3panel-cron.path; then
        CRON_WAS_ACTIVE=1
    fi
}

select_release_target() {
    case "$(uname -m)" in
        x86_64) TARGET=x86_64-unknown-linux-musl ;;
        aarch64|arm64) TARGET=aarch64-unknown-linux-musl ;;
        *) fail "unsupported architecture $(uname -m)" ;;
    esac
    PACKAGE_NAME="r3panel-$TARGET.tar.gz"
}

stage_release_inputs() {
    record_stage downloading 10 "Preparing release package"
    STAGE=$(mktemp -d /var/tmp/r3panel-update.XXXXXX) || fail "cannot create staging directory"
    chmod 0755 "$STAGE" || fail "cannot set staging directory mode"
    fetch_dir="$STAGE/fetch"
    install -d -m 0755 -o root -g root "$fetch_dir" || fail "cannot create fetch directory"
    if [ -n "$PACKAGE_PATH" ]; then
        stage "staging local release package"
        [ -f "$PACKAGE_PATH" ] || fail "package $PACKAGE_PATH not found"
        [ ! -L "$PACKAGE_PATH" ] || fail "package must not be a symlink"
        PKG_BASENAME=$(basename "$PACKAGE_PATH")
        PKG_FILE="$fetch_dir/$PKG_BASENAME"
        cp -- "$PACKAGE_PATH" "$PKG_FILE" || fail "cannot copy package into staging"
        [ -n "$CHECKSUMS_PATH" ] || CHECKSUMS_PATH="$(dirname "$PACKAGE_PATH")/SHA256SUMS"
        [ -n "$SIGNATURE_PATH" ] || SIGNATURE_PATH="$(dirname "$PACKAGE_PATH")/SHA256SUMS.sig"
        [ -f "$CHECKSUMS_PATH" ] || fail "checksums file not found: $CHECKSUMS_PATH"
        [ -f "$SIGNATURE_PATH" ] || fail "signature file not found: $SIGNATURE_PATH"
        cp -- "$CHECKSUMS_PATH" "$fetch_dir/SHA256SUMS" || fail "cannot copy checksums into staging"
        cp -- "$SIGNATURE_PATH" "$fetch_dir/SHA256SUMS.sig" || fail "cannot copy signature into staging"
        CHECKSUMS_PATH="$fetch_dir/SHA256SUMS"
        SIGNATURE_PATH="$fetch_dir/SHA256SUMS.sig"
        return 0
    fi
    PKG_BASENAME=$PACKAGE_NAME
    PKG_FILE="$fetch_dir/$PKG_BASENAME"
    release_base=${BASE_URL:-$DEFAULT_RELEASE_BASE}
    case "$release_base" in
        https://*) ;;
        *) fail "--base-url must use https://" ;;
    esac
    release_url="${release_base%/}/v${TARGET_VERSION}"
    stage "downloading release $TARGET_VERSION artifacts"
    CHECKSUMS_PATH="$fetch_dir/SHA256SUMS"
    SIGNATURE_PATH="$fetch_dir/SHA256SUMS.sig"
    download_file "$release_url/SHA256SUMS" "$CHECKSUMS_PATH"
    download_file "$release_url/SHA256SUMS.sig" "$SIGNATURE_PATH"
    download_file "$release_url/$PACKAGE_NAME" "$PKG_FILE"
}

verify_release_artifacts() {
    record_stage verifying 22
    stage "verifying release signature and SHA-256 checksums"
    [ -n "$TRUSTED_KEY_PATH" ] || TRUSTED_KEY_PATH=$TRUSTED_KEY
    root_owned_regular "$TRUSTED_KEY_PATH" \
        || fail "trusted release key $TRUSTED_KEY_PATH must be root-owned, non-symlink and not group/world writable"
    openssl pkeyutl -verify -pubin -inkey "$TRUSTED_KEY_PATH" -rawin \
        -in "$CHECKSUMS_PATH" -sigfile "$SIGNATURE_PATH" >/dev/null 2>&1 \
        || fail "release checksum signature verification failed"
    expected_sha=$(awk -v want="$PKG_BASENAME" '
        {
            name = $2
            sub(/^\*/, "", name)
            if (name == want) {
                print $1
                exit
            }
        }
    ' "$CHECKSUMS_PATH")
    [ -n "$expected_sha" ] || fail "checksum for $PKG_BASENAME is missing from SHA256SUMS"
    printf '%s' "$expected_sha" | grep -Eq '^[0-9a-f]{64}$' || fail "malformed checksum for $PKG_BASENAME"
    PKG_SHA=$(sha256sum "$PKG_FILE" | awk '{print $1}')
    [ "$PKG_SHA" = "$expected_sha" ] || fail "SHA-256 mismatch for $PKG_BASENAME"
    stage "signed release artifacts verified"
}

extract_release_package() {
    record_stage extracting 32
    stage "extracting release package"
    entries="$STAGE/archive.entries"
    tar -tzf "$PKG_FILE" > "$entries" || fail "package is not a valid tar.gz archive"
    [ -s "$entries" ] || fail "package archive is empty"
    while IFS= read -r entry; do
        case "$entry" in
            ""|/*|..|../*|*/..|*/../*) fail "package archive contains an unsafe path" ;;
        esac
    done < "$entries"
    first_entry=$(head -n 1 "$entries")
    expected_top="r3panel-$TARGET"
    [ "${first_entry%%/*}" = "$expected_top" ] || fail "unexpected package top-level directory"
    while IFS= read -r entry; do
        case "$entry" in
            "$expected_top"|"$expected_top/"*) ;;
            *) fail "package entry outside $expected_top" ;;
        esac
    done < "$entries"
    LC_ALL=C tar -tvzf "$PKG_FILE" | awk '
        substr($0, 1, 1) != "-" && substr($0, 1, 1) != "d" { bad = 1 }
        END { exit bad ? 1 : 0 }
    ' || fail "package archive contains symlinks or special files"
    mkdir -p "$STAGE/extract" || fail "cannot create extraction directory"
    tar --no-same-owner --no-same-permissions -xzf "$PKG_FILE" -C "$STAGE/extract" \
        || fail "cannot extract package"
    if find "$STAGE/extract" -type l -print | grep -q .; then
        fail "package contains symlinks"
    fi
    NEW_ROOT="$STAGE/extract/$expected_top"
    for required in r3panel r3panel-helper scripts/update.sh web/index.html \
        scripts/install.sh scripts/adminer-wrapper.php; do
        [ -f "$NEW_ROOT/$required" ] && [ ! -L "$NEW_ROOT/$required" ] \
            || fail "package is missing $required"
    done
    [ -d "$NEW_ROOT/web/assets" ] || fail "package is missing web/assets"
    chmod 0755 "$NEW_ROOT/r3panel" "$NEW_ROOT/r3panel-helper" || fail "cannot prepare staged binaries"
}

prepare_adminer_theme() {
    record_stage preparing_assets 42
    stage "downloading latest Adminer theme from main"
    ADMINER_THEME_DIR="$STAGE/adminer-theme"
    install -d -m 0755 -o root -g root "$ADMINER_THEME_DIR" \
        || fail "cannot create Adminer theme staging directory"
    theme_base="https://raw.githubusercontent.com/${ADMINER_THEME_REPO}/${ADMINER_THEME_BRANCH}"
    download_file "$theme_base/adminer.js" "$ADMINER_THEME_DIR/adminer.js"
    [ -s "$ADMINER_THEME_DIR/adminer.js" ] || fail "downloaded Adminer theme JS is empty"
    download_file "$theme_base/adminer.css" "$ADMINER_THEME_DIR/adminer.css"
    [ -s "$ADMINER_THEME_DIR/adminer.css" ] || fail "downloaded Adminer theme CSS is empty"
    grep -q 'at-adminer-header' "$ADMINER_THEME_DIR/adminer.js" \
        || fail "downloaded Adminer theme JS is invalid"
    grep -q 'at-adminer-root' "$ADMINER_THEME_DIR/adminer.css" \
        || fail "downloaded Adminer theme CSS is invalid"
}

prepare_upstream_assets() {
    record_stage preparing_assets 48
    stage "downloading latest Adminer and Dufs releases"
    UPSTREAM_DIR="$STAGE/upstream"
    install -d -m 0700 -o root -g root "$UPSTREAM_DIR" \
        || fail "cannot create upstream staging directory"

    dufs_json="$UPSTREAM_DIR/dufs-release.json"
    download_file "https://api.github.com/repos/sigoden/dufs/releases/latest" "$dufs_json"
    dufs_tag=$(release_tag "$dufs_json") || dufs_tag=
    [ -n "$dufs_tag" ] || fail "could not resolve the latest Dufs release"
    dufs_version=${dufs_tag#v}
    case "$(uname -m)" in
        x86_64) dufs_asset="dufs-v${dufs_version}-x86_64-unknown-linux-musl.tar.gz" ;;
        aarch64|arm64) dufs_asset="dufs-v${dufs_version}-aarch64-unknown-linux-musl.tar.gz" ;;
        *) fail "unsupported architecture $(uname -m)" ;;
    esac
    dufs_sha=$(release_asset_digest "$dufs_json" "$dufs_asset") || dufs_sha=
    [ -n "$dufs_sha" ] || fail "latest Dufs release $dufs_tag has no SHA-256 digest for $dufs_asset"
    download_file "https://github.com/sigoden/dufs/releases/download/${dufs_tag}/${dufs_asset}" \
        "$UPSTREAM_DIR/$dufs_asset"
    actual_sha=$(sha256sum "$UPSTREAM_DIR/$dufs_asset" | awk '{ print $1 }')
    [ "$actual_sha" = "$dufs_sha" ] || fail "SHA-256 mismatch for $dufs_asset"
    install -d -m 0700 "$UPSTREAM_DIR/dufs" || fail "cannot stage Dufs binary"
    tar --no-same-owner -xzf "$UPSTREAM_DIR/$dufs_asset" -C "$UPSTREAM_DIR/dufs" dufs \
        || fail "cannot extract Dufs release"
    [ -f "$UPSTREAM_DIR/dufs/dufs" ] && [ ! -L "$UPSTREAM_DIR/dufs/dufs" ] \
        || fail "Dufs archive did not contain a regular binary"
    [ -s "$UPSTREAM_DIR/dufs/dufs" ] || fail "Dufs binary is empty"
    "$UPSTREAM_DIR/dufs/dufs" --version >/dev/null 2>&1 \
        || fail "downloaded Dufs binary cannot run on this host"

    adminer_json="$UPSTREAM_DIR/adminer-release.json"
    download_file "https://api.github.com/repos/vrana/adminer/releases/latest" "$adminer_json"
    adminer_tag=$(release_tag "$adminer_json") || adminer_tag=
    [ -n "$adminer_tag" ] || fail "could not resolve the latest Adminer release"
    adminer_version=${adminer_tag#v}
    adminer_asset="adminer-${adminer_version}.php"
    adminer_sha=$(release_asset_digest "$adminer_json" "$adminer_asset") || adminer_sha=
    [ -n "$adminer_sha" ] || fail "latest Adminer release $adminer_tag has no SHA-256 digest for $adminer_asset"
    download_file "https://github.com/vrana/adminer/releases/download/${adminer_tag}/${adminer_asset}" \
        "$UPSTREAM_DIR/adminer.php"
    actual_sha=$(sha256sum "$UPSTREAM_DIR/adminer.php" | awk '{ print $1 }')
    [ "$actual_sha" = "$adminer_sha" ] || fail "SHA-256 mismatch for $adminer_asset"
    [ -s "$UPSTREAM_DIR/adminer.php" ] || fail "downloaded Adminer file is empty"
    grep -q 'Adminer' "$UPSTREAM_DIR/adminer.php" || fail "downloaded Adminer file is invalid"
}

validate_staged_release() {
    record_stage validating 55
    stage "validating staged r3panel and helper versions"
    new_line=$("$NEW_ROOT/r3panel" version 2>/dev/null) || fail "staged r3panel binary cannot run on this host"
    NEW_VERSION=${new_line#r3panel }
    [ "$new_line" = "r3panel $NEW_VERSION" ] && is_version "$NEW_VERSION" \
        || fail "unexpected staged r3panel version output"
    helper_line=$("$NEW_ROOT/r3panel-helper" version 2>/dev/null) || fail "staged r3panel-helper cannot run on this host"
    [ "$helper_line" = "r3panel-helper $NEW_VERSION" ] \
        || fail "staged helper version does not match staged r3panel version"
    if [ -n "$TARGET_VERSION" ] && [ "$NEW_VERSION" != "$TARGET_VERSION" ]; then
        fail "package version $NEW_VERSION does not match requested $TARGET_VERSION"
    fi
    if ! version_ge "$NEW_VERSION" "$OLD_VERSION" && [ "$ALLOW_DOWNGRADE" -ne 1 ]; then
        fail "refusing downgrade from $OLD_VERSION to $NEW_VERSION (use --allow-downgrade)"
    fi
    stage "staged release version $NEW_VERSION validated"
}

prepare_release() {
    select_release_target
    stage_release_inputs
    verify_release_artifacts
    extract_release_package
    prepare_adminer_theme
    prepare_upstream_assets
    validate_staged_release
}

stop_control_plane() {
    drain=$1
    record_stage quiescing 60
    stage "quiescing only the r3panel control-plane units"
    UNIT_STOPPED=1
    systemctl stop r3panel-queue.path r3panel-helper.timer r3panel-cron.path >/dev/null 2>&1 || true
    systemctl stop r3panel.service >/dev/null 2>&1 || true
    if systemctl is-active --quiet r3panel.service; then
        fail "r3panel.service did not stop"
    fi
    if [ "$FROM_HELPER" -eq 0 ]; then
        systemctl stop r3panel-helper.service >/dev/null 2>&1 || true
        if systemctl is-active --quiet r3panel-helper.service; then
            fail "r3panel-helper.service did not stop"
        fi
    fi
    if [ "$drain" -eq 1 ] && queue_has_pending; then
        if [ "$FROM_HELPER" -eq 0 ]; then
            systemctl start r3panel-helper.service >/dev/null 2>&1 \
                || fail "pending helper queue could not be drained"
        else
            "$HELPER_PATH" --config "$CONFIG_PATH" drain >/dev/null 2>&1 \
                || fail "pending helper queue could not be drained"
        fi
        if queue_has_pending; then
            fail "helper queue is still pending; retry the update later"
        fi
    fi
}

prepare_backup_directory() {
    for dir in /var/backups "/var/backups/r3panel" "$BACKUP_ROOT"; do
        [ ! -L "$dir" ] || fail "refusing symlinked backup path $dir"
    done
    if [ ! -d /var/backups ]; then
        install -d -m 0755 -o root -g root /var/backups || fail "cannot create /var/backups"
    fi
    if [ ! -d /var/backups/r3panel ]; then
        install -d -m 0700 -o root -g root /var/backups/r3panel \
            || fail "cannot create backup directory"
    fi
    install -d -m 0700 -o root -g root "$BACKUP_ROOT" || fail "cannot create backup root"
    chown root:root /var/backups/r3panel "$BACKUP_ROOT" || fail "cannot set backup ownership"
    chmod 0700 /var/backups/r3panel "$BACKUP_ROOT" || fail "cannot set backup mode"
    BACKUP_TIMESTAMP=$(date -u +%Y%m%dT%H%M%SZ)
    BACKUP_DIR="$BACKUP_ROOT/$BACKUP_TIMESTAMP-$OLD_VERSION-to-$NEW_VERSION"
    suffix=1
    while [ -e "$BACKUP_DIR" ]; do
        BACKUP_DIR="$BACKUP_ROOT/$BACKUP_TIMESTAMP-$OLD_VERSION-to-$NEW_VERSION-$suffix"
        suffix=$((suffix + 1))
    done
    install -d -m 0700 -o root -g root "$BACKUP_DIR" || fail "cannot create backup"
    install -d -m 0700 -o root -g root "$BACKUP_DIR/state" || fail "cannot create state backup"
}

copy_backup_control_files() {
    cp -a "$CONFIG_PATH" "$BACKUP_DIR/r3panel.conf" || fail "cannot back up configuration"
    cp -a "$MANIFEST" "$BACKUP_DIR/install-manifest" || fail "cannot back up manifest"
    cp -a "$BIN_PATH" "$BACKUP_DIR/r3panel" || fail "cannot back up r3panel binary"
    cp -a "$HELPER_PATH" "$BACKUP_DIR/r3panel-helper" || fail "cannot back up helper binary"
    HAD_UPDATER=0
    if [ -f "$UPDATER_PATH" ]; then
        [ ! -L "$UPDATER_PATH" ] || fail "refusing symlinked updater path"
        cp -a "$UPDATER_PATH" "$BACKUP_DIR/r3panel-update" || fail "cannot back up updater"
        HAD_UPDATER=1
    fi
    for adminer_backup in \
        "adminer-wrapper.php:$ADMINER_WRAPPER_PATH:0644" \
        "adminer.php:$ADMINER_PHP_PATH:0644" \
        "adminer.js:$ADMINER_JS_PATH:0644" \
        "adminer.css:$ADMINER_CSS_PATH:0644" \
        "dufs:$DUFS_BIN_PATH:0755"; do
        adminer_name=${adminer_backup%%:*}
        adminer_rest=${adminer_backup#*:}
        adminer_source=${adminer_rest%:*}
        if [ -e "$adminer_source" ]; then
            [ ! -L "$adminer_source" ] || fail "refusing symlinked upstream asset $adminer_source"
            cp -a "$adminer_source" "$BACKUP_DIR/$adminer_name" \
                || fail "cannot back up upstream asset $adminer_source"
        fi
    done
    HAD_WEB=0
    if [ -d "$WEB_PATH" ] && [ ! -L "$WEB_PATH" ]; then
        tar -C "$WEB_ROOT" -czf "$BACKUP_DIR/web.tar.gz" web || fail "cannot back up WebUI"
        HAD_WEB=1
    fi
}

copy_backup_state_files() {
    for state_file in state.db state.db-wal state.db-shm secrets.key; do
        if [ -e "$STATE_DIR/$state_file" ]; then
            cp -a "$STATE_DIR/$state_file" "$BACKUP_DIR/state/$state_file" \
                || fail "cannot back up $state_file"
        fi
    done
    [ -f "$BACKUP_DIR/state/state.db" ] || fail "state backup is incomplete"
}

create_backup() {
    record_stage backing_up 68
    stage "creating a root-only update backup"
    prepare_backup_directory
    copy_backup_control_files
    copy_backup_state_files
    META_STATUS=prepared
    write_meta || fail "cannot write backup metadata"
    stage "backup stored at $BACKUP_DIR"
}

prepare_preflight_tree() {
    PRE="$STAGE/preflight"
    install -d -m 0755 -o root -g root "$PRE" || fail "cannot create preflight directory"
    install -d -m 0750 -o r3panel -g r3panel-web "$PRE/state" || fail "cannot create preflight state"
    install -d -m 0751 -o r3panel -g r3panel-web "$PRE/run" || fail "cannot create preflight run dir"
    install -d -m 0755 -o r3panel -g r3panel-web "$PRE/home" || fail "cannot create preflight user root"
    cp -a "$BACKUP_DIR/state/." "$PRE/state/" || fail "cannot copy state for preflight"
    chown -R r3panel:r3panel-web "$PRE/state" || fail "cannot set preflight state ownership"
    chmod 0750 "$PRE/state" || fail "cannot set preflight state mode"
}

render_preflight_config() {
    awk -v state="$PRE/state" -v run="$PRE/run" -v tenant_root="$PRE/home" '
        {
            original = $0
            line = $0
            sub(/#.*/, "", line)
            pos = index(line, "=")
            if (pos > 0) {
                key = substr(line, 1, pos - 1)
                gsub(/^[[:space:]]+|[[:space:]]+$/, "", key)
                if (key == "state_dir") {
                    print "state_dir = " state
                    seen_state = 1
                    next
                }
                if (key == "run_dir") {
                    print "run_dir = " run
                    seen_run = 1
                    next
                }
                if (key == "user_root") {
                    print "user_root = " tenant_root
                    seen_home = 1
                    next
                }
            }
            print original
        }
        END {
            if (!seen_state) print "state_dir = " state
            if (!seen_run) print "run_dir = " run
            if (!seen_home) print "user_root = " tenant_root
        }
    ' "$CONFIG_PATH" > "$PRE/r3panel.conf" || fail "cannot render preflight config"
    chown root:r3panel-web "$PRE/r3panel.conf" || fail "cannot set preflight config ownership"
    chmod 0640 "$PRE/r3panel.conf" || fail "cannot set preflight config mode"
}

preflight_init() {
    if ! "$NEW_ROOT/r3panel" --config "$PRE/r3panel.conf" init --json \
        > "$PRE/init.json" 2> "$PRE/init.err"; then
        cat "$PRE/init.err" >&2 || true
        fail "preflight migration failed; live state was not changed"
    fi
    SCHEMA_AFTER=$(sed -n 's/.*"schema":[[:space:]]*\([0-9][0-9]*\).*/\1/p' "$PRE/init.json" | head -n 1)
    [ -n "$SCHEMA_AFTER" ] || fail "preflight migration returned no schema version"
}

preflight_migration() {
    record_stage preflighting 75
    stage "preflighting database migration against a copy of panel state"
    prepare_preflight_tree
    render_preflight_config
    preflight_init
    write_meta || fail "cannot update backup metadata"
    stage "preflight migration passed (schema $SCHEMA_AFTER)"
}

validate_restore_inputs() {
    [ -n "$BACKUP_DIR" ] && [ -d "$BACKUP_DIR" ] || return 1
    [ -f "$BACKUP_DIR/r3panel" ] && [ -f "$BACKUP_DIR/r3panel-helper" ] || return 1
    [ -f "$BACKUP_DIR/state/state.db" ] || return 1
}

restore_release_files() {
    install_atomic "$BACKUP_DIR/r3panel" "$BIN_PATH" 0755 || return 1
    install_atomic "$BACKUP_DIR/r3panel-helper" "$HELPER_PATH" 0755 || return 1
    if [ "$HAD_UPDATER" -eq 1 ] && [ -f "$BACKUP_DIR/r3panel-update" ]; then
        install_atomic "$BACKUP_DIR/r3panel-update" "$UPDATER_PATH" 0755 || return 1
    else
        rm -f -- "$UPDATER_PATH" || return 1
    fi
}

restore_web_backup() {
    if [ "$HAD_WEB" -eq 1 ] && [ -f "$BACKUP_DIR/web.tar.gz" ]; then
        rb="$STAGE/rollback-web"
        rm -rf -- "$rb"
        mkdir -p "$rb" || return 1
        tar -xzf "$BACKUP_DIR/web.tar.gz" -C "$rb" || return 1
        sync_web_dir "$rb/web" || return 1
        return 0
    fi
    if [ -L "$WEB_PATH" ]; then
        rm -f -- "$WEB_PATH" || return 1
    elif [ -e "$WEB_PATH" ]; then
        rm -rf -- "$WEB_PATH" || return 1
    fi
}

restore_state_backup() {
    for state_file in state.db state.db-wal state.db-shm secrets.key; do
        target="$STATE_DIR/$state_file"
        if [ -e "$BACKUP_DIR/state/$state_file" ]; then
            tmp="${target}.rollback.$$"
            cp -a "$BACKUP_DIR/state/$state_file" "$tmp" || return 1
            mv -f -- "$tmp" "$target" || return 1
        else
            rm -f -- "$target" || return 1
        fi
    done
}

restore_metadata_backup() {
    if [ -f "$BACKUP_DIR/r3panel.conf" ]; then
        tmp="$CONFIG_PATH.rollback.$$"
        cp -a "$BACKUP_DIR/r3panel.conf" "$tmp" || return 1
        mv -f -- "$tmp" "$CONFIG_PATH" || return 1
    fi
    if [ -f "$BACKUP_DIR/install-manifest" ]; then
        tmp="$MANIFEST.rollback.$$"
        cp -a "$BACKUP_DIR/install-manifest" "$tmp" || return 1
        mv -f -- "$tmp" "$MANIFEST" || return 1
    fi
}

restore_adminer_assets() {
    for adminer_restore in \
        "adminer-wrapper.php:$ADMINER_WRAPPER_PATH:0644" \
        "adminer.php:$ADMINER_PHP_PATH:0644" \
        "adminer.js:$ADMINER_JS_PATH:0644" \
        "adminer.css:$ADMINER_CSS_PATH:0644" \
        "dufs:$DUFS_BIN_PATH:0755"; do
        adminer_name=${adminer_restore%%:*}
        adminer_rest=${adminer_restore#*:}
        adminer_mode=${adminer_rest##*:}
        adminer_target=${adminer_rest%:*}
        if [ -f "$BACKUP_DIR/$adminer_name" ] && [ ! -L "$BACKUP_DIR/$adminer_name" ]; then
            install_atomic "$BACKUP_DIR/$adminer_name" "$adminer_target" "$adminer_mode" || return 1
        fi
    done
    return 0
}

restore_backup() {
    validate_restore_inputs || return 1
    restore_release_files || return 1
    restore_adminer_assets || return 1
    restore_web_backup || return 1
    restore_state_backup || return 1
    restore_metadata_backup || return 1
    return 0
}

resume_services() {
    # A failing candidate can hit StartLimitBurst; clear failed/rate-limit state
    # before starting the restored release so rollback cannot be refused.
    systemctl reset-failed r3panel.service r3panel-queue.path r3panel-helper.timer r3panel-cron.path \
        >/dev/null 2>&1 || true
    if [ "$FROM_HELPER" -eq 0 ]; then
        systemctl reset-failed r3panel-helper.service >/dev/null 2>&1 || true
    fi
    systemctl start r3panel.service >/dev/null 2>&1 || true
    if [ "$QUEUE_WAS_ACTIVE" -eq 1 ]; then
        systemctl start r3panel-queue.path >/dev/null 2>&1 || true
    fi
    if [ "$TIMER_WAS_ACTIVE" -eq 1 ]; then
        systemctl start r3panel-helper.timer >/dev/null 2>&1 || true
    fi
    if [ "$CRON_WAS_ACTIVE" -eq 1 ]; then
        systemctl start r3panel-cron.path >/dev/null 2>&1 || true
    fi
    if [ "$FROM_HELPER" -eq 0 ]; then
        systemctl start r3panel-helper.service >/dev/null 2>&1 || true
    fi
}

verify_panel_health() {
    expected=$1
    elapsed=0
    while [ "$elapsed" -lt "$HEALTH_TIMEOUT" ]; do
        if systemctl is-active --quiet r3panel.service; then
            if [ -S "$RUN_DIR/api.sock" ] && \
                curl -fsS --max-time 2 --unix-socket "$RUN_DIR/api.sock" \
                    http://localhost/v1/health 2>/dev/null | \
                    grep -q '"ok"[[:space:]]*:[[:space:]]*true'; then
                installed=$("$BIN_PATH" version 2>/dev/null | awk '$1 == "r3panel" { print $2 }' || true)
                if [ "$installed" = "$expected" ]; then
                    return 0
                fi
            fi
        fi
        elapsed=$((elapsed + 1))
        sleep 1
    done
    return 1
}

perform_rollback() {
    ROLLBACK_OK=0
    record_stage rolling_back 90
    stage "activation failed; rolling back to r3panel $OLD_VERSION"
    systemctl stop r3panel-queue.path r3panel-helper.timer r3panel-cron.path r3panel.service \
        >/dev/null 2>&1 || true
    if [ "$FROM_HELPER" -eq 0 ]; then
        systemctl stop r3panel-helper.service >/dev/null 2>&1 || true
    fi
    if restore_backup; then
        SWITCHED=0
        resume_services
        if verify_panel_health "$OLD_VERSION"; then
            stage "rolled back to r3panel $OLD_VERSION; backup retained at $BACKUP_DIR"
            ROLLBACK_OK=1
            JOB_STAGE=rolled_back
        else
            stage "CRITICAL restore finished but old panel health check failed; backup at $BACKUP_DIR"
            JOB_STAGE=rollback_failed
        fi
    else
        stage "CRITICAL rollback failed; backup at $BACKUP_DIR"
        JOB_STAGE=rollback_failed
    fi
    }

prune_backups() {
    [ -d "$BACKUP_ROOT" ] || return 0
    list="$STAGE/backup-list.$$"
    find "$BACKUP_ROOT" -mindepth 1 -maxdepth 1 -type d \
        -name '[0-9]*Z-*-to-*' -print | LC_ALL=C sort > "$list" || return 1
    total=$(grep -c . "$list" 2>/dev/null || true)
    if [ "$total" -le "$KEEP_BACKUPS" ]; then
        return 0
    fi
    remove_count=$((total - KEEP_BACKUPS))
    while IFS= read -r old; do
        [ -n "$old" ] || continue
        [ -f "$old/meta" ] || continue
        case "$old" in
            "$BACKUP_ROOT"/*) rm -rf -- "$old" || return 1 ;;
        esac
        remove_count=$((remove_count - 1))
        [ "$remove_count" -gt 0 ] || break
    done < "$list"
    return 0
}

on_exit() {
    rc=$?
    trap - EXIT INT TERM HUP
    set +e
    if [ "$COMMITTED" -eq 0 ]; then
        if [ "$SWITCHED" -eq 1 ] && [ -n "$BACKUP_DIR" ] && [ -f "$BACKUP_DIR/meta" ]; then
            perform_rollback
            if [ "$ROLLBACK_OK" -ne 1 ]; then
                rc=1
            fi
        elif [ "$UNIT_STOPPED" -eq 1 ]; then
            resume_services
            if ! verify_panel_health "$OLD_VERSION"; then
                echo "r3panel-update: CRITICAL old panel did not recover after abort; check systemctl status r3panel.service" >&2
                rc=1
            fi
        fi
        if [ -n "$HELPER_JOB_ID" ]; then
            if [ -z "$JOB_ERROR" ]; then
                JOB_ERROR="update failed (exit $rc)"
            fi
            record_log "update failed at stage $JOB_STAGE (exit $rc): $JOB_ERROR"
            if ! record_job_result failed "$JOB_STAGE" "${BACKUP_DIR:-}" "$JOB_ERROR"; then
                echo "r3panel-update: CRITICAL could not record failed status for update job $HELPER_JOB_ID" >&2
                rc=1
            fi
        fi
    fi
    if [ -n "$STAGE" ] && [ -d "$STAGE" ]; then
        rm -rf -- "$STAGE"
    fi
    exit "$rc"
}

resolve_backup_path() {
    if [ -n "$BACKUP_INPUT" ]; then
        BACKUP_DIR=$BACKUP_INPUT
        return 0
    fi
    [ -d "$BACKUP_ROOT" ] || fail "no update backups found under $BACKUP_ROOT"
    BACKUP_DIR=
    for candidate in "$BACKUP_ROOT"/*; do
        if [ -d "$candidate" ] && [ ! -L "$candidate" ] && [ -f "$candidate/meta" ]; then
            BACKUP_DIR=$candidate
        fi
    done
    [ -n "$BACKUP_DIR" ] || fail "no update backups found under $BACKUP_ROOT"
}

validate_backup_metadata() {
    valid_abs_path "$BACKUP_DIR" || fail "backup path must be absolute"
    [ -d "$BACKUP_DIR" ] && [ ! -L "$BACKUP_DIR" ] || fail "backup directory $BACKUP_DIR is missing or a symlink"
    [ "$(stat -c '%u' "$BACKUP_DIR")" = "0" ] || fail "backup directory must be root-owned"
    [ -z "$(find "$BACKUP_DIR" -maxdepth 1 -perm /022 -print 2>/dev/null)" ] \
        || fail "backup directory must not be group/world writable"
    [ -f "$BACKUP_DIR/meta" ] && [ -f "$BACKUP_DIR/r3panel" ] && \
        [ -f "$BACKUP_DIR/r3panel-helper" ] && [ -f "$BACKUP_DIR/state/state.db" ] \
        || fail "backup is incomplete"
    OLD_VERSION=$(meta_get "$BACKUP_DIR/meta" from_version)
    backup_to=$(meta_get "$BACKUP_DIR/meta" to_version)
    backup_state=$(meta_get "$BACKUP_DIR/meta" state_dir)
    HAD_UPDATER=$(meta_get "$BACKUP_DIR/meta" had_updater)
    HAD_WEB=$(meta_get "$BACKUP_DIR/meta" had_web)
    BACKUP_TIMESTAMP=$(meta_get "$BACKUP_DIR/meta" timestamp)
    is_version "$OLD_VERSION" && is_version "$backup_to" \
        || fail "backup metadata has invalid versions"
    [ "$backup_state" = "$STATE_DIR" ] || fail "backup state_dir does not match the installed configuration"
    case "$HAD_UPDATER" in 0|1) ;; *) fail "backup metadata has invalid had_updater" ;; esac
    case "$HAD_WEB" in 0|1) ;; *) fail "backup metadata has invalid had_web" ;; esac
    if [ "$HAD_UPDATER" -eq 1 ]; then
        [ -f "$BACKUP_DIR/r3panel-update" ] || fail "backup is missing r3panel-update"
    fi
}

select_backup() {
    resolve_backup_path
    validate_backup_metadata
}

activate_release_files() {
    record_stage activating 82
    stage "activating r3panel $NEW_VERSION"
    SWITCHED=1
    install -d -m 0755 -o root -g root /usr/local/sbin || fail "cannot prepare /usr/local/sbin"
    install_atomic "$NEW_ROOT/r3panel" "$BIN_PATH" 0755 || fail "cannot install r3panel binary"
    install_atomic "$NEW_ROOT/r3panel-helper" "$HELPER_PATH" 0755 || fail "cannot install helper binary"
    install_atomic "$NEW_ROOT/scripts/update.sh" "$UPDATER_PATH" 0755 || fail "cannot install updater"
    install_atomic "$NEW_ROOT/scripts/adminer-wrapper.php" "$ADMINER_WRAPPER_PATH" 0644 || fail "cannot install Adminer wrapper"
    [ -f "$UPSTREAM_DIR/adminer.php" ] && [ ! -L "$UPSTREAM_DIR/adminer.php" ] || fail "Adminer was not staged"
    install_atomic "$UPSTREAM_DIR/adminer.php" "$ADMINER_PHP_PATH" 0644 || fail "cannot install Adminer"
    [ -f "$UPSTREAM_DIR/dufs/dufs" ] && [ ! -L "$UPSTREAM_DIR/dufs/dufs" ] || fail "Dufs was not staged"
    install_atomic "$UPSTREAM_DIR/dufs/dufs" "$DUFS_BIN_PATH" 0755 || fail "cannot install Dufs"
    [ -f "$ADMINER_THEME_DIR/adminer.js" ] || fail "Adminer theme JS was not staged"
    [ -f "$ADMINER_THEME_DIR/adminer.css" ] || fail "Adminer theme CSS was not staged"
    install_atomic "$ADMINER_THEME_DIR/adminer.js" "$ADMINER_JS_PATH" 0644 || fail "cannot install Adminer theme JS"
    install_atomic "$ADMINER_THEME_DIR/adminer.css" "$ADMINER_CSS_PATH" 0644 || fail "cannot install Adminer theme CSS"
    sync_web_dir "$NEW_ROOT/web" || fail "cannot install WebUI assets"
    update_manifest || fail "cannot update install manifest"
    installed_line=$("$BIN_PATH" version 2>/dev/null) || fail "installed r3panel binary cannot run"
    [ "$installed_line" = "r3panel $NEW_VERSION" ] || fail "installed version does not match package"
    stage "release files installed; installed version is $NEW_VERSION"
}

apply_live_migration() {
    record_stage migrating 88
    stage "applying live database migration"
    if ! "$BIN_PATH" --config "$CONFIG_PATH" init --json \
        > "$STAGE/init.json" 2> "$STAGE/init.err"; then
        cat "$STAGE/init.err" >&2 || true
        fail "r3panel init failed after activation"
    fi
    SCHEMA_AFTER=$(sed -n 's/.*"schema":[[:space:]]*\([0-9][0-9]*\).*/\1/p' "$STAGE/init.json" | head -n 1)
    [ -n "$SCHEMA_AFTER" ] || fail "r3panel init returned no schema version"
    write_meta || fail "cannot write backup metadata"
    stage "database migration passed (schema $SCHEMA_AFTER)"
}

start_updated_services() {
    record_stage starting_services 94
    stage "starting updated panel services and checking health"
    systemctl reset-failed r3panel.service r3panel-helper.service \
        r3panel-queue.path r3panel-helper.timer r3panel-cron.path >/dev/null 2>&1 || true
    systemctl start r3panel.service || fail "could not start r3panel.service"
    verify_panel_health "$NEW_VERSION" || fail "new r3panel panel failed its health check"
    if [ "$FROM_HELPER" -eq 0 ]; then
        systemctl start r3panel-helper.service || fail "r3panel-helper failed after update"
    fi
    if [ "$QUEUE_WAS_ACTIVE" -eq 1 ]; then
        systemctl start r3panel-queue.path || fail "could not start r3panel-queue.path"
        systemctl is-active --quiet r3panel-queue.path || fail "r3panel-queue.path is not active"
    fi
    if [ "$TIMER_WAS_ACTIVE" -eq 1 ]; then
        systemctl start r3panel-helper.timer || fail "could not start r3panel-helper.timer"
        systemctl is-active --quiet r3panel-helper.timer || fail "r3panel-helper.timer is not active"
    fi
    if [ "$CRON_WAS_ACTIVE" -eq 1 ]; then
        systemctl start r3panel-cron.path || fail "could not start r3panel-cron.path"
        systemctl is-active --quiet r3panel-cron.path || fail "r3panel-cron.path is not active"
    fi
    stage "health check passed for r3panel $NEW_VERSION"
}

finish_update_commit() {
    if [ "$FROM_HELPER" -eq 1 ]; then
        record_stage completed 100 "Update completed: r3panel $OLD_VERSION -> $NEW_VERSION"
        record_log "backup retained at $BACKUP_DIR"
        record_job_result completed completed "$BACKUP_DIR" "" \
            || fail "could not record update job result"
    fi
    COMMITTED=1
    SWITCHED=0
    META_STATUS=installed
    write_meta || echo "r3panel-update: warning: could not update backup metadata" >&2
    prune_backups || echo "r3panel-update: warning: could not prune old backups" >&2
    echo "r3panel updated: $OLD_VERSION -> $NEW_VERSION"
    echo "  backup: $BACKUP_DIR"
    echo "  health: ok (/v1/health); hosted services were not restarted"
}

main_check_latest() {
    [ "$(id -u)" -eq 0 ] || fail "run as root"
    for tool in awk curl mktemp sed; do
        command -v "$tool" >/dev/null 2>&1 || fail "required command $tool is missing"
    done
    STAGE=$(mktemp -d /var/tmp/r3panel-check.XXXXXX) || fail "cannot create check directory"
    chmod 0755 "$STAGE" || fail "cannot set check directory mode"
    json="$STAGE/releases.json"
    download_file "https://api.github.com/repos/padidnet/r3panel/releases?per_page=100" "$json"
    tags=$(latest_release_tags "$json") || tags=
    [ -n "$tags" ] || fail "could not resolve the latest r3panel release"
    best=
    for tag in $tags; do
        version=${tag#v}
        is_version "$version" || continue
        if [ -z "$best" ] || version_ge "$version" "$best"; then
            best=$version
        fi
    done
    [ -n "$best" ] || fail "latest r3panel release tag is not a numeric X.Y.Z version"
    printf '%s\n' "$best"
}

main_update() {
    load_environment
    load_current_release
    record_stage preparing 6 "Preparing update from r3panel $OLD_VERSION"
    prepare_release
    if [ "$DRY_RUN" -eq 1 ]; then
        echo "r3panel-update dry run"
        echo "  installed : $OLD_VERSION"
        echo "  target    : $NEW_VERSION"
        echo "  package   : $PKG_BASENAME (sha256 $PKG_SHA)"
        echo "  signature : verified with $TRUSTED_KEY_PATH"
        echo "  touched   : r3panel/helper binaries, updater, $WEB_PATH, $ADMINER_WRAPPER_PATH/$ADMINER_PHP_PATH/$ADMINER_JS_PATH/$ADMINER_CSS_PATH, $DUFS_BIN_PATH"
        echo "  quiesced  : r3panel.service, r3panel-queue.path, r3panel-helper.timer/service"
        echo "  untouched : nginx, php-fpm, MariaDB, cron, sshd, Dufs/files and hosted sites"
        echo "dry-run: no files, state or services changed"
        return 0
    fi
    stop_control_plane 1
    create_backup
    preflight_migration
    activate_release_files
    apply_live_migration
    start_updated_services
    finish_update_commit
}

main_rollback() {
    load_environment
    capture_service_state
    select_backup
    stage "rolling back to r3panel $OLD_VERSION from $BACKUP_DIR"
    stop_control_plane 0
    SWITCHED=1
    if ! restore_backup; then
        fail "could not restore backup $BACKUP_DIR"
    fi
    SWITCHED=0
    resume_services
    if ! verify_panel_health "$OLD_VERSION"; then
        fail "rolled-back r3panel panel failed its health check"
    fi
    COMMITTED=1
    echo "r3panel rolled back to $OLD_VERSION"
    echo "  restored: $BACKUP_DIR"
    echo "  health: ok (/v1/health); hosted services were not restarted"
}


usage() {
    cat <<'USAGE'
r3panel safe updater

Usage:
  r3panel-update --version X.Y.Z [--dry-run] [--allow-downgrade]
                 [--base-url URL] [--trusted-key FILE]
  r3panel-update --package FILE [--checksums FILE --signature FILE]
                 [--dry-run] [--allow-downgrade] [--trusted-key FILE]
  r3panel-update --rollback [--backup DIR]
  r3panel-update --check-latest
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
  --check-latest      print the latest published X.Y.Z release and exit
  --helper-job ID     internal: run a queued update job claimed by the root helper
  --checksums FILE    SHA256SUMS file for a local --package
  --signature FILE    detached Ed25519 signature for the checksums file
  --help, -h          show this help

What is replaced: /usr/local/bin/r3panel, /usr/local/libexec/r3panel-helper,
/usr/local/sbin/r3panel-update, /usr/share/r3panel/web, the root-owned Adminer
wrapper/theme assets (index.php, adminer.js, adminer.css; the theme is downloaded
from the latest validated main branch of its public repository), the latest
verified upstream Adminer PHP file and the latest verified Dufs binary. The
operator-owned r3panel.conf, nginx config, systemd units and hosted-site services
are never modified or restarted. Backups are kept root-only under /var/backups/r3panel.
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
        --check-latest) MODE_CHECK_LATEST=1 ;;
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
if [ "$MODE_CHECK_LATEST" -eq 1 ]; then
    [ "$MODE_ROLLBACK" -eq 0 ] || fail "--check-latest cannot be combined with --rollback"
    [ -z "$TARGET_VERSION" ] && [ -z "$PACKAGE_PATH" ] && [ -z "$HELPER_JOB_ID" ] \
        && [ -z "$BACKUP_INPUT" ] && [ -z "$CHECKSUMS_PATH" ] \
        && [ -z "$SIGNATURE_PATH" ] && [ -z "$TRUSTED_KEY_PATH" ] \
        && [ -z "$BASE_URL" ] \
        || fail "--check-latest cannot be combined with update/rollback options"
    [ "$DRY_RUN" -eq 0 ] && [ "$ALLOW_DOWNGRADE" -eq 0 ] \
        || fail "--check-latest cannot be combined with --dry-run or --allow-downgrade"
elif [ "$MODE_ROLLBACK" -eq 1 ]; then
    [ -z "$TARGET_VERSION" ] && [ -z "$PACKAGE_PATH" ] && [ -z "$HELPER_JOB_ID" ] \
        || fail "--rollback cannot be combined with --version/--package/--helper-job"
    [ "$DRY_RUN" -eq 0 ] || fail "--dry-run is only supported for updates"
    if [ -n "$CHECKSUMS_PATH" ] || [ -n "$SIGNATURE_PATH" ] || [ -n "$TRUSTED_KEY_PATH" ] || [ -n "$BASE_URL" ]; then
        fail "package/source options cannot be combined with --rollback"
    fi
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
elif [ "$MODE_CHECK_LATEST" -eq 1 ]; then
    main_check_latest
else
    main_update
fi
