# Changelog

All notable changes to r3panel are recorded here. Releases are published from
tags without `.rc.` suffixes and marked as GitHub pre-releases.

## v0.3.2 — 2026-12-16

### Fixed

- Installer upgrades now stop existing panel units before replacing
  binaries/config/state, merge recognized `r3panel.conf` keys (dropping unknown
  legacy keys such as `tenant_root`) while saving a `0600` backup at
  `/etc/r3panel/r3panel.conf.pre-upgrade` recorded in the manifest, verify
  `nginx -T` includes `/etc/nginx/conf.d/r3panel.conf` with a clear failure on
  custom layouts, reload nginx after enabling services, and start
  `r3panel-helper.service` to converge sshd/map/bandwidth state.
- Active admin rename maintenance now rejects every concurrent user mutation
  (password, role, disabled, display name) in the shared control layer, and
  post-commit cleanup failures retain `state_committed` plus the backup path so
  the helper can retry cleanup instead of losing job state.
- Helper crontab removal is quiet and idempotent when a user has no crontab.
- JSON login bounds normalized usernames to 1-128 printable non-control
  characters before storing throttle subjects (matching Basic auth bounds).
- OpenAPI now documents `GET /v1/metrics` as session/root-authenticated with
  401/403 responses; `/v1/metrics/prometheus` remains public.

### Documentation

- Documented installer config preservation/backup, nginx layout validation and
  post-upgrade convergence; refreshed design/audit notes and findings.

## v0.3.1 — 2026-12-16

### Fixed

- Preserve operator/root SSH access when the helper syncs sshd: the global
  generated include now keeps `.ssh/authorized_keys` and
  `.ssh/authorized_keys2` alongside `/etc/r3panel/authorized_keys/%u`, while
  every tenant `Match User` block overrides `AuthorizedKeysFile` to the
  root-owned managed directory only. Previously the global override could lock
  out root/operator keys stored in `/root/.ssh/authorized_keys` after the first
  helper reload.

### Documentation

- Documented the SSH key-path split, and warned that reinstall/upgrade rewrites
  `/etc/r3panel/r3panel.conf` (back up host-specific settings such as
  `quota_backend = none` before upgrading).

## v0.3.0 — 2026-12-16

### Added

- Flat hosting packages (`packages`, `user_overrides`, effective limits) with
  package assignment, per-user overrides and count-limit enforcement in the
  shared control layer (schema v14).
- Shared system read models for status, audit, jobs/queue, limits, bandwidth
  and throttle metrics, exposed through API, CLI and the local TUI dashboard.
- Local terminal UI (`r3panel tui`) built with `ratatui`/`crossterm`:
  dashboard, users, packages, domains, databases, keys, cron, audit and jobs
  screens; action palette and forms covering every local mutation; confirmations
  for destructive/rotation actions; read-only reveal/audit-limit actions.
- Monthly nginx-attributed bandwidth accounting (schema v15):
  `bandwidth_mb` monthly MiB allowance, UTC-month usage, `/files/<username>/`
  attribution, `none`/`notify`/`http_limit` policies, warning and limit audit
  events, HTTP-only 503 marker for hosted sites, `r3panel user bandwidth` and
  `/v1/users/<id>/bandwidth`.
- `bandwidth_retention_months` config option (default 12, `0` keeps all) with
  helper pruning of old `bandwidth_usage` rows.
- Root cross-layer parity audit suite (`src/parity.rs`) covering OpenAPI
  parameter shapes, required/type/enum/boolean form rules, API handler
  allowlists, intentional read/API-only classification, config template/docs/
  parser consistency, nginx map variables, bandwidth log format and schema
  version alignment.
- API drift probes for unknown fields, required fields and every documented
  optional/nullable field across request-body endpoints.
- Real CLI binary surface tests (`tests/cli_parity.rs`) covering every command
  family, `user role`, `cron update`, backup/cron aliases, strict argument
  arity and unknown-option rejection.
- Golden-state parity integration test (`tests/behavioral_parity.rs`) running
  the same mutation flow through API, CLI and TUI and comparing normalized
  SQLite rows, audits, queue ids, presenter JSON and CLI/API read JSON.
- TUI key-driven palette navigation test covering all 32 action kinds, plus
  read parity for throttle metrics, effective limits/overrides, rename history
  and configurable audit limit.
- Deployment audits for installer/config/docs alignment and helper parsers.

### Changed

- API user password/role/disabled/display-name updates now route through shared
  `control` wrappers with unified audit behavior; password changes are audited.
- OpenAPI domain schemas no longer hard-code a fixed PHP enum because
  `php_versions` is configurable.
- CLI read/list commands reject unexpected trailing arguments/options.
- Shared schema v15 remains the current panel database schema; schema v14/v15
  migrations are additive for v13 databases.

### Fixed

- TUI/CLI/API drift in action validation, audit rows and presenter output is
  caught by root parity tests rather than duplicated front-end logic.

### Documentation

- Documented bandwidth product decisions: `notify` default, no outbound mail,
  `/files/` remains available under `http_limit`, best-effort accounting and
  log-rotation tail behavior, retention pruning, and deferred per-package
  policy/speed shaping.
- Documented golden-state normalization rules and refreshed stale design,
  security and audit prose for the current one-account-per-panel-user model.
