# Design

## What this is

A minimal shared hosting panel for PHP applications. It is not tied to any
particular application shape: no runtime or application type gets special
treatment.

- **Tenant** = one file tree, one database, one scheduler, isolated from every
  other tenant.
- **User** = a panel account bound to one or more tenants with a role.

## Goals

1. Host many PHP applications on one host with real isolation between tenants.
2. Keep the public request path out of the panel: nginx terminates TLS and
   speaks FastCGI; the panel never parses public HTTP.
3. Delegate privilege, sandboxing, scheduling and certificate renewal to
   systemd and dedicated tools; keep the panel unprivileged and small.
4. Make the whole thing auditable: one configuration file, one SQLite database,
   flat modules, no generated code, no shell.
5. Enforce a per-tenant disk quota at the filesystem level.
6. Give every tenant a database identity that cannot reach another tenant's
   data, without storing database passwords.

## Non-goals

- Mail, DNS, FTP, resellers, hosting packages, one-click installers.
- Multi-zone replication.
- Git-based deployment in v1.
- A public file API.
- Supporting non-PHP runtimes.

## Components

| Component | Responsibility | Privilege |
|---|---|---|
| **r3panel** | state, operator API, orchestration | unprivileged, `AF_UNIX` only, no network |
| **r3-install** | the only privileged helper: users, trees, pool files, map, grants, quotas | root, no network, fixed argv |
| **nginx** | TLS, host routing, static files, FastCGI | binds 80/443, worker as `r3web` |
| **lego** | ACME certificates (wildcard, DNS-01) | dedicated user, cert dir only |
| **php-fpm** | tenant PHP execution | root master, per-pool uid drop |
| **MariaDB** | tenant databases | unix socket |
| **systemd** | cron timers, sandboxing, config reload | PID 1 |
| **kernel** | uid/GID isolation, socket permissions, quotas | — |

`r3-install` exists because a php-fpm pool file is trusted by a root master.
Rather than let the panel author that file, one small, non-networked installer
does it from static templates and validated arguments.

## Request path

```
internet :443
  → nginx            TLS (wildcard cert), host → tenant via map, private paths
  → FastCGI unix     /run/r3/<slug>/web.sock
  → php-fpm pool     user=r3_<slug>
  → tenant app       /srv/r3/<slug>/…
```

The panel is not in this path.

## Tenancy model

A tenant row owns:

| Field | Meaning |
|---|---|
| `slug` | `[a-z0-9][a-z0-9_-]{1,27}`; the only variable in every system name |
| `uid`, `gid` | dedicated system identity, allocated from `uid_base` |
| `root` | `<tenant_root>/<slug>`, derived, never caller-supplied |
| `php` | `8.2` or `8.5` |
| `state` | `starting`, `running`, `stopping`, `stopped`, `error` |
| `quota_mb`, `quota_inodes` | filesystem quota |

Isolation layers, each enforced by something we do not write:

| Layer | Mechanism |
|---|---|
| filesystem | tenant tree owned `r3_<slug>`, mode `0750` |
| process | php-fpm pool with `user=`, `group=`, `open_basedir` |
| socket | `web.sock` owner tenant, group `r3web`, `0660` |
| database | one database, one account, grants scoped to it (below) |
| scheduler | static systemd unit with `User=`, `ProtectSystem=strict`, `NoNewPrivileges`, `MemoryMax`, `TasksMax` |
| panel data | `tenant` on every row, one authorization function |

## Database credentials

Every tenant gets a **dedicated MariaDB account whose name equals its Unix
user**, authenticated by `unix_socket` rather than a password:

```sql
CREATE USER 'r3_shop'@'localhost' IDENTIFIED VIA unix_socket;
CREATE DATABASE `r3_shop`;
GRANT ALL PRIVILEGES ON `r3_shop`.* TO 'r3_shop'@'localhost';
```

Why this is the default:

- **The kernel is the credential.** MariaDB maps the connecting process's uid to
  the account name. There is no password to store, rotate, leak or forget.
- **Isolation is enforced twice.** The account has no privileges outside
  `r3_shop.*`, and only processes running as `r3_shop` can use it at all.
- **Nothing secret is written.** The panel stores no database password; the
  tenant's `.env` needs only `localhost`, database name and user name.

Constraints and the escape hatch:

- `unix_socket` works over the local socket, which is what PHP uses for
  `localhost`. An application that insists on `127.0.0.1` (TCP) cannot use it.
- For those cases `r3-install` can create a password-authenticated account with a
  generated password written only to the tenant `.env` (`0600`). This is an
  explicit, logged exception, not the default; it weakens isolation to
  "password in a file", so it is opt-in per tenant.
- The provisioning account is `root@localhost` over the socket, used only by
  `r3-install`. The panel never holds database credentials.

Rejected alternatives: one shared account for all tenants (any tenant could read
every database), per-tenant passwords only (secret storage and rotation for no
security gain over uid mapping), and MySQL roles (they do not express the
per-database boundary more simply).

## Naming

`r3` is the namespace; the slug is the only variable. The separator follows the
target grammar, and [`src/names.rs`](src/names.rs) is the only place that builds
these strings:

| Object | Pattern | Example |
|---|---|---|
| file tree | `<tenant_root>/<slug>` | `/srv/r3/shop` |
| runtime dir | `<run_dir>/<slug>` | `/run/r3/shop` |
| FastCGI socket | `<run_dir>/<slug>/web.sock` | `/run/r3/shop/web.sock` |
| Unix user | `r3_<slug>` | `r3_shop` |
| database | `r3_<slug>` | `r3_shop` |
| database user | `r3_<slug>` | `r3_shop` |
| cron timer | `r3-cron@<slug>.timer` | `r3-cron@shop.timer` |
| cron service | `r3-cron@<slug>.service` | `r3-cron@shop.service` |
| web group | `r3web` | — |

The rule: namespace first, purpose second, slug last. `_` in SQL and Unix names,
`-`/`@` in systemd, `/` in paths. No module may concatenate these names itself.

## Lifecycle

```
(absent) → starting → running ⇄ stopping → stopped
                 ↘ error (requires operator action)
```

- `running` is the only state in which nginx routes requests and the cron timer
  is enabled.
- `stopped` is enforced twice: nginx returns 503 and the cron unit is disabled.
- Transitions are idempotent and recorded in SQLite inside a transaction.
- A failed provisioning step runs its inverse steps and ends in `error`.

## Scheduler

One static systemd template per tenant: `r3-cron@<slug>.timer` runs
`r3-cron@<slug>.service` as `User=r3_<slug>`. The application decides which of
its own jobs are due; its schedule state lives in the tenant's database, not in
the panel. systemd guarantees a job never overlaps itself.

## Configuration generation

The split is *static logic* versus *panel data*:

| File | Owner | Contents |
|---|---|---|
| `/etc/nginx/r3/site.conf` | root | one static `server` block using `$r3_root` and `$r3_socket` |
| `/etc/nginx/r3/tenants.map` | panel | only `map` entries: host → root, socket |
| `/etc/php/*/fpm/pool.d/r3_<slug>.conf` | r3-install | one pool per tenant, from a template |
| `/etc/systemd/system/r3-cron@.service/.timer` | root | static templates, `User=r3_%i` |
| `/etc/r3/tls/` | lego | wildcard certificate per zone |

A `map` file cannot execute anything and cannot add directives: the worst a
malicious entry can do is point a host at a root and a socket the panel already
manages. The panel writes it atomically; a root-owned path unit runs
`nginx -t` and reloads.

## Certificates

One wildcard certificate per zone (`*.example.com`), issued by lego with DNS-01
and renewed by a systemd timer. One static `server` block handles every host;
there is no per-tenant certificate and no ACME code in the panel.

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
2. **Installer** — `r3-install`: users, trees, pools, map entries, DB grants, quotas.
3. **Generation** — nginx map + static site, php-fpm template, systemd units.
4. **Control API + auth** — unix socket JSON, sessions, one `can()` check.
5. **Web UI** — static files served by nginx, no framework.
6. **Migration** — import tenants from the existing panel.
