# Deployment

For patch cadence, host hardening, fail2ban/WAF, backup/restore drills,
monitoring/on-call and cPanel migration procedures see `docs/operations.md`.

r3panel expects a Linux 5.6+ host (`openat2` for the helper's no-follow path
operations), systemd, nginx, php-fpm, MariaDB, the standard `cron` daemon and
filesystem project quotas. Debian 12/13 are the reference platforms.

## 1. Install with scripts/install.sh

`scripts/install.sh` is a POSIX root installer that replaces the old file-by-file
deployment layout. It embeds the systemd units, nginx configuration, tmpfiles rules,
`files.env`, `r3panel.conf` template, Adminer wrapper and Adminer theme, so a
release archive only needs the `r3panel` and `r3panel-helper` binaries:

```sh
sudo ./scripts/install.sh
```

It installs the required apt packages on Debian/Ubuntu (nginx, MariaDB, cron,
OpenSSH, curl/wget/tar/unzip/openssl, dig, `acl`, and every available PHP
version in `R3PANEL_PHP_VERSIONS` (default `8.2 8.3 8.4 8.5`) with FPM, CLI,
MySQL and the production extension baseline `bcmath curl exif fileinfo gd
imagick intl mbstring mysqli opcache pdo-mysql pdo-sqlite redis soap sockets
xml zip`), creates the `r3panel` system user plus `r3panel-web`, `r3panel-sftp`
and `r3panel-ssh` groups, installs both binaries, embeds all
configuration/units, and resolves the latest upstream releases at install time
from GitHub Releases, verifying each downloaded asset against the SHA-256
digest published in the release metadata. When `GITHUB_TOKEN` is exported the
installer/updater authenticate their GitHub API requests to avoid anonymous
rate limits; without it they use the public API. The installer writes hardened
`/etc/php/<ver>/fpm/conf.d/99-r3panel.ini` (`expose_php = Off`, disabled
exec/shell functions) for every detected PHP version and pre-creates
`/run/php`, `/run/netns` and `/etc/r3panel/php`:

| Asset | Version | Integrity |
|---|---|---|
| Adminer | latest release | GitHub release asset SHA-256 digest |
| Dufs x86_64/aarch64 | latest release | GitHub release asset SHA-256 digest |

The downloaded binaries/files are installed root-owned (`/usr/bin/dufs`,
`/usr/share/r3panel/adminer.php`, `/usr/share/r3panel/index.php`,
`/usr/share/r3panel/adminer.js`, `/usr/share/r3panel/adminer.css`);
the static WebUI is installed from `--web-dir`, a local `web/dist` build, or the
packaged `web/` directory to `/usr/share/r3panel/web`. The upstream Adminer and
Dufs files are not vendored in this repository. The Adminer theme is an
isolated public SolidJS project, `padidnet/adminer-r3panel-theme`; its CI
typechecks/builds/validates `adminer.js` + `adminer.css` and publishes rebuilt
root artifacts on `main`, which r3panel downloads server-side and installs
root-owned (`0644`).

Options:

```
--bin-dir DIR      where r3panel and r3panel-helper live (default: script dir,
                   then target/release, then target/debug)
--web-dir DIR      built static WebUI directory (default: web/ next to scripts,
                   then web/dist in a source checkout)
--no-packages      skip apt-get installation when the host stack is already present
--cert FILE --key FILE  install an operator TLS certificate/key instead of
                   generating a self-signed one
```

The installer serves the panel HTTPS endpoint on **:8443** by default
(`/etc/nginx/conf.d/r3panel.conf`, self-signed certificate in
`/etc/r3panel/tls/` unless `--cert/--key` are supplied). It also installs the
hosted-site HTTP block on `:80`, disables the stock nginx default site, creates
the generated-map placeholder, adds `Include /etc/ssh/r3panel.conf` near the top
of `/etc/ssh/sshd_config` after `sshd -t`, runs `r3panel init` as the `r3panel`
user, and enables/starts the services. On an existing installation it first
stops the panel units so a queued helper or timer cannot race the upgrade,
validates `nginx -T` to confirm the active nginx layout includes
`/etc/nginx/conf.d/r3panel.conf` (failing with a clear message on custom
layouts), reloads nginx, and starts `r3panel-helper.service` to converge
sshd/map/bandwidth state.

The installed `r3panel.conf` (mode `0640`, root:`r3panel-web`) uses detected
paths and installed PHP versions:

```ini
state_dir       = /var/lib/r3panel
user_root       = /home
run_dir         = /run/r3panel
nginx_map       = /etc/nginx/r3panel/generated/tenants.map
systemd_unit_dir = /etc/systemd/system
id_base         = 30000
php_pool_dir    = /etc/php/{version}/fpm/pool.d
php_extension_dir =
php_fpm_bin     = /usr/sbin/php-fpm{version}
php_fpm_service = php{version}-fpm
php_cli_bin     = /usr/bin/php{version}
php_shell_exec  = false
composer_bin    = /usr/bin/composer
php_versions    = <detected installed versions>
nginx_bin       = /usr/sbin/nginx
nginx_service   = nginx
authorized_keys_dir = /etc/r3panel/ssh/authorized_keys
sshd_config     = /etc/ssh/r3panel.conf
sshd_bin        = /usr/sbin/sshd
sshd_service    = ssh
mysql_bin       = /usr/bin/mariadb
mysqldump_bin   = /usr/bin/mariadb-dump
crontab_bin     = /usr/bin/crontab
cron_timeout_bin = /usr/bin/timeout
cron_include    = /etc/cron.d/r3panel
systemd_run_bin = /usr/bin/systemd-run
chpasswd_bin    = /usr/sbin/chpasswd
ssh_password_auth = true
db_charset      = utf8mb4
db_collation    = utf8mb4_unicode_ci
retention_days  = 7
log_max_mb      = 10
log_retention_days = 14
quota_backend   = auto
verified_db     = /var/lib/r3panel-verified/verified.db
backup_work_dir = /var/backups/r3panel/work
app_log_dir     = /var/log/r3panel/apps
backup_schedule_hours = 0
backup_offsite_dir =
backup_offsite_keep = 14
dns_txt_bin     = dig
domain_verify_interval = 300
domain_reverify_days = 30
domain_reverify_grace_hours = 24
acme_enabled    = false
acme_email      =
acme_lego_bin   = /usr/local/bin/lego
acme_server     = https://acme-v02.api.letsencrypt.org/directory
acme_state_dir  = /var/lib/r3panel-acme
acme_www_dir    = /var/lib/r3panel-acme-www
tls_domains_dir = /etc/r3panel/tls/domains
nginx_tls_conf  = /etc/nginx/r3panel/generated/tls.conf
tls_port        = 443
acme_renew_days = 30
openssl_bin     = openssl
nginx_bandwidth_log = /var/log/nginx/r3panel-bandwidth.log
bandwidth_policy = notify
bandwidth_warn_percent = 80
bandwidth_retention_months = 12
brand_title     = r3panel
brand_description = rock-style control panel
brand_logo      =
```

You can edit `/etc/r3panel/r3panel.conf` after installation (for example to set
`quota_backend`, `php_extension_dir`, `php_versions`, or a different `dig`
binary) and reload/restart the affected services. Root-configurable
`brand_title`, `brand_description` and `brand_logo` control the WebUI header and
login brand; `brand_logo` defaults to the embedded r3panel SVG data URI when
empty (the operator view keeps that hexagon mark and the user view uses a
distinct blue database-stack mark/favicon) and otherwise accepts a single URL-encoded
`data:image/...` URI or panel-root `/...` path that overrides both role marks
(restart `r3panel.service` after changes). Reinstalling
or upgrading
merges every recognized key from the existing `/etc/r3panel/r3panel.conf` into
the new template, drops unknown/legacy keys such as `tenant_root`, and writes a
`0600` backup of the previous file to
`/etc/r3panel/r3panel.conf.pre-upgrade` (recorded in the install manifest). New
template keys get their defaults; host-specific values such as
`quota_backend = none` are retained without manual re-application. nginx assets
and systemd units are still replaced by the installer. For routine updates of
an existing control-plane installation use `r3panel update <version>` (section
18); it queues an unprivileged job for the root helper and its signed worker
keeps config, nginx, units and hosted services untouched and creates its own
root-only backup. Use `scripts/install.sh` from a new release package only for
the first install or when nginx/systemd unit/layout changes are part of the
release.

## 2. Uninstall with manifest and wizard

`scripts/install.sh` records every path, directory, system user/group, package it newly
installed and edit it made in root-owned `/etc/r3panel/install-manifest`
(mode `0600`). Run:

```sh
sudo ./scripts/uninstall.sh
```

The wizard stops/disables all r3panel services (including per-user Dufs/files
instances), removes only manifest-tracked files and empty directories, restores
the stock nginx default site, removes the sshd include, removes installer-created
system user/group, and asks separately before:

- removing panel state, encrypted secrets, rename backups, update backups and
  verified DNS data (`--purge-data` for an explicit non-interactive choice),
- removing hosted OS users, `/home/<username>` directories and MariaDB databases
  (`--remove-hosting`),
- purging packages that `scripts/install.sh` recorded as newly installed
  (`--purge-packages`). Shared packages are **never** removed without this
  explicit flag or a separate confirmation prompt.

`--yes` skips only the initial base confirmation; the destructive optional
prompts still default to No. No OS reinstall is required to uninstall because the
manifest knows exactly what the installer created.

## 3. Layout and security modes

`/run/r3panel` and its `queue` are recreated by tmpfiles at boot; `r3panel init`
also creates them for a first run. `init` normalizes the modes of existing
state, runtime, queue and user-root directories; the user root must exist, and
a wrong mode is only repaired if `r3panel` owns it. `/home` (the user root) is
`0711` `root:root` so nginx/sshd can traverse known paths without listing host
users. The runtime root is `0751` so a user can traverse to its runtime
sockets, while each per-user runtime directory is `0510`: owner-traversable,
group-traversable for nginx, and not writable by the user. `/etc/r3panel` is
`0751`, `/etc/r3panel/ssh` is `0711`, and `/etc/r3panel/ssh/authorized_keys` is
`0711` (root-owned, traverse-only) so sshd can read the exact root-owned
authorized-keys file without letting users list the directory;
`r3panel.conf` remains `0640` root:`r3panel-web`. Non-web accounts keep a
private `0700` home; accounts with a PHP/static domain get `0711` so nginx can
traverse to their web roots while `readdir` remains blocked. Web subtrees are
setgid `2750` owned `<user>:r3panel-web` so uploaded files are readable by
nginx; per-user PHP isolated config dirs are created under `/etc/r3panel/php`.

The cron wrapper is invoked through `/bin/sh` because `/run` is commonly
mounted `noexec`.

## 4. nginx and units

The installer writes:

- `/etc/nginx/conf.d/r3panel.conf`: declares host-keyed zones
  (`limit_conn_zone $host` 10 MiB and `limit_req_zone $host` 20 r/s) and
  includes the generated map and static site block, plus the dedicated panel
  HTTPS server on `:8443` with API, Adminer and files routes. Both site and
  panel servers write the JSON `/var/log/nginx/r3panel-bandwidth.log` using
  `log_format r3panel_bandwidth`. Hosted requests inherit from
  `locations.conf`: 32 concurrent connections per host, 20 r/s with burst 40
  (no delay), `client_header_timeout 15s`, `client_body_timeout 20s`,
  `send_timeout 30s`, `keepalive_timeout 15s`, with excess connections
  returning 503 and excess requests returning 429. The panel server uses the
  same timeouts, and `/v1/` keeps the 64 KiB request-body cap.
- `/etc/nginx/r3panel/site.conf`, `locations.conf`, `api.conf`, `adminer.conf`,
  `files.conf`, and the initial `generated/tenants.map`. The generated map is
  data-only (`map` directives) and carries the verified host table
  (`$r3panel_known`, `$r3panel_kind`, `$r3panel_root`, `$r3panel_socket`,
  `$r3panel_proxy`, `$r3panel_spa`, `$r3panel_php_value`,
  `$r3panel_ready`, `$r3panel_bw_limit`, `$r3panel_rate`), per-username Adminer
  sockets and the sub-path route maps (`$r3panel_route`,
  `$r3panel_route_suffix`, `$r3panel_route_kind`, `$r3panel_route_proxy`,
  `$r3panel_route_root`). `locations.conf` dispatches `php` FastCGI, `static`
  direct files, `app` reverse proxy and route overrides in priority order;
  `$r3panel_rate` applies `limit_rate` and app proxies support WebSocket
  upgrade headers. `site.conf` also serves the ACME HTTP-01 webroot at
  `/.well-known/acme-challenge/` before host-map routing.
- systemd units in `/etc/systemd/system/`: `r3panel.service`,
  `r3panel-helper.service`, `r3panel-helper-boot.service`,
  `r3panel-helper.timer`, `r3panel-queue.path`, `r3panel-dufs@.service`,
  `r3panel-files@.service`, `r3panel-files@.socket`, plus helper-generated
  root-owned drop-ins `user-<uid>.slice.d/50-r3panel.conf` and per-user
  `r3panel-dufs@<username>.service.d/50-r3panel.conf` /
  `r3panel-files@<username>.service.d/50-r3panel.conf`.

`r3panel-helper-boot.service` runs `r3panel-helper boot` before php-fpm and nginx
at boot; it recreates `/run/r3panel/<username>` directories, the Dufs backend dir,
each running user's `ready` file and any stored bandwidth over-limit marker, and
restores per-user network namespaces before app/isolated-PHP units start,
without reprovisioning databases/pools. Long-running apps are enabled as
per-app transient-persistent systemd units (`r3panel-app-<username>-<app>`)
running directly (no shell) inside the user slice and netns; isolated PHP uses
`r3panel-php-<username>-<ver>.service` with a private FPM master. The helper
sandbox permits netns/veth/nftables/loopback setup and sysctl writes (and
tolerates host kernels that deny namespace creation with warnings rather than
bricking provisioning) and writes `/etc/mysql/mariadb.conf.d/90-r3panel-netns.cnf`
so MariaDB is reachable at the per-user veth host address through the namespace
DNAT rule. The
path unit and timer trigger `r3panel-helper.service` (`reconcile`); it is not
enabled directly. Its sandbox allows writes to `/etc/cron.d` and
`/var/spool/cron/crontabs` (legacy crontab cleanup) in addition to `/home`,
`/run` and the panel state directories. `r3panel-dufs@<username>.service` and
`r3panel-files@<username>.socket` instances are managed by the helper. They
are enabled for users whose effective `webdav_enabled` gate is true (default);
disabling the gate stops/disables both units and `/v1/files/authorize` denies
requests. The proxy service `r3panel-files@<username>.service` is
socket-activated and exits after 30 idle seconds. Cron jobs are dispatched from `/etc/cron.d/r3panel` into transient
systemd units inside each user's standard slice.

`r3panel.service` runs `r3panel serve`, the unix-socket JSON API. It runs as
`r3panel:r3panel-web`, is restricted to `AF_UNIX`, and has no TCP or outbound
network access. nginx is its only client. The unit and API are optional: the
CLI remains a complete break-glass interface.

## 5. First user

```sh
r3panel doctor
r3panel user add shop --php 8.2 --quota-mb 2048   # prompts for the password
r3panel domain add shop shop.example.com --web-path public_html
r3panel database add shop shopdb
r3panel cron add shop '*/5 * * * *' 'php /home/shop/public_html/cron.php'
```

`user add` and `user password` prompt twice with echo disabled on a terminal
(`New password:` / `Retype new password:`). For automation, pipe one password
line on stdin (`printf '%s\n' "$PW" | r3panel user add shop ...`); passwords
are never accepted in argv. User-targeting commands accept either a username
or the numeric id.

New usernames are checked against the OS/service reserved-name list before any
password prompt; `root`, `admin`, daemons and `r3panel_*` are rejected, so
create an administrator with an ordinary login and `--role root` (for example
`r3panel user add siteadmin --role root`). The default password policy requires
at least 12 characters. `user add --allow-weak-password` (API
`"allow_weak_password": true`) is an explicit unsafe override that bypasses
only that minimum for legacy/import accounts; it is recorded in the audit
detail, while empty passwords, control characters/newlines and passwords over
1024 bytes remain rejected. `user password` and self-service password changes
keep the 12-character minimum.

Adding the user writes a queue request; systemd starts the helper, which
creates the Unix user, home, quota, MariaDB `unix_socket` account (no default
database), the shared or isolated PHP configuration, per-user netns/veth/nft
rules, root-owned SSH key file, static sshd group membership/shell/lock state,
enabled feature-gated units including Dufs/files when `webdav_enabled`. Each user starts
with zero databases; create custom-named databases with `r3panel database add
<user> <name>`.

## 6. Domains: authorization and routing

Two DNS records do two different jobs:

| Record | Job | Checked by |
|---|---|---|
| `_r3panel.<host>` TXT `"r3panel-verify=<token>"` | authorizes the binding | the helper, once |
| `<host>` A `<zone-ip>` or CNAME `<zone-host>` | routes traffic to this server | DNS resolvers |

The TXT record proves ownership; the A/CNAME makes the site reachable. Pointing
DNS at the server is **not** an ownership proof: nginx selects a user from
the HTTP `Host` header, which any client can send.

### Order

```sh
r3panel domain add shop shop.example.com --web-path public_html
# prints the token and the exact TXT record

# 1. create:  _r3panel.shop.example.com  TXT  "r3panel-verify=<token>"
# 2. verify:
r3panel domain verify shop.example.com
r3panel domain list

# 3. only then point routing DNS at the zone
```

Pointing A/CNAME first also works, but the host answers `421` until verification
succeeds. TXT first avoids that window. The optional `--web-path` is relative to
`/home/<username>` (default `public_html`); the helper creates that path
safely with anchored no-follow operations, nginx serves it for the domain, and
`disable_symlinks on` rejects symlink escapes. Each domain also carries a PHP
version (`--php <configured-version>`, defaulting to the user's version); the helper keeps
one FPM pool/socket per PHP version used by the user's domains. Change a
domain with `r3panel domain update <user> <host> [--web-path PATH] [--php V]`.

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

### Targets and sub-path routes

A domain target is one of:

- `php` (default): `web_path` is the document root under the user's home and
  requests are served through the user's `<username>` pool for the domain's PHP
  version. Per-domain `php_settings_json` (whitelist: `memory_limit`,
  `max_execution_time`, `max_input_time`, `max_input_vars`,
  `max_input_nesting_level`, `max_file_uploads`, `upload_max_filesize`,
  `post_max_size`, `output_buffering`, `zlib.output_compression`,
  `default_charset`, `display_errors`, `date.timezone`, `session.gc_maxlifetime`,
  `session.cookie_secure`, `session.cookie_httponly`,
  `session.cookie_samesite`, `session.use_strict_mode`) is passed as
  `PHP_VALUE` through nginx; `php_extensions_json` accepts IDs from the
  approved baseline catalogue (in shared mode only extensions already enabled
  globally are accepted; isolated mode renders them into the user's private
  `PHP_INI_SCAN_DIR`).
- `static`: nginx serves `web_path` directly. `--spa` / `spa_fallback` serves
  `index.html` for unmatched paths.
- `app`: reverse-proxies to an app's port (or an explicit `target_port`) at the
  user's netns veth address. The original request path and query string are
  preserved for the app (including WebSocket upgrades).

Optional sub-path routes attach an app or static directory to a verified
domain without changing its main target:

```sh
r3panel domain route add shop shop.example.com /api/ --app bot
r3panel domain route add shop shop.example.com /assets/ --static --web-path public_html/assets
r3panel domain route list shop shop.example.com
r3panel domain route delete shop shop.example.com <route-id>
```

Routes are stored in `domain_path_routes` and only appear in the map while
their parent domain is verified/routed and feature gates allow the target.
Longest `path_prefix` wins; route matching takes precedence over the main
domain target (including PHP files). Static route requests strip the prefix and
serve the remainder from `<home>/<route web_path>/` (the helper creates that
directory with web permissions); app routes proxy to the app port/path and
preserve the prefix so `/api/x` reaches the app as `/api/x`. API/CLI/TUI/WebUI
manage the same rows, and the generated map is validated root-side by
`map::render_checked` before nginx reload.

## 7. TLS

### Per-domain automatic TLS

Domains support `tls_mode=off|on|redirect` (`r3panel domain add/update <user> <host> --tls-mode on|redirect`, or API `tls_mode`). When enabled, the panel records `tls_status=pending` and queues the user; the root helper performs HTTP-01 issuance/renewal using an operator-installed `lego` binary and updates bounded status/expiry/error metadata. The panel remains network-isolated.

Configuration keys (shown in the installed template):

```ini
acme_enabled    = false
acme_email      = admin@example.com
acme_lego_bin   = /usr/local/bin/lego
acme_server     = https://acme-v02.api.letsencrypt.org/directory
acme_state_dir  = /var/lib/r3panel-acme
acme_www_dir    = /var/lib/r3panel-acme-www
tls_domains_dir = /etc/r3panel/tls/domains
nginx_tls_conf  = /etc/nginx/r3panel/generated/tls.conf
tls_port        = 443
acme_renew_days = 30
openssl_bin     = openssl
```

Install `lego` root-owned at `/usr/local/bin/lego` (or update `acme_lego_bin`), set `acme_enabled = true` and a valid `acme_email`, then rerun `scripts/install.sh` or ensure the installed nginx config includes `generated/tls.conf`, `generated/tenants.map` carries `$r3panel_https_redirect`, and `locations.conf` has the redirect checks (the installer updates these files). Point the domain's DNS at this host and verify it before enabling TLS; HTTP-01 requires port 80 to reach nginx and wildcard/dns-01 is not supported yet. The helper issues a certificate when verified and either pending or within `acme_renew_days` of expiry, retries failed attempts hourly, installs `cert.pem`/`key.pem` under `/etc/r3panel/tls/domains/<sha256(host)>/`, regenerates `/etc/nginx/r3panel/generated/tls.conf` (default server rejects unknown SNI; `tls_port`, default 443 / installer `--tls-port`, selects the listener port for all per-domain HTTPS server blocks), and reloads nginx. `tls_mode=redirect` adds HTTP→HTTPS 301 redirects only while a certificate is active; ACME challenges stay reachable over HTTP. Certificate files are never placed in user homes; ACME state files stay root-only on disk.

**Domain onboarding flow and DNS TXT + ACME + port 80:** After login, a customer opens Domains → Add domain and follows the three-step wizard: (1) choose APEX (`example.com`) or subdomain (`shop.example.com`) plus PHP/static/app target and web directory, (2) create the binding and publish the ownership TXT record shown with copy buttons (`_r3panel.<host>` = `r3panel-verify=<token>`), then press Verify while the panel/helper checks `dns_txt_bin` (`dig +short TXT`); (3) choose Off, automatic Let's Encrypt via `lego` HTTP-01 (`tls_mode=on|redirect`; requires `acme_enabled=true`, `acme_email`, root-owned `lego`, and public port 80 reaching nginx's `/.well-known/acme-challenge/` webroot), or upload a custom certificate. For DNS routing, create an `A`/`AAAA` record for the APEX (`@`) or subdomain label pointing at the hosting server (or a CNAME for subdomains) only after the TXT proof is verified; the root helper re-validates TXT records on `domain_reverify_days` and routes only verified names. Plain HTTP ACME challenges are served before host routing from `/var/lib/r3panel-acme-www`; do not run `lego` standalone because it would steal port 80 from nginx. The installer wires `generated/tls.conf`, `generated/tenants.map` HTTPS redirects, and the `lego` binary check; `scripts/acme-deploy.sh` is for the panel's own IP certificate and is separate from per-domain `lego` issuance (the helper invokes `lego run --server ... --domains <host> --http --http.webroot ... --path ... --force-cert-domains` with fixed argv).

**Custom certificates (schema v28):** `PUT /v1/users/{user_id}/domains/{host}/tls/custom` with `{"cert_pem":"-----BEGIN CERTIFICATE-----...","key_pem":"-----BEGIN PRIVATE KEY-----..."}` (or CLI `r3panel domain tls-custom <user> <host> --cert-file PATH --key-file PATH`, TUI action, or the WebUI wizard/edit dialog) validates PEM shape in control, seals the bundle with `secrets.key` using AAD `r3panel-domain-tls:<host>`, marks `tls_source=custom` and `tls_mode=on` if it was off, and queues the helper. The helper decrypts in root context, validates with OpenSSL (`x509 -checkend 0`, `-checkhost <host>`, `pkey`, public-key match, expiry), atomically installs root-only `cert.pem`/`key.pem` under `/etc/r3panel/tls/domains/<sha256(host)>/`, updates `tls_status`/`tls_expires_at`/`tls_error`, and reloads nginx. Invalid/expired/mismatched/wrong-host certificates fail closed with status `error`; custom certificates take precedence over ACME issuance and are not auto-renewed. Submitting empty `cert_pem` and `key_pem` (CLI `--clear`, WebUI Remove custom certificate) clears the sealed row and returns the domain to ACME/mode state. Certificates are never stored in plaintext in SQLite or user homes.

### Panel and operator-managed TLS

r3panel does not issue, store or renew certificates in its Rust core. nginx
terminates TLS with files supplied by the operator or an operator-run ACME
component. The map and readiness files are unchanged, so routing and
exact-over-wildcard precedence are identical over HTTPS.

The installer's zero-dependency default is a self-signed certificate covering
the configured hostname, loopback and the host's non-loopback interface
addresses, so an IP-only panel URL at least matches a SAN. It is still
self-signed and browsers will warn until you trust it or supply a publicly
trusted certificate.

### Automated Let's Encrypt IP certificate (lego recipe)

Publicly trusted **IP address** certificates are available from Let's Encrypt
since 2026, but only with the `shortlived` profile (about 160 hours), an ACME
client that supports IP identifiers, and a reachable HTTP-01/TLS-ALPN
challenge. The installer makes the host ready without stopping nginx or hosted
sites:

- `r3panel-site.conf` (`:80`) serves `/.well-known/acme-challenge/` from the
  root-owned `/var/lib/r3panel-acme-www` webroot before host-map routing, so an
  IP or not-yet-routed hostname can be validated. The directory is maintained
  by tmpfiles.
- `/usr/local/sbin/r3panel-acme-deploy` is installed from
  `scripts/acme-deploy.sh`. It validates the certificate/key pair, atomically
  installs them as `/etc/r3panel/tls/panel.crt` and `panel.key`, runs
  `nginx -t`, reloads nginx gracefully, and restores the previous pair on
  failure.
- `/var/lib/r3panel-acme` (`0700 root:root`) is the ACME account/certificate
  state directory.

The recipe uses the single-binary [lego](https://github.com/go-acme/lego)
client. Pinned release `v5.10.3`: Linux x86_64 tarball SHA-256
`7cc659e72831edb002a772269b8c23eddb258f620ab2b3406bda52ea3223aa24`;
Linux arm64 tarball SHA-256
`0332bfe7917da3799c1d0e0cba9e4720bdcb757cd7bd2d25495580079be42999`.
Install `lego` root-owned at `/usr/local/bin/lego` (the release tarball contains
one static `lego` binary), then issue the IP certificate:

```sh
IP=85.17.118.197   # replace with this host's public IP
lego run --server letsencrypt --accept-tos \
  --domains "$IP" --profile shortlived \
  --http --http.webroot /var/lib/r3panel-acme-www \
  --path /var/lib/r3panel-acme \
  --deploy-hook /usr/local/sbin/r3panel-acme-deploy \
  --force-cert-domains
```

Keep it renewed with a root-owned oneshot service and timer (for example every
6 hours; the certificate lives about 160 hours and lego renews around half its
lifetime):

```ini
# /etc/systemd/system/r3panel-acme-renew.service
[Unit]
Description=r3panel Let's Encrypt IP certificate renewal
Wants=network-online.target
After=network-online.target nginx.service
ConditionPathExists=/usr/local/bin/lego

[Service]
Type=oneshot
ExecStart=/usr/local/bin/lego run --server letsencrypt --accept-tos \
  --domains 85.17.118.197 --profile shortlived \
  --http --http.webroot /var/lib/r3panel-acme-www \
  --path /var/lib/r3panel-acme \
  --deploy-hook /usr/local/sbin/r3panel-acme-deploy \
  --force-cert-domains
TimeoutStartSec=5min
NoNewPrivileges=yes
PrivateTmp=yes
ProtectHome=yes
ProtectSystem=full
ReadWritePaths=/etc/r3panel/tls /var/lib/r3panel-acme /var/lib/r3panel-acme-www

# /etc/systemd/system/r3panel-acme-renew.timer
[Unit]
Description=Renew r3panel Let's Encrypt IP certificate
[Timer]
OnBootSec=2min
OnUnitActiveSec=6h
RandomizedDelaySec=30min
Persistent=true
Unit=r3panel-acme-renew.service
[Install]
WantedBy=timers.target
```

Enable it with `systemctl daemon-reload && systemctl enable --now
r3panel-acme-renew.timer`. Do not run lego in standalone mode on a hosting node
(that takes port 80 from nginx); HTTP-01 webroot keeps hosted sites serving.
No email address is required for the lego account (`noemail@example.com` is
used); Let's Encrypt expiry notices are therefore disabled, which is fine with
automated renewal. Re-run the issuance command with `--server
letsencrypt-staging` first if changing the setup.

To use any other publicly trusted certificate, supply it at install time with
`scripts/install.sh --cert FILE --key FILE` or install a fullchain certificate
and matching key at `/etc/r3panel/tls/panel.crt` and `panel.key` (`0644`/`0600`
root:root), run `nginx -t`, and reload nginx.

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
outside user homes, for example:

```sh
# illustrative; use your provider's plugin
certbot certonly --dns-cloudflare -d '*.example.com' -d example.com
```

Store certificates and keys in a root-only directory (`0700` directory, `0600`
key). A renewal hook must run `nginx -t && systemctl reload nginx`; never reload
an untested configuration.

### nginx

Create `/etc/nginx/r3panel/site-tls.conf` (the install script ships the HTTP site
and the default `:8443` panel server), edit the certificate paths, and include it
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
  as a high-value secret: root-only, never inside `/home`, never in a
  user backup.
- One shared wildcard means one key for all users. Per-user keys require
  per-host certificates and server blocks, which the core does not manage.
- Prefer TLS 1.2/1.3, enable HSTS only after every served host is HTTPS, and
  keep the certificate's SAN list as narrow as the names you actually serve.
- HTTP on `:80` can stay for ACME HTTP-01 on non-wildcard names, or redirect to
  HTTPS once the certificate is installed.

## 8. Automation

`user`, `domain`, `key`, `database` and `cron` commands accept `--json`:

```sh
r3panel init --json
r3panel doctor --json
r3panel user add shop --json
r3panel user list --json
r3panel domain add shop shop.example.com --json
r3panel domain list --json
r3panel key list shop --json
r3panel database list shop --json
r3panel cron list shop --json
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
already exist. It also restores `0711` on an existing user root and `0600` on
the database file. It does **not** create the user root — that is an
operator-provided mount point, and
silently creating it could hide an unmounted filesystem — and it never creates
or edits the nginx map or any other routing configuration. If the map is
missing, `--fix` still exits non-zero; the installer writes the placeholder map automatically.

Output is one JSON document per invocation; with `--json`, errors are emitted as
`{"error": "..."}` on stderr and the exit status is non-zero. The HTTP API in
section 9 is the primary automation interface; the CLI remains for break-glass
and bootstrap.

## 9. Operator API and hosting users

Create the first root user. Passwords are prompted on a terminal and never
accepted in argv:

```sh
sudo r3panel user add siteadmin --role root
r3panel user add alice --php 8.2 --quota-mb 2048
r3panel package add starter --quota-mb 2048 --max-domains 2 --default-php 8.2
r3panel user add blog --package starter
r3panel user package alice starter
r3panel user override alice --quota-mb 4096
r3panel user password alice
```

For automation, pipe one password line on stdin
(`printf '%s\n' "$PW" | sudo r3panel user add siteadmin --role root`). When the
CLI is launched as root it drops to the uid/gid owning `state_dir`, so SQLite,
WAL and queue files stay owned by the `r3panel` service account.

The first root user is the API bootstrap and is also a hosting user with its
own home directory and uid. A normal user can manage only its own account
resources (domains, databases, keys, cron); root can manage every user.
`r3panel user start|stop|delete` changes the lifecycle; usernames are immutable
for users, `r3panel user display-name <username> <label>` sets the optional
display label, `r3panel user email <username> <address>` sets or clears the
optional email address, and `r3panel user role <username> root|user` changes
the role.
`stop` disables PHP/web and cron while SFTP, Dufs and databases remain
available.

An operator can run an explicit rename maintenance operation only for a
stopped user:
`POST /v1/users/<id>/rename` as root with
`{"new_username":"store","confirm":true}` (CLI:
`r3panel user rename shop store --confirm`, status:
`r3panel user rename-status store`). The helper snapshots `state.db`,
`secrets.key`, the home tree, authorized keys and per-database dumps under
root-only `<state_dir>/rename-backups/<job>-<user>-<timestamp>/`, renames the
OS group/user and `/home/<username>`, recreates `<new>_<suffix>` databases and
accounts, re-seals password secrets for the new database-name AAD, commits the
new username/home/database names, switches Dufs/files units and sshd keys, and
drops old resources. A failure before the commit rolls external changes back;
cleanup after commit is retried. Normal users cannot request renames, and
mutations are rejected while a rename job is active. Configure
`mysqldump_bin` (default `mysqldump`) for database backups/dumps used by the
helper.

Expose the API from a **dedicated panel host** that terminates TLS. Do not add
this location to a site block:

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

The installer writes `/etc/nginx/r3panel/api.conf` and includes it in the
dedicated `:8443` panel server. The socket is `/run/r3panel/api.sock`, mode
`0660`, owner `r3panel`, group `r3panel-web`. If `run_dir` is not
`/run/r3panel`, adjust the path. The API has no TCP listener; keep it off
customer hosts.

```sh
curl -c cookies -H 'Content-Type: application/json' \
  -d '{"username":"admin","password":"…"}' \
  https://panel.example.com/v1/auth/login
# response: {"user":{...},"csrf":"…"}
```

Send the session cookie on every request and the CSRF token on session
mutations:

```sh
curl -b cookies \
  -H 'Content-Type: application/json' \
  -H 'X-CSRF-Token: …' \
  -H 'Idempotency-Key: create-shop-1' \
  -d '{"username":"shop","password":"…","php":"8.2","quota_mb":2048}' \
  https://panel.example.com/v1/users
```

### Scoped API tokens

API tokens are separate from panel passwords and session cookies, intended for
third-party automation. Each token belongs to one panel user, has a label, an
optional expiry timestamp, and one or more explicit capability scopes. Only its
SHA-256 hash is stored; the `r3t_...` secret is returned once at creation.
Actions performed through a token are audited as the owning user. The account's
normal root/self authorization still applies in addition to the token scopes.

Create, list, or revoke tokens with a password session (`POST` requires CSRF)
or locally as root with the CLI:

```sh
curl -b cookies -H 'Content-Type: application/json' -H 'X-CSRF-Token: …' \
  -d '{"name":"deploy","scopes":["files:read","files:write"]}' \
  https://panel.example.com/v1/auth/tokens

r3panel token add shop --name deploy --scope files:read --scope files:write
r3panel token list shop
r3panel token revoke shop 1
```

Token management endpoints (`/v1/auth/tokens*`), logout and password changes
require a password session; a token cannot mint, list or revoke tokens. Token
authentication on the JSON API uses `Authorization: Bearer r3t_...` without a
CSRF token; `Authorization: Basic base64(username:r3t_...)` is also accepted.
Token creation/revocation are audited without logging the secret.

| Scope | Allows |
|---|---|
| `files:read` | Dufs/WebDAV read methods (`GET`, `HEAD`, `OPTIONS`, `PROPFIND`) through `/files/<username>/` |
| `files:write` | Dufs/WebDAV mutating methods (`PUT`, `PATCH`, `DELETE`, `MKCOL`, `MOVE`, `COPY`, ...) |
| `account:read` | Self-scoped JSON reads: `me`, user/limits/bandwidth and keys/databases/cron/domains/backups lists |
| `account:write` | Self-scoped JSON mutations: resources/lifecycle actions; database password reveal/rotate and Adminer auth require this scope |
| `admin:read` | Root-only read endpoints (`status`, `audit`, `jobs`, `metrics`, user/package lists) |
| `admin:write` | Root-only mutations (user create/update/rename/package/limits, package CRUD) |

Expired, disabled-owner and revoked tokens fail with `401`; a token missing the
required scope fails with `403`. A root-owned token inherits root checks within
its assigned scopes. Dufs itself has no separate token store: its HTTP
API/WebDAV route is authorized by nginx `auth_request` using the panel token,
with the original HTTP method checked for `files:read`/`files:write`.

```sh
# JSON API with Bearer token
curl -H 'Authorization: Bearer r3t_…' \
  https://panel.example.com/v1/users/30000/bandwidth

# Dufs HTTP API/WebDAV with Basic username:<token> (curl PUT/GET/delete, rclone, ...)
curl -u 'shop:r3t_…' -T ./index.html \
  https://panel.example.com/files/shop/public_html/index.html
curl -u 'shop:r3t_…' https://panel.example.com/files/shop/public_html/index.html
```

Endpoints:

| Method | Path | Notes |
|---|---|---|
| `GET` | `/v1/openapi.json` | OpenAPI 3.0 document; no authentication |
| `GET` | `/v1/branding` | Public header/login `{title,description,logo}` from root config; no authentication |
| `GET` | `/v1/metrics` | root; aggregate username/IP throttle counters (JSON) |
| `GET` | `/v1/metrics/prometheus` | Prometheus 0.0.4 gauges; aggregate-only, unauthenticated |
| `GET` | `/v1/status` | root; schema, paths, resource counts and queue state |
| `GET` | `/v1/audit` | root; latest 100 audit records, newest first |
| `GET` | `/v1/audit/<limit>` | root; latest `1..1000` audit records |
| `GET` | `/v1/jobs` | root; pending queue ids and active rename jobs |
| `GET`/`POST` | `/v1/packages` | root; list/create flat hosting packages |
| `GET`/`PATCH`/`DELETE` | `/v1/packages/<package-id>` | root; inspect/update/delete an unused package |
| `POST` | `/v1/users/<id>/package` | root; assign `{package_id}` or clear with `null` |
| `GET`/`PATCH` | `/v1/users/<id>/limits` | root or self read; root sets/clears overrides (`clear:true` clears all) |
| `GET` | `/v1/users/<id>/bandwidth` | root or self; current-month `{period,used_bytes,limit_mb,limit_bytes,unlimited,percent,limited,warned}` |
| `POST` | `/v1/auth/login` | body `{username,password}`; sets the `__Host-` cookie |
| `POST` | `/v1/auth/logout` | CSRF required |
| `GET` | `/v1/auth/me` | current user and CSRF token |
| `POST` | `/v1/auth/password` | `{current_password,new_password}`; keeps this session, revokes the rest |
| `GET` | `/v1/auth/tokens` | session auth; list own API token metadata (never secrets/hashes) |
| `POST` | `/v1/auth/tokens` | session auth + CSRF; `{name,scopes,expires_at?}`; returns the `r3t_...` secret once |
| `DELETE` | `/v1/auth/tokens/<token-id>` | session auth + CSRF; revoke one own API token |
| `GET` | `/v1/users` | root; list hosting users |
| `POST` | `/v1/users` | root; `{username,password,role?,php?,quota_mb?,quota_inodes?,bandwidth_mb?,max_domains?,max_databases?,max_ssh_keys?,max_cron_jobs?,package_id?,display_name?,email?,allow_weak_password?}`; `Idempotency-Key` required; reserved usernames rejected; `allow_weak_password:true` bypasses only the 12-character minimum |
| `GET` | `/v1/users/<id>` | root or self |
| `PATCH` | `/v1/users/<id>` | root; exactly one of `password`, `role`, `disabled`, `display_name`, `email` (`email` normalized lowercase; empty clears) |
| `POST` | `/v1/users/<id>/actions` | root or self `{action:"start"}`/`{action:"stop"}`; `delete` root-only with `confirm:true` |
| `GET`/`POST` | `/v1/users/<id>/keys` | root or self; list/add `{name,public_key}` |
| `DELETE` | `/v1/users/<id>/keys/<key-id>` | root or self |
| `GET`/`POST` | `/v1/users/<id>/databases` | root or self; list/create suffix `{name}` stored as `<username>_<name>` |
| `DELETE` | `/v1/users/<id>/databases/<db-id>` | root or self; queues helper drop/revoke |
| `GET`/`POST` | `/v1/users/<id>/cron` | root or self; list/add `{schedule,command,enabled?}` |
| `PATCH`/`DELETE` | `/v1/users/<id>/cron/<job-id>` | root or self; update/remove |
| `GET`/`POST` | `/v1/users/<id>/domains` | root or self; list/bind `{host,web_path?}` |
| `GET`/`DELETE` | `/v1/users/<id>/domains/<host>` | root or self |
| `POST` | `/v1/users/<id>/domains/<host>/verify` | root or self; queue DNS verification |
| `GET` | `/v1/files/authorize` | internal nginx `auth_request`; cookie, Basic password, or scoped API token (method-aware `files:read`/`files:write`) |
| `GET` | `/v1/adminer/authorize` | internal nginx `auth_request`; cookie, Basic password, or token with `account:write` |

`GET /v1/metrics` returns throttle counters plus operational and capacity
metrics (root-only):

```json
{"window_seconds":900,
 "username":{"limit":10,"tracked":2,"blocked":1,"failures":11},
 "ip":{"limit":30,"tracked":4,"blocked":1,"failures":37},
 "users":{"total":4,"by_state":{"running":2,"stopped":1,"suspended":1},"disabled":0,"root":1},
 "domains":{"total":2,"by_status":{"verified":2,"pending":0,"failing":0}},
 "helper":{"queue_pending":0,"active_rename_jobs":0,"runs_total":12,
           "failures_total":0,"consecutive_failures":0,
           "last_started_at":1766000000,"last_finished_at":1766000000,
           "last_success_at":1766000000,"last_error":""},
 "bandwidth":{"period":"2026-12","used_bytes":1572864,"limited_users":0},
 "api":{"requests_total":48,"failures_total":2,"series":9},
 "capacity":{"usage_snapshots":2,"disk_bytes":3145728,"database_bytes":1048576,
             "database_restricted_users":0,"apps_total":1,"apps_enabled":1,
             "app_deployments_active":0,"account_backups_active":0}}
```

`GET /v1/metrics/prometheus` exports the same counters as Prometheus 0.0.4
gauges/text, plus in-process API request counters:

```text
r3panel_login_throttle_window_seconds 900
r3panel_login_throttle_limit{scope="username"} 10
r3panel_login_throttle_tracked{scope="username"} 2
r3panel_login_throttle_blocked{scope="username"} 1
r3panel_login_throttle_failures{scope="ip"} 37
r3panel_api_requests_total{method="GET",route="/v1/users/{user_id}",status="200"} 3
r3panel_api_request_failures_total{method="GET",route="/v1/metrics",status="403"} 1
r3panel_helper_queue_pending 0
r3panel_helper_active_rename_jobs 0
r3panel_helper_runs_total 12
r3panel_helper_failures_total 0
r3panel_helper_consecutive_failures 0
r3panel_helper_last_success_timestamp_seconds 1766000000
r3panel_helper_last_run_timestamp_seconds 1766000000
r3panel_users_total 4
r3panel_users{state="running"} 2
r3panel_users{state="stopped"} 1
r3panel_users{state="suspended"} 1
r3panel_users_disabled 0
r3panel_users_root 1
r3panel_domains_total 2
r3panel_domains{status="verified"} 2
r3panel_domains{status="pending"} 0
r3panel_domains{status="failing"} 0
r3panel_bandwidth_used_bytes{period="2026-12"} 1572864
r3panel_bandwidth_limited_users 0
r3panel_usage_snapshots 2
r3panel_usage_disk_bytes 3145728
r3panel_usage_database_bytes 1048576
r3panel_usage_database_restricted_users 0
r3panel_apps_total 1
r3panel_apps_enabled 1
r3panel_app_deployments_active 0
r3panel_account_backups_active 0
```

API counters are in-process (reset when `r3panel.service` restarts) and label
only matched route pattern, method and status—never raw paths or usernames.
Helper run/failure counters and timestamps are persisted in the `helper_state`
SQLite row; queue/rename/user/domain/bandwidth/capacity gauges are read from
live panel state and the latest helper usage snapshots. Prometheus is
unauthenticated and exposes only aggregate counts plus route/status labels;
restrict it at nginx with `allow`/`deny` or `auth_basic` if the panel host is
not private.
Prometheus scrape example:

```yaml
scrape_configs:
  - job_name: r3panel
    scheme: https
    metrics_path: /v1/metrics/prometheus
    static_configs:
      - targets: ["panel.example.com"]
```

### Multi-tenant hardening, capacity and load validation

Hosted site limits are keyed by `$host` so a burst against one tenant only
consumes that host's allowance; the panel server and other tenant hosts stay
responsive. The panel additionally bounds notification growth (newest 200 per
user, trimmed on insert) and prunes read notifications plus audit rows older
than 90 days on API open and helper reconcile. Capacity gauges derive from
existing SQLite state (usage snapshots, apps, active deployments and active
account backups) without a new metrics daemon or database.

`scripts/load-test.sh --host HOST --url URL --count N --concurrency C
[--allow CODE[,CODE...]] [--header 'Name: value'] [--insecure]` is a bounded
POSIX `curl` load smoke that prints per-status counts and requests/second and
fails if any response is outside the allowed list. Integration runs it against
the panel health endpoint, an authenticated root status read, a hosted static
asset burst that must yield `429`/`503` protection while a second tenant host
and the panel remain healthy, and asserts recovery afterwards. The same
rehearsal creates a second hosted tenant and verifies cross-tenant filesystem,
database grant and panel API isolation plus the new JSON/Prometheus capacity
metrics.

Errors are `{"code":"…","message":"…"}`. Login failures are throttled per
username (ten failures) and per source address (thirty failures) in
fifteen-minute windows stored in SQLite, so they survive restarts; the same
throttle applies to Basic password auth on the file/Adminer authorization
endpoints. IPv4 clients are keyed per address and IPv6 clients by their /64
prefix; the source address is nginx's `X-Real-IP`. Sessions use a 12-hour idle
and seven-day absolute limit, at most five per user. Passwords are argon2id;
session tokens and API tokens are stored hashed (API token secrets are 256-bit
random values). The OpenAPI document is generated from the Rust route table,
served at `GET /v1/openapi.json`, and available offline via `r3panel openapi`.

**Schema v9 was a breaking model change (current schema is v19).** Earlier RC
databases used separate `users` and `tenants` tables; because one old panel login
could own several tenants there is no automatic merge. Upgrading an RC database
from v8 or older recreates the schema empty; bootstrap the root user again and
recreate hosting users/data. Schema v10 added per-domain PHP versions and cron
job timeout/memory/log fields. Schema v11 made the immutable username the OS
account/home/DB prefix key (`/home/<username>`, `<username>_<suffix>` databases,
PHP version list from `php_versions`). Schema v12 added optional per-database
password users with encrypted secret storage/rotation and database backup
metadata. Schema v13 adds admin-only rename maintenance jobs with backups and
rollback. Schema v14 adds flat hosting packages, a nullable `users.package_id`
and nullable `user_overrides`; effective quota/inode/PHP values stay on the
user row for helper compatibility. Schema v15 adds monthly bandwidth usage,
per-user warning/limit state and the helper's nginx log cursor. Schema v16 adds
hashed scoped API tokens (`api_tokens`), with optional expiry and last-used
metadata. Schema v17 adds package/override resource-isolation columns
(`cpu_quota_percent`, `memory_limit_mb`, `io_weight`, `max_processes`,
`bandwidth_rate_kbps`) and the persistent `helper_state` observability row.
Schema v18 adds local `update_jobs` consumed by the root helper; schema v19
adds the optional normalized user `email` field; schema v20 adds modular
feature gates/apps/routes; schema v21 adds the singleton `update_check` row for
dashboard latest-version checks; schema v23 adds per-domain TLS mode/status/expiry/error metadata; schema v22 adds `update_jobs.percent` and
bounded `update_job_logs` terminal output rows.
Upgrading older RC data requires recreating/migrating accounts.

## 10. Adminer

Adminer is provided root-owned and served through the user's own PHP-FPM pool,
after the panel API authorizes the panel session/Basic credentials and account
ownership. `scripts/install.sh` embeds the root-owned `index.php` wrapper and downloads
the latest upstream Adminer release, verifying its GitHub release asset SHA-256
digest and installing it root-owned `0644` at `/usr/share/r3panel/adminer.php`.
`r3panel-update` refreshes the same file atomically from the latest release on
each update without restarting hosted services.

Inside the dedicated panel HTTPS server block, include the API, Adminer and
file routes:

```nginx
location /v1/ {
    include /etc/nginx/r3panel/api.conf;
}
include /etc/nginx/r3panel/adminer.conf;
include /etc/nginx/r3panel/files.conf;
```

`r3panel-adminer.conf` passes `R3PANEL_DB_USER=<username>` to the wrapper
from the username in the URL. The wrapper pins Adminer to that account, uses
`localhost` with an empty password (MariaDB `unix_socket`), and auto-submits
the prefilled login form for a passwordless panel-to-Adminer hand-off. The
user sees all databases granted to their account; open
`https://panel.example.com/adminer/<username>/` or add `?db=<name>` to select one.
Never include the Adminer route in a hosted site block.

The Adminer theme lives in the isolated public repository
`padidnet/adminer-r3panel-theme` as a generic darker dark-slate SolidJS shell.
Its CI typechecks, builds, syntax-checks `adminer.js`, parses/validates
`adminer.css` and publishes rebuilt root `adminer.js` + `adminer.css` on `main`
(unminified for auditability). The theme is generic (no r3panel branding patch)
and follows the OS dark preference for a slightly deeper variant. r3panel's
`scripts/install.sh` downloads the latest `main` raw files server-side
(`raw.githubusercontent.com/padidnet/adminer-r3panel-theme/main/`), checks the
expected theme markers, and installs them root-owned `0644` at
`/usr/share/r3panel/adminer.js` and `/usr/share/r3panel/adminer.css`.
`adminer.css` is auto-detected by stock Adminer and served through the
auth-gated `/adminer/<username>/adminer.css` location; the thin root-owned
`scripts/adminer-wrapper.php` installed as `/usr/share/r3panel/index.php`
streams `adminer.js` with a JavaScript content type through the auth-gated
Adminer PHP route (so routine updates need no nginx config change) and emits the
nonce-protected external script tag. The wrapper keeps r3panel-specific
authentication hand-off, `InnoDB` defaults, the `limit=100` explorer fetch
default and server-side `403` blocks, with no embedded theme JavaScript or
branding patch.

The Solid shell mounts header/sidebar/breadcrumb/content chrome and portals
native Adminer forms, tables, structure panels and hidden controls into stable
slots, keeping stock Adminer authentication, CSRF, POSTs and inline scripts
authoritative. The generic theme bundles its own small Solid UI primitives and
supports custom database/language dropdowns, sidebar table search/actions/pencil
edit-table button, structure tabs, the Excel-like data grid with pagination,
create-table defaults/validation and soft GET navigation (fetch + DOMParser +
History API with nonce-bound body-script re-execution/prefetch). The wrapper
removes redundant table titles/toolbars, the filter form/query line/inline
Import and places Add row beside the existing breadcrumb search field; login
pages use the generic login shell. Native links/forms and permission blocks
remain authoritative. Routine `r3panel update` downloads and validates the
latest `main` theme assets in its staging area before stopping services, then
atomically installs the root-owned wrapper, `adminer.js` and `adminer.css` with
backup/rollback.

## 11. SFTP

User files are accessed with OpenSSH `internal-sftp`; no `sshd_config` Match
blocks are maintained by hand. The helper writes the static
`/etc/ssh/r3panel.conf` (root-owned `0644`). Add one line near
the top of `/etc/ssh/sshd_config`, before any `Match` block:

```text
Include /etc/ssh/r3panel.conf
```

The main `sshd_config` must declare an SFTP subsystem (the Debian/Ubuntu
default `Subsystem sftp /usr/lib/openssh/sftp-server` is fine; the user Match
block's `ForceCommand internal-sftp` overrides the subsystem binary). If the
host has no `Subsystem sftp ...` line, add one such as `Subsystem sftp
internal-sftp` before the Match blocks. Do not add another `Subsystem sftp`
inside the generated include. Then validate and reload:

```sh
sshd -t
systemctl reload ssh
```

The generated include is static (no per-user `Match User` blocks, so adding or
removing tenants never reloads sshd) and uses two scalable group gates:

```text
AuthorizedKeysFile .ssh/authorized_keys .ssh/authorized_keys2 /etc/r3panel/ssh/authorized_keys/%u
PasswordAuthentication yes
PubkeyAuthentication yes

Match Group r3panel-sftp
    AuthorizedKeysFile /etc/r3panel/ssh/authorized_keys/%u
    ChrootDirectory /home
    ForceCommand internal-sftp -d /%u
    AllowAgentForwarding no
    AllowTcpForwarding no
    AllowStreamLocalForwarding no
    PermitTunnel no
    PermitTTY no
    X11Forwarding no
    DisableForwarding yes
    PermitUserRC no

Match Group r3panel-ssh
    AuthorizedKeysFile /etc/r3panel/ssh/authorized_keys/%u
    AllowAgentForwarding no
    AllowTcpForwarding no
    AllowStreamLocalForwarding no
    PermitTunnel no
    X11Forwarding no
    PermitTTY yes
    ForceCommand /usr/bin/systemd-run --user --pty --wait --collect --slice=app.slice /bin/bash --login
    PermitUserRC no

Match all
```

The global `AuthorizedKeysFile` keeps normal `.ssh/authorized_keys` and
`.ssh/authorized_keys2` for root/operator logins and adds the managed path;
tenant accounts are in one of the two managed groups, where each Match block
overrides `AuthorizedKeysFile` to only the root-owned
`/etc/r3panel/ssh/authorized_keys/%u` directory (`/etc/r3panel/ssh` and
`authorized_keys` are `0711 root:root` traverse-only directories, files
`0644 root:root`). Users outside both groups are locked, get nologin and are
therefore unable to log in.

`/home` stays root-owned `0711` because OpenSSH requires a root-owned chroot
and nginx must traverse known home paths. Each user's home is user-owned `0711`
when the account has a PHP/static web domain (traverse without listing) and
`0700` otherwise; web directories are `2750 <user>:r3panel-web`. The helper
keeps each account in exactly one of the two groups according to effective
limits and lifecycle: `sftp_enabled=true, ssh_shell_enabled=false` adds
`r3panel-sftp` with `/usr/sbin/nologin`; `ssh_shell_enabled=true` (requires
`sftp_enabled=true`) adds `r3panel-ssh` with `/bin/bash` and unlocks the
account; `sftp_enabled=false` removes both groups, sets nologin and locks the
OS account. Stopped users are removed from the shell group and locked while
their SFTP group membership/keys follow `sftp_enabled`.

Password authentication is enabled alongside optional public keys by default
(`ssh_password_auth = true` in `r3panel.conf`). When a panel password is created
or changed, the plaintext is handed once to the root helper through a private
`<run_dir>/os-passwords/<user-id>` file; the helper applies it with
`chpasswd` over stdin and removes the file. Set `ssh_password_auth = false` to
keep key-only SFTP; the panel then writes no OS password secret. Public keys
remain optional and are managed through the panel or API.

Manage keys through the panel:

```sh
r3panel key list shop
r3panel key add shop laptop 'ssh-ed25519 AAAA... user@host'
r3panel key remove shop 1
```

or through the JSON API endpoints in section 9. Every key add/remove is
audited. Raw `rsync` over SSH is not supported with `ForceCommand internal-sftp`;
use `sftp`, `lftp mirror`, `rclone sync`, or a GUI SFTP client. Interactive SSH
shell is off by default and enabled only by the `ssh_shell_enabled` gate (which
requires `sftp_enabled`) via the `r3panel-ssh` group and the systemd user
slice.

`stopped` is a web/cron lifecycle state, not a file-access lock: SFTP keys,
Dufs and databases keep working while a user is stopped. A future separate
`suspended` state can block file and database access without overloading `stop`.

## 12. Files: Dufs and WebDAV

Dufs gives each user a minimal web file manager and WebDAV endpoint. It runs
natively as the user uid/gid, so uploaded files are owned by the user and the
kernel enforces isolation. The full user home `/home/<username>` is served.

`scripts/install.sh` downloads the latest Dufs release, verifies its GitHub release
asset SHA-256 digest, installs it root-owned at `/usr/bin/dufs`, writes the
embedded Dufs/files units and `files.env`, and
includes `files.conf` in the dedicated `:8443` panel HTTPS server. Never include
`files.conf` in a hosted site block. Each provisioned user gets two runtime
sockets under `/run/r3panel/<username>`:

- `files.sock` is root-owned, group `r3panel-web`, mode `0660`, created by
  `r3panel-files@<username>.socket`. nginx connects to it after `auth_request`.
- `dufs/dufs.sock` is in the user-private `0700` backend directory, owned by
  the user. `r3panel-files@<username>.service` (`systemd-socket-proxyd`) bridges
  the public socket to it when needed. Dufs itself does not support systemd's
  `LISTEN_FDS`.

The per-user Dufs unit is enabled by the `webdav_enabled` gate from
provisioning until deletion or gate disable; stopping
a user leaves file access available, matching SFTP. Deletion stops and disables
the Dufs service, the proxy socket and the proxy service, then removes the
user's authorized-keys file, databases, crontab and runtime directory.

Open:

```text
https://panel.example.com/files/<id>/
```

The browser uses the panel session cookie. WebDAV clients use the same panel
username and password with HTTP Basic auth against
`https://panel.example.com/files/<username>/`; automation can instead send HTTP
Basic `username:<api-token>` or `Authorization: Bearer <api-token>`. nginx calls
`/v1/files/authorize`, passing the original HTTP method; the endpoint accepts
cookie/Basic-password auth or validates a scoped token (`files:read` for
GET/HEAD/OPTIONS/PROPFIND, `files:write` for mutating methods), checks account
ownership, and applies login throttles to password attempts. Credentials are
stripped before the request reaches Dufs. Dufs itself offers the HTTP API and
WebDAV methods (upload/download/list/search/delete/archive, WebDAV
PROPFIND/MKCOL/MOVE/COPY), and has no `--auth` rules of its own; nginx plus the
panel token/scope check is the only client-facing authorization layer.

The unit denies symlink escape (`--allow-symlink` is not enabled), enables
upload/delete/search/archive/hash, and hides Dufs chunk-upload temporary files.
`R3PANEL_DUFS_ASSETS` is empty by default, so Dufs serves its upstream built-in
UI as a fallback at `/files/<username>/`; the normal operator experience is the
native WebUI **Files** page (`/user/<username>/files`), which is a SolidJS client of the same
Dufs JSON/WebDAV endpoints (listing/search/sort, uploads with progress and
resume, new file/folder, move/rename, delete, download/zip, view/edit). No
third-party Dufs theme is downloaded or patched.

## 13. Databases

Users start with **zero databases**. Create custom-named databases with:

```sh
r3panel database add shop shopdb
r3panel database list shop
r3panel database remove shop 1
```

The API accepts a lowercase suffix using letters, digits and `_`, starting
with a letter/digit; the stored name is `<username>_<suffix>` (for example
`shop_shopdb`), globally unique, and capped at 64 bytes. The helper creates the
MariaDB database and grants it to the user's single `<username>@localhost`
unix_socket account with an explicit database-scoped privilege list (SELECT,
INSERT, UPDATE, DELETE, CREATE, DROP, REFERENCES, INDEX, ALTER, temporary
tables, locking, views, routines, events, triggers, DELETE HISTORY) and no
global `CREATE`. Tenants can create and use tables, including table
drop/truncate, but cannot create untracked databases; Adminer database
creation/deletion controls are hidden and the wrapper returns `403` for them.
Panel database deletion marks the row and the helper drops the database as
root, clears database grants and re-grants the user's remaining active
databases. The optional per-database password account receives the same
privilege list. Because MariaDB's database-scoped `DROP` privilege also permits
direct SQL `DROP DATABASE`, arbitrary SQL is not a database-create/delete
boundary; the Adminer wrapper and panel lifecycle are.

Pass `password_user: true` (CLI `--password-user`) or
`PATCH /v1/users/{user_id}/databases/{database_id}` with
`{"password_user":true}` to enable one optional password account named
`r3panel_db_<database>@localhost` for applications that need password auth.
`GET /v1/users/{user_id}/databases/{database_id}/password` reveals the generated
64-character password (authorized owner/root only; audited);
`POST .../rotate` returns fresh credentials and bumps the secret version, and
`PATCH ... {"password_user":false}` drops the account and erases the secret.
Secrets are staged as ChaCha20-Poly1305 ciphertext in SQLite using the separate
`<state_dir>/secrets.key` (`0600`, created by `r3panel init`), so state.db copies
do not carry plaintext passwords.

Backup automation can record metadata per active database: `POST/GET
/v1/users/{user_id}/databases/{database_id}/backups` with `{label, size_bytes?,
checksum_sha256?, status?}` and `DELETE .../backups/{backup_id}` (CLI:
`database backup-add|backups|backup-remove`). The panel stores and lists metadata;
moving backup files remains external.

### Account backups and migration

Every user can queue full-account backups and restores/imports:

```sh
r3panel backup create shop --json
r3panel backup list shop --json
r3panel backup restore shop --backup-id 1 --confirm --json
r3panel backup restore shop --archive-path imported-export.tar.gz --confirm --json
```

API equivalents are `GET/POST /v1/users/{user_id}/backups` and `POST /v1/users/{user_id}/backups/restore`; the WebUI exposes a Backups tab with create/restore/import controls, and TUI Users actions/tables mirror the same service calls. Exactly one pending/running backup job is allowed per user. The panel writes a pending unprivileged `account_backups` row (schema v24), enqueues the user, and the root helper claims the job with `TimeoutStartSec=3600`.

Backups archive `manifest.json` (`format=r3panel-backup`, version 1, username, created timestamp, sorted database list), `home/...` (all home files excluding `.r3panel`) and `databases/<dbname>.sql` dumps into `<home>/.r3panel/backups/r3panel-backup-<job>-<created>.tar.gz`. The archive is root-staged under `backup_work_dir` (`/var/backups/r3panel/work`), written root-owned to the user's backup directory, chowned to the tenant (`0600`), and counts against filesystem quota. The user can download/upload archives through Files/WebDAV/SFTP. Database dumps are produced by `mysqldump` running with the tenant uid/gid over the unix socket (so only that tenant's databases and privileges are available); the manifest/checksum/size and status are recorded on completion.

**Scheduled and off-host backups (schema v28):** `backup_schedule_hours` (0 disables; otherwise the hourly helper timer queues a backup for every non-deleted, non-suspended account whose latest backup job is older than the interval and has no active job). `backup_offsite_dir` enables root-owned off-host copies: after the local archive is complete the helper copies it atomically to `<backup_offsite_dir>/<username>/r3panel-backup-<job>-<created>.tar.gz`, verifies byte size and SHA-256 against the local archive, prunes older copies to keep the newest `backup_offsite_keep` (0 keeps all), and records `offsite_path` on the job/API/CLI/WebUI. An offsite copy or checksum failure fails the job (`backup.failed` audit and user notification) while leaving the local archive for diagnosis. Restore procedure and tested offsite-copy drill are documented in `docs/operations.md`; `scripts/integration.sh` restores from a copied-offsite archive and verifies files and database rows.

Restore/import requires `confirm:true`, either a completed `backup_id` or a relative regular-file `archive_path` under the same user's home. The helper validates the manifest username, archive member listing (only `manifest.json`, `home/*`, and `databases/<name>.sql`; no absolute/`..`/backslash/control paths), database files match the manifest, and every database is active and owned by the account. It extracts `home/*` as the tenant uid/gid with `--no-same-owner --no-same-permissions`, then pipes each SQL member through `tar -xOzf` into the MariaDB client running as the tenant uid (never root SQL import). Existing files/tables for the archive are overwritten; extra tables/files are left untouched. Cross-install migration uses the same archive with the same username; create the target databases first. Restore does not roll back automatically, so take a fresh backup before destructive restores. Failed jobs record a bounded error; interrupted running jobs are marked failed on the next helper invocation. The existing per-database metadata endpoints remain for lightweight external backup bookkeeping.

## 14. Cron dispatch

Cron jobs are stored in SQLite and scheduled by the standard `cron` daemon, but
executed in each user's standard systemd slice. Install and enable `cron` as
shown in section 4. The helper writes one root-owned include at `cron_include`
(default `/etc/cron.d/r3panel`) and invokes `systemd_run_bin` (default
`/usr/bin/systemd-run`); `crontab_bin` remains only for clearing legacy
per-user crontabs during migration and stop/delete cleanup.

```sh
r3panel cron add shop '*/5 * * * *' 'php /home/shop/public_html/cron.php'
r3panel cron list shop
r3panel cron update shop 1 --schedule '*/10 * * * *' --command 'php cron.php' --timeout 120 --memory-mb 256
r3panel cron disable shop 1
r3panel cron enable shop 1
r3panel cron remove shop 1
```

Schedules use five fields (minute hour day-of-month month day-of-week; names
such as `jan`/`mon`, ranges, lists and steps are accepted). Commands are
arbitrary shell commands run as the owning Unix user, with newlines/control
characters rejected. Each job has `timeout_seconds` (default 3600, 0 disables)
and `memory_mb` (default 512, 0 disables; enforced with `ulimit -v`). The helper
writes a root-owned wrapper in `/run/r3panel/<username>/cron/<job-id>`, invoked
through `/bin/sh` by a transient unit
`r3panel-cron-<uid>-<job-id>.service` created with `systemd-run --slice=user-<uid>.slice`
as the tenant uid. The wrapper keeps `timeout(1)` (`cron_timeout_bin`) and
output appended to `/home/<username>/logs/cron/<job-id>.log` with start/exit
timestamps. The unit name prevents overlapping runs and `--collect` forgets
completed units. Jobs are included only for `running` users; `stop`/`stopped`
remove their schedule lines and wrapper directory; deletion cleans up. When
the include first appears, the helper clears legacy per-user crontabs, so
upgrading does not double-run jobs. Reconcile and boot regenerate wrappers and
the include from SQLite; invalid stored jobs fail provisioning. Long-running
polling daemons are not supported by this shared-hosting model; use
cron/webhooks or an external worker.

## 15. Hosting packages

Packages are flat named limit sets. A user has at most one package plus
optional per-user overrides for quota/inodes, bandwidth, domain/database/app/key/
cron counts, PHP and feature gates. Effective quota, inode and PHP values are
materialized on the user row; inherited values are refreshed when a package
changes and explicit overrides survive. Count limits are enforced in the shared
control layer, so CLI, API and TUI return the same conflict.

- `max_ssh_keys` and `max_cron_jobs` use `0` = unlimited (legacy behaviour).
- `max_domains` defaults to `1`; `0` disables domain routing.
- `max_databases` defaults to `1`; `0` blocks database creation.
- `max_apps` defaults to `0`; `0` disables app hosting and app targets/routes.
- Boolean gates `sftp_enabled` (default true), `webdav_enabled` (true),
  `ssh_shell_enabled` (false; invalid when `sftp_enabled=false`), `php_enabled`
  (true) and `cron_enabled` (true) accept explicit overrides; `php_mode` is
  `shared` (default) or `isolated`.

```sh
r3panel package list
r3panel package add starter --quota-mb 2048 --quota-inodes 100000 \
    --bandwidth-mb 50000 --max-domains 2 --max-databases 2 \
    --max-ssh-keys 2 --max-cron-jobs 2 --max-apps 2 \
    --sftp-enabled true --webdav-enabled true --ssh-shell-enabled false \
    --php-enabled true --php-mode isolated --cron-enabled true \
    --default-php 8.2
r3panel package update starter --quota-mb 3072
r3panel user add blog --package starter
r3panel user package blog none
r3panel user overrides blog
r3panel user override blog --quota-mb 4096 --bandwidth-mb 5000 --php 8.3
r3panel user override blog --max-apps 1 --php-mode shared --cron-enabled false
r3panel user override blog --clear-quota-mb
r3panel user override blog --clear          # drop all overrides
r3panel package remove starter              # only when no user references it
```

### Feature-gated services

The helper evaluates effective limits before creating or enabling any resource:

- `sftp_enabled=false` removes the user from both SSH groups, sets nologin and
  locks the OS account, removes managed keys, and makes the panel files route
  unavailable.
- `webdav_enabled=false` stops/disables the user's Dufs and files socket units
  and denies `/files/<username>/` at nginx `auth_request`; the user's files
  remain on disk and SFTP/cron/PHP can still access them.
- `ssh_shell_enabled=true` (requires SFTP enabled) moves the account into
  `r3panel-ssh` with `/bin/bash` and a systemd-run login shell; otherwise it
  stays in the SFTP-only `r3panel-sftp` group with `nologin`.
- `php_enabled=false` removes shared pools/isolated PHP units, stops PHP/Adminer
  routing, and rejects PHP domains/routes.
- `cron_enabled=false` leaves the user out of the cron dispatcher schedule and
  clears legacy crontabs; cron jobs remain stored but do not execute.
- `max_apps=0` stops/disables app units and excludes app domains/routes from the
  map; `max_domains=0` excludes all hostnames for that user; `max_databases=0`
  rejects database creation.

Stopping a user keeps enabled SFTP/Dufs/database access but disables web,
PHP/app units and cron, and locks shell access; starting re-applies the gates.

Suspension is a distinct `suspended` lifecycle state that blocks every access
path: `r3panel user suspend <user> [--reason TEXT]` (or root API
`POST /v1/users/{id}/actions` with `{"action":"suspend","reason":"..."}`)
revokes the user's panel sessions and rejects new logins, then queues the
helper. The helper removes the readiness marker, shared/isolated PHP pools and
app units, removes managed SSH keys and locks the OS account, stops/disables
the Dufs and files socket units, removes the user's netns, clears the cron
dispatcher entry, skips the user in the nginx map/TLS generation, and revokes
database grants from both the tenant account and its per-database password
accounts. The last active root account cannot be suspended. `user resume`
returns the account to `stopped`; the helper restores SFTP access/authorized
keys and database grants (database password accounts are re-upserted), and
`user start` restores web/PHP/files/app/cron service. Suspension and resume are
audited and add notifications to the user's inbox.

### Long-running apps, PHP workers, Composer deploy and diagnostics

Apps are direct-argv systemd services (no shell), one unit per
`<username>/<app>`, running as the user in the standard user slice and the
user's network namespace. Supported runtime labels are `python`, `node`, `lua`,
`php`, `binary` and `custom`; the command's executable must stay under the
user's home or an approved system prefix (`/usr/bin`, `/usr/local/bin`, `/bin`,
etc.). For `runtime = "php"` the command must start with `php` (or the
configured CLI basename, for example `php8.2`); the helper/validator resolves
`php` to `php_cli_bin` with the account's effective PHP version (default
`/usr/bin/php{version}`), requires PHP hosting enabled and configured for the
account, and emits that absolute CLI path in `ExecStart` — other runtimes keep
direct executable resolution. Environment JSON is stored and written as a
root-owned `0600` environment file in root-owned `<run_dir>/<username>/env/`;
app logs append to the root-owned directory tree `app_log_dir`
(`/var/log/r3panel/apps/<username>/<app>.log`, directory `0711` root-owned,
log file `0600` owned by the tenant) and the helper captures a bounded tail
(12000 characters) into `app_status.log_tail` during reconcile for the
home-isolated `r3panel` service user. Helper app log/env creation and tail reads
use `openat2` no-follow operations and reject symlinks; the legacy per-user
`logs/apps` ACL/manual paths are no longer used for app logs.

An optional port (1024–65535)
allows a domain or route to reverse-proxy to the app through its veth address;
with no port the app is a worker/bot. `autostart` controls whether enabling the
user starts the app; `enabled`/start/stop/restart actions converge the unit.
Deleting an app is rejected while a domain or route references it unless the
relationship is removed first.

**Composer deploy path (schema v26):** `POST
/v1/users/{user_id}/apps/{app_id}/actions` with `{"action":"deploy"}` (or
`r3panel app deploy <user> <app>`) is accepted for enabled/autostart `php` apps
when PHP/app hosting is enabled. One active `app_deployments` job per app is
allowed; the helper claims it and runs the fixed command `composer_bin install
--no-dev --no-interaction --no-progress --prefer-dist --optimize-autoloader`
through `systemd-run` as the tenant in `user-<uid>.slice` with the app's
working directory (validated under the home without symlinks), its
`EnvironmentFile`, `COMPOSER_HOME=<home>/.composer`,
`COMPOSER_CACHE_DIR=<home>/.cache/composer`, `COMPOSER_NO_INTERACTION=1`, and
a 900-second `RuntimeMaxSec`. Output (bounded to
the newest 8000 characters) and status/stage/error are stored in the job; on
success the helper try-restarts the app unit and records `app.deploy.completed`
(or `app.deploy.failed`). Interrupted running jobs are marked failed on the
next reconcile.

**Worker diagnostics:** the helper samples each app unit on reconcile with
`systemctl show` (`ActiveState`, `SubState`, `MainPID`, `NRestarts`, `Result`,
`ExecMainStatus`, `MemoryCurrent`, `TasksCurrent`) into `app_status`. `GET
/v1/users/{user_id}/apps/{app_id}/diagnostics`, `r3panel app diagnostics <user>
<app>`, and the WebUI Diagnostics modal report health (`active`/`running`),
PID, restart count, systemd result/exit, memory/tasks, the generated restart
policy (`always`) and backoff (`3s`), failure summary, the bounded helper-captured log tail and the
latest Composer deployment output. The app log endpoint returns the same
snapshot (up to the requested line limit). Diagnostics are snapshots updated on
reconcile, not a live stream.

The per-user network namespace is named `r3panel-<username>`, with veth pair
`r3h<uid>`/`r3n<uid>` and a deterministic `/30` in `10.200.0.0/16` derived from
`uid` (`(uid - 20000) % 16384`). The host side masquerades and the namespace
DNATs loopback TCP 3306 to the host veth address; nginx reaches app ports at the
namespace IP. Hosts that disallow namespace creation (for example restricted
CI containers) log a helper warning and continue provisioning without netns;
full app networking requires the helper's `CAP_SYS_ADMIN`/`CAP_NET_ADMIN`
capabilities in the systemd unit.

### Suspension, TOTP two-factor auth and notifications (schema v27)

`suspended` is stored on `users` with `suspended_at`/`suspended_reason`;
`suspend`/`resume` are exposed through CLI (`r3panel user suspend|resume`),
the root API/TUI (`SuspendUser` action), and the WebUI account panel.

TOTP uses RFC 6238 HMAC-SHA1, 6 digits, 30-second steps, a ±1 step window and
replay protection through `user_totp.last_used_step`. A self-service session
calls `POST /v1/auth/totp/setup` (`{}`) to get a pending base32 secret and
`otpauth://` URI, then `POST /v1/auth/totp/enable` with `{"code":"123456"}` to
confirm and receive eight one-time recovery codes (`r3panel user totp-status`
shows enrollment). The 160-bit secret is sealed with the local state key
(`secrets.key`, AAD `totp:<user_id>`); recovery codes are stored only as
SHA-256 hashes in `user_recovery_codes` and are consumed once. Once enabled,
`POST /v1/auth/login` requires `totp_code` (TOTP or recovery code); omitting it
returns `401` with code `totp_required`, and HTTP Basic auth (files/Adminer
auth_request) is rejected while TOTP is enabled. `POST /v1/auth/totp/disable`
requires the current password plus a TOTP/recovery code and revokes the
account's other sessions. Scoped API tokens continue to authenticate
independently.

Notifications are a bounded per-user inbox (`notifications`) with
category/severity/message/read state. Control/helper events add entries for
account suspension/resume, TOTP enable/disable/recovery use, backup and
Composer deploy completion/failure, combined database quota transitions, and
bandwidth warning/limit events. Users read their inbox with `GET
/v1/auth/notifications` (or the WebUI bell) and mark one entry or all unread
entries with `POST /v1/auth/notifications/read` (`{"id":N}` or `{"all":true}`);
CLI operators can use `r3panel notification list|read <user>`. Operator
mutations remain scoped to the authenticated user id, so one account cannot
read or mark another's notifications.

### PHP versions, settings and isolated mode

`r3panel php versions` / `GET /v1/php/versions` lists configured versions
(`php_versions`) and the global baseline extensions enabled by the installer:
`bcmath curl exif fileinfo gd imagick intl mbstring mysqli opcache pdo_mysql
pdo_sqlite redis soap sockets xml zip`. Every version gets
`/etc/php/<ver>/fpm/conf.d/99-r3panel.ini` with hardened `expose_php` and
`disable_functions`. Shared mode uses the per-version FPM master and one pool
per user/version listening on `/run/php/php<ver>-fpm-<username>.sock`; Adminer
uses the user's default/latest PHP domain socket from the map. Isolated mode
disables shared pools for the user and runs `r3panel-php-<username>-<ver>.service`
from `/etc/r3panel/php/<username>-<ver>/php-fpm.conf` with
`PHP_INI_SCAN_DIR=/etc/r3panel/php/<username>-<ver>/conf.d`; the helper writes
`90-extensions.ini` from the union of approved per-domain extensions (with
internal `pdo`/`mysqlnd` dependency modules emitted before `pdo_mysql`,
`pdo_sqlite` and `mysqli`).

Per-domain PHP settings are restricted to the documented safe whitelist above
with strict value validation and are passed to FastCGI as `PHP_VALUE`.
Security-sensitive keys (`open_basedir`, `auto_prepend_file`,
`auto_append_file`, `disable_functions`, `extension_dir`, `error_log`,
`upload_tmp_dir`, `allow_url_fopen`, `expose_php`, etc.) are rejected. Extension
toggles must be approved baseline names that are actually installed/enabled on
this host for the selected PHP version; isolated mode renders them into the
user's private scan directory. CLI flags
`--php-ini KEY=VALUE` and `--php-ext a,b` on `domain add/update`, plus the API
`php_settings_json` / `php_extensions_json` fields, the TUI form and WebUI INI/
extension panel all use the same validator.

`bandwidth_mb` is a monthly MiB transfer allowance (`0` unlimited), not a
Mbps speed cap. The helper tallies the nginx JSON access log
(`nginx_bandwidth_log`, default `/var/log/nginx/r3panel-bandwidth.log`) into
SQLite per UTC calendar month. It counts hosted-domain HTTP/HTTPS responses by
hostname (including wildcard bindings) and `/files/<username>/` WebDAV/file
requests; panel API, Adminer, SFTP, SSH and database traffic are not counted.
The cursor advances only over complete lines; truncation or rotation resets it
to byte zero, and one helper run reads at most 32 MiB of backlog. The hourly
helper timer drives accounting, so enforcement is periodic rather than
instantaneous.

`bandwidth_policy` chooses `none`, `notify` (default) or `http_limit`.
`notify` records a once-per-period `bandwidth.warning` audit event when usage
reaches `bandwidth_warn_percent` (default 80; `0` disables warnings), and
exposes usage through `GET /v1/users/<id>/bandwidth` and
`r3panel user bandwidth <user>`. There is no mail sender; warning is an audited
state and API/CLI/TUI visibility. `http_limit` also sets
`bandwidth.limit` when effective usage is at or over the limit and writes
`<run_dir>/<username>/bandwidth-limited`; nginx returns 503 for hosted site
locations while leaving panel/API, SFTP, databases and `/files/` available.
Raising the limit, clearing/changing an override, switching policy or entering a
new UTC month clears the marker on the next helper run with a
`bandwidth.cleared` audit event. `none` does not count new log lines, advances the
cursor, and clears stale flags/markers. Limit `0` is unlimited and never gates.

`bandwidth_retention_months` (default 12, range 0–120) controls pruning of
`bandwidth_usage` rows older than the retained UTC months on each helper run;
`0` keeps all months. `bandwidth_user_state` holds only the current warning and
gate state per user.

Documented bandwidth product decisions:

- **`notify` remains the default policy** because it is non-disruptive: it
  records warnings and exposes usage without taking a customer's site offline.
  Operators opt into `http_limit` when they want an automatic 503 gate; changing
  the default later would be a deliberate behaviour change, not an implicit
  upgrade.
- **Warnings have no outbound delivery.** The product has no mail sender; a
  warning is the `bandwidth.warning` audit row plus API/CLI/TUI visibility.
  External alerting can consume the audit or bandwidth endpoints.
- **`/files/` remains available under `http_limit`.** The gate covers hosted
  site HTTP/HTTPS locations only; the authenticated file-manager/WebDAV path
  stays reachable for owner recovery and file administration, like SFTP.
- **Accounting is best-effort, not billing-grade.** The helper is the only
  process reading the root-owned nginx log, and the panel only reads SQLite. It
  runs from the hourly timer (plus boot/reconcile), advances only over complete
  lines and resets on truncation or rotation. Standard nginx log rotation may
  discard a short tail between the last helper tick and rotation; operators who
  need exact accounting should disable rotation for this dedicated log or run
  the helper before rotating it, and can lower the timer interval.
- **Per-package HTTP response rate shaping is supported
  (`bandwidth_rate_kbps` → nginx `limit_rate`); kernel/tc aggregate shaping is
  deferred.** `bandwidth_mb` remains a monthly transfer allowance, not Mbps.
  `notify` stays the default; `http_limit` is opt-in.

### Per-user resource usage, database quota and log rotation

The helper records a latest usage snapshot per user (`user_usage`, schema v25; `GET /v1/users/{user_id}/usage`, `r3panel user usage <user>`, WebUI Resource usage card, TUI read mapping). Each snapshot includes allocated home bytes (GNU `du -sk`, including backups/logs), per-database `databases.size_bytes` from MariaDB `information_schema` (active databases summed), combined total/quota/percent/over-quota, systemd `user-<uid>.slice` CPU (`cpu.stat usage_usec`), memory (`memory.current`), tasks (`pids.current`) and block IO (`io.stat` read/write bytes), plus app/cron log bytes and timestamp. Measurements run in the root helper during reconcile and the hourly timer; a stale snapshot is updated on the next helper run/transfer request.

**Combined quota and database enforcement:** the existing `quota_mb` is the account's combined disk allowance; database bytes now count toward it alongside home files. When `quota_mb > 0` and home + database bytes exceed it and the user has active databases, the helper rebuilds grants for the base account and password database accounts so they retain only recovery privileges (`SELECT`, `DELETE`, `DROP`, `SHOW VIEW`, `EXECUTE`) — applications cannot insert/update/create/alter and get permission errors until usage falls below the quota or the operator raises it. When usage returns under quota (or quota becomes unlimited), full database privileges are restored. The transition is audited as `quota.database`; `over_quota`/`database_over_quota` are shown in the API/CLI/WebUI. Existing kernel filesystem quotas still enforce home usage immediately; database enforcement is periodic (helper reconcile/timer).

**Host operations:** patch cadence, fail2ban/WAF, on-call monitoring, scheduled/offsite backup drill, managed `.htaccess` subset, tenant crontab spool, PHP platform inventory/FPM runtime view and file operations are documented in `docs/operations.md`; the optional `scripts/harden-host.sh` helper installs the hardening baseline.

**cPanel archive importer (`scripts/import-cpanel.sh`):** root-only migration helper for a documented cpmove subset. It validates archive members (regular files/directories only; rejects symlinks, hardlinks, special files, absolute paths and `..`), extracts into a root-only `0700` staging directory, creates/starts the target account if `--password-file` is supplied (`--package`, `--quota-mb`, `--quota-inodes`, `--bandwidth-mb` map package/quota overrides; non-`cpmove-*` archive roots need `--source-user`), copies `homedir/` as the target uid, imports `mysql/` or `mysql5/` `<source>_<suffix>.sql[.gz]` dumps into prefixed tenant databases as the tenant (rejecting dumps with `CREATE/DROP DATABASE` or `USE`), imports `userdata/<source>` `main_domain`/`addon_domains`/`sub_domains` plus `--domain HOST[:WEB_PATH]` overrides as pending domain bindings with the requested per-domain document root, imports standard 5-field `cron/<source>` entries via the cron control layer (warns/skips environment and `@special` lines and skips identical existing cron entries on reruns), and seals `sslcerts/<host>.crt` + `.key` (+ optional `.cabundle`) through the custom TLS control path. It prints a summary, writes a machine-readable summary with `--report FILE`, and reminds the operator to publish `_r3panel.<host>` TXT records and run `r3panel domain verify <host>`. Unsupported cPanel features (symlinks in home, email, DNS zones, FTP, reseller/package hierarchy, remote MySQL users, wildcard/multiple certificates, `@reboot`/special cron entries, app-level configs, streaming huge archives) are documented in `docs/operations.md`; integration builds a synthetic archive and verifies imported files, SQL rows, cron rows, domains/docroot, SSL and report output, plus rejection of a traversal/symlink archive.

Restricted tenant `crontab` wrapper and managed `.htaccess` rewrite subset are documented in `docs/operations.md`; `/etc/nginx/r3panel/generated/rewrites.map` is regenerated by the helper with front-controller/404/HTTPS data, and `r3panel-cron.path` wakes the helper when a tenant writes to its cron spool. `php_shell_exec` (default false) controls whether PHP-FPM pools expose shell/exec functions for trusted installers; `php versions`/`php inventory` and `scripts/php-manage.sh` provide actual host PHP module/version inventory and root package/extension management.

**Log rotation/retention:** app logs under `app_log_dir/<username>/*.log` and cron logs under `<home>/logs/cron/*.log` are rotated by the helper when larger than `log_max_mb` (default 10 MiB) to `<name>.log.1`; rotated `.1` files older than `log_retention_days` (default 14) are deleted. `app_log_bytes`/`cron_log_bytes` in the usage snapshot are measured after rotation. Other files, symlinks and directories are left untouched.

### Resource isolation and HTTP rate shaping

Packages and per-user overrides accept:

| Field | Meaning |
|---|---|
| `cpu_quota_percent` | systemd `CPUQuota=` percent; `0` unlimited, `100` = one CPU core |
| `memory_limit_mb` | systemd `MemoryMax=` for the per-user slice; `0` unlimited |
| `io_weight` | systemd `IOWeight=` (1–10000); `0` leaves the system default |
| `max_processes` | systemd `TasksMax=` for the per-user slice; `0` unlimited |
| `bandwidth_rate_kbps` | nginx HTTP `limit_rate` per response in KiB/s; `0` unlimited |

The helper writes one root-owned drop-in per user with non-zero limits at
`/etc/systemd/system/user-<uid>.slice.d/50-r3panel.conf`. It uses systemd's
standard per-user slice name derived from the stable numeric `users.id` UID, so
renaming a username never renames the slice or its policy file. `MemoryMax` is
paired with `MemorySwapMax=0` so the memory ceiling cannot be bypassed through
swap. A user with every slice field set to `0` has no generated slice drop-in.

The static Dufs/files templates do not hard-code a custom slice. The helper
writes per-instance drop-ins at
`/etc/systemd/system/r3panel-dufs@<username>.service.d/50-r3panel.conf` and
`/etc/systemd/system/r3panel-files@<username>.service.d/50-r3panel.conf`
containing `[Service] Slice=user-<uid>.slice`. Limit changes enqueue assigned
users; the helper rewrites or removes drop-ins, runs one `systemctl
daemon-reload`, applies runtime properties to an active slice (resetting
cleared limits), and restarts only per-user file units whose `Slice=` drop-in
changed (initial creation, migration, or rename). Deleted users' drop-ins are
removed on delete and uninstall cleanup; legacy v0.5.0
`r3panel-user-<username>.slice` files are pruned during reconcile and uninstall.
The helper only removes its own `50-r3panel.conf` file and an empty generated
directory; unrelated operator drop-ins are left untouched. Integration checks
the drop-in, kernel cgroup values, a second live limit update, and clearing all
limits.

On hosts with `pam_systemd` (standard on Debian/Ubuntu systemd installs),
SSH/SFTP sessions and the per-user manager already run in the same standard
`user-<uid>.slice`, so the drop-in limits apply to them without custom session
wrappers. Cron jobs are transient systemd units launched in the same slice by
the root cron dispatcher; their per-job `timeout`/`ulimit`/memory limits remain
extra guards. Shared PHP uses per-version FPM masters bounded by per-user pools;
isolated PHP selects per-user masters in the same slice/netns and is opt-in per
user/package via `php_mode=isolated`. App units and isolated PHP units always
join the user's slice and netns.

`bandwidth_rate_kbps` is emitted as a numeric `$r3panel_rate` entry (bytes/s)
in the generated nginx map and applied with `limit_rate $r3panel_rate;` in
hosted-site static and PHP locations. It is a per-connection nginx cap, not
kernel/tc aggregate shaping, so parallel connections can exceed the per-response
rate. Example:

```sh
r3panel package add starter --quota-mb 2048 --bandwidth-mb 50000 \
    --cpu-quota-percent 100 --memory-limit-mb 512 --io-weight 100 \
    --max-processes 64 --bandwidth-rate-kbps 1024 --default-php 8.2
r3panel user override shop --cpu-quota-percent 50 --memory-limit-mb 256 \
    --max-processes 32 --bandwidth-rate-kbps 512
```

## 16. Terminal UI and system reads

`r3panel tui` is a local operator interface for the same host and state
directory. It opens SQLite directly and calls the same in-process service
functions as the CLI; it never shells out to `r3panel` and never uses the HTTP
API. It requires an interactive terminal and drops from root to the state
directory owner like other CLI commands. Screens cover dashboard, users,
packages, domains, databases, SSH keys, cron, audit and queue/rename jobs.

Pressing `a` opens the action palette for the selected screen/row. It exposes
all CLI/API mutations: user add/password/role/disable/delete/rename/package/
overrides, package add/update/remove, domain add/update/verify/remove, key
add/remove, database add/remove/password toggle/rotate/reveal and backup
metadata, and cron add/update/enable/disable/remove. Forms use the same field
names as the local API JSON parameters; destructive/rotation actions require a
`[y]` confirmation. Every mutation is queued and audited exactly like the
CLI/API path. User shortcuts `s` start, `x` stop and `p` package picker remain.
The TUI is role-based: `v` switches from the root operator view to a read-only
user view for the selected hosting account (Users screen) or row owner, with
tenant-scoped Dashboard, Domains, Databases, Keys and Cron tabs; pressing `v`
again returns to the previous root screen. The header shows `[role root]` or
`[role user:<username>]`.
Parity is enforced by audit tests rather than a runtime contract framework:
the root `src/parity.rs` audit measures CLI/TUI mutation coverage against the
generated OpenAPI parameters, checks required/type/enum/boolean validation,
API handler allowed fields (including the login and password-change body
endpoints), nginx/config/schema consistency and intentional read/API-only
classification. The API suite probes unknown, required and every documented
optional field from the generated schemas, including nullable fields. TUI tests
open every screen's palette by key and verify every one of the 32 action kinds
is reachable. `tests/cli_parity.rs` drives the real CLI binary across every
command family and rejects unknown options/unexpected arguments on read/list
commands. `tests/behavioral_parity.rs` executes the same mutation flow through
API, CLI and TUI and compares normalized SQLite rows, audit records, queue ids
and presenter/read JSON. Run the focused summary with
`cargo test parity -- --nocapture`.

Golden-state parity normalization rules are deliberately narrow: fixture
absolute roots are replaced with `<ROOT>`; timestamps (`created_at`,
`updated_at`, `completed_at`, `verified_at`, `checked_at`, `failed_at`,
`password_rotated_at`) and audit row `id`/timestamp/actor are ignored;
generated random domain verification tokens/TXT values and password/secret
hashes are not compared; CLI/TUI local mutations have no authenticated panel
actor while API mutations record the root actor, so audit rows compare action,
target and detail. Everything else (both SQLite rows and presenter/read JSON)
is compared verbatim. WebUI actions/fields are also checked by the same root
parity audit (`web/src/actions.json` against the checked-in OpenAPI snapshot)
instead of creating a separate contract layer.

Navigation: `1`-`9` jump to screens, `Tab`/arrow keys switch, `Up`/`Down` or
`j`/`k` select, `a` actions, `r` reloads, `?` shows help and `q` quits. In a
form, type to edit, `Tab`/arrows move fields, Space toggles booleans,
Backspace deletes, `Enter` submits and `Esc` cancels.

The same read models are available non-interactively:

```sh
r3panel user bandwidth shop --json
r3panel status --json
r3panel audit 50 --json
r3panel metrics --json          # Prometheus text without --json
r3panel jobs --json
```


## 17. Web UI

The operator WebUI is compiled from `web/` (SolidJS + TypeScript + Vite) into
static assets and installed root-owned at `/usr/share/r3panel/web`. It is served
only by the dedicated panel HTTPS server on `:8443`; hosted-site `:80` blocks
never include it. Release packages include the built `web/` directory next to
`scripts/install.sh`; for a local source checkout build it first:

```
cd web
npm ci
npm run check        # parity, TypeScript, Vite production build -> web/dist
cd ..
sudo ./scripts/install.sh --web-dir web/dist
```

Node and npm are build-time tools only; the target host runs no Node service and
the panel still has no TCP listener. The WebUI calls the same-origin `/v1/` API
using the `__Host-r3panel` cookie and `X-CSRF-Token` from `/v1/auth/me`; HTTPS is
required because the cookie is `Secure`. Routes are role-separated and
username-scoped: root pages live under
`/root/<username>/{dashboard,users,users/<id>,packages,jobs,audit,metrics}` and
user pages under
`/user/<username>/{files,account,databases,domains,cronjobs,security}`. The
session role remains authoritative; `RoleLayout` verifies the URL username and
role against the session and canonicalizes mismatches, while legacy unprefixed
routes redirect to the matching role-prefixed URL. The account dropdown is a
multi-session switcher: every saved account opens its role URL in a new tab,
a root account appears as separate `Root` and `User` cards with distinct avatar
borders and badges, and Add account opens `/add-account` in a new tab. Admin-only
account controls (change role, set password, rename, delete, disable, assign
package, edit overrides) are rendered only on the root administration user
detail tab under `/root/<username>/users/<id>`; the `/user/<username>/account`
and limits tabs remain self-scoped read-only profile and usage views even when
the signed-in account has the root role. Because the role is part of the URL
and each saved account has its own HttpOnly cookie selected by the tab header,
a root account can keep both role views open in separate tabs and multiple
accounts can stay signed in in the same browser. Navigation items, account detail tabs
and add/create buttons use inline self-hosted SVG icons (including `+` icons on
add/create actions). The native
Files page (`/user/<username>/files`, with legacy `/files` redirect) talks to
the same-origin Dufs endpoints under `/files/<username>/...` with the panel
cookie; Adminer links (`/adminer/<username>/`) open the database dashboard from
the Databases page instead of reimplementing SQL browsing in the UI. The header
shows the root-configured brand from `GET /v1/branding` (title, description and
embedded SVG data URI logo by default), folds overflowing navigation items into
`… More`, puts self-service password change/theme/logout and (for root) role
switching in the user capsule menu, and switches to a bottom navigation bar on
mobile widths. Appearance follows the OS `prefers-color-scheme` palette by
default and can be pinned to System/Light/Dark from the user dropdown (stored in
browser local storage). The default shell/login and `/user/...` routes use the
Adminer blue-slate light/dark palette and a blue database-stack logo/favicon;
`/root/...` routes switch `data-role="root"` to load the green-slate operator
palette and hexagon mark so administrator and hosting dashboards stay visually
distinct without a recolor splash on user pages. A configured `brand_logo`
overrides both default marks. The account dropdown lists saved accounts in a
multi-session switcher (root accounts appear as separate Root and User cards
with distinct avatar borders and badges; every card opens in a new tab) plus
Add account (`/add-account`, opens in a new tab). Login stores each account
under its own HttpOnly `__Host-r3panel-a-<username>` cookie, while the first
login keeps the legacy primary `__Host-r3panel` cookie; tab requests select a
session with the non-secret `X-R3Panel-Account: <username>` header, and
Adminer/Files `auth_request` picks the cookie matching the tenant in the URL
(or a root cookie authorized for it). Optional user emails are
shown for Gravatars with an initials fallback; external Gravatar requests use
`referrerpolicy="no-referrer"` and are only made when an email is set.

nginx adds a strict CSP (`default-src 'none'; script-src 'self'; style-src
'self'; img-src 'self' data: https://secure.gravatar.com https://www.gravatar.com;
media-src 'self'; frame-src 'self'; font-src
'self'; connect-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors
'none'`), `X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`
to the static panel UI and JSON API. That CSP is intentionally not applied to
`/files/` or `/adminer/` directly: Dufs's built-in fallback UI and Adminer emit
their own inline-script pages/CSPs, while the native Files page only downloads
user files/media through same-origin fetch/`<img>`/`<video>`/sandboxed PDF frame.
`index.html` is `no-store`; hashed `/assets/` files are immutable for one year.
The SPA fallback serves `index.html` for client-side routes below `/v1/`,
`/files/` and Adminer.

OpenAPI source snapshot and frontend types are kept in lockstep:

```
cd web
PATH="$HOME/.cargo/bin:$PATH" npm run update:api   # refresh openapi.json + api-types.d.ts
npm run parity                                     # actions vs openapi.json
npm run typecheck                                  # tsc --noEmit
npm run build                                      # production dist/
```

The Rust parity test also fails if `web/openapi.json` differs from
`r3panel openapi`. Uninstall removes `/usr/share/r3panel/web` via the install
manifest.


## 18. Safe updates

Routine updates and latest-version checks are requested through the local CLI
or the root dashboard (root-only API) and executed by the privileged helper:

```sh
sudo r3panel update 0.9.1       # queue an unprivileged update job and return
r3panel update status           # latest job: status, stage, backup, error
r3panel update check            # queue a helper-backed latest-version check
r3panel update info             # current/latest version, check and latest job
r3panel update info --json
```

The root dashboard card (`GET /v1/update`, `POST /v1/update/check` and
`POST /v1/update` with `target_version` + `confirm:true`) uses the same
root-only control/service layer and polls once per second while a check or
update job is active. It shows the numeric progress percentage, stage label,
progress bar and a persisted terminal-style log console (schema v22
`update_jobs.percent` + bounded `update_job_logs` rows with timestamp, stage
and message). The panel never reaches the network itself: checks and updates
are unprivileged intent rows plus empty queue markers for the root helper.

`r3panel update` runs as the unprivileged `r3panel` state owner (root CLI
invocations drop privileges like other local commands). It validates `X.Y.Z`,
inserts one pending `update_jobs` row (schema v18; partial unique index allows
one pending/running job), writes an empty `/run/r3panel/queue/update.req`
trigger marker, audits `update.request` and returns. `update check` sets the
singleton `update_check` row (schema v21) to `pending`, audits
`update.check.request`, writes an empty
`/run/r3panel/queue/update-check.req` marker and returns. Only one update job
or check may be active at a time. The existing `r3panel-queue.path` starts
`r3panel-helper.service`, which drains pending tenant/rename work, reads the
pending check/job from SQLite, validates its state/version, claims it
(`running`/`started_at`), audits `update.check.start` or
`update.helper.start`, removes the marker and invokes the fixed worker:

```text
/usr/local/sbin/r3panel-update --check-latest
/usr/local/sbin/r3panel-update --helper-job <job-id> --version <X.Y.Z>
```

`--check-latest` is a read-only HTTPS GitHub releases query that prints the
highest published numeric version; the helper validates it as `X.Y.Z` and
records it (plus `checked_at` or bounded error text) with
`update.check.complete`/`update.check.failed`. For updates the helper drops
its database handle before spawning the worker. The worker verifies the signed
release, records progress stages, percentages and terminal log lines through
`r3panel update progress <id> <stage> [--percent N] [--message TEXT]`
(download, verify, extract, prepare assets, validate, quiesce, backup,
preflight, activate, migrate, restart), takes a root-only backup, preflights
migrations, activates, health-checks and automatically rolls back on failure,
then records the terminal job result via `r3panel update record` (stage,
backup directory, error) and audits. Markers contain no command, URL or path;
only validated state is read from SQLite, and the worker verifies artifacts
against the pinned release key.

The worker replaces only the control-plane artifacts:

- `/usr/local/bin/r3panel`
- `/usr/local/libexec/r3panel-helper`
- `/usr/local/sbin/r3panel-update`
- `/usr/share/r3panel/web` (static WebUI assets)

and runs `r3panel init` for database migrations. It does **not** edit
`/etc/r3panel/r3panel.conf`, nginx files, systemd units, sshd/PHP/MariaDB/cron
configuration or hosted user trees/databases, and it never restarts nginx,
php-fpm, MariaDB, cron, sshd, Dufs/files units or hosted-site units. While the
panel control plane is stopped briefly, hosted PHP/static sites continue to be
served; only panel-authenticated `/files/` and `/adminer/` auth checks pause
until the new panel passes its health check. The parent helper process stays
active while the worker runs; helper mode skips stopping/starting the helper
service and drains late tenant queue requests through the fixed helper `drain`
command. The helper service runs without a private mount namespace so its per-user
`/run/netns` bind mounts are visible to systemd units, while retaining
syscall/address/namespace filters and fixed-argv updater execution.

### Sources and verification

Every release publishes `SHA256SUMS` and an Ed25519 signature
`SHA256SUMS.sig`. The public key is pinned in the repository at
`scripts/release-key.pub.pem` and installed root-owned at
`/etc/r3panel/release-key.pub.pem` by `scripts/install.sh`. The updater
verifies the signature before doing anything, then verifies the target
package's SHA-256, rejects archive paths outside the expected top directory and
rejects symlinks/special files. HTTPS is required for downloads. There is no
checksum-only or unsigned path in the job flow.

Direct root-only worker commands remain available for staging, offline bundles
and rollback:

```sh
# verify a GitHub release package and print the plan without changing anything
sudo r3panel-update --version 0.9.1 --dry-run

# direct root-only GitHub update (no update_jobs row)
sudo r3panel-update --version 0.9.1

# offline/air-gapped update from a release package with sidecar SHA256SUMS/SHA256SUMS.sig
sudo r3panel-update --package ./r3panel-x86_64-unknown-linux-musl.tar.gz

# staging/custom trust anchor (root only)
sudo r3panel-update --package ./r3panel-x86_64-unknown-linux-musl.tar.gz \
    --trusted-key /path/to/release-key.pub.pem

# explicit rollback (restores newest or named backup)
sudo r3panel-update --rollback
sudo r3panel-update --rollback --backup /var/backups/r3panel/updates/<dir>
```

`--version` uses
`https://github.com/padidnet/r3panel/releases/download/v<version>`; use
`--base-url URL` for an HTTPS mirror. A local `--package` looks for
`SHA256SUMS` and `SHA256SUMS.sig` next to the tarball, or accepts explicit
`--checksums FILE --signature FILE`. Downgrades are refused unless
`--allow-downgrade` is passed; reinstalling the same version is allowed.
The staged binaries and helper must both report the requested version. The
worker is also invoked with `--helper-job ID --version V` by the helper; that
mode records the terminal job status and cannot be used with `--package` or
`--rollback`.

Release maintainers provision the Ed25519 private key as the
`R3PANEL_RELEASE_SIGNING_KEY` GitHub Actions repository secret (PEM text). The
release workflow fails closed if the secret is missing or if signing does not
verify against the committed `scripts/release-key.pub.pem`. The private key is
never stored in the repository or installed on hosts.

### Transaction sequence

1. The CLI records a pending update job and empty trigger marker; the queue
   path triggers the root helper. The worker takes a non-blocking `flock` on
   `/run/lock/r3panel-update.lock`; a second invocation fails cleanly.
2. It verifies the signed package, extracts it into a root-owned temporary
   directory, and checks both staged binary versions.
3. It stops `r3panel-queue.path` and `r3panel-helper.timer`, stops
   `r3panel.service`, and drains any pending tenant queue. In direct mode it
   stops/starts `r3panel-helper.service`; in helper-job mode the parent helper
   stays active and late queue work is drained by
   `/usr/local/libexec/r3panel-helper --config ... drain`. If the queue is
   still pending the update aborts and restores the original units.
4. It creates a root-only `0700` backup at
   `/var/backups/r3panel/updates/<UTC-timestamp>-<old>-to-<new>/` containing
   `state.db` (plus WAL/SHM when present), `secrets.key`, `r3panel.conf`,
   the install manifest, old binaries/updater, a WebUI tarball, and a `meta`
   file. Backups are never panel-readable.
5. It runs the new binary's `init` against a copy of state with a temporary
   config pointing at temporary state/run/user-root directories, as the
   `r3panel` state owner. A failed config parse or migration aborts before
   any live file changes.
6. It installs binaries/updater by same-directory rename, writes WebUI hashed
   assets before `index.html` and removes stale assets/files, records new
   paths in `/etc/r3panel/install-manifest`, and runs `init` on live state.
7. It starts `r3panel.service` and waits for `systemctl is-active`, the
   installed version, and `GET /v1/health` over `/run/r3panel/api.sock`
   (default 30 seconds; `R3PANEL_UPDATE_HEALTH_TIMEOUT` overrides for tests or
   slow hosts). It starts `r3panel-helper.service` in direct mode (skipped in
   helper-job mode) and restores whichever of the queue path/timer were active
   before the update.
8. Any failure after activation stops the new units, restores the backup
   atomically, restarts and health-checks the old release, and exits non-zero.
   The backup is kept for inspection. In helper-job mode the worker records
   `failed` with stage (`failed`, `rolled_back`, `rollback_failed`) and error
   via `r3panel update record`; the parent helper exits and the next trigger
   uses the installed helper binary. The newest five backups are retained.

### Explicit rollback

```sh
sudo r3panel update status
sudo r3panel-update --rollback                         # restore the newest backup
sudo r3panel-update --rollback --backup /var/backups/r3panel/updates/<dir>
```

Rollback uses the same lock/quiesce/restore/health-check path and restores the
old binaries, updater, WebUI, state database files, config and manifest from
the root-only backup. It does not touch nginx, php-fpm, MariaDB, cron, sshd or
Dufs/files units. `--purge-data` during uninstall removes
`/var/backups/r3panel`; without it, backups are preserved. A crashed helper
leaving a `running` job can be marked failed by root with `r3panel update
record <id> failed --error "reason"` before retrying.

### Scope limits

The updater is a control-plane updater, not a reinstaller. If a release
changes nginx directives (for example the first WebUI deployment on a host
installed from a pre-WebUI release), systemd units (including helper sandbox
paths), package requirements or host layout, run that release's
`scripts/install.sh` from the release package; it preserves recognized config
keys, creates its own pre-upgrade config backup, keeps existing non-empty
helper-generated nginx maps (`tenants.map`, `rewrites.map`, `tls.conf`) instead
of reseeding them, validates `nginx -T` and reloads nginx gracefully. Hosted
nginx/PHP-FPM/MariaDB/cron/SSHD/Dufs processes and scheduled cron jobs are not
restarted by the installer re-run; only the panel control-plane units quiesce
while host files are refreshed. The integration suite continuously probes a
hosted PHP+MariaDB site during signed update, rollback and an installer re-run
and fails on any non-matching response or changed hosted-service PID. After the
host layout is current, routine releases use `r3panel update <ver>`.
