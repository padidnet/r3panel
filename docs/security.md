# Security

Security is delegated wherever the kernel, systemd or another audited project
can enforce it. This document states what we trust, what remains ours, and what
we deliberately refuse to build.

## Assets

1. User files and databases.
2. Panel user credentials and sessions.
3. The host itself.

By default the panel stores no database passwords and no certificates. Session
tokens and scoped API tokens are stored as SHA-256 hashes (API token secrets are
256-bit random values and shown once at creation); token metadata includes
name, scopes, optional expiry and last-used time. Optional per-database password
users (ADR-046) store only ChaCha20-Poly1305 ciphertext in SQLite with a
separate root-readable `0600` key; one-time OS password handoff files are
transient under the root-helper path (ADR-048).

## Adversaries

| # | Adversary | Capability |
|---|---|---|
| A1 | anonymous internet | arbitrary HTTP to nginx |
| A2 | compromised user application | code execution as the user uid |
| A3 | authenticated panel user | operator API within their user assignments |
| A4 | attacker with a stolen session | operator API as that user |
| A4b | attacker with a stolen API token | scoped JSON API or Dufs/WebDAV access as the owning user within token scopes until revoked/expired |
| A5 | local unprivileged process | read world-readable files, connect to world sockets |
| A6 | supply chain | malicious crate, release artifact or signing key, nginx/php-fpm update |
| A7 | physical/disk access | read the database at rest |

## Trust boundaries

```
A1 → nginx → php-fpm → user code
A3/A4 → unix socket → r3panel → SQLite
r3panel → systemd (fixed units) → r3panel-helper (root, fixed argv)
r3panel-helper → Unix users, user files, pool files, nginx map, sshd include, authorized-keys files, DB grants
user code → MariaDB unix socket (identity = uid)
SFTP client → sshd → user uid (chroot root, start directory /id)
WebDAV/browser/automation → nginx auth_request (cookie/Basic/scoped token) → files.sock → user Dufs
browser → nginx :8443 static UI (/usr/share/r3panel/web) and same-origin /v1/ → unix socket → r3panel (cookie + CSRF or scoped token)
automation → nginx /v1/ → unix socket → r3panel (Bearer/Basic scoped API token)
CLI/root dashboard API → update_jobs/update_check + empty trigger markers → r3panel-queue.path → r3panel-helper (root) claims check/job → fixed worker r3panel-update (--check-latest / --helper-job)
release assets → r3panel-update (root worker) → pinned Ed25519 key verifies SHA256SUMS → staged binaries/web → state backup/preflight → r3panel/helper/web activation → update_jobs result
```

The panel has **no TCP listener** and no outbound network:
`RestrictAddressFamilies=AF_UNIX` and `IPAddressDeny=any` in its unit. The
operator API listens on `/run/r3panel/api.sock`, mode `0660`
(`r3panel:r3panel-web`); nginx proxies `/v1/` from a dedicated TLS host. The
primary session cookie is `__Host-r3panel`, with per-account multi-session
cookies `__Host-r3panel-a-<username>` when more than one account is saved in a
browser jar; all are `Secure`, `HttpOnly` and `SameSite=Strict`, so plain-HTTP
deployments cannot authenticate and page scripts cannot read tokens. The
non-secret `X-R3Panel-Account` header only selects which account cookie a panel
tab uses (a header naming no matching cookie fails closed); Adminer/Files
`auth_request` instead matches the tenant path against the cookie jar and only
accepts a matching user or root session.

TLS is outside the core except per-domain metadata and sealed custom bundles.
The panel's own `:8443` certificate and `:443` include paths remain
operator-owned root files. The installer's self-signed default includes the
hostname, loopback and local interface IP SANs. For a publicly trusted IP
certificate the installer ships a root-owned HTTP-01 challenge location
(`/var/lib/r3panel-acme-www`, served before host routing) and a validating
deploy hook (`/usr/local/sbin/r3panel-acme-deploy`); the operator runs the ACME
client (lego recipe in `docs/deployment.md`) and renewal timer. For hosted
domains the helper invokes configured `lego` HTTP-01 with fixed argv and writes
root-only `/etc/r3panel/tls/domains/<sha256(host)>/` pairs; customer custom
certificates/keys are stored only as ChaCha20-Poly1305 ciphertext sealed with
`secrets.key` (AAD `r3panel-domain-tls:<host>`) and validated/installed by the
root helper with OpenSSL before nginx reload.

## Routing policy boundary

The nginx `map` is privileged **routing policy**, not application data. Each
entry selects three security-sensitive targets for a host: the filesystem root
nginx may serve, the FastCGI socket it may execute against, and the readiness
marker that decides 503.

A client chooses the `Host` header, and DNS `A`/`CNAME` records do not
authenticate a request. Authorization is the DNS TXT proof checked before a host
enters the map; routing records alone are never treated as ownership.

If the unprivileged panel could author that map, a panel compromise would become
a confused-deputy escalation:

| Tampered target | Consequence |
|---|---|
| `root /` or `root /etc` | arbitrary file read as the nginx worker (passwd, configs, other users) |
| `socket unix:/run/r3panel/<other>/web.sock` with that user's root | execute another user's PHP **as that user** |
| `socket 127.0.0.1:<port>` | FastCGI-shaped SSRF against local services |
| `ready /etc/passwd` | readiness bypass |
| a symlink inside a user tree | static file escape outside the tree |

The bug classes have names, and auditors should look for them explicitly:
**confused deputy**, **trust-boundary violation**, **path traversal / arbitrary
file read**, **cross-user routing**, **SSRF**, **target injection** (the
data-only variant of configuration injection), **symlink escape**, and
**TOCTOU** between validation and reload.

Controls, in order of importance:

1. **Only the root helper writes the map.** The panel stores domain bindings in
   SQLite and enqueues; it has no write access to nginx configuration.
2. **Targets are derived, never stored.** Root, socket and readiness come from
   the immutable username in `names.rs`; the database cannot name a path.
3. **The helper validates every row before rendering** (canonical hostname,
   username grammar). An invalid row aborts the rewrite, leaving the last good map.
4. **The static site block is root-owned** and the map contains only `map`
   entries; there is no directive injection surface.
5. **`disable_symlinks on`** prevents a user symlink from escaping its tree.
   A blocked *static* symlink falls through `try_files` to the application's
   front controller, so the status can be 200 with the app body — the linked
   file is never served. A PHP symlink returns 404. Auditors should compare the
   response body, not only the status.
6. **Reload only after `nginx -t`**, and the helper rewrites the map on every
   run, so tampering is repaired on the next timer tick even without a user
   action.

Residual risks, accepted for now:

- Cross-user hostname binding is mitigated by DNS verification: the helper
  checks `_r3panel.<host>` TXT and records the proof in a root-only store. A
  compromised panel can create *pending* rows and forge the advisory status
  column, but the map ignores both. Ownership drift is bounded by periodic
  re-validation (30 days) with a 24-hour grace window, so a transient resolver
  failure does not de-route a working site. Residual: DNS spoofing or an
  on-path attacker who can forge the TXT answer, and the grace window itself
  (a host whose record was removed stays routed for up to 24 hours).
- The nginx worker can read every user tree because it serves them. A bug that
  escaped the derived-target rule would expose that; the rule lives in one
  function and is tested against tampered rows.
- The map file is root-owned and is rewritten by the helper on every run. A
  panel that tampers with the database cannot choose a target, and a panel that
  tries to write the map is denied by the filesystem; the next timer tick
  repairs any manual damage.
- nginx, kernel and hardware vulnerabilities are out of scope.

## Apps are shared-kernel tenant code (not containers)

The long-running apps feature (`python`, `node`, `lua`, `binary`, `custom`, and
`php` worker runtimes) executes arbitrary tenant-controlled commands directly
as the tenant uid inside the standard systemd user slice and per-user network
namespace. It is **not** a container, VM, gVisor/Firecracker sandbox or CageFS.
Interpreted runtimes are not a security boundary: Python `ctypes`/CFFI, Node
native addons/`child_process`, Lua/LuaJIT FFI and static binaries can make raw
system calls just like any tenant process. Tenant accounts can also race
filesystem paths, exhaust inodes/disk with `node_modules`/virtualenvs, and
receive the same helper/nginx/cron exposure as PHP tenants. App logs and
environment files are kept in root-owned directories (`app_log_dir` and
`<run_dir>/<username>/env`) and the helper uses no-follow anchored operations,
but that only protects the root helper; it does not isolate tenants from the
kernel. **Only enable app hosting for trusted accounts unless you place
untrusted code in external containers/microVMs or a separate host.** Use user
slices (`cpu_quota_percent`, `memory_limit_mb`, `max_processes`,
`bandwidth_rate_kbps`), project quota/inode limits and isolated PHP mode for
defense in depth, and document the trust decision with customers. The WebUI
shows this warning on the Apps page and package editor.

## Privilege surface

| Thing | Privilege | Why it is acceptable |
|---|---|---|
| nginx master | root, worker `r3panel-web` | binds 80/443; standard distro component |
| php-fpm master | root | distro component; drops to the pool user |
| **r3panel-helper** | root | the only privileged code we write: fixed argv, no network, one reviewed file |
| purge timer | root | deletes expired user trees and databases |
| config reload path unit | root | runs `nginx -t` then reload on a data-only map |
| MariaDB `root@localhost` | socket only | used only by r3panel-helper for grants |
| OpenSSH `sshd` | root auth/chroot, session uid user | distro component; `internal-sftp`, password auth plus optional public keys, root-owned keys, generated Match blocks |
| Dufs | user uid | static unit, no TCP, private Unix socket, no symlink escape, no `--auth` secrets |
| `systemd-socket-proxyd` (files) | user uid | socket-activated bridge from root:`r3panel-web` `files.sock` to private `dufs/dufs.sock` |
| systemd | PID 1 | trusted base system |
| r3panel | none | no capabilities, `AF_UNIX` only |
| **r3panel-helper update job** | root | claims a validated pending job from SQLite after the empty trigger marker; fixed worker path/argv, no marker commands/URLs/paths, one active job, closes DB before worker, does not stop itself; helper sandbox writes only fixed control-plane/backup/staging paths |
| **r3panel-update** | root | root-only worker: `flock`, pinned Ed25519 signature + SHA-256 verification, staged extraction, root-only backups, fixed install paths, control-plane unit stop/start only, preflight + health check + rollback; invoked by helper job or root maintenance, never network/panel input |
| GitHub release signing key | offline/CI secret | Ed25519 private key exists only as the repository secret; public key pinned in `scripts/release-key.pub.pem`; release workflow fails closed if missing/mismatched |

The panel cannot author a php-fpm pool (a root master would trust it), cannot
modify unit templates, and cannot write outside its own state directory. It
writes user intent to SQLite; only the root helper writes the nginx `map`
include. State-changing API and helper actions record audit rows; helper rows
use a NULL actor because they run as the system/root helper. Panel state uses fixed modes (`0750` state, `0751` runtime, `0700`
queue, `0600` database), enforced by `init` and `doctor --fix`.

## Database identity

Each user's MariaDB account is named `<username>` and authenticated by
`unix_socket`. The credential is the kernel uid; no password exists.

| Property | Result |
|---|---|
| User app connects over `localhost` | authenticated by uid, no secret |
| User app tries another user's database | `GRANT` denies it |
| User tries `CREATE DATABASE` via Adminer/SQL | denied: no global `CREATE` privilege and Adminer create route returns `403` |
| User creates/alters/drops/truncates tables | allowed: database-scoped grant includes `DROP` (MariaDB may display it as `ALL PRIVILEGES ON <db>.*`, never `ON *.*`); table actions are not panel-managed |
| User tries database deletion via Adminer UI | denied: wrapper blocks database-list `drop` POST and database route; panel/helper deletes as root |
| User issues direct SQL `DROP DATABASE` on own database | possible because MariaDB `DROP` is database-scoped; Adminer wrapper/panel lifecycle are the database create/delete boundary |
| A different Unix user tries the account | `unix_socket` rejects the uid |
| Panel is compromised | it holds no database password and no grant rights |
| TCP is hard-coded in an app | opt-in password user per DB (`r3panel_db_<db>`), encrypted secret in SQLite with separate `0600` state key; reveal/rotate logged |

The accepted exposure is that any process running as the user uid can reach
that user's database. That is the isolation boundary.

## Invariants

1. Unknown host, user, state or session fails closed (421/503/403).
2. The panel never accepts an absolute path from a caller; user roots are
   derived from the validated id, and the root helper rejects any stored root
   that does not match the derived path. Privileged path writes are anchored
   with `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`.
3. No string is passed to a shell. Every process launch uses fixed argv.
4. The panel writes data, never logic: map entries only, validated and escaped.
   `init` and `doctor --fix` obey the same boundary: they may create panel
   state paths, normalize their modes, and migrate the database, but never
   write the nginx map or routing config.
5. `r3panel-helper` validates every argument (id range, username grammar,
   configured PHP version, database prefix) and refuses anything else.
6. No user shares a database account with another user.
7. Usernames are validated lowercase OS names and are the only path, unit and
   database-prefix key; ids are never used in system names.
8. Only root writes routing policy; the panel writes intent to SQLite.
9. Routing targets are derived from the user username, never stored or accepted.
10. Only hosts with a DNS proof in the root-owned verified store are routed.
11. The queue carries user ids, never commands; the helper derives the action
    from the database.
12. Hostnames are validated DNS names; they become map keys, never directives.
13. Database password secrets enter SQLite only as ChaCha20-Poly1305 ciphertext
    bound to the database name; the key is `<state_dir>/secrets.key` (`0600`).
    Plaintext never appears in logs, audit rows, list responses or helper
    command logs; only authorized `reveal`/`rotate` responses return it.
22. Username renames are explicit root-only maintenance for stopped users,
    require `confirm:true`/`--confirm`, reject concurrent mutations, snapshot
    state/home/keys/dumps in a root-only `0700` backup directory, and roll back
    external OS/home/database changes if the atomic state commit does not
    happen. Backup directories contain `secrets.key` and are never user-readable.
14. Every generated file is validated before a reload, with the previous one kept.
15. Panel passwords are argon2id; session tokens and API tokens are stored as
    SHA-256 hashes. User creation defaults to a 12-character password minimum
    and rejects reserved OS/service usernames before prompting or hashing;
    `--allow-weak-password` / `allow_weak_password: true` explicitly bypasses
    only the minimum for a newly created account (audited), while empty,
    newline/NUL or over-1024-byte passwords remain rejected and password changes
    retain the default minimum. Observability metrics expose aggregate counts only:
    JSON metrics are root-only; public Prometheus output uses matched route
    patterns/status and aggregate user/domain/bandwidth/helper counters, never
    usernames, hostnames, raw paths or secrets. The session cookie is `__Host-` and session mutations
    require the CSRF token. Password change re-checks the current password and
    revokes other sessions. API tokens have per-user labels, explicit scopes,
    optional expiry and last-used metadata; token management/logout/password
    change require a password session and never accept a token. Token
    authentication skips CSRF only for `Authorization: Bearer`/Basic token
    calls, enforces the owning account's normal authorization plus the required
    route scope, rejects expired/revoked/disabled-owner tokens with 401, and
    missing scopes with 403.
16. User access is one assignment check; only the `root` role is global.
    Admin-only account controls in the WebUI are rendered only on the root
    `/root/<username>/users/<id>` page; the user-role account/limits pages are
    self-scoped even for a root account, while API authorization stays the
    authoritative enforcement boundary.
    Only root may create, update, disable or assign panel users. Login failure
    windows live in SQLite, so a restart does not reset them; the source-address
    window groups IPv6 by /64 and trusts nginx's `X-Real-IP`, with the socket
    group as the boundary.
17. Throttle counters expose counts, never usernames or source addresses. The
    JSON view is root-only; the Prometheus view is aggregate-only and may be
    restricted at nginx.
18. SSH public keys are plain OpenSSH lines, validated by the panel and
    re-validated by the root helper; they are written only to the root-owned
    `/etc/r3panel/ssh/authorized_keys/<username>` directory using no-follow
    anchored operations. Static sshd `Match Group r3panel-sftp` and
    `Match Group r3panel-ssh` blocks override `AuthorizedKeysFile` to that
    directory only, so user-owned `.ssh/authorized_keys` is ignored for tenants;
    globally the default `.ssh/authorized_keys` paths remain so operator/root
    logins are not locked out when sshd reloads. Feature gates determine group
    membership, shell (`nologin`/`bash`) and OS lock state; `ssh_shell_enabled`
    requires `sftp_enabled`, and disabling SFTP locks the account. SFTP allows
    password authentication and optional public keys with forwarding and TTY
    disabled. Panel passwords are synced one-way to `/etc/shadow` by the root
    helper via `chpasswd` stdin from a root-helper-consumed `0600` file under
    `<run_dir>/os-passwords/` (directory `0700`, numeric user id name); the
    file is deleted after success and never logged. With
    `ssh_password_auth = false` sshd stays key-only and no secret file is
    written. `php_enabled`, `webdav_enabled` and `cron_enabled` are enforced in
    the same control/helper boundary; Adminer/Files `auth_request` endpoints
    check the feature gate after ownership authentication, and app/PHP units
    run in the per-user network namespace with hardened sandboxes.
19. File access authorization accepts only a valid panel session cookie, HTTP
    Basic panel password, or scoped API token (`files:read` for
    GET/HEAD/OPTIONS/PROPFIND, `files:write` for mutating methods), applies the
    shared login throttle to password attempts, and passes the same
    user-assignment and token-scope checks before nginx connects to
    `files.sock`. Credentials are stripped before Dufs. Dufs runs as the user uid
    and only the private backend socket is user-reachable; `files.sock` is
    root-owned group `r3panel-web` mode `0660`.
20. `stop` and `stopped` stop web/PHP and cron but intentionally leave SFTP and
    Dufs/WebDAV available. Only deletion disables the Dufs/socket units and
    removes the root-owned key file and sshd Match block. Resource limits are
    root-owned generated drop-ins under the standard `user-<uid>.slice.d/` and
    per-user unit `.service.d/` directories, written only by the helper from
    validated numeric package/override values; the helper removes only its own
    `50-r3panel.conf` files (and empty generated directories), leaves unrelated
    operator drop-ins intact, and prunes legacy custom slices. Hosted-site HTTP
    response rates are shaped by a generated numeric nginx map (`limit_rate`),
    not by panel-authored directives.
21. Panel and helper audit key additions/removals and helper lifecycle actions;
    helper-generated sshd config is validated with `sshd -t` before reload and
    rolled back if validation fails.
22. Cron scheduling stays root-owned and constrained: the helper writes one
    root-owned `/etc/cron.d/r3panel` include whose lines contain only validated
    schedules, numeric uid/job ids, validated usernames and quoted root-owned
    paths; each line starts a fixed `systemd-run` transient unit inside
    `user-<uid>.slice` as the tenant uid. Per-job wrappers remain root-owned
    with `timeout(1)`/`ulimit -v`/log redirection; disabled jobs are skipped,
    legacy per-user crontabs are cleared, and stop/delete/rename update or
    remove generated schedule state. Uninstall removes the include.
23. Update jobs and latest-version checks are unprivileged intent only, even
    from the root dashboard: `r3panel update <X.Y.Z>` (or root-only
    `POST /v1/update` with explicit `target_version` and `confirm:true`) runs
    as the panel state owner, validates the version, inserts one
    `update_jobs` row (schema v18), audits and writes an empty
    `/run/r3panel/queue/update.req` trigger marker; `update check` (or
    root-only `POST /v1/update/check`) sets the singleton `update_check` row
    (schema v21) pending and writes an empty `update-check.req` marker.
    Updater progress percentages and bounded terminal log lines (schema v22
    `update_jobs.percent` / `update_job_logs`) are root-worker-written
    single-line values capped per job. Only
    one job/check may be active; the root panel API remains root/CSRF/token
    scoped and has no network. The root helper validates stored state,
    atomically claims one pending check/job, removes the marker, drops its
    database handle before update execution and runs the fixed worker
    path/argv under an exclusive `flock` (`--check-latest` or
    `--helper-job ID --version V`); it never parses commands, URLs or paths
    from markers. The check queries published GitHub releases over HTTPS and
    the validated version is stored; update progress stages/result are bounded
    and audited. Release artifacts are accepted only after an Ed25519
    signature over `SHA256SUMS` verifies against the pinned root-owned key and
    the target tarball matches its SHA-256, with unsafe archive paths/symlinks
    and downgrades rejected. The worker replaces only panel/helper/updater
    binaries and static WebUI, takes a root-only backup, preflights migrations
    against a state copy, health-checks the new panel, records the job result
    and automatically restores state/binaries on failure. It never edits
    operator config/nginx/units and never restarts nginx, php-fpm, MariaDB,
    cron, sshd, Dufs/files or hosted-site units; the helper sandbox permits
    writes only to fixed control-plane, backup, lock and staging paths.

## Risk register

| Risk | Severity | Mitigation |
|---|---|---|
| `r3panel-helper` argument injection reaches root | critical | fixed argv, typed arguments, no paths from callers, no shell, tiny code |
| Shared database account across users | critical | **never**: one account per user, grants scoped to one database with explicit privileges and no global `CREATE`; `DROP` is database-scoped to permit table DDL |
| Panel writes nginx routing policy | critical | only the root helper writes the map; targets derived from ids; static root-owned site block |
| Adminer database access | high | thin root-owned wrapper plus root-owned dark-slate SolidJS theme bundle downloaded from the latest CI-validated `main` of isolated public `padidnet/adminer-r3panel-theme` (own-project trust decision: theme repo CI builds/validates and publishes root adminer.js/css; r3panel downloads server-side, marker-checks and serves same-origin; no branding patch); stock upstream Adminer; user FPM uid; panel-session/Basic `auth_request`; user assignment check; no DB password exposed; theme JS is root-owned, nonce-loaded from same-origin auth-gated route, DOM-only, makes same-origin Adminer GET fetches only (no eval/new DB queries); root-owned wrapper returns `403` for database creation/deletion and unavailable server/user actions (create-database route, database-list drop, privileges/processlist/variables/status/user, kill/grant/revoke) while allowing table create/drop/truncate/move; MariaDB grants omit global `CREATE` and scope explicit privileges including table `DROP` per database |
| User SSH key injection | high | strict plain-key validation; helper re-validates and re-hashes; root-owned `AuthorizedKeysFile`; no-follow `openat2`; sshd `sshd -t` before reload |
| File access cross-user | high | `auth_request` cookie/Basic panel auth + user assignment; root-owned group `r3panel-web` `files.sock`; private user `dufs/` socket; Dufs runs user uid; no symlink escape |
| Dufs proxy/socket exposure | medium | public socket mode `0660` root:`r3panel-web`; backend under `0700` user directory; nginx strips Authorization; Basic verified by panel with shared login throttle |
| Root helper follows panel/user symlinks | critical | derived user roots; no-follow `openat2` writes/removals; non-writable `0510` runtime dirs; tampered-root/symlink regression tests |
| Cross-user hostname binding by a compromised panel | medium | DNS TXT proof checked by the helper, stored root-only; panel status cannot route |
| DNS spoofing of the verification record | low | standard DNS trust; verification is one-shot until periodic re-checks land |
| Panel compromise reaches root | high | no caps, no network, cannot author pools or units |
| User reaches another user | high | uid, `0510` runtime dirs, group-separated sockets, DB grants |
| User reaches panel socket | high | socket `0600`, owner `r3panel` |
| Queue request injection | high | dir `0700`, panel-owned; ids only, no commands; regular files, size-capped; helper validates the state transition |
| Map injection via a hostname | high | strict DNS grammar, lowercase, punycode only; entries are `map` data, never directives |
| Panel compromise exposes users | high (accepted) | small codebase, no network, opt-in encrypted DB secrets only; reveal/rotate require authorization and are audited |
| Malicious or unsigned release artifact | critical | HTTPS plus pinned Ed25519 signature over `SHA256SUMS`; SHA-256 package check; archive path/symlink rejection; staged version check; downgrade refusal |
| Failed update or migration breaks panel/state | high | control-plane-only stop, root-only offline backup of state/binaries/config, migration preflight on state copy, health check, automatic atomic rollback and explicit `--rollback` |
| Update disrupts hosted sites | high | updater has no commands for nginx/php-fpm/MariaDB/cron/sshd/Dufs/hosted units; queue drained before snapshot; integration asserts hosted service PIDs and site response are unchanged across update/rollback |
| Compromised panel requests updates | high (bounded) | root-only CLI/API/WebUI endpoints require root role and CSRF/token scopes; job/check stores only validated version/state; panel has no network; helper/worker verify pinned Ed25519 signature and SHA-256, reject downgrades/unsafe archives, enforce one active job/check and flock; cannot get arbitrary code/path/URL execution |
| Marker/queue spoofing | medium | marker carries no commands; helper reads version/state from validated SQLite row, removes marker, treats directory/symlink safely, and the signed worker revalidates target version/package |
| Update job race/crash | medium | one active job via unique partial index; atomic claim; flock; helper drops DB before worker; worker state snapshot/backup/rollback; stale `running` job can be explicitly recorded failed; parent helper exits after worker |
| `unix_socket` account name mismatch | medium | names derived from the id in `names.rs`; provisioning verifies the connection |
| TCP fallback password in `.env` | medium | opt-in only, `0600`, logged; default is uid auth |
| PHP app/Composer deploy escalates or escapes home | high | `php` runtime commands must resolve to the configured versioned CLI; deploy jobs carry no command payload, validate working_dir under the home without symlinks, run fixed Composer argv via `systemd-run` as the tenant uid in `user-<uid>.slice` with bounded `RuntimeMaxSec`, app environment file and home-scoped Composer dirs; panel never calls systemctl/composer |
| Worker diagnostics leak other users or stale host state | low | helper samples only app units owned by the user into per-app SQLite rows; panel reads SQLite only and enforces account/root authorization on diagnostics/log endpoints; log tails are bounded helper snapshots in `app_status.log_tail` (panel service keeps `ProtectHome=yes`) |
| Database storage bypasses disk quota | medium | helper measures active database bytes via `information_schema` over the root socket, counts them in the combined `quota_mb`, and restricts database grants to recovery-only privileges when over quota; panel only reads SQLite; transitions audited |
| Noisy neighbours on shared FPM masters | medium | per-pool limits, host cgroup and standard `user-<uid>.slice` drop-in limits for Dufs/files, PAM SSH/SFTP sessions and transient cron units, HTTP `limit_rate` shaping; PHP-FPM shared-master isolation remains external/future work |
| User-run backups are lost or corrupt | medium | user sees the result; offsite copies are the user's or operator's responsibility |
| Path traversal | medium | derived roots; `openat2(RESOLVE_BENEATH)` for panel file ops |
| Credential stuffing / session theft | medium | argon2id, 10 failures/15 min per username and 30 per source address (IPv6 /64) persisted in SQLite, `HttpOnly; Secure; SameSite`, hashed tokens, 12 h idle / 7 d absolute; password change re-auths and revokes other sessions; optional TOTP is enforced at login and Basic auth is rejected while enabled |
| Stolen API token / scope escalation | medium | 256-bit hashed secrets shown once, explicit least-privilege scopes checked against route/method, account role/self authorization still enforced, optional expiry, immediate revoke, session-only token management/password/logout, Dufs only via same auth_request |
| XSS/CSRF in UI | medium | static SolidJS/Vite panel and Adminer theme assets, strict CSP on panel UI/API; Adminer keeps its nonce CSP and upstream inline scripts while loading the root-owned nonce-protected theme bundle from a same-origin auth-gated route; `nosniff`/`no-referrer`, in-memory per-session CSRF token, Solid escaping, no dynamic `innerHTML`; optional user email only adds `img-src` allowlist for Gravatar with no-referrer and initials fallback |
| Cron storms / PHP workers | medium | pool limits, standard `user-<uid>.slice` CPU/memory/IO/process limits for Dufs/files, PAM sessions and cron transient units, per-job `timeout`/`ulimit`; PHP-FPM shared-master isolation remains external/future work |
| TOTP secret or recovery code disclosure | high | 160-bit secrets sealed with the local `0600` state key (ChaCha20-Poly1305, AAD `totp:<user_id>`); recovery codes stored only as SHA-256 hashes, one-use, issued once; last-used step rejects replay; disabling requires current password plus TOTP/recovery code and revokes other sessions |
| Suspension bypass | high | control revokes all sessions and rejects login while `suspended`; helper removes readiness, PHP pools, app units and keys, locks the OS account, stops files/Dufs units and netns, clears cron scheduling, omits web/TLS maps and revokes tenant + database-password grants; resume returns to `stopped`; last active root cannot be suspended |
| Notification cross-account access | low | per-user inbox queries and mark-read updates are constrained by the authenticated user id; message/category/severity fields are bounded and control/helper-generated |
| Cross-tenant resource exhaustion at nginx | medium | host-keyed `limit_conn` (32) and `limit_req` (20 r/s, burst 40) zones plus bounded timeouts isolate tenants and the panel; API bodies stay capped at 64 KiB; per-user slice cgroups/pool limits remain; integration burst asserts 429/503 and a second tenant/panel stay 200 |
| Notification or audit table growth | low | per-user notifications capped at newest 200 and trimmed on insert; read notifications and audit rows older than 90 days pruned on API open and helper reconcile; all fields bounded |
| Log leakage | medium | bounded fields, explicit redaction, no request bodies |
| Supply chain | medium | ≤12 direct deps, `cargo-deny`, pinned lockfile |
| Operator TLS misconfiguration | medium | outside the core; the panel never parses certificates |
| Wildcard TLS private key compromise | high | root-only key (`0600` in a `0700` directory), narrow SANs, never in user trees or backups |
| Disk theft | low | LUKS if required; panel passwords are argon2id; opt-in DB password ciphertext uses a separate `0600` local key |

## Deliberate omissions

- **Backups run as root but restore/import never escapes the tenant.** Archive
  manifests/listing are validated, backup bytes live under the user's quota,
  file extraction and MariaDB SQL import run with the tenant uid/gid, and
  destructive restore requires explicit confirmation. Archives do not contain
  other accounts' data or root-owned state; wildcard/cPanel-native backup
  conversion is not implemented.
- **Per-domain TLS delegates to external ACME.** The core stores only TLS
  policy/status metadata and a root-owned certificate pair directory; no ACME
  protocol implementation, CA, or DNS zone model lives in the panel. The root
  helper invokes the configured `lego` client with fixed argv over HTTP-01 and
  the panel remains network-isolated; wildcard DNS-01 is not managed.
- **No general secret store or KMS.** Database access is by uid by default;
  application secrets live in user files. Only opt-in per-database password
  users are encrypted at rest with the local `secrets.key` (ADR-046); there is
  no certificate store or remote key service.
- **Reserved OS/r3panel usernames are rejected.** Usernames are Unix account,
  home and database-prefix keys, so `root`, system daemons, `admin`, `sudo` and
  `r3panel*` names fail validation (ADR-028).
- **No public panel file CRUD API.** File access is delegated to OpenSSH SFTP
  and Dufs/WebDAV; operator file operations go through the unix socket.
- **No external rate-limit or monitoring service.** Nginx host-keyed limits
  and in-process/SQLite capacity metrics are local to each host; dense fleets
  shard tenants across hosts instead of coordinating distributed throttles or
  shipping raw per-request logs to a metrics backend.
- **No external notification delivery.** The inbox is in-panel only; there is
  no SMTP/SMS/webhook transport. TOTP is optional per user (RFC 6238 HMAC-SHA1
  only; no WebAuthn/passkey factor yet) and recovery codes must be stored by
  the user.
- **No audit of user PHP code.** Users run their own software.

## Audit order

1. `config.rs` — what the panel accepts as configuration.
2. `users.rs`, `quota.rs`, `files.rs`, `names.rs` — validation and naming.
3. `store.rs` — state transitions and constraints.
4. `r3panel-helper` — the entire privileged surface, in one file.
5. nginx map generation and the static `site.conf` (milestone 3).
6. `auth.rs`, `accounts.rs`, `http.rs`, `api.rs`, `control.rs` and the single authorization check.
7. `keys.rs`, `api/files.rs`, `api/keys.rs`, helper `write_authorized_keys`/`sync_sshd`, embedded nginx files config and systemd units in `scripts/install.sh`.

## Reporting

Open a private security advisory on the repository. Do not file a public issue
for undisclosed vulnerabilities.
