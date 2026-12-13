# r3panel

A minimal, auditable shared hosting panel for PHP applications.

One tenant is three things:

- one file tree (`/srv/r3/<id>`),
- one database (`r3_<id>` in MariaDB),
- one scheduler (`r3-cron@<id>.timer`).

One user is a permission binding to one or more tenants.

The panel is a **control plane only**. It has no public listener and no
capabilities. TLS, HTTP parsing, static files and FastCGI are delegated to
[nginx][nginx]; certificates to [lego][lego]; sandboxing and scheduling to
systemd; isolation between tenants to the kernel (uid, permissions, sockets,
database grants).

[nginx]: https://nginx.org
[lego]: https://go-acme.github.io/lego/

Every per-tenant object follows one naming contract (`r3_<id>`,
`r3-cron@<id>`, `/srv/r3/<id>`), built only in `src/names.rs`. The numeric id is
immutable; the username is a changeable label and never appears in a path, unit
or database name.

## Status

Early. This repository currently contains the state model (SQLite + WAL),
tenant identity, quota and path rules, naming, and a small CLI:

```
r3panel init
r3panel doctor
r3panel tenant add shop --php 8.2 --quota-mb 2048
r3panel tenant list
r3panel tenant state 30000 running
```

Provisioning, nginx/php-fpm/systemd configuration generation and the web UI
are the next milestones. See [DESIGN.md](DESIGN.md).

## Build

Releases are static musl binaries built by GitHub Actions:

```
cargo build --release --target x86_64-unknown-linux-musl
```

## Documentation

- [DESIGN.md](DESIGN.md) — architecture, tenancy, database credentials, quotas.
- [SECURITY.md](SECURITY.md) — threat model, privilege surface, invariants.
- [DECISIONS.md](DECISIONS.md) — why each piece exists, and what was rejected.
- [RULES.md](RULES.md) — code rules enforced in review and CI.

## Non-goals

No mail, DNS or FTP management, no resellers or hosting packages, no plugin
system, no multi-zone replication, no Git-based deployment in v1, no public
file API.

## License

MIT.
