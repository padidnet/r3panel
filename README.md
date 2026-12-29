# r3panel

A minimal, auditable shared hosting panel for PHP, static and long-running
applications. *r3* is short for **rock**: as few moving parts as possible.

One user is one hosting account:

- one panel login and one Unix uid/gid (`<username>`),
- one user-owned home (`/home/<username>`),
- zero or more domains mapped to PHP, static or app targets, with optional
  per-domain PHP settings/extensions and static/app sub-path routes,
- zero or more long-running apps (Python, Node.js, Lua, PHP, binary or custom
  command) running as systemd services inside the user's slice and private
  network namespace, with Composer deploys and sampled worker diagnostics,
- zero or more prefixed MariaDB databases (`<username>_<suffix>`, unix_socket
  auth plus optional per-database password users with encrypted
  secrets/rotation),
- feature-gated SFTP/SSH access, Dufs file manager/WebDAV, PHP (shared or
  isolated per-user pools), cron jobs and app hosting.

The panel is a **control plane only**. It has no network listener and no
capabilities; the operator API is JSON over a unix socket, proxied by nginx.
Privileged work is a separate `r3panel-helper` binary started by systemd, never
called by the server. HTTP, host routing, static files and FastCGI are delegated to
[nginx][nginx]; sandboxing and scheduling to systemd; isolation between users
to the kernel (uid, permissions, sockets, database grants). Per-domain HTTPS
can be enabled (`--tls-mode on|redirect`) and is issued/renewed by the root
helper through an operator-installed ACME client (`lego`, HTTP-01), while the
panel API itself stays offline; the installer also keeps an ACME HTTP-01
webroot and deploy hook for the panel certificate recipe.

[nginx]: https://nginx.org

The username is the immutable login and OS identity, used for the Unix account,
home (`/home/<username>`), runtime paths, systemd units, SSH keys and database
prefix (`<username>_<suffix>`). The numeric id remains the internal Unix
uid/gid and relational key. An optional `display_name` is the only label that
can change. Every per-user object follows one naming contract, built only in
`src/names.rs`.

## Status

Early. This repository contains the state model (SQLite + WAL), identity,
quota and path rules, naming, a CLI and a unix-socket JSON API:

```
r3panel init
r3panel doctor
r3panel user add shop --php 8.2 --quota-mb 2048     # prompts for the password
r3panel user start shop
r3panel user stop shop
r3panel user delete shop --yes
r3panel user list
r3panel user display-name shop "Store Inc"
r3panel user email shop "shop@example.com"
r3panel user role shop user
r3panel package add starter --quota-mb 2048 --max-domains 2 \
    --max-databases 2 --max-apps 2 --php-mode isolated \
    --cpu-quota-percent 100 --memory-limit-mb 512 --max-processes 64 \
    --bandwidth-rate-kbps 1024 --default-php 8.2
r3panel user add blog --package starter            # inherits package limits
r3panel user package shop starter                   # preserve explicit overrides
r3panel user override shop --quota-mb 4096          # per-user exception
r3panel user overrides shop                         # effective limits + overrides
r3panel user stop shop
r3panel user rename shop store --confirm    # admin maintenance, backup + rollback
r3panel key add shop laptop 'ssh-ed25519 AAAA... user@host'
r3panel key list shop
r3panel domain add shop shop.example.com --web-path public_html --tls-mode redirect
r3panel domain add shop static.example.com --static --web-path public_html/dist --spa
r3panel domain add shop app.example.com --app bot
# create the printed _r3panel TXT record for each domain, then:
r3panel domain verify shop.example.com
# only after verification, point A/CNAME at the zone
r3panel domain list
r3panel domain route add shop shop.example.com /api/ --app bot
r3panel domain route add shop shop.example.com /assets/ --static --web-path public_html/assets
r3panel domain route list shop shop.example.com
r3panel app add shop bot --runtime python --command 'python3 app.py' --port 3000
r3panel app update shop bot --env-json '{"MODE":"prod"}'
r3panel app start shop bot
r3panel app restart shop bot
r3panel app logs shop bot --lines 50
r3panel app list shop
r3panel php versions             # installed PHP versions and global extension baseline
r3panel database add shop shopdb --password-user
r3panel database rotate shop 1
r3panel database password shop 1
r3panel database backup-add shop 1 nightly --size-bytes 4096 --status verified
r3panel backup list shop
r3panel backup create shop
r3panel backup restore shop --backup-id 1 --confirm
r3panel backup restore shop --archive-path imported-export.tar.gz --confirm
r3panel cron add shop '*/5 * * * *' 'php /home/shop/public_html/cron.php'
r3panel cron update shop 1 --timeout 120 --enable
r3panel token add shop --name deploy --scope files:read --scope files:write
r3panel token list shop            # scoped API tokens for automation
r3panel user bandwidth shop        # current-month transfer usage and limit
r3panel user usage shop            # disk, database, quota, CPU/memory/tasks/IO usage
r3panel app diagnostics shop bot   # worker state, restarts, backoff, log tail and deploy status
r3panel user suspend shop --reason "abuse report"
r3panel user resume shop
r3panel user totp-status shop      # TOTP enrollment and remaining recovery codes
r3panel notification list shop     # per-user inbox (list/read)
r3panel status                     # panel counts, queue and schema
r3panel audit 50                   # recent audited actions
r3panel metrics                    # Prometheus text; --json for throttle + operational counters
r3panel jobs                       # queue ids and active rename jobs
r3panel tui                        # local terminal UI over the same service layer

# The first root user is also a hosting user. On a terminal the CLI prompts
# twice like passwd/adduser; for scripts pipe one password line on stdin.
sudo r3panel user add siteadmin --role root
r3panel serve
```

User commands accept either a username or numeric id (Linux-style usernames are
the default in documentation). `user add` and `user password` prompt twice with
hidden input on a terminal; non-interactive scripts pipe one password line on
stdin. Reserved OS/service names (`root`, `admin`, daemons, `r3panel_*`) cannot
be usernames; use an ordinary login with `--role root` for an administrator.
`user add --allow-weak-password` explicitly bypasses only the 12-character
minimum for legacy/import accounts (audited; default policy is unchanged). Add
`--json` to `init`, `doctor`, and `user`, `package`, `domain`, `key`,
`database`, `cron`, `status`, `audit`, `metrics` or `jobs` commands for
automation; errors are emitted as `{"error": "..."}` on stderr when `--json` is
present. `doctor` exits non-zero if any check fails. `tui` is local-only, uses
the same in-process service functions as the CLI, and refuses a non-interactive
terminal. Its action palette (`a`) exposes every CLI/API mutation through
forms with the same parameter names as the local API, measured by a parity
test against the generated OpenAPI document.

`r3panel serve` listens on `/run/r3panel/api.sock` (mode `0660`,
`r3panel:r3panel-web`). nginx proxies `/v1/` from an operator-owned TLS host;
there is no TCP listener in the panel. Logins use argon2id, hashed 256-bit
session tokens, a `__Host-` cookie and a per-session CSRF token. Login failures
are throttled per username and source address (IPv6 /64) in SQLite across
restarts. Scoped API tokens (`r3panel token ...` or `/v1/auth/tokens` from a
password session) are separate hashed `r3t_...` secrets for third-party
automation: `Authorization: Bearer` for the JSON API and Basic
`username:<token>` for Dufs/WebDAV file automation, with explicit
`files:*`, `account:*` and `admin:*` scopes, optional expiry and immediate
revocation. Users manage only their own hosting account and can change their
own password; `root` sees all, manages users and their resources, and can read
aggregate throttle counters and capacity gauges (usage snapshots,
disk/database totals, apps, active deployments/backups, API requests) at
`/v1/metrics`; the same identity-free counters are exported as Prometheus
gauges at `/v1/metrics/prometheus`. Hosted sites are protected by per-host
nginx connection/request-rate limits and bounded request timeouts so one tenant
under load cannot exhaust the panel or neighbour tenants (`scripts/load-test.sh`
provides the bounded load smoke used by integration). Optional
per-user TOTP two-factor authentication (`/v1/auth/totp`, authenticator code at
login, one-use recovery codes, password+code re-auth to disable; HTTP Basic is
rejected while enabled) and a per-user notification inbox
(`/v1/auth/notifications`) are available for all accounts. Production
cookies are `Secure`, so the API must be reached over HTTPS. The OpenAPI 3.0
document is served at `/v1/openapi.json`.

`init` creates the panel directories and database, normalizes the modes of
existing state, runtime, queue and user-root directories, and sets the
database file to `0600`. `init --json` reports each directory's resulting octal
`mode` plus `created`/`normalized` flags, and the `database_mode`.
`doctor --fix` creates missing panel-owned paths (state, runtime, queue) and
the database with the current schema, and restores the same modes (`0750` state,
`0751` runtime, `0700` queue, `0711` user root, `0600` database). It
deliberately does not create the user root, the nginx map, or any other
routing configuration; a missing map still fails the run until an operator
installs it.

The queue contract and the privileged reconciler are implemented: `user add`
writes a request, systemd starts `r3panel-helper`, and the helper converges the
Unix user, home, quota, MariaDB unix_socket account, database grants, PHP
shared/isolated configuration, app units, cron dispatcher include and wrappers,
root-owned SSH authorized keys, feature-gated group/shell/lock access, the
user's network namespace/veth/nftables rules and Dufs/socket units. Users get
SFTP over OpenSSH `internal-sftp` through the static `r3panel-sftp`/`r3panel-ssh`
group gates (no per-user `Match User` blocks), password authentication
synchronized to `/etc/shadow` through a one-time root-helper `chpasswd` handoff
(or key-only when `ssh_password_auth = false`), optional public keys, a Dufs web
file manager/WebDAV endpoint (session cookie or Basic credentials checked by
the panel API), custom-named databases, and cron jobs scheduled by the standard
cron daemon and dispatched through root-owned wrappers into transient systemd
units inside `user-<uid>.slice` with per-job timeout/memory limits and output
logs. Stopping a user disables web/PHP/apps/cron but leaves enabled SFTP, Dufs
and databases available; feature gates disable SFTP, shell, PHP, WebDAV, cron
or app hosting per package or per-user override.

Domains bind a verified host to a `php`, `static` or `app` target; optional
per-domain PHP settings/extensions and sub-path routes to apps/static
directories are carried in the same data-only nginx maps and validated by the
helper. `r3panel-helper boot` restores volatile runtime directories,
readiness, network namespaces, cron wrappers and the root cron include before
php-fpm/nginx start.
Adminer is served root-owned through the user's PHP-FPM pool with a passwordless
wrapper that pins the login to `<username>` and a self-hosted r3panel stylesheet
theme loaded without modifying upstream Adminer.
Full account backups are queued as helper jobs: `backup create` archives home
files (excluding `.r3panel`) plus every active database into a tar.gz under
`<home>/.r3panel/backups/` with a manifest, SHA-256 checksum and size; restore
or import from an uploaded archive validates the manifest/listing, restores
files as the tenant uid, and imports SQL through the tenant's own MariaDB
account. Archives count against the user's quota and require the same username
for cross-install imports.

The nginx map generator and the static site block
are embedded by `scripts/install.sh` and installed at `/etc/nginx/r3panel/site.conf`: a stopped user is a clean 503 via the readiness file.

Routine control-plane updates are requested through the local CLI:

```sh
sudo r3panel update 0.9.1     # queues an unprivileged update job
r3panel update status         # latest job state, stage, backup and error
```

The CLI runs as the unprivileged panel state owner, records one pending
`update_jobs` row, writes an empty `/run/r3panel/queue/update.req` trigger marker and
returns. The systemd path unit starts the root `r3panel-helper`, which drains
tenant work, atomically claims the job, closes its database handle and runs
the fixed-argv root worker `/usr/local/sbin/r3panel-update --helper-job <id>
--version <version>`. The worker verifies the signed release manifest against
the pinned Ed25519 key, replaces only the panel/helper/updater binaries, static
WebUI and root-owned Adminer wrapper/theme plus the latest digest-verified
Adminer and Dufs files, backs up state and binaries under
`/var/backups/r3panel`, preflights migrations on a state copy, restarts only
the r3panel control-plane units, checks `/v1/health`, records the job result
and rolls back automatically on failure. nginx, PHP-FPM, MariaDB, cron, sshd,
Dufs/files units and hosted sites are never restarted. Direct `r3panel-update` remains available for root-only
offline packages, dry runs and explicit rollback. See
[docs/deployment.md](docs/deployment.md#18-safe-updates).

The static operator WebUI is built from `web/` with SolidJS, TypeScript and
Vite into `web/dist` and installed root-owned at `/usr/share/r3panel/web`.
nginx serves it only from the dedicated panel HTTPS server on `:8443` with a
strict CSP and no inline scripts/styles; the browser calls the same-origin
`/v1/` API with the `__Host-r3panel` cookie and CSRF token. The responsive top
header uses embedded/root-configured branding from `/v1/branding`, folds
overflowing navigation into `… More`, separates role/username-scoped views
(`/root/<username>/...` administration and `/user/<username>/...` hosting
account pages) with clickable Root/User entries in the root user capsule menu,
keeps account/password/logout in the user capsule menu, and switches to bottom
navigation on mobile. The default shell and user view use the Adminer blue-slate
palette; root administration loads the green-slate operator palette and hexagon
mark only for `/root/...`, while the user view uses a distinct blue
database-stack logo/favicon unless a custom `brand_logo` is configured. The
dropdown includes a multi-account switcher with Root/User cards for root
accounts, Add account, and SVG icons on theme/logout/menu actions. Node/npm are
build-time tools only: the host runs no Node process and no WebUI backend.
Release packages bundle the built assets, and `scripts/install.sh --web-dir
DIR` supports local builds. User navigation and detail tabs are feature-gated
from effective limits (Dufs/WebDAV Files, Domains, Apps, Databases, Cron,
Adminer/PHP), and the Apps page/panel plus domain target/INI/extension/route
controls mirror the CLI/API. WebUI actions are checked against
`web/openapi.json` and the generated OpenAPI document. See
[docs/design.md](docs/design.md).

## Build

Releases are static musl binaries built by GitHub Actions:

```
cargo build --release --target x86_64-unknown-linux-musl
```

Build and test the static WebUI locally with Node 22 and the locked npm
dependencies (Node is never required on the target host):

```
cd web
npm ci
npm run check        # parity, tsc --noEmit, vite build
# refresh the checked-in OpenAPI snapshot and generated types after API changes:
PATH="$HOME/.cargo/bin:$PATH" npm run update:api
```

Release tags are signed with an Ed25519 key pinned in
`scripts/release-key.pub.pem`; the private key is provided to release CI as the
`R3PANEL_RELEASE_SIGNING_KEY` repository secret. Releases fail closed when the
secret is missing or does not match the pinned public key. Numeric `vX.Y.Z`
tags publish stable releases and rebuild the browser demo on GitHub Pages;
tags with a pre-release suffix (`vX.Y.Z-rc.1`) publish GitHub pre-releases and
skip the demo deployment until the release is promoted.

## Documentation

- [docs/design.md](docs/design.md) — architecture, identity, roles, domains, quotas and ADR decision records.
- [docs/deployment.md](docs/deployment.md) — install/uninstall, configuration, TLS, API and operations guide.
- [docs/security.md](docs/security.md) — threat model, privilege surface, invariants.
- [docs/audit.md](docs/audit.md) — invariant-to-code map, attack-class checklist, findings log.
- [TODO.md](TODO.md) — focused resource-isolation and operational follow-ups.
- [CHANGELOG.md](CHANGELOG.md) — release notes and compatibility notes.

## Non-goals

No DNS or zone management, no certificate authority, no billing, no mail, FTP,
resellers or package hierarchies, no plugin system, no multi-server
orchestration, no Git-based deployment in v1, no unauthenticated public file
CRUD API. Per-domain TLS delegates issuance to the configured external ACME
client (`lego`) rather than implementing ACME in the panel; wildcard
certificates require DNS-01 and are not managed yet. Schema v16 adds scoped hashed API tokens for third-party automation
(including Dufs/WebDAV access gated by `files:read`/`files:write`); schema v17
adds package/override resource limits under systemd's standard
`user-<uid>.slice` (`cpu_quota_percent`, `memory_limit_mb`, `io_weight`,
`max_processes`), cron dispatch into transient slice units, nginx HTTP rate
shaping (`bandwidth_rate_kbps`), and persistent helper-run observability state;
schema v18 adds local unprivileged `update_jobs` consumed by the root helper;
schema v19 adds the optional normalized user `email`; schema v23 adds
per-domain TLS mode/status/expiry/error metadata for ACME issuance and HTTPS
redirects;
schema v25 adds per-database byte sizes, per-user usage snapshots and combined
home+database quota enforcement (over-quota databases become recovery-only);
schema v26 adds the `php` app worker runtime, helper-sampled app status and
Composer deployment jobs;
schema v28 adds scheduled/off-host backup metadata (`backup_schedule_hours`,
`backup_offsite_dir`, `backup_offsite_keep`, `offsite_path`) and sealed custom
TLS certificate import (`tls_source`, `domain_custom_tls`) for hosted domains;
app logs live under root-owned `app_log_dir` and apps remain trusted-account
shared-kernel code (not containers/VMs). See `docs/operations.md` for host
hardening, patch cadence, backup restore drills, monitoring/on-call and the
`scripts/import-cpanel.sh` cPanel migration helper.

schema v27 adds the `suspended` lifecycle state, TOTP two-factor auth
(sealed secret, hashed one-use recovery codes, login replay protection) and a
per-user notification inbox;
schema v15
adds monthly nginx-attributed bandwidth accounting, retention pruning, the
helper log cursor and an optional HTTP-only over-limit marker; schema v14 adds flat hosting
packages with per-user overrides while keeping effective quota/inode/PHP values
on the user row for helper compatibility. Schema v13 adds
an explicit admin-only username rename maintenance job with backup and rollback;
schema v12 added optional per-database password users with encrypted
secrets/rotation and database backup metadata; schema v11 made the immutable
username the OS/path/database identity (`/home/<username>`,
`<username>_<suffix>` databases, configurable `php_versions`); schema v10 added
per-domain PHP versions and cron job limits/logs, and v9 was the earlier
breaking hosting-user model change. CI includes a real integration job running
nginx, php-fpm, MariaDB, systemd, cron, Dufs and Adminer against the installed
units, plus package/limits and CLI/TUI parity checks.

## License

MIT.
