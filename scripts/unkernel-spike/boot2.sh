#!/bin/bash
# Second unkernel boot (systemd PID 1): install r3panel, seed one package and
# one user, run the real helper and report what works in the VM.
set -uo pipefail
export DEBIAN_FRONTEND=noninteractive
export GITHUB_TOKEN="${GITHUB_TOKEN:-}"
FAIL=0
step_fail() { echo "CHECK FAILED: $*"; FAIL=1; }

echo "== boot2 identity =="
hostname
cat /etc/os-release | head -4
echo "pid1=$(cat /proc/1/comm) cmdline=$(tr '\0' ' ' </proc/1/cmdline)"
timeout 90 systemctl is-system-running --wait || true
echo "-- failed units --"
systemctl --failed --no-pager || true
echo "-- core unit states --"
systemctl is-active kw-layer kw-net kwtty nginx mariadb php8.4-fpm || true

echo "== wait for network =="
for i in $(seq 1 60); do
    if ip -4 addr show eth0 2>/dev/null | grep -q 'inet '; then break; fi
    sleep 1
done
ip -4 addr show eth0 || true
cat /etc/resolv.conf || true
/usr/lib/kw/net wait || true
echo "-- github resolution/connectivity --"
for host in api.github.com github.com raw.githubusercontent.com; do
    printf '%s -> ' "$host"
    getent ahostsv4 "$host" | head -1 || true
done
for i in $(seq 1 15); do
    if curl -sS --max-time 10 -o /dev/null https://api.github.com/ 2>/dev/null; then break; fi
    echo "waiting for GitHub API connectivity ($i)"
    sleep 2
done

# Ensure services are up if their enablement did not take.
systemctl start kw-layer kw-net kwtty || true
for svc in nginx mariadb php8.4-fpm; do
    for i in $(seq 1 45); do
        systemctl is-active --quiet "$svc" && break
        sleep 1
    done
    echo "$svc active=$(systemctl is-active "$svc" || true)"
done

echo "== install r3panel (scripts/install.sh --no-packages) =="
chmod +x /mnt/assets/scripts/install.sh /mnt/assets/scripts/uninstall.sh 2>/dev/null || true
if /mnt/assets/scripts/install.sh --no-packages --bin-dir /mnt/assets/bin --web-dir /mnt/assets/web >/tmp/install.out 2>/tmp/install.err; then
    echo "install.sh OK"
else
    rc=$?
    echo "install.sh FAILED rc=$rc"
    step_fail "install.sh"
fi
echo "-- install.out (tail) --"
tail -40 /tmp/install.out || true
echo "-- install.err (tail) --"
tail -80 /tmp/install.err || true

echo "== configure demo settings (quota none, no domain verification/ACME) =="
if [ -f /etc/r3panel/r3panel.conf ]; then
    sed -i \
        -e 's/^quota_backend.*/quota_backend = none/' \
        -e 's/^domain_verify_interval.*/domain_verify_interval = 0/' \
        -e 's/^domain_reverify_days.*/domain_reverify_days = 0/' \
        /etc/r3panel/r3panel.conf
    grep -E '^(quota_backend|domain_verify_interval|domain_reverify_days)' /etc/r3panel/r3panel.conf
else
    step_fail "missing /etc/r3panel/r3panel.conf"
fi
systemctl restart r3panel.service || true
if systemctl cat r3panel-helper-boot.service >/dev/null 2>&1; then
    timeout 60 systemctl start r3panel-helper-boot.service || true
    echo "helper-boot active=$(systemctl is-active r3panel-helper-boot.service || true) result=$(systemctl show r3panel-helper-boot.service -p Result --value || true)"
    timeout 30 journalctl -u r3panel-helper-boot.service -n 20 --no-pager || true
fi

echo "== wait for API health =="
api_ok=0
for i in $(seq 1 30); do
    if curl -fsS --unix-socket /run/r3panel/api.sock http://localhost/v1/health >/tmp/health.json 2>/dev/null; then
        api_ok=1
        break
    fi
    sleep 1
done
if [ "$api_ok" = 1 ]; then
    cat /tmp/health.json; echo
else
    echo "API health failed"
    step_fail "api health"
fi

echo "== seed one package and one user =="
if [ -x /usr/local/bin/r3panel ] && [ -f /etc/r3panel/r3panel.conf ]; then
    /usr/local/bin/r3panel --config /etc/r3panel/r3panel.conf package add starter \
        --quota-mb 2048 --quota-inodes 100000 --bandwidth-mb 50000 \
        --cpu-quota-percent 100 --memory-limit-mb 512 --io-weight 100 --max-processes 64 \
        --max-domains 2 --max-databases 2 --max-ssh-keys 2 --max-cron-jobs 2 \
        --default-php 8.4 --json >/tmp/package.json 2>/tmp/package.err \
        && cat /tmp/package.json || { echo "package add failed"; cat /tmp/package.err; step_fail "package add"; }
    if printf 'DemoPassword12345!\n' | /usr/local/bin/r3panel --config /etc/r3panel/r3panel.conf user add demo \
        --package starter --display-name "Demo User" --email demo@example.test --json \
        >/tmp/user.json 2>/tmp/user.err; then
        cat /tmp/user.json; echo
    else
        echo "user add failed"; cat /tmp/user.err; step_fail "user add"
    fi
else
    step_fail "r3panel binary/config missing"
fi

echo "== run helper reconcile =="
if systemctl list-unit-files r3panel-helper.service >/dev/null 2>&1; then
    timeout 120 systemctl start r3panel-helper.service || echo "helper start rc=$?"
    echo "helper service active=$(systemctl is-active r3panel-helper.service || true)"
    for i in $(seq 1 60); do
        if [ ! -e /run/r3panel/queue ] || ! ls /run/r3panel/queue/*.req >/dev/null 2>&1; then break; fi
        sleep 1
    done
    echo "-- helper state --"
    systemctl show r3panel-helper.service -p ExecMainCode -p ExecMainStatus -p Result --no-pager || true
    echo "-- r3panel-helper journal (last 80) --"
    timeout 30 journalctl -u r3panel-helper.service -n 80 --no-pager || true
else
    step_fail "r3panel-helper.service missing"
fi

echo "== report =="
if [ -x /usr/local/bin/r3panel ]; then
    echo "-- doctor --"
    /usr/local/bin/r3panel --config /etc/r3panel/r3panel.conf doctor --json || true
    echo
    echo "-- package list --"
    /usr/local/bin/r3panel --config /etc/r3panel/r3panel.conf package list --json || true
    echo
    echo "-- user list --"
    /usr/local/bin/r3panel --config /etc/r3panel/r3panel.conf user list --json || true
    echo
    echo "-- status --"
    /usr/local/bin/r3panel --config /etc/r3panel/r3panel.conf status --json || true
    echo
fi

echo "-- services --"
for svc in nginx mariadb php8.4-fpm r3panel r3panel-helper-boot kwtty; do
    printf '%s=%s\n' "$svc" "$(systemctl is-active "$svc" 2>/dev/null || true)"
done
echo "-- nginx -t --"
nginx -t 2>&1 || true
echo "-- panel nginx WebUI/health --"
curl -k -sS -D /tmp/panel.headers -o /tmp/panel.html -H 'Host: panel.test' https://127.0.0.1:8443/ || true
head -15 /tmp/panel.headers || true
head -c 200 /tmp/panel.html || true; echo
curl -k -sS -H 'Host: panel.test' https://127.0.0.1:8443/v1/health || true; echo
echo "-- API login as demo --"
curl -sS -D /tmp/login.headers -o /tmp/login.json -H 'Content-Type: application/json' \
    -d '{"username":"demo","password":"DemoPassword12345!"}' \
    --unix-socket /run/r3panel/api.sock http://localhost/v1/auth/login || true
head -10 /tmp/login.headers || true
head -c 400 /tmp/login.json || true; echo

echo "-- helpers/dirs --"
ls -ld /home/demo /home/demo/sites /home/demo/logs 2>/dev/null || true
ls -l /etc/php/8.4/fpm/pool.d/ 2>/dev/null || true
ls -l /run/php/ 2>/dev/null || true
ls -ld /etc/systemd/system/user-*.slice.d 2>/dev/null || true
cat /etc/systemd/system/user-*.slice.d/*.conf 2>/dev/null || true
uid=$(id -u demo 2>/dev/null || true)
if [ -n "$uid" ]; then
    if [ -f "/etc/systemd/system/user-${uid}.slice.d/50-r3panel.conf" ]; then
        echo "slice drop-in present for user-${uid}.slice"
    else
        echo "slice drop-in MISSING for user-${uid}.slice"
        step_fail "slice drop-in missing"
    fi
fi
echo "-- mariadb demo account --"
mariadb -N -e "SELECT User,Host FROM mysql.user WHERE User='demo';" 2>&1 || true
echo "-- user slice status --"
uid=$(id -u demo 2>/dev/null || true)
if [ -n "$uid" ]; then
    systemctl show "user-${uid}.slice" -p LoadState -p ActiveState -p CPUQuotaPerSecUSec -p MemoryMax -p TasksMax -p IOWeight 2>&1 || true
fi
echo "-- acme/verification units --"
systemctl list-timers --all --no-pager 2>/dev/null | head -20 || true

echo "== boot2 complete FAIL=$FAIL =="
exit "$FAIL"
