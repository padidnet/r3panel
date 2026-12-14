# Security

Security is delegated wherever the kernel, systemd or another audited project
can enforce it. This document states what we trust, what remains ours, and what
we deliberately refuse to build.

## Assets

1. Tenant files and databases.
2. Panel user credentials and sessions.
3. The host itself.

The panel stores no application secrets: no database passwords by default, no
API tokens, no certificates.

## Adversaries

| # | Adversary | Capability |
|---|---|---|
| A1 | anonymous internet | arbitrary HTTP to nginx |
| A2 | compromised tenant application | code execution as the tenant uid |
| A3 | authenticated panel user | operator API within their tenant assignments |
| A4 | attacker with a stolen session | operator API as that user |
| A5 | local unprivileged process | read world-readable files, connect to world sockets |
| A6 | supply chain | malicious crate, nginx/php-fpm update |
| A7 | physical/disk access | read the database at rest |

## Trust boundaries

```
A1 → nginx → php-fpm → tenant code
A3/A4 → unix socket → r3panel → SQLite
r3panel → systemd (fixed units) → r3panel-helper (root, fixed argv)
r3panel-helper → Unix users, tenant files, pool files, nginx map, sshd include, authorized-keys files, DB grants
tenant code → MariaDB unix socket (identity = uid)
SFTP client → sshd → tenant uid (chroot root, start directory /id)
WebDAV/browser → nginx auth_request (cookie or Basic) → files.sock → tenant Dufs
```

The panel has **no TCP listener** and no outbound network:
`RestrictAddressFamilies=AF_UNIX` and `IPAddressDeny=any` in its unit. The
operator API listens on `/run/r3panel/api.sock`, mode `0660`
(`r3panel:r3panel-web`); nginx proxies `/v1/` from a dedicated TLS host. The
session cookie is `__Host-r3panel` with `Secure`, `HttpOnly` and
`SameSite=Strict`, so plain-HTTP deployments cannot authenticate.

TLS is outside the core. If the operator enables it, certificates and the `:443`
include are operator-owned files; the panel neither reads nor writes them.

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
| `root /` or `root /etc` | arbitrary file read as the nginx worker (passwd, configs, other tenants) |
| `socket unix:/run/r3panel/<other>/web.sock` with that tenant's root | execute another tenant's PHP **as that tenant** |
| `socket 127.0.0.1:<port>` | FastCGI-shaped SSRF against local services |
| `ready /etc/passwd` | readiness bypass |
| a symlink inside a tenant tree | static file escape outside the tree |

The bug classes have names, and auditors should look for them explicitly:
**confused deputy**, **trust-boundary violation**, **path traversal / arbitrary
file read**, **cross-tenant routing**, **SSRF**, **target injection** (the
data-only variant of configuration injection), **symlink escape**, and
**TOCTOU** between validation and reload.

Controls, in order of importance:

1. **Only the root helper writes the map.** The panel stores domain bindings in
   SQLite and enqueues; it has no write access to nginx configuration.
2. **Targets are derived, never stored.** Root, socket and readiness come from
   the immutable tenant id in `names.rs`; the database cannot name a path.
3. **The helper validates every row before rendering** (canonical hostname, id
   range). An invalid row aborts the rewrite, leaving the last good map.
4. **The static site block is root-owned** and the map contains only `map`
   entries; there is no directive injection surface.
5. **`disable_symlinks on`** prevents a tenant symlink from escaping its tree.
   A blocked *static* symlink falls through `try_files` to the application's
   front controller, so the status can be 200 with the app body — the linked
   file is never served. A PHP symlink returns 404. Auditors should compare the
   response body, not only the status.
6. **Reload only after `nginx -t`**, and the helper rewrites the map on every
   run, so tampering is repaired on the next timer tick even without a tenant
   action.

Residual risks, accepted for now:

- Cross-tenant hostname binding is mitigated by DNS verification: the helper
  checks `_r3panel.<host>` TXT and records the proof in a root-only store. A
  compromised panel can create *pending* rows and forge the advisory status
  column, but the map ignores both. Ownership drift is bounded by periodic
  re-validation (30 days) with a 24-hour grace window, so a transient resolver
  failure does not de-route a working site. Residual: DNS spoofing or an
  on-path attacker who can forge the TXT answer, and the grace window itself
  (a host whose record was removed stays routed for up to 24 hours).
- The nginx worker can read every tenant tree because it serves them. A bug that
  escaped the derived-target rule would expose that; the rule lives in one
  function and is tested against tampered rows.
- The map file is root-owned and is rewritten by the helper on every run. A
  panel that tampers with the database cannot choose a target, and a panel that
  tries to write the map is denied by the filesystem; the next timer tick
  repairs any manual damage.
- nginx, kernel and hardware vulnerabilities are out of scope.

## Privilege surface

| Thing | Privilege | Why it is acceptable |
|---|---|---|
| nginx master | root, worker `r3panel-web` | binds 80/443; standard distro component |
| php-fpm master | root | distro component; drops to the pool user |
| **r3panel-helper** | root | the only privileged code we write: fixed argv, no network, one reviewed file |
| purge timer | root | deletes expired tenant trees and databases |
| config reload path unit | root | runs `nginx -t` then reload on a data-only map |
| MariaDB `root@localhost` | socket only | used only by r3panel-helper for grants |
| OpenSSH `sshd` | root auth/chroot, session uid tenant | distro component; `internal-sftp`, public key only, root-owned keys, generated Match blocks |
| Dufs | tenant uid | static unit, no TCP, private Unix socket, no symlink escape, no `--auth` secrets |
| `systemd-socket-proxyd` (files) | tenant uid | socket-activated bridge from root:`r3panel-web` `files.sock` to private `dufs/dufs.sock` |
| systemd | PID 1 | trusted base system |
| r3panel | none | no capabilities, `AF_UNIX` only |

The panel cannot author a php-fpm pool (a root master would trust it), cannot
modify unit templates, and cannot write outside its own state directory. It
writes tenant intent to SQLite; only the root helper writes the nginx `map`
include. State-changing API and helper actions record audit rows; helper rows
use a NULL actor because they run as the system/root helper. Panel state uses fixed modes (`0750` state, `0751` runtime, `0700`
queue, `0600` database), enforced by `init` and `doctor --fix`.

## Database identity

Each tenant's MariaDB account is named `r3panel_<id>` and authenticated by
`unix_socket`. The credential is the kernel uid; no password exists.

| Property | Result |
|---|---|
| Tenant app connects over `localhost` | authenticated by uid, no secret |
| Tenant app tries another tenant's database | `GRANT` denies it |
| A different Unix user tries the account | `unix_socket` rejects the uid |
| Panel is compromised | it holds no database password and no grant rights |
| TCP is required by an app | explicit opt-in password account, `.env` `0600`, logged |

The accepted exposure is that any process running as the tenant uid can reach
that tenant's database. That is the isolation boundary.

## Invariants

1. Unknown host, tenant, state or session fails closed (421/503/403).
2. The panel never accepts an absolute path from a caller; tenant roots are
   derived from the validated id, and the root helper rejects any stored root
   that does not match the derived path. Privileged path writes are anchored
   with `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`.
3. No string is passed to a shell. Every process launch uses fixed argv.
4. The panel writes data, never logic: map entries only, validated and escaped.
   `init` and `doctor --fix` obey the same boundary: they may create panel
   state paths, normalize their modes, and migrate the database, but never
   write the nginx map or routing config.
5. `r3panel-helper` validates every argument (id range, username grammar, PHP enum)
   and refuses anything else.
6. No tenant shares a database account with another tenant.
7. Usernames never become paths, units or database names; only ids do.
8. Only root writes routing policy; the panel writes intent to SQLite.
9. Routing targets are derived from the tenant id, never stored or accepted.
10. Only hosts with a DNS proof in the root-owned verified store are routed.
11. The queue carries tenant ids, never commands; the helper derives the action
    from the database.
12. Hostnames are validated DNS names; they become map keys, never directives.
13. Secrets never enter SQLite, logs or error messages.
14. Every generated file is validated before a reload, with the previous one kept.
15. Panel passwords are argon2id; session tokens are stored as SHA-256 hashes;
    the session cookie is `__Host-` and mutations require the CSRF token.
    Password change re-checks the current password and revokes other sessions.
16. Tenant access is one assignment check; only the `root` role is global.
    Only root may create, update, disable or assign panel users. Login failure
    windows live in SQLite, so a restart does not reset them; the source-address
    window groups IPv6 by /64 and trusts nginx's `X-Real-IP`, with the socket
    group as the boundary.
17. Throttle counters expose counts, never usernames or source addresses. The
    JSON view is root-only; the Prometheus view is aggregate-only and may be
    restricted at nginx.
18. SSH public keys are plain OpenSSH lines, validated by the panel and
    re-validated by the root helper; they are written only to the root-owned
    `AuthorizedKeysFile` directory using no-follow anchored operations.
    Tenant-owned `.ssh/authorized_keys` is ignored. sshd Match blocks derive
    from tenant ids; SFTP is public-key only with forwarding and TTY disabled.
19. File access authorization accepts only a valid panel session cookie or
    HTTP Basic panel credentials, applies the shared login throttle, and passes
    the same tenant-assignment check before nginx connects to `files.sock`.
    Credentials are stripped before Dufs. Dufs runs as the tenant uid and only
    the private backend socket is tenant-reachable; `files.sock` is root-owned
    group `r3panel-web` mode `0660`.
20. `stop` and `stopped` stop web/PHP and cron but intentionally leave SFTP and
    Dufs/WebDAV available. Only deletion disables the Dufs/socket units and
    removes the root-owned key file and sshd Match block.
21. Panel and helper audit key additions/removals and helper lifecycle actions;
    helper-generated sshd config is validated with `sshd -t` before reload and
    rolled back if validation fails.

## Risk register

| Risk | Severity | Mitigation |
|---|---|---|
| `r3panel-helper` argument injection reaches root | critical | fixed argv, typed arguments, no paths from callers, no shell, tiny code |
| Shared database account across tenants | critical | **never**: one account per tenant, grants scoped to one database |
| Panel writes nginx routing policy | critical | only the root helper writes the map; targets derived from ids; static root-owned site block |
| Adminer database access | high | root-owned script; tenant FPM uid; panel-session/Basic `auth_request`; tenant assignment check; no DB password exposed |
| Tenant SSH key injection | high | strict plain-key validation; helper re-validates and re-hashes; root-owned `AuthorizedKeysFile`; no-follow `openat2`; sshd `sshd -t` before reload |
| File access cross-tenant | high | `auth_request` cookie/Basic panel auth + tenant assignment; root-owned group `r3panel-web` `files.sock`; private tenant `dufs/` socket; Dufs runs tenant uid; no symlink escape |
| Dufs proxy/socket exposure | medium | public socket mode `0660` root:`r3panel-web`; backend under `0700` tenant directory; nginx strips Authorization; Basic verified by panel with shared login throttle |
| Root helper follows panel/tenant symlinks | critical | derived tenant roots; no-follow `openat2` writes/removals; non-writable `0510` runtime dirs; tampered-root/symlink regression tests |
| Cross-tenant hostname binding by a compromised panel | medium | DNS TXT proof checked by the helper, stored root-only; panel status cannot route |
| DNS spoofing of the verification record | low | standard DNS trust; verification is one-shot until periodic re-checks land |
| Panel compromise reaches root | high | no caps, no network, cannot author pools or units |
| Tenant reaches another tenant | high | uid, `0510` runtime dirs, group-separated sockets, DB grants |
| Tenant reaches panel socket | high | socket `0600`, owner `r3panel` |
| Queue request injection | high | dir `0700`, panel-owned; ids only, no commands; regular files, size-capped; helper validates the state transition |
| Map injection via a hostname | high | strict DNS grammar, lowercase, punycode only; entries are `map` data, never directives |
| Panel compromise exposes tenants | high (accepted) | small codebase, no network, no secrets |
| `unix_socket` account name mismatch | medium | names derived from the id in `names.rs`; provisioning verifies the connection |
| TCP fallback password in `.env` | medium | opt-in only, `0600`, logged; default is uid auth |
| Noisy neighbours on shared FPM masters | medium (accepted) | per-pool limits, host cgroup; documented trade-off |
| Tenant-run backups are lost or corrupt | medium | tenant sees the result; offsite copies are the tenant's or operator's responsibility |
| Path traversal | medium | derived roots; `openat2(RESOLVE_BENEATH)` for panel file ops |
| Credential stuffing / session theft | medium | argon2id, 10 failures/15 min per username and 30 per source address (IPv6 /64) persisted in SQLite, `HttpOnly; Secure; SameSite`, hashed tokens, 12 h idle / 7 d absolute; password change re-auths and revokes other sessions |
| XSS/CSRF in UI | medium | strict CSP, no inline JS, per-session CSRF token |
| Cron storms / PHP workers | medium | cgroups, pool limits, one unit per job |
| Log leakage | medium | bounded fields, explicit redaction, no request bodies |
| Supply chain | medium | ≤12 direct deps, `cargo-deny`, pinned lockfile |
| Operator TLS misconfiguration | medium | outside the core; the panel never parses certificates |
| Wildcard TLS private key compromise | high | root-only key (`0600` in a `0700` directory), narrow SANs, never in tenant trees or backups |
| Disk theft | low | LUKS if required; no app-level secret encryption |

## Deliberate omissions

- **No certificate management.** No ACME, no zone model, no automatic HTTPS. TLS
  is an operator-supplied include, as in established panels.
- **No application-level encryption.** There are no panel-held secrets to
  encrypt; database access is by uid; application secrets live in tenant files.
- **No reserved usernames.** Usernames are labels, not system keys; uniqueness
  and grammar are enough. Panels reserve names because theirs become Unix users
  or subdomains; ours never do (ADR-028).
- **No public panel file CRUD API.** File access is delegated to OpenSSH SFTP
  and Dufs/WebDAV; operator file operations go through the unix socket.
- **No TOTP in v1.** A small, welcome addition later.
- **No audit of tenant PHP code.** Tenants run their own software.

## Audit order

1. `config.rs` — what the panel accepts as configuration.
2. `tenants.rs`, `quota.rs`, `files.rs`, `names.rs` — validation and naming.
3. `store.rs` — state transitions and constraints.
4. `r3panel-helper` — the entire privileged surface, in one file.
5. nginx map generation and the static `site.conf` (milestone 3).
6. `auth.rs`, `accounts.rs`, `http.rs`, `api.rs`, `control.rs` and the single authorization check.
7. `keys.rs`, `api/files.rs`, `api/keys.rs`, helper `write_authorized_keys`/`sync_sshd`, `deploy/nginx/r3panel-files.conf`, `deploy/systemd/r3panel-*.service`/`.socket`.

## Reporting

Open a private security advisory on the repository. Do not file a public issue
for undisclosed vulnerabilities.
