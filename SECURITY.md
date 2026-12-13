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
r3panel-helper → Unix users, tenant files, pool files, nginx map, DB grants
tenant code → MariaDB unix socket (identity = uid)
```

The panel has **no TCP listener** and no outbound network:
`RestrictAddressFamilies=AF_UNIX` and `IPAddressDeny=any` in its unit.

TLS is outside the core. If the operator enables it, certificates and the `:443`
include are operator-owned files; the panel neither reads nor writes them.

## Privilege surface

| Thing | Privilege | Why it is acceptable |
|---|---|---|
| nginx master | root, worker `r3panel-web` | binds 80/443; standard distro component |
| php-fpm master | root | distro component; drops to the pool user |
| **r3panel-helper** | root | the only privileged code we write: fixed argv, no network, ~300 lines |
| purge timer | root | deletes expired tenant trees and databases |
| config reload path unit | root | runs `nginx -t` then reload on a data-only map |
| MariaDB `root@localhost` | socket only | used only by r3panel-helper for grants |
| systemd | PID 1 | trusted base system |
| r3panel | none | no capabilities, `AF_UNIX` only |

The panel cannot author a php-fpm pool (a root master would trust it), cannot
modify unit templates, and cannot write outside its own state directory. It can
write the nginx `map` include, which contains data only.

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
   derived from the validated id.
3. No string is passed to a shell. Every process launch uses fixed argv.
4. The panel writes data, never logic: map entries only, validated and escaped.
5. `r3panel-helper` validates every argument (id range, username grammar, PHP enum)
   and refuses anything else.
6. No tenant shares a database account with another tenant.
7. Usernames never become paths, units or database names; only ids do.
8. The queue carries tenant ids, never commands; the helper derives the action
   from the database.
9. Hostnames are validated DNS names; they become map keys, never directives.
10. Secrets never enter SQLite, logs or error messages.
11. Every generated file is validated before a reload, with the previous one kept.

## Risk register

| Risk | Severity | Mitigation |
|---|---|---|
| `r3panel-helper` argument injection reaches root | critical | fixed argv, typed arguments, no paths from callers, no shell, tiny code |
| Shared database account across tenants | critical | **never**: one account per tenant, grants scoped to one database |
| Panel writes nginx logic | high | map file only; static site config is root-owned |
| Panel compromise reaches root | high | no caps, no network, cannot author pools or units |
| Tenant reaches another tenant | high | uid, `0750`, group-separated sockets, DB grants |
| Tenant reaches panel socket | high | socket `0600`, owner `r3panel` |
| Queue request injection | high | dir `0700`, panel-owned; ids only, no commands; regular files, size-capped; helper validates the state transition |
| Map injection via a hostname | high | strict DNS grammar, lowercase, punycode only; entries are `map` data, never directives |
| Panel compromise exposes tenants | high (accepted) | small codebase, no network, no secrets |
| `unix_socket` account name mismatch | medium | names derived from the id in `names.rs`; provisioning verifies the connection |
| TCP fallback password in `.env` | medium | opt-in only, `0600`, logged; default is uid auth |
| Noisy neighbours on shared FPM masters | medium (accepted) | per-pool limits, host cgroup; documented trade-off |
| Tenant-run backups are lost or corrupt | medium | tenant sees the result; offsite copies are the tenant's or operator's responsibility |
| Path traversal | medium | derived roots; `openat2(RESOLVE_BENEATH)` for panel file ops |
| Credential stuffing / session theft | medium | argon2id, rate limit, `HttpOnly; Secure; SameSite`, hashed tokens |
| XSS/CSRF in UI | medium | strict CSP, no inline JS, per-session CSRF token |
| Cron storms / PHP workers | medium | cgroups, pool limits, one unit per job |
| Log leakage | medium | bounded fields, explicit redaction, no request bodies |
| Supply chain | medium | ≤12 direct deps, `cargo-deny`, pinned lockfile |
| Operator TLS misconfiguration | medium | outside the core; the panel never parses certificates |
| Disk theft | low | LUKS if required; no app-level secret encryption |

## Deliberate omissions

- **No certificate management.** No ACME, no zone model, no automatic HTTPS. TLS
  is an operator-supplied include, as in established panels.
- **No application-level encryption.** There are no panel-held secrets to
  encrypt; database access is by uid; application secrets live in tenant files.
- **No reserved usernames.** Usernames are labels, not system keys; uniqueness
  and grammar are enough. Panels reserve names because theirs become Unix users
  or subdomains; ours never do (ADR-028).
- **No public file API.** Operator file operations go through the unix socket.
- **No TOTP in v1.** A small, welcome addition later.
- **No audit of tenant PHP code.** Tenants run their own software.

## Audit order

1. `config.rs` — what the panel accepts as configuration.
2. `tenants.rs`, `quota.rs`, `files.rs`, `names.rs` — validation and naming.
3. `store.rs` — state transitions and constraints.
4. `r3panel-helper` — the entire privileged surface, in one file.
5. nginx map generation and the static `site.conf` (milestone 3).
6. `auth.rs` and the single authorization check (milestone 4).

## Reporting

Open a private security advisory on the repository. Do not file a public issue
for undisclosed vulnerabilities.
