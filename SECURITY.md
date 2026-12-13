# Security

Security is delegated wherever the kernel, systemd or another audited project
can enforce it. This document states what we trust, what we refuse to build,
and what remains our responsibility.

## Assets

1. Tenant files and databases.
2. Bot tokens and webhook secrets (which the panel does **not** store).
3. The host itself.
4. Panel user credentials and sessions.

## Adversaries

| # | Adversary | Capability |
|---|---|---|
| A1 | anonymous internet | send arbitrary HTTP to Caddy |
| A2 | compromised tenant application | execute code as the tenant uid |
| A3 | authenticated panel user | call the operator API within their scope |
| A4 | attacker with stolen session | call the operator API as that user |
| A5 | local unprivileged process | read world-readable files, connect to world sockets |
| A6 | supply chain | malicious crate, Caddy/php-fpm update |
| A7 | physical/disk access | read the database file at rest |

## Trust boundaries

```
A1 → Caddy → php-fpm → tenant code
A3/A4 → unix socket → r3panel → SQLite
r3panel → Caddy admin socket (reload), MariaDB socket
systemd → tenant uid (cron)
```

The panel has **no TCP listener** and, in production, no outbound network:
`RestrictAddressFamilies=AF_UNIX` and `IPAddressDeny=any` in its unit.

## Privilege surface

| Thing | Privilege | Why it is acceptable |
|---|---|---|
| Caddy | binds 80/443 | dedicated user, `CAP_NET_BIND_SERVICE` only |
| php-fpm master | root | distro-maintained, drops to pool user |
| systemd | PID 1 | trusted base system |
| static unit templates | root-owned | panel can enable instances, never edit content |
| panel | none | no capabilities, no network |

There is **no privileged helper written by this project**. That is a design
requirement, not an accident.

## Invariants

1. Unknown host, tenant, state or secret fails closed (421/503/403).
2. The panel never accepts an absolute path from a caller; tenant roots are
   derived from the validated bot id.
3. No string is passed to a shell. All process launches use fixed argv.
4. The panel never writes systemd unit *content* or root-owned configuration.
5. Every operator action is authorized by one function before state changes.
6. Every request body, header and timeout has an explicit bound (Caddy).
7. Secrets never enter SQLite, logs or error messages.

## Risk register

| Risk | Severity | Mitigation |
|---|---|---|
| Panel compromise reaches root | critical | no unit authoring, static templates, no capabilities |
| Tenant reaches another tenant | high | uid, `0750`, group-separated sockets, DB grants |
| Tenant reaches panel socket | high | socket `0600`, owner `r3panel` |
| Panel compromise exposes tenants | high (accepted) | small codebase, no network, no secrets |
| Config injection via tenant id/domain | high | strict validation, typed generation, `systemd-escape` |
| Path traversal | medium | derived roots; `openat2(RESOLVE_BENEATH)` for panel file ops; Caddy `disable_symlinks`-equivalent |
| Webhook spoofing | medium | 256-bit random secret, TLS, header check before FastCGI |
| Credential stuffing / session theft | medium | argon2id, rate limit, `HttpOnly; Secure; SameSite`, hashed session tokens |
| XSS/CSRF in UI | medium | strict CSP, no inline JS, CSRF token per session |
| DoS by cron storms or PHP workers | medium | cgroups, pool limits, one unit per job |
| Log leakage | medium | structured fields, explicit redaction, no request bodies |
| Supply chain | medium | ≤12 pinned direct deps, `cargo-deny`, no build scripts |
| Disk theft | low | LUKS if required; **no app-level secret encryption** |
| ACME misissuance | low | Caddy's ACME, standard HTTP-01/TLS-ALPN |

## Deliberate omissions

- **No application-level encryption of tokens or webhook secrets.** A key on the
  same disk adds complexity without protection. Tokens live in tenant config
  (`0600`); webhook secrets live in Caddy config and the tenant `.env`.
- **No public file API.** Operator file operations go through the unix socket.
  Bots serve their own files through their own PHP application.
- **No TOTP in v1.** It is a 150-line addition with a vetted crate; it is
  welcome once the core is stable.
- **No audit of tenant PHP code.** Tenants run their own software.

## Audit order

A reviewer can read the whole request in this order:

1. `config.rs` — what the panel accepts as configuration.
2. `tenants.rs`, `quota.rs`, `files.rs` — validation rules.
3. `store.rs` — state transitions and constraints.
4. generated Caddy/php-fpm/systemd templates (milestone 3).
5. `auth.rs` and the single `can()` check (milestone 4).

## Reporting

Open a private security advisory on the repository. Do not file a public issue
for undisclosed vulnerabilities.
