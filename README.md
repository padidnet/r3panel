# r3panel

A minimal, auditable control panel for multi-tenant Telegram bot hosting.

One tenant is three things:

- one file tree (`/srv/r3/<bot_id>`),
- one database (`r3_<bot_id>` in MariaDB),
- one scheduler (`r3-cron@<bot_id>.timer`).

The panel is a **control plane only**. It has no public listener and no
capabilities. TLS, HTTP parsing, static files and FastCGI are delegated to [nginx][nginx];
certificates to [lego][lego]; sandboxing and scheduling to systemd; isolation
between tenants to the kernel (uid, permissions, sockets).

[nginx]: https://nginx.org
[lego]: https://go-acme.github.io/lego/

Every per-tenant object follows one naming contract (`r3_<bot_id>`,
`r3-cron@<bot_id>`, `/srv/r3/<bot_id>`), built only in `src/names.rs`.

## Status

Early. This repository currently contains the state model (SQLite + WAL),
tenant identity and quota rules, path policy, and a small CLI:

```
r3panel init
r3panel doctor
r3panel tenant add 8090600505 --php 8.2 --quota-mb 2048
r3panel tenant list
r3panel tenant state 8090600505 running
```

Provisioning, Caddy/php-fpm/systemd config generation and the web UI are the
next milestones. See [DESIGN.md](DESIGN.md).

## Build

Releases are static musl binaries built by GitHub Actions:

```
cargo build --release --target x86_64-unknown-linux-musl
```

Local `cargo check` is enough for development; the release artifact is produced
in CI.

## Documentation

- [DESIGN.md](DESIGN.md) — architecture, tenancy, lifecycle, quotas.
- [SECURITY.md](SECURITY.md) — threat model, privilege surface, invariants.
- [DECISIONS.md](DECISIONS.md) — why each piece exists, and what was rejected.
- [RULES.md](RULES.md) — code rules enforced in review and CI.

## Non-goals

No local Telegram Bot API, no MITM proxy, no webhook inbox, no Git worktrees,
no plugin system, no multi-zone replication, no public file API.

## License

MIT.
