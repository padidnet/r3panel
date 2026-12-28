#!/bin/bash
# First unkernel boot (kw-init/sysv-rc): install the minimal package set and
# prepare Debian 13 to boot systemd as PID 1 from the persistent data disk.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive

echo "== boot1 identity =="
hostname
uname -a
cat /etc/os-release
echo "init=$(readlink -f /sbin/init) pid1=$(cat /proc/1/comm)"

echo "== install packages =="
# Do not start services under kw-init while installing; systemd will start the
# enabled units after the reboot.
printf '#!/bin/sh\nexit 101\n' >/usr/sbin/policy-rc.d
chmod 0755 /usr/sbin/policy-rc.d
rm -f /etc/apt/preferences.d/kw-init
apt-get update -qq
apt-get install -y -qq --no-install-recommends \
    nginx mariadb-server php8.4-fpm php8.4-cli php8.4-mysql \
    cron openssh-server acl curl ca-certificates openssl \
    systemd systemd-sysv dbus nftables bind9-dnsutils
rm -f /usr/sbin/policy-rc.d

echo "== versions =="
/usr/sbin/php-fpm8.4 -v | head -1
nginx -v 2>&1 | head -1
mariadb --version
systemctl --version | head -1
nft --version || true

echo "== systemd PID1 prep =="
# Make sure the image has a machine id and the kw layer + network + kwtty
# server are started by systemd instead of kw-init.
systemd-machine-id-setup >/dev/null 2>&1 || true
mkdir -p /etc/systemd/system/sysinit.target.wants /etc/systemd/system/multi-user.target.wants /etc/systemd/system/timers.target.wants

cat >/etc/systemd/system/kw-layer.service <<'UNIT'
[Unit]
Description=unkernel kw layer
DefaultDependencies=no
After=dev-root.device
Before=sysinit.target
[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/lib/kw/rc
[Install]
WantedBy=sysinit.target
UNIT

cat >/etc/systemd/system/kw-net.service <<'UNIT'
[Unit]
Description=unkernel guest network
After=kw-layer.service
Before=network.target
[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/lib/kw/net background
[Install]
WantedBy=multi-user.target
UNIT

cat >/etc/systemd/system/kwtty.service <<'UNIT'
[Unit]
Description=unkernel kwtty server
After=kw-layer.service
[Service]
Type=simple
ExecStart=/usr/bin/kwbox tty serve
Restart=always
RestartSec=1
[Install]
WantedBy=multi-user.target
UNIT

ln -sf ../kw-layer.service /etc/systemd/system/sysinit.target.wants/kw-layer.service
ln -sf ../kw-net.service /etc/systemd/system/multi-user.target.wants/kw-net.service
ln -sf ../kwtty.service /etc/systemd/system/multi-user.target.wants/kwtty.service
ln -sf /usr/lib/systemd/system/multi-user.target /etc/systemd/system/default.target

# Remove kw-init so the base initramfs executes /sbin/init (systemd).
rm -f /usr/local/sbin/kw-init
if [ ! -x /sbin/init ] || ! readlink -f /sbin/init | grep -q systemd; then
    ln -sfn /usr/lib/systemd/systemd /usr/sbin/init
fi
echo "new init=$(readlink -f /sbin/init)"
ls -l /sbin/init /usr/lib/systemd/systemd

sync
echo "== boot1 complete =="
