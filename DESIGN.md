# Design

## Goals

1. Host many Telegram bots on one host with real isolation between tenants.
2. Keep the public request path out of the panel: nginx terminates TLS and
   speaks FastCGI; the panel never parses public HTTP.
3. Delegate privilege, sandboxing, scheduling and certificate renewal to
   systemd and dedicated tools; keep the panel unprivileged and small.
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
| **r3panel** | state, operator API, orchestration | unprivileged, `AF_UNIX` only, no network |
| **r3-install** | the only privileged helper: trees, pool files, map entries, DB grants | root, no network, fixed argv |
| **nginx** | TLS, host routing, static files, FastCGI | binds 80/443, worker as `r3web` |
| **lego** | ACME certificates (wildcard, DNS-01) | dedicated user, write access to the cert dir |
| **php-fpm** | tenant PHP execution | root master, per-pool uid drop |
| **MariaDB** | tenant databases | unix socket |
| **systemd** | cron timers, sandboxing, config reload | PID 1 |
| **kernel** | uid/GID isolation, socket permissions, quotas | — |

`r3-install` exists because writing a php-fpm pool file means writing a file
that a root master will trust. Rather than let the panel author that file, one
small, non-networked installer does it from static templates and validated
arguments. Everything else stays unprivileged.

## Request path

```
internet :443
  → nginx            TLS (wildcard cert), host → tenant via map, private paths
  → FastCGI unix     /run/r3/<bot_id>/web.sock
  → php-fpm pool     user=<bot_id>
  → tenant app       /srv/r3/<bot_id>/…
```

The panel is not in this path. A webhook secret is checked by nginx before
FastCGI is reached.

## Tenancy model

A tenant row owns:

| Field | Meaning |
|---|---|
| `bot_id` | Telegram bot id, decimal digits only; the only variable in every name |
| `uid`, `gid` | dedicated system identity, allocated from `uid_base` |
| `root` | `<tenant_root>/<bot_id>`, derived, never caller-supplied |
| `php` | `8.2` or `8.5` |
| `state` | `starting`, `running`, `stopping`, `stopped`, `error` |
| `quota_mb`, `quota_inodes` | filesystem quota |

Isolation layers, each enforced by something we do not write:

| Layer | Mechanism |
|---|---|
| filesystem | tenant tree owned `uid:uid`, mode `0750` |
| process | php-fpm pool with `user=`, `group=`, `open_basedir` |
| socket | `web.sock` owner tenant, group `r3web`, `0660`; tenants are not in `r3web` |
| database | one database, one user, `GRANT` scoped to it |
| scheduler | static systemd unit with `User=`, `ProtectSystem=strict`, `NoNewPrivileges`, `MemoryMax`, `TasksMax` |
| panel data | `bot_id` on every row, one authorization function |

## Naming

`r3` is the namespace; the bot id is the only variable. The separator follows
the target grammar, and [`src/names.rs`](src/names.rs) is the only place that
builds these strings:

| Object | Pattern | Example |
|---|---|---|
| file tree | `<tenant_root>/<bot_id>` | `/srv/r3/8090600505` |
| runtime dir | `<run_dir>/<bot_id>` | `/run/r3/8090600505` |
| FastCGI socket | `<run_dir>/<bot_id>/web.sock` | `/run/r3/8090600505/web.sock` |
| database | `r3_<bot_id>` | `r3_8090600505` |
| database user | `r3_<bot_id>` | `r3_8090600505` |
| cron timer | `r3-cron@<bot_id>.timer` | `r3-cron@8090600505.timer` |
| cron service | `r3-cron@<bot_id>.service` | `r3-cron@8090600505.service` |
| web group | `r3web` | — |

The rule: namespace first, purpose second, bot id last. `_` in SQL, `-` and
`@` in systemd, `/` in paths. No module may concatenate these names itself.

## Lifecycle

```
(absent) → starting → running ⇄ stopping → stopped
                 ↘ error (requires operator action)
```

- `running` is the only state in which nginx routes requests and the cron timer
  is enabled.
- `stopped` is enforced twice: nginx returns 503 and the cron unit is disabled.
- Transitions are idempotent and recorded in SQLite inside a transaction.
- A failed provisioning step runs its inverse steps and ends in `error` with a
  reason.

## Configuration generation

The split is *static logic* versus *panel data*:

| File | Owner | Contents |
|---|---|---|
| `/etc/nginx/r3/site.conf` | root | one static `server` block using `$r3_root`, `$r3_socket`, `$r3_secret` |
| `/etc/nginx/r3/tenants.map` | panel | only `map` entries: host → root, socket, secret |
| `/etc/php/*/fpm/pool.d/<bot_id>.conf` | r3-install | one pool per tenant, written from a template |
| `/etc/systemd/system/r3-cron@.service/.timer` | root | static templates, `User=%i` |
| `/etc/r3/tls/` | lego | wildcard certificate per zone |

A `map` file cannot execute anything, cannot add directives, and cannot load
modules: the worst a malicious entry can do is point a host at a root and a
socket, which the panel is already trusted to manage. The panel writes it
atomically and a root-owned path unit validates and reloads nginx.

## Certificates

One wildcard certificate per zone (`*.example.com`), issued by lego with
DNS-01 and renewed by a systemd timer. nginx serves one static `server` block;
there is no per-tenant certificate, no per-tenant TLS configuration and no ACME
code in the panel.

## Quotas

Filesystem project quotas (XFS `pquota`, or ext4 project quotas). The panel
records the limit, `r3-install` applies it; the kernel refuses writes past it.
There is no userspace accounting loop. If the filesystem cannot enforce quotas,
provisioning fails closed.

## Failure modes

| Failure | Behaviour |
|---|---|
| nginx config invalid | reload refused, last-good config stays active |
| php-fpm pool invalid | reload refused, tenant stays `error` |
| provisioning step fails | inverse steps run, tenant `error` |
| SQLite busy | bounded `busy_timeout`, then a clear error |
| cron job overlap | impossible: systemd will not run the same unit twice |
| quota exceeded | kernel `EDQUOT`, tenant sees the write fail |

## Milestones

1. **State and rules** — done: schema, tenant/quota/path policy, names, CLI.
2. **Installer** — `r3-install`, trees, pools, map entries, quotas.
3. **Generation** — nginx map + static site, php-fpm template, systemd units.
4. **Control API + auth** — unix socket JSON, sessions, one `can()` check.
5. **Web UI** — static files served by nginx, no framework.
6. **Migration** — import tenants from the existing t4panel zone.
