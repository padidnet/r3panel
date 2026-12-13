# Decisions

Short records of choices that shape the code. Each entry states the decision,
the reason, and what was rejected.

## ADR-001 — Rust, single static binary

Rust gives memory safety without a garbage collector, a small runtime footprint
and a static musl artifact. Rejected: Go (larger runtime, weaker story for
FFI-free SQLite), PHP (the panel would run on the thing it manages).

## ADR-002 — nginx is the edge, not Caddy

nginx wins on performance per dollar: lower memory per worker, a mature event
loop, and the most battle-tested FastCGI implementation available. The cost is
honest and bounded: nginx has no ACME, so certificates come from a separate tool
(ADR-014), and reloading requires root, so a small path unit does it (ADR-015).
Rejected: Caddy (one binary and built-in ACME, but more memory and CPU per
request), panel-terminated TLS (puts public HTTP parsing into our code), Apache
(heavier).

## ADR-003 — The panel has no network listener

The operator API is HTTP over a unix socket; nginx proxies the UI to it. With
`RestrictAddressFamilies=AF_UNIX` and `IPAddressDeny=any`, the panel cannot open
a TCP connection. Rejected: a localhost TCP port (reachable by any local
process, needs extra auth).

## ADR-004 — systemd owns scheduling and sandboxing

Cron is one static unit template per tenant (`r3-cron@<id>.timer` /
`.service`) with `User=`, `ProtectSystem=strict`, `PrivateTmp`,
`NoNewPrivileges`, `MemoryMax`, `TasksMax`. systemd also guarantees a job never
overlaps itself. Rejected: an in-process scheduler (reimplements timers, locking
and cgroups) and per-tenant crontabs (no sandboxing).

## ADR-005 — One uid per tenant

Each tenant gets a dedicated uid/gid. This is the real isolation boundary and
also the database identity (ADR-018); everything else is defence in depth.
Rejected: a shared web user (as many panels do) because one tenant bug would
reach all tenants.

## ADR-006 — SQLite (WAL) for panel state, MariaDB for tenant data

Panel state is small, transactional and local: SQLite with WAL, one writer and
short transactions. Tenant applications require MySQL, so each gets its own
MariaDB database. Rejected: one database server for both (couples availability
and grants), JSON files (no transactions, no constraints).

## ADR-007 — The panel stores no secrets

No database passwords, no application tokens. Database access is by uid
(ADR-018); application secrets live in tenant files (`0600`). Nothing to
encrypt, rotate or leak from `state.db`. Rejected: encrypted secrets with a
local key (same-disk key adds no protection).

## ADR-008 — Static systemd templates; the panel never authors units

A panel that writes unit files consumed by root is a privilege-escalation path.
Templates are root-owned and static; per-tenant instances only vary the
validated id. Rejected: generated unit content, a root helper daemon.

## ADR-009 — Quotas via filesystem project quotas

Kernel-enforced limits (XFS `pquota` or ext4 project quota). Provisioning fails
if the filesystem cannot enforce them. Rejected: `du` accounting loops (slow,
racy, bypassable).

## ADR-010 — No public file API

Operator file operations travel over the unix socket; tenants serve their own
files. Rejected: an HTTP file API with hand-rolled authorization, which is how
bloated panels accumulate attack surface.

## ADR-011 — One configuration file, unknown keys are errors

`/etc/r3panel/r3panel.conf`, flat `key = value`, parsed once. Unknown keys fail.
Rejected: YAML/TOML (dependency and ambiguity), environment ladders (hidden
state).

## ADR-012 — Hand-written CLI, no argument framework

The CLI is a `match` over a handful of commands. Rejected: `clap` (large
dependency tree for a small surface).

## ADR-013 — No build scripts, minimal dependencies

Ten to twelve direct dependencies, pinned, reviewed. No `build.rs`, no proc
macros beyond `serde` derives. `cargo-deny` and a dependency-count check run in
CI.

## ADR-014 — lego for ACME certificates

One wildcard certificate per zone via DNS-01, renewed by a systemd timer. This
replaces per-tenant certificates and any ACME code in the panel. Rejected:
certbot (heavier, plugin model), in-panel ACME (public HTTP parsing and renewal
state in our code), per-host certificates (many server blocks, more generated
config).

## ADR-015 — The panel writes data, not logic

The panel may write only `/etc/nginx/r3/tenants.map`, a file of `map` entries
(host → root, socket). The nginx `server` block is static and root-owned. A
`map` entry cannot execute, load modules or add directives. Reloading is a
root-owned path unit running `nginx -t` and `nginx -s reload`. Rejected:
generated server blocks per tenant (arbitrary nginx logic from panel data).

## ADR-016 — One small privileged installer

Writing a php-fpm pool means writing a file a root master trusts, so it cannot
be panel data. `r3-install` is the only privileged code we write: fixed argv,
typed arguments, no shell, no network, static templates. Rejected: the panel
running as root (worst), a privileged daemon with a protocol (more surface),
generated pools by the panel (root-equivalent).

## ADR-017 — Names live in one module

Every system object is `r3` + purpose + immutable id, with the separator chosen by the
target grammar. `src/names.rs` is the only place that builds them; tests assert
the exact strings. Rejected: formatting names at call sites (drift between docs,
units, databases and paths).

## ADR-018 — Per-tenant database account with unix_socket authentication

Each tenant gets a MariaDB account named `r3_<id>`, authenticated by
`unix_socket`, with grants only on `r3_<id>.*`. The kernel uid is the
credential; there is no password to store or rotate, and another tenant cannot
use the account even if it learns the name. An application that requires TCP can
opt into a generated password account written to its `.env` (`0600`), logged as
an exception. Rejected: one shared account for all tenants (any tenant could
read every database), password-only accounts (secret storage for no gain over
uid mapping), MySQL roles (no simpler expression of the per-database boundary).

## ADR-019 — Immutable numeric ids, changeable usernames

The tenant key is an allocated numeric id that is also the Unix uid and gid.
Paths, databases, Unix users and systemd units derive from it, so renaming a
tenant never moves data or breaks a credential. The username is a display label:
unique, changeable, and never used as a system key. Panel users follow the same
split — immutable `id`, changeable `username`.

Rejected: human-readable canonical keys (renaming would break paths, units and
database accounts), ULIDs (global uniqueness we do not need, plus 26-character
names in three namespace types for no benefit), reusing ids (a recycled id would
recycle a uid).
