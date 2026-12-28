#!/bin/bash
# Second demo-image boot (systemd): install r3panel from offline assets,
# configure quota/domain-demo settings, add the HTTP panel proxy for vsock
# fetch, seed admin + demo accounts, stop/clean and leave the merged root
# ready for the host to stream out with tar.
set -uo pipefail
export DEBIAN_FRONTEND=noninteractive
FAIL=0
fail_step() { echo "DEMO BUILD FAILED: $*"; FAIL=1; }

echo "== demo boot2 identity =="
cat /etc/os-release | head -3
echo "pid1=$(cat /proc/1/comm) cmdline=$(tr '\0' ' ' </proc/1/cmdline)"
timeout 60 systemctl is-system-running --wait || true
systemctl is-active kw-layer kw-net kwtty || true

# Ensure key services are up before installation.
for svc in kw-layer kw-net kwtty mariadb php8.4-fpm; do
    for i in $(seq 1 45); do
        systemctl is-active --quiet "$svc" && break
        sleep 1
    done
done

echo "== install r3panel from offline assets =="
if R3PANEL_OFFLINE_ASSETS=/mnt/assets/offline /mnt/assets/scripts/install.sh \
    --no-packages --bin-dir /mnt/assets/bin --web-dir /mnt/assets/web \
    >/tmp/install.out 2>/tmp/install.err; then
    echo "install.sh OK"
else
    rc=$?
    echo "install.sh FAILED rc=$rc"
    tail -80 /tmp/install.out || true
    tail -120 /tmp/install.err || true
    fail_step "install.sh"
fi

echo "== configure demo panel =="
CONFIG=/etc/r3panel/r3panel.conf
if [ -f "$CONFIG" ]; then
    sed -i \
        -e 's/^quota_backend.*/quota_backend = none/' \
        -e 's/^domain_verify_interval.*/domain_verify_interval = 0/' \
        -e 's/^domain_reverify_days.*/domain_reverify_days = 0/' \
        -e 's/^retention_days.*/retention_days = 1/' \
        "$CONFIG"
    grep -E '^(quota_backend|domain_verify_interval|domain_reverify_days|retention_days)' "$CONFIG"
else
    fail_step "missing $CONFIG"
fi

# Plain HTTP panel bridge on 8080 for the browser demo's vm.fetch() proxy.
cat >/etc/nginx/conf.d/r3panel-demo-http.conf <<'NGINX'
server {
    listen 8080 default_server;
    server_name _;
    access_log off;
    client_max_body_size 64m;
    location / {
        proxy_pass https://127.0.0.1:8443;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto https;
        proxy_ssl_verify off;
        proxy_ssl_server_name off;
        proxy_read_timeout 120s;
        proxy_buffering off;
    }
}
NGINX
nginx -t 2>&1 || fail_step "nginx -t after demo proxy"

# Tune MariaDB for the single-CPU browser VM: a smaller buffer pool starts
# much faster and doublewrite is unnecessary for the demo's ephemeral guest.
mkdir -p /etc/mysql/mariadb.conf.d
cat >/etc/mysql/mariadb.conf.d/99-browser-demo.cnf <<'CNF'
[mysqld]
innodb_buffer_pool_size = 32M
innodb_log_buffer_size = 4M
innodb_doublewrite = 0
skip-name-resolve
CNF

systemctl restart mariadb.service || fail_step "restart mariadb"
systemctl restart r3panel.service || fail_step "restart r3panel"
if systemctl cat r3panel-helper-boot.service >/dev/null 2>&1; then
    timeout 60 systemctl start r3panel-helper-boot.service || fail_step "helper-boot"
    echo "helper-boot result=$(systemctl show r3panel-helper-boot.service -p Result --value || true)"
fi

api_ok=0
for i in $(seq 1 45); do
    if curl -fsS --unix-socket /run/r3panel/api.sock http://localhost/v1/health >/tmp/health.json 2>/dev/null; then
        api_ok=1; break
    fi
    sleep 1
done
if [ "$api_ok" = 1 ]; then echo "api health $(cat /tmp/health.json)"; else fail_step "api health"; fi

echo "== seed package and accounts =="
if [ -x /usr/local/bin/r3panel ] && [ -f "$CONFIG" ]; then
    /usr/local/bin/r3panel --config "$CONFIG" package add starter \
        --quota-mb 2048 --quota-inodes 100000 --bandwidth-mb 50000 \
        --cpu-quota-percent 100 --memory-limit-mb 512 --io-weight 100 --max-processes 64 \
        --max-domains 2 --max-databases 2 --max-ssh-keys 2 --max-cron-jobs 2 \
        --default-php 8.4 --json >/tmp/package.json 2>/tmp/package.err \
        && cat /tmp/package.json || { cat /tmp/package.err; fail_step "package add"; }

    if printf 'DemoPassword12345!\n' | /usr/local/bin/r3panel --config "$CONFIG" user add siteadmin \
        --role root --display-name "Demo Admin" --email admin@demo.test --php 8.4 --json \
        >/tmp/admin.json 2>/tmp/admin.err; then
        cat /tmp/admin.json
    else
        cat /tmp/admin.err; fail_step "admin user add"
    fi

    if printf 'DemoPassword12345!\n' | /usr/local/bin/r3panel --config "$CONFIG" user add demo \
        --package starter --display-name "Demo User" --email demo@demo.test --json \
        >/tmp/demo.json 2>/tmp/demo.err; then
        cat /tmp/demo.json
    else
        cat /tmp/demo.err; fail_step "demo user add"
    fi
else
    fail_step "r3panel binary/config missing"
fi

echo "== run helper until accounts are running =="
if systemctl list-unit-files r3panel-helper.service >/dev/null 2>&1; then
    for i in $(seq 1 90); do
        # Prevent the path unit from racing the explicit helper start.
        systemctl stop r3panel-queue.path r3panel-helper.timer 2>/dev/null || true
        timeout 90 systemctl start r3panel-helper.service || true
        states=$(/usr/local/bin/r3panel --config "$CONFIG" user list --json 2>/dev/null || echo '[]')
        if printf '%s' "$states" | jq -e 'length == 2 and all(.[]; .state == "running")' >/dev/null 2>&1; then
            echo "users running"
            break
        fi
        if printf '%s' "$states" | jq -e 'any(.[]; .state == "error")' >/dev/null 2>&1; then
            echo "user entered error state"
            break
        fi
        sleep 1
    done
    states=$(/usr/local/bin/r3panel --config "$CONFIG" user list --json 2>/dev/null || echo '[]')
    echo "$states"
    if ! printf '%s' "$states" | jq -e 'length == 2 and all(.[]; .state == "running")' >/dev/null 2>&1; then
        timeout 30 journalctl -u r3panel-helper.service -n 100 --no-pager || true
        fail_step "helper reconcile user states"
    fi
    echo "helper result=$(systemctl show r3panel-helper.service -p Result --value || true)"
else
    fail_step "r3panel-helper.service missing"
fi

echo "== verify panel HTTP bridge and demo login =="
curl -fsS -H 'Host: panel.test' http://127.0.0.1:8080/v1/health || fail_step "panel health via 8080"
curl -sS -o /tmp/login.json -D /tmp/login.headers \
    -H 'Host: panel.test' -H 'Content-Type: application/json' \
    -d '{"username":"siteadmin","password":"DemoPassword12345!"}' \
    http://127.0.0.1:8080/v1/auth/login || fail_step "admin login"
head -1 /tmp/login.headers || true
head -c 300 /tmp/login.json || true; echo
curl -sS -H 'Host: panel.test' http://127.0.0.1:8080/ -o /tmp/panel.html || true
grep -q '<div id="root">' /tmp/panel.html || fail_step "panel WebUI via 8080"

if [ "$FAIL" != 0 ]; then
    exit 1
fi

echo "== stop services and clean image =="
systemctl stop r3panel-queue.path r3panel-helper.timer 2>/dev/null || true
systemctl stop r3panel-helper.service r3panel-helper-boot.service r3panel.service nginx php8.4-fpm mariadb cron ssh 2>/dev/null || true
systemctl mask systemd-modules-load.service apt-daily.timer apt-daily-upgrade.timer phpsessionclean.timer fstrim.timer systemd-tmpfiles-clean.timer >/dev/null 2>&1 || true
# The emulated kernel has no hvc0 device unit; don't wait 90s for it at boot.
ln -sf /dev/null /etc/systemd/system/serial-getty@hvc0.service
ln -sf /dev/null /etc/systemd/system/dev-hvc0.device
# No modprobe binary in the image; skip systemd's template modprobe attempts.
ln -sf /dev/null /etc/systemd/system/modprobe@.service
# The browser demo has no logins, desktop bus or inbound SSH: skip the units
# that only cost emulated boot time (logind, user-sessions, dbus, sshd).
for unit in ssh.service ssh.socket systemd-logind.service systemd-user-sessions.service dbus.service dbus.socket; do
    ln -sf /dev/null "/etc/systemd/system/$unit"
done

rm -rf /var/lib/apt/lists/* /var/cache/apt/archives/* /var/cache/apt/*.bin /var/cache/debconf/*.dat-old /var/log/journal/* /var/log/apt/* /var/log/nginx/* /var/log/alternatives.log /var/log/dpkg.log /tmp/* /root/.bash_history /home/user
rm -rf /usr/share/doc /usr/share/man /usr/share/info /var/cache/man 2>/dev/null || true
rm -rf /usr/share/locale /usr/share/i18n /usr/share/lintian /usr/share/bash-completion /usr/share/groff /usr/share/texinfo 2>/dev/null || true
du -sh /usr /usr/share /usr/lib /var /var/lib /var/cache /etc 2>/dev/null || true
mkdir -p /var/log/nginx /var/log/apt /var/log/journal /tmp

# Name the distro and mark a build-specific image id (the base initramfs
# uses them to keep persistent root changes on the attached data disk).
build_id=""
for arg in $(cat /proc/cmdline); do
    case "$arg" in
        r3panel.image=*) build_id=${arg#r3panel.image=} ;;
    esac
done
[ -n "$build_id" ] || build_id=$(date +%s)
printf 'r3panel\n' >/usr/lib/kw-distro
printf 'r3panel-demo-%s\n' "$build_id" >/usr/lib/kw-image
chmod 0644 /usr/lib/kw-distro /usr/lib/kw-image
echo "image id: $(cat /usr/lib/kw-image) distro: $(cat /usr/lib/kw-distro)"
sync
echo "== demo boot2 complete (ready for tar) =="
exit 0
