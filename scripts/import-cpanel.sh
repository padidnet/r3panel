#!/bin/sh
# Import a supported cPanel cpmove archive into r3panel.
#
# Supported archive layout (documented in docs/deployment.md):
#   cpmove-<source>/homedir/
#   cpmove-<source>/userdata/<source>       (main_domain/addon_domains/sub_domains)
#   cpmove-<source>/mysql/ or mysql5/       (<source>_<suffix>.sql[.gz])
#   cpmove-<source>/cron/<source>           (standard 5-field entries)
#   cpmove-<source>/sslcerts/ or ssl/       (<host>.crt + <host>.key [+ .cabundle])
#
# The archive is validated and extracted into a root-only staging directory;
# symlinks, hardlinks, device nodes, absolute paths and `..` members are
# rejected. Imported home files are extracted as the target Unix user. SQL is
# imported as the target user into newly-created r3panel databases. Custom TLS
# bundles are sealed in SQLite and installed by the helper.
set -eu

CONFIG=/etc/r3panel/r3panel.conf
ARCHIVE=
TARGET=
SOURCE=
PASSWORD_FILE=
EXPLICIT_DOMAINS=
MAX_DOMAINS=100
MAX_DATABASES=100
MAX_CRON_JOBS=100
PACKAGE_NAME=
QUOTA_MB=
QUOTA_INODES=
BANDWIDTH_MB=
REPORT_FILE=

usage() {
    cat <<'USAGE'
usage: scripts/import-cpanel.sh --archive FILE --username USER [options]

  --archive FILE        cpmove-<user>.tar.gz archive (required)
  --username USER       target r3panel username (required)
  --source-user USER    cPanel source username (default: from cpmove-<user>)
  --password-file FILE  initial password file when creating the target user
                        (one line; required only if the target user is missing)
  --php VERSION         initial PHP version for a newly created target user
  --max-domains N       domain limit for a newly created target user (default 100)
  --max-databases N     database limit for a newly created target user (default 100)
  --max-cron-jobs N     cron job limit for a newly created target user (default 100)
  --package NAME        hosting package for a newly created target user
  --quota-mb N          disk quota override for a newly created target user
  --quota-inodes N      inode quota override for a newly created target user
  --bandwidth-mb N      monthly bandwidth override for a newly created target user
  --domain HOST[:PATH]  additional hostname to bind with optional web path
                        (for example addon.example.com:addon.example.com)
  --report FILE         write machine-readable import summary to FILE
  --config PATH         r3panel config (default /etc/r3panel/r3panel.conf)
  --help, -h            show this help

Unsupported cPanel features (email, DNS zones, reseller packages, symlinks in
home, `@reboot`/special cron entries, remote MySQL users, wildcard certificates)
are reported or rejected rather than silently mis-imported. Domains must still
be verified with their `_r3panel.<host>` DNS TXT record after migration.
USAGE
}

fail() { echo "import-cpanel: $*" >&2; exit 1; }
warn() { echo "import-cpanel: warning: $*" >&2; }
log() { echo "== import-cpanel: $*"; }

while [ "$#" -gt 0 ]; do
    case "$1" in
        --archive) [ "$#" -ge 2 ] || fail "--archive needs a file"; ARCHIVE=$2; shift 2 ;;
        --username) [ "$#" -ge 2 ] || fail "--username needs a value"; TARGET=$2; shift 2 ;;
        --source-user) [ "$#" -ge 2 ] || fail "--source-user needs a value"; SOURCE=$2; shift 2 ;;
        --password-file) [ "$#" -ge 2 ] || fail "--password-file needs a path"; PASSWORD_FILE=$2; shift 2 ;;
        --php) [ "$#" -ge 2 ] || fail "--php needs a version"; PHP_VERSION=$2; shift 2 ;;
        --max-domains) [ "$#" -ge 2 ] || fail "--max-domains needs a number"; MAX_DOMAINS=$2; shift 2 ;;
        --max-databases) [ "$#" -ge 2 ] || fail "--max-databases needs a number"; MAX_DATABASES=$2; shift 2 ;;
        --max-cron-jobs) [ "$#" -ge 2 ] || fail "--max-cron-jobs needs a number"; MAX_CRON_JOBS=$2; shift 2 ;;
        --package) [ "$#" -ge 2 ] || fail "--package needs a name"; PACKAGE_NAME=$2; shift 2 ;;
        --quota-mb) [ "$#" -ge 2 ] || fail "--quota-mb needs a number"; QUOTA_MB=$2; shift 2 ;;
        --quota-inodes) [ "$#" -ge 2 ] || fail "--quota-inodes needs a number"; QUOTA_INODES=$2; shift 2 ;;
        --bandwidth-mb) [ "$#" -ge 2 ] || fail "--bandwidth-mb needs a number"; BANDWIDTH_MB=$2; shift 2 ;;
        --report) [ "$#" -ge 2 ] || fail "--report needs a path"; REPORT_FILE=$2; shift 2 ;;
        --domain) [ "$#" -ge 2 ] || fail "--domain needs a host"; EXPLICIT_DOMAINS="${EXPLICIT_DOMAINS}
$2"; shift 2 ;;
        --config) [ "$#" -ge 2 ] || fail "--config needs a path"; CONFIG=$2; shift 2 ;;
        --help|-h) usage; exit 0 ;;
        *) usage >&2; fail "unknown option $1" ;;
    esac
done

[ "$(id -u)" -eq 0 ] || fail "run as root"
[ -n "$ARCHIVE" ] || fail "--archive is required"
[ -n "$TARGET" ] || fail "--username is required"
[ -f "$ARCHIVE" ] || fail "archive not found: $ARCHIVE"
[ -r "$ARCHIVE" ] || fail "archive is not readable: $ARCHIVE"
[ -f "$CONFIG" ] || fail "config not found: $CONFIG"
printf '%s\n' "$TARGET" | grep -Eq '^[a-z][a-z0-9_-]{1,31}$' \
    || fail "invalid target username: $TARGET"

R3PANEL_BIN=${R3PANEL_BIN:-}
if [ -z "$R3PANEL_BIN" ]; then
    R3PANEL_BIN=$(command -v r3panel 2>/dev/null || printf '/usr/local/bin/r3panel')
fi
[ -x "$R3PANEL_BIN" ] || fail "r3panel binary not found (set R3PANEL_BIN)"
MYSQL_BIN=$(command -v mariadb 2>/dev/null || command -v mysql 2>/dev/null || true)
[ -n "$MYSQL_BIN" ] || fail "mariadb or mysql client not found"

r3panel_cmd() { "$R3PANEL_BIN" --config "$CONFIG" "$@"; }

STAGE=$(mktemp -d "${TMPDIR:-/tmp}/r3panel-cpanel.XXXXXX")
chmod 0700 "$STAGE"
SSL_TMP=
cleanup() {
    [ -n "$SSL_TMP" ] && rm -rf -- "$SSL_TMP"
    [ -n "$STAGE" ] && rm -rf -- "$STAGE"
}
trap cleanup EXIT HUP INT TERM

LIST="$STAGE/members.txt"
if ! tar -tzf "$ARCHIVE" > "$LIST" 2> "$STAGE/tar.err"; then
    fail "cannot list archive: $(cat "$STAGE/tar.err")"
fi
[ -s "$LIST" ] || fail "archive is empty"

# Reject path traversal/absolute members before extraction.
while IFS= read -r member || [ -n "$member" ]; do
    name=${member%/}
    [ -n "$name" ] || fail "archive contains an empty member name"
    case "$name" in
        /*|*\\*) fail "unsafe archive member: $member" ;;
    esac
    if printf '%s\n' "$member" | grep -q '[[:cntrl:]]'; then
        fail "archive member contains control characters"
    fi
    old_ifs=$IFS
    IFS=/
    for component in $name; do
        case "$component" in
            ''|.|..) IFS=$old_ifs; fail "unsafe archive member: $member" ;;
        esac
    done
    IFS=$old_ifs
done < "$LIST"

# Reject symlinks, hardlinks and special files (only regular files/directories).
if ! tar -tvzf "$ARCHIVE" | awk '
    substr($0, 1, 1) != "-" && substr($0, 1, 1) != "d" { bad=1; print "unsupported tar member type: " $0 > "/dev/stderr" }
    END { exit bad ? 1 : 0 }
'; then
    fail "archive contains symlinks, hardlinks or special members"
fi

log "extracting into root-only staging area"
tar -xzf "$ARCHIVE" --no-same-owner --no-same-permissions --no-overwrite-dir -C "$STAGE"

ROOT_ENTRY=$(awk -F/ 'NF { print $1; exit }' "$LIST")
[ -n "$ROOT_ENTRY" ] || fail "archive has no top-level directory"
case "$ROOT_ENTRY" in
    cpmove-*)
        if [ -n "$SOURCE" ]; then
            [ "$ROOT_ENTRY" = "cpmove-$SOURCE" ] \
                || fail "archive top-level directory $ROOT_ENTRY does not match source user $SOURCE"
        else
            SOURCE=${ROOT_ENTRY#cpmove-}
        fi
        ;;
    *)
        [ -n "$SOURCE" ] || fail "non-cpmove archive root requires --source-user: $ROOT_ENTRY"
        ;;
esac
printf '%s\n' "$SOURCE" | grep -Eq '^[a-z][a-z0-9_-]{1,31}$' \
    || fail "invalid cPanel source username: $SOURCE"
SRC_ROOT="$STAGE/$ROOT_ENTRY"
[ -d "$SRC_ROOT" ] || fail "expected archive root directory $ROOT_ENTRY"

log "ensuring target user $TARGET exists and is running"
user_exists() {
    r3panel_cmd user list --json 2>/dev/null | grep -q "\"username\":\"$TARGET\""
}
user_state() {
    r3panel_cmd user list 2>/dev/null | awk -v u="$TARGET" '$2 == u { print $4; exit }'
}
wait_running() {
    attempts=0
    state=
    while [ "$attempts" -lt 120 ]; do
        state=$(user_state)
        [ "$state" = "running" ] && return 0
        sleep 1
        attempts=$((attempts + 1))
    done
    fail "target user $TARGET did not reach running state (last: ${state:-missing})"
}
if ! user_exists; then
    [ -n "$PASSWORD_FILE" ] || fail "target user $TARGET does not exist; pass --password-file to create it"
    [ -r "$PASSWORD_FILE" ] || fail "password file is not readable: $PASSWORD_FILE"
    log "creating target user $TARGET"
    for limit in "$MAX_DOMAINS" "$MAX_DATABASES" "$MAX_CRON_JOBS"; do
        printf '%s\n' "$limit" | grep -Eq '^[0-9]+$' || fail "limits must be non-negative integers"
    done
    set -- user add "$TARGET" \
        --max-domains "$MAX_DOMAINS" --max-databases "$MAX_DATABASES" \
        --max-cron-jobs "$MAX_CRON_JOBS"
    [ -z "${PHP_VERSION:-}" ] || set -- "$@" --php "$PHP_VERSION"
    [ -z "$PACKAGE_NAME" ] || set -- "$@" --package "$PACKAGE_NAME"
    [ -z "$QUOTA_MB" ] || set -- "$@" --quota-mb "$QUOTA_MB"
    [ -z "$QUOTA_INODES" ] || set -- "$@" --quota-inodes "$QUOTA_INODES"
    [ -z "$BANDWIDTH_MB" ] || set -- "$@" --bandwidth-mb "$BANDWIDTH_MB"
    r3panel_cmd "$@" < "$PASSWORD_FILE" >/dev/null
    wait_running
else
    state=$(user_state)
    case "$state" in
        running) ;;
        stopped)
            r3panel_cmd user start "$TARGET" >/dev/null
            wait_running
            ;;
        *) fail "target user $TARGET is in state $state; resume/fix it before importing" ;;
    esac
fi

USER_OBJECT=$(r3panel_cmd user list --json | sed 's/},{/}\n{/g' | grep -F "\"username\":\"$TARGET\"" | head -1)
HOME_DIR=$(printf '%s\n' "$USER_OBJECT" | tr ',' '\n' | awk -F'"' '$2 == "root" { print $4; exit }')
[ -n "$HOME_DIR" ] || HOME_DIR="/home/$TARGET"
[ -d "$HOME_DIR" ] || fail "target home directory is missing: $HOME_DIR"

if [ -d "$SRC_ROOT/homedir" ]; then
    if find "$SRC_ROOT/homedir" -type l | grep -q .; then
        fail "archive homedir contains a symlink"
    fi
    log "importing home files as $TARGET"
    tar -C "$SRC_ROOT/homedir" -cf - . | \
        runuser -u "$TARGET" -- tar -C "$HOME_DIR" \
            --no-same-owner --no-same-permissions --no-overwrite-dir --touch -xf -
else
    warn "archive has no homedir; skipping home files"
fi

log "importing databases"
DB_COUNT=0
SQL_ROOT=
for candidate in "$SRC_ROOT/mysql" "$SRC_ROOT/mysql5"; do
    if [ -d "$candidate" ]; then SQL_ROOT=$candidate; break; fi
done
if [ -n "$SQL_ROOT" ]; then
    for sql_file in "$SQL_ROOT"/*.sql "$SQL_ROOT"/*.sql.gz; do
        [ -f "$sql_file" ] || continue
        base=$(basename "$sql_file")
        case "$base" in
            *.sql.gz) base=${base%.sql.gz} ;;
            *.sql) base=${base%.sql} ;;
        esac
        if [ "$base" = "$SOURCE" ]; then
            suffix=main
        else
            case "$base" in
                "${SOURCE}_"*) suffix=${base#"${SOURCE}_"} ;;
                *) fail "database dump $base is not prefixed with ${SOURCE}_" ;;
            esac
        fi
        printf '%s\n' "$suffix" | grep -Eq '^[a-z0-9_]{1,48}$' \
            || fail "unsupported database suffix for $base"
        target_db="${TARGET}_${suffix}"
        if ! r3panel_cmd database list "$TARGET" --json 2>/dev/null | grep -q "\"name\":\"$target_db\""; then
            r3panel_cmd database add "$TARGET" "$suffix" --json >/dev/null
        fi
        attempts=0
        until "$MYSQL_BIN" --protocol=socket -uroot -N -B \
            -e "SELECT 1 FROM information_schema.schemata WHERE schema_name='$target_db'" 2>/dev/null | grep -q '^1$'; do
            attempts=$((attempts + 1))
            [ "$attempts" -lt 120 ] || fail "database $target_db was not created by the helper"
            sleep 1
        done
        import_sql="$sql_file"
        case "$sql_file" in
            *.gz)
                import_sql="$STAGE/${base}.sql"
                gzip -dc "$sql_file" > "$import_sql"
                chmod 0600 "$import_sql"
                ;;
        esac
        if grep -Eiq '^[[:space:]]*((CREATE|DROP)[[:space:]]+DATABASE|USE[[:space:]])' "$import_sql"; then
            fail "database dump $base contains CREATE/DROP DATABASE or USE; export a database-local dump without --databases"
        fi
        log "importing $base into $target_db"
        runuser -u "$TARGET" -- "$MYSQL_BIN" --protocol=socket "$target_db" < "$import_sql" \
            || fail "database import failed for $base"
        DB_COUNT=$((DB_COUNT + 1))
    done
fi

log "importing domains"
DOMAINS_FILE="$STAGE/domains.txt"
: > "$DOMAINS_FILE"
USERDATA="$SRC_ROOT/userdata/$SOURCE"
if [ -f "$USERDATA" ]; then
    awk '
        function emit(value) {
            sub(/^[ \t]+/, "", value);
            sub(/[ \t]+$/, "", value);
            sub(/^["\047]/, "", value);
            sub(/["\047]$/, "", value);
            if (value != "") print tolower(value);
        }
        /^[A-Za-z0-9_]+:/ {
            key=$0;
            sub(/:.*/, "", key);
            if (key == "main_domain") {
                value=$0;
                sub(/^[^:]*:/, "", value);
                emit(value);
                mode="";
            } else if (key == "addon_domains" || key == "sub_domains" || key == "parked_domains") {
                mode="list";
            } else {
                mode="";
            }
            next;
        }
        /^[ \t]*-[ \t]+/ && mode == "list" {
            value=$0;
            sub(/^[ \t]*-[ \t]+/, "", value);
            emit(value);
        }
    ' "$USERDATA" >> "$DOMAINS_FILE"
fi
if [ -n "$EXPLICIT_DOMAINS" ]; then
    printf '%s\n' "$EXPLICIT_DOMAINS" | sed '/^$/d' >> "$DOMAINS_FILE"
fi
if [ -s "$DOMAINS_FILE" ]; then
    sort -u "$DOMAINS_FILE" > "$STAGE/domains.unique"
else
    : > "$STAGE/domains.unique"
fi
DOMAIN_COUNT=0
if [ -s "$STAGE/domains.unique" ]; then
    while IFS= read -r host; do
        domain_value=$host
        host=${domain_value%%:*}
        web_path=public_html
        case "$domain_value" in
            *:*) web_path=${domain_value#*:} ;;
        esac
        printf '%s\n' "$host" | grep -Eq '^([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)(\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)+$' \
            || fail "invalid hostname in archive/userdata: $host"
        [ "${#host}" -le 253 ] || fail "hostname too long: $host"
        [ -n "$web_path" ] || fail "empty web path for $host"
        if ! r3panel_cmd domain list --json 2>/dev/null | grep -q "\"host\":\"$host\""; then
            r3panel_cmd domain add "$TARGET" "$host" --web-path "$web_path" --json >/dev/null \
                || fail "domain add failed for $host"
        fi
        DOMAIN_COUNT=$((DOMAIN_COUNT + 1))
    done < "$STAGE/domains.unique"
fi

log "importing cron jobs"
CRON_COUNT=0
CRON_FILE="$SRC_ROOT/cron/$SOURCE"
if [ -f "$CRON_FILE" ]; then
    while IFS= read -r raw_line || [ -n "$raw_line" ]; do
        line=$(printf '%s\n' "$raw_line" | sed 's/^[[:space:]]*//; s/[[:space:]]*$//')
        [ -n "$line" ] || continue
        case "$line" in
            \#*) continue ;;
        esac
        # MAILTO=, PATH= and other cPanel crontab environment lines.
        if printf '%s\n' "$line" | grep -Eq '^[A-Za-z_][A-Za-z0-9_]*='; then
            warn "skipping crontab environment line"
            continue
        fi
        if printf '%s\n' "$line" | grep -q '^@'; then
            warn "skipping unsupported special cron entry: $line"
            continue
        fi
        parsed=$(printf '%s\n' "$line" | awk '
            {
                s=$0;
                if (s !~ /^([^ \t]+[ \t]+){5}[^ \t]/) exit 1;
                schedule="";
                rest=s;
                for (i=0; i<5; i++) {
                    match(rest, /^[^ \t]+/);
                    field=substr(rest, RSTART, RLENGTH);
                    schedule=(i == 0 ? field : schedule " " field);
                    rest=substr(rest, RLENGTH + 1);
                    sub(/^[ \t]+/, "", rest);
                }
                print schedule;
                print rest;
            }
        ') || fail "unsupported cron line: $line"
        schedule=$(printf '%s\n' "$parsed" | sed -n '1p')
        command=$(printf '%s\n' "$parsed" | sed '1d')
        [ -n "$schedule" ] && [ -n "$command" ] || fail "could not parse cron line: $line"
        if r3panel_cmd cron list "$TARGET" 2>/dev/null | grep -Fq "schedule='$schedule' command=$command"; then
            continue
        fi
        r3panel_cmd cron add "$TARGET" "$schedule" "$command" --json >/dev/null \
            || fail "cron import failed: $line"
        CRON_COUNT=$((CRON_COUNT + 1))
    done < "$CRON_FILE"
fi

log "importing SSL certificates"
SSL_COUNT=0
SSL_DIR=
for candidate in "$SRC_ROOT/sslcerts" "$SRC_ROOT/ssl"; do
    if [ -d "$candidate" ]; then SSL_DIR=$candidate; break; fi
done
if [ -n "$SSL_DIR" ]; then
    STATE_DIR=$(sed -n 's/^[[:space:]]*state_dir[[:space:]]*=[[:space:]]*//p' "$CONFIG" | head -1)
    [ -n "$STATE_DIR" ] || STATE_DIR=/var/lib/r3panel
    owner_uid=$(stat -c '%u' "$STATE_DIR")
    owner_gid=$(stat -c '%g' "$STATE_DIR")
    for cert_file in "$SSL_DIR"/*.crt; do
        [ -f "$cert_file" ] || continue
        base=$(basename "$cert_file" .crt)
        host=$(printf '%s' "$base" | tr 'A-Z' 'a-z')
        key_file="$SSL_DIR/$base.key"
        [ -f "$key_file" ] || { warn "certificate $base.crt has no matching $base.key; skipped"; continue; }
        printf '%s\n' "$host" | grep -Eq '^([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)(\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)+$' \
            || { warn "certificate filename is not a concrete hostname: $base.crt"; continue; }
        if ! r3panel_cmd domain list --json 2>/dev/null | grep -q "\"host\":\"$host\""; then
            fail "certificate host $host has no imported domain binding; add it with --domain"
        fi
        SSL_TMP=$(mktemp -d "${TMPDIR:-/tmp}/r3panel-cpanel-ssl.XXXXXX")
        chown "$owner_uid:$owner_gid" "$SSL_TMP"
        chmod 0700 "$SSL_TMP"
        cat "$cert_file" > "$SSL_TMP/cert.pem"
        if [ -f "$SSL_DIR/$base.cabundle" ]; then
            cat "$SSL_DIR/$base.cabundle" >> "$SSL_TMP/cert.pem"
        fi
        cat "$key_file" > "$SSL_TMP/key.pem"
        chown "$owner_uid:$owner_gid" "$SSL_TMP/cert.pem" "$SSL_TMP/key.pem"
        chmod 0600 "$SSL_TMP/cert.pem" "$SSL_TMP/key.pem"
        r3panel_cmd domain tls-custom "$TARGET" "$host" \
            --cert-file "$SSL_TMP/cert.pem" --key-file "$SSL_TMP/key.pem" --json >/dev/null \
            || { rm -rf -- "$SSL_TMP"; SSL_TMP=; fail "custom TLS import failed for $host"; }
        rm -rf -- "$SSL_TMP"
        SSL_TMP=
        SSL_COUNT=$((SSL_COUNT + 1))
    done
fi

log "import summary: target=$TARGET source=$SOURCE databases=$DB_COUNT domains=$DOMAIN_COUNT cron=$CRON_COUNT certificates=$SSL_COUNT"
if [ -n "$REPORT_FILE" ]; then
    {
        printf 'format=r3panel-cpanel-import-v1\n'
        printf 'target=%s\n' "$TARGET"
        printf 'source=%s\n' "$SOURCE"
        printf 'archive_root=%s\n' "$ROOT_ENTRY"
        printf 'databases=%s\n' "$DB_COUNT"
        printf 'domains=%s\n' "$DOMAIN_COUNT"
        printf 'cron=%s\n' "$CRON_COUNT"
        printf 'certificates=%s\n' "$SSL_COUNT"
        printf 'status=ok\n'
    } > "$REPORT_FILE" || fail "cannot write report $REPORT_FILE"
fi
if [ "$DOMAIN_COUNT" -gt 0 ]; then
    echo "Domains were added as pending DNS verification. Create each _r3panel.<host> TXT record and run: r3panel domain verify <host>"
fi
echo "Run 'r3panel backup create $TARGET' after verifying the imported account if you want a fresh r3panel archive."
