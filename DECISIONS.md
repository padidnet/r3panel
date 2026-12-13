# Decisions

Short records of choices that shape the code. Each entry states the decision,
the reason, and what was rejected.

## ADR-001 — Rust, single static binary

Rust gives memory safety without a garbage collector, a small runtime footprint
and a static musl artifact. Rejected: Go (fine, but larger runtime and a weaker
story for FFI-free SQLite), PHP (the panel would run on the thing it manages).

## ADR-002 — Caddy is the only public component

Caddy terminates TLS, obtains and renews certificates via ACME, routes by host,
serves static files and speaks FastCGI (`php_fastcgi`). It replaces nginx *and*
a separate ACME client. Rejected: nginx + lego (two components, more config),
panel-terminated TLS (would put public HTTP parsing into our code).

## ADR-003 — The panel has no network listener

The operator API is an HTTP-over-unix-socket interface; Caddy proxies the UI to
it. With `RestrictAddressFamilies=AF_UNIX` and `IPAddressDeny=any`, the panel
cannot open a TCP connection. Rejected: a localhost TCP port (reachable by any
local process, needs extra auth).

## ADR-004 — systemd owns scheduling and sandboxing

Cron is one static unit template per tenant (`r3-cron@<bot>.timer` /
`.service`) with `User=`, `ProtectSystem=strict`, `PrivateTmp`,
`NoNewPrivileges`, `MemoryMax`, `TasksMax`. systemd also guarantees a job never
overlaps itself. Rejected: an in-process scheduler (reimplements timers, locking
and cgroups) and per-tenant crontabs (no sandboxing).

## ADR-005 — One uid per tenant

Each tenant gets a dedicated uid/gid. This is the real isolation boundary;
everything else is defence in depth. Rejected: a shared web user (as many panels
do) because one tenant bug would reach all tenants.

## ADR-006 — SQLite (WAL) for panel state, MariaDB for tenant data

Panel state is small, transactional and local: SQLite with WAL, one writer and
short transactions. Tenant bots require MySQL, so each gets its own MariaDB
database and scoped user. Rejected: one database server for both (couples
availability and grants), JSON files (no transactions, no constraints).

## ADR-007 — No secrets in the panel database

Bot tokens live in tenant config (`0600`). Webhook secrets live in Caddy config
and the tenant `.env`. Nothing to encrypt, rotate or leak from `state.db`.
Rejected: encrypted secrets with a local key (same-disk key adds no protection).

## ADR-008 — Static systemd templates; the panel never authors units

A panel that writes unit files consumed by root is a privilege-escalation path.
Templates are root-owned and static; per-tenant instances only vary the
validated instance name. Rejected: generated unit content, a root helper
daemon.

## ADR-009 — Quotas via filesystem project quotas

Kernel-enforced limits (XFS `pquota` or ext4 project quota). Provisioning fails
if the filesystem cannot enforce them. Rejected: `du` accounting loops (slow,
racy, bypassable).

## ADR-010 — No public file API

Operator file operations travel over the unix socket; tenants serve their own
files. Rejected: an HTTP file API with hand-rolled authorization, which is how
the previous panel accumulated attack surface.

## ADR-011 — One configuration file, unknown keys are errors

`/etc/r3panel/r3panel.conf`, flat `key = value`, parsed once. Unknown keys fail.
Rejected: YAML/TOML (dependency and ambiguity), environment ladders (hidden
state).

## ADR-012 — Hand-written CLI, no argument framework

The CLI is ~150 lines of `match`. Rejected: `clap` (large dependency tree for a
handful of commands).

## ADR-013 — No build scripts, minimal dependencies

Ten to twelve direct dependencies, pinned, reviewed. No `build.rs`, no proc
macros beyond `serde` derives. `cargo-deny` and a dependency-count check run in
CI.
