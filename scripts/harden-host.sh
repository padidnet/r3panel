#!/bin/sh
# Idempotent, conservative host hardening for r3panel hosts.
#
# Configures unattended security upgrades and fail2ban SSH protection. The
# script never edits nginx/PHP/MariaDB r3panel-generated files; use the
# patch/maintenance procedures in docs/operations.md for those.
#
# Usage: scripts/harden-host.sh [--dry-run] [--install-packages]
#                               [--no-fail2ban] [--no-unattended]
set -eu

DRY_RUN=0
INSTALL_PACKAGES=0
ENABLE_FAIL2BAN=1
ENABLE_UNATTENDED=1

usage() {
    cat <<'USAGE'
usage: scripts/harden-host.sh [options]

  --dry-run             print planned files/actions without writing anything
  --install-packages    apt-get install fail2ban unattended-upgrades when missing
  --no-fail2ban         skip fail2ban jail configuration
  --no-unattended       skip unattended-upgrades configuration
  --help, -h            show this help

The script is idempotent and safe to re-run. Restart/reload relevant services
after it completes (see docs/operations.md).
USAGE
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --dry-run) DRY_RUN=1 ;;
        --install-packages) INSTALL_PACKAGES=1 ;;
        --no-fail2ban) ENABLE_FAIL2BAN=0 ;;
        --no-unattended) ENABLE_UNATTENDED=0 ;;
        --help|-h) usage; exit 0 ;;
        *) usage >&2; echo "unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

[ "$(id -u)" -eq 0 ] || { echo "harden-host.sh must run as root" >&2; exit 1; }

say() { printf '%s\n' "$*"; }

write_root_file() {
    path=$1
    mode=$2
    if [ "$DRY_RUN" -eq 1 ]; then
        say "would write $path (mode $mode)"
        return 0
    fi
    dir=$(dirname "$path")
    mkdir -p "$dir"
    tmp="$path.tmp.$$"
    cat > "$tmp"
    chown root:root "$tmp"
    chmod "$mode" "$tmp"
    mv "$tmp" "$path"
    say "wrote $path"
}

if [ "$ENABLE_UNATTENDED" -eq 1 ]; then
    if [ "$INSTALL_PACKAGES" -eq 1 ] && command -v apt-get >/dev/null 2>&1; then
        missing=
        dpkg-query -W -f='${Status}' unattended-upgrades 2>/dev/null | grep -q 'install ok installed' || missing="$missing unattended-upgrades"
        if [ -n "$missing" ]; then
            if [ "$DRY_RUN" -eq 1 ]; then
                say "would apt-get install$missing"
            else
                DEBIAN_FRONTEND=noninteractive apt-get update
                # shellcheck disable=SC2086
                DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends $missing
            fi
        fi
    fi
    write_root_file /etc/apt/apt.conf.d/20auto-upgrades 0644 <<'EOF'
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
APT::Periodic::AutocleanInterval "7";
EOF
    write_root_file /etc/apt/apt.conf.d/60r3panel-unattended 0644 <<'EOF'
// Keep security updates enabled even when a host has custom periodic settings.
Unattended-Upgrade::Origins-Pattern {
    "origin=Debian,codename=${distro_codename},label=Debian-Security";
    "origin=Debian,codename=${distro_codename}-security,label=Debian-Security";
    "origin=Ubuntu,archive=${distro_codename}-security,label=Ubuntu";
    "origin=UbuntuESM,archive=${distro_codename}-infra-security,label=UbuntuESM";
};
Unattended-Upgrade::Remove-Unused-Kernel-Packages "true";
Unattended-Upgrade::Remove-Unused-Dependencies "true";
Unattended-Upgrade::Automatic-Reboot "false";
EOF
fi

if [ "$ENABLE_FAIL2BAN" -eq 1 ]; then
    if [ "$INSTALL_PACKAGES" -eq 1 ] && command -v apt-get >/dev/null 2>&1; then
        missing=
        dpkg-query -W -f='${Status}' fail2ban 2>/dev/null | grep -q 'install ok installed' || missing="$missing fail2ban"
        if [ -n "$missing" ]; then
            if [ "$DRY_RUN" -eq 1 ]; then
                say "would apt-get install$missing"
            else
                DEBIAN_FRONTEND=noninteractive apt-get update
                # shellcheck disable=SC2086
                DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends $missing
            fi
        fi
    fi
    write_root_file /etc/fail2ban/jail.d/r3panel.local 0644 <<'EOF'
# r3panel host baseline: SSH brute-force protection using the systemd journal.
# r3panel already rate-limits panel logins per username/IP and nginx limits
# request/connection rates per hosted hostname; add an edge/WAF if needed.
[DEFAULT]
bantime = 1h
findtime = 10m
maxretry = 5
backend = systemd

[sshd]
enabled = true
port = ssh
mode = normal
maxretry = 5
findtime = 10m
bantime = 1h

[recidive]
enabled = true
logpath = /var/log/fail2ban.log
banaction = iptables-allports
bantime = 1d
findtime = 1d
maxretry = 5
EOF
    write_root_file /etc/fail2ban/filter.d/r3panel-login.conf 0644 <<'EOF'
# Optional filter for nginx access logs that include the login URI + status.
# r3panel's own login throttle is the primary control; this filter is useful
# if you also copy the panel access log to a conventional combined format.
[Definition]
failregex = ^<HOST> .* "(?:GET|POST) /v1/auth/login(?:[? ][^"]*)?" (?:401|429) 
ignoreregex =
EOF
    say "enable with: systemctl enable --now fail2ban && fail2ban-client status sshd"
fi

if [ "$DRY_RUN" -eq 1 ]; then say "hardening files dry run complete"; else say "hardening files applied"; fi
