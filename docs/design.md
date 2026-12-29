# Design

## What this is

A minimal shared hosting panel for PHP applications. One instance manages one
server; there is no notion of a zone, region or cluster in the core.

- **User** = one hosting account: a home, PHP pools, zero or more domains and
  databases, and a scheduler, isolated from every other user.

## Goals

1. Host many PHP applications on one host with real isolation between users.
2. Keep the public request path out of the panel: nginx terminates HTTP and
   speaks FastCGI; the panel never parses public HTTP.
3. Delegate privilege, sandboxing, scheduling and filesystem quotas to systemd
   and the kernel; keep the panel unprivileged and small.
4. Be auditable: one configuration file, one SQLite database, flat modules, no
   generated code, no shell.
5. Stay out of adjacent businesses: no DNS, no zone model, no certificate
   authority, no billing.

## Non-goals

- DNS management, zone concepts, registrar or billing integrations.
- Certificate authority/zone logic in the core. Per-domain HTTP-01
  certificates are orchestrated by the root helper through an external `lego`
  binary; wildcard DNS-01 and a built-in ACME client remain out of scope.
- Mail, FTP, resellers, package hierarchies, one-click installers.
- Multi-server orchestration.
- Git-based deployment in v1.
- An unauthenticated public file API. (Scoped API tokens can authorize the
  existing panel-gated Dufs/WebDAV route; Dufs has no separate token store.)
- Non-PHP runtimes.

## Components

| Component | Responsibility | Privilege |
|---|---|---|
| **r3panel** | state, operator API, orchestration | unprivileged, `AF_UNIX` only, no network |
| **WebUI** | static browser application calling `/v1/` on the panel origin | browser only; nginx serves root-owned static files, no runtime Node |
| **r3panel-helper** | the only privileged entry point: users, trees, pool files, map reload, grants, quotas, bandwidth tally, purges | root, `libexec`, started only by systemd |
| **nginx** | HTTP, host routing, static files, FastCGI | binds 80 (and 443 if the operator supplies TLS) |
| **php-fpm** | user PHP execution | root master, per-pool uid drop |
| **MariaDB** | user databases | unix socket |
| **OpenSSH** | user SFTP over `internal-sftp`, parent chroot | root daemon, user session uid |
| **Dufs** | feature-gated per-user web file manager and WebDAV over a Unix socket | user uid, `r3panel-dufs@<username>.service` when `webdav_enabled` |
| **cron** | root cron include dispatches transient systemd units from SQLite | user uid inside `user-<uid>.slice` |
| **systemd** | cron timers, Dufs/file socket units, sandboxing, config reload, purge timer | PID 1 |
| **kernel** | uid/GID isolation, socket permissions, quotas | — |

The core generates plain HTTP server blocks plus a helper-generated
`generated/tls.conf` for verified domains with an active certificate. Manual
operator TLS includes remain possible on top of that. Per-domain certificates
are stored root-only under `<tls_domains_dir>/<sha256(host)>/` and are issued or
renewed via the configured ACME client (`lego`) with fixed argv; the panel
stores only desired mode/status/expiry metadata.

## Control-plane units

| Unit | Role |
|---|---|
| `r3panel.service` | unprivileged JSON API on a unix socket; nginx serves the static UI on the panel HTTPS server |
| `r3panel-helper.service` | one-shot root run: drain the queue, purge expired users, reload nginx/php-fpm |
| `r3panel-queue.path` | starts the helper when a request file appears |
| `r3panel-helper.timer` | hourly trigger: bandwidth accounting, queue backstop and purge |
| `r3panel-dufs@.service` | per-user Dufs on the private backend socket, enabled by `webdav_enabled` |
| `r3panel-files@.socket` / `r3panel-files@.service` | public `files.sock` owned root:`r3panel-web`, bridged on demand by `systemd-socket-proxyd` |
| `r3panel-app-<username>-<app>.service` | helper-generated long-running app unit in the user slice/netns |
| `r3panel-php-<username>-<ver>.service` | helper-generated isolated per-user PHP-FPM master |

The helper is never called by the panel. The panel writes a user id into
`/run/r3panel/queue` and sets the desired state in SQLite; systemd starts the
helper, which reads the authoritative row, converges the system, reloads
nginx/php-fpm if needed, and exits. There is no daemon and no command interface
an attacker could widen.

The helper's sandbox has four deliberate, documented exceptions:

| Exception | Reason |
|---|---|
| `AF_INET AF_INET6` | `nginx -t` creates listening sockets |
| `/var/log` writable | `php-fpm -t` opens its error log |
| `RestrictSUIDSGID=no` | user trees are setgid (`2750`) so new files inherit the `r3panel-web` group |
| `/run/r3panel` mode `0751` | users must traverse to their cron wrapper; per-user runtime dirs are owner-traversable `0510` and not user-writable |

## Request path

```
internet :80[/:443]
  → nginx            host → user via map, private paths
  → FastCGI unix     /run/r3panel/<username>/web.sock
  → php-fpm pool     user=<username>
  → user app       /home/<username>/…
```

The panel is not in this path.

## Tenancy model

| Field | Meaning |
|---|---|
| `id` | immutable numeric key, `20000`-`59999`; also the Unix uid and gid |
| `username` | immutable login/OS identity; lowercase `[a-z][a-z0-9_]{2,31}`, unique |
| `display_name` | optional changeable human label (at most 64 printable chars) |
| `root` | `<user_root>/<username>`, derived, never caller-supplied; helper rejects stored mismatches |
| `php` | a configured PHP version |
| `state` | `starting`, `running`, `stopping`, `stopped`, `deleting`, `deleted`, `error` |
| `quota_mb`, `quota_inodes` | effective filesystem quota (package/override materialized) |
| `package_id` | optional flat hosting package |
| `user_overrides` | nullable per-user limit/PHP exceptions; absent means inherit |

Isolation layers, each enforced by something we do not write:

| Layer | Mechanism |
|---|---|
| filesystem | user tree owned `<username>:r3panel-web`, mode `2750` (setgid) |
| process | php-fpm pool with `user=`, `group=`, `open_basedir` |
| socket | `web.sock` owner user, group `r3panel-web`, `0660`; `files.sock` root, group `r3panel-web`, `0660`; Dufs backend in user-private `0700` `dufs/` directory |
| SFTP | OpenSSH `internal-sftp` chrooted to root-owned `/home`, start directory `/<username>`, root-owned `AuthorizedKeysFile`, password auth (`ssh_password_auth = true`) plus optional public keys |
| file access | Dufs as user uid over Unix socket; nginx `auth_request` cookie or Basic panel auth; no Dufs `--auth`, no symlink escape |
| database | one database, one account, grants scoped to it |
| scheduler | static systemd unit with `User=`, environment-file paths, `ProtectSystem=full`, `NoNewPrivileges`, `MemoryMax`, `TasksMax` |
| panel data | `user_id` on every row, one authorization check |

## Identity

The panel login and hosting account are the same user and share one rule:

- the **username is immutable** and is the OS account, home (`/home/<username>`),
  runtime directory, systemd unit instance, SSH key name and database prefix;
- the numeric `id` is an internal, never-reused Unix uid/gid and relational key;
- the optional **`display_name`** is the only changeable human label.

Renaming a username would move a home, chown files, rewrite grants and SSH
configuration, so it is not self-service; an explicit admin maintenance
operation with backup/rollback: root queues it only for a stopped user
(`POST /v1/users/{user_id}/rename` with `confirm:true`, or `r3panel user rename
<id> <new> --confirm`). The root helper snapshots state.db, secrets.key, the
home tree, authorized_keys and SQL dumps under root-only
`<state_dir>/rename-backups/`, then migrates the OS account/group, `/home`
path, PHP pools, sshd keys, Dufs/files units, MariaDB databases/grants and
re-encrypted secret AAD atomically. A failure before the state commit rolls the
external changes back; a cleanup failure after commit is retried. Normal users
cannot request renames, and mutations are rejected while a job is active.
`user display-name <username> <label>` only edits the display label.

## Deletion

```
running → deleting → (purge after 7 days) → gone
```

Deletion is soft. `deleting` refuses requests and cron immediately; the tree is
moved aside and the database kept for seven days so an operator can change their
mind. A systemd timer purges expired users. Ids and uids are never recycled.

## Packages and limits

Hosting packages are flat named limit sets, not reseller or nesting models.
A package carries `quota_mb`, `quota_inodes`, `bandwidth_mb`, `max_domains`,
`max_databases`, `max_ssh_keys`, `max_cron_jobs` and `default_php`; `0` means
unlimited. A user has at most one package plus a `user_overrides` row of
nullable exceptions. Resolution order is override, then package, then the
user's current effective value when no package applies. Effective quota,
inode and PHP values are materialized on `users` so the privileged helper and
older consumers keep one source of truth.

Package updates propagate inherited values to assigned users and enqueue them;
explicit overrides survive. Package assignment preserves explicit overrides,
and clearing a package keeps overrides/current effective values rather than
silently resetting quota. Packages assigned to users cannot be deleted.
Domain/database/key/cron creation enforces the effective count limits in the
shared control service, so CLI, API and TUI behave identically. `bandwidth_mb`
is a monthly MiB transfer allowance (`0` unlimited). The helper tallies the
JSON nginx bandwidth log per UTC calendar month, attributing hosted domain
HTTP/HTTPS traffic and `/files/<username>/` WebDAV requests to users. Helper
audits record warnings at `bandwidth_warn_percent` (default 80%) and limit
transitions. With `bandwidth_policy = http_limit`, an over-limit user gets a
separate runtime marker that makes hosted HTTP/HTTPS return 503; the user
lifecycle, SFTP, databases, files service, panel API and login remain
available. Raising the limit, clearing an override or entering a new month
clears the marker on the next helper run. There is no network-level speed
shaping and no outbound email notifier.

## Users and roles

| Role | Can do |
|---|---|
| `root` | manage all hosting users and panel accounts, packages, overrides and root-only system reads |
| `user` | self-scoped access to their own hosting account and resources |

Schema v9 merged the panel login with the hosting account (ADR-042), so there
is one immutable username per user and no separate tenant-assignment table. A
read-only role remains an additive future change.

## Naming

`r3panel` is the service namespace; the immutable username is the user object.
[`src/names.rs`](src/names.rs) is the only place that builds these strings:

| Object | Pattern | Example |
|---|---|---|
| file tree | `<user_root>/<username>` | `/home/shop` |
| runtime dir | `<run_dir>/<username>` | `/run/r3panel/shop` |
| FastCGI socket | `/run/php/php<php>-fpm-<username>.sock` | `/run/php/php8.2-fpm-shop.sock` |
| public files socket | `<run_dir>/<username>/files.sock` | `/run/r3panel/shop/files.sock` |
| Dufs backend socket | `<run_dir>/<username>/dufs/dufs.sock` | `/run/r3panel/shop/dufs/dufs.sock` |
| authorized_keys file | `<authorized_keys_dir>/<username>` | `/etc/r3panel/ssh/authorized_keys/shop` |
| isolated PHP config | `/etc/r3panel/php/<username>-<php>/conf.d` | `/etc/r3panel/php/shop-8.2/conf.d` |
| netns / veth | `r3panel-<username>`, `r3h<uid>`/`r3n<uid>` | `r3panel-shop`, `r3h30000`/`r3n30000` |
| app log | `<app_log_dir>/<username>/<app>.log` | `/var/log/r3panel/apps/store/bot.log` |
| app unit | `r3panel-app-<username>-<app>.service` | `r3panel-app-shop-bot.service` |
| Unix user / group | `<username>` | `shop` |
| database | `<username>_<suffix>` | `shop_db` |
| database user | `<username>` | `shop` |
| cron schedule | `/etc/cron.d/r3panel` root dispatcher line + `/run/r3panel/<username>/cron/<job>` wrapper | `--unit=r3panel-cron-30000-1`, `--slice=user-30000.slice` |
| Dufs service | `r3panel-dufs@<username>.service` | `r3panel-dufs@shop.service` |
| files proxy | `r3panel-files@<username>.socket` / `.service` | `r3panel-files@shop.socket` |
| Shared PHP pool | `<pool_dir>/<username>.conf` | `/etc/php/8.2/fpm/pool.d/shop.conf` |
| Isolated PHP unit | `r3panel-php-<username>-<php>.service` | `r3panel-php-shop-8.2.service` |
| web group | `r3panel-web` | — |
| SSH groups | `r3panel-sftp`, `r3panel-ssh` | — |

No module may concatenate these names itself. Database suffixes are validated
by the panel and stored as the full `<username>_<suffix>` name.

## Lifecycle

```
(absent) → starting → running ⇄ stopping → stopped
                 ↘ error (requires operator action)

running | stopped | starting | stopping | error → suspended → stopped
running | stopped → deleting → deleted → (retention) → gone
```

- `running` is the only state in which nginx routes requests and the cron timer
  is enabled.
- `stopped` disables the cron timer and removes the php-fpm pool and readiness
  file, so web requests fail closed with a clean 503. File access (SFTP and
  Dufs/WebDAV) and database access intentionally stay available while stopped.
- `suspended` blocks web (host excluded from maps), files/SFTP, PHP/apps,
  cron, panel sessions/logins and database grants for both the tenant and its
  database password accounts. `resume` returns to `stopped` so the operator
  must explicitly start the account; the last active root cannot be suspended.
- Transitions are idempotent and recorded in SQLite inside a transaction.
- A failed provisioning step runs its inverse steps and ends in `error`.

## Queue and reconcile

The panel and the privileged helper share a file-based contract:

| Property | Rule |
|---|---|
| location | `<run_dir>/queue/`, mode `0700`, owned by the panel user |
| name | `<user id>.req`, decimal id inside the user range |
| content | the id and a newline, at most 64 bytes |
| type | regular file only; symlinks, directories and other names are ignored |
| write | temporary name, `fsync`, then atomic rename |
| meaning | no command: the helper reads the desired state from SQLite |
| duplicates | coalesce: the same id is the same file name |

`systemd` starts `r3panel-helper reconcile` when the directory changes. The
helper drains every request, converges the user, removes the request, and
continues. A failure marks the user `error`, keeps the detail in the journal,
and lets the operator retry with `user start`. After the drain it reloads
nginx if routing changed and purges expired users, so the same service also
serves the daily timer.

The operator CLI surface is broader (`r3panel help`); lifecycle commands include
`user add`, `user start`, `user stop`, `user delete --yes`, `user role`,
`user display-name`, package/override management, database backups, domains,
keys, cron, system reads and the local TUI.

## Scheduler and cron dispatch

The standard `cron` daemon remains the scheduler, but it no longer executes
tenant commands directly under `cron.service`. Jobs live in SQLite
(`cron_jobs`); the helper validates schedule, command, timeout and memory again
and renders one root-owned include at `/etc/cron.d/r3panel`
(`cron_include`). Each enabled job line invokes `systemd-run` (`systemd_run_bin`)
with a fixed argv: a unique transient unit
`r3panel-cron-<uid>-<job-id>.service`, `Slice=user-<uid>.slice`, the tenant
username/group, working directory and `HOME`/`USER`/`LOGNAME`, and the
root-owned wrapper at `/run/r3panel/<username>/cron/<job-id>` executed through
`/bin/sh`. The command runs as the owning uid, never root. Running users get
their enabled jobs; stopped users' lines are removed and deletion cleans them
up. The transient unit name prevents overlapping runs, `--collect` forgets
completed units, and the wrapper keeps `timeout(1)`, `ulimit -v` and
`/home/<username>/logs/cron/<job-id>.log` timestamps. When the include first
appears the helper clears legacy per-user crontabs; `/run` wrappers and the
include are reconciled after boot and every convergence. `%` in configured
paths is escaped for cron syntax, and only validated numeric/user fields enter
the fixed root line. Long-running polling daemons are not a shared-hosting
model; use cron/webhooks or an external worker.

## Domains

A user has **zero or more domains**. The core has no concept of a zone and
does not create `<username>.<zone>` names; an external control plane may add one
through the API as a bootstrap, but that is not default behaviour.

Domains are validated (`[a-z0-9-]` labels, two or more, punycode only) and
stored as host → user with a target kind (`php`, `static` or `app`), relative
web path, per-domain PHP settings/extensions, SPA fallback or app/port target,
and optional `domain_path_routes` sub-path routes to apps/static directories.
The panel only records validated desired state; the **root helper** renders the
data-only nginx `map`s (verified hosts, kinds, roots, sockets, proxies, SPA
flags, PHP_VALUE, readiness/bandwidth markers, Adminer sockets and route
match/suffix/kind/proxy/root maps) after re-validating every row, and rewrites
them on reconcile. Route matching is longest-prefix first and precedes the
domain's main target; static routes strip the prefix under the route web_path,
app routes preserve the request URI/query. Feature gates (`max_domains`,
`php_enabled`, `max_apps`, PHP mode, per-domain extension policy) are resolved
in the shared control service and re-enforced by the helper before any map row,
pool or unit exists. The panel has no write access to nginx configuration, so a
panel compromise cannot choose a filesystem root, proxy target or FastCGI
socket. See the routing-policy boundary in SECURITY.

## Files: SFTP and Dufs

OpenSSH `internal-sftp` uses the root-owned parent `/home` (`0711`) as its
chroot. `/etc/ssh/r3panel.conf` is static with two group gates:
`r3panel-sftp` (SFTP chroot, `ForceCommand internal-sftp`, no TTY/forwarding)
and `r3panel-ssh` (systemd-run login shell in the user slice, enabled only by
`ssh_shell_enabled`, which requires `sftp_enabled`). There are no per-user
`Match User` blocks, so tenant create/delete never reloads sshd. The helper
keeps group membership, shell (`nologin`/`bash`) and OS lock/unlock in sync
with effective gates and lifecycle; both groups override `AuthorizedKeysFile`
to the root-owned `/etc/r3panel/ssh/authorized_keys/%u` directory (`0711`
traverse-only dirs, `0644` files), while the global setting keeps
`.ssh/authorized_keys` for operator/root logins. The helper validates stored
keys again before no-follow writing and never trusts user-owned
`.ssh/authorized_keys` for tenants. Homes are `0711` for users with web domains
so nginx can traverse known paths (and `0700` otherwise); web directories are
setgid `2750 <user>:r3panel-web`. New root-helper accounts use `*` in the
shadow password field so OpenSSH permits public-key authentication while
password/keyboard-interactive auth remains disabled.

Dufs is feature-gated by `webdav_enabled` (`r3panel-dufs@<username>.service`
plus the `r3panel-files@<username>.socket` proxy) instead of always-on. It runs
as the user uid/gid against `/home/<username>`, binds a private backend socket
under `/run/r3panel/<username>/dufs/`, and the public
`/run/r3panel/<username>/files.sock` is owned root:`r3panel-web`. nginx
terminates `/files/<username>/` and calls `/v1/files/authorize` with
`auth_request`, which checks panel session/Basic/scoped token auth, account
ownership and the `webdav_enabled` gate, applies the login throttle, and strips
credentials before proxying to Dufs. Disabling the gate stops/disables the
units and denies authorization; data on disk is untouched. `stopped` leaves
enabled file services available; delete stops/disables the units and removes
the root-owned key file and group membership.

Ownership is proven before a host is routed:

1. `domain add` stores a random 64-hex token and the binding starts `pending`.
2. The operator publishes `_r3panel.<host> TXT "r3panel-verify=<token>"`. A
   wildcard is authorized at its base: `*.example.com` uses
   `_r3panel.example.com`, because controlling the zone controls every name
   under it.
3. The helper queries the record (`dig +short TXT`), parses it with a bounded,
   exact matcher (`src/txt.rs`: chunk concatenation, escapes, size limits), and
   records the proof in a **root-only** database,
   `/var/lib/r3panel-verified/verified.db` (`0700`).
4. The map includes a host only if that store contains the same user and
   token. The panel's `verify_status` column is for display; a compromised panel
   can set it, but cannot route the host without DNS proof.

Routing is not authorization: nginx selects a user from the `Host` header,
which a client sets arbitrarily. `A`/`CNAME` records only decide where packets
go; the TXT proof decides whether the host may be mapped at all.

Wildcards are allowed only as the leftmost label and must cover a registrable
base (`*.com` is refused). The generated maps carry nginx's `hostnames;`
parameter, which enables wildcard keys. They match subdomains, not the apex;
exact bindings take precedence, which nginx enforces by checking exact map keys
before wildcards.

Unicode input is converted to its A-label with the `idna` crate and stored in
canonical punycode form, which is what `Host` and SNI carry on the wire.

Verification attempts are rate-limited by `domain_verify_interval`. A failed or
unavailable lookup leaves the host pending and out of the map.

Verified hosts are re-validated every `domain_reverify_days` (default 30). When
the record no longer matches, the host enters a grace window of
`domain_reverify_grace_hours` (default 24): routing continues while the helper
retries, so a transient resolver failure cannot take a site offline. Only a
sustained failure removes the proof; the host then leaves the map and answers
`421`. A successful re-validation refreshes the timestamp and clears the failure.

`domain list` surfaces three display states: `pending` (not routed), `verified`,
and `failing` (re-validation failed, routing continues through the grace
window). The status lives in the panel database for operators; routing decisions
still come from the root proof store, so a forged status cannot route a host.

Readiness is a per-user file, `/run/r3panel/<username>/ready`, created by the helper
when provisioning succeeds and removed on stop or delete. That is what makes a
stopped user a clean **503** without touching nginx configuration. Unknown
hosts get **421** from the `known` map.

The static server block is embedded by `scripts/install.sh` and installed at `/etc/nginx/r3panel/site.conf`;
the operator includes it and the generated map from `http {}`. Host setup also
creates the `r3panel-web` group and adds the nginx worker user to it, so the
worker can connect to user sockets.

TLS is optional: if the operator supplies a certificate include, nginx serves
`:443`; otherwise the user is plain HTTP. The core never issues, stores or
renews certificates.

Wildcard bindings need wildcard certificates, and a wildcard covers exactly one
label. `*.example.com` does not cover the apex or `a.b.example.com`; add SANs or
separate certificates for those. The deploy guide and
the TLS notes cover issuance, renewal, key
permissions and the nginx block. TLS is a transport control, not an ownership
proof; the TXT verification described above remains the authorization step.

## Configuration generation

The split is *static logic* versus *panel data*:

| File | Owner | Contents |
|---|---|---|
| `/etc/nginx/r3panel/site.conf` | root | one static server block using `$r3_root` and `$r3_socket` |
| `/etc/nginx/r3panel/generated/users.map` | **root helper** | only `map` entries: host → derived root, socket, readiness |
| `/etc/nginx/r3panel/tls/` | operator | optional `:443` include and certificates |
| `/etc/php/*/fpm/pool.d/<username>.conf` | r3panel-helper | one pool per configured PHP version used by the user/domains |

A `map` file cannot execute anything and cannot add directives. The panel writes
it atomically; a root-owned path unit runs `nginx -t` and reloads.

## Database credentials

Every user gets a dedicated MariaDB account named `<username>`, authenticated by
`unix_socket`. Users start with zero databases; each custom-named database is
created by the helper and granted to that one account:

```sql
CREATE USER 'shop'@'localhost' IDENTIFIED VIA unix_socket;
CREATE DATABASE `shop_shopdb`;
GRANT SELECT, INSERT, UPDATE, DELETE, CREATE, DROP, REFERENCES, INDEX, ALTER,
      CREATE TEMPORARY TABLES, LOCK TABLES, EXECUTE, CREATE VIEW, SHOW VIEW,
      CREATE ROUTINE, ALTER ROUTINE, EVENT, TRIGGER, DELETE HISTORY
  ON `shop_shopdb`.* TO 'shop'@'localhost';
```

The explicit list is scoped to one database and includes `DROP` so tenants can
create, alter, truncate and drop their own tables (MariaDB may render the full
database-scoped list as `ALL PRIVILEGES ON <db>.*`, never `ON *.*`). MariaDB still denies
`CREATE DATABASE` because no global `CREATE` privilege exists; database
creation and deletion are blocked in the Adminer wrapper/UI and each database
is created/deleted by the helper under the panel lifecycle and audit log. The
`DROP` privilege is database-scoped in MariaDB and therefore cannot distinguish
`DROP TABLE` from `DROP DATABASE` in arbitrary SQL; the Adminer wrapper is the
database create/delete boundary for panel users. The kernel uid is the
credential: nothing to store, rotate or leak, and another user cannot use the
account even if it knows the name. Each database can also
opt into one password-authenticated account named `r3panel_db_<database>` at
`localhost` (`r3panel_db_` cannot collide with a hosting username because
`r3panel_` is reserved). The panel generates a 64-character secret, stores only
a ChaCha20-Poly1305 ciphertext + nonce bound to the database name in SQLite,
and keeps the 256-bit key in `<state_dir>/secrets.key` (mode `0600`). Rotation
increments the secret version and converges MariaDB with `ALTER USER`; secrets
are never logged or included in database listings. The provisioning account is
`root@localhost` over the socket and is used only by `r3panel-helper`. Rename
maintenance uses `<mysqldump_bin>` (default `mysqldump`) to snapshot every
database to the job backup directory before creating `<new>_<suffix>`
databases, importing the dump, re-granting accounts, re-sealing secrets with the
new database-name AAD and dropping the old databases after the state commit.

## Defaults and user options

Defaults ship sane and are configurable **globally and per user**:

| Area | Examples |
|---|---|
| database | charset/collation, `sql_mode`, connection limit |
| PHP | memory limit, upload/post sizes, execution time, opcache, sessions |
| cron | max runtime, retention, timezone |
| logs | rotation, retention, size cap (default 14 days, 100 MB) |

Security-critical PHP directives are **not** user-editable: `open_basedir`,
`disable_functions`, `auto_prepend_file`, `extension_dir`. Everything a panel
like cPanel safely exposes per account is fair game; anything that would step
outside the user boundary is not.

## Backups

Backups are user-run, not a privileged panel feature. A user-owned systemd
unit dumps its database over its own `unix_socket` account and archives its tree
as its own uid, writing to `/var/backups/r3panel/<username>`. The panel can
record and list backup metadata (`database_backups`: label, size, SHA-256,
status, timestamps) through the API/CLI for external backup automation; the
helper does not move backup files, and restoring needs no root either.

## Resource isolation

One php-fpm master per PHP version, per-pool `max_children` and `memory_limit`,
and a host-level cgroup for the FPM service. This means neighbours can still
affect each other; per-user cgroups would require one FPM master per user.
That trade-off is accepted and documented rather than hidden.

## Migrations

Forward-only. `PRAGMA user_version` is the schema version; the binary refuses a
database written by a newer release, and takes a consistent copy of `state.db`
before applying a migration.

## Engineering rules

- Flat modules: one responsibility each, no traits for indirection.
- Module dependencies are kept layered and acyclic (`api -> control -> store`,
  with `serve` above `api`) and reviewed with each change.
- Clippy denies warnings, cognitive-complexity findings, `todo!`,
  `unimplemented!` and `dbg!`.
- The OpenAPI document is generated from the Rust route table in
  `src/api/routes.rs` at runtime and served at `/v1/openapi.json` (`r3panel
  openapi` prints it); there is no hand-maintained checked-in copy. Repository
  and CI tooling use POSIX shell and Rust only (no Python scripts).
- Line counts are recorded during review, not used as a CI gate.
- No `unsafe`, no `build.rs`, at most 12 direct dependencies.
- One error enum per module; no `anyhow` in state paths.
- Fail closed: unknown config key, unknown state, invalid input are errors.
- The panel writes data, never logic: no units, no nginx directives, no pools.
- Immutable usernames are the OS/path/database identity; numeric ids remain internal UID/GID and relational keys.
- Every generated file is validated before reload, with the previous one kept.

## Failure modes

| Failure | Behaviour |
|---|---|
| nginx config invalid | reload refused, last-good config stays active |
| php-fpm pool invalid | reload refused, user stays `error` |
| provisioning step fails | inverse steps run, user `error` |
| SQLite busy | bounded `busy_timeout`, then a clear error |
| cron job overlap | impossible: systemd will not run the same unit twice |
| quota exceeded | kernel `EDQUOT`, user sees the write fail |

## Milestones

1. **State and rules** — done: schema, identity, quotas, names, CLI.
2. **Installer** — done: queue contract, reconcile, users, trees, pools, database accounts, quotas, delete/purge.
3. **Generation** — map generator and static site done; systemd unit installation remains.
4. **Control API + auth** — done: unix socket JSON, argon2id users, hashed sessions, CSRF, one authorization check.
5. **Web UI** — done: static SolidJS/TypeScript/Vite build served by nginx; no runtime framework or Node on the host.
6. **Migration** — import users from the existing panel.

---

# Decisions

Short records of choices that shape the code. Each entry states the decision,
the reason, and what was rejected. Later ADRs supersede earlier ones where noted.

## ADR-001 — Rust, single static binary

Memory safety without a garbage collector, a small runtime footprint and a
static musl artifact. Rejected: Go (larger runtime), PHP (the panel would run on
the thing it manages).

## ADR-002 — nginx is the edge

nginx wins on performance per dollar: low memory per worker, a mature event
loop, and the most battle-tested FastCGI implementation. It terminates HTTP and
speaks FastCGI. TLS is optional and operator-supplied, so no ACME logic lives in
the core. Rejected: Caddy (higher memory/CPU per request), panel-terminated HTTP
(public parsing in our code), Apache (heavier).

## ADR-003 — The panel has no network listener

The operator API is HTTP over a unix socket; nginx proxies the UI to it. With
`RestrictAddressFamilies=AF_UNIX` and `IPAddressDeny=any`, the panel cannot open
a TCP connection. Rejected: a localhost TCP port.

## ADR-004 — systemd owns scheduling and sandboxing

systemd owns the panel/helper timers and units (`r3panel-helper.timer`,
`r3panel-helper.service`, `r3panel-helper-boot.service`, queue path and the
per-user Dufs/files instances) with `NoNewPrivileges`, memory limits and strict
filesystem/network sandboxing. Cron remains a scheduler only and dispatches
each job through a fixed transient systemd unit inside the user's standard
slice (ADR-044, ADR-059), while keeping the sandboxed helper model. Rejected:
an in-process scheduler, running tenant commands directly in the shared cron
daemon's cgroup, and an unsandboxed shared daemon.

## ADR-005 — One uid per user

Each user gets a dedicated uid/gid. This is the isolation boundary and the
database identity (ADR-017). Rejected: a shared web user.

## ADR-006 — SQLite (WAL) for panel state, MariaDB for user data

Panel state is small and local: SQLite with WAL, one writer, short transactions.
User applications require MySQL, so each gets its own database. Rejected: one
server for both, JSON files (no transactions or constraints).

## ADR-007 — No plaintext secrets by default (amended by v12)

Database access defaults to uid authentication (ADR-017), and the panel stores
no plaintext application secrets, API tokens or certificates; application
secrets live in user files (`0600`). The original blanket rejection of
encrypted secrets was amended for opt-in per-database password users in v12
(ADR-046): only ciphertext is stored in SQLite with a local `0600`
`secrets.key`, and root-only rename backups include that key and state snapshot
(ADR-047). One-time OS password handoff files are transient and root-helper
consumed (ADR-048).

## ADR-008 — Static systemd templates; the panel never authors units

A panel that writes units consumed by root is a privilege-escalation path.
Templates are root-owned and static; instances vary only the validated id.
Rejected: generated unit content, a root helper daemon.

## ADR-009 — Quotas via filesystem project quotas

Kernel-enforced limits (XFS `pquota` or ext4 project quota). Provisioning fails
if the filesystem cannot enforce them. Rejected: `du` loops (slow, racy).

## ADR-010 — No public file API

Operator file operations travel over the unix socket; users serve their own
files. Rejected: an anonymous HTTP file API with hand-rolled authorization
(scoped API tokens later authorize the existing panel-gated Dufs/WebDAV route;
Dufs still has no independent token database).

## ADR-011 — One configuration file, unknown keys are errors

`/etc/r3panel/r3panel.conf`, flat `key = value`, parsed once. Rejected: YAML,
environment ladders (hidden state).

## ADR-012 — Hand-written CLI, no argument framework

A `match` over a handful of commands. Rejected: `clap` (large dependency tree).

## ADR-013 — No build scripts, minimal dependencies

At most twelve direct dependencies, pinned and reviewed. No `build.rs`, no proc
macros beyond derives. `cargo-deny` and a dependency count run in CI.

## ADR-014 — The panel writes data, not logic

The panel may write only `/etc/nginx/r3panel/users.map`, a file of `map` entries
(host → root, socket). The nginx server block is static and root-owned. A `map`
entry cannot execute, load modules or add directives. Reloading is a root-owned
path unit running `nginx -t` and `nginx -s reload`. Rejected: generated server
blocks per user.

## ADR-015 — One small privileged installer

A php-fpm pool file is trusted by a root master, so it cannot be panel data.
`r3panel-helper` is the only privileged code we write. It is installed in
`libexec`, never setuid, and started only by systemd: a path unit for queue
activity and a timer for purge. The queue carries user ids, not commands; the
helper reads the desired state from SQLite and converges. On upgrade the
installer stops existing panel units before replacing binaries/config/state,
merges recognized `r3panel.conf` keys and backs up the prior config, verifies
`nginx -T` includes the conf.d drop-in, reloads nginx and starts the helper to
converge sshd/map/bandwidth. Rejected: the panel as root, a privileged daemon
with a protocol, panel-generated pools.

## ADR-016 — Names derive from the immutable id

Every system object is `r3panel` + purpose + id, separator by target grammar.
`src/names.rs` is the only place that builds them; tests assert exact strings.
Rejected: names built at call sites, names derived from usernames.

## ADR-017 — Per-user database account with unix_socket authentication

Each user gets a MariaDB account named `<username>`, authenticated by
`unix_socket`, granted only `<username>.*`. The kernel uid is the credential; there
is no password to store or rotate. TCP-only applications can opt into a
generated password account in their `.env` (`0600`), logged as an exception.
Rejected: a shared account (cross-user read), password-only accounts,
MySQL roles.

## ADR-018 — Immutable usernames, optional display names (superseded in v11)

Originally users were keyed by an allocated numeric id with a changeable
username that never appeared in a path, unit or database name. Schema v11
reversed that trade-off: hosting panels expose OS/usernames, and immutable
usernames make `/home/<username>`, cPanel-style `<username>_<suffix>`
databases and username unit instances predictable. The numeric `id` remains
the internal Unix uid/gid and relational key, never reused; `display_name` is
the only changeable label. Renaming a username is an admin-only maintenance
operation with backup/rollback, not self-service. Rejected: changeable
usernames (would move homes and databases), numeric-only public identity
(hidden OS names in a cPanel-like product).

## ADR-019 — Platform: any modern Linux, Debian recommended

The panel requires systemd, nginx, MariaDB, PHP, and filesystem project quotas.
No hard version gates are imposed; Debian 13 with current patches is the
reference platform. Rejected: distro-specific packages and version checks that
would block otherwise capable systems.

## ADR-020 — Domains are plain host bindings; TLS is external

A user has zero or more domains. The core has no zone model and does not mint
`<id>.<zone>` names; an external control plane may add one through the API as a
bootstrap. TLS is optional and operator-managed, as in established panels.
Rejected: a zone concept in the core, automatic wildcard certificates, ACME
state and renewal inside the panel.

## ADR-021 — Soft deletion with a seven-day purge

Deleting moves a user to `deleting`, refuses traffic and cron immediately,
keeps data for seven days, then a root timer purges tree and database. Ids and
uids are never reused. Rejected: immediate hard delete, id reuse (a recycled id
would recycle a uid).

## ADR-022 — Two roles (self-scoped in v9)

`root` manages all hosting users and panel accounts; `user` manages only their
own hosting account. Schema v9 removed the earlier multi-user binding table
(ADR-042), so no per-user assignment layer remains. A read-only role is
additive later. Rejected: reseller roles and package hierarchies (flat packages
are an operator-set limit template, not a role boundary).

## ADR-023 — Backups are user-run

The user's own systemd unit dumps its database over its `unix_socket` account
and archives its tree as its own uid, writing to `/var/backups/r3panel/<username>`. No
privileged backup code, and restore needs no root. Rejected: panel-run backups
(requires root for every user tree), no backups (unacceptable).

## ADR-024 — Shared FPM masters, accepted noisy neighbours

One php-fpm master per PHP version, per-pool `max_children` and `memory_limit`,
host-level cgroup for FPM. Per-user cgroups would require one master per
user. The trade-off is documented rather than hidden. Rejected: per-user
masters (thousands of processes), containers (a second runtime).

## ADR-025 — Forward-only migrations

`PRAGMA user_version` is the schema version; the binary refuses a newer schema
and copies `state.db` before migrating. Rejected: down-migrations (rarely
correct), automatic destructive changes.

## ADR-026 — Sane defaults, configurable globally and per user

Database charset/collation/`sql_mode`, PHP limits, cron runtime, log retention
and connection limits are configurable. Security-critical PHP directives
(`open_basedir`, `disable_functions`, `auto_prepend_file`, `extension_dir`) stay
locked. Rejected: a fixed ini for everyone, unrestricted ini editing.

## ADR-027 — Sessions, API and daemon shape

argon2id passwords; 256-bit session tokens stored hashed; `__Host-` cookie;
12 h idle / 7 d absolute; rotation on login; at most five sessions. JSON over
the unix socket at `/v1` with `{code, message}` errors and an idempotency key
on provisioning. `r3panel serve` runs the API; the CLI works offline for
break-glass. Implemented in `auth.rs`, `accounts.rs` and `api.rs`; sessions
carry an idle and an absolute deadline, and login failures are throttled.
Scoped API tokens are separate hashed credentials for automation: explicit
capability scopes, optional expiry, last-used timestamp, immediate revocation,
management only from a password session or local root CLI, and no CSRF for
Bearer-token JSON mutations. Rejected: JWT (revocation problems), localhost
TCP, separate daemons per feature, implicit full-account tokens, and per-user
Dufs `--auth` copies.

## ADR-028 — Reserved OS usernames (superseded in v11)

Schema v11 makes the username an OS account, home directory and DB prefix, so
reserved system/r3panel names (`root`, daemons, `mysql`, `nginx`, `cron`,
`admin`, `sudo`, etc.) are rejected by `hosting::validate_username` before any
password prompt or hash. The grammar is lowercase `[a-z][a-z0-9_]{2,31}`. This
avoids OS account/group collisions without needing a separate display identity;
`display_name` carries human-facing labels.

## ADR-029 — Audit and logs

Append-only audit of actor, user, action and detail, retained 90 days.
Per-user access/error logs rotated daily, 14 days, 100 MB cap by default, all
configurable. Rejected: audit in flat files (tamperable, no queries).

## ADR-030 — Releases and testing

Semver tags omit `.rc.` suffixes; static musl binaries are built in CI for
x86_64 and aarch64 with SHA-256 checksums, numeric tags publish stable GitHub
releases, tags with a pre-release suffix publish GitHub pre-releases, and
release notes live in `CHANGELOG.md`. Unit and integration tests run against
real nginx, php-fpm, MariaDB and the helper in CI; sandbox behaviour is
exercised on a disposable root VM. Rejected: untested sandbox claims, silently
published stable releases.

## ADR-031 — Uniform r3panel namespace, two binaries from one crate

Every name — binaries, units, directories, users and databases — uses the
product prefix: `r3panel`, `r3panel-helper`, `<username>`, `r3panel-dufs@<username>`,
`/home/<username>`. The unprivileged server and the privileged helper are two
bin targets over one library, so validation cannot drift; the helper lives in
`libexec` and is never setuid. Rejected: a short `r3` namespace (cryptic CLI and
harder to search), a separate helper crate (duplicated rules), a single binary
with a root subcommand (privileged code inside the server artifact).

## ADR-032 — The queue carries ids, not commands

The panel enqueues `<id>.req` files; the helper reads the desired state from
SQLite and converges. A compromised panel can therefore only request a state it
could already write, not an arbitrary privileged operation. Requests coalesce,
are written atomically, and are validated (name, type, size, id range). The
helper drains until empty and purges in the same run. Rejected: a command
protocol (widens the privileged interface), direct systemd calls from the panel
(needs polkit or privilege), a privileged daemon (long-running surface).

## ADR-033 — Readiness is a file, not a config rewrite

Stopping a user removes `/run/r3panel/<username>/ready`; nginx checks that file per
request. State changes therefore need no map rewrite and no reload. Domain
changes rewrite the data-only map and enqueue a user so the helper reloads
nginx once. Rejected: regenerating the map on every state change (reload storms,
write races), mapping stopped users to a per-state vhost (same problem with
more config).

## ADR-034 — Sandbox exceptions are narrow and documented

The privileged helper runs with an empty network surface, a system-call
allowlist (`@system-service @mount`), namespace/address restrictions and
`NoNewPrivileges`, without a private mount namespace so its per-user
`/run/netns/r3panel-<username>` bind mounts propagate to the host for systemd
units. Required exceptions are `AF_INET`/`AF_INET6` for `nginx -t` and
PHP-FPM tests, `AF_NETLINK` plus `@mount` for veth/nftables/netns setup,
`ProtectKernelTunables=no` for forwarding/route-localnet sysctls,
`ProtectSystem=no`/`PrivateTmp=no`/`ProtectControlGroups=no`/
`ProtectKernelModules=no` because those options force a private mount
namespace, `RestrictSUIDSGID=no` because user trees are setgid so nginx can
read files, and mode `0751` on `/run/r3panel` so a user can traverse to its own
cron wrapper (other users' runtime directories stay `0750`). Each is listed in
DESIGN and must be justified again if it ever expands.

## ADR-035 — Only root authors routing policy

The panel records domain bindings in SQLite and enqueues; the helper renders the
nginx map from validated rows, deriving every target from the immutable username, and
rewrites it on each run. A panel compromise therefore cannot point a host at `/`
or at another user's FastCGI socket. Rejected: panel-written map (confused
deputy: arbitrary root/socket targets), per-user server blocks written by the
panel (same authority with more config), nginx dynamic configuration APIs (same
boundary, more surface).

## ADR-036 — Domain ownership is proven by DNS and stored by root

A binding starts pending with a random token. The helper checks
`_r3panel.<host>` TXT via an external resolver (`dig`) and records the proof in
a root-only SQLite file outside the panel's state directory. The map renders
only from that proof, so a compromised panel can neither route an unverified
host nor forge the advisory status column. Rejected: HTTP file verification
(circular for a host not yet routed), trusting the panel status (forgeable),
manual-only approval (weak and unauditable), DNS code in the panel (network and
parser surface).

## ADR-037 — Re-validate verified hosts with a grace window

Verified hosts are re-checked every 30 days. A failed re-validation starts a
24-hour grace window during which routing continues and the helper retries; only
a sustained failure removes the proof and the route. This bounds ownership drift
without turning a transient DNS outage into a site outage. Rejected: immediate
revocation on the first failed lookup (availability regression), no
re-validation (expired or transferred domains keep routing), short intervals
(DNS load and unnecessary risk).

## ADR-038 — Leftmost wildcards and IDN A-labels

Wildcards are accepted only as `*.example.com`, authorized by a TXT record at
the base (`_r3panel.example.com`), because controlling the zone controls every
name under it. `*.com`, repeated or non-leftmost wildcards are refused. Unicode
input is converted with the audited `idna` crate and stored as an A-label; that
is what `Host` and SNI carry, so no decoding is needed in the router. Rejected:
wildcards in arbitrary positions (ambiguous matching), `*.com` (a whole TLD),
requiring users to type punycode, hand-rolled punycode conversion.

## ADR-039 — Verification status is a display surface, not policy

The panel database carries `pending`, `verified` and `failing` for operators.
`failing` means re-validation failed but the grace window is still open, so the
host keeps routing. The map is rendered from the root-owned proof store, which
means a forged status can neither route an unverified host nor de-route a
verified one. Rejected: deriving status only from journal logs (invisible),
letting the display column drive routing (forgeable), a separate status daemon
(needless moving part).

## ADR-040 — SFTP uses the parent chroot and root-owned authorized keys

OpenSSH requires `ChrootDirectory` to be root-owned, while the whole user
tree `/home/<username>` must remain user-owned. The helper therefore keeps
`/home` root-owned `0755`, writes one generated `Match User
<username>` block per user with `ChrootDirectory /home` and
`ForceCommand internal-sftp -d /<username>`, and uses
`/etc/r3panel/authorized_keys/%u` (root-owned `0644`) for tenant keys. The
global `AuthorizedKeysFile` keeps `.ssh/authorized_keys` and
`.ssh/authorized_keys2` so root/operator logins are not locked out when sshd is
reloaded, while each tenant Match overrides it to the managed directory only.
User keys are validated twice (panel and root helper) before no-follow
writing; user-owned `.ssh/authorized_keys` is ignored for tenants. SFTP enables password
authentication alongside optional public keys with forwarding and TTY
disabled. New system accounts use shadow `*` so OpenSSH permits login before
`chpasswd` installs the synced OS password (or keeps key-only when
`ssh_password_auth = false`). The panel never stores the plaintext password:
it stages a one-time private file under `<run_dir>/os-passwords/` consumed by
the root helper and deleted after `chpasswd` succeeds. Rejected:
`ChrootDirectory %h` (root-owned requirement), user-owned authorized keys
(weaker authorization boundary), custom SFTP daemon (new privileged surface).

## ADR-041 — Dufs is always-on per user behind an auth-request socket proxy

Dufs provides the user web file manager and WebDAV without a custom file
protocol. It does not accept systemd `LISTEN_FDS`, so the helper enables an
always-on `r3panel-dufs@<username>.service` (user uid/gid, private
`/run/r3panel/<username>/dufs/dufs.sock`) and a `r3panel-files@<username>.socket` in the
root-owned runtime directory (public `/run/r3panel/<username>/files.sock`, root:
`r3panel-web`, `0660`, bridged by a socket-activated `systemd-socket-proxyd`
service). nginx calls `/v1/files/authorize`, which accepts the panel session
cookie, HTTP Basic panel credentials, or a scoped API token (method-aware
`files:read`/`files:write`), applies the shared login throttle to password
attempts, checks ownership/scopes, and strips credentials before Dufs.
`stop`/`stopped`
leaves file access available (matching SFTP); the distinct `suspended` state
disables the Dufs/files units and removes managed keys and database grants.
Rejected: Dufs `--auth` secrets
(duplicated credential store), binding Dufs directly in a user-writable
runtime directory (weakens the `0510` invariant and socket ownership), plain
socket activation (Dufs lacks `LISTEN_FDS`), SFTPGo (larger privileged gateway
for the current scope).

## ADR-042 — A panel user is the hosting account

Schema v9 removes the separate `tenants` table and the `user_tenants`
assignment layer. Every panel user has an immutable hosting id (also Unix
uid/gid), one home, a PHP pool, quota, keys, SFTP/Dufs access and cron. Domains
bind `user_id + web_path` under the home; databases are optional and custom
named. Root is an operator role that can manage all users; normal users manage
only themselves. Rejected: keeping panel logins separate from hosting accounts
(more indirection, more joins, and not cPanel-like), reseller memberships (can
be added later as a separate relation if needed). Pre-1.0 v9 migration is a
clean schema break because one old login could own several tenants.

## ADR-043 — cPanel-prefixed databases with one unix_socket account per user

Users start with zero MariaDB databases. The API accepts a lowercase
`[a-z0-9_]` suffix and stores the full `<username>_<suffix>` name, capped at 64
bytes and not server-reserved. The helper creates the database and grants it
to the user's `<username>@localhost` unix_socket account. Deletion uses a
`deleting` row state, drops the database, clears all database grants for the
user and re-grants remaining active databases because MariaDB revokes error on
absent grants. Rejected: unprefixed names (collide across users and break
namespace expectation), one MariaDB account per database (unix_socket identity
is the uid), storing passwords. Phase 2 adds optional per-database password
users on top of this baseline.

## ADR-044 — Root cron dispatcher launches transient units in the user slice

Cron jobs are stored in SQLite. The helper validates five-field schedules and
control characters in commands and renders one root-owned
`/etc/cron.d/r3panel` include. The standard `cron` daemon remains the scheduler,
but each line invokes a fixed `systemd-run` argv that starts a transient
`r3panel-cron-<uid>-<job-id>.service` inside `user-<uid>.slice` as the tenant
and runs the root-owned per-job wrapper through `/bin/sh`. Disabled jobs are
skipped; stop removes the schedule line and wrapper directory; deletion cleans
up; legacy per-user crontabs are cleared once when the include first appears
and on rename/stop/delete. The transient unit name prevents overlap and
`--collect` forgets completed units. Rejected: executing jobs directly inside
`cron.service` (tenant CPU/memory/IO/tasks escaped the per-user slice), custom
scheduler/daemon (time-zone/overlap/missed-run edge cases), and keeping the old
`cron.php` systemd timer (not arbitrary commands).

## ADR-045 — Root-owned Adminer wrapper performs passwordless login

`/usr/share/r3panel/index.php` is a root-owned wrapper around the installed
Adminer file. nginx derives `R3PANEL_DB_USER=<username>` from the authenticated
URL; the wrapper pins Adminer's credentials to `localhost` / that account /
empty password, overrides `login()` to accept only that identity, and
auto-submits the prefilled form once. MariaDB authenticates the PHP-FPM worker
by unix_socket uid; multiple user databases appear in Adminer's database list.
Rejected: Adminer password auth, passing credentials in the URL, panel-side
database CRUD endpoints.

## ADR-046 — Optional per-database password users and metadata

Each database may opt into one MariaDB password account named
`r3panel_db_<database>@localhost`; the existing `<username>@localhost`
unix_socket account remains the default and Adminer identity. The panel
generates 32 random bytes as hex, seals the secret with ChaCha20-Poly1305 using
`<state_dir>/secrets.key` (`0600`) and stores only ciphertext, nonce, version
and timestamps in SQLite. Rotation replaces the ciphertext, bumps the version
and re-converges MariaDB; disabling drops the account and erases the secret.
The helper logs SQL with the password redacted. Backup metadata (label, size,
checksum, status, timestamps) is recorded/listed/removed via API/CLI; file
movement stays external. Rejected: storing plaintext passwords in SQLite,
reusing the unix_socket account for password auth, per-database server-wide
grants, or making the panel a privileged backup mover.

## ADR-047 — Admin-only rename maintenance with backup and rollback

Usernames are immutable for users, but operators sometimes need an explicit
account rename. Root (API + CLI `--confirm`) can queue a rename only while the
user is stopped and no rename/mutation is active. The helper creates a root-only
backup directory containing `state.db`, `secrets.key`, home copy, authorized
keys and per-database SQL dumps; renames group/user/home, recreates and imports
the prefixed databases and password accounts, re-seals secrets with the new AAD,
commits the username/home/database names in one SQLite transaction, then drops
old resources and enables the new Dufs/files units. Failures before commit
roll external changes back; cleanup failures after commit are retried.
Rejected: self-service rename, live rename without stopping processes,
leaving database names under the old prefix, and allowing mutations during the
maintenance window.

## ADR-048 — One-time OS password sync for password SFTP

Panel passwords remain argon2id hashes. With `ssh_password_auth = true`
(default, alongside optional public keys), password create/change stages the
plaintext once in root-helper-consumed files under
`<run_dir>/os-passwords/<id>` (`0700` directory, `0600` file); the helper runs
`chpasswd` over stdin, logs only `<user>:<redacted>`, deletes the file on
success and retries on failure. With `ssh_password_auth = false` sshd stays
key-only and no secret path is used. Rejected: storing plaintext panel
passwords in SQLite, putting passwords in argv, or relying on the argon2 hash
for shadow authentication.

## ADR-049 — Adminer is fetched and verified, not vendored

The upstream Adminer single PHP file is third-party code, so it is not tracked
in this repository. `scripts/install.sh` installs the thin root-owned
`scripts/adminer-wrapper.php`, resolves the latest upstream release from GitHub,
verifies the release asset SHA-256 digest, and installs it root-owned
`/usr/share/r3panel/adminer.php`; the signed updater refreshes it atomically
to the latest verified release without restarting hosted services. The visual theme lives in the isolated public
SolidJS repo `padidnet/adminer-r3panel-theme`: a generic darker dark-slate theme
with neutral defaults and its own UI primitives. Its CI typechecks/builds,
syntax-checks JS, validates CSS and auto-publishes rebuilt `adminer.js` +
`adminer.css` at the repo root on `main`. r3panel follows the latest validated
`main` artifacts (no commit/SHA pin; own-project tradeoff accepted): install and
the signed updater download raw `main` files server-side, sanity-check expected
theme markers, and install them root-owned beside `adminer.php`. `adminer.css`
is auto-detected by stock Adminer and served through the auth-gated static CSS
route; the wrapper streams `adminer.js` through the existing auth-gated Adminer
PHP route (no nginx config change), emits the nonce-protected script tag, and
keeps r3panel-specific auth handoff, `InnoDB`/`limit=100` defaults and `403`
permission blocks, with no embedded theme code or branding patch. The generic
Solid shell portals native Adminer forms/tables into stable chrome slots,
leaving auth/CSRF/forms/inline scripts authoritative, and provides dropdowns,
table explorer/pagination, structure tabs, create-table validation and soft GET
navigation. Routine signed updates download/validate the latest theme before
service stop and atomically replace wrapper/JS/CSS with backup/rollback.
Rejected: embedding theme source/build artifacts in r3panel, fetching theme
files without CI validation/rebuild on `main`, vendoring a large minified
upstream file, running Adminer via a second web runtime, downloading third-party
themes, and reimplementing Adminer's database backend/forms as a separate app.

Rejected: vendoring a
large minified upstream file in the audit surface (first tried in rc.46),
running Adminer via a second web runtime such as FrankenPHP (duplicates TLS/PHP
and breaks per-user uid/unix_socket authentication), and downloading
third-party Adminer themes.

## ADR-050 — Dufs is fetched and verified, not vendored

Like Adminer, Dufs is an external root-owned dependency. `scripts/install.sh`
resolves the latest release for x86_64 or aarch64, downloads the upstream release
tarball, verifies its GitHub release asset SHA-256 digest, and installs it
root-owned `0755` (default `/usr/bin/dufs`); the signed updater refreshes the
binary atomically without restarting Dufs/files units. Deployment therefore needs network
or a local cache/mirror; runtime services remain local. No third-party Dufs
theme is downloaded; the WebUI Files page uses the Dufs HTTP API natively and
Dufs's upstream built-in UI remains available as an unmodified fallback.
Rejected: vendoring the binary in Git (large opaque blob), pinning stale older
releases (security updates), unverified downloads (supply-chain risk), and
enabling Dufs `--auth` just for UI access.

## ADR-051 — Boot convergence, per-domain PHP, bounded cron, integration CI

`r3panel-helper boot` runs as a systemd oneshot before php-fpm/nginx and
recreates volatile `/run/r3panel/<username>` directories, Dufs backend dirs,
readiness files, per-job cron wrappers and the root cron include for running
users without reprovisioning databases/pools. Domains carry a PHP version; the
helper maintains one FPM pool and socket per (user, PHP version) used by their
domains. Custom web paths are created with anchored no-follow operations. Cron
jobs run through root-owned per-job wrappers launched by transient systemd units
inside `user-<uid>.slice`, with `timeout(1)`, `ulimit -v`, and timestamped logs
under the user's `logs/cron/<job>.log`. A real integration CI job runs nginx,
php-fpm, MariaDB, systemd, cron, Dufs and Adminer on an ephemeral Ubuntu VM
against the installed units and `scripts/integration.sh`.

## ADR-052 — Flat packages with materialized effective limits

Packages are named limit sets assigned 0..1 per user, with nullable per-user
overrides. This avoids a reseller/nesting model while still making provisioning
repeatable. Effective quota/inode/PHP values are written to the user row because
the helper and existing APIs already consume those columns; package and
override rows remain the policy source. Count limits are enforced in
`control`, not separately in each front end. `0` means unlimited, matching the
existing quota convention. `bandwidth_mb` is a monthly nginx-attributed transfer
allowance; the helper owns log parsing and the optional HTTP-only marker, not
the unprivileged panel. Rejected: nested package inheritance (complex policy
with no current need), limits enforced only in the web/API layer (CLI/TUI
divergence), and copying package values without recording the package/override
source.

## ADR-053 — One service layer, local TUI, generated API docs

CLI, TUI and future web UI call the same `control`, `system` and `store`
functions; none shells out to another front end or talks to the panel over HTTP.
`r3panel tui` is a local operator tool built with `ratatui`/`crossterm`, with a
pure reducer for navigation/forms/confirmation effects and `TestBackend` render
tests. Its action palette exposes every mutation family through forms whose
keys match local API JSON parameters; the
root `src/parity.rs` audit derives the expected parameters from the generated
OpenAPI document, checks handler allowlists and read/API-only classification,
and fails if CLI or TUI coverage drops below 100%. Real CLI and golden-state
API/CLI/TUI tests plus API field probes guard adapter drift. `src/system.rs`
owns shared read models for status, throttle metrics, audit and queue/rename
jobs; the API and CLI are thin presenters over it. OpenAPI remains generated
from the route table. Rejected: a TUI that shells out to the CLI (fragile
parsing and root re-exec complexity), HTTP-only UI coupling (requires nginx/TLS
for local recovery), and UI-specific database queries that would drift from
CLI/API behavior. When a web UI is added, its action/form metadata joins the
same root audit.

## ADR-054 — Bandwidth is monthly nginx transfer with an optional HTTP-only gate

`bandwidth_mb` means monthly MiB transfer, not Mbps. The helper incrementally
reads a root-owned JSON nginx access log (`log_format r3panel_bandwidth`,
`$msec/$host/$request_uri/$bytes_sent`), stores usage by `(user_id, UTC YYYY-MM)`
in SQLite, and keeps a file device/inode/offset cursor so each complete line is
counted once. Hosted-domain requests map by hostname (including leftmost
wildcards); `/files/<username>/` routes attribute WebDAV/file-manager traffic;
panel API and Adminer traffic are not counted, and SFTP/SSH/database traffic is
outside nginx accounting. The cursor resets on inode change or truncation;
partial trailing lines wait for the next run. One helper run processes at most
32 MiB of log backlog.

`bandwidth_policy` is `none`, `notify` (default), or `http_limit`.
`notify` records a once-per-period warning audit at `bandwidth_warn_percent`
and exposes usage through `GET /v1/users/<id>/bandwidth`.
`http_limit` additionally writes `/run/r3panel/<username>/bandwidth-limited`
when effective usage is at or over the limit; nginx maps `$r3panel_bw_limit`
and returns 503 for hosted site locations while leaving readiness, panel,
SFTP, database and file routes untouched. The marker is separate from the user
lifecycle state and is recreated by boot/converge from SQLite. Limit increases,
override changes, policy changes and a new UTC month clear it on the next
helper run. `bandwidth_retention_months` (default 12, `0` keeps all) prunes old
`bandwidth_usage` rows during helper runs. Product decisions: `notify` stays
the non-disruptive default; warnings remain audit/API/CLI/TUI only with no
outbound mail; `/files/` WebDAV/file access stays available under `http_limit`
as an authenticated recovery path; accounting is best-effort rather than
billing-grade because standard log rotation can drop a sub-tick tail; and
per-package HTTP response rate shaping is implemented via a generated nginx
`limit_rate` map while kernel/tc aggregate shaping remains deferred. Rejected:
kernel/tc speed shaping for the minimal product, counting unattributable host
traffic, putting log parsing or root-owned log access in the panel, full
account suspension as the default, and treating "warn" as an email feature when
the product has no mail sender.

## ADR-055 — Schema v15 bandwidth accounting tables

`bandwidth_usage(user_id, period, bytes, updated_at)` stores monthly totals,
`bandwidth_user_state(user_id, limited_at, warned_period)` stores warning and
gate edges, and `bandwidth_state(id=1, path, dev, inode, offset, updated_at)`
stores the single log cursor. Usage and cursor advance in one SQLite
transaction; per-user rows cascade with user deletion; old usage rows are
pruned by `bandwidth_retention_months` (default 12). Rejected: a flat file
usage ledger (tamperable, no transactional cursor), storing only byte totals
without warning/limit edges (audit spam or repeated markers), unbounded
per-month growth, and real-time per-request counters (no nginx Lua/module
dependency).

## ADR-056 — Scoped API tokens and Dufs/WebDAV automation

API tokens are per-panel-user credentials (`api_tokens`, schema v16) separate
from passwords and session cookies. Only a SHA-256 hash of each 256-bit
`r3t_...` secret is stored; the plaintext is returned once at creation. Tokens
carry explicit scopes (`files:read`, `files:write`, `account:read`,
`account:write`, `admin:read`, `admin:write`), optional expiry and last-used
metadata. The real account root/self authorization is always enforced in
addition to scopes. JSON API authentication uses `Authorization: Bearer` (or
Basic `username:<token>`), skips CSRF for token-authenticated requests, and
keeps token listing/creation/revocation, logout and password changes
session-only so a leaked token cannot mint more tokens. Expired, revoked,
disabled-owner tokens fail closed with `401`; missing scopes fail `403`.
Dufs has an HTTP API and WebDAV but no panel-specific token store, so the
existing `/files/<username>/` route stays nginx `auth_request`-gated: nginx
forwards the original method and `Authorization`, the panel checks token scope
(`files:read` for GET/HEAD/OPTIONS/PROPFIND, `files:write` otherwise) and
ownership, then strips credentials before Dufs. Rejected: a second credential
store inside Dufs, anonymous file API, full-access-only tokens (cPanel account
tokens are account-scoped/full-access and WHM adds ACLs; the scoped model is
minimal for third-party automation), JWT/stateless tokens (revocation and scope
drift), and allowing tokens to manage tokens or passwords.

## ADR-057 — Aggregate observability and persistent helper state

Prometheus and JSON metrics extend the existing throttle counters instead of
adding a monitoring service. The unprivileged API keeps in-process counters by
matched route pattern, method and status (no raw paths/usernames) and exposes
them on the existing `/v1/metrics/prometheus` endpoint; root JSON `/v1/metrics`
remains shared with the CLI. The helper records each invocation outcome
(`total_runs`, `failures_total`, `consecutive_failures`, last run/success
timestamps and bounded error text) in the schema-v17 `helper_state` singleton,
while queue, active-rename, user-state, domain-status and monthly bandwidth
gauges are derived from existing panel state. No new dependency, metrics daemon
or database is introduced. Rejected: Prometheus client crates, per-request
persistent SQLite writes for API metrics, and high-cardinality raw-path/user
labels.

## ADR-058 — Standard systemd user-slice drop-ins and nginx HTTP rate shaping

Per-user resource policy lives in the existing package/override model as
`cpu_quota_percent`, `memory_limit_mb`, `io_weight`, `max_processes` and
`bandwidth_rate_kbps` (schema v17). The panel stores only validated numeric
policy. The helper owns root-only generation of the standard systemd per-user
slice drop-in `/etc/systemd/system/user-<uid>.slice.d/50-r3panel.conf`; it does
not invent a custom slice namespace. Numeric UID is the stable identity, so a
username rename leaves the slice and policy path unchanged. `MemoryMax` is
paired with `MemorySwapMax=0` so swap cannot bypass the memory ceiling.

Per-user Dufs and files-proxy units receive small root-owned per-instance
drop-ins with `[Service] Slice=user-<uid>.slice`; the installed templates stay
free of custom slice names. The helper uses one `systemctl daemon-reload` per
reconcile and try-restarts only units whose `Slice=` drop-in changed. Limit
changes rewrite or remove the slice drop-in; deleting a user or uninstalling
removes only r3panel-owned `50-r3panel.conf` files and legacy v0.5.0
`r3panel-user-*.slice` files, leaving unrelated operator drop-ins untouched.
Because systemd-logind places PAM sessions in `user-<uid>.slice`, SSH/SFTP
sessions share the same slice on standard Debian/Ubuntu systemd hosts without a
custom session wrapper. PHP-FPM remains the shared per-version master and cron
remains the shared cron daemon for now, bounded by their existing pool and
per-job limits; those shared services are not yet placed in per-user slices.
`bandwidth_rate_kbps` becomes a numeric `$r3panel_rate` entry in the
helper-generated nginx map and `limit_rate $r3panel_rate;` in hosted-site
locations; it is intentionally a per-connection HTTP cap, not kernel/tc
aggregate shaping. Rejected: custom slice names, manual cgroupfs writes outside
systemd, per-user php-fpm daemons in this step, and kernel/tc traffic control.

## ADR-059 — Resource-isolation scope: standard systemd user slice, shared PHP-FPM, no fake backend

The package/override fields remain numeric desired state. On stock Debian/
Ubuntu the helper writes one root-owned `user-<uid>.slice.d/50-r3panel.conf`
drop-in (`CPUQuota`, `MemoryMax` plus `MemorySwapMax=0`, `IOWeight`,
`TasksMax`) and places Dufs, files-proxy, PAM SSH/SFTP sessions and transient
cron units in that standard slice. Limit changes use one `systemctl
daemon-reload`, restart only units whose `Slice=` drop-in changed, and apply
runtime properties to an active slice when it exists; clearing limits removes
the slice drop-in and resets the active slice controls. Integration checks both
the kernel cgroup values and the update/clear transition.

PHP-FPM intentionally remains one shared master per installed PHP version with
per-user pools (`pm.max_children`, `memory_limit`, timeouts) so dense hosts do
not pay one PHP master/socket per user and version. Per-user masters, a
CloudLinux-style backend, and kernel/tc bandwidth shaping are not implemented
in core; stronger UID-wide isolation belongs to an explicit external layer
(licensed LVE host, container/VM, or more hosts) rather than a partially wired
backend. `bandwidth_rate_kbps` remains a per-connection HTTP response cap, not
aggregate shaping. r3panel remains a single-host local control plane with no
multi-server orchestration; large fleets are many independently managed hosts.


## ADR-060 — Static WebUI build: SolidJS/Vite compiled output only

The operator WebUI is a static single-page application built from `web/` with
SolidJS, TypeScript and Vite. The build output is plain `index.html`, hashed
JavaScript/CSS and static icon assets; nginx serves it root-owned at
`/usr/share/r3panel/web` only from the dedicated panel HTTPS server. The
browser uses the existing same-origin `/v1/` API, `__Host-r3panel` session
cookie, per-session CSRF header, a native Files page that consumes the existing
Dufs JSON/WebDAV endpoints (listing/search, uploads, new file/folder, move,
delete, download/zip, text editor, image/audio/video/sandboxed PDF preview),
and Adminer links. The app shell uses a top header with root-configurable
brand title/description/logo from `r3panel.conf` (defaulting to the embedded
r3panel SVG data URI and "rock-style control panel"), centered navigation with
measured overflow into a `… More` menu (never a one-item More menu), a user
capsule dropdown containing password change/account/logout, and a responsive
mobile header plus bottom navigation. Light/dark variables follow OS
`prefers-color-scheme` by default and can be pinned via the user-menu
System/Light/Dark toggle stored in local storage. User/login rendering defaults
to the Adminer blue-slate palette; `RoleLayout` marks `/root/...` routes with
`data-role="root"` to load the green-slate operator palette and hexagon mark,
while `/user/...` keeps the blue palette and distinct blue database-stack
logo/favicon (a configured `brand_logo` overrides both default marks). The
account dropdown is a multi-session switcher: accounts are remembered in
browser localStorage, each card opens its role URL in a new tab (root accounts
appear twice as Root and User cards with distinct avatar borders and badges),
and Add account opens `/add-account`. The server supports concurrent browser
sessions using the primary `__Host-r3panel` cookie plus per-account
`__Host-r3panel-a-<username>` cookies; same-origin API requests carry
`X-R3Panel-Account` to pick the tab's session, and Adminer/Files auth_request
matches the tenant in the URL against the cookie jar. Optional normalized user
emails (schema v19) drive
Gravatar avatars with an initials fallback and are stored for future account
recovery. Views are role-separated and URL-addressable as
`/{role}/{username}/...`: root pages live under
`/root/<username>/{dashboard,users,packages,jobs,audit,metrics}` and user
pages under
`/user/<username>/{files,account,databases,domains,cronjobs,security}`. A root
account's user dropdown exposes separate clickable `Root` and `User` role
entries, normal users stay in the user role, and `RoleLayout` canonicalizes the
route username/role against the authoritative session; legacy unprefixed
routes redirect to the matching role-prefixed URL. Admin-only account controls
(role/password/rename/delete/disable/package/overrides) are gated by the root
user-detail route rather than merely the signed-in role, so a root account's
own `/user/<username>/account` view stays strictly self-scoped; navigation,
tabs and add/create buttons use inline SVG icons. The TUI mirrors this with a
`v` role toggle between the root operator screens and a read-only user view
scoped to the selected hosting account. No Node runtime, SSR server, extra
network listener or backend framework is added to hosts; Node/npm are
development and CI/release-build tools only.

Release CI builds the frontend once with a pinned Node 22 and lockfile, publishes
`r3panel-web-<version>.tar.gz` plus SHA-256, and bundles the same static output
inside the target release packages. `scripts/install.sh` copies either
`--web-dir`, a local `web/dist` build, or the packaged `web/` directory, and
`scripts/uninstall.sh` removes manifest-tracked files. Static responses carry
`Cache-Control: no-store` for `index.html`, immutable caching for hashed
`/assets/`, a strict self-only CSP without inline scripts/styles, `nosniff` and
`no-referrer` headers. The strict CSP is scoped to the panel UI/API locations;
Dufs and Adminer render their own inline application UIs, and Adminer emits its
own nonce-based CSP, so the panel header is not inherited by those routes. The
SPA fallback sits below `/v1/`, `/files/` and Adminer locations and is never
installed on hosted-site `:80` blocks.

The frontend keeps shared UI primitives, typed API helpers and clean route/
feature files. `web/openapi.json` is a checked-in snapshot of the generated API
document (asserted by a Rust parity test), `web/src/lib/api-types.d.ts` is
generated from it with `openapi-typescript`, and `web/src/actions.json` maps
WebUI actions to the same OpenAPI operations and fields audited for CLI/TUI.
`npm run parity` fails if an action names an unknown operation/field or if any
mutation operation/parameter is uncovered. Rejected: hand-rolled DOM components
with duplicated form logic, server-side rendering or a Node service on hosts,
CDN/external assets, and UI-only APIs or a second contract layer.


## ADR-061 — Safe signed updates: control-plane only, preflighted and reversible

Routine r3panel updates are executed by a dedicated root-only POSIX worker
script `scripts/update.sh`, installed as `/usr/local/sbin/r3panel-update` and
shipped in target release packages; the privileged helper invokes it for
CLI-queued jobs (ADR-062), while direct root invocation remains for offline
packages, dry runs and explicit rollback. It never reruns `scripts/install.sh`: it replaces
only `/usr/local/bin/r3panel`, `/usr/local/libexec/r3panel-helper`,
`/usr/local/sbin/r3panel-update` and `/usr/share/r3panel/web`, then runs
`r3panel init` to apply database migrations. It never edits
`/etc/r3panel/r3panel.conf`, nginx configuration, systemd unit files or
sshd/php-fpm/MariaDB/cron configuration, and it never restarts nginx,
php-fpm, MariaDB, cron, sshd, Dufs/files units or any hosted-site unit. Existing
hosted sites therefore stay served while the panel control plane briefly
quiesces (panel-authenticated `/files/` and `/adminer/` auth checks are the
only temporary loss).

Release trust is a pinned Ed25519 public key (`scripts/release-key.pub.pem`,
installed to `/etc/r3panel/release-key.pub.pem`). Release CI builds binaries
and the WebUI once, creates `SHA256SUMS` covering every published asset and
signs it as `SHA256SUMS.sig` with the `R3PANEL_RELEASE_SIGNING_KEY` secret;
the workflow verifies the signature against the committed public key before
publishing and fails closed if the secret is absent or mismatched. The updater
downloads over HTTPS or reads a local release package with its sidecar
checksum/signature files, verifies the signature first, checks the archive
SHA-256, rejects unsafe archive paths/symlinks, checks both staged binary
versions, and refuses downgrades unless `--allow-downgrade` is explicit. No
checksum-only or unverified local path is accepted.

The update transaction is serialized with `flock`, quiesces only
`r3panel-queue.path`, `r3panel-helper.timer`, `r3panel.service` and
`r3panel-helper.service`, drains any pending helper queue before taking a
consistent root-only `0700` backup under `/var/backups/r3panel/updates/`
(state database/WAL/SHM, secrets key, config, manifest, old binaries, old
updater and a WebUI tarball), and preflights the new binary's `init` against a
copy of state under a temporary config as the unprivileged state owner. New
binaries are installed by same-directory rename; WebUI hashed assets are
written before `index.html` and stale files are removed afterwards, so a
browser never sees a new index referencing missing assets. After live `init`,
the new panel must pass `systemctl is-active`, the version check and
`/v1/health` over the unix socket before the helper and original queue/timer
state are restored. Any failure after activation automatically stops the new
units, restores the backup atomically and health-checks the old release;
`r3panel-update --rollback [--backup DIR]` performs an explicit restore. The
newest five backups are retained; `--purge-data` removes them on uninstall.
`--dry-run` verifies the package and prints the plan without touching files or
services.

This keeps the panel small and systemd-native: no update daemon, no extra
runtime dependency (POSIX shell, util-linux `flock`, OpenSSL, curl, tar and
systemd tools are already host prerequisites), and no Python/Node/Go. Job
state/CLI orchestration lives in schema v18/ADR-062; the worker itself adds no
configuration keys. Rejected: rerunning the full installer for routine updates
(rewrites host layout and downloads upstream assets), a remote/self-update
endpoint in the panel (would turn an unprivileged compromise into root),
accepting HTTPS checksums without a pinned signature, automatic downgrades,
in-place database migration without an offline backup/preflight, and touching
nginx/php-fpm/MariaDB/cron/sshd during panel updates.

When a release does require the full installer for host-layout changes, the
installer treats existing non-empty helper-generated nginx maps (`tenants.map`,
`rewrites.map`, `tls.conf`) as live state: it keeps them instead of writing the
empty fresh-install defaults, validates with `nginx -T` and reloads nginx
gracefully after the panel control-plane units restart. Live hosted-site
traffic and scheduled cron execution therefore continue through an installer
re-run as well; the integration test holds a continuous hosted PHP+MariaDB
probe across update, rollback and installer re-run and asserts zero failed
responses with unchanged nginx/php-fpm/MariaDB/cron/sshd/Dufs PIDs.


## ADR-062 — Unprivileged update jobs claimed by the privileged helper

The local CLI and root-only dashboard API are the update entry points.
`r3panel update <X.Y.Z>` (or root-only `POST /v1/update` with
`target_version` and `confirm:true`) runs through the shared control layer as
the unprivileged panel state owner (root CLI reexec drops privileges like other
local commands), validates the numeric version, inserts one `pending` row into
schema-v18 `update_jobs`, audits `update.request` (with actor when called from
the API), writes an empty `/run/r3panel/queue/update.req` marker and returns
immediately. `r3panel update check` (or root-only `POST /v1/update/check`)
sets the schema-v21 singleton `update_check` row pending, audits
`update.check.request`, writes an empty `update-check.req` marker and returns.
Only one update job or check may be active; the panel remains network-isolated
and never performs GitHub lookups itself. `GET /v1/update` and the WebUI root
Dashboard card show current version, latest version/last check, and the latest
job stage/status (polling while active); CLI `update status`/`update info` and
the TUI Dashboard expose the same shared read model and mutation actions.
`update progress <id> <stage> [--percent N] [--message TEXT]` records bounded
worker progress stages/percentages and terminal log lines without changing
terminal state.

The existing `r3panel-queue.path` unit triggers the root helper. `reconcile`
first drains normal tenant/rename work, recovers interrupted `running` checks,
then—if a non-directory check marker exists—atomically claims the pending
check, audits `update.check.start`, removes the marker and runs the fixed
`/usr/local/sbin/r3panel-update --check-latest`, validating the returned
`X.Y.Z` and recording it (or a bounded error) with
`update.check.complete`/`update.check.failed`. For an update marker it reads
the pending job from SQLite, validates its version, atomically claims it
(`running`, `claimed`, `started_at`), audits `update.helper.start`, removes the
marker, drops its SQLite connection and runner, and spawns the fixed root path
`/usr/local/sbin/r3panel-update --helper-job <id> --version <version>`. The marker is
an empty existence trigger and carries no command, URL or package path; the
helper never trusts panel-writable files for policy, so the panel can only ask for a signed
release checked against `/etc/r3panel/release-key.pub.pem` by the worker. The
helper service stays alive while the child worker runs. Worker mode does not
stop/start the helper service itself: it stops only panel/queue-path/timer
units, drains any late tenant requests through the helper's fixed `drain`
subcommand, performs the signed backup/preflight/activation/health transaction
from ADR-061, records progress stages through the installed CLI
`update progress`, and records the terminal `completed`/`failed` job status,
stage, error and backup directory through the installed CLI `update record`
(which removes the marker and audits `update.complete`/`update.failed`). If
the worker fails to record its terminal state or cannot be launched, the
helper reopens the state database only after the worker has exited (no
long-lived handle crosses the replacement) and marks an still-active job
`failed` with `worker_failed`/`spawn_failed` before returning an error.
Successful updates replace the helper binary atomically; the current helper
process exits after the worker returns and the next invocation runs the new
binary. The update job rows and audit trail provide the run record instead of
`helper_state`.

The fixed-argv worker runs as root from the helper process, which has no
private mount namespace (needed for host-visible per-user netns bind mounts),
while the helper retains syscall/address/namespace filters and
`NoNewPrivileges`; its updater writes only the fixed control-plane install and
backup locations (`/usr/local/bin`, `/usr/local/libexec`, `/usr/local/sbin`,
`/usr/share/r3panel`, `/var/backups/r3panel`, `/run/lock`, `/var/tmp`) and the
installer records `/var/backups/r3panel` (`0700 root:root`) in tmpfiles. Direct root `r3panel-update` remains for offline
packages, dry runs, `--check-latest` and explicit rollback. Rejected: letting
the root CLI execute the updater directly as the primary path, exposing an
update endpoint to non-root users or executing network/root work in the panel,
parsing update commands/URLs/paths from queue markers, having the helper stop
its own service, and keeping an old SQLite handle open across state
replacement/rollback.


## ADR-064 — Root dashboard latest-version checks and visible update progress

The root dashboard (`web/src/pages/DashboardPage.tsx`) shows the running
version, last known latest published release, check state, update availability
and the latest update job with explicit percentage, stage progress bar and a
persisted terminal-style log console (schema v22 `percent` and bounded
`update_job_logs`). Mutations use root-only
API/CLI/TUI parity operations: `POST /v1/update/check` (`checkUpdate`) queues a
helper check and `POST /v1/update` (`requestUpdate`, explicit
`target_version` + `confirm:true`) queues a signed update job; `GET /v1/update`
(`updateStatus`) is the shared read model also exposed by `r3panel update
info` and the TUI Dashboard. The background job remains the same privileged
helper/worker flow; the UI polls the read model while pending/running and
shows terminal errors/backups/stages. Schema v21 stores the singleton
`update_check` row (`status`, validated `latest_version`, bounded `error`,
timestamps) so the panel stays offline and no network client is added. The
check worker lists published GitHub releases, skips drafts/unparseable tags,
and selects the highest numeric `X.Y.Z` release rather than relying on
`/releases/latest`. Rejected:
performing HTTPS calls in the network-isolated panel, adding a generic shell
or URL argument to helper markers, adding a progress daemon, or making the
dashboard-only state separate from the shared control/CLI/TUI layer.


## ADR-065 — Per-domain TLS via helper-driven ACME

Domains store `tls_mode` (`off`, `on`, `redirect`), bounded status/error,
expiry and last-check timestamps (schema v23). Enabling TLS queues the user;
the root helper verifies the host, runs the configured `lego` binary with fixed
`--domains`/HTTP-01 webroot/state-directory arguments, validates the returned
certificate/key pair with OpenSSL, installs it root-only under the TLS domains
directory, writes the generated HTTPS server include, and reloads nginx.
Renewal runs from the existing hourly helper timer when expiry is within
`acme_renew_days`; failures are retried hourly and recorded in bounded
`tls_error`. The panel never performs network I/O and never reads private keys.
Wildcard hosts and DNS-01 are intentionally rejected until a DNS provider
workflow exists. Unknown SNI is rejected with a default server using
`ssl_reject_handshake on`; HTTP requests for `redirect` domains get a 301 to the
same HTTPS URL while `/.well-known/acme-challenge/` remains on HTTP. Rejected:
ACME/network code in the unprivileged panel, user-writable certificate paths,
per-request certificate loading in nginx, and implicit wildcard issuance.

## ADR-066 — Full-account backup archives via additive helper jobs

Schema v24 adds `account_backups` pending/running/completed/failed jobs with one active job per user. The panel only records intent (backup, or restore by completed backup id/relative archive path) and enqueues the user; the root helper archives home files plus every active database dump into `<home>/.r3panel/backups/`, records checksum/size/status and audits completion/failure. Database dumps/imports run as the tenant uid/gid over MariaDB unix_socket auth, never root SQL; restore validates the manifest/listing, matches the owning username and active databases, and extracts home entries as the tenant with owner/permission preservation disabled. Portable export/import is the same archive moved to another installation with the same username; cPanel-specific backup parsing is not part of this ADR. Archives count against user quota and remain user-downloadable. Rejected: panel-side filesystem/database access, root SQL import of user archives, storing dumps inside SQLite, owning backup bytes outside user quota, and implicit destructive restore without `confirm:true`.

## ADR-067 — Combined disk/database quota, usage snapshots and bounded logs

Schema v25 adds `databases.size_bytes` and one `user_usage` snapshot row per user (home disk, database bytes, quota comparison/over-quota flag, cgroup CPU/memory/tasks/IO, app/cron log bytes, timestamp). The helper measures with `du -sk`, a root `information_schema` aggregate, cgroup v2 files and log-directory sizing; the panel reads only SQLite. `quota_mb` covers home files plus MariaDB database bytes: when a limited account exceeds the combined quota and has active databases, the helper rewrites base/password database grants to recovery-only privileges (`SELECT`, `DELETE`, `DROP`, `SHOW VIEW`, `EXECUTE`) and restores full grants when usage falls back; home quota remains kernel-enforced immediately, database enforcement is periodic. App/cron `.log` files rotate at `log_max_mb` to `.1` and `.1` files older than `log_retention_days` are pruned. Rejected: panel-side filesystem/DB/stat reads, writing per-user metrics to Prometheus with unbounded label cardinality, deleting active logs, and leaving database storage outside account quota.

## ADR-068 — PHP workers, Composer deploy jobs and app diagnostics

Schema v26 rebuilds `apps` to allow runtime `php`, adds one `app_status` snapshot per app (systemd ActiveState/SubState/MainPID/NRestarts/Result/ExecMainStatus/MemoryCurrent/TasksCurrent, bounded error, bounded helper-captured log tail and timestamp) and `app_deployments` jobs. PHP worker commands resolve `php`/configured CLI alias to the account's `php_cli_bin{version}` and require PHP hosting enabled; other runtimes keep direct argv. Deploy is a helper job (unique active per app) that runs fixed Composer `install` argv through `systemd-run` as the tenant in the user slice with a symlink-free working directory under the home, app env file, home-scoped Composer dirs and bounded output; it never accepts arbitrary deploy commands or marker payloads, and try-restarts the app on success. Diagnostics expose sampled health/status/restarts/backoff (`always`, 3s)/log tail/latest deployment via API/CLI/WebUI without giving the panel systemctl access. Rejected: shelling out in the panel, running Composer as root, arbitrary per-app deploy scripts, and live unbounded log streaming from the helper.

## ADR-069 — Suspension lifecycle, TOTP two-factor auth and notification inbox

Schema v27 rebuilds `users` for a distinct `suspended` state with
`suspended_at`/`suspended_reason`, and adds `user_totp`, `user_recovery_codes`
and `notifications`. Suspension revokes all panel sessions immediately and
rejects subsequent logins; the helper removes readiness, PHP pools, app units,
managed keys, Dufs/files units, netns and cron scheduling, excludes the user
from web/TLS maps and revokes database grants from the tenant plus database
password accounts. Resume returns to `stopped` so service restoration is an
explicit operator start; the last active root account cannot be suspended.
TOTP is implemented in dependency-free Rust (RFC 6238 HMAC-SHA1, 6 digits/30s,
±1 window), stores the secret sealed with the local state key using AAD
`totp:<user_id>`, keeps only SHA-256 hashes of eight one-use recovery codes and
enforces replay protection with `last_used_step`. Login accepts optional
`totp_code` and returns 401 `totp_required` when omitted; Basic auth is
rejected while enabled; disable requires password plus TOTP/recovery code and
revokes other sessions. Notifications are per-user rows generated by
suspend/resume, TOTP events, backup/deploy completion/failure, quota
transitions and bandwidth warnings/limits, read/marked only by the owning user
through API/CLI/WebUI/TUI-surfaced state. Rejected: reusing `stop` for
suspension, helper/panel-side clear-text TOTP secrets, per-IP-only replay
tables, trusting Basic auth while TOTP is enabled, and email/SMS delivery (no
mail infrastructure is part of r3panel).

## ADR-070 — Multi-tenant hardening, capacity metrics and load validation

No schema change is needed: hardening derives from existing state and
configuration. Nginx declares host-keyed `limit_conn_zone`/`limit_req_zone`
zones once at `http` scope and hosted site servers inherit 32 connections per
`$host`, 20 r/s with a 40-request burst, bounded client/server timeouts and
503/429 limit statuses from `locations.conf`; the panel server uses the same
timeouts while `/v1/` keeps its 64 KiB body cap. The panel bounds notifications
to the newest 200 per user and prunes read notifications and audit rows older
than 90 days on API open and helper reconcile. `/v1/metrics` and Prometheus add
capacity gauges (usage snapshots, disk/database totals, database-restricted
users, apps, active deployments/backups) plus API request/failure totals and
the `suspended` user state; JSON metrics gain `api` and `capacity` objects.
`scripts/load-test.sh` provides a dependency-free concurrent smoke with
allowed-status validation, exercised by integration alongside a second tenant
for filesystem/database/API isolation and per-host burst isolation (the
exhausted tenant returns 429/503 while the panel and second tenant stay 200).
Rejected: per-tenant nginx workers (host-keyed limits bound shared workers
without a process per tenant), trusting app-level login throttles to protect
hosted traffic, unbounded notification/audit growth, and external load-test
dependencies or a metrics daemon.

## ADR-063 — Schema v20 feature gates, apps, PHP modes and sub-path routes

Schema v20 adds package/override feature gates (`sftp_enabled`,
`webdav_enabled`, `ssh_shell_enabled`, `php_enabled`, `php_mode`, `max_apps`,
`cron_enabled`, with `max_domains`/`max_databases` defaulting to 1 and 0
disabling routing/creation), first-class `apps`, three-kind `domains`
(`php`/`static`/`app`) and `domain_path_routes`. The shared control layer
validates every mutation and the root helper re-validates/resolves effective
limits before converging services. Apps run as direct-argv systemd units (no
shell) in the user slice and private netns; PHP has multi-version shared pools
(`/run/php/php<ver>-fpm-<username>.sock`) and optional isolated per-user masters
with private `PHP_INI_SCAN_DIR` and approved extension toggles, while per-domain
INI settings are strictly whitelisted and passed via FastCGI `PHP_VALUE`.
Routing stays data-only: generated maps carry verified host targets and route
match/suffix/kind/proxy/root tables, rendered only after validation, with
longest-prefix precedence and static prefix stripping/app URI preservation.
SSH uses static two-group gates rather than per-user Match blocks, and home
mode is `0711` only when Nginx needs traversal (`0700` otherwise) under
`0711 root:root` `/home`. Rejected: per-user sshd Match rewrites, arbitrary
PHP INI/extension input, panel-authored nginx directives, per-app root daemons,
and default-on app hosting. The WebUI/API/CLI/TUI share the same validation and
OpenAPI parity tests; optional `GITHUB_TOKEN` authentication is used only for
GitHub API download rate limits, never stored in state.

## ADR-070 — Scheduled/off-host backups, custom TLS and cPanel import (schema v28)

`account_backups.offsite_path` records the verified root-owned off-host copy;
the hourly helper schedules due backups when `backup_schedule_hours > 0` and
copies archives atomically to `backup_offsite_dir/<username>/` after verifying
size/SHA-256, retaining `backup_offsite_keep` newest copies. An offsite
failure fails the job rather than reporting a partial success; restore drills
copy the offsite archive back under the account's `.r3panel/backups/` path and
use the existing validated restore path (documented in `docs/operations.md` and
exercised by integration).

`domain_custom_tls` stores a customer certificate/key bundle as
ChaCha20-Poly1305 ciphertext keyed by `secrets.key` with AAD
`r3panel-domain-tls:<host>`; `domains.tls_source` reports `acme` vs `custom`.
The helper decrypts and validates the pair with OpenSSL (current, key match,
hostname coverage), installs root-only files and reports status/expiry/errors.
Custom bundles take precedence over ACME and are never auto-renewed. App logs
move to the root-owned `app_log_dir` tree and app env files stay in
root-owned `<run_dir>/<username>/env` with anchored no-follow writes and tail
reads; app execution itself remains shared-kernel tenant code and is documented
as trusted-account-only unless externally sandboxed.

`scripts/import-cpanel.sh` is a root-only migration helper for a documented
`cpmove-<user>` subset (home, userdata domains, source-prefixed SQL dumps,
5-field cron entries, custom TLS pairs); it validates archive members, stages
root-only, imports files/SQL as the tenant and uses normal control/CLI paths
for DB/domain/cron/TLS so helper convergence and audit rules still apply.
