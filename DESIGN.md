# Design

## Goals

1. Host many Telegram bots on one host with real isolation between tenants.
2. Keep the public request path out of the panel: Caddy terminates TLS and
   speaks FastCGI; the panel never parses public HTTP.
3. Delegate privilege, sandboxing and scheduling to systemd; delegate isolation
   to the kernel; keep the panel itself unprivileged and small.
4. Make the whole thing auditable: one configuration file, one SQLite database,
   flat modules, no generated code, no shell.
5. Enforce a per-tenant disk quota at the filesystem level.

## Non-goals

- A general-purpose hosting panel (mail, DNS, FTP, resellers, WordPress).
- Running the bot runtime differently per tenant; it is always PHP-FPM.
- Multi-zone replication.
- A local Telegram Bot API or any outbound MITM proxy.
- Storing bot tokens or webhook secrets in the panel database.
- Git-based deployment in v1.

## Components

| Component | Responsibility | Privilege |
|---|---|---|
| **r3panel** | state, provisioning, config generation, operator API | unprivileged, no network, `AF_UNIX` only |
| **Caddy** | TLS/ACME, host routing, static files, FastCGI | binds :80/:443, dedicated user |
| **php-fpm** | tenant PHP execution | root master, per-pool uid drop |
| **MariaDB** | tenant databases | socket only |
| **systemd** | cron timers, sandboxing, cgroups | PID 1 |
| **kernel** | uid/GID isolation, socket permissions, quotas | — |

## Request path

```
internet :443
  → Caddy            TLS, host → tenant lookup, private-path rules
  → FastCGI unix     /run/r3/<bot_id>/web.sock
  → php-fpm pool     user=<bot_id>
  → tenant app       /srv/r3/<bot_id>/…
```

The panel is not in this path. A tenant's webhook secret is checked by Caddy
(header match) before FastCGI is reached.

## Tenancy model

A tenant row owns:

| Field | Meaning |
|---|---|
| `bot_id` | Telegram bot id, decimal digits only; directory and systemd instance name |
| `uid`, `gid` | dedicated system identity, allocated from `uid_base` |
| `root` | `/srv/r3/<bot_id>`, derived by the panel, never caller-supplied |
| `php` | `8.2` or `8.5` |
| `state` | `starting`, `running`, `stopping`, `stopped`, `error` |
| `quota_mb`, `quota_inodes` | filesystem quota |

Isolation is layered and each layer is enforced by something we do not write:

| Layer | Mechanism |
|---|---|
| filesystem | tenant tree owned `uid:uid`, mode `0750` |
| process | php-fpm pool with `user=`, `group=`, `open_basedir` |
| socket | `web.sock` owner tenant, group `r3web`, `0660`; tenants are not in `r3web` |
| database | one database, one user, `GRANT` scoped to it |
| scheduler | transient/static systemd unit with `User=`, `ProtectSystem=strict`, `NoNewPrivileges`, `MemoryMax`, `TasksMax` |
| panel data | `bot_id` on every row, one authorization function |

## Lifecycle

```
(absent) → starting → running ⇄ stopping → stopped
                 ↘ error (requires operator action)
```

Rules:

- `running` is the only state in which Caddy routes requests and the cron timer
  is enabled.
- `stopped` must be enforced twice: Caddy returns 503 and the cron unit is
  disabled.
- Transitions are idempotent and recorded in SQLite inside a transaction.
- A failed provisioning step runs its own inverse steps and ends in `error`
  with a reason.

## Quotas

Quotas are filesystem project quotas (XFS `pquota`, or ext4 project quotas).
The panel records the limit and applies it at provisioning time; the kernel
refuses writes past it. There is no userspace accounting loop and no `du` cron.

If the filesystem does not support project quotas, provisioning fails closed
rather than silently granting unlimited space.

## Configuration generation

The panel generates three kinds of files from typed values:

1. Caddy site blocks (host, root, socket, webhook secret, private-path rules).
2. php-fpm pool files (user, group, socket, limits, `open_basedir`).
3. systemd units: **static templates** plus per-tenant instances.

The panel may only write into directories it owns. systemd unit *templates* are
root-owned and static; the panel enables instances but never authors unit
content. That keeps a panel compromise from becoming root.

Generation is followed by validation (`caddy validate`, config check) before a
reload, with the previous configuration kept for rollback.

## Failure modes

| Failure | Behaviour |
|---|---|
| Caddy config invalid | reload refused, last-good config stays active |
| php-fpm pool invalid | reload refused, tenant stays `error` |
| provisioning step fails | inverse steps run, tenant `error` |
| SQLite busy | bounded `busy_timeout`, then a clear error |
| cron job overlap | impossible: systemd will not run the same unit twice |
| disk quota exceeded | kernel `EDQUOT`, tenant sees the write fail |

## Milestones

1. **State and rules** — done: schema, tenant/quota/path policy, CLI.
2. **Provisioning** — uid allocation, tree creation, DB/user/grants, quotas.
3. **Generation** — Caddy, php-fpm and systemd templates; validate + reload.
4. **Control API + auth** — unix socket JSON, sessions, one `can()` check.
5. **Web UI** — static files served by Caddy, no framework.
6. **Migration** — import tenants from the existing t4panel zone.
