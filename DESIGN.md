# Design

## What this is

A minimal shared hosting panel for PHP applications. One instance manages one
server; there is no notion of a zone, region or cluster in the core.

- **User** = one file tree, one database, one scheduler, isolated from every
  other user.
- **User** = a panel account with zero or more user assignments.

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
- Certificate issuance and renewal in the core (TLS is optional and external).
- Mail, FTP, resellers, hosting packages, one-click installers.
- Multi-server orchestration.
- Git-based deployment in v1.
- A public file API.
- Non-PHP runtimes.

## Components

| Component | Responsibility | Privilege |
|---|---|---|
| **r3panel** | state, operator API, orchestration | unprivileged, `AF_UNIX` only, no network |
| **r3panel-helper** | the only privileged entry point: users, trees, pool files, map reload, grants, quotas, purges | root, `libexec`, started only by systemd |
| **nginx** | HTTP, host routing, static files, FastCGI | binds 80 (and 443 if the operator supplies TLS) |
| **php-fpm** | user PHP execution | root master, per-pool uid drop |
| **MariaDB** | user databases | unix socket |
| **OpenSSH** | user SFTP over `internal-sftp`, parent chroot | root daemon, user session uid |
| **Dufs** | per-user web file manager and WebDAV over a Unix socket | user uid, always-on `r3panel-dufs@<username>.service` |
| **cron** | per-user crontabs written by the helper from SQLite | user uid |
| **systemd** | cron timers, Dufs/file socket units, sandboxing, config reload, purge timer | PID 1 |
| **kernel** | uid/GID isolation, socket permissions, quotas | — |

TLS is deliberately absent from this table: certificates are operator- or
user-managed, like in established panels. The core generates plain HTTP
server blocks; an optional, operator-owned include adds `:443`.

## Control-plane units

| Unit | Role |
|---|---|
| `r3panel.service` | unprivileged JSON API on a unix socket; the future UI is served by nginx |
| `r3panel-helper.service` | one-shot root run: drain the queue, purge expired users, reload nginx/php-fpm |
| `r3panel-queue.path` | starts the helper when a request file appears |
| `r3panel-helper.timer` | daily trigger: purge and queue backstop |
| `r3panel-cron@.service` / `r3panel-cron@.timer` | per-user cron template |
| `r3panel-dufs@.service` | always-on per-user Dufs on the private backend socket |
| `r3panel-files@.socket` / `r3panel-files@.service` | public `files.sock` owned root:`r3panel-web`, bridged on demand by `systemd-socket-proxyd` |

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
| `quota_mb`, `quota_inodes` | filesystem quota |

Isolation layers, each enforced by something we do not write:

| Layer | Mechanism |
|---|---|
| filesystem | user tree owned `<username>:r3panel-web`, mode `2750` (setgid) |
| process | php-fpm pool with `user=`, `group=`, `open_basedir` |
| socket | `web.sock` owner user, group `r3panel-web`, `0660`; `files.sock` root, group `r3panel-web`, `0660`; Dufs backend in user-private `0700` `dufs/` directory |
| SFTP | OpenSSH `internal-sftp` chrooted to root-owned `/home`, start directory `/<username>`, root-owned `AuthorizedKeysFile`, public key only (password auth planned) |
| file access | Dufs as user uid over Unix socket; nginx `auth_request` cookie or Basic panel auth; no Dufs `--auth`, no symlink escape |
| database | one database, one account, grants scoped to it |
| scheduler | static systemd unit with `User=`, environment-file paths, `ProtectSystem=full`, `NoNewPrivileges`, `MemoryMax`, `TasksMax` |
| panel data | `user_id` on every row, one authorization check |

## Identity

Users and panel users share one rule:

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

## Users and roles

| Role | Can do |
|---|---|
| `root` | everything: all users, user management |
| `user` | only the users assigned in `user_users` |

`user_users` is a plain binding table: a user has zero or more users. There
is no per-user role in v1; a read-only role is an additive later change.

## Naming

`r3panel` is the service namespace; the immutable username is the user object.
[`src/names.rs`](src/names.rs) is the only place that builds these strings:

| Object | Pattern | Example |
|---|---|---|
| file tree | `<user_root>/<username>` | `/home/shop` |
| runtime dir | `<run_dir>/<username>` | `/run/r3panel/shop` |
| FastCGI socket | `<run_dir>/<username>/web.sock` | `/run/r3panel/shop/web.sock` |
| PHP-version socket | `<run_dir>/<username>/web-<php>.sock` | `/run/r3panel/shop/web-8.5.sock` |
| public files socket | `<run_dir>/<username>/files.sock` | `/run/r3panel/shop/files.sock` |
| Dufs backend socket | `<run_dir>/<username>/dufs/dufs.sock` | `/run/r3panel/shop/dufs/dufs.sock` |
| authorized_keys file | `<authorized_keys_dir>/<username>` | `/etc/r3panel/authorized_keys/shop` |
| Unix user / group | `<username>` | `shop` |
| database | `<username>_<suffix>` | `shop_db` |
| database user | `<username>` | `shop` |
| crontab | `crontab -u <username>` | `crontab -u shop` |
| Dufs service | `r3panel-dufs@<username>.service` | `r3panel-dufs@shop.service` |
| files proxy | `r3panel-files@<username>.socket` / `.service` | `r3panel-files@shop.socket` |
| PHP pool | `<pool_dir>/<username>.conf` | `/etc/php/8.2/fpm/pool.d/shop.conf` |
| web group | `r3panel-web` | — |

No module may concatenate these names itself. Database suffixes are validated
by the panel and stored as the full `<username>_<suffix>` name.

## Lifecycle

```
(absent) → starting → running ⇄ stopping → stopped
                 ↘ error (requires operator action)

running | stopped → deleting → deleted → (retention) → gone
```

- `running` is the only state in which nginx routes requests and the cron timer
  is enabled.
- `stopped` disables the cron timer and removes the php-fpm pool and readiness
  file, so web requests fail closed with a clean 503. File access (SFTP and
  Dufs/WebDAV) intentionally stays available while stopped; a future distinct
  `suspended` state can block files and database access.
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

Commands available to operators: `user add`, `user start`, `user stop`,
`user delete --yes`, `user display-name`.

## Scheduler and crontabs

cPanel-like cron jobs are real per-user crontabs managed by the standard `cron`
daemon. Jobs live in SQLite (`cron_jobs`); the helper validates schedule and
command again and writes the crontab with `crontab -u <username> -`. Running
users get their enabled jobs; stopped users have an empty crontab and deletion
removes it. Commands run as the user uid, never root, and `%` is escaped for
crontab syntax. The old `r3panel-cron@` timer running `cron.php` was removed.
Long-running polling daemons are not a shared-hosting model; use cron/webhooks.

## Domains

A user has **zero or more domains**. The core has no concept of a zone and
does not create `<username>.<zone>` names; an external control plane may add one
through the API as a bootstrap, but that is not default behaviour.

Domains are validated (`[a-z0-9-]` labels, two or more, punycode only) and
stored as host → user. The panel only records bindings; the **root helper**
renders the nginx `map`s (known host, derived root, derived socket, derived
readiness) after validating every row, and rewrites them on every reconcile.
The panel has no write access to nginx configuration, so a panel compromise
cannot choose a filesystem root or a FastCGI socket. See the routing-policy
boundary in SECURITY.

## Files: SFTP and Dufs

OpenSSH `internal-sftp` uses the root-owned parent `/home` as its chroot
and a generated per-user `Match User <username>` block with
`ForceCommand internal-sftp -d /<username>`. The user tree stays user-owned
`2750`, so the whole tree is visible to the user and new files get user
ownership. The generated include sets the global `AuthorizedKeysFile` to the
root-owned `/etc/r3panel/authorized_keys/%u`; the helper validates stored keys
again before writing them and never trusts user-owned `.ssh/authorized_keys`.
Root helper accounts use `*` in the shadow password field so OpenSSH permits
public-key authentication while password/keyboard-interactive auth remains
disabled.

Dufs is always-on per user (`r3panel-dufs@../.service`) and runs as the user
uid/gid against `/home/<username>`. It binds a private backend socket under
`/run/r3panel/<username>/dufs/`; the public `/run/r3panel/<username>/files.sock` is owned
root:`r3panel-web` by `r3panel-files@<username>.socket` and bridged by the
socket-activated `systemd-socket-proxyd` template `r3panel-files@<username>.service`.
nginx terminates the panel host route `/files/<username>/` and calls
`/v1/files/authorize` with `auth_request`. That endpoint accepts either the
panel session cookie or HTTP Basic panel credentials (for WebDAV clients),
applies the shared login throttle, and checks user assignment. Credentials
are stripped before proxying to Dufs. `stopped` leaves both file services
available; delete stops/disables the units and removes the root-owned key file
and sshd Match block.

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

The static server block lives in [`deploy/nginx/r3panel-site.conf`](deploy/nginx/r3panel-site.conf);
the operator includes it and the generated map from `http {}`. Host setup also
creates the `r3panel-web` group and adds the nginx worker user to it, so the
worker can connect to user sockets.

TLS is optional: if the operator supplies a certificate include, nginx serves
`:443`; otherwise the user is plain HTTP. The core never issues, stores or
renews certificates.

Wildcard bindings need wildcard certificates, and a wildcard covers exactly one
label. `*.example.com` does not cover the apex or `a.b.example.com`; add SANs or
separate certificates for those. The deploy guide and
`deploy/nginx/r3panel-site-tls.conf.example` cover issuance, renewal, key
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
GRANT ALL PRIVILEGES ON `shop_shopdb`.* TO 'shop'@'localhost';
```

The kernel uid is the credential: nothing to store, rotate or leak, and another
user cannot use the account even if it knows the name. Each database can also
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
- Module dependencies are layered and acyclic; `scripts/architecture.py`
  enforces the direction (`api -> control -> store`, with `serve` above `api`).
- Clippy denies warnings, cognitive-complexity findings, `todo!`,
  `unimplemented!` and `dbg!`.
- The public library surface is snapshotted in `scripts/public-api.txt`,
  including types, functions, fields, enum variants, trait methods, trait associated types and trait associated constants.
  Intentional additions are made by running `scripts/public_api.py --write`
  and reviewing the diff; accidental exports fail CI. A fixture under
  `scripts/fixtures/` exercises variants, traits and nested items so the
  parser itself is tested in CI.
- Line counts are recorded during review, not used as a CI gate.
- No `unsafe`, no `build.rs`, at most 12 direct dependencies.
- One error enum per module; no `anyhow` in state paths.
- Fail closed: unknown config key, unknown state, invalid input are errors.
- The panel writes data, never logic: no units, no nginx directives, no pools.
- Usernames never become paths, units or database names; only ids do.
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
5. **Web UI** — static files served by nginx, no framework.
6. **Migration** — import users from the existing panel.
