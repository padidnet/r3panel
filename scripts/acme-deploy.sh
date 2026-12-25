#!/bin/sh
# r3panel ACME deploy hook (for lego and compatible clients).
#
# Installs LEGO_HOOK_CERT_PATH / LEGO_HOOK_CERT_KEY_PATH into the panel TLS
# directory, validates the pair and nginx configuration, then reloads nginx
# gracefully. Rolls back to the previous pair if validation or reload fails.
set -eu

cert=${LEGO_HOOK_CERT_PATH:?LEGO_HOOK_CERT_PATH is required}
key=${LEGO_HOOK_CERT_KEY_PATH:?LEGO_HOOK_CERT_KEY_PATH is required}
tls_dir=/etc/r3panel/tls

[ "$(id -u)" -eq 0 ] || { echo "acme deploy: must run as root" >&2; exit 1; }
[ -d "$tls_dir" ] || { echo "acme deploy: $tls_dir is missing" >&2; exit 1; }
[ -f "$cert" ] && [ ! -L "$cert" ] || { echo "acme deploy: invalid certificate path $cert" >&2; exit 1; }
[ -f "$key" ] && [ ! -L "$key" ] || { echo "acme deploy: invalid key path $key" >&2; exit 1; }

openssl x509 -in "$cert" -checkend 0 -noout >/dev/null
openssl pkey -in "$key" -noout >/dev/null
cert_pub=$(openssl x509 -in "$cert" -pubkey -noout)
key_pub=$(openssl pkey -in "$key" -pubout)
[ "$cert_pub" = "$key_pub" ] || {
    echo "acme deploy: certificate and private key do not match" >&2
    exit 1
}

tmp=$(mktemp -d "$tls_dir/.acme.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
cp -p "$tls_dir/panel.crt" "$tmp/panel.crt.bak"
cp -p "$tls_dir/panel.key" "$tmp/panel.key.bak"
install -m 0644 -o root -g root "$cert" "$tmp/panel.crt"
install -m 0600 -o root -g root "$key" "$tmp/panel.key"
mv "$tmp/panel.crt" "$tls_dir/panel.crt"
mv "$tmp/panel.key" "$tls_dir/panel.key"

restore() {
    cp -p "$tmp/panel.crt.bak" "$tls_dir/panel.crt"
    cp -p "$tmp/panel.key.bak" "$tls_dir/panel.key"
}

if ! nginx_out=$(nginx -t 2>&1); then
    printf '%s\n' "$nginx_out" >&2
    restore
    echo "acme deploy: nginx -t failed; restored previous certificate" >&2
    exit 1
fi

if ! systemctl reload nginx; then
    echo "acme deploy: nginx reload failed; restoring previous certificate" >&2
    restore
    nginx -t >/dev/null 2>&1 || true
    systemctl reload nginx || true
    exit 1
fi

echo "acme deploy: installed certificate for ${LEGO_HOOK_CERT_DOMAINS:-unknown} and reloaded nginx"
