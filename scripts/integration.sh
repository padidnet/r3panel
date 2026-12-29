#!/bin/sh
# Real end-to-end integration test for r3panel.
# Runs on an ephemeral Debian/Ubuntu VM with nginx, php8.2-fpm, MariaDB,
# systemd, cron, sshd and root. Installs r3panel with scripts/install.sh and exercises
# CLI/API + helper + web + files + Adminer + rename + uninstall.
set -eu

if [ "$(id -u)" -ne 0 ]; then
    echo "integration.sh must run as root (use sudo)" >&2
    exit 1
fi

REPO="$(cd "$(dirname "$0")/.." && pwd)"
if [ ! -f "$REPO/web/dist/index.html" ] || \
    [ ! -f "$REPO/web/dist/user-favicon.svg" ] || \
    [ ! -f "$REPO/scripts/adminer-wrapper.php" ]; then
    echo "integration.sh requires built WebUI assets; run: (cd web && npm ci && npm run check)" >&2
    exit 1
fi

CONFIG=/etc/r3panel/r3panel.conf
PANEL_HOST=panel.test
SITE_HOST=shop.test
SHOP_PASSWORD='shop integration password 123'
UPDATE_TRAFFIC_PID=

log() { echo "== $*"; }
# Self-signed HTTPS is used because production cookies are Secure.
curl() { command curl -k "$@"; }
on_exit() {
    rc=$?
    if [ -n "${UPDATE_TRAFFIC_PID:-}" ]; then
        : > "${UPDATE_TRAFFIC_STOP:-/tmp/update-traffic.stop}" 2>/dev/null || true
        kill "$UPDATE_TRAFFIC_PID" 2>/dev/null || true
        wait "$UPDATE_TRAFFIC_PID" 2>/dev/null || true
    fi
    if [ "$rc" -ne 0 ]; then
        echo "== integration failure diagnostics (exit $rc)" >&2
        journalctl -u r3panel-helper.service -n 120 --no-pager >&2 2>/dev/null || true
        systemctl --no-pager --full status r3panel-helper.service r3panel.service php8.2-fpm nginx >&2 2>/dev/null || true
        r3panel --config /etc/r3panel/r3panel.conf user list --json >&2 2>/dev/null || true
        if [ -f /tmp/adminer.headers ]; then
            echo "== adminer headers" >&2
            cat /tmp/adminer.headers >&2 || true
        fi
        if [ -f /tmp/adminer.html ]; then
            echo "== adminer body (first 40 lines)" >&2
            head -40 /tmp/adminer.html >&2 || true
        fi
        if [ -f /tmp/adminer-post.headers ]; then
            echo "== adminer post headers" >&2
            cat /tmp/adminer-post.headers >&2 || true
        fi
        if [ -f /tmp/adminer-db.html ]; then
            echo "== adminer db body (first 40 lines)" >&2
            head -40 /tmp/adminer-db.html >&2 || true
        fi
        echo "== listening sockets" >&2
        ss -ltnp 2>/dev/null | head -60 >&2 || true
        echo "== nginx error log" >&2
        tail -40 /var/log/nginx/error.log >&2 2>/dev/null || true
        echo "== php-fpm log" >&2
        tail -40 /var/log/php8.2-fpm.log >&2 2>/dev/null || true
        for update_log in /tmp/update-*.log; do
            [ -f "$update_log" ] || continue
            echo "== $update_log" >&2
            tail -80 "$update_log" >&2 || true
        done
    fi
}
trap on_exit 0
wait_for() {
    wait_desc=$1
    shift
    wait_count=0
    while [ "$wait_count" -lt 120 ]; do
        if "$@"; then return 0; fi
        wait_count=$((wait_count + 1))
        sleep 1
    done
    echo "timed out waiting for $wait_desc" >&2
    return 1
}

run_helper() {
    wait_for "queue drained before helper" sh -c '! ls /run/r3panel/queue/*.req >/dev/null 2>&1'
    wait_for "helper idle before bandwidth reconcile" sh -c '! systemctl is-active --quiet r3panel-helper.service'
    systemctl start r3panel-helper.service
}

log "install r3panel with root scripts/install.sh"
MYSQL_BIN="$(command -v mariadb || command -v mysql)"
MYSQLDUMP_BIN="$(command -v mariadb-dump || command -v mysqldump)"
export MYSQL_BIN MYSQLDUMP_BIN
if ! "$REPO/scripts/install.sh" --no-packages --bin-dir "$REPO/target/debug" --tls-port 8444 >/tmp/install.out 2>/tmp/install.err; then
    echo "scripts/install.sh failed; stdout:" >&2
    cat /tmp/install.out >&2 || true
    echo "scripts/install.sh stderr:" >&2
    cat /tmp/install.err >&2 || true
    exit 1
fi
cat /tmp/install.out
CONFIG=/etc/r3panel/r3panel.conf
test -x /usr/bin/dufs
test -f /usr/share/r3panel/index.php
test -f /usr/share/r3panel/adminer.php
test -s /usr/share/r3panel/adminer.css
grep -q 'at-adminer-root' /usr/share/r3panel/adminer.css
test "$(stat -c '%U:%G %a' /usr/share/r3panel/adminer.css)" = "root:root 644"
test -s /usr/share/r3panel/adminer.js
grep -q 'at-adminer-header' /usr/share/r3panel/adminer.js
test "$(stat -c '%U:%G %a' /usr/share/r3panel/adminer.js)" = "root:root 644"
cmp -s "$REPO/scripts/adminer-wrapper.php" /usr/share/r3panel/index.php
test "$(stat -c '%U:%G %a' /usr/share/r3panel/index.php)" = "root:root 644"
test -f /usr/share/r3panel/web/index.html
test -f /usr/share/r3panel/web/favicon.svg
test -f /usr/share/r3panel/web/user-favicon.svg
test -x /usr/local/sbin/r3panel-update
test -f /etc/r3panel/release-key.pub.pem
cmp -s "$REPO/scripts/release-key.pub.pem" /etc/r3panel/release-key.pub.pem
test "$(stat -c %a /var/backups/r3panel)" = "700"
test "$(stat -c '%U:%G %a' /var/log/r3panel/apps)" = "root:root 711"
grep -q '^app_log_dir *= */var/log/r3panel/apps$' "$CONFIG"
sh "$REPO/scripts/harden-host.sh" --dry-run >/tmp/harden-dry.log
grep -q 'would write /etc/apt/apt.conf.d/20auto-upgrades' /tmp/harden-dry.log
grep -q 'would write /etc/fail2ban/jail.d/r3panel.local' /tmp/harden-dry.log
grep -q '^SystemCallFilter=@system-service @mount$' /etc/systemd/system/r3panel-helper.service
grep -q '^ProtectSystem=no$' /etc/systemd/system/r3panel-helper.service
! grep -q '^PrivateTmp=yes$' /etc/systemd/system/r3panel-helper.service
grep -q '^SystemCallFilter=@system-service @mount$' /etc/systemd/system/r3panel-helper-boot.service
! grep -q '^ReadWritePaths=' /etc/systemd/system/r3panel-helper.service
test -f /etc/r3panel/tls/panel.key
test "$(stat -c %a /etc/r3panel/tls/panel.key)" = "600"
grep -q '^Include /etc/ssh/r3panel.conf' /etc/ssh/sshd_config
grep -q '^tls_port *= *8444$' /etc/r3panel/r3panel.conf
grep -q 'listen 8444 ssl default_server;' /etc/nginx/r3panel/generated/tls.conf

# Test-only DNS TXT responder: answers from the panel's domains table.
cat > /usr/local/bin/r3panel-test-dig <<'DIG'
#!/bin/sh
for arg in "$@"; do name=$arg; done
case "$name" in
    _r3panel.*) host=${name#_r3panel.} ;;
    *) host=$name ;;
esac
token=$(sqlite3 /var/lib/r3panel/state.db \
    "SELECT verify_token FROM domains WHERE host = '$host';" 2>/dev/null || true)
if [ -n "$token" ]; then
    printf '"r3panel-verify=%s"\n' "$token"
fi
DIG
chmod 0755 /usr/local/bin/r3panel-test-dig

# Tune the installed config for the disposable test host.
sed -i \
    -e 's/^retention_days.*/retention_days = 1/' \
    -e 's/^quota_backend.*/quota_backend = none/' \
    -e 's/^domain_verify_interval.*/domain_verify_interval = 0/' \
    -e 's|^dns_txt_bin.*|dns_txt_bin = /usr/local/bin/r3panel-test-dig|' \
    -e 's|^backup_offsite_dir.*|backup_offsite_dir = /var/backups/r3panel/offsite|' \
    -e 's|^backup_offsite_keep.*|backup_offsite_keep = 2|' \
    "$CONFIG"
systemctl restart r3panel.service
systemctl enable --now r3panel-queue.path r3panel-helper.timer r3panel-cron.path
sshd -t
nginx -t

log "static WebUI serving and security headers"
wait_for "panel API ready" sh -c 'curl -sS --unix-socket /run/r3panel/api.sock http://localhost/v1/health >/dev/null 2>&1'
curl -sS -H "Host: $PANEL_HOST" https://127.0.0.1:8443/v1/branding >/tmp/branding.json
jq -e '.title == "r3panel" and .description == "rock-style control panel" and (.logo | startswith("data:image/svg+xml,"))' /tmp/branding.json >/dev/null
curl -sS -D /tmp/ui.headers -o /tmp/ui.html -H "Host: $PANEL_HOST" https://127.0.0.1:8443/
grep -qi '^content-type: text/html' /tmp/ui.headers
grep -qi '^cache-control: no-store' /tmp/ui.headers
grep -qi "^content-security-policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data: https://secure.gravatar.com https://www.gravatar.com; media-src 'self'; frame-src 'self'; font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'" /tmp/ui.headers
grep -qi '^x-content-type-options: nosniff' /tmp/ui.headers
grep -qi '^referrer-policy: no-referrer' /tmp/ui.headers
UI_ASSET="$(grep -oE '/assets/index-[A-Za-z0-9_-]+\.js' /tmp/ui.html | head -1)"
test -n "$UI_ASSET"
curl -sS -D /tmp/ui-asset.headers -o /dev/null -H "Host: $PANEL_HOST" "https://127.0.0.1:8443$UI_ASSET"
grep -qi '^cache-control: public, max-age=31536000, immutable' /tmp/ui-asset.headers
grep -qi '^x-content-type-options: nosniff' /tmp/ui-asset.headers
UI_CSS="$(grep -oE '/assets/index-[A-Za-z0-9_-]+\.css' /tmp/ui.html | head -1)"
test -n "$UI_CSS"
curl -sS -H "Host: $PANEL_HOST" "https://127.0.0.1:8443$UI_CSS" -o /tmp/ui.css
grep -Fq 'data-role=root' /tmp/ui.css
grep -Fq '#edf2f0' /tmp/ui.css
grep -Fq '#2f6b8f' /tmp/ui.css
grep -Fq 'toggle-row' /tmp/ui.css
grep -Fq 'package-editor' /tmp/ui.css
test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $PANEL_HOST" https://127.0.0.1:8443/user-favicon.svg)" = "200"
curl -sS -H "Host: $PANEL_HOST" "https://127.0.0.1:8443$UI_ASSET" -o /tmp/ui.js
grep -Fq 'X-R3Panel-Account' /tmp/ui.js
grep -Fq '/add-account' /tmp/ui.js
grep -Fq 'Add a domain or subdomain' /tmp/ui.js
grep -Fq 'Bring my own certificate' /tmp/ui.js
grep -Fq 'shared-kernel tenant code' /tmp/ui.js
curl -sS -D /tmp/ui-deep.headers -o /dev/null -H "Host: $PANEL_HOST" https://127.0.0.1:8443/users/30000
grep -qi '^content-type: text/html' /tmp/ui-deep.headers
grep -qi '^cache-control: no-store' /tmp/ui-deep.headers

log "ACME HTTP-01 challenge path bypasses host-map routing"
grep -q 'location \^~ /\.well-known/acme-challenge/' /etc/nginx/r3panel/site.conf
install -d -m 0755 /var/lib/r3panel-acme-www/.well-known/acme-challenge
printf 'acme-probe-ok\n' > /var/lib/r3panel-acme-www/.well-known/acme-challenge/r3panel-probe
chmod 0644 /var/lib/r3panel-acme-www/.well-known/acme-challenge/r3panel-probe
test "$(curl -sS -H "Host: $PANEL_HOST" http://127.0.0.1/.well-known/acme-challenge/r3panel-probe)" = "acme-probe-ok"
rm -f /var/lib/r3panel-acme-www/.well-known/acme-challenge/r3panel-probe

wait_active() { systemctl is-active --quiet "$1"; }

log "bootstrap root user and create hosting user via CLI"
printf '%s\n' 'root integration password 123' | runuser -u r3panel -- \
    r3panel --config "$CONFIG" user add siteadmin --role root --json > /tmp/root.json
ROOT_ID="$(jq -r .id /tmp/root.json)"
printf '%s\n' "$SHOP_PASSWORD" | runuser -u r3panel -- \
    r3panel --config "$CONFIG" user add shop --php 8.2 --quota-mb 0 --json > /tmp/shop.json
SHOP_ID="$(jq -r .id /tmp/shop.json)"
SHOP_USER=shop
export SHOP_ID ROOT_ID SHOP_USER SITE_HOST PANEL_HOST
wait_for "users running" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf user list --json |
  jq -e '\''all(.[]; (((.id|tostring) != env.ROOT_ID and (.id|tostring) != env.SHOP_ID) or .state == "running"))'\'' >/dev/null'

# Root CLI invocations drop to the state owner and accept usernames.
r3panel --config "$CONFIG" user display-name shop "Integration Shop"
test "$(r3panel --config "$CONFIG" user list --json | \
    jq -r '.[] | select(.username == "shop") | .display_name')" = "Integration Shop"
r3panel --config "$CONFIG" user email shop "Shop@Example.COM"
test "$(r3panel --config "$CONFIG" user list --json | \
    jq -r '.[] | select(.username == "shop") | .email')" = "shop@example.com"
for statefile in /var/lib/r3panel/state.db /var/lib/r3panel/state.db-wal /var/lib/r3panel/state.db-shm; do
    [ ! -e "$statefile" ] || test "$(stat -c %u "$statefile")" = "$(id -u r3panel)"
done

log "host PHP inventory and installed-extension policy"
r3panel --config "$CONFIG" php versions --json >/tmp/php-versions.json
jq -e 'length >= 1 and any(.[]; .version == "8.2")' /tmp/php-versions.json >/dev/null
r3panel --config "$CONFIG" php inventory --json >/tmp/php-inventory.json
jq -e 'any(.[]; .version == "8.2" and .binary_exists == true and (.modules | index("pdo") != null) and (.missing_baseline | length) > 0)' /tmp/php-inventory.json >/dev/null
"$REPO/scripts/php-manage.sh" list | grep -q '^8.2 binary=present service=php8.2-fpm'
"$REPO/scripts/php-manage.sh" inventory 8.2 | grep -q '^binary_exists=true$' 
log "API login and domain/database/cron setup"
curl -sS -D /tmp/login.headers -o /tmp/body.json -H "Host: $PANEL_HOST" -H 'Content-Type: application/json' \
    -d '{"username":"shop","password":"'"$SHOP_PASSWORD"'"}' \
    https://127.0.0.1:8443/v1/auth/login
COOKIE="$(grep -i '^set-cookie:' /tmp/login.headers | head -1 | sed 's/^[Ss]et-[Cc]ookie: //' | cut -d';' -f1 | tr -d '\r')"
CSRF="$(jq -r .csrf /tmp/body.json)"
test -n "$COOKIE"
api() {
    api_method=$1
    api_path=$2
    api_data=${3:-}
    if [ -n "$api_data" ]; then
        curl -sS -H "Host: $PANEL_HOST" -H "Cookie: $COOKIE" -H "X-CSRF-Token: $CSRF" \
            -H 'Content-Type: application/json' -X "$api_method" -d "$api_data" "https://127.0.0.1:8443$api_path"
    else
        curl -sS -H "Host: $PANEL_HOST" -H "Cookie: $COOKIE" -H "X-CSRF-Token: $CSRF" \
            -X "$api_method" "https://127.0.0.1:8443$api_path"
    fi
}

# Root-only system reads use the root session opened for rename maintenance.
root_api() {
    curl -sS -H "Host: $PANEL_HOST" -H "Cookie: $ROOT_COOKIE" -H "X-CSRF-Token: $ROOT_CSRF" \
        -X "$1" "https://127.0.0.1:8443$2"
}

api POST "/v1/users/$SHOP_ID/domains" \
    '{"host":"'"$SITE_HOST"'","web_path":"sites/shop","php":"8.2"}' > /tmp/domain.json
api POST "/v1/users/$SHOP_ID/domains/$SITE_HOST/verify" >/tmp/verify.json
api POST "/v1/users/$SHOP_ID/databases" '{"name":"shopdb","password_user":true}' >/tmp/db.json
DB_ID="$(jq -r .id /tmp/db.json)"
api POST "/v1/users/$SHOP_ID/cron" \
    '{"schedule":"* * * * *","command":"echo cron-ok; sleep 3","timeout_seconds":5,"memory_mb":64}' >/tmp/cron.json
JOB_ID="$(jq -r .id /tmp/cron.json)"
export JOB_ID

wait_for "domain verified and routed" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf domain list --json |
  jq -e '\''any(.[]; .host == env.SITE_HOST and .status == "verified")'\'' >/dev/null'
wait_for "nginx map includes site" grep -q "$SITE_HOST" /etc/nginx/r3panel/generated/tenants.map
wait_for "database created by helper" sh -c "$MYSQL_BIN --protocol=socket -uroot -e 'USE shop_shopdb' >/dev/null 2>&1"
api GET "/v1/users/$SHOP_ID/databases/$DB_ID/password" >/tmp/db-password.json
DB_PASSWORD_USER="$(jq -r .username /tmp/db-password.json)"
DB_PASSWORD="$(jq -r .password /tmp/db-password.json)"
export DB_ID DB_PASSWORD_USER DB_PASSWORD
test "$DB_PASSWORD_USER" = "r3panel_db_shop_shopdb"
test "${#DB_PASSWORD}" = 64
wait_for "password database user created" sh -c '
  MYSQL_PWD="$DB_PASSWORD" "$MYSQL_BIN" --protocol=socket -u"$DB_PASSWORD_USER" \
    -e "USE shop_shopdb" >/dev/null 2>&1'
log "PHP-FPM runtime inventory, logs and reload operation"
r3panel --config "$CONFIG" php status --json >/tmp/php-status.json
jq -e --arg user "$SHOP_USER" '
  (.versions | length >= 1) and
  any(.versions[]; .version == "8.2" and .binary_exists == true and (.eol_status | IN("active","security","eol","unknown"))) and
  any(.pools[]; .username == $user and .php == "8.2" and .config_exists == true and .max_children >= 1)
' /tmp/php-status.json >/dev/null
test -f "/run/r3panel/$SHOP_USER/php-fpm-8.2-slow.log"
test -f "/run/r3panel/$SHOP_USER/php-fpm-8.2-error.log"
test "$(stat -c %a "/run/r3panel/$SHOP_USER/php-fpm-8.2-error.log")" = "640"
r3panel --config "$CONFIG" php reload --json >/tmp/php-reload.json
cat /tmp/php-reload.json
jq -e '.status == "completed" and (.message | contains("reloaded"))' /tmp/php-reload.json >/dev/null
wait_for "root cron dispatcher include installed" sh -c '
  grep -q -- "--unit=r3panel-cron-$SHOP_ID-$JOB_ID" /etc/cron.d/r3panel &&
  grep -q "/run/r3panel/$SHOP_USER/cron/$JOB_ID" /etc/cron.d/r3panel'

CUSTOM_WEB="/home/$SHOP_USER/sites/shop"
test -d "$CUSTOM_WEB"
cat > "$CUSTOM_WEB/index.php" <<PHP
<?php
\$m = new mysqli('localhost', '$SHOP_USER', '', 'shop_shopdb');
echo \$m->connect_error ? 'db-fail:' . \$m->connect_error : 'db-ok';
PHP
chown "$SHOP_USER:$SHOP_USER" "$CUSTOM_WEB/index.php"
chmod 0644 "$CUSTOM_WEB/index.php"

log "per-domain static sub-path route"
api POST "/v1/users/$SHOP_ID/domains/$SITE_HOST/routes" \
    '{"path_prefix":"/assets/","target_kind":"static","web_path":"sites/assets"}' >/tmp/route.json
ROUTE_ID="$(jq -r .id /tmp/route.json)"
test "$(jq -r .path_prefix /tmp/route.json)" = "/assets/"
wait_for "route static directory created" test -d "/home/$SHOP_USER/sites/assets"
printf 'route-ok' > "/home/$SHOP_USER/sites/assets/file.txt"
chown "$SHOP_USER:$SHOP_USER" "/home/$SHOP_USER/sites/assets/file.txt"
chmod 0644 "/home/$SHOP_USER/sites/assets/file.txt"
wait_for "domain route map includes prefix" grep -q ":/assets/" /etc/nginx/r3panel/generated/tenants.map
wait_for "static sub-path route serves file" sh -c '
  body=$(curl -sS -H "Host: '$SITE_HOST'" http://127.0.0.1/assets/file.txt)
  test "$body" = "route-ok"'
api GET "/v1/users/$SHOP_ID/domains/$SITE_HOST/routes" >/tmp/routes.json
jq -e --argjson id "$ROUTE_ID" 'any(.[]; .id == $id and .path_prefix == "/assets/")' /tmp/routes.json >/dev/null

log "database password rotation and backup metadata"
api POST "/v1/users/$SHOP_ID/databases/$DB_ID/rotate" '{}' >/tmp/db-rotate.json
DB_PASSWORD_2="$(jq -r .password /tmp/db-rotate.json)"
export DB_PASSWORD_2
test "$DB_PASSWORD_2" != "$DB_PASSWORD"
test "$(jq -r .version /tmp/db-rotate.json)" = "2"
wait_for "rotated password database user" sh -c '
  MYSQL_PWD="$DB_PASSWORD_2" "$MYSQL_BIN" --protocol=socket -u"$DB_PASSWORD_USER" \
    -e "SELECT 1" >/dev/null 2>&1'
if MYSQL_PWD="$DB_PASSWORD" "$MYSQL_BIN" --protocol=socket -u"$DB_PASSWORD_USER" \
    -e "SELECT 1" >/dev/null 2>&1; then
    echo "old database password still works after rotation" >&2
    exit 1
fi
log "tenant database grants allow table DDL and deny database creation"
GRANTS="$("$MYSQL_BIN" --protocol=socket -uroot -N -e "SHOW GRANTS FOR '$SHOP_USER'@'localhost'")"
# MariaDB may render the full database-scoped list as ALL PRIVILEGES ON
# `shop_shopdb`.*; there must be no global (ON *.*) privilege or grant option.
printf '%s\n' "$GRANTS" | grep -Eq 'ON `shop_shopdb`\.\* TO'
GLOBAL_GRANTS="$(printf '%s\n' "$GRANTS" | grep -E 'ON \*\.\* TO' | grep -v '^GRANT USAGE ON \*\.\* TO' || true)"
test -z "$GLOBAL_GRANTS"
! printf '%s\n' "$GRANTS" | grep -q 'WITH GRANT OPTION'
runuser -u "$SHOP_USER" -- "$MYSQL_BIN" --protocol=socket shop_shopdb -e \
    "CREATE TABLE privilege_probe (id INT PRIMARY KEY, label VARCHAR(20)); INSERT INTO privilege_probe VALUES (1, 'ok'); ALTER TABLE privilege_probe ADD COLUMN note VARCHAR(20); ALTER TABLE privilege_probe DROP COLUMN note; TRUNCATE TABLE privilege_probe;"
if runuser -u "$SHOP_USER" -- "$MYSQL_BIN" --protocol=socket shop_shopdb -e \
    "CREATE DATABASE shop_bypass" >/dev/null 2>&1; then
    echo "tenant SQL unexpectedly allowed: CREATE DATABASE" >&2
    exit 1
fi
runuser -u "$SHOP_USER" -- "$MYSQL_BIN" --protocol=socket shop_shopdb -e \
    "CREATE TABLE drop_probe (id INT PRIMARY KEY);"
MYSQL_PWD="$DB_PASSWORD_2" "$MYSQL_BIN" --protocol=socket -u"$DB_PASSWORD_USER" \
    shop_shopdb -e "DROP TABLE drop_probe" >/dev/null 2>&1
"$MYSQL_BIN" --protocol=socket -uroot -e 'DROP TABLE IF EXISTS shop_shopdb.drop_probe'

api POST "/v1/users/$SHOP_ID/databases/$DB_ID/backups" \
    '{"label":"nightly","size_bytes":1234,"status":"verified"}' >/tmp/backup.json
BACKUP_ID="$(jq -r .id /tmp/backup.json)"
jq -e '.label == "nightly" and .status == "verified" and .size_bytes == 1234' /tmp/backup.json >/dev/null
api GET "/v1/users/$SHOP_ID/databases/$DB_ID/backups" >/tmp/backups.json
jq -e 'length == 1 and .[0].label == "nightly"' /tmp/backups.json >/dev/null
api DELETE "/v1/users/$SHOP_ID/databases/$DB_ID/backups/$BACKUP_ID" >/tmp/backup-remove.json
api GET "/v1/users/$SHOP_ID/databases/$DB_ID/backups" >/tmp/backups.json
jq -e 'length == 0' /tmp/backups.json >/dev/null

log "nginx -> php8.2-fpm -> MariaDB unix_socket site request"
wait_for "site executes PHP and DB" sh -c '
  body=$(curl -sS -H "Host: '$SITE_HOST'" http://127.0.0.1/)
  test "$body" = "db-ok"'
echo "site response: $(curl -sS -H "Host: $SITE_HOST" http://127.0.0.1/)"

log "managed .htaccess rewrite subset"
printf 'custom-missing\n' > "$CUSTOM_WEB/404.html"
printf '<?php echo "rewrite-ok:" . $_SERVER["REQUEST_URI"];' > "$CUSTOM_WEB/install.php"
chown "$SHOP_USER:$SHOP_USER" "$CUSTOM_WEB/404.html" "$CUSTOM_WEB/install.php"
chmod 0644 "$CUSTOM_WEB/404.html" "$CUSTOM_WEB/install.php"
printf 'ErrorDocument 404 /404.html\n' > "$CUSTOM_WEB/.htaccess"
chown "$SHOP_USER:$SHOP_USER" "$CUSTOM_WEB/.htaccess"
chmod 0644 "$CUSTOM_WEB/.htaccess"
run_helper
wait_for "managed ErrorDocument rewrite map" grep -q "$SITE_HOST \"/404.html\"" /etc/nginx/r3panel/generated/rewrites.map
wait_for "managed ErrorDocument serves custom 404" sh -c '
  curl -sS -o /tmp/rewrite-404.txt -H "Host: '$SITE_HOST'" http://127.0.0.1/no-such-page
  grep -q "custom-missing" /tmp/rewrite-404.txt'
printf 'RewriteEngine On\nRewriteCond %%{REQUEST_FILENAME} !-f\nRewriteCond %%{REQUEST_FILENAME} !-d\nRewriteRule ^(.*)$ install.php [L,QSA]\nErrorDocument 404 /404.html\nHeader set X-Bad 1\n' > "$CUSTOM_WEB/.htaccess"
chown "$SHOP_USER:$SHOP_USER" "$CUSTOM_WEB/.htaccess"
chmod 0644 "$CUSTOM_WEB/.htaccess"
run_helper
wait_for "managed front controller rewrite map" grep -q "$SITE_HOST \"/install.php\"" /etc/nginx/r3panel/generated/rewrites.map
wait_for "managed front controller serves route" sh -c '
  test "$(curl -sS -H "Host: '$SITE_HOST'" "http://127.0.0.1/some/route?x=1")" = "rewrite-ok:/some/route?x=1"'
! grep -q "Header" /etc/nginx/r3panel/generated/rewrites.map
rm -f "$CUSTOM_WEB/.htaccess"
run_helper

log "Dufs WebDAV upload as the user uid"
wait_for "dufs socket active" test -S "/run/r3panel/$SHOP_USER/files.sock"
wait_for "dufs service active" systemctl is-active --quiet "r3panel-dufs@$SHOP_USER.service"
curl -sS -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" -X PUT \
    --data-binary 'dufs-ok' -o /dev/null -w 'dufs PUT %{http_code}\n' \
    "https://127.0.0.1:8443/files/$SHOP_USER/dufs.txt"
test "$(cat "/home/$SHOP_USER/dufs.txt")" = "dufs-ok"
test "$(stat -c %u "/home/$SHOP_USER/dufs.txt")" = "$SHOP_ID"
test "$(curl -sS -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" \
    "https://127.0.0.1:8443/files/$SHOP_USER/dufs.txt")" = "dufs-ok"
curl -sS -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" \
    -H 'User-Agent: Mozilla/5.0' -H 'Accept: text/html' \
    -D /tmp/files-ui.headers -o /tmp/files.html -w 'dufs UI %{http_code}\n' \
    "https://127.0.0.1:8443/files/$SHOP_USER/"
grep -q '<script' /tmp/files.html
! grep -qi "^content-security-policy: default-src 'none'; script-src 'self';" /tmp/files-ui.headers

log "Dufs UI helper operations: chmod, compress and extract"
api POST "/v1/users/$SHOP_ID/files/operations" \
    '{"kind":"chmod","path":"dufs.txt","mode":"0600"}' >/tmp/fileop-chmod.json
cat /tmp/fileop-chmod.json
wait_for "file chmod applied by helper" sh -c 'test "$(stat -c %a "/home/$SHOP_USER/dufs.txt")" = "600"'
api POST "/v1/users/$SHOP_ID/files/operations" \
    '{"kind":"compress","path":"sites/shop"}' >/tmp/fileop-compress.json
cat /tmp/fileop-compress.json
wait_for "folder compressed by helper" test -s "/home/$SHOP_USER/sites/shop.tar.gz"
runuser -u "$SHOP_USER" -- tar -czf "/home/$SHOP_USER/bundle.tar.gz" -C "/home/$SHOP_USER/sites/shop" index.php
r3panel --config "$CONFIG" files extract "$SHOP_USER" bundle.tar.gz --json >/tmp/fileop-extract.json
cat /tmp/fileop-extract.json
wait_for "archive extracted by helper" test -f "/home/$SHOP_USER/bundle/index.php"
test "$(stat -c %U "/home/$SHOP_USER/bundle/index.php")" = "$SHOP_USER"
rm -f "/home/$SHOP_USER/sites/shop.tar.gz" "/home/$SHOP_USER/bundle.tar.gz"
rm -rf "/home/$SHOP_USER/bundle"

log "scoped API tokens for JSON and Dufs/WebDAV automation"
api POST "/v1/auth/tokens" '{"name":"files-auto","scopes":["files:read","files:write"]}' >/tmp/token-files.json
FILES_TOKEN="$(jq -r .token /tmp/token-files.json)"
FILES_TOKEN_ID="$(jq -r .id /tmp/token-files.json)"
test "${#FILES_TOKEN}" = "68"
api POST "/v1/auth/tokens" '{"name":"read-only","scopes":["account:read","files:read"]}' >/tmp/token-read.json
READ_TOKEN="$(jq -r .token /tmp/token-read.json)"
READ_TOKEN_ID="$(jq -r .id /tmp/token-read.json)"
api GET "/v1/auth/tokens" >/tmp/tokens.json
jq -e --arg name "files-auto" 'any(.[]; .name == $name and (.scopes | index("files:write"))) and all(.[]; has("token") | not)' /tmp/tokens.json >/dev/null
# JSON API token auth uses Bearer and enforces scopes without CSRF.
curl -sS -H "Host: $PANEL_HOST" -H "Authorization: Bearer $READ_TOKEN" \
    "https://127.0.0.1:8443/v1/users/$SHOP_ID" >/tmp/token-me.json
jq -e --argjson id "$SHOP_ID" '.username == "shop" and .id == $id' /tmp/token-me.json >/dev/null
test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $PANEL_HOST" \
    -H "Authorization: Bearer $READ_TOKEN" "https://127.0.0.1:8443/v1/status")" = "403"
# Dufs HTTP API/WebDAV accepts Basic username:<token>; read/write scopes are
# checked against the original HTTP method.
curl -sS -u "shop:$FILES_TOKEN" -H "Host: $PANEL_HOST" -X PUT \
    --data-binary 'token-dufs' -o /dev/null -w 'token dufs PUT %{http_code}\n' \
    "https://127.0.0.1:8443/files/$SHOP_USER/token.txt"
test "$(cat "/home/$SHOP_USER/token.txt")" = "token-dufs"
test "$(curl -sS -u "shop:$FILES_TOKEN" -H "Host: $PANEL_HOST" \
    "https://127.0.0.1:8443/files/$SHOP_USER/token.txt")" = "token-dufs"
test "$(curl -sS -o /dev/null -w '%{http_code}' -u "shop:$READ_TOKEN" -H "Host: $PANEL_HOST" \
    -X PUT --data-binary 'denied' "https://127.0.0.1:8443/files/$SHOP_USER/denied.txt")" = "403"
test ! -e "/home/$SHOP_USER/denied.txt"
test "$(curl -sS -o /dev/null -w '%{http_code}' -u "shop:$READ_TOKEN" -H "Host: $PANEL_HOST" \
    "https://127.0.0.1:8443/files/$SHOP_USER/token.txt")" = "200"
api DELETE "/v1/auth/tokens/$FILES_TOKEN_ID" >/tmp/token-revoke.json
jq -e '.removed == true' /tmp/token-revoke.json >/dev/null
test "$(curl -sS -o /dev/null -w '%{http_code}' -u "shop:$FILES_TOKEN" -H "Host: $PANEL_HOST" \
    "https://127.0.0.1:8443/files/$SHOP_USER/token.txt")" = "401"
api DELETE "/v1/auth/tokens/$READ_TOKEN_ID" >/dev/null
rm -f "/home/$SHOP_USER/token.txt"

log "Adminer wrapper auto-login against MariaDB"
set -x
curl -sS -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" -c /tmp/adminer.cookies -b /tmp/adminer.cookies \
    -D /tmp/adminer.headers -o /tmp/adminer.html -w 'adminer login page %{http_code}\n' \
    "https://127.0.0.1:8443/adminer/$SHOP_USER/"
grep -q "r3panel_adminer_autologin" /tmp/adminer.html
grep -qi "^content-security-policy:.*'nonce-" /tmp/adminer.headers
! grep -qi "^content-security-policy: default-src 'none'; script-src 'self';" /tmp/adminer.headers
grep -q "value=\"$SHOP_USER\"" /tmp/adminer.html
grep -q "adminer.js?v=" /tmp/adminer.html
grep -q "showDonationNote" /tmp/adminer.html
grep -q "href='adminer.css?v=" /tmp/adminer.html
grep -q "file=dark.css" /tmp/adminer.html
curl -sS -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" -c /tmp/adminer.cookies -b /tmp/adminer.cookies \
    "https://127.0.0.1:8443/adminer/$SHOP_USER/adminer.css" -o /tmp/adminer-theme.css -w 'adminer theme %{http_code}\n'
cmp -s /tmp/adminer-theme.css /usr/share/r3panel/adminer.css
curl -sS -D /tmp/adminer-js.headers -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" -c /tmp/adminer.cookies -b /tmp/adminer.cookies \
    "https://127.0.0.1:8443/adminer/$SHOP_USER/adminer.js" -o /tmp/adminer-theme.js -w 'adminer theme js %{http_code}\n'
cmp -s /tmp/adminer-theme.js /usr/share/r3panel/adminer.js
grep -qi '^content-type: application/javascript' /tmp/adminer-js.headers
grep -Eq "prefers-color-scheme:[[:space:]]*dark" /tmp/adminer-theme.css
grep -Fq 'input[name="db[]"]' /tmp/adminer-theme.css
grep -Fq 'a[href*="privileges="]' /tmp/adminer-theme.css
grep -Fq '.scrollable thead' /tmp/adminer-theme.css
grep -Eq 'filter:[[:space:]]*none' /tmp/adminer-theme.css
grep -Fq '.at-create-hint' /tmp/adminer-theme.css
grep -Fq '.at-create-error' /tmp/adminer-theme.css
grep -Fq '#at-adminer-root' /tmp/adminer-theme.css
grep -Fq -- '--at-surface: var(--surface)' /tmp/adminer-theme.css
! grep -Fq 'input[type="submit"][name="drop"]' /tmp/adminer-theme.css
! grep -Fq 'Databases are managed from the r3panel panel' /tmp/adminer-theme.css
for marker in at-adminer-header at-sidebar at-dropdown-menu at-new-ellipsis \
    user-menu-trigger at-data-workspace at-breadcrumb-add-row at-table-edit \
    at-create-hint at-create-error at-pagination-info tab-bar at-section-tabs; do
    grep -Fq "$marker" /tmp/adminer-theme.js
done
test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $PANEL_HOST" \
    "https://127.0.0.1:8443/adminer/$SHOP_USER/adminer.css")" = "401"
test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $PANEL_HOST" \
    "https://127.0.0.1:8443/adminer/$SHOP_USER/adminer.js")" = "401"
TOKEN="$(grep -o "name='token' value='[^']*'" /tmp/adminer.html | head -1 | sed "s/.*value='\([^']*\)'.*/\1/")"
curl -sS -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" -c /tmp/adminer.cookies -b /tmp/adminer.cookies \
    -D /tmp/adminer-post.headers -o /dev/null -X POST \
    --data-urlencode 'auth[driver]=server' --data-urlencode 'auth[server]=localhost' \
    --data-urlencode "auth[username]=$SHOP_USER" --data-urlencode 'auth[password]=' \
    --data-urlencode 'auth[db]=' --data-urlencode "token=$TOKEN" \
    "https://127.0.0.1:8443/adminer/$SHOP_USER/?username=$SHOP_USER"
grep -qi '^location:' /tmp/adminer-post.headers
LOC="$(grep -i '^location:' /tmp/adminer-post.headers | tr -d '\r' | awk '{print $2}')"
curl -sS -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" -c /tmp/adminer.cookies -b /tmp/adminer.cookies \
    "https://127.0.0.1:8443/adminer/$SHOP_USER/$LOC" -o /tmp/adminer-db.html -w 'adminer db page %{http_code}\n'
grep -q "shop_shopdb" /tmp/adminer-db.html
grep -q "adminer.js?v=" /tmp/adminer-db.html
for query in "database=" "privileges=" "processlist=" "variables=" "status=" "user="; do
    code="$(curl -sS -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" -c /tmp/adminer.cookies -b /tmp/adminer.cookies \
        -o /tmp/adminer-blocked.txt -w '%{http_code}' \
        "https://127.0.0.1:8443/adminer/$SHOP_USER/?server=localhost&username=$SHOP_USER&$query")"
    test "$code" = "403"
    grep -q "r3panel: this Adminer action is disabled" /tmp/adminer-blocked.txt
done
for field in kill grant revoke; do
    code="$(curl -sS -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" -c /tmp/adminer.cookies -b /tmp/adminer.cookies \
        -o /tmp/adminer-blocked.txt -w '%{http_code}' -X POST --data "$field=1" \
        "https://127.0.0.1:8443/adminer/$SHOP_USER/?server=localhost&username=$SHOP_USER&db=shop_shopdb")"
    test "$code" = "403"
    grep -q "r3panel: this Adminer action is disabled" /tmp/adminer-blocked.txt
done
code="$(curl -sS -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" -c /tmp/adminer.cookies -b /tmp/adminer.cookies \
    -o /tmp/adminer-blocked.txt -w '%{http_code}' -X POST --data 'drop=1' \
    "https://127.0.0.1:8443/adminer/$SHOP_USER/?server=localhost&username=$SHOP_USER")"
test "$code" = "403"
grep -q "r3panel: this Adminer action is disabled" /tmp/adminer-blocked.txt
for query in "db=shop_shopdb" "db=shop_shopdb&database=" "db=shop_shopdb&create=" "db=shop_shopdb&sql="; do
    test "$(curl -sS -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" -c /tmp/adminer.cookies -b /tmp/adminer.cookies \
        -o /dev/null -w '%{http_code}' \
        "https://127.0.0.1:8443/adminer/$SHOP_USER/?server=localhost&username=$SHOP_USER&$query")" = "200"
done
curl -sS -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" -c /tmp/adminer.cookies -b /tmp/adminer.cookies \
    "https://127.0.0.1:8443/adminer/$SHOP_USER/?server=localhost&username=$SHOP_USER&db=shop_shopdb&create=" \
    -o /tmp/adminer-create.html
grep -q 'at-create-hint' /tmp/adminer-theme.js
grep -q 'InnoDB (MySQL default)' /tmp/adminer-theme.js
grep -q 'Add at least one column name before saving the table.' /tmp/adminer-theme.js

set +x
log "per-job cron wrapper, root dispatcher, limits, slice and log file"
CRON_SCRIPT="/run/r3panel/$SHOP_USER/cron/$JOB_ID"
test -f "$CRON_SCRIPT"
grep -q 'ulimit -v 65536' "$CRON_SCRIPT"
grep -q 'timeout.*5' "$CRON_SCRIPT"
LOG="/home/$SHOP_USER/logs/cron/$JOB_ID.log"
rm -f "$LOG"
# The next minute tick executes the root cron include, which starts a transient
# systemd unit inside the user's standard slice.
wait_for "cron dispatcher starts job" sh -c "test -f '$LOG' && grep -q 'start job' '$LOG'"
CRON_UNIT="r3panel-cron-$SHOP_ID-$JOB_ID.service"
CRON_SLICE="$(systemctl show "$CRON_UNIT" -p Slice --value 2>&1 || true)"
CRON_PID="$(systemctl show "$CRON_UNIT" -p MainPID --value 2>&1 || true)"
echo "cron unit $CRON_UNIT slice=$CRON_SLICE pid=$CRON_PID"
echo "cron cgroup: $(cat "/proc/$CRON_PID/cgroup" 2>/dev/null || true)"
test "$CRON_SLICE" = "user-$SHOP_ID.slice"
test -n "$CRON_PID" && test "$CRON_PID" != 0
grep -q "/user.slice/user-$SHOP_ID.slice/" "/proc/$CRON_PID/cgroup"
wait_for "cron log output" grep -q 'cron-ok' "$LOG"
wait_for "cron log exit marker" grep -q 'exit 0 job' "$LOG"

log "boot convergence restores runtime dirs/ready before php-fpm/nginx"
systemctl stop nginx php8.2-fpm "r3panel-files@$SHOP_USER.socket" "r3panel-dufs@$SHOP_USER.service"
rm -rf "/run/r3panel/$SHOP_USER"
systemctl start r3panel-helper-boot.service
test -f "/run/r3panel/$SHOP_USER/ready"
systemctl start "r3panel-dufs@$SHOP_USER.service" "r3panel-files@$SHOP_USER.socket" php8.2-fpm nginx
wait_for "site works after boot convergence" sh -c '
  body=$(curl -sS -H "Host: '$SITE_HOST'" http://127.0.0.1/)
  test "$body" = "db-ok"'

log "stop keeps file/DB access and clears cron schedule"
api POST "/v1/users/$SHOP_ID/actions" '{"action":"stop"}' >/dev/null
wait_for "user stopped" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf user list --json |
  jq -e '\''any(.[]; (.id|tostring) == env.SHOP_ID and .state == "stopped")'\'' >/dev/null'
test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $SITE_HOST" http://127.0.0.1/)" = "503"
test "$(curl -sS -o /dev/null -w '%{http_code}' -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" "https://127.0.0.1:8443/files/$SHOP_USER/")" = "200"
test -S "/run/r3panel/$SHOP_USER/files.sock"
if grep -q "/run/r3panel/$SHOP_USER/cron/$JOB_ID" /etc/cron.d/r3panel; then
    echo "cron dispatcher still contains job after stop" >&2
    exit 1
fi
if crontab -u "$SHOP_USER" -l 2>/dev/null | grep -q "$CRON_SCRIPT"; then
    echo "legacy crontab still contains job after stop" >&2
    exit 1
fi
$MYSQL_BIN --protocol=socket -uroot -e 'USE shop_shopdb' >/dev/null
MYSQL_PWD="$DB_PASSWORD_2" "$MYSQL_BIN" --protocol=socket -u"$DB_PASSWORD_USER" \
    -e 'SELECT 1' >/dev/null

log "admin-only rename maintenance moves OS user, home, databases and secrets"
curl -sS -D /tmp/root-login.headers -o /tmp/root-login.json -H "Host: $PANEL_HOST" \
    -H 'Content-Type: application/json' \
    -d '{"username":"siteadmin","password":"root integration password 123"}' \
    https://127.0.0.1:8443/v1/auth/login
ROOT_COOKIE="$(grep -i '^set-cookie:' /tmp/root-login.headers | head -1 | sed 's/^[Ss]et-[Cc]ookie: //' | cut -d';' -f1 | tr -d '\r')"
ROOT_CSRF="$(jq -r .csrf /tmp/root-login.json)"
export ROOT_COOKIE ROOT_CSRF
curl -sS -H "Host: $PANEL_HOST" -H "Cookie: $ROOT_COOKIE" -H "X-CSRF-Token: $ROOT_CSRF" \
    -H 'Content-Type: application/json' -X POST \
    -d '{"new_username":"store","confirm":true}' \
    "https://127.0.0.1:8443/v1/users/$SHOP_ID/rename" >/tmp/rename.json
jq -e '.status == "pending" and .old_username == "shop" and .new_username == "store"' /tmp/rename.json >/dev/null
wait_for "rename maintenance completed" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf user rename-status '$SHOP_ID' --json |
  jq -e '\''.status == "completed" and .stage == "completed"'\'' >/dev/null'
curl -sS -H "Host: $PANEL_HOST" -H "Cookie: $ROOT_COOKIE" \
    "https://127.0.0.1:8443/v1/users/$SHOP_ID/rename" >/tmp/rename-final.json
BACKUP_DIR="$(jq -r .backup_dir /tmp/rename-final.json)"
test -f "$BACKUP_DIR/manifest.json"
test -f "$BACKUP_DIR/state.db"
test "$(stat -c %a "$BACKUP_DIR")" = "700"
id store >/dev/null
if id shop >/dev/null 2>&1; then
    echo "old OS user still exists after rename" >&2
    exit 1
fi
test -d /home/store
test ! -e /home/shop
$MYSQL_BIN --protocol=socket -uroot -e 'USE store_shopdb' >/dev/null
if $MYSQL_BIN --protocol=socket -uroot -e 'USE shop_shopdb' >/dev/null 2>&1; then
    echo "old database still exists after rename" >&2
    exit 1
fi
MYSQL_PWD="$DB_PASSWORD_2" "$MYSQL_BIN" --protocol=socket -u r3panel_db_store_shopdb \
    -e 'USE store_shopdb' >/dev/null
api GET "/v1/users/$SHOP_ID/databases/$DB_ID/password" >/tmp/db-password-renamed.json
jq -e --arg password "$DB_PASSWORD_2" '.username == "r3panel_db_store_shopdb" and .password == $password' /tmp/db-password-renamed.json >/dev/null
wait_for "renamed files service active" systemctl is-active --quiet r3panel-dufs@store.service
wait_for "renamed files socket active" test -S /run/r3panel/store/files.sock
test "$(curl -sS -o /dev/null -w '%{http_code}' -u "store:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" \
    "https://127.0.0.1:8443/files/store/")" = "200"
api POST "/v1/users/$SHOP_ID/actions" '{"action":"start"}' >/dev/null
wait_for "renamed user running" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf user list --json |
  jq -e '\''any(.[]; (.id|tostring) == env.SHOP_ID and .username == "store" and .state == "running")'\'' >/dev/null'
wait_for "cron dispatcher follows rename" sh -c '
  grep -q -- "--uid=store --gid=store" /etc/cron.d/r3panel &&
  grep -q "/run/r3panel/store/cron/$JOB_ID" /etc/cron.d/r3panel'
test -f /etc/php/8.2/fpm/pool.d/store.conf
test ! -e /etc/php/8.2/fpm/pool.d/shop.conf
RENAMED_WEB="/home/store/sites/shop"
sed -i -e "s/'shop'/'store'/g" -e "s/shop_shopdb/store_shopdb/g" "$RENAMED_WEB/index.php"
wait_for "renamed site serves PHP against renamed database" sh -c '
  body=$(curl -sS -H "Host: '$SITE_HOST'" http://127.0.0.1/)
  test "$body" = "db-ok"'

log "packages, limits, system reads and CLI/TUI parity"
r3panel --config "$CONFIG" package add starter --quota-mb 2048 --quota-inodes 100000 \
    --bandwidth-mb 50000 --max-domains 2 --max-databases 2 --max-ssh-keys 2 \
    --max-cron-jobs 2 --default-php 8.2 --json >/tmp/package.json
PACKAGE_ID="$(jq -r .id /tmp/package.json)"
jq -e '.name == "starter" and .quota_mb == 2048 and .max_domains == 2' /tmp/package.json >/dev/null
r3panel --config "$CONFIG" package list --json |
    jq -e --argjson id "$PACKAGE_ID" 'any(.[]; .id == $id and .default_php == "8.2")' >/dev/null
r3panel --config "$CONFIG" package update starter --quota-mb 3072 --json >/tmp/package-updated.json
jq -e '.quota_mb == 3072' /tmp/package-updated.json >/dev/null
r3panel --config "$CONFIG" user package store starter --json >/tmp/store-limits.json
jq -e '.package == "starter" and .effective.quota_mb == 3072 and .effective.max_domains == 2' \
    /tmp/store-limits.json >/dev/null
api GET "/v1/users/$SHOP_ID/limits" >/tmp/store-limits-api.json
jq -e '.package == "starter" and .effective.quota_inodes == 100000' /tmp/store-limits-api.json >/dev/null
r3panel --config "$CONFIG" user override store --quota-mb 4096 --max-domains 3 --json \
    >/tmp/store-overrides.json
jq -e '.overrides.quota_mb == 4096 and .effective.quota_mb == 4096' /tmp/store-overrides.json >/dev/null
r3panel --config "$CONFIG" user override store --clear --json >/tmp/store-cleared.json
jq -e '.overrides.quota_mb == null and .effective.quota_mb == 3072' /tmp/store-cleared.json >/dev/null
r3panel --config "$CONFIG" domain add store second.test --json >/tmp/domain-second.json
if r3panel --config "$CONFIG" domain add store third.test --json >/tmp/domain-third.json 2>/tmp/domain-third.err; then
    echo "package domain limit was not enforced" >&2
    exit 1
fi
grep -q 'package limit reached' /tmp/domain-third.err

log "monthly bandwidth accounting and HTTP-only limit gate"
sed -i -e 's/^bandwidth_policy.*/bandwidth_policy = http_limit/' "$CONFIG"
dd if=/dev/zero of=/home/store/sites/shop/bandwidth.bin bs=1024 count=2049 2>/dev/null
chown store:store /home/store/sites/shop/bandwidth.bin
chmod 0644 /home/store/sites/shop/bandwidth.bin
r3panel --config "$CONFIG" package update starter --bandwidth-mb 1 --json >/tmp/bw-package.json
jq -e '.bandwidth_mb == 1' /tmp/bw-package.json >/dev/null
# Package update enqueues a reconcile; wait for it to restore readiness before
# generating the measured traffic, then run the helper to tally that traffic.
run_helper
curl -sS -H "Host: $SITE_HOST" http://127.0.0.1/bandwidth.bin -o /dev/null
run_helper
api GET "/v1/users/$SHOP_ID/bandwidth" >/tmp/bw-api.json
jq -e '.limit_mb == 1 and .used_bytes >= 2097152 and .limited == true and .unlimited == false' /tmp/bw-api.json >/dev/null
r3panel --config "$CONFIG" user bandwidth store --json >/tmp/bw-cli.json
jq -e '.limited == true and .used_bytes >= 2097152' /tmp/bw-cli.json >/dev/null
test -f /run/r3panel/store/bandwidth-limited
test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $SITE_HOST" http://127.0.0.1/)" = "503"
r3panel --config "$CONFIG" package update starter --bandwidth-mb 100 --json >/tmp/bw-package-raised.json
run_helper
test ! -e /run/r3panel/store/bandwidth-limited
wait_for "site works after bandwidth limit raise" sh -c '
  body=$(curl -sS -H "Host: '$SITE_HOST'" http://127.0.0.1/)
  test "$body" = "db-ok"'
api GET "/v1/users/$SHOP_ID/bandwidth" >/tmp/bw-api-raised.json
jq -e '.limit_mb == 100 and .limited == false' /tmp/bw-api-raised.json >/dev/null

log "per-user cgroup slice limits and nginx bandwidth shaping"
r3panel --config "$CONFIG" package update starter \
    --cpu-quota-percent 50 --memory-limit-mb 256 --io-weight 100 \
    --max-processes 32 --bandwidth-rate-kbps 64 --json >/tmp/resource-package.json
jq -e '.cpu_quota_percent == 50 and .memory_limit_mb == 256 and .io_weight == 100 and .max_processes == 32 and .bandwidth_rate_kbps == 64' \
    /tmp/resource-package.json >/dev/null
run_helper
SLICE_FILE="/etc/systemd/system/user-$SHOP_ID.slice.d/50-r3panel.conf"
test -f "$SLICE_FILE"
grep -q '^CPUQuota=50%$' "$SLICE_FILE"
grep -q '^MemoryMax=256M$' "$SLICE_FILE"
grep -q '^MemorySwapMax=0$' "$SLICE_FILE"
grep -q '^IOWeight=100$' "$SLICE_FILE"
grep -q '^TasksMax=32$' "$SLICE_FILE"
test ! -e /etc/systemd/system/r3panel-user-store.slice
DUFS_DROPIN="/etc/systemd/system/r3panel-dufs@store.service.d/50-r3panel.conf"
FILES_DROPIN="/etc/systemd/system/r3panel-files@store.service.d/50-r3panel.conf"
grep -q "^Slice=user-$SHOP_ID.slice$" "$DUFS_DROPIN"
grep -q "^Slice=user-$SHOP_ID.slice$" "$FILES_DROPIN"
test "$(systemctl show r3panel-dufs@store.service -p Slice --value)" = "user-$SHOP_ID.slice"
DUFS_PID="$(systemctl show r3panel-dufs@store.service -p MainPID --value)"
test -n "$DUFS_PID" && test "$DUFS_PID" != 0
grep -q "/user.slice/user-$SHOP_ID.slice/" "/proc/$DUFS_PID/cgroup"
SLICE_CGROUP="/sys/fs/cgroup/user.slice/user-$SHOP_ID.slice"
test -f "$SLICE_CGROUP/cpu.max"
grep -q '^50000 100000$' "$SLICE_CGROUP/cpu.max"
grep -q '^268435456$' "$SLICE_CGROUP/memory.max"
grep -q '^0$' "$SLICE_CGROUP/memory.swap.max"
grep -q '^32$' "$SLICE_CGROUP/pids.max"
wait_for "nginx rate map updated" grep -q " $SITE_HOST 65536;" /etc/nginx/r3panel/generated/tenants.map
dd if=/dev/zero of=/home/store/sites/shop/rate.bin bs=1024 count=128 2>/dev/null
chown store:store /home/store/sites/shop/rate.bin
chmod 0644 /home/store/sites/shop/rate.bin
# nginx reload is asynchronous: old workers can briefly serve requests with the
# previous (unshaped) map, so retry until a new worker enforces the cap.
RATE_OK=0
for rate_attempt in 1 2 3 4 5 6 7 8 9 10; do
    RATE_RESULT="$(curl -sS -H "Host: $SITE_HOST" http://127.0.0.1/rate.bin -o /dev/null -w '%{http_code} %{speed_download}')"
    RATE_STATUS="${RATE_RESULT%% *}"
    RATE_SPEED="${RATE_RESULT#* }"
    echo "shaped download attempt $rate_attempt: $RATE_RESULT"
    test "$RATE_STATUS" = 200
    if awk -v speed="$RATE_SPEED" 'BEGIN { exit !(speed > 0 && speed < 200000) }'; then
        RATE_OK=1
        break
    fi
    sleep 1
done
test "$RATE_OK" -eq 1
rm -f /home/store/sites/shop/rate.bin

log "live standard slice limit update and clear"
r3panel --config "$CONFIG" package update starter \
    --cpu-quota-percent 25 --memory-limit-mb 128 --io-weight 200 \
    --max-processes 16 --bandwidth-rate-kbps 32 --json >/tmp/resource-update.json
jq -e '.cpu_quota_percent == 25 and .memory_limit_mb == 128 and .io_weight == 200 and .max_processes == 16 and .bandwidth_rate_kbps == 32' \
    /tmp/resource-update.json >/dev/null
run_helper
grep -q '^CPUQuota=25%$' "$SLICE_FILE"
grep -q '^MemoryMax=128M$' "$SLICE_FILE"
grep -q '^IOWeight=200$' "$SLICE_FILE"
grep -q '^TasksMax=16$' "$SLICE_FILE"
grep -q '^25000 100000$' "$SLICE_CGROUP/cpu.max"
grep -q '^134217728$' "$SLICE_CGROUP/memory.max"
grep -q '^16$' "$SLICE_CGROUP/pids.max"
wait_for "nginx rate map updated to 32 KiB/s" grep -q " $SITE_HOST 32768;" /etc/nginx/r3panel/generated/tenants.map

r3panel --config "$CONFIG" package update starter \
    --cpu-quota-percent 0 --memory-limit-mb 0 --io-weight 0 \
    --max-processes 0 --bandwidth-rate-kbps 0 --json >/tmp/resource-clear.json
jq -e '.cpu_quota_percent == 0 and .memory_limit_mb == 0 and .io_weight == 0 and .max_processes == 0 and .bandwidth_rate_kbps == 0' \
    /tmp/resource-clear.json >/dev/null
run_helper
test ! -e "$SLICE_FILE"
grep -q '^max ' "$SLICE_CGROUP/cpu.max"
grep -q '^max$' "$SLICE_CGROUP/memory.max"
grep -q '^max$' "$SLICE_CGROUP/memory.swap.max"
grep -q '^max$' "$SLICE_CGROUP/pids.max"
wait_for "nginx rate map cleared" grep -q " $SITE_HOST 0;" /etc/nginx/r3panel/generated/tenants.map

r3panel --config "$CONFIG" status --json >/tmp/status.json
jq -e '.schema_version == 28 and .users_total >= 2 and .packages == 1 and .domains_total >= 1 and (.bandwidth_used_bytes >= 2097152) and .bandwidth_limited_users == 0' /tmp/status.json >/dev/null
r3panel --config "$CONFIG" audit 5 --json >/tmp/audit.json
jq -e 'length == 5' /tmp/audit.json >/dev/null
r3panel --config "$CONFIG" audit 100 --json >/tmp/audit-all.json
jq -e 'length > 0 and length <= 100 and any(.[]; .action == "package.create")' /tmp/audit-all.json >/dev/null
r3panel --config "$CONFIG" metrics --json >/tmp/metrics.json
jq -e '.window_seconds == 900 and .username.limit == 10 and .ip.limit == 30 and .helper.runs_total >= 1 and .users.total >= 2 and has("domains") and has("bandwidth")' /tmp/metrics.json >/dev/null
r3panel --config "$CONFIG" metrics >/tmp/metrics.prom
grep -q 'r3panel_login_throttle_window_seconds 900' /tmp/metrics.prom
grep -q 'r3panel_helper_runs_total ' /tmp/metrics.prom
grep -q 'r3panel_users_total ' /tmp/metrics.prom
grep -q 'r3panel_domains_total ' /tmp/metrics.prom
grep -q 'r3panel_bandwidth_used_bytes{' /tmp/metrics.prom
r3panel --config "$CONFIG" jobs --json >/tmp/jobs.json
jq -e 'has("queue_pending") and has("active_rename_jobs")' /tmp/jobs.json >/dev/null
root_api GET /v1/status >/tmp/status-api.json
jq -e '.schema_version == 28 and .packages == 1 and has("bandwidth_period") and has("bandwidth_used_bytes")' /tmp/status-api.json >/dev/null
root_api GET /v1/audit/5 >/tmp/audit-api.json
jq -e 'length > 0 and length <= 5' /tmp/audit-api.json >/dev/null
root_api GET /v1/jobs >/tmp/jobs-api.json
jq -e 'has("queue_pending") and has("active_rename_jobs")' /tmp/jobs-api.json >/dev/null
root_api GET /v1/metrics >/tmp/metrics-api.json
jq -e '.helper.runs_total >= 1 and .helper.failures_total == 0 and .users.total >= 2 and .domains.total >= 1 and .bandwidth.used_bytes >= 2097152' /tmp/metrics-api.json >/dev/null
curl -sS -H "Host: $PANEL_HOST" https://127.0.0.1:8443/v1/metrics/prometheus >/tmp/prometheus.txt
grep -q 'r3panel_api_requests_total{' /tmp/prometheus.txt
grep -q 'r3panel_helper_queue_pending ' /tmp/prometheus.txt
grep -q 'r3panel_users{state="running"}' /tmp/prometheus.txt
grep -q 'r3panel_domains{status="verified"}' /tmp/prometheus.txt
grep -q 'r3panel_bandwidth_limited_users ' /tmp/prometheus.txt
if r3panel --config "$CONFIG" tui </dev/null >/tmp/tui.out 2>/tmp/tui.err; then
    echo "tui unexpectedly ran without an interactive terminal" >&2
    exit 1
fi
grep -q 'interactive terminal' /tmp/tui.err

r3panel --config "$CONFIG" user role store user --json >/tmp/role.json
jq -e '.username == "store" and .role == "user"' /tmp/role.json >/dev/null
r3panel --config "$CONFIG" cron update store "$JOB_ID" --timeout 10 --enable --json >/tmp/cron-updated.json
jq -e '.id == '"$JOB_ID"' and .timeout_seconds == 10 and .enabled == true' /tmp/cron-updated.json >/dev/null

r3panel --config "$CONFIG" user package store none --json >/tmp/store-no-package.json
jq -e '.package == null' /tmp/store-no-package.json >/dev/null
r3panel --config "$CONFIG" package remove starter --json >/tmp/package-remove.json
jq -e '.removed == true' /tmp/package-remove.json >/dev/null

log "SSH/SFTP password and public-key auth with OS password sync"
grep -q 'PasswordAuthentication yes' /etc/ssh/r3panel.conf
if grep -q 'AuthenticationMethods publickey' /etc/ssh/r3panel.conf; then
    echo "password SSH auth is still disabled in r3panel.conf" >&2
    exit 1
fi
export SHOP_PASSWORD
wait_for "SFTP password authentication" sh -c '
  printf "pwd\nquit\n" | sshpass -p "$SHOP_PASSWORD" sftp \
    -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
    -o PreferredAuthentications=password -o PubkeyAuthentication=no \
    store@127.0.0.1 2>/dev/null | grep -q "/"'

# Keep one SFTP session open and verify PAM/logind placed its server process
# in the tenant's standard user slice.
SFTP_FIFO=/tmp/r3panel-sftp-fifo
rm -f "$SFTP_FIFO"
mkfifo "$SFTP_FIFO"
sshpass -p "$SHOP_PASSWORD" sftp \
    -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
    -o PreferredAuthentications=password -o PubkeyAuthentication=no \
    store@127.0.0.1 <"$SFTP_FIFO" >/tmp/sftp-session.out 2>&1 &
SFTP_CLIENT_PID=$!
exec 3>"$SFTP_FIFO"
printf 'pwd\n' >&3
wait_for "SFTP session enters user slice" sh -c '
  for pid in $(pgrep -u store 2>/dev/null); do
    cmd=$(tr "\0" " " < "/proc/$pid/cmdline" 2>/dev/null || true)
    case "$cmd" in
      *sshd*|*sftp*)
        if grep -q "/user.slice/user-$SHOP_ID.slice/" "/proc/$pid/cgroup" 2>/dev/null; then
          exit 0
        fi
        ;;
    esac
  done
  exit 1'
exec 3>&-
wait "$SFTP_CLIENT_PID" || true
rm -f "$SFTP_FIFO"

ssh-keygen -q -t ed25519 -N "" -f /tmp/r3panel-sftp-key
PUBLIC_KEY="$(cat /tmp/r3panel-sftp-key.pub)"
api POST "/v1/users/$SHOP_ID/keys" \
    "$(jq -n --arg key "$PUBLIC_KEY" '{name:"integration",public_key:$key}')" >/tmp/key.json
wait_for "authorized key installed" grep -q "$(awk '{print $2}' /tmp/r3panel-sftp-key.pub)" \
    /etc/r3panel/ssh/authorized_keys/store
printf 'pwd\nquit\n' | sftp -i /tmp/r3panel-sftp-key -o IdentitiesOnly=yes \
    -o PreferredAuthentications=publickey -o StrictHostKeyChecking=no \
    -o UserKnownHostsFile=/dev/null store@127.0.0.1 >/tmp/sftp-key.out 2>/tmp/sftp-key.err
grep -q "/" /tmp/sftp-key.out
NEW_SHOP_PASSWORD='store renamed integration password 456'
curl -sS -H "Host: $PANEL_HOST" -H "Cookie: $ROOT_COOKIE" -H "X-CSRF-Token: $ROOT_CSRF" \
    -H 'Content-Type: application/json' -X PATCH \
    -d '{"password":"'"$NEW_SHOP_PASSWORD"'"}' \
    "https://127.0.0.1:8443/v1/users/$SHOP_ID" >/tmp/password-patch.json
export NEW_SHOP_PASSWORD
wait_for "changed panel password synced to OS shadow" sh -c '
  printf "pwd\nquit\n" | sshpass -p "$NEW_SHOP_PASSWORD" sftp \
    -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
    -o PreferredAuthentications=password -o PubkeyAuthentication=no \
    store@127.0.0.1 2>/dev/null | grep -q "/"'
if printf 'pwd\nquit\n' | sshpass -p "$SHOP_PASSWORD" sftp \
    -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
    -o PreferredAuthentications=password -o PubkeyAuthentication=no \
    store@127.0.0.1 >/dev/null 2>&1; then
    echo "old OS password still works after panel password change" >&2
    exit 1
fi

log "full account backup, restore and portable import"
printf 'backup-probe-original\n' > /home/store/backup-probe.txt
chown store:store /home/store/backup-probe.txt
$MYSQL_BIN --protocol=socket -uroot -e "USE store_shopdb; CREATE TABLE IF NOT EXISTS backup_probe (v VARCHAR(64)); DELETE FROM backup_probe; INSERT INTO backup_probe VALUES ('before-backup');"
r3panel --config "$CONFIG" backup create store --json >/tmp/backup-create.json
BACKUP_JOB_ID="$(jq -r .id /tmp/backup-create.json)"
jq -e '.operation == "backup" and .status == "pending"' /tmp/backup-create.json >/dev/null
run_helper
wait_for "backup job completed" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf backup list store --json |
  jq -e --argjson id '"$BACKUP_JOB_ID"' '\''any(.[]; .id == $id and .status == "completed" and .progress == 100)'\'' >/dev/null'
BACKUP_ARCHIVE="$(r3panel --config "$CONFIG" backup list store --json | jq -r --argjson id "$BACKUP_JOB_ID" '.[] | select(.id == $id) | .archive_path')"
test -n "$BACKUP_ARCHIVE"
test -f "/home/store/$BACKUP_ARCHIVE"
test "$(stat -c '%U' "/home/store/$BACKUP_ARCHIVE")" = "store"
test "$(stat -c '%a' "/home/store/$BACKUP_ARCHIVE")" = "600"
BACKUP_OFFSITE="$(r3panel --config "$CONFIG" backup list store --json | jq -r --argjson id "$BACKUP_JOB_ID" '.[] | select(.id == $id) | .offsite_path')"
test -n "$BACKUP_OFFSITE"
test -f "$BACKUP_OFFSITE"
test "$(stat -c '%U:%G %a' "$BACKUP_OFFSITE")" = "root:root 600"
cmp -s "/home/store/$BACKUP_ARCHIVE" "$BACKUP_OFFSITE"
printf 'backup-probe-mutated\n' > /home/store/backup-probe.txt
chown store:store /home/store/backup-probe.txt
$MYSQL_BIN --protocol=socket -uroot -e "USE store_shopdb; UPDATE backup_probe SET v='after-backup';"
r3panel --config "$CONFIG" backup restore store --backup-id "$BACKUP_JOB_ID" --confirm --json >/tmp/backup-restore.json
RESTORE_JOB_ID="$(jq -r .id /tmp/backup-restore.json)"
jq -e '.operation == "restore" and .status == "pending"' /tmp/backup-restore.json >/dev/null
run_helper
wait_for "restore job completed" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf backup list store --json |
  jq -e --argjson id '"$RESTORE_JOB_ID"' '\''any(.[]; .id == $id and .status == "completed" and .progress == 100)'\'' >/dev/null'
grep -q '^backup-probe-original$' /home/store/backup-probe.txt
test "$($MYSQL_BIN --protocol=socket -uroot -N -e 'SELECT v FROM store_shopdb.backup_probe')" = "before-backup"
# Portable import from an uploaded archive path under the home (migration path).
cp "/home/store/$BACKUP_ARCHIVE" /home/store/imported-export.tar.gz
chown store:store /home/store/imported-export.tar.gz
chmod 0600 /home/store/imported-export.tar.gz
printf 'backup-probe-import-mutated\n' > /home/store/backup-probe.txt
chown store:store /home/store/backup-probe.txt
r3panel --config "$CONFIG" backup restore store --archive-path imported-export.tar.gz --confirm --json >/tmp/backup-import.json
IMPORT_JOB_ID="$(jq -r .id /tmp/backup-import.json)"
jq -e '.operation == "restore" and .archive_path == "imported-export.tar.gz"' /tmp/backup-import.json >/dev/null
run_helper
wait_for "import job completed" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf backup list store --json |
  jq -e --argjson id '"$IMPORT_JOB_ID"' '\''any(.[]; .id == $id and .status == "completed" and .progress == 100)'\'' >/dev/null'
grep -q '^backup-probe-original$' /home/store/backup-probe.txt
test "$($MYSQL_BIN --protocol=socket -uroot -N -e 'SELECT v FROM store_shopdb.backup_probe')" = "before-backup"
$MYSQL_BIN --protocol=socket -uroot -e "DROP TABLE store_shopdb.backup_probe"

log "scheduled backup, off-host copy and restore drill"
printf 'restore-drill-original\n' > /home/store/backup-drill.txt
chown store:store /home/store/backup-drill.txt
$MYSQL_BIN --protocol=socket -uroot -e "USE store_shopdb; CREATE TABLE backup_drill (v VARCHAR(64)); DELETE FROM backup_drill; INSERT INTO backup_drill VALUES ('drill-before');"
runuser -u r3panel -- sqlite3 /var/lib/r3panel/state.db \
    "UPDATE account_backups SET created_at = created_at - 90000, finished_at = COALESCE(finished_at, started_at, created_at) - 90000;"
sed -i 's/^backup_schedule_hours.*/backup_schedule_hours = 24/' "$CONFIG"
run_helper
wait_for "scheduled backup completed with off-host copy" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf backup list store --json |
  jq -e --argjson old '"$BACKUP_JOB_ID"' '\''any(.[]; .operation == "backup" and .status == "completed" and .id > $old and .offsite_path != "" and .progress == 100)'\'' >/dev/null'
SCHEDULED_JOB_ID="$(r3panel --config "$CONFIG" backup list store --json | jq -r --argjson old "$BACKUP_JOB_ID" '[.[] | select(.operation == "backup" and .status == "completed" and .id > $old and .offsite_path != "")] | sort_by(.id) | last | .id')"
SCHEDULED_OFFSITE="$(r3panel --config "$CONFIG" backup list store --json | jq -r --argjson id "$SCHEDULED_JOB_ID" '.[] | select(.id == $id) | .offsite_path')"
test -f "$SCHEDULED_OFFSITE"
test "$(stat -c '%U:%G %a' "$SCHEDULED_OFFSITE")" = "root:root 600"
case "$(basename "$SCHEDULED_OFFSITE")" in
    r3panel-backup-*) ;;
    *) echo "unexpected offsite archive name $SCHEDULED_OFFSITE" >&2; exit 1 ;;
esac
sed -i 's/^backup_schedule_hours.*/backup_schedule_hours = 0/' "$CONFIG"
printf 'restore-drill-mutated\n' > /home/store/backup-drill.txt
$MYSQL_BIN --protocol=socket -uroot -e "USE store_shopdb; UPDATE backup_drill SET v='drill-after';"
cp "$SCHEDULED_OFFSITE" /home/store/.r3panel/backups/restore-drill.tar.gz
chown store:store /home/store/.r3panel/backups/restore-drill.tar.gz
chmod 0600 /home/store/.r3panel/backups/restore-drill.tar.gz
r3panel --config "$CONFIG" backup restore store --archive-path .r3panel/backups/restore-drill.tar.gz --confirm --json >/tmp/backup-drill.json
DRILL_JOB_ID="$(jq -r .id /tmp/backup-drill.json)"
run_helper
wait_for "off-host restore drill completed" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf backup list store --json |
  jq -e --argjson id '"$DRILL_JOB_ID"' '\''any(.[]; .id == $id and .status == "completed" and .progress == 100)'\'' >/dev/null'
grep -q '^restore-drill-original$' /home/store/backup-drill.txt
test "$($MYSQL_BIN --protocol=socket -uroot -N -e 'SELECT v FROM store_shopdb.backup_drill')" = "drill-before"
$MYSQL_BIN --protocol=socket -uroot -e "DROP TABLE store_shopdb.backup_drill"
rm -f /home/store/backup-drill.txt /home/store/.r3panel/backups/restore-drill.tar.gz

log "custom certificate import, HTTPS activation and removal"
openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=$SITE_HOST" \
    -addext "subjectAltName=DNS:$SITE_HOST" \
    -keyout /tmp/site-custom.key -out /tmp/site-custom.crt >/tmp/site-custom.openssl 2>&1
chmod 0644 /tmp/site-custom.crt /tmp/site-custom.key
r3panel --config "$CONFIG" domain tls-custom store "$SITE_HOST" \
    --cert-file /tmp/site-custom.crt --key-file /tmp/site-custom.key --json >/tmp/tls-custom.json
jq -e '.tls_source == "custom" and .tls_mode == "on" and .tls_status == "pending"' /tmp/tls-custom.json >/dev/null
run_helper
wait_for "custom TLS active" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf domain list --json |
  jq -e --arg host "'"$SITE_HOST"'" '\''any(.[]; .host == $host and .tls_source == "custom" and .tls_status == "active" and .tls_expires_at != null)'\'' >/dev/null'
CERT_HASH="$(printf '%s' "$SITE_HOST" | sha256sum | cut -d" " -f1)"
test -f "/etc/r3panel/tls/domains/$CERT_HASH/cert.pem"
test "$(stat -c '%U:%G %a' "/etc/r3panel/tls/domains/$CERT_HASH/cert.pem")" = "root:root 644"
test "$(stat -c '%U:%G %a' "/etc/r3panel/tls/domains/$CERT_HASH/key.pem")" = "root:root 600"
grep -q "server_name $SITE_HOST;" /etc/nginx/r3panel/generated/tls.conf
wait_for "HTTPS serves site with custom certificate" sh -c '
  host=$1
  test "$(curl -sS -k --resolve "$host:8444:127.0.0.1" "https://$host:8444/")" = "db-ok"' _ "$SITE_HOST"
! runuser -u r3panel -- sqlite3 /var/lib/r3panel/state.db \
    "SELECT ciphertext FROM domain_custom_tls WHERE domain_host = '$SITE_HOST';" | grep -q 'BEGIN CERTIFICATE'
r3panel --config "$CONFIG" domain tls-custom store "$SITE_HOST" --clear --json >/tmp/tls-clear.json
jq -e '.tls_source == "acme" and .tls_status == "pending"' /tmp/tls-clear.json >/dev/null
r3panel --config "$CONFIG" domain update store "$SITE_HOST" --tls-mode off --json >/tmp/tls-off.json
run_helper
test ! -e "/etc/r3panel/tls/domains/$CERT_HASH/cert.pem"
rm -f /tmp/site-custom.crt /tmp/site-custom.key /tmp/site-custom.openssl

log "resource usage, log rotation and combined database quota"
mkdir -p /var/log/r3panel/apps/store
dd if=/dev/zero of=/var/log/r3panel/apps/store/rotate-probe.log bs=1048576 count=11 2>/dev/null
chown store:store /var/log/r3panel/apps/store/rotate-probe.log
chmod 0600 /var/log/r3panel/apps/store/rotate-probe.log
$MYSQL_BIN --protocol=socket -uroot -e "USE store_shopdb; CREATE TABLE IF NOT EXISTS quota_probe (v VARCHAR(32)); DELETE FROM quota_probe; INSERT INTO quota_probe VALUES ('ok'); ANALYZE TABLE quota_probe;"
r3panel --config "$CONFIG" user override store --quota-mb 1 --json >/tmp/usage-quota.json
jq -e '.effective.quota_mb == 1' /tmp/usage-quota.json >/dev/null
run_helper
wait_for "usage snapshot recorded" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf user usage store --json |
  jq -e '\''.updated_at > 0 and .disk_bytes > 0 and .database_bytes > 0 and .over_quota == true and .database_over_quota == true'\'' >/dev/null'
test -f /var/log/r3panel/apps/store/rotate-probe.log.1
root_api GET "/v1/users/$SHOP_ID/usage" >/tmp/usage-api.json
jq -e '.over_quota == true and .database_over_quota == true and .app_log_bytes > 0 and .quota_mb == 1' /tmp/usage-api.json >/dev/null
if runuser -u store -- "$MYSQL_BIN" --protocol=socket store_shopdb -e "INSERT INTO quota_probe VALUES ('blocked')" >/dev/null 2>&1; then
    echo "over-quota database write was accepted" >&2
    exit 1
fi
runuser -u store -- "$MYSQL_BIN" --protocol=socket store_shopdb -e "DELETE FROM quota_probe" >/dev/null
r3panel --config "$CONFIG" user override store --quota-mb 0 --json >/tmp/usage-clear.json
run_helper
wait_for "usage snapshot under quota" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf user usage store --json |
  jq -e '\''.over_quota == false and .database_over_quota == false and .quota_mb == 0'\'' >/dev/null'
runuser -u store -- "$MYSQL_BIN" --protocol=socket store_shopdb -e "INSERT INTO quota_probe VALUES ('restored')" >/dev/null
test "$($MYSQL_BIN --protocol=socket -uroot -N -e "SELECT COUNT(*) FROM store_shopdb.quota_probe WHERE v='restored'")" = "1"
$MYSQL_BIN --protocol=socket -uroot -e "DROP TABLE store_shopdb.quota_probe"
rm -f /var/log/r3panel/apps/store/rotate-probe.log /var/log/r3panel/apps/store/rotate-probe.log.1

log "PHP worker app, Composer deploy and worker diagnostics"
r3panel --config "$CONFIG" user override store --max-apps 2 --json >/tmp/app-limit.json
jq -e '.effective.max_apps == 2' /tmp/app-limit.json >/dev/null
install -d -m 0755 -o store -g store /home/store/worker
cat > /home/store/worker/composer.json <<'JSON'
{
  "name": "r3panel/integration-worker",
  "type": "project",
  "require": {},
  "scripts": {
    "post-install-cmd": ["@php make-marker.php"],
    "post-autoload-dump": ["@php make-marker.php"]
  }
}
JSON
cat > /home/store/worker/make-marker.php <<'PHP'
<?php
file_put_contents(__DIR__ . '/composer-deploy-marker.txt', "composer-deploy-ok\n");
PHP
cat > /home/store/worker/worker.php <<'PHP'
<?php
$root = dirname(__DIR__);
while (true) {
    file_put_contents($root . '/worker-heartbeat.txt', (getenv('WORKER_ENV') ?: 'missing') . "\n");
    echo "worker tick\n";
    flush();
    sleep(1);
}
PHP
chown -R store:store /home/store/worker
r3panel --config "$CONFIG" app add store worker --runtime php --working-dir worker \
    --command 'php worker.php' --env-json '{"WORKER_ENV":"php-worker-ok"}' --no-port --json >/tmp/app.json
APP_ID="$(jq -r .id /tmp/app.json)"
test "$(jq -r .runtime /tmp/app.json)" = "php"
run_helper
wait_for "PHP worker app active" systemctl is-active --quiet r3panel-app-store-worker.service
grep -q '^ExecStart="/usr/bin/php8.2" "worker.php"$' /etc/systemd/system/r3panel-app-store-worker.service
grep -q '^Restart=always$' /etc/systemd/system/r3panel-app-store-worker.service
grep -q '^RestartSec=3$' /etc/systemd/system/r3panel-app-store-worker.service
wait_for "PHP worker heartbeat" grep -q '^php-worker-ok$' /home/store/worker-heartbeat.txt
wait_for "PHP worker app log" grep -q 'worker tick' /var/log/r3panel/apps/store/worker.log
test "$(stat -c '%U:%G %a' /var/log/r3panel/apps/store)" = "root:root 711"
test "$(stat -c '%U' /var/log/r3panel/apps/store/worker.log)" = "store"
test "$(stat -c '%a' /var/log/r3panel/apps/store/worker.log)" = "600"
test "$(stat -c '%U:%G %a' /run/r3panel/store/env)" = "root:root 700"
test "$(stat -c '%U:%G %a' /run/r3panel/store/env/worker.env)" = "root:root 600"
test ! -e /home/store/logs/apps/worker.log
root_api GET "/v1/users/$SHOP_ID/apps/$APP_ID/diagnostics" >/tmp/app-diag.json
jq -e '.healthy == true and .status.state == "active" and .status.pid > 0 and .restart_policy == "always" and .restart_sec == 3 and (.log_lines | length) > 0 and .latest_deployment == null' /tmp/app-diag.json >/dev/null
r3panel --config "$CONFIG" app diagnostics store worker --json >/tmp/app-diag-cli.json
jq -e '.healthy == true and .status.pid > 0 and (.log_lines | length) > 0' /tmp/app-diag-cli.json >/dev/null
r3panel --config "$CONFIG" app deploy store worker --json >/tmp/app-deploy.json
jq -e '.id == '"$APP_ID"' and .runtime == "php"' /tmp/app-deploy.json >/dev/null
run_helper
wait_for "Composer deploy completed" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf app diagnostics store worker --json |
  jq -e '\''.latest_deployment.status == "completed" and .latest_deployment.stage == "completed" and (.latest_deployment.output | length) > 0'\'' >/dev/null'
test "$(cat /home/store/worker/composer-deploy-marker.txt)" = "composer-deploy-ok"
test -f /home/store/worker/vendor/autoload.php
test "$(stat -c %U /home/store/worker/composer-deploy-marker.txt)" = "store"
wait_for "PHP worker healthy after deploy" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf app diagnostics store worker --json |
  jq -e '\''.healthy == true and .status.pid > 0'\'' >/dev/null'
root_api GET "/v1/users/$SHOP_ID/apps/$APP_ID/diagnostics" >/tmp/app-diag-deployed.json
jq -e '.latest_deployment.status == "completed" and (.latest_deployment.output | length) > 0' /tmp/app-diag-deployed.json >/dev/null
log "TOTP two-factor login, notifications and account suspension lifecycle"
STORE_PASSWORD="$NEW_SHOP_PASSWORD"
export STORE_PASSWORD
curl -sS -D /tmp/store-session.headers -o /tmp/store-session.json -H "Host: $PANEL_HOST" \
    -H 'Content-Type: application/json' \
    -d '{"username":"store","password":"'"$STORE_PASSWORD"'"}' \
    https://127.0.0.1:8443/v1/auth/login
STORE_COOKIE="$(grep -i '^set-cookie:' /tmp/store-session.headers | head -1 | sed 's/^[Ss]et-[Cc]ookie: //' | cut -d';' -f1 | tr -d '\r')"
STORE_CSRF="$(jq -r .csrf /tmp/store-session.json)"
test -n "$STORE_COOKIE"
test -n "$STORE_CSRF"
export STORE_COOKIE STORE_CSRF
store_api() {
    sa_method=$1
    sa_path=$2
    sa_data=${3:-}
    if [ -n "$sa_data" ]; then
        curl -sS -H "Host: $PANEL_HOST" -H "Cookie: $STORE_COOKIE" -H "X-CSRF-Token: $STORE_CSRF" \
            -H 'Content-Type: application/json' -X "$sa_method" -d "$sa_data" "https://127.0.0.1:8443$sa_path"
    else
        curl -sS -H "Host: $PANEL_HOST" -H "Cookie: $STORE_COOKIE" -H "X-CSRF-Token: $STORE_CSRF" \
            -X "$sa_method" "https://127.0.0.1:8443$sa_path"
    fi
}
totp_code() {
    /usr/bin/php8.2 -r '
        $secret = strtoupper(preg_replace("/[^A-Z2-7]/i", "", $argv[1]));
        $alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        $bits = "";
        foreach (str_split($secret) as $ch) {
            $pos = strpos($alphabet, $ch);
            if ($pos === false) { exit(1); }
            $bits .= str_pad(decbin($pos), 5, "0", STR_PAD_LEFT);
        }
        $key = "";
        foreach (str_split($bits, 8) as $byte) {
            if (strlen($byte) === 8) {
                $key .= chr(bindec($byte));
            }
        }
        $counter = pack("N2", 0, intdiv(time(), 30));
        $hash = hash_hmac("sha1", $counter, $key, true);
        $offset = ord($hash[19]) & 0x0f;
        $binary = ((ord($hash[$offset]) & 0x7f) << 24)
            | (ord($hash[$offset + 1]) << 16)
            | (ord($hash[$offset + 2]) << 8)
            | ord($hash[$offset + 3]);
        printf("%06d", $binary % 1000000);
    ' "$1"
}

# Backup and Composer deploy completions populate the per-user inbox.
store_api GET /v1/auth/notifications >/tmp/notifications.json
jq -e 'length >= 2 and any(.[]; .category == "backup") and any(.[]; .category == "deploy")' \
    /tmp/notifications.json >/dev/null
FIRST_NOTIFICATION_ID="$(jq -r '.[0].id' /tmp/notifications.json)"
store_api POST /v1/auth/notifications/read \
    "$(jq -n --argjson id "$FIRST_NOTIFICATION_ID" '{id:$id}')" >/tmp/notification-read.json
jq -e '.updated == 1' /tmp/notification-read.json >/dev/null

store_api GET /v1/auth/totp >/tmp/totp-status-initial.json
jq -e '.enabled == false and .pending == false and .recovery_codes_remaining == 0' \
    /tmp/totp-status-initial.json >/dev/null
store_api POST /v1/auth/totp/setup '{}' >/tmp/totp-setup.json
TOTP_SECRET="$(jq -r .secret /tmp/totp-setup.json)"
jq -e '.otpauth_uri | startswith("otpauth://totp/r3panel:store?")' /tmp/totp-setup.json >/dev/null
TOTP_CODE="$(totp_code "$TOTP_SECRET")"
test "${#TOTP_CODE}" = 6
store_api POST /v1/auth/totp/enable \
    "$(jq -n --arg code "$TOTP_CODE" '{code:$code}')" >/tmp/totp-enable.json
jq -e '(.recovery_codes | length) == 8' /tmp/totp-enable.json >/dev/null
TOTP_RECOVERY_1="$(jq -r '.recovery_codes[0]' /tmp/totp-enable.json)"
TOTP_RECOVERY_2="$(jq -r '.recovery_codes[1]' /tmp/totp-enable.json)"
r3panel --config "$CONFIG" user totp-status store --json >/tmp/totp-cli.json
jq -e '.enabled == true and .recovery_codes_remaining == 8' /tmp/totp-cli.json >/dev/null

# Password-only login is rejected and challenge-less Basic access fails closed.
test "$(curl -sS -o /tmp/totp-required.json -w '%{http_code}' -H "Host: $PANEL_HOST" \
    -H 'Content-Type: application/json' \
    -d '{"username":"store","password":"'"$STORE_PASSWORD"'"}' \
    https://127.0.0.1:8443/v1/auth/login)" = "401"
jq -e '.code == "totp_required"' /tmp/totp-required.json >/dev/null
TOTP_FILES_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' -u "store:$STORE_PASSWORD" \
    -H "Host: $PANEL_HOST" "https://127.0.0.1:8443/files/store/")"
case "$TOTP_FILES_STATUS" in
    200|204) echo "HTTP Basic file access bypassed enabled TOTP" >&2; exit 1 ;;
esac
test "$(curl -sS -o /tmp/totp-recovery-login.json -w '%{http_code}' -H "Host: $PANEL_HOST" \
    -H 'Content-Type: application/json' \
    -d "$(jq -n --arg username store --arg password "$STORE_PASSWORD" \
        --arg code "$TOTP_RECOVERY_1" '{username:$username,password:$password,totp_code:$code}')" \
    https://127.0.0.1:8443/v1/auth/login)" = "200"
jq -e '.user.username == "store"' /tmp/totp-recovery-login.json >/dev/null
store_api GET /v1/auth/totp >/tmp/totp-status.json
jq -e '.enabled == true and .recovery_codes_remaining == 7' /tmp/totp-status.json >/dev/null
store_api POST /v1/auth/totp/disable \
    "$(jq -n --arg password "$STORE_PASSWORD" --arg code "$TOTP_RECOVERY_2" \
        '{password:$password,code:$code}')" >/tmp/totp-disable.json
jq -e '.ok == true' /tmp/totp-disable.json >/dev/null
store_api GET /v1/auth/totp >/tmp/totp-status-disabled.json
jq -e '.enabled == false and .recovery_codes_remaining == 0' /tmp/totp-status-disabled.json >/dev/null
test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $PANEL_HOST" \
    -H 'Content-Type: application/json' \
    -d '{"username":"store","password":"'"$STORE_PASSWORD"'"}' \
    https://127.0.0.1:8443/v1/auth/login)" = "200"

# Suspension baseline: web, files, databases, SFTP, worker app and cron are live.
test "$(curl -sS -H "Host: $SITE_HOST" http://127.0.0.1/)" = "db-ok"
test "$(curl -sS -o /dev/null -w '%{http_code}' -u "store:$STORE_PASSWORD" \
    -H "Host: $PANEL_HOST" "https://127.0.0.1:8443/files/store/")" = "200"
runuser -u store -- "$MYSQL_BIN" --protocol=socket store_shopdb -e "SELECT 1" >/dev/null
MYSQL_PWD="$DB_PASSWORD_2" "$MYSQL_BIN" --protocol=socket -u r3panel_db_store_shopdb \
    store_shopdb -e "SELECT 1" >/dev/null
test -f /run/r3panel/store/ready
test -e /run/netns/r3panel-store
systemctl is-active --quiet r3panel-app-store-worker.service
grep -q -- "--unit=r3panel-cron-$SHOP_ID-$JOB_ID" /etc/cron.d/r3panel

r3panel --config "$CONFIG" user suspend store --reason "integration suspension" --json >/tmp/suspend.json
jq -e '.state == "suspended" and .suspended_reason == "integration suspension" and .suspended_at != null' \
    /tmp/suspend.json >/dev/null
test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $PANEL_HOST" \
    -H "Cookie: $STORE_COOKIE" https://127.0.0.1:8443/v1/auth/me)" = "401"
test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $PANEL_HOST" \
    -H 'Content-Type: application/json' \
    -d '{"username":"store","password":"'"$STORE_PASSWORD"'"}' \
    https://127.0.0.1:8443/v1/auth/login)" = "401"
run_helper
wait_for "suspended runtime converged" sh -c '
  test ! -e /run/r3panel/store/ready &&
  ! systemctl is-active --quiet r3panel-app-store-worker.service'
test ! -e /run/r3panel/store/ready
test ! -e /etc/php/8.2/fpm/pool.d/store.conf
test ! -e /etc/r3panel/ssh/authorized_keys/store
test ! -e /etc/systemd/system/r3panel-app-store-worker.service
test ! -e /run/netns/r3panel-store
! systemctl is-active --quiet r3panel-dufs@store.service
! grep -q -- "--unit=r3panel-cron-$SHOP_ID-$JOB_ID" /etc/cron.d/r3panel
SITE_SUSPENDED_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $SITE_HOST" http://127.0.0.1/)"
case "$SITE_SUSPENDED_STATUS" in
    421|503) ;;
    *) echo "suspended site unexpectedly returned $SITE_SUSPENDED_STATUS" >&2; exit 1 ;;
esac
SUSPENDED_FILES_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' -u "store:$STORE_PASSWORD" \
    -H "Host: $PANEL_HOST" "https://127.0.0.1:8443/files/store/")"
case "$SUSPENDED_FILES_STATUS" in
    200|204) echo "suspended files access still succeeded" >&2; exit 1 ;;
esac
if runuser -u store -- "$MYSQL_BIN" --protocol=socket store_shopdb -e "SELECT 1" >/dev/null 2>&1; then
    echo "suspended tenant database grants still work" >&2
    exit 1
fi
if MYSQL_PWD="$DB_PASSWORD_2" "$MYSQL_BIN" --protocol=socket -u r3panel_db_store_shopdb \
    store_shopdb -e "SELECT 1" >/dev/null 2>&1; then
    echo "suspended database password grants still work" >&2
    exit 1
fi
if printf 'pwd\nquit\n' | sftp -i /tmp/r3panel-sftp-key -o IdentitiesOnly=yes \
    -o BatchMode=yes -o PreferredAuthentications=publickey -o ConnectTimeout=5 \
    -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null store@127.0.0.1 \
    >/tmp/sftp-suspended.out 2>/dev/null; then
    echo "suspended SFTP access still works" >&2
    exit 1
fi

r3panel --config "$CONFIG" user resume store --json >/tmp/resume.json
jq -e '.state == "stopped" and .suspended_at == null and .suspended_reason == ""' \
    /tmp/resume.json >/dev/null
run_helper
wait_for "resumed key restored" test -f /etc/r3panel/ssh/authorized_keys/store
test "$(curl -sS -o /tmp/store-resumed-login.json -w '%{http_code}' -H "Host: $PANEL_HOST" \
    -H 'Content-Type: application/json' \
    -d '{"username":"store","password":"'"$STORE_PASSWORD"'"}' \
    https://127.0.0.1:8443/v1/auth/login)" = "200"
curl -sS -D /tmp/store-resumed.headers -o /tmp/store-resumed.json -H "Host: $PANEL_HOST" \
    -H 'Content-Type: application/json' \
    -d '{"username":"store","password":"'"$STORE_PASSWORD"'"}' \
    https://127.0.0.1:8443/v1/auth/login
STORE_COOKIE="$(grep -i '^set-cookie:' /tmp/store-resumed.headers | head -1 | sed 's/^[Ss]et-[Cc]ookie: //' | cut -d';' -f1 | tr -d '\r')"
STORE_CSRF="$(jq -r .csrf /tmp/store-resumed.json)"
export STORE_COOKIE STORE_CSRF
store_api GET /v1/auth/notifications >/tmp/notifications-resumed.json
jq -e 'any(.[]; .message | contains("suspended")) and any(.[]; .message | contains("suspension"))' \
    /tmp/notifications-resumed.json >/dev/null
r3panel --config "$CONFIG" notification list store --json >/tmp/notifications-cli.json
jq -e 'any(.[]; .category == "security") and any(.[]; .category == "account")' \
    /tmp/notifications-cli.json >/dev/null
r3panel --config "$CONFIG" notification read store --all --json >/tmp/notification-cli-read.json
jq -e '.updated >= 1' /tmp/notification-cli-read.json >/dev/null

rm -f /home/store/worker-heartbeat.txt
r3panel --config "$CONFIG" user start store --json >/tmp/start-after-resume.json
jq -e '.state == "starting"' /tmp/start-after-resume.json >/dev/null
run_helper
wait_for "restarted user running" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf user list --json |
  jq -e '\''any(.[]; (.id|tostring) == env.SHOP_ID and .state == "running")'\'' >/dev/null'
wait_for "site restored after suspension" sh -c '
  test "$(curl -sS -H "Host: '$SITE_HOST'" http://127.0.0.1/)" = "db-ok"'
wait_for "files service restored" systemctl is-active --quiet r3panel-dufs@store.service
wait_for "worker app restored" systemctl is-active --quiet r3panel-app-store-worker.service
wait_for "worker heartbeat restored" grep -q '^php-worker-ok$' /home/store/worker-heartbeat.txt
test "$(curl -sS -o /dev/null -w '%{http_code}' -u "store:$STORE_PASSWORD" \
    -H "Host: $PANEL_HOST" "https://127.0.0.1:8443/files/store/")" = "200"
runuser -u store -- "$MYSQL_BIN" --protocol=socket store_shopdb -e "SELECT 1" >/dev/null
MYSQL_PWD="$DB_PASSWORD_2" "$MYSQL_BIN" --protocol=socket -u r3panel_db_store_shopdb \
    store_shopdb -e "SELECT 1" >/dev/null
test -f /run/r3panel/store/ready
grep -q -- "--unit=r3panel-cron-$SHOP_ID-$JOB_ID" /etc/cron.d/r3panel
printf 'pwd\nquit\n' | sftp -i /tmp/r3panel-sftp-key -o IdentitiesOnly=yes \
    -o PreferredAuthentications=publickey -o StrictHostKeyChecking=no \
    -o UserKnownHostsFile=/dev/null store@127.0.0.1 >/tmp/sftp-restored.out 2>/tmp/sftp-restored.err
grep -q "/" /tmp/sftp-restored.out

r3panel --config "$CONFIG" app stop store worker --json >/tmp/app-stop.json
run_helper
r3panel --config "$CONFIG" user override store --clear-max-apps --json >/tmp/app-limit-clear.json
run_helper
test ! -e /etc/systemd/system/r3panel-app-store-worker.service
r3panel --config "$CONFIG" app delete store worker --json >/tmp/app-delete.json
rm -rf /home/store/worker /home/store/worker-heartbeat.txt /var/log/r3panel/apps/store/worker.log

log "cPanel archive importer, validation and unsafe archive rejection"
rm -rf /tmp/cpanel-build /tmp/cpanel-bad
mkdir -p /tmp/cpanel-build/cpmove-oldshop/homedir/public_html \
    /tmp/cpanel-build/cpmove-oldshop/mysql \
    /tmp/cpanel-build/cpmove-oldshop/cron \
    /tmp/cpanel-build/cpmove-oldshop/sslcerts \
    /tmp/cpanel-build/cpmove-oldshop/userdata
cat > /tmp/cpanel-build/cpmove-oldshop/homedir/public_html/index.php <<'CPANELPHP'
<?php echo 'imported-ok';
CPANELPHP
cat > /tmp/cpanel-build/cpmove-oldshop/mysql/oldshop_app.sql <<'CPANELSQL'
CREATE TABLE imported_items (id INT PRIMARY KEY, label VARCHAR(32));
INSERT INTO imported_items VALUES (1, 'from-cpanel');
CPANELSQL
cat > /tmp/cpanel-build/cpmove-oldshop/cron/oldshop <<'CPANELCRON'
MAILTO=""
*/15 * * * * echo imported-cron >/dev/null 2>&1
CPANELCRON
cat > /tmp/cpanel-build/cpmove-oldshop/userdata/oldshop <<'CPANELUSER'
main_domain: migrated.test
addon_domains:
  - addon.migrated.test
sub_domains:
  - sub.migrated.test
CPANELUSER
openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=migrated.test" \
    -addext "subjectAltName=DNS:migrated.test" \
    -keyout /tmp/migrated.key -out /tmp/migrated.crt >/tmp/migrated.openssl 2>&1
cp /tmp/migrated.crt /tmp/cpanel-build/cpmove-oldshop/sslcerts/migrated.test.crt
cp /tmp/migrated.key /tmp/cpanel-build/cpmove-oldshop/sslcerts/migrated.test.key
tar -czf /tmp/cpmove-oldshop.tar.gz -C /tmp/cpanel-build cpmove-oldshop
printf '%s\n' 'migrated integration password 123' > /tmp/migrated.password
"$REPO/scripts/import-cpanel.sh" --archive /tmp/cpmove-oldshop.tar.gz \
    --username migrated --password-file /tmp/migrated.password --php 8.2 \
    --quota-mb 1024 --domain extra.migrated.test:public_html/addon2 \
    --report /tmp/import-report.txt >/tmp/import.out
cat /tmp/import.out
cat /tmp/import-report.txt
grep -q 'databases=1 domains=4 cron=1 certificates=1' /tmp/import.out
grep -q '^status=ok$' /tmp/import-report.txt
grep -q '^target=migrated$' /tmp/import-report.txt
grep -q '^databases=1$' /tmp/import-report.txt
grep -q 'imported-ok' /home/migrated/public_html/index.php
test "$(runuser -u migrated -- "$MYSQL_BIN" --protocol=socket migrated_app -N -e 'SELECT label FROM imported_items')" = "from-cpanel"
r3panel --config "$CONFIG" database list migrated --json | jq -e 'any(.[]; .name == "migrated_app")' >/dev/null
r3panel --config "$CONFIG" cron list migrated --json | jq -e 'length == 1 and .[0].schedule == "*/15 * * * *" and (.[0].command | contains("imported-cron"))' >/dev/null
MIGRATED_ID="$(r3panel --config "$CONFIG" user list --json | jq -r '.[] | select(.username == "migrated") | .id')"
r3panel --config "$CONFIG" domain list --json | jq -e --argjson id "$MIGRATED_ID" '
  ([.[] | select(.user_id == $id) | .host] | sort) == ["addon.migrated.test", "extra.migrated.test", "migrated.test", "sub.migrated.test"] and
  any(.[]; .user_id == $id and .host == "extra.migrated.test" and .web_path == "public_html/addon2")' >/dev/null
runuser -u migrated -- /usr/local/bin/crontab - <<'WRAPPERCRON'
MAILTO=""
*/25 * * * * echo wrapper-cron >/dev/null 2>&1
WRAPPERCRON
wait_for "tenant crontab wrapper syncs into SQLite" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf cron list migrated --json |
  jq -e '\''length == 1 and .[0].schedule == "*/25 * * * *" and (.[0].command | contains("wrapper-cron"))'\'' >/dev/null'
runuser -u migrated -- /usr/local/bin/crontab -l | grep -q '\*/25 \* \* \* \* echo wrapper-cron'
run_helper
runuser -u migrated -- /usr/local/bin/crontab -r
wait_for "tenant crontab wrapper removes jobs" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf cron list migrated --json | jq -e '\''length == 0'\'' >/dev/null'
run_helper
wait_for "imported custom TLS active" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf domain list --json |
  jq -e '\''any(.[]; .host == "migrated.test" and .tls_source == "custom" and .tls_status == "active")'\'' >/dev/null'
mkdir -p /tmp/cpanel-bad/cpmove-evil/homedir
ln -s /etc/passwd /tmp/cpanel-bad/cpmove-evil/homedir/leak
tar -czf /tmp/cpmove-evil.tar.gz -C /tmp/cpanel-bad cpmove-evil
if "$REPO/scripts/import-cpanel.sh" --archive /tmp/cpmove-evil.tar.gz \
    --username badtarget --password-file /tmp/migrated.password >/tmp/import-bad.out 2>/tmp/import-bad.err; then
    echo "importer accepted archive with symlink" >&2
    exit 1
fi
grep -q 'symlinks\|special members' /tmp/import-bad.err
python3 - <<'CPANELTRAVERSAL'
import io
import tarfile
with tarfile.open('/tmp/cpmove-traversal.tar.gz', 'w:gz') as archive:
    info = tarfile.TarInfo('../escape.txt')
    data = b'escape'
    info.size = len(data)
    archive.addfile(info, io.BytesIO(data))
CPANELTRAVERSAL
if "$REPO/scripts/import-cpanel.sh" --archive /tmp/cpmove-traversal.tar.gz \
    --username badtarget --password-file /tmp/migrated.password >/tmp/import-traversal.out 2>/tmp/import-traversal.err; then
    echo "importer accepted traversal archive" >&2
    exit 1
fi
grep -q 'unsafe archive member' /tmp/import-traversal.err
! r3panel --config "$CONFIG" user list --json | grep -q '"username":"badtarget"'
test ! -e /tmp/escape.txt
rm -rf /tmp/cpanel-build /tmp/cpanel-bad /tmp/cpmove-oldshop.tar.gz \
    /tmp/cpmove-evil.tar.gz /tmp/cpmove-traversal.tar.gz \
    /tmp/migrated.crt /tmp/migrated.key /tmp/migrated.openssl /tmp/migrated.password

log "multi-tenant hardening, load and capacity validation"
# Tenant-isolation limits and request timeouts are part of the installed nginx
# config; the API body cap remains 64 KiB and oversized requests fail at nginx.
grep -q 'limit_conn_zone \$host zone=r3panel_tenant_conn:10m;' /etc/nginx/conf.d/r3panel.conf
grep -q 'limit_req_zone \$host zone=r3panel_tenant_req:10m rate=20r/s;' /etc/nginx/conf.d/r3panel.conf
grep -q '^limit_conn r3panel_tenant_conn 32;' /etc/nginx/r3panel/locations.conf
grep -q '^limit_req zone=r3panel_tenant_req burst=40 nodelay;' /etc/nginx/r3panel/locations.conf
grep -q '^client_header_timeout 15s;' /etc/nginx/r3panel/locations.conf
grep -q '^client_max_body_size 64k;' /etc/nginx/r3panel/api.conf
dd if=/dev/zero of=/tmp/r3panel-oversized.json bs=1024 count=128 2>/dev/null
test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $PANEL_HOST" \
    -H 'Content-Type: application/json' --data-binary @/tmp/r3panel-oversized.json \
    https://127.0.0.1:8443/v1/auth/login)" = "413"
rm -f /tmp/r3panel-oversized.json

TENANT2_PASSWORD='tenant2 integration password 789'
printf '%s\n' "$TENANT2_PASSWORD" | runuser -u r3panel -- \
    r3panel --config "$CONFIG" user add tenant2 --php 8.2 --quota-mb 128 --json >/tmp/tenant2.json
TENANT2_ID="$(jq -r .id /tmp/tenant2.json)"
export TENANT2_ID
run_helper
wait_for "tenant2 running" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf user list --json |
  jq -e '\''any(.[]; (.id|tostring) == env.TENANT2_ID and .state == "running")'\'' >/dev/null'
r3panel --config "$CONFIG" database add tenant2 tenant2db --json >/tmp/tenant2-db.json
TENANT2_DB_ID="$(jq -r .id /tmp/tenant2-db.json)"
r3panel --config "$CONFIG" domain add tenant2 tenant2.test --web-path sites/site --json >/tmp/tenant2-domain.json
r3panel --config "$CONFIG" domain verify tenant2.test --json >/tmp/tenant2-verify.json
run_helper
wait_for "tenant2 domain verified and routed" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf domain list --json |
  jq -e '\''any(.[]; .host == "tenant2.test" and .status == "verified")'\'' >/dev/null &&
  grep -q "tenant2.test" /etc/nginx/r3panel/generated/tenants.map'
wait_for "tenant2 database created" sh -c "$MYSQL_BIN --protocol=socket -uroot -e 'USE tenant2_tenant2db' >/dev/null 2>&1"
$MYSQL_BIN --protocol=socket -uroot -e "USE tenant2_tenant2db; CREATE TABLE capacity_probe (v VARCHAR(64)); INSERT INTO capacity_probe VALUES ('capacity'); ANALYZE TABLE capacity_probe;"
run_helper
wait_for "tenant2 web directory created" test -d /home/tenant2/sites/site
cat > /home/tenant2/sites/site/index.php <<'PHP'
<?php
echo 'tenant2-ok';
PHP
chown tenant2:tenant2 /home/tenant2/sites/site/index.php
chmod 0644 /home/tenant2/sites/site/index.php
wait_for "tenant2 site responds" sh -c '
  test "$(curl -sS -H "Host: tenant2.test" http://127.0.0.1/)" = "tenant2-ok"'

# Cross-tenant filesystem, database and panel API isolation.
printf 'tenant2-private\n' > /home/tenant2/private.txt
chown tenant2:tenant2 /home/tenant2/private.txt
chmod 0600 /home/tenant2/private.txt
if runuser -u store -- cat /home/tenant2/private.txt >/dev/null 2>&1; then
    echo "store user read another tenant home file" >&2
    exit 1
fi
if runuser -u store -- "$MYSQL_BIN" --protocol=socket tenant2_tenant2db -e "SELECT 1" >/dev/null 2>&1; then
    echo "store user accessed another tenant database" >&2
    exit 1
fi
curl -sS -D /tmp/tenant2-login.headers -o /tmp/tenant2-login.json -H "Host: $PANEL_HOST" \
    -H 'Content-Type: application/json' \
    -d '{"username":"tenant2","password":"'"$TENANT2_PASSWORD"'"}' \
    https://127.0.0.1:8443/v1/auth/login
TENANT2_COOKIE="$(grep -i '^set-cookie:' /tmp/tenant2-login.headers | head -1 | sed 's/^[Ss]et-[Cc]ookie: //' | cut -d';' -f1 | tr -d '\r')"
TENANT2_CSRF="$(jq -r .csrf /tmp/tenant2-login.json)"
test -n "$TENANT2_COOKIE"
test -n "$TENANT2_CSRF"
test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $PANEL_HOST" \
    -H "Cookie: $TENANT2_COOKIE" "https://127.0.0.1:8443/v1/users/$TENANT2_ID")" = "200"
for forbidden_path in "/v1/users/$SHOP_ID" "/v1/users/$SHOP_ID/usage" "/v1/users/$SHOP_ID/databases"; do
    test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $PANEL_HOST" \
        -H "Cookie: $TENANT2_COOKIE" "https://127.0.0.1:8443$forbidden_path")" = "403"
done
test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $PANEL_HOST" \
    -H "Cookie: $TENANT2_COOKIE" -H "X-CSRF-Token: $TENANT2_CSRF" \
    -H 'Content-Type: application/json' -X POST -d '{"action":"suspend"}' \
    "https://127.0.0.1:8443/v1/users/$SHOP_ID/actions")" = "403"

# Capacity snapshots for both tenants appear in JSON and Prometheus metrics.
wait_for "tenant2 usage snapshot" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf user usage tenant2 --json |
  jq -e '\''.updated_at > 0 and .disk_bytes > 0 and .database_bytes > 0'\'' >/dev/null'
root_api GET /v1/metrics >/tmp/metrics-capacity.json
jq -e '
  .capacity.usage_snapshots >= 2 and
  .capacity.disk_bytes > 0 and
  .capacity.database_bytes > 0 and
  .capacity.database_restricted_users == 0 and
  .capacity.apps_total == 0 and
  .capacity.apps_enabled == 0 and
  .capacity.app_deployments_active == 0 and
  .capacity.account_backups_active == 0 and
  .api.requests_total >= 1 and .api.failures_total >= 1 and .api.series >= 1
' /tmp/metrics-capacity.json >/dev/null
curl -sS -H "Host: $PANEL_HOST" https://127.0.0.1:8443/v1/metrics/prometheus >/tmp/prometheus-hardened.txt
for metric in \
    'r3panel_usage_snapshots ' \
    'r3panel_usage_disk_bytes ' \
    'r3panel_usage_database_bytes ' \
    'r3panel_usage_database_restricted_users ' \
    'r3panel_apps_total ' \
    'r3panel_apps_enabled ' \
    'r3panel_app_deployments_active ' \
    'r3panel_account_backups_active ' \
    'r3panel_users{state="suspended"} 0'; do
    grep -q "$metric" /tmp/prometheus-hardened.txt
done

# Concurrent panel reads and authenticated SQLite reads stay responsive.
"$REPO/scripts/load-test.sh" --host "$PANEL_HOST" \
    --url "https://127.0.0.1:8443/v1/health" --insecure \
    --count 60 --concurrency 12 --allow 200 >/tmp/load-panel.txt
cat /tmp/load-panel.txt
grep -q '^status_200=60$' /tmp/load-panel.txt
"$REPO/scripts/load-test.sh" --host "$PANEL_HOST" \
    --url "https://127.0.0.1:8443/v1/status" --insecure \
    --header "Cookie: $ROOT_COOKIE" \
    --count 30 --concurrency 6 --allow 200 >/tmp/load-root-api.txt
cat /tmp/load-root-api.txt
grep -q '^status_200=30$' /tmp/load-root-api.txt

# Hosted tenant load: per-host rate/connection limits absorb a burst without
# affecting the panel or a second tenant host; the site recovers afterwards.
printf 'load-ok\n' > /home/store/sites/shop/load.txt
chown store:store /home/store/sites/shop/load.txt
chmod 0644 /home/store/sites/shop/load.txt
LOAD_API_BEFORE="$(jq -r '.api.requests_total' /tmp/metrics-capacity.json)"
"$REPO/scripts/load-test.sh" --host "$SITE_HOST" \
    --url "http://127.0.0.1/load.txt" \
    --count 160 --concurrency 40 --allow 200,429,503 >/tmp/load-tenant.txt
cat /tmp/load-tenant.txt
grep -q '^status_200=' /tmp/load-tenant.txt
grep -q '^status_429=' /tmp/load-tenant.txt
"$REPO/scripts/load-test.sh" --host tenant2.test \
    --url "http://127.0.0.1/" \
    --count 6 --concurrency 2 --allow 200 >/tmp/load-tenant2.txt
cat /tmp/load-tenant2.txt
grep -q '^status_200=6$' /tmp/load-tenant2.txt
test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $PANEL_HOST" \
    https://127.0.0.1:8443/v1/health)" = "200"
wait_for "store site recovers after tenant burst" sh -c '
  test "$(curl -sS -H "Host: '$SITE_HOST'" http://127.0.0.1/)" = "db-ok"'
rm -f /home/store/sites/shop/load.txt
root_api GET /v1/metrics >/tmp/metrics-after-load.json
LOAD_API_AFTER="$(jq -r '.api.requests_total' /tmp/metrics-after-load.json)"
test "$LOAD_API_AFTER" -gt "$LOAD_API_BEFORE"
test "$(jq -r '.api.requests_total' /tmp/metrics-after-load.json)" -ge 90
jq -e '.capacity.usage_snapshots >= 2 and .api.failures_total >= 1' \
    /tmp/metrics-after-load.json >/dev/null

log "safe signed updates: dry-run, verification failures, live update and rollback"
UPDATE_TOOL=/usr/local/sbin/r3panel-update
UPDATE_TEST=/tmp/r3panel-update-test
rm -rf "$UPDATE_TEST"
mkdir -p "$UPDATE_TEST"
openssl genpkey -algorithm ED25519 -out "$UPDATE_TEST/test-key.pem"
openssl pkey -in "$UPDATE_TEST/test-key.pem" -pubout -out "$UPDATE_TEST/test-key.pub.pem"
chmod 0600 "$UPDATE_TEST/test-key.pem"
chmod 0644 "$UPDATE_TEST/test-key.pub.pem"
UPDATE_TEST_PUB="$UPDATE_TEST/test-key.pub.pem"
case "$(uname -m)" in
    x86_64) UPDATE_TARGET=x86_64-unknown-linux-musl ;;
    aarch64|arm64) UPDATE_TARGET=aarch64-unknown-linux-musl ;;
    *) echo "unsupported integration architecture $(uname -m)" >&2; exit 1 ;;
esac
UPDATE_TOP="r3panel-$UPDATE_TARGET"
UPDATE_PKG_NAME="$UPDATE_TOP.tar.gz"

update_build_package() {
    build_dir="$UPDATE_TEST/$1"
    build_mode=$2
    rm -rf "$build_dir"
    mkdir -p "$build_dir/$UPDATE_TOP/scripts" "$build_dir/$UPDATE_TOP/web"
    if [ "$build_mode" = "real" ]; then
        cp "$REPO/target/debug/r3panel" "$build_dir/$UPDATE_TOP/r3panel"
        cp "$REPO/target/debug/r3panel-helper" "$build_dir/$UPDATE_TOP/r3panel-helper"
    else
        if [ "$build_mode" = "fail" ]; then
            fake_version=9.9.9
        else
            fake_version=0.0.1
        fi
        cat > "$build_dir/$UPDATE_TOP/r3panel" <<FAKEBIN
#!/bin/sh
case "\$1" in
    version) echo "r3panel $fake_version" ;;
    serve) exit 1 ;;
    --config) echo '{"schema": 28}' ;;
    *) exit 0 ;;
esac
FAKEBIN
        cat > "$build_dir/$UPDATE_TOP/r3panel-helper" <<FAKEHELPER
#!/bin/sh
if [ "\$1" = "version" ]; then
    echo "r3panel-helper $fake_version"
fi
exit 0
FAKEHELPER
    fi
    chmod 0755 "$build_dir/$UPDATE_TOP/r3panel" "$build_dir/$UPDATE_TOP/r3panel-helper"
    cp -a "$REPO/web/dist/." "$build_dir/$UPDATE_TOP/web/"
    cp "$REPO/scripts/update.sh" "$REPO/scripts/install.sh" \
        "$REPO/scripts/uninstall.sh" "$REPO/scripts/acme-deploy.sh" \
        "$REPO/scripts/adminer-wrapper.php" "$REPO/scripts/release-key.pub.pem" \
        "$build_dir/$UPDATE_TOP/scripts/"
    (cd "$build_dir" && tar -czf "$UPDATE_PKG_NAME" "$UPDATE_TOP")
    (cd "$build_dir" && sha256sum "$UPDATE_PKG_NAME" > SHA256SUMS)
    openssl pkeyutl -sign -inkey "$UPDATE_TEST/test-key.pem" -rawin \
        -in "$build_dir/SHA256SUMS" -out "$build_dir/SHA256SUMS.sig"
}

update_unit_pid() {
    systemctl show "$1" -p MainPID --value
}

update_assert_health() {
    systemctl is-active --quiet r3panel.service
    curl -sS --unix-socket /run/r3panel/api.sock http://localhost/v1/health |
        grep -q '"ok":true'
}

update_traffic_start() {
    UPDATE_TRAFFIC_STOP=/tmp/update-traffic.stop
    UPDATE_TRAFFIC_FAIL=/tmp/update-traffic.fail
    UPDATE_TRAFFIC_OK=/tmp/update-traffic.ok
    rm -f "$UPDATE_TRAFFIC_STOP" "$UPDATE_TRAFFIC_FAIL" "$UPDATE_TRAFFIC_OK"
    : > "$UPDATE_TRAFFIC_FAIL"
    : > "$UPDATE_TRAFFIC_OK"
    (
        while [ ! -e "$UPDATE_TRAFFIC_STOP" ]; do
            body=$(curl -sS --max-time 5 -H "Host: $SITE_HOST" http://127.0.0.1/ 2>/dev/null) || body=fail
            if [ "$body" = "db-ok" ]; then
                echo ok >> "$UPDATE_TRAFFIC_OK"
            else
                echo "$body" >> "$UPDATE_TRAFFIC_FAIL"
            fi
            sleep 0.05
        done
    ) &
    UPDATE_TRAFFIC_PID=$!
}

update_traffic_stop() {
    : > "$UPDATE_TRAFFIC_STOP"
    wait "$UPDATE_TRAFFIC_PID" 2>/dev/null || true
    UPDATE_TRAFFIC_PID=
    if [ -s "$UPDATE_TRAFFIC_FAIL" ]; then
        echo "hosted traffic failed during update:" >&2
        cat "$UPDATE_TRAFFIC_FAIL" >&2
        exit 1
    fi
    [ -s "$UPDATE_TRAFFIC_OK" ] || {
        echo "hosted traffic probe made no requests" >&2
        exit 1
    }
    echo "hosted traffic probe passed: $(wc -l < "$UPDATE_TRAFFIC_OK") requests"
}

update_assert_hosted_unchanged() {
    [ "$(update_unit_pid nginx)" = "$UPDATE_NGINX_PID" ] || {
        echo "update restarted nginx" >&2
        exit 1
    }
    [ "$(update_unit_pid php8.2-fpm)" = "$UPDATE_PHP_PID" ] || {
        echo "update restarted php8.2-fpm" >&2
        exit 1
    }
    [ "$(update_unit_pid mariadb)" = "$UPDATE_MARIADB_PID" ] || {
        echo "update restarted mariadb" >&2
        exit 1
    }
    [ "$(update_unit_pid cron)" = "$UPDATE_CRON_PID" ] || {
        echo "update restarted cron" >&2
        exit 1
    }
    [ "$(update_unit_pid "$UPDATE_SSH_UNIT")" = "$UPDATE_SSH_PID" ] || {
        echo "update restarted sshd" >&2
        exit 1
    }
    [ "$(update_unit_pid r3panel-dufs@store.service)" = "$UPDATE_DUFS_PID" ] || {
        echo "update restarted Dufs" >&2
        exit 1
    }
    body=$(curl -sS -H "Host: $SITE_HOST" http://127.0.0.1/)
    [ "$body" = "db-ok" ] || {
        echo "hosted site broke during update: $body" >&2
        exit 1
    }
}

update_build_package success real
update_build_package downgrade downgrade
update_build_package fail fail

UPDATE_REAL_VERSION="$(/usr/local/bin/r3panel version | awk '{print $2}')"
UPDATE_NGINX_PID="$(update_unit_pid nginx)"
UPDATE_PHP_PID="$(update_unit_pid php8.2-fpm)"
UPDATE_MARIADB_PID="$(update_unit_pid mariadb)"
UPDATE_CRON_PID="$(update_unit_pid cron)"
UPDATE_SSH_UNIT=ssh
if systemctl list-unit-files sshd.service 2>/dev/null | grep -q '^sshd.service'; then
    UPDATE_SSH_UNIT=sshd
fi
UPDATE_SSH_PID="$(update_unit_pid "$UPDATE_SSH_UNIT")"
UPDATE_DUFS_PID="$(update_unit_pid r3panel-dufs@store.service)"
UPDATE_PANEL_PID="$(update_unit_pid r3panel.service)"
for update_pid in "$UPDATE_NGINX_PID" "$UPDATE_PHP_PID" "$UPDATE_MARIADB_PID" \
    "$UPDATE_CRON_PID" "$UPDATE_SSH_PID" "$UPDATE_DUFS_PID" "$UPDATE_PANEL_PID"; do
    test -n "$update_pid" && test "$update_pid" != 0
done

"$UPDATE_TOOL" --package "$UPDATE_TEST/success/$UPDATE_PKG_NAME" \
    --trusted-key "$UPDATE_TEST_PUB" --dry-run >/tmp/update-dry.log 2>&1
grep -q 'dry-run: no files, state or services changed' /tmp/update-dry.log
[ "$(update_unit_pid r3panel.service)" = "$UPDATE_PANEL_PID" ]
update_assert_hosted_unchanged

if ! "$UPDATE_TOOL" --check-latest >/tmp/update-check-latest.out 2>/tmp/update-check-latest.err; then
    cat /tmp/update-check-latest.err >&2 || true
    exit 1
fi
cat /tmp/update-check-latest.out
grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' /tmp/update-check-latest.out

cp -a "$UPDATE_TEST/success" "$UPDATE_TEST/tampered"
printf 'tampered' >> "$UPDATE_TEST/tampered/$UPDATE_PKG_NAME"
if "$UPDATE_TOOL" --package "$UPDATE_TEST/tampered/$UPDATE_PKG_NAME" \
    --trusted-key "$UPDATE_TEST_PUB" --dry-run >/tmp/update-tampered.log 2>&1; then
    echo "tampered update package was accepted" >&2
    exit 1
fi
grep -q 'SHA-256 mismatch' /tmp/update-tampered.log
[ "$(update_unit_pid r3panel.service)" = "$UPDATE_PANEL_PID" ]

cp -a "$UPDATE_TEST/success" "$UPDATE_TEST/badsig"
printf '# tampered\n' >> "$UPDATE_TEST/badsig/SHA256SUMS"
if "$UPDATE_TOOL" --package "$UPDATE_TEST/badsig/$UPDATE_PKG_NAME" \
    --trusted-key "$UPDATE_TEST_PUB" --dry-run >/tmp/update-badsig.log 2>&1; then
    echo "unsigned/tampered update checksum manifest was accepted" >&2
    exit 1
fi
grep -q 'signature verification failed' /tmp/update-badsig.log
[ "$(update_unit_pid r3panel.service)" = "$UPDATE_PANEL_PID" ]

if "$UPDATE_TOOL" --package "$UPDATE_TEST/downgrade/$UPDATE_PKG_NAME" \
    --trusted-key "$UPDATE_TEST_PUB" >/tmp/update-downgrade.log 2>&1; then
    echo "downgrade was accepted without --allow-downgrade" >&2
    exit 1
fi
grep -q 'refusing downgrade' /tmp/update-downgrade.log
[ "$(update_unit_pid r3panel.service)" = "$UPDATE_PANEL_PID" ]
update_assert_hosted_unchanged

UPDATE_BACKUPS_BEFORE="$(find /var/backups/r3panel/updates -mindepth 1 -maxdepth 1 -type d 2>/dev/null | wc -l)"
update_traffic_start
if ! "$UPDATE_TOOL" --package "$UPDATE_TEST/success/$UPDATE_PKG_NAME" \
    --trusted-key "$UPDATE_TEST_PUB" >/tmp/update-success.log 2>&1; then
    cat /tmp/update-success.log >&2 || true
    exit 1
fi
cat /tmp/update-success.log
grep -q "r3panel updated: $UPDATE_REAL_VERSION -> $UPDATE_REAL_VERSION" /tmp/update-success.log
grep -q 'hosted services were not restarted' /tmp/update-success.log
update_assert_health
update_assert_hosted_unchanged
[ "$(/usr/local/bin/r3panel version)" = "r3panel $UPDATE_REAL_VERSION" ]
root_api GET /v1/status >/tmp/update-status.json
jq -e '.schema_version == 28 and .users_total >= 2' /tmp/update-status.json >/dev/null
UPDATE_BACKUPS_AFTER="$(find /var/backups/r3panel/updates -mindepth 1 -maxdepth 1 -type d | wc -l)"
[ "$UPDATE_BACKUPS_AFTER" -eq "$((UPDATE_BACKUPS_BEFORE + 1))" ]
UPDATE_SUCCESS_BACKUP="$(find /var/backups/r3panel/updates -mindepth 1 -maxdepth 1 -type d | LC_ALL=C sort | tail -n 1)"
[ "$(stat -c %a "$UPDATE_SUCCESS_BACKUP")" = "700" ]
grep -q '^status=installed$' "$UPDATE_SUCCESS_BACKUP/meta"
grep -q '^schema_after=28$' "$UPDATE_SUCCESS_BACKUP/meta"
test -f "$UPDATE_SUCCESS_BACKUP/r3panel"
test -f "$UPDATE_SUCCESS_BACKUP/r3panel-helper"
test -f "$UPDATE_SUCCESS_BACKUP/r3panel-update"
test -f "$UPDATE_SUCCESS_BACKUP/web.tar.gz"
test -f "$UPDATE_SUCCESS_BACKUP/adminer-wrapper.php"
test -f "$UPDATE_SUCCESS_BACKUP/adminer.php"
test -f "$UPDATE_SUCCESS_BACKUP/adminer.js"
test -f "$UPDATE_SUCCESS_BACKUP/adminer.css"
test -f "$UPDATE_SUCCESS_BACKUP/dufs"
test -f "$UPDATE_SUCCESS_BACKUP/state/state.db"
grep -q '^file|/usr/local/sbin/r3panel-update$' /etc/r3panel/install-manifest
grep -q '^data_dir|/var/backups/r3panel$' /etc/r3panel/install-manifest
cmp -s "$REPO/scripts/adminer-wrapper.php" /usr/share/r3panel/index.php
grep -q 'at-adminer-header' /usr/share/r3panel/adminer.js
grep -q 'at-adminer-root' /usr/share/r3panel/adminer.css
test "$(stat -c '%U:%G %a' /usr/share/r3panel/adminer.js)" = "root:root 644"
grep -q '^file|/usr/share/r3panel/adminer.js$' /etc/r3panel/install-manifest
grep -q '^file|/usr/share/r3panel/adminer.css$' /etc/r3panel/install-manifest
grep -q '^file|/usr/share/r3panel/index.php$' /etc/r3panel/install-manifest
grep -q '^file|/usr/share/r3panel/adminer.php$' /etc/r3panel/install-manifest
grep -q '^file|/usr/bin/dufs$' /etc/r3panel/install-manifest
grep -q '^file|/usr/bin/dufs$' /etc/r3panel/install-manifest

if R3PANEL_UPDATE_HEALTH_TIMEOUT=3 "$UPDATE_TOOL" \
    --package "$UPDATE_TEST/fail/$UPDATE_PKG_NAME" \
    --trusted-key "$UPDATE_TEST_PUB" >/tmp/update-rollback.log 2>&1; then
    echo "failed update unexpectedly succeeded" >&2
    exit 1
fi
cat /tmp/update-rollback.log
grep -q 'rolling back to r3panel' /tmp/update-rollback.log
grep -q "rolled back to r3panel $UPDATE_REAL_VERSION" /tmp/update-rollback.log
update_assert_health
update_assert_hosted_unchanged
[ "$(/usr/local/bin/r3panel version)" = "r3panel $UPDATE_REAL_VERSION" ]
[ "$(find /var/backups/r3panel/updates -mindepth 1 -maxdepth 1 -type d | wc -l)" -eq "$((UPDATE_BACKUPS_AFTER + 1))" ]
UPDATE_FAILED_BACKUP="$(find /var/backups/r3panel/updates -mindepth 1 -maxdepth 1 -type d | LC_ALL=C sort | tail -n 1)"
grep -q '^to_version=9.9.9$' "$UPDATE_FAILED_BACKUP/meta"
grep -q '^status=prepared$' "$UPDATE_FAILED_BACKUP/meta"
test -f "$UPDATE_FAILED_BACKUP/state/state.db"
test -f "$UPDATE_FAILED_BACKUP/r3panel"

if ! "$UPDATE_TOOL" --rollback >/tmp/update-explicit-rollback.log 2>&1; then
    cat /tmp/update-explicit-rollback.log >&2 || true
    exit 1
fi
cat /tmp/update-explicit-rollback.log
grep -q "r3panel rolled back to $UPDATE_REAL_VERSION" /tmp/update-explicit-rollback.log
update_assert_health
update_assert_hosted_unchanged
[ "$(/usr/local/bin/r3panel version)" = "r3panel $UPDATE_REAL_VERSION" ]
update_traffic_stop

log "unprivileged CLI queues update job; root helper claims and records it"
cp -a "$UPDATE_TOOL" /tmp/r3panel-update.real
cat > "$UPDATE_TOOL" <<'MOCKUPDATE'
#!/bin/sh
set -eu
if [ "$1" = "--check-latest" ]; then
    echo "99.0.0"
    exit 0
fi
printf '%s\n' "$*" > /run/r3panel/helper-update-args
job=
while [ "$#" -gt 0 ]; do
    case "$1" in
        --helper-job) job=$2; shift 2 ;;
        --version) shift 2 ;;
        *) exit 2 ;;
    esac
done
/usr/local/bin/r3panel --config /etc/r3panel/r3panel.conf update progress "$job" verifying \
    --percent 22 --message "Mock updater verifying release" --json >/dev/null
/usr/local/bin/r3panel --config /etc/r3panel/r3panel.conf update status --json \
    > /run/r3panel/helper-update-status
grep -q '"status":"running"' /run/r3panel/helper-update-status
grep -q '"stage":"verifying"' /run/r3panel/helper-update-status
grep -q '"percent":22' /run/r3panel/helper-update-status
/usr/local/bin/r3panel --config /etc/r3panel/r3panel.conf update record "$job" completed \
    --stage completed --backup-dir /var/backups/r3panel/updates/mock --json >/dev/null
MOCKUPDATE
chmod 0755 "$UPDATE_TOOL"
runuser -u r3panel -- r3panel --config "$CONFIG" update 7.7.7 --json >/tmp/update-job.json
JOB_ID="$(jq -r .id /tmp/update-job.json)"
jq -e --arg id "$JOB_ID" '.id == ($id|tonumber) and .target_version == "7.7.7" and .status == "pending"' \
    /tmp/update-job.json >/dev/null
test -f /run/r3panel/queue/update.req
wait_for "helper update job completed" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf update status --json |
  jq -e '\''.status == "completed" and .stage == "completed" and .backup_dir == "/var/backups/r3panel/updates/mock" and .finished_at != null'\'' >/dev/null'
wait_for "helper idle after update job" sh -c '! systemctl is-active --quiet r3panel-helper.service'
grep -q -- "--helper-job $JOB_ID --version 7.7.7" /run/r3panel/helper-update-args
r3panel --config "$CONFIG" update status --json | jq -e '.status == "completed" and .target_version == "7.7.7" and .percent == 100' >/dev/null
r3panel --config "$CONFIG" update info --json | jq -e '
  .latest_job.percent == 100 and
  any(.logs[]; .message == "Mock updater verifying release")' >/dev/null
r3panel --config "$CONFIG" audit 50 --json | jq -e '
  any(.[]; .action == "update.request") and
  any(.[]; .action == "update.helper.start") and
  any(.[]; .action == "update.complete")' >/dev/null
test ! -e /run/r3panel/queue/update.req

log "root latest-version check runs through helper"
runuser -u r3panel -- r3panel --config "$CONFIG" update check --json >/tmp/update-check.json
jq -e '.status == "pending"' /tmp/update-check.json >/dev/null
test -f /run/r3panel/queue/update-check.req
wait_for "helper update check completed" sh -c '
  r3panel --config /etc/r3panel/r3panel.conf update info --json |
  jq -e '''.latest_version == "99.0.0" and .check.status == "completed" and .check.checked_at != null and .update_available == true''' >/dev/null'
wait_for "helper idle after update check" sh -c '! systemctl is-active --quiet r3panel-helper.service'
test ! -e /run/r3panel/queue/update-check.req
r3panel --config "$CONFIG" audit 50 --json | jq -e '
  any(.[]; .action == "update.check.request") and
  any(.[]; .action == "update.check.start") and
  any(.[]; .action == "update.check.complete")' >/dev/null
update_assert_health
update_assert_hosted_unchanged
[ "$(/usr/local/bin/r3panel version)" = "r3panel $UPDATE_REAL_VERSION" ]
cp -a /tmp/r3panel-update.real "$UPDATE_TOOL"
rm -f /tmp/r3panel-update.real /run/r3panel/helper-update-args /run/r3panel/helper-update-status
rm -rf "$UPDATE_TEST"

log "re-running the installer keeps live routing/TLS state and hosted traffic"
TENANTS_BEFORE="$(sha256sum /etc/nginx/r3panel/generated/tenants.map | awk '{print $1}')"
REWRITES_BEFORE="$(sha256sum /etc/nginx/r3panel/generated/rewrites.map | awk '{print $1}')"
TLS_BEFORE="$(sha256sum /etc/nginx/r3panel/generated/tls.conf | awk '{print $1}')"
grep -q "$SITE_HOST" /etc/nginx/r3panel/generated/tenants.map
grep -q 'listen 8444 ssl' /etc/nginx/r3panel/generated/tls.conf
UPDATE_NGINX_PID="$(update_unit_pid nginx)"
UPDATE_PHP_PID="$(update_unit_pid php8.2-fpm)"
UPDATE_MARIADB_PID="$(update_unit_pid mariadb)"
UPDATE_CRON_PID="$(update_unit_pid cron)"
UPDATE_SSH_PID="$(update_unit_pid "$UPDATE_SSH_UNIT")"
UPDATE_DUFS_PID="$(update_unit_pid r3panel-dufs@store.service)"
update_traffic_start
if ! "$REPO/scripts/install.sh" --no-packages --bin-dir "$REPO/target/debug" --tls-port 8444 \
    >/tmp/install-rerun.out 2>/tmp/install-rerun.err; then
    cat /tmp/install-rerun.out >&2 || true
    cat /tmp/install-rerun.err >&2 || true
    exit 1
fi
update_traffic_stop
[ "$(sha256sum /etc/nginx/r3panel/generated/tenants.map | awk '{print $1}')" = "$TENANTS_BEFORE" ] || {
    echo "installer re-run replaced live tenants.map" >&2
    exit 1
}
[ "$(sha256sum /etc/nginx/r3panel/generated/rewrites.map | awk '{print $1}')" = "$REWRITES_BEFORE" ] || {
    echo "installer re-run replaced live rewrites.map" >&2
    exit 1
}
[ "$(sha256sum /etc/nginx/r3panel/generated/tls.conf | awk '{print $1}')" = "$TLS_BEFORE" ] || {
    echo "installer re-run replaced live tls.conf" >&2
    exit 1
}
wait_for "panel healthy after installer re-run" update_assert_health
update_assert_hosted_unchanged

log "uninstall manifest wizard removes installed assets and optional data"
if ! "$REPO/scripts/uninstall.sh" --yes --purge-data --remove-hosting >/tmp/uninstall.log 2>&1; then
    cat /tmp/uninstall.log >&2 || true
    exit 1
fi
cat /tmp/uninstall.log
test ! -e /usr/local/bin/r3panel
test ! -e /usr/local/libexec/r3panel-helper
test ! -e /usr/local/sbin/r3panel-acme-deploy
test ! -e /etc/r3panel/r3panel.conf
test ! -e /etc/r3panel/install-manifest
test ! -e /etc/systemd/system/r3panel.service
test ! -e /etc/systemd/system/r3panel-user-store.slice
test ! -e "/etc/systemd/system/user-$SHOP_ID.slice.d/50-r3panel.conf"
test ! -e /etc/systemd/system/r3panel-dufs@store.service.d/50-r3panel.conf
test ! -e /etc/systemd/system/r3panel-files@store.service.d/50-r3panel.conf
test ! -d "/etc/systemd/system/user-$SHOP_ID.slice.d"
test ! -d /etc/systemd/system/r3panel-dufs@store.service.d
test ! -d /etc/systemd/system/r3panel-files@store.service.d
test ! -e /etc/cron.d/r3panel
test ! -e /etc/nginx/conf.d/r3panel.conf
test ! -e /usr/bin/dufs
test ! -e /usr/share/r3panel/adminer.php
test ! -e /usr/share/r3panel/adminer.css
test ! -e /usr/share/r3panel/adminer.js
test ! -e /usr/share/r3panel/index.php
test ! -e /usr/share/r3panel/web/index.html
test ! -e /usr/local/sbin/r3panel-update
test ! -e /etc/r3panel/release-key.pub.pem
test ! -e /var/backups/r3panel
test ! -e /home/store
test ! -e /var/lib/r3panel/state.db
! id r3panel >/dev/null 2>&1
! id store >/dev/null 2>&1
! id tenant2 >/dev/null 2>&1
test ! -e /home/tenant2
! systemctl is-active --quiet r3panel.service
test -L /etc/nginx/sites-enabled/default
nginx -t

log "integration checks passed"
