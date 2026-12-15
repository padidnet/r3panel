# Decisions

Short records of choices that shape the code. Each entry states the decision,
the reason, and what was rejected.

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

Cron is one static unit template per user (`r3panel-cron@<id>.timer` / `.service`)
with `User=`, `ProtectSystem=strict`, `PrivateTmp`, `NoNewPrivileges`,
`MemoryMax`, `TasksMax`. systemd guarantees a job never overlaps itself.
Rejected: an in-process scheduler, per-user crontabs (no sandboxing).

## ADR-005 — One uid per user

Each user gets a dedicated uid/gid. This is the isolation boundary and the
database identity (ADR-017). Rejected: a shared web user.

## ADR-006 — SQLite (WAL) for panel state, MariaDB for user data

Panel state is small and local: SQLite with WAL, one writer, short transactions.
User applications require MySQL, so each gets its own database. Rejected: one
server for both, JSON files (no transactions or constraints).

## ADR-007 — The panel stores no secrets

No database passwords, no tokens, no certificates. Database access is by uid
(ADR-017); application secrets live in user files (`0600`). Rejected:
encrypted secrets with a local key (same-disk key adds no protection).

## ADR-008 — Static systemd templates; the panel never authors units

A panel that writes units consumed by root is a privilege-escalation path.
Templates are root-owned and static; instances vary only the validated id.
Rejected: generated unit content, a root helper daemon.

## ADR-009 — Quotas via filesystem project quotas

Kernel-enforced limits (XFS `pquota` or ext4 project quota). Provisioning fails
if the filesystem cannot enforce them. Rejected: `du` loops (slow, racy).

## ADR-010 — No public file API

Operator file operations travel over the unix socket; users serve their own
files. Rejected: an HTTP file API with hand-rolled authorization.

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
helper reads the desired state from SQLite and converges. Rejected: the panel as
root, a privileged daemon with a protocol, panel-generated pools.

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

## ADR-022 — Two roles

`root` manages all users and users; `user` manages only assigned users
through `user_users`. No per-user role in v1; a read-only role is additive
later. Rejected: reseller and package hierarchies.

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
Rejected: JWT (revocation problems), localhost TCP, separate daemons per feature.

## ADR-028 — Reserved OS usernames (superseded in v11)

Schema v11 makes the username an OS account, home directory and DB prefix, so
reserved system/r3panel names (`root`, daemons, `mysql`, `nginx`, `cron`,
`admin`, `sudo`, etc.) are rejected by `hosting::validate_username`. The
grammar is lowercase `[a-z][a-z0-9_]{2,31}`. This avoids OS account/group
collisions without needing a separate display identity; `display_name` carries
human-facing labels.

## ADR-029 — Audit and logs

Append-only audit of actor, user, action and detail, retained 90 days.
Per-user access/error logs rotated daily, 14 days, 100 MB cap by default, all
configurable. Rejected: audit in flat files (tamperable, no queries).

## ADR-030 — Releases and testing

Semver tags; static musl binaries for x86_64 and aarch64; SHA-256 plus minisign
signature; changelog from commits. Unit and integration tests run against real
nginx, php-fpm and MariaDB in CI; unit files are checked with
`systemd-analyze verify`; sandbox behaviour is exercised on a nightly disposable
VM. Rejected: untested sandbox claims, unsigned artifacts.

## ADR-031 — Uniform r3panel namespace, two binaries from one crate

Every name — binaries, units, directories, user users and databases — uses the
product prefix: `r3panel`, `r3panel-helper`, `<username>`, `r3panel-cron@<id>`,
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

The privileged helper runs with `ProtectSystem=strict`, an empty network surface
and a system-call allowlist. Four exceptions are required by the work it does:
`AF_INET`/`AF_INET6` for `nginx -t`, a writable `/var/log` for `php-fpm -t`,
`RestrictSUIDSGID=no` because user trees are setgid so nginx can read files,
and mode `0751` on `/run/r3panel` so a user can traverse to its own cron
wrapper (other users' runtime directories stay `0750`). Each is listed in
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
`ForceCommand internal-sftp -d /<username>`, and points the global
`AuthorizedKeysFile` at `/etc/r3panel/authorized_keys/%u` (root-owned `0644`).
User keys are validated twice (panel and root helper) before no-follow
writing; user-owned `.ssh/authorized_keys` is ignored. SFTP enables password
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
cookie or HTTP Basic panel credentials, applies the shared login throttle,
checks user assignment, and strips credentials before Dufs. `stop`/`stopped`
leaves file access available (matching SFTP); a future distinct `suspended`
state can block files and database access. Rejected: Dufs `--auth` secrets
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

## ADR-044 — Real per-user crontabs through the cron daemon

Cron jobs are stored in SQLite and rendered by the helper into the user's
crontab via `crontab -u <username> -` (the immutable OS username); disabled jobs are skipped; stop clears
the crontab; delete removes it. Both panel and helper validate five-field
schedules and reject control characters in commands, escaping `%` for crontab
syntax. Rejected: custom scheduler/daemon (time-zone, overlap and missed-run
edge cases), keeping the old `cron.php` systemd timer (not arbitrary commands).

## ADR-045 — Root-owned Adminer wrapper performs passwordless login

`/usr/share/r3panel/index.php` is a root-owned wrapper around the pinned
Adminer file. nginx derives `R3PANEL_DB_USER=<username>` from the authenticated
URL id; the wrapper pins Adminer's credentials to `localhost` / that account /
empty password, overrides `login()` to accept only that identity, and
auto-submits the prefilled form once. MariaDB authenticates the PHP-FPM worker
by unix_socket uid; multiple user databases appear in Adminer's database list.
Rejected: Adminer password auth, passing credentials in the URL, panel-side
database CRUD endpoints.


## ADR-046 — Adminer is fetched and verified, not vendored

The upstream Adminer 6.3.2 single PHP file is about 4,846 lines / 576 KB and is
third-party code, so it is not tracked in this repository. `install.sh` embedded Adminer wrapper
contains only the 61-line r3panel wrapper and a root-only `fetch.sh` that
downloads the pinned upstream release URL, verifies its SHA-256, and installs
it root-owned `/usr/share/r3panel/adminer.php`. Rejected: vendoring a large
minified upstream file in the audit surface (first tried in rc.46), or running
Adminer via a second web runtime such as FrankenPHP (duplicates TLS/PHP and
breaks per-user uid/unix_socket authentication).


## ADR-047 — Dufs is fetched and verified, not vendored

Like Adminer, Dufs is an external root-owned dependency. `install.sh` pinned Dufs download
pins Dufs 0.47.0 for x86_64 and aarch64, downloads the upstream release
tarball, verifies both tarball and extracted binary SHA-256, and installs it
root-owned `0755` (default `/usr/bin/dufs`). Deployment therefore needs network
or a local cache/mirror; runtime services remain local. Rejected: vendoring the
binary in Git (large opaque blob), unpinned latest download (supply-chain drift).

## ADR-048 — Boot convergence, per-domain PHP, bounded cron, integration CI

`r3panel-helper boot` runs as a systemd oneshot before php-fpm/nginx and
recreates volatile `/run/r3panel/<username>` directories, Dufs backend dirs, readiness
files, and per-job cron wrappers/crontabs for running users without reprovisioning
databases/pools. Domains carry a PHP version; the helper maintains one FPM pool
and socket per (user, PHP version) used by their domains. Custom web paths are
created with anchored no-follow operations. Cron jobs run through root-owned
per-job wrappers with `timeout(1)`, `ulimit -v`, and timestamped logs under the
user's `logs/cron/<job>.log`. A real integration CI job runs nginx, php-fpm,
MariaDB, systemd, cron, Dufs and Adminer on an ephemeral Ubuntu VM against the
installed units and `scripts/integration.sh`.
