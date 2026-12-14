# Deployment

r3panel expects a Linux 5.6+ host (`openat2` for the helper's no-follow path
operations), systemd, nginx, php-fpm, MariaDB and filesystem project quotas.
Debian 12/13 are the reference platforms.

## 1. Host prerequisites

```sh
groupadd --system r3panel-web
useradd --system --no-create-home --home-dir /nonexistent \
    --shell /usr/sbin/nologin --gid r3panel-web r3panel
usermod -aG r3panel-web www-data        # the nginx worker
install -d -m 0750 /var/lib/r3panel
install -d -m 0751 /etc/r3panel
install -d -m 0711 /etc/r3panel/authorized_keys
install -d -m 0755 /etc/nginx/r3panel /etc/nginx/r3panel/generated
install -d -m 0755 /srv/r3panel
chown r3panel:r3panel-web /var/lib/r3panel
install -m 0644 deploy/nginx/empty.map /etc/nginx/r3panel/generated/tenants.map
install -m 0644 deploy/tmpfiles/r3panel.conf /etc/tmpfiles.d/r3panel.conf
systemd-tmpfiles --create /etc/tmpfiles.d/r3panel.conf
```

`/run/r3panel` and its `queue` are recreated by tmpfiles at boot; `r3panel init`
also creates them for a first run. `init` normalizes the modes of existing
state, runtime, queue and tenant-root directories as well; the tenant root must
still exist, and a wrong mode is only repaired if `r3panel` owns it. The
runtime root is `0751` so a tenant can traverse to its own cron wrapper, while
each per-tenant runtime directory is `0510`: owner-traversable, group-traversable
for nginx, and not writable by the tenant. `/etc/r3panel` is `0751` and
`/etc/r3panel/authorized_keys` is `0711` (root-owned, traverse-only) so sshd can
read the exact root-owned authorized-keys file without letting tenants list the
directory; `r3panel.conf` remains `0640` root:`r3panel-web`.

The cron unit invokes the wrapper through `/bin/sh` because `/run` is commonly
mounted `noexec`.

## 2. Binaries and configuration

```sh
install -m 0755 r3panel /usr/local/bin/r3panel
install -m 0755 r3panel-helper /usr/local/libexec/r3panel-helper
install -m 0644 deploy/systemd/r3panel-*.service deploy/systemd/r3panel-*.timer \
    deploy/systemd/r3panel-*.path deploy/systemd/r3panel-*.socket /etc/systemd/system/
install -m 0644 deploy/systemd/r3panel-cron.env /etc/r3panel/cron.env
install -m 0644 deploy/systemd/r3panel-files.env /etc/r3panel/files.env
install -d -m 0755 /usr/share/r3panel
install -m 0644 deploy/adminer/adminer.php /usr/share/r3panel/adminer.php
# Dufs is a separate static binary; see section 12.
systemctl daemon-reload
```

Create `/etc/r3panel/r3panel.conf` (mode `0640`, readable by the unprivileged
`r3panel` service account, for example root:r3panel-web):

```ini
state_dir       = /var/lib/r3panel
tenant_root     = /srv/r3panel
run_dir         = /run/r3panel
nginx_map       = /etc/nginx/r3panel/generated/tenants.map
id_base         = 30000

php_pool_dir    = /etc/php/{version}/fpm/pool.d
# optional; locks extension_dir for every pool if set (for example
# /usr/lib/php/20220829 on Debian 12)
php_extension_dir =
php_fpm_bin     = /usr/sbin/php-fpm{version}
php_fpm_service = php{version}-fpm
php_cli_bin     = /usr/bin/php{version}
nginx_bin       = /usr/sbin/nginx
nginx_service   = nginx
authorized_keys_dir = /etc/r3panel/authorized_keys
sshd_config     = /etc/ssh/r3panel.conf
sshd_bin        = /usr/sbin/sshd
sshd_service    = ssh
mysql_bin       = /usr/bin/mariadb
db_charset      = utf8mb4
db_collation    = utf8mb4_unicode_ci
retention_days  = 7
quota_backend   = ext4
verified_db     = /var/lib/r3panel-verified/verified.db
dns_txt_bin     = dig
domain_verify_interval = 300
domain_reverify_days = 30
domain_reverify_grace_hours = 24
```

Domain verification needs a DNS resolver client; install `bind9-dnsutils` (for
`dig`) or point `dns_txt_bin` at an equivalent command. The verified set is
stored in a root-only database outside the panel's state directory.

## 3. nginx

Include the generated map and the static site inside `http {}`:

```nginx
include /etc/nginx/r3panel/generated/*.map;
include /etc/nginx/r3panel/site.conf;
```

Copy `deploy/nginx/r3panel-site.conf` to `/etc/nginx/r3panel/site.conf`,
`deploy/nginx/r3panel-locations.conf` to
`/etc/nginx/r3panel/locations.conf`, and `deploy/nginx/empty.map` to
`/etc/nginx/r3panel/generated/tenants.map` (all root-owned, `0644`), so nginx
starts before the first reconcile. The site block includes the shared locations
file. Existing installations should install `locations.conf` and replace
`site.conf`; the previous self-contained site block keeps working until then.
TLS is optional and operator-managed.

The generated directory is root-owned. The panel cannot write routing policy;
only `r3panel-helper` regenerates the map from validated, derived targets.

## 4. Units

```sh
systemctl enable --now r3panel-queue.path
systemctl enable --now r3panel-helper.timer
systemctl enable --now r3panel.service
```

`r3panel-helper.service` is triggered by the path unit and the timer; it is not
enabled directly. `r3panel-cron@<id>.timer`, `r3panel-dufs@<id>.service` and
`r3panel-files@<id>.socket` instances are managed by the helper. Dufs is
always-on for every provisioned tenant; the proxy service
`r3panel-files@<id>.service` is socket-activated and exits after 30 idle seconds.

`r3panel.service` runs `r3panel serve`, the unix-socket JSON API. It runs as
`r3panel:r3panel-web`, is restricted to `AF_UNIX`, and has no TCP or outbound
network access. nginx is its only client. The unit and API are optional: the
CLI remains a complete break-glass interface.

## 5. First tenant

```sh
r3panel doctor
r3panel tenant add shop --php 8.2 --quota-mb 2048
r3panel domain add 30000 shop.example.com
```

Adding the tenant writes a queue request; systemd starts the helper, which
creates the user, tree, quota, database account, pool, timer, root-owned SSH
key file, sshd Match block, and always-on Dufs/socket units.

## 6. Domains: authorization and routing

Two DNS records do two different jobs:

| Record | Job | Checked by |
|---|---|---|
| `_r3panel.<host>` TXT `"r3panel-verify=<token>"` | authorizes the binding | the helper, once |
| `<host>` A `<zone-ip>` or CNAME `<zone-host>` | routes traffic to this server | DNS resolvers |

The TXT record proves ownership; the A/CNAME makes the site reachable. Pointing
DNS at the server is **not** an ownership proof: nginx selects a tenant from
the HTTP `Host` header, which any client can send.

### Order

```sh
r3panel domain add 30000 shop.example.com
# prints the token and the exact TXT record

# 1. create:  _r3panel.shop.example.com  TXT  "r3panel-verify=<token>"
# 2. verify:
r3panel domain verify shop.example.com
r3panel domain list

# 3. only then point routing DNS at the zone
```

Pointing A/CNAME first also works, but the host answers `421` until verification
succeeds. TXT first avoids that window.

### Examples

Subdomain (`CNAME` is fine):

```dns
shop.example.com.           CNAME  <zone-host>
_r3panel.shop.example.com.  TXT    "r3panel-verify=<token>"
```

Apex (`CNAME` is not allowed at the apex; use `A`/`ALIAS`):

```dns
example.com.                A      203.0.113.10
_r3panel.example.com.       TXT    "r3panel-verify=<token>"
```

### Wildcards

`*.example.com` is allowed only as the leftmost label. It is authorized by a TXT
record at the **base** domain:

```dns
_r3panel.example.com.  TXT  "r3panel-verify=<token>"
```

The wildcard matches subdomains (`a.example.com`), not the apex
(`example.com`) itself; add the apex separately if needed. An exact binding such
as `admin.example.com` takes precedence over a wildcard for the same name.
`*.com` and wildcards in any other position are refused.

### Internationalized names

Enter the Unicode name (`bücher.example`). The panel stores and serves its
A-label (`xn--bcher-kva.example`); the TXT record is at
`_r3panel.xn--bcher-kva.example`. Clients must send the A-label in `Host` and
SNI, which browsers do automatically.

### Status

`r3panel domain list` shows one of three states:

| Status | Meaning | Routing |
|---|---|---|
| `pending` | not verified (or re-validation revoked) | `421` |
| `verified` | proof is current | routed |
| `failing` | re-validation failed, inside the grace window | still routed; fix the TXT before grace expires |

`failing` is a display state in the panel database. Routing is always decided
from the root-owned proof store, so editing the status column cannot route or
de-route a host.

### Notes

- Use the exact token printed by `domain add`; one TXT record, no extra quotes
  in the value.
- Check propagation with `dig +short TXT _r3panel.<host>`.
- Wildcards and raw Unicode hostnames are not supported in v1; use punycode.
- Verified hosts are re-checked every `domain_reverify_days` (default 30). If
  the record stops matching, routing continues through
  `domain_reverify_grace_hours` (default 24) while the helper retries; only a
  sustained failure removes the host (it then answers `421`). A transient
  resolver failure does not take a working site offline.
- Only verified hosts enter the nginx map. The proof lives in
  `/var/lib/r3panel-verified/verified.db` (root, `0700`); the panel's
  `verify_status` column is advisory and cannot route a host.

## 7. TLS (optional, operator-managed)

r3panel does not issue, store or renew certificates. nginx terminates TLS with
files supplied by the operator or a companion ACME component. The map and
readiness files are unchanged, so routing and exact-over-wildcard precedence
are identical over HTTPS.

### Coverage

A certificate must cover every `Host` you serve. Wildcards cover exactly one
label:

| Certificate names | Covers | Does not cover |
|---|---|---|
| `example.com` | `example.com` | any subdomain |
| `*.example.com` | `a.example.com` | `example.com`, `a.b.example.com` |
| `*.example.com` + `example.com` (SAN) | apex and one level | `a.b.example.com` |
| `*.sub.example.com` | `a.sub.example.com` | `sub.example.com`, `example.com` |

Add each level as a SAN or issue a separate certificate. This is a TLS rule, not
an r3panel rule; the router will happily route a name the certificate does not
cover, and the browser will warn.

IDN names use A-labels (`xn--bcher-kva.example`) in certificate SANs and SNI.

### Issuance

Wildcard certificates require **DNS-01**; HTTP-01 cannot validate `*.example.com`.
Use a DNS plugin with certbot or a DNS provider with lego, and keep credentials
outside the tenant tree, for example:

```sh
# illustrative; use your provider's plugin
certbot certonly --dns-cloudflare -d '*.example.com' -d example.com
```

Store certificates and keys in a root-only directory (`0700` directory, `0600`
key). A renewal hook must run `nginx -t && systemctl reload nginx`; never reload
an untested configuration.

### nginx

Copy [`deploy/nginx/r3panel-site-tls.conf.example`](nginx/r3panel-site-tls.conf.example)
to `/etc/nginx/r3panel/site-tls.conf`, edit the certificate paths, and include it
from `http {}`:

```nginx
include /etc/nginx/r3panel/generated/*.map;
include /etc/nginx/r3panel/site.conf;
include /etc/nginx/r3panel/site-tls.conf;
```

The template includes `/etc/nginx/r3panel/locations.conf`, the same file used by
the HTTP site, so both transports share one set of location rules. Upgrading
the location behaviour means replacing that one file and reloading.

### Security notes

- A wildcard private key covers every unbound subdomain of its base. Treat it
  as a high-value secret: root-only, never inside `/srv/r3panel`, never in a
  tenant backup.
- One shared wildcard means one key for all tenants. Per-tenant keys require
  per-host certificates and server blocks, which the core does not manage.
- Prefer TLS 1.2/1.3, enable HSTS only after every served host is HTTPS, and
  keep the certificate's SAN list as narrow as the names you actually serve.
- HTTP on `:80` can stay for ACME HTTP-01 on non-wildcard names, or redirect to
  HTTPS once the certificate is installed.

## 8. Automation

`tenant` and `domain` commands accept `--json`:

```sh
r3panel init --json
r3panel doctor --json
r3panel tenant add shop --json
r3panel tenant list --json
r3panel domain add 30000 shop.example.com --json
r3panel domain list --json
r3panel user list --json
```

`init --json` includes a `directories` array describing the resulting panel
directories:

```json
"database_mode": "0600",
"directories": [
  {"name":"state_dir","path":"/var/lib/r3panel","mode":"0750",
   "created":false,"normalized":true}
]
```

`created` is true when `init` made the directory; `normalized` is true when it
changed the mode. The database file is normalized to `0600`. `doctor --json`
returns `{"config": …, "fix": true|false, "ok": true|false, "checks": [...]}`
with one entry per path, status `ok`, `missing`, `not_a_directory`,
`wrong_mode` or `error`, the schema for the database, `mode`/`expected_mode` in
octal, and `fixed`/`error` fields describing what `--fix` did. `doctor` exits
non-zero when `ok` is false (the report is still printed), in both human and
JSON modes.

`doctor --fix` repairs panel-owned state only: it creates a missing state
directory (`0750`), runtime directory (`0751`), queue (`0700`), and the SQLite
database at the current schema, and it restores those modes on directories that
already exist. It also restores `0755` on an existing tenant root and `0600` on
the database file. It does **not** create the tenant root — that is an
operator-provided mount point, and
silently creating it could hide an unmounted filesystem — and it never creates
or edits the nginx map or any other routing configuration. If the map is
missing, `--fix` still exits non-zero; install `deploy/nginx/empty.map` as
described in section 3.

Output is one JSON document per invocation; with `--json`, errors are emitted as
`{"error": "..."}` on stderr and the exit status is non-zero. The HTTP API in
section 9 is the primary automation interface; the CLI remains for break-glass
and bootstrap.

## 9. Operator API and panel users

Create the first root account. Passwords are read from stdin, never argv:

```sh
read -rsp 'password: ' PW
printf '%s\n' "$PW" | r3panel user add admin --role root
unset PW
r3panel user add alice
r3panel user grant alice 30000
printf '%s\n' "$NEW_PASSWORD" | r3panel user password alice
```

The first root user is the API bootstrap. A normal user sees only assigned
tenants. Tenant create, rename and delete are root-only through the API. Panel
accounts can be managed both by the `r3panel user` CLI as `r3panel` on the host
and by the root-only `/v1/users` endpoints.

Expose the API from a **dedicated panel host** that terminates TLS. Do not add
this location to the tenant site block:

```nginx
server {
    listen 443 ssl;
    server_name panel.example.com;
    # ssl_certificate ...; ssl_certificate_key ...;

    location /v1/ {
        include /etc/nginx/r3panel/api.conf;
    }
}
```

Install `deploy/nginx/r3panel-api.conf` as `/etc/nginx/r3panel/api.conf`. The
socket is `/run/r3panel/api.sock`, mode `0660`, owner `r3panel`, group
`r3panel-web`. If `run_dir` is not `/run/r3panel`, adjust the path. The API has
no TCP listener; keep it off tenant hosts.

```sh
curl -c cookies -H 'Content-Type: application/json' \
  -d '{"username":"admin","password":"…"}' \
  https://panel.example.com/v1/auth/login
# response: {"user":{...},"csrf":"…"}
```

Send the session cookie on every request and the CSRF token on mutations:

```sh
curl -b cookies \
  -H 'Content-Type: application/json' \
  -H 'X-CSRF-Token: …' \
  -H 'Idempotency-Key: create-shop-1' \
  -d '{"username":"shop","php":"8.2","quota_mb":2048}' \
  https://panel.example.com/v1/tenants
```

Endpoints:

| Method | Path | Notes |
|---|---|---|
| `GET` | `/v1/openapi.json` | OpenAPI 3.0 document; no authentication |
| `GET` | `/v1/metrics` | root; aggregate username/IP throttle counters (JSON) |
| `GET` | `/v1/metrics/prometheus` | Prometheus 0.0.4 gauges; aggregate-only, unauthenticated |
| `POST` | `/v1/auth/login` | body `{username,password}`; sets the `__Host-` cookie |
| `POST` | `/v1/auth/logout` | CSRF required |
| `GET` | `/v1/auth/me` | current user and CSRF token |
| `POST` | `/v1/auth/password` | `{current_password,new_password}`; keeps this session, revokes the rest |
| `GET` | `/v1/users` | root; list panel accounts |
| `POST` | `/v1/users` | root; `{username,password,role?}` |
| `GET` | `/v1/users/<username>` | root; account and tenant ids |
| `PATCH` | `/v1/users/<username>` | root; exactly one of `password`, `role`, `disabled` |
| `PUT` | `/v1/users/<username>/tenants/<id>` | root; assign tenant |
| `DELETE` | `/v1/users/<username>/tenants/<id>` | root; revoke tenant |
| `GET` | `/v1/tenants` | scoped to assignments |
| `POST` | `/v1/tenants` | root; `Idempotency-Key` required |
| `GET` | `/v1/tenants/<id>` | scoped |
| `PATCH` | `/v1/tenants/<id>` | root; `{username}` |
| `POST` | `/v1/tenants/<id>/actions` | `{action:"start"}` or `{action:"stop"}`; delete needs `confirm:true` (root) |
| `GET` | `/v1/tenants/<id>/keys` | scoped; list SSH public keys |
| `POST` | `/v1/tenants/<id>/keys` | scoped; `{name,public_key}` |
| `DELETE` | `/v1/tenants/<id>/keys/<key-id>` | scoped; remove an SSH key |
| `GET` | `/v1/domains` | scoped |
| `POST` | `/v1/domains` | body `{tenant_id,host}` |
| `GET` | `/v1/domains/<host>` | scoped |
| `POST` | `/v1/domains/<host>/verify` | queue verification |
| `DELETE` | `/v1/domains/<host>` | unbind |

`GET /v1/metrics` returns identity-free counters for the active window:

```json
{"window_seconds":900,
 "username":{"limit":10,"tracked":2,"blocked":1,"failures":11},
 "ip":{"limit":30,"tracked":4,"blocked":1,"failures":37}}
```

`GET /v1/metrics/prometheus` exports the same counters as Prometheus 0.0.4
gauges, with a `scope="username|ip"` label:

```text
r3panel_login_throttle_window_seconds 900
r3panel_login_throttle_limit{scope="username"} 10
r3panel_login_throttle_tracked{scope="username"} 2
r3panel_login_throttle_blocked{scope="username"} 1
r3panel_login_throttle_failures{scope="ip"} 37
```

It is unauthenticated because it exposes only aggregate counts; restrict it at
nginx with `allow`/`deny` or `auth_basic` if the panel host is not private.
Prometheus scrape example:

```yaml
scrape_configs:
  - job_name: r3panel
    scheme: https
    metrics_path: /v1/metrics/prometheus
    static_configs:
      - targets: ["panel.example.com"]
```

Errors are `{"code":"…","message":"…"}`. Login failures are throttled per
username (ten failures) and per source address (thirty failures) in
fifteen-minute windows stored in SQLite, so they survive restarts. IPv4 clients
are keyed per address and IPv6 clients by their /64 prefix. The source address
is nginx's `X-Real-IP`, set from `$remote_addr` in the supplied API include; if
the header is absent or not a valid IP, the API uses a shared `local` bucket.
Sessions use a 12-hour idle and
seven-day absolute limit, at most five per user. Self-service password change
re-checks the current password and keeps only the calling session; an
administrator password reset revokes all of that user's sessions. The cookie is
`__Host-r3panel; Secure; HttpOnly; SameSite=Strict`, so production access must
be HTTPS. Argon2id is used for passwords; session tokens are stored hashed.
Schema version 8 adds tenant SSH keys; any command migrates an
older database before use. The full OpenAPI document is served at
`GET /v1/openapi.json` and stored as [`openapi.json`](../openapi.json).

## 10. Adminer

Adminer is provided root-owned and served through the tenant's own PHP-FPM
pool, after the panel API authorizes the panel session and tenant assignment.

```sh
install -m 0644 deploy/nginx/r3panel-adminer.conf /etc/nginx/r3panel/adminer.conf
```

Inside the dedicated panel HTTPS server block, include the API, Adminer and
file routes:

```nginx
location /v1/ {
    include /etc/nginx/r3panel/api.conf;
}
include /etc/nginx/r3panel/adminer.conf;
include /etc/nginx/r3panel/files.conf;
```

Open `https://panel.example.com/adminer/<id>/` with:

- server: `localhost`
- username: `r3panel_<id>`
- database: `r3panel_<id>`
- password: blank

MariaDB authenticates the PHP-FPM worker by its tenant uid over
`unix_socket`; no database password is needed. Never include
`adminer.conf` in the tenant site block.

Adminer can load a custom `/usr/share/r3panel/adminer.css` beside
`adminer.php`; review the theme's license before installing it. The Adminer
`auth_request` endpoint accepts the panel session cookie or HTTP Basic panel
credentials (for clients that send them) and still enforces tenant assignment.

## 11. SFTP

Tenant files are accessed with OpenSSH `internal-sftp`; no `sshd_config` Match
blocks are maintained by hand. The helper writes `/etc/ssh/r3panel.conf`
(root-owned `0644`) after every change that affects tenants. Add one line near
the top of `/etc/ssh/sshd_config`, before any `Match` block:

```text
Include /etc/ssh/r3panel.conf
```

The main `sshd_config` must declare an SFTP subsystem (the Debian/Ubuntu
default `Subsystem sftp /usr/lib/openssh/sftp-server` is fine; the tenant Match
block's `ForceCommand internal-sftp` overrides the subsystem binary). If the
host has no `Subsystem sftp ...` line, add one such as `Subsystem sftp
internal-sftp` before the Match blocks. Do not add another `Subsystem sftp`
inside the generated include. Then validate and reload:

```sh
sshd -t
systemctl reload ssh
```

The generated include sets the global root-owned key location:

```text
AuthorizedKeysFile /etc/r3panel/authorized_keys/%u
```

and one concrete block per tenant:

```text
Match User r3panel_<id>
    ChrootDirectory /srv/r3panel
    ForceCommand internal-sftp -d /<id>
    ...
    AuthenticationMethods publickey
```

`/srv/r3panel` stays root-owned `0755` because OpenSSH requires a root-owned
chroot. Each tenant's `/srv/r3panel/<id>` tree stays tenant-owned `2750`; the
SFTP login starts inside that tree, and the full tree is visible to the tenant.
The helper writes each tenant's validated public keys to
`/etc/r3panel/authorized_keys/r3panel_<id>` (root-owned `0644`); tenant-owned
`.ssh/authorized_keys` is not consulted.

Manage keys through the panel:

```sh
r3panel tenant key list 30000
r3panel tenant key add 30000 laptop 'ssh-ed25519 AAAA... user@host'
r3panel tenant key remove 30000 1
```

or through the JSON API endpoints in section 9. Every key add/remove is
audited. Raw `rsync` over SSH is not supported with `ForceCommand internal-sftp`;
use `sftp`, `lftp mirror`, `rclone sync`, or a GUI SFTP client. The panel does
not run a shell for tenants.

`stopped` is a web/cron lifecycle state, not a file-access lock: SFTP keys and
Dufs keep working while a tenant is stopped. A future separate `suspended`
state can block file and database access without overloading `stop`.

## 12. Files: Dufs and WebDAV

Dufs gives each tenant a minimal web file manager and WebDAV endpoint. It runs
natively as the tenant uid/gid, so uploaded files are owned by the tenant and
the kernel enforces isolation. The full tenant tree
`/srv/r3panel/<id>` is served.

Install Dufs 0.47.0 as a root-owned binary (see
[`deploy/dufs/README.md`](dufs/README.md) for the pin and checksum), then:

```sh
install -m 0644 deploy/systemd/r3panel-dufs@.service /etc/systemd/system/
install -m 0644 deploy/systemd/r3panel-files@.socket \
    deploy/systemd/r3panel-files@.service /etc/systemd/system/
install -m 0644 deploy/systemd/r3panel-files.env /etc/r3panel/files.env
install -m 0644 deploy/nginx/r3panel-files.conf /etc/nginx/r3panel/files.conf
systemctl daemon-reload
nginx -t && systemctl reload nginx
```

Add the `files.conf` include to the dedicated panel HTTPS server (see section
10), never to a tenant site block. Each provisioned tenant gets two runtime
sockets under `/run/r3panel/<id>`:

- `files.sock` is root-owned, group `r3panel-web`, mode `0660`, created by
  `r3panel-files@<id>.socket`. nginx connects to it after `auth_request`.
- `dufs/dufs.sock` is in the tenant-private `0700` backend directory, owned by
  the tenant. `r3panel-files@<id>.service` (`systemd-socket-proxyd`) bridges
  the public socket to it when needed. Dufs itself does not support systemd's
  `LISTEN_FDS`.

The per-tenant Dufs unit is always-on from provisioning until deletion; stopping
a tenant leaves file access available, matching SFTP. Deletion stops and
disables the Dufs service, the proxy socket and the proxy service, then removes
the tenant's authorized-keys file and runtime directory.

Open:

```text
https://panel.example.com/files/<id>/
```

The browser uses the panel session cookie. WebDAV clients use the same panel
username and password with HTTP Basic auth against
`https://panel.example.com/files/<id>/`; nginx calls
`/v1/files/authorize`, which accepts either the cookie or Basic credentials and
checks tenant assignment (and login throttles). Credentials are stripped before
the request reaches Dufs. Dufs has no `--auth` rules of its own; nginx is the
only client-facing authorization layer.

The unit denies symlink escape (`--allow-symlink` is not enabled), enables
upload/delete/search/archive/hash, and hides Dufs chunk-upload temporary files.
The optional theme [dufs-strata](https://github.com/mcking-07/dufs-strata) is
MIT-licensed; install its built `index.html`/assets into a root-owned directory
such as `/usr/share/r3panel/dufs-assets` and set `R3PANEL_DUFS_ASSETS` in
`/etc/r3panel/files.env`, then restart the tenant Dufs instances. Review theme
licenses before installing them; Dufs serves every file in the assets directory
without authentication, so keep only theme files there.
