# Security

Security is delegated wherever the kernel, systemd or another audited project
can enforce it. This document states what we trust, what remains ours, and what
we deliberately refuse to build.

## Assets

1. Tenant files and databases.
2. Bot tokens and webhook secrets (the panel does **not** store them).
3. The host itself.
4. Panel user credentials and sessions.

## Adversaries

| # | Adversary | Capability |
|---|---|---|
| A1 | anonymous internet | arbitrary HTTP to nginx |
| A2 | compromised tenant application | code execution as the tenant uid |
| A3 | authenticated panel user | operator API within their scope |
| A4 | attacker with a stolen session | operator API as that user |
| A5 | local unprivileged process | read world-readable files, connect to world sockets |
| A6 | supply chain | malicious crate, nginx/php-fpm/lego update |
| A7 | physical/disk access | read the database at rest |

## Trust boundaries

```
A1 → nginx → php-fpm → tenant code
A3/A4 → unix socket → r3panel → SQLite
r3panel → systemd (fixed units) → r3-install (root, fixed argv)
r3-install → tenant files, pool files, nginx map, MariaDB grants
lego → certificate directory
```

The panel has **no TCP listener** and no outbound network:
`RestrictAddressFamilies=AF_UNIX` and `IPAddressDeny=any` in its unit.

## Privilege surface

| Thing | Privilege | Why it is acceptable |
|---|---|---|
| nginx master | root, worker `r3web` | binds 80/443; standard distro component |
| php-fpm master | root | distro component; drops to the pool user |
| **r3-install** | root | the only privileged code we write: fixed argv, no network, ~300 lines |
| lego timer | dedicated user, cert dir only | ACME client, no tenant input |
| config reload path unit | root | runs `nginx -t` then reload on a data-only map |
| systemd | PID 1 | trusted base system |
| r3panel | none | no capabilities, `AF_UNIX` only |

The panel cannot author a php-fpm pool (a root master would trust it), cannot
modify unit templates, and cannot write outside its own state directory. It can
write the nginx `map` include, which contains data only.

## Invariants

1. Unknown host, tenant, state or secret fails closed (421/503/403).
2. The panel never accepts an absolute path from a caller; tenant roots are
   derived from the validated bot id.
3. No string is passed to a shell. Every process launch uses fixed argv.
4. The panel writes data, never logic: map entries are validated and escaped.
5. `r3-install` validates every argument (numeric id, uid range, PHP enum) and
   refuses anything else.
6. Every operator action is authorized by one function before state changes.
7. Secrets never enter SQLite, logs or error messages.
8. Every generated file is validated (`nginx -t`, FPM config check) before a
   reload, with the previous configuration kept for rollback.

## Risk register

| Risk | Severity | Mitigation |
|---|---|---|
| `r3-install` argument injection reaches root | critical | fixed argv, typed arguments, no paths from callers, no shell, tiny code |
| Panel writes nginx logic | high | map file only; static site config is root-owned |
| Panel compromise reaches root | high | panel has no caps, no network, cannot author pools or units |
| Tenant reaches another tenant | high | uid, `0750`, group-separated sockets, DB grants |
| Tenant reaches panel socket | high | socket `0600`, owner `r3panel` |
| Panel compromise exposes tenants | high (accepted) | small codebase, no network, no secrets |
| Wildcard certificate key leak | high | key readable only by nginx master and lego |
| ACME DNS credentials leak | high | root-only env file for lego, no shell history |
| Path traversal | medium | derived roots; `openat2(RESOLVE_BENEATH)` for panel file ops |
| Webhook spoofing | medium | 256-bit random secret, TLS, nginx header check |
| Credential stuffing / session theft | medium | argon2id, rate limit, `HttpOnly; Secure; SameSite`, hashed tokens |
| XSS/CSRF in UI | medium | strict CSP, no inline JS, per-session CSRF token |
| Cron storms / PHP workers | medium | cgroups, pool limits, one unit per job |
| Log leakage | medium | structured fields, explicit redaction, no request bodies |
| Supply chain | medium | ≤12 direct deps, `cargo-deny`, pinned lockfile |
| Disk theft | low | LUKS if required; no app-level secret encryption |
| TLS misconfiguration | low | one static server block, reviewed once |

## Deliberate omissions

- **No application-level encryption of tokens or webhook secrets.** A key on the
  same disk adds complexity without protection. Tokens live in tenant config
  (`0600`); webhook secrets live in the nginx map include and the tenant `.env`.
- **No public file API.** Operator file operations go through the unix socket;
  bots serve their own files through their own PHP application.
- **No TOTP in v1.** A ~150-line addition with a vetted crate; welcome later.
- **No audit of tenant PHP code.** Tenants run their own software.

## Audit order

1. `config.rs` — what the panel accepts as configuration.
2. `tenants.rs`, `quota.rs`, `files.rs`, `names.rs` — validation and naming.
3. `store.rs` — state transitions and constraints.
4. `r3-install` — the entire privileged surface, in one file.
5. nginx map generation and the static `site.conf` (milestone 3).
6. `auth.rs` and the single `can()` check (milestone 4).

## Reporting

Open a private security advisory on the repository. Do not file a public issue
for undisclosed vulnerabilities.
