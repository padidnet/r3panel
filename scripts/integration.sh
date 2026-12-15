#!/bin/bash
# Real end-to-end integration test for r3panel.
# Runs on an ephemeral Debian/Ubuntu VM with nginx, php8.2-fpm, MariaDB,
# systemd, cron, sshd and root. Installs the deployed units/configuration
# from this repository and exercises CLI/API + helper + web + files + Adminer.
set -euo pipefail

if [ "$(id -u)" -ne 0 ]; then
    echo "integration.sh must run as root (use sudo)" >&2
    exit 1
fi

REPO="$(cd "$(dirname "$0")/.." && pwd)"
CONFIG=/etc/r3panel/r3panel.conf
PANEL_HOST=panel.test
SITE_HOST=shop.test
SHOP_PASSWORD='shop integration password 123'

log() { echo "== $*"; }
# Self-signed HTTPS is used because production cookies are Secure.
curl() { command curl -k "$@"; }
on_error() {
    echo "== integration failure diagnostics (line ${BASH_LINENO[0]:-?})" >&2
    journalctl -u r3panel-helper.service -n 120 --no-pager >&2 2>/dev/null || true
    systemctl --no-pager --full status r3panel-helper.service r3panel.service php8.2-fpm nginx >&2 2>/dev/null || true
    r3panel --config /etc/r3panel/r3panel.conf user list --json >&2 2>/dev/null || true
}
trap on_error ERR
wait_for() {
    local desc="$1"
    shift
    for _ in $(seq 1 120); do
        if "$@"; then return 0; fi
        sleep 1
    done
    echo "timed out waiting for $desc" >&2
    return 1
}

log "host setup"
groupadd -f --system r3panel-web
id r3panel >/dev/null 2>&1 || useradd --system --no-create-home --home-dir /nonexistent \
    --shell /usr/sbin/nologin --gid r3panel-web r3panel
usermod -aG r3panel-web www-data
install -d -m 0750 /var/lib/r3panel
chown r3panel:r3panel-web /var/lib/r3panel
install -d -m 0751 /etc/r3panel
install -d -m 0711 /etc/r3panel/authorized_keys
install -d -m 0755 /etc/nginx/r3panel /etc/nginx/r3panel/generated /usr/share/r3panel
install -d -m 0700 /var/lib/r3panel-verified
rm -f /etc/nginx/sites-enabled/default

log "install binaries and deployment assets"
install -d -m 0755 /usr/local/libexec
install -m 0755 "$REPO/target/debug/r3panel" /usr/local/bin/r3panel
install -m 0755 "$REPO/target/debug/r3panel-helper" /usr/local/libexec/r3panel-helper
install -m 0644 "$REPO/deploy/systemd/r3panel.service" "$REPO"/deploy/systemd/r3panel-*.service \
    "$REPO"/deploy/systemd/r3panel-*.timer "$REPO"/deploy/systemd/r3panel-*.path \
    "$REPO"/deploy/systemd/r3panel-*.socket /etc/systemd/system/
install -m 0644 "$REPO/deploy/systemd/r3panel-files.env" /etc/r3panel/files.env
install -m 0644 "$REPO/deploy/tmpfiles/r3panel.conf" /etc/tmpfiles.d/r3panel.conf
install -m 0644 "$REPO/deploy/nginx/empty.map" /etc/nginx/r3panel/generated/tenants.map
install -m 0644 "$REPO/deploy/nginx/r3panel-site.conf" /etc/nginx/r3panel/site.conf
install -m 0644 "$REPO/deploy/nginx/r3panel-locations.conf" /etc/nginx/r3panel/locations.conf
install -m 0644 "$REPO/deploy/nginx/r3panel-api.conf" /etc/nginx/r3panel/api.conf
install -m 0644 "$REPO/deploy/nginx/r3panel-adminer.conf" /etc/nginx/r3panel/adminer.conf
install -m 0644 "$REPO/deploy/nginx/r3panel-files.conf" /etc/nginx/r3panel/files.conf
install -m 0644 "$REPO/deploy/adminer/index.php" /usr/share/r3panel/index.php
"$REPO/deploy/adminer/fetch.sh" /usr/share/r3panel/adminer.php
"$REPO/deploy/dufs/fetch.sh" /usr/bin/dufs

MYSQL_BIN="$(command -v mariadb || command -v mysql)"
MYSQLDUMP_BIN="$(command -v mariadb-dump || command -v mysqldump)"
export MYSQL_BIN MYSQLDUMP_BIN
cat > "$CONFIG" <<CONF
state_dir       = /var/lib/r3panel
user_root       = /home
run_dir         = /run/r3panel
nginx_map       = /etc/nginx/r3panel/generated/tenants.map
id_base         = 30000
php_pool_dir    = /etc/php/{version}/fpm/pool.d
php_fpm_bin     = /usr/sbin/php-fpm{version}
php_fpm_service = php{version}-fpm
php_cli_bin     = /usr/bin/php{version}
nginx_bin       = /usr/sbin/nginx
nginx_service   = nginx
authorized_keys_dir = /etc/r3panel/authorized_keys
sshd_config     = /etc/ssh/r3panel-test.conf
sshd_bin        = /usr/sbin/sshd
sshd_service    = ssh
mysql_bin       = $MYSQL_BIN
mysqldump_bin   = $MYSQLDUMP_BIN
crontab_bin     = /usr/bin/crontab
cron_timeout_bin = /usr/bin/timeout
db_charset      = utf8mb4
db_collation    = utf8mb4_unicode_ci
retention_days  = 1
quota_backend   = none
verified_db     = /var/lib/r3panel-verified/verified.db
dns_txt_bin     = /usr/local/bin/r3panel-test-dig
domain_verify_interval = 0
domain_reverify_days = 30
domain_reverify_grace_hours = 24
CONF
chown root:r3panel-web "$CONFIG"
chmod 0640 "$CONFIG"

# Test-only DNS TXT responder: answers from the panel's domains table.
cat > /usr/local/bin/r3panel-test-dig <<'DIG'
#!/usr/bin/env python3
import sqlite3, sys
name = sys.argv[-1]
host = name[len('_r3panel.'):] if name.startswith('_r3panel.') else name
try:
    con = sqlite3.connect('/var/lib/r3panel/state.db')
    row = con.execute('SELECT verify_token FROM domains WHERE host = ?', (host,)).fetchone()
    if row:
        print('"r3panel-verify=%s"' % row[0])
except Exception:
    pass
DIG
chmod 0755 /usr/local/bin/r3panel-test-dig

# Include generated sshd Match include at the top and validate.
install -m 0644 /dev/null /etc/ssh/r3panel-test.conf
if ! grep -q '^Include /etc/ssh/r3panel-test.conf' /etc/ssh/sshd_config; then
    sed -i '1i Include /etc/ssh/r3panel-test.conf' /etc/ssh/sshd_config
fi

install -d -m 0700 /etc/nginx/r3panel-test-tls
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=panel.test \
    -keyout /etc/nginx/r3panel-test-tls/key.pem -out /etc/nginx/r3panel-test-tls/cert.pem >/dev/null 2>&1
chmod 0600 /etc/nginx/r3panel-test-tls/key.pem
cat > /etc/nginx/conf.d/r3panel.conf <<'NGINX'
include /etc/nginx/r3panel/generated/*.map;
include /etc/nginx/r3panel/site.conf;
server {
    listen 127.0.0.1:8443 ssl;
    server_name panel.test;
    ssl_certificate /etc/nginx/r3panel-test-tls/cert.pem;
    ssl_certificate_key /etc/nginx/r3panel-test-tls/key.pem;
    client_max_body_size 64m;
    location /v1/ {
        include /etc/nginx/r3panel/api.conf;
    }
    include /etc/nginx/r3panel/adminer.conf;
    include /etc/nginx/r3panel/files.conf;
}
NGINX

systemd-tmpfiles --create /etc/tmpfiles.d/r3panel.conf
# First-run init must be run as the unprivileged panel user so state.db is
# owned by it (the helper runs as root and can still access the database).
runuser -u r3panel -- r3panel --config "$CONFIG" init

log "enable/start base services"
systemctl daemon-reload
systemctl enable --now cron mariadb
systemctl enable --now php8.2-fpm
systemctl enable --now ssh
sshd -t
systemctl enable r3panel-helper-boot.service
systemctl enable --now r3panel.service
systemctl enable --now r3panel-queue.path
systemctl enable --now r3panel-helper.timer
nginx -t
systemctl enable nginx
systemctl restart nginx

wait_active() { systemctl is-active --quiet "$1"; }

log "bootstrap root user and create hosting user via CLI"
printf '%s\n' 'root integration password 123' | runuser -u r3panel -- \
    r3panel --config "$CONFIG" user add siteadmin --role root --json > /tmp/root.json
ROOT_ID="$(python3 -c 'import json; print(json.load(open("/tmp/root.json"))["id"])')"
printf '%s\n' "$SHOP_PASSWORD" | runuser -u r3panel -- \
    r3panel --config "$CONFIG" user add shop --php 8.2 --quota-mb 0 --json > /tmp/shop.json
SHOP_ID="$(python3 -c 'import json; print(json.load(open("/tmp/shop.json"))["id"])')"
SHOP_USER=shop
export SHOP_ID ROOT_ID
wait_for "users running" bash -c '
  r3panel --config /etc/r3panel/r3panel.conf user list --json |
  python3 -c "import json,sys; d=json.load(sys.stdin); assert all(u[\"state\"] == \"running\" for u in d if u[\"id\"] in (int(\"$ROOT_ID\"), int(\"$SHOP_ID\")))"'

log "API login and domain/database/cron setup"
curl -sS -D /tmp/login.headers -o /tmp/body.json -H "Host: $PANEL_HOST" -H 'Content-Type: application/json' \
    -d '{"username":"shop","password":"'"$SHOP_PASSWORD"'"}' \
    https://127.0.0.1:8443/v1/auth/login
COOKIE="$(grep -i '^set-cookie:' /tmp/login.headers | head -1 | sed 's/^[Ss]et-[Cc]ookie: //' | cut -d';' -f1 | tr -d '\r')"
CSRF="$(python3 -c 'import json; print(json.load(open("/tmp/body.json"))["csrf"])')"
test -n "$COOKIE"
api() {
    local method="$1" path="$2" data="${3:-}"
    if [ -n "$data" ]; then
        curl -sS -H "Host: $PANEL_HOST" -H "Cookie: $COOKIE" -H "X-CSRF-Token: $CSRF" \
            -H 'Content-Type: application/json' -X "$method" -d "$data" "https://127.0.0.1:8443$path"
    else
        curl -sS -H "Host: $PANEL_HOST" -H "Cookie: $COOKIE" -H "X-CSRF-Token: $CSRF" \
            -X "$method" "https://127.0.0.1:8443$path"
    fi
}

api POST "/v1/users/$SHOP_ID/domains" \
    '{"host":"'"$SITE_HOST"'","web_path":"sites/shop","php":"8.2"}' > /tmp/domain.json
api POST "/v1/users/$SHOP_ID/domains/$SITE_HOST/verify" >/tmp/verify.json
api POST "/v1/users/$SHOP_ID/databases" '{"name":"shopdb","password_user":true}' >/tmp/db.json
DB_ID="$(python3 -c 'import json; print(json.load(open("/tmp/db.json"))["id"])')"
api POST "/v1/users/$SHOP_ID/cron" \
    '{"schedule":"* * * * *","command":"echo cron-ok","timeout_seconds":5,"memory_mb":64}' >/tmp/cron.json
JOB_ID="$(python3 -c 'import json; print(json.load(open("/tmp/cron.json"))["id"])')"

wait_for "domain verified and routed" bash -c '
  r3panel --config /etc/r3panel/r3panel.conf domain list --json |
  python3 -c "import json,sys; d=json.load(sys.stdin); assert any(x[\"host\"] == \"'$SITE_HOST'\" and x[\"status\"] == \"verified\" for x in d)"'
wait_for "nginx map includes site" grep -q "$SITE_HOST" /etc/nginx/r3panel/generated/tenants.map
wait_for "database created by helper" bash -c "$MYSQL_BIN --protocol=socket -uroot -e 'USE shop_shopdb' >/dev/null 2>&1"
api GET "/v1/users/$SHOP_ID/databases/$DB_ID/password" >/tmp/db-password.json
DB_PASSWORD_USER="$(python3 -c 'import json; print(json.load(open("/tmp/db-password.json"))["username"])')"
DB_PASSWORD="$(python3 -c 'import json; print(json.load(open("/tmp/db-password.json"))["password"])')"
export DB_ID DB_PASSWORD_USER DB_PASSWORD
test "$DB_PASSWORD_USER" = "r3panel_db_shop_shopdb"
test "${#DB_PASSWORD}" = 64
wait_for "password database user created" bash -c '
  MYSQL_PWD="$DB_PASSWORD" "$MYSQL_BIN" --protocol=socket -u"$DB_PASSWORD_USER" \
    -e "USE shop_shopdb" >/dev/null 2>&1'
wait_for "crontab installed" bash -c "crontab -u $SHOP_USER -l 2>/dev/null | grep -q '/run/r3panel/$SHOP_USER/cron/$JOB_ID'"

CUSTOM_WEB="/home/$SHOP_USER/sites/shop"
test -d "$CUSTOM_WEB"
cat > "$CUSTOM_WEB/index.php" <<PHP
<?php
\$m = new mysqli('localhost', '$SHOP_USER', '', 'shop_shopdb');
echo \$m->connect_error ? 'db-fail:' . \$m->connect_error : 'db-ok';
PHP
chown "$SHOP_USER:$SHOP_USER" "$CUSTOM_WEB/index.php"
chmod 0644 "$CUSTOM_WEB/index.php"

log "database password rotation and backup metadata"
api POST "/v1/users/$SHOP_ID/databases/$DB_ID/rotate" '{}' >/tmp/db-rotate.json
DB_PASSWORD_2="$(python3 -c 'import json; print(json.load(open("/tmp/db-rotate.json"))["password"])')"
export DB_PASSWORD_2
test "$DB_PASSWORD_2" != "$DB_PASSWORD"
test "$(python3 -c 'import json; print(json.load(open("/tmp/db-rotate.json"))["version"])')" = "2"
wait_for "rotated password database user" bash -c '
  MYSQL_PWD="$DB_PASSWORD_2" "$MYSQL_BIN" --protocol=socket -u"$DB_PASSWORD_USER" \
    -e "SELECT 1" >/dev/null 2>&1'
if MYSQL_PWD="$DB_PASSWORD" "$MYSQL_BIN" --protocol=socket -u"$DB_PASSWORD_USER" \
    -e "SELECT 1" >/dev/null 2>&1; then
    echo "old database password still works after rotation" >&2
    exit 1
fi
api POST "/v1/users/$SHOP_ID/databases/$DB_ID/backups" \
    '{"label":"nightly","size_bytes":1234,"status":"verified"}' >/tmp/backup.json
BACKUP_ID="$(python3 -c 'import json; print(json.load(open("/tmp/backup.json"))["id"])')"
python3 -c 'import json; d=json.load(open("/tmp/backup.json")); assert d["label"] == "nightly" and d["status"] == "verified" and d["size_bytes"] == 1234'
api GET "/v1/users/$SHOP_ID/databases/$DB_ID/backups" >/tmp/backups.json
python3 -c 'import json; d=json.load(open("/tmp/backups.json")); assert len(d) == 1 and d[0]["label"] == "nightly"'
api DELETE "/v1/users/$SHOP_ID/databases/$DB_ID/backups/$BACKUP_ID" >/tmp/backup-remove.json
api GET "/v1/users/$SHOP_ID/databases/$DB_ID/backups" >/tmp/backups.json
python3 -c 'import json; d=json.load(open("/tmp/backups.json")); assert len(d) == 0'

log "nginx -> php8.2-fpm -> MariaDB unix_socket site request"
wait_for "site executes PHP and DB" bash -c '
  body=$(curl -sS -H "Host: '$SITE_HOST'" http://127.0.0.1/)
  test "$body" = "db-ok"'
echo "site response: $(curl -sS -H "Host: $SITE_HOST" http://127.0.0.1/)"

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
curl -sS -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" -o /tmp/files.html -w 'dufs UI %{http_code}\n' \
    "https://127.0.0.1:8443/files/$SHOP_USER/"

log "Adminer wrapper auto-login against MariaDB"
curl -sS -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" -c /tmp/adminer.cookies -b /tmp/adminer.cookies \
    -o /tmp/adminer.html -w 'adminer login page %{http_code}\n' \
    "https://127.0.0.1:8443/adminer/$SHOP_USER/"
grep -q "r3panel_adminer_autologin" /tmp/adminer.html
grep -q "value=\"$SHOP_USER\"" /tmp/adminer.html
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

log "per-job cron wrapper, limits and log file"
CRON_SCRIPT="/run/r3panel/$SHOP_USER/cron/$JOB_ID"
test -f "$CRON_SCRIPT"
grep -q 'ulimit -v 65536' "$CRON_SCRIPT"
grep -q 'timeout.*5' "$CRON_SCRIPT"
runuser -u "$SHOP_USER" -- /bin/sh "$CRON_SCRIPT"
LOG="/home/$SHOP_USER/logs/cron/$JOB_ID.log"
wait_for "cron log output" grep -q 'cron-ok' "$LOG"
grep -q 'start job' "$LOG"

log "boot convergence restores runtime dirs/ready before php-fpm/nginx"
systemctl stop nginx php8.2-fpm "r3panel-files@$SHOP_USER.socket" "r3panel-dufs@$SHOP_USER.service"
rm -rf "/run/r3panel/$SHOP_USER"
systemctl start r3panel-helper-boot.service
test -f "/run/r3panel/$SHOP_USER/ready"
systemctl start "r3panel-dufs@$SHOP_USER.service" "r3panel-files@$SHOP_USER.socket" php8.2-fpm nginx
wait_for "site works after boot convergence" bash -c '
  body=$(curl -sS -H "Host: '$SITE_HOST'" http://127.0.0.1/)
  test "$body" = "db-ok"'

log "stop keeps file/DB access and clears crontab"
api POST "/v1/users/$SHOP_ID/actions" '{"action":"stop"}' >/dev/null
wait_for "user stopped" bash -c '
  r3panel --config /etc/r3panel/r3panel.conf user list --json |
  python3 -c "import json,sys; d=json.load(sys.stdin); assert any(u[\"id\"] == int(\"$SHOP_ID\") and u[\"state\"] == \"stopped\" for u in d)"'
test "$(curl -sS -o /dev/null -w '%{http_code}' -H "Host: $SITE_HOST" http://127.0.0.1/)" = "503"
test "$(curl -sS -o /dev/null -w '%{http_code}' -u "shop:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" "https://127.0.0.1:8443/files/$SHOP_USER/")" = "200"
test -S "/run/r3panel/$SHOP_USER/files.sock"
if crontab -u "$SHOP_USER" -l 2>/dev/null | grep -q "$CRON_SCRIPT"; then
    echo "crontab still contains job after stop" >&2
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
ROOT_CSRF="$(python3 -c 'import json; print(json.load(open("/tmp/root-login.json"))["csrf"])')"
export ROOT_COOKIE ROOT_CSRF
curl -sS -H "Host: $PANEL_HOST" -H "Cookie: $ROOT_COOKIE" -H "X-CSRF-Token: $ROOT_CSRF" \
    -H 'Content-Type: application/json' -X POST \
    -d '{"new_username":"store","confirm":true}' \
    "https://127.0.0.1:8443/v1/users/$SHOP_ID/rename" >/tmp/rename.json
python3 -c 'import json; d=json.load(open("/tmp/rename.json")); assert d["status"] == "pending" and d["old_username"] == "shop" and d["new_username"] == "store", d'
wait_for "rename maintenance completed" bash -c '
  r3panel --config /etc/r3panel/r3panel.conf user rename-status '$SHOP_ID' --json |
  python3 -c "import json,sys; d=json.load(sys.stdin); assert d[\"status\"] == \"completed\" and d[\"stage\"] == \"completed\", d"'
RENAME_JSON="$(curl -sS -H "Host: $PANEL_HOST" -H "Cookie: $ROOT_COOKIE" \
    "https://127.0.0.1:8443/v1/users/$SHOP_ID/rename")"
BACKUP_DIR="$(python3 -c 'import json,sys; print(json.loads(sys.argv[1])["backup_dir"])' "$RENAME_JSON")"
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
python3 -c 'import json,sys; d=json.load(open("/tmp/db-password-renamed.json")); assert d["username"] == "r3panel_db_store_shopdb" and d["password"] == sys.argv[1], d' "$DB_PASSWORD_2"
wait_for "renamed files service active" systemctl is-active --quiet r3panel-dufs@store.service
wait_for "renamed files socket active" test -S /run/r3panel/store/files.sock
test "$(curl -sS -o /dev/null -w '%{http_code}' -u "store:$SHOP_PASSWORD" -H "Host: $PANEL_HOST" \
    "https://127.0.0.1:8443/files/store/")" = "200"
api POST "/v1/users/$SHOP_ID/actions" '{"action":"start"}' >/dev/null
wait_for "renamed user running" bash -c '
  r3panel --config /etc/r3panel/r3panel.conf user list --json |
  python3 -c "import json,sys; d=json.load(sys.stdin); assert any(u[\"id\"] == int(\"$SHOP_ID\") and u[\"username\"] == \"store\" and u[\"state\"] == \"running\" for u in d)"'
test -f /etc/php/8.2/fpm/pool.d/store.conf
test ! -e /etc/php/8.2/fpm/pool.d/shop.conf
RENAMED_WEB="/home/store/sites/shop"
sed -i -e "s/'shop'/'store'/g" -e "s/shop_shopdb/store_shopdb/g" "$RENAMED_WEB/index.php"
wait_for "renamed site serves PHP against renamed database" bash -c '
  body=$(curl -sS -H "Host: '$SITE_HOST'" http://127.0.0.1/)
  test "$body" = "db-ok"'

log "integration checks passed"
