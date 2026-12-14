# r3panel

A minimal, auditable shared hosting panel for PHP applications. *r3* is short
for **rock**: as few moving parts as possible.

One tenant is three things:

- one file tree (`/srv/r3panel/<id>`),
- one database (`r3panel_<id>` in MariaDB),
- one scheduler (`r3panel-cron@<id>.timer`).

One user is a panel account with zero or more tenant assignments.

The panel is a **control plane only**. It has no network listener and no
capabilities; the operator API is JSON over a unix socket, proxied by nginx.
Privileged work is a separate `r3panel-helper` binary started by systemd, never
called by the server. HTTP, host routing, static files and FastCGI are delegated to
[nginx][nginx]; sandboxing and scheduling to systemd; isolation between tenants
to the kernel (uid, permissions, sockets, database grants). TLS is optional and
operator-managed, not part of the core.

[nginx]: https://nginx.org

The tenant key is an immutable numeric id that is also the Unix uid; the
username is a changeable label and never appears in a path, unit or database
name. Every per-tenant object follows one naming contract, built only in
`src/names.rs`.

## Status

Early. This repository contains the state model (SQLite + WAL), identity,
quota and path rules, naming, a CLI and a unix-socket JSON API:

```
r3panel init
r3panel doctor
r3panel tenant add shop --php 8.2 --quota-mb 2048
r3panel tenant start 30000
r3panel tenant stop 30000
r3panel tenant delete 30000 --yes
r3panel tenant list
r3panel tenant rename 30000 store
r3panel tenant key add 30000 laptop 'ssh-ed25519 AAAA... user@host'
r3panel tenant key list 30000
r3panel domain add 30000 shop.example.com
# create the printed _r3panel TXT record, then:
r3panel domain verify shop.example.com
# only after verification, point A/CNAME at the zone
r3panel domain list

# Panel accounts use stdin for passwords. Run the API in the foreground, or
# enable r3panel.service; nginx proxies /v1/ to its unix socket.
r3panel user add admin --role root
r3panel user add alice
r3panel user grant alice 30000
r3panel serve
```

Add `--json` to `init`, `doctor`, any `tenant`/`domain` command, or `user`
commands for automation; errors are emitted as `{"error": "..."}` on stderr when
`--json` is present. `doctor` exits non-zero if any check fails.

`r3panel serve` listens on `/run/r3panel/api.sock` (mode `0660`,
`r3panel:r3panel-web`). nginx proxies `/v1/` from an operator-owned TLS host;
there is no TCP listener in the panel. Logins use argon2id, hashed 256-bit
session tokens, a `__Host-` cookie and a per-session CSRF token. Login failures
are throttled per username and source address (IPv6 /64) in SQLite across restarts. Tenant users see only their assigned
tenants and can change their own password; `root` sees all, manages users and
assignments, and can read aggregate throttle counters at `/v1/metrics`; the
same identity-free counters are exported as Prometheus gauges at
`/v1/metrics/prometheus`. Production cookies are `Secure`, so the API must be
reached over HTTPS. The OpenAPI 3.0 document is served at `/v1/openapi.json`.

`init` creates the panel directories and database, normalizes the modes of
existing state, runtime, queue and tenant-root directories, and sets the
database file to `0600`. `init --json` reports each directory's resulting octal
`mode` plus `created`/`normalized` flags, and the `database_mode`.
`doctor --fix` creates missing panel-owned paths (state, runtime, queue) and
the database with the current schema, and restores the same modes (`0750` state,
`0751` runtime, `0700` queue, `0755` tenant root, `0600` database). It
deliberately does not create the tenant root, the nginx map, or any other
routing configuration; a missing map still fails the run until an operator
installs it.

The queue contract and the privileged reconciler are implemented: `tenant add`
writes a request, systemd starts `r3panel-helper`, and the helper converges the
user, tree, quota, database account, pool, timer, root-owned SSH authorized keys,
sshd Match configuration, and always-on Dufs/socket units. Tenants get an
SFTP login over OpenSSH `internal-sftp` (full tenant tree, parent chroot) and a
Dufs web file manager/WebDAV endpoint authorized by the panel API (session
cookie or Basic credentials, tenant assignment checked). Stopping a tenant
stops the web app and cron but intentionally leaves file access available.
Domains are routed only after the helper proves a `_r3panel.<host>` DNS TXT
token and stores the proof in a root-only database. The panel's status column
cannot route a host on its own.

The nginx map generator and the static site block
([`deploy/nginx/r3panel-site.conf`](deploy/nginx/r3panel-site.conf)) are in
place: a stopped tenant is a clean 503 via its readiness file. The web UI is
the next milestone. See [DESIGN.md](DESIGN.md).

## Build

Releases are static musl binaries built by GitHub Actions:

```
cargo build --release --target x86_64-unknown-linux-musl
```

## Documentation

- [DESIGN.md](DESIGN.md) — architecture, identity, roles, domains, quotas.
- [SECURITY.md](SECURITY.md) — threat model, privilege surface, invariants.
- [DECISIONS.md](DECISIONS.md) — every choice, and what was rejected.
- [AUDIT.md](AUDIT.md) — invariant-to-code map, attack-class checklist, findings log.

## Non-goals

No DNS or zone management, no certificate authority, no billing, no mail, FTP,
resellers or hosting packages, no plugin system, no multi-server orchestration,
no Git-based deployment in v1, no public file API.

## License

MIT.
