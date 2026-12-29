# Changelog

## Unreleased

### Added

- Scheduled/off-host backups (schema v28): root config keys
  `backup_schedule_hours`, `backup_offsite_dir`, `backup_offsite_keep`;
  `account_backups.offsite_path`; hourly helper scheduling, atomic verified
  offsite copies with sha256/size checks and retention; WebUI/API/CLI offsite
  visibility; tested offsite restore drill in integration.
- Domain onboarding and TLS: WebUI step-by-step APEX/subdomain wizard
  (domain -> DNS TXT verification -> HTTPS), custom PEM certificate/key import
  sealed in SQLite (`domain_custom_tls`, `domains.tls_source`, AAD
  `r3panel-domain-tls:<host>`) with helper OpenSSL hostname/key/expiry
  validation and `r3panel domain tls-custom`/API/TUI parity; documented DNS TXT
  + lego HTTP-01 port 80 flow and custom certificate procedure.
- Host hardening operations (`docs/operations.md`): OS/nginx/PHP/MariaDB/r3panel
  patch cadence, fail2ban/WAF baseline, backup/offsite restore drill,
  monitoring/on-call runbook and `scripts/harden-host.sh` (unattended security
  upgrades + fail2ban SSH jail; `--dry-run` verified in integration).
- Root cPanel archive importer (`scripts/import-cpanel.sh`) for documented
  cpmove subset (home files, userdata domains, prefixed SQL dumps, 5-field cron,
  custom TLS certificates) with unsafe member rejection and integration
  fixture/negative tests.
- Managed `.htaccess` rewrite subset (safe front controller, RewriteBase,
  HTTPS redirect, Options -Indexes, ErrorDocument 404) rendered into
  `generated/rewrites.map`; unsupported directives are ignored/reported.
- Restricted tenant `crontab` wrapper + root-owned sticky `/run/r3panel/cron-submit`
  spool synced through `r3panel-helper` into SQLite cron jobs (no `/var/spool/cron`
  for tenants), with a `r3panel-cron.path` wakeup unit, `crontab -l/-r/-e` support,
  and `php_shell_exec` config key for trusted bot installers.
- Real PHP inventory: `php.rs` detects actually enabled modules from host
  `/etc/php/<ver>/{fpm,cli}/conf.d`, per-domain extension validation rejects
  missing modules, `r3panel php inventory [--json]` reports binaries/FPM
  services/pools/modules/missing baseline, and `scripts/php-manage.sh` provides
  validated root install/remove/enable/disable/test/reload operations.
- cPanel importer improvements: per-domain document roots (`--domain HOST:PATH`
  or `host:path` userdata entries), `--package`/quota/bandwidth creation
  options, idempotent cron imports, non-`cpmove-*` root with `--source-user`,
  and `--report FILE` output.
- Safe helper-backed Files UI operations: chmod (anchored no-follow, owner
  checked, 000-777), compress to `.tar.gz` and extract `.tar.gz`/`.tgz`/`.zip`
  into a sibling folder as the tenant uid, with API/CLI/TUI/WebUI parity and
  bounded queue result handling.
- PHP-FPM operations: pool slow/error logs and `request_slowlog_timeout`,
  `GET /v1/php/runtime` + `r3panel php status` + Packages WebUI runtime card
  (EOL/lifecycle status, pool limits, live masters/children/memory, failed
  pools, bounded log tails), and helper-backed `POST /v1/php/reload` /
  `r3panel php reload` / TUI/WebUI test+reload. Expanded safe per-domain PHP
  INI whitelist while locking sensitive directives; documented global
  `php_shell_exec` policy.
- App safety hardening: moved app logs to root-owned `app_log_dir`
  (`/var/log/r3panel/apps/<user>/<app>.log`), kept env files in root-owned
  `<run_dir>/<user>/env`, switched helper log/env operations to anchored
  no-follow `openat2` (`ensure_file`/`write_atomic`/`read_tail`/`copy_from`) and
  removed root `setfacl` on tenant paths. Added explicit shared-kernel trust
  warnings in WebUI/docs/security/operations (apps are arbitrary tenant code,
  not containers/VMs/CageFS; trusted accounts only unless externally sandboxed).

All notable changes to r3panel are recorded here. Releases are published from
tags; numeric tags without `.rc.` suffixes are stable releases and tags with a
pre-release suffix are published as GitHub pre-releases.

## v0.18.0 — 2026-12-28

### Fixed

- Suspended accounts now reject direct start/stop lifecycle changes in
  control/API/CLI/TUI until they are resumed, and the WebUI hides the
  Start/Stop controls while suspended and shows the suspension reason banner.

### Changed

- Completed the operator WebUI for the schema v23–v27 workflows: suspended
  lifecycle controls and warning banner, TOTP secret/URI/recovery-code copy
  controls, notification-bell focus refresh and unread-aware modal refresh,
  dashboard suspended counts, and structured capacity/API-traffic cards on the
  Metrics page.
- Bumped the r3panel release version to 0.18.0.
- Release tags now publish stable GitHub releases for numeric `vX.Y.Z` tags and
  GitHub pre-releases only for tags containing a pre-release suffix. The browser
  demo is rebuilt and deployed to GitHub Pages after each stable release (and
  when a GitHub pre-release is promoted to a release), instead of being pinned
  to an old demo tag.
- Adminer theme screenshots and GitHub Pages demos in the theme/demo repos are
  refreshed on stable release tags and on pre-release promotion rather than on
  every `main` commit.

### Added

- Multi-tenant hardening, capacity metrics and load validation:
  - Hosted nginx servers now apply host-keyed `limit_conn` (32 connections),
    `limit_req` (20 r/s, burst 40), 503/429 limit statuses and bounded
    client/server timeouts; the panel server uses the same timeouts while
    `/v1/` keeps its 64 KiB body cap.
  - Per-user notifications are capped at the newest 200 rows; read
    notifications and audit rows older than 90 days are pruned on API open and
    helper reconcile.
  - `GET /v1/metrics` JSON gains `api` and `capacity` objects (usage snapshots,
    disk/database totals, database-restricted users, apps, active deployments
    and account backups); Prometheus adds the corresponding gauges and the
    `suspended` user-state series; WebUI Metrics shows the capacity cards.
  - `scripts/load-test.sh` provides a concurrent load smoke with allowed-status
    checks; integration validates second-tenant filesystem/database/API
    isolation, burst isolation and recovery, and panel/authenticated API
    responsiveness under concurrent requests.
- Account suspension, TOTP two-factor auth and notification inbox (schema v27):
  `r3panel user suspend <user> [--reason TEXT]` / `user resume <user>` enter a
  distinct `suspended` state that revokes sessions, blocks logins and makes the
  helper remove web/PHP/apps/files/SFTP/cron/netns access and revoke database
  grants; resume returns to `stopped` and `user start` restores service. TOTP
  adds `GET /v1/auth/totp`, `POST /v1/auth/totp/setup|enable|disable`,
  `totp_code` at login (`401 totp_required` when missing), sealed secrets,
  eight hashed one-use recovery codes and replay protection; HTTP Basic auth is
  rejected while enabled. Per-user notifications are listed/marked through
  `GET /v1/auth/notifications` and `POST /v1/auth/notifications/read` (CLI
  `notification list|read`, WebUI bell) for account, TOTP, backup/deploy,
  quota and bandwidth events; `user totp-status` reports enrollment.
- PHP worker runtime, Composer deployments and app diagnostics (schema v26):
  `php` app runtime resolves commands to the account's configured `php_cli_bin`;
  `app deploy` runs fixed Composer `install` as the tenant in the user slice
  with bounded output and restarts the unit; helper samples systemd
  state/PID/restarts/result/memory/tasks into `app_status`; API/CLI/WebUI
  diagnostics report health, restart policy/backoff, log tail and latest
  deployment (`GET /v1/users/{user_id}/apps/{app_id}/diagnostics`,
  `r3panel app diagnostics`).
- Per-user resource usage and combined database quota (schema v25):
  `GET /v1/users/{user_id}/usage`, `r3panel user usage <user>`, WebUI
  Resource usage card and TUI read mapping report home disk bytes, per-database
  MariaDB sizes, combined total/quota/percent/over-quota, systemd slice
  CPU/memory/tasks/IO and app/cron log bytes. Helper reconcile/timer measures
  usage, counts database bytes in `quota_mb`, restricts over-quota database
  grants to recovery-only privileges until usage falls back, and rotates
  app/cron `.log` files above `log_max_mb` with `.1` retention controlled by
  `log_retention_days`.
- Full-account backups, restores and portable imports/exports (schema v24):
  `r3panel backup list|create|restore` plus root/self API/CLI/TUI/WebUI
  `GET/POST /v1/users/{user_id}/backups` and
  `POST /v1/users/{user_id}/backups/restore`. Helper jobs archive home files
  and every active database dump under `<home>/.r3panel/backups/` with
  manifest, checksum and size, validate archives on restore/import, extract
  files and import SQL as the tenant uid, and support `--archive-path`
  migration imports with `confirm:true`.
- Per-domain automatic TLS and HTTPS redirects (schema v23): domains gain
  `tls_mode` (`off`, `on`, `redirect`), bounded `tls_status`/`tls_error`,
  expiry and checked timestamps; the root helper issues and renews certificates
  through a configured external `lego` client over HTTP-01, validates and
  installs them root-only, rejects unknown SNI by default, and applies
  HTTP→HTTPS redirects only while a certificate is active. The panel remains
  offline and wildcard DNS-01 stays unsupported.
- Root dashboard update controls and status: shows the running r3panel
  version, last known latest published release, check state, update
  availability and latest job with live stage progress/status. The root-only
  API/CLI/TUI parity actions queue a helper-backed latest-version check
  (`POST /v1/update/check`) or a signed background update job
  (`POST /v1/update` with explicit `target_version` + confirmation), while the
  network-isolated panel writes only empty markers; the helper runs fixed
  `r3panel-update --check-latest` / `--helper-job` commands. Schema v21 adds
  the singleton `update_check` row, the updater records progress stages via
  `update progress`, and `GET /v1/update` / `r3panel update info` expose the
  shared status read model.
- Public in-browser demo at <https://padidnet.github.io/r3panel/> running the
  real Debian 13 aarch64 stack (systemd, nginx, PHP 8.4-FPM, MariaDB,
  r3panel/helper) locally in an unkernel VM, with a content-hashed erofs image
  streamed lazily over HTTP Range requests and a persistent IndexedDB data disk
  so guest changes survive page reloads (one persistent tab at a time).
- Manual GitHub Actions workflow `unkernel-demo.yml` that builds and verifies
  the demo image (Debian packages, offline r3panel install, seeded `starter`
  package and `siteadmin`/`demo` accounts), builds the base-aware WebUI demo,
  runs Playwright smoke tests against both the static build and live GitHub
  Pages, deploys Pages, and supports reusing an existing image artifact via
  `image_run_id` or skipping deployment via `deploy`.
- Fast demo image pipeline: builds with the patched unkernel `mkfs.erofs`
  (zstd level 15, 128 KiB pclusters, fragments, metadata zone and traced boot
  files at the front), traces the Node boot to map boot files and writes the
  `KWDISTRO` prefetch header (30 MiB front of a 115 MiB image instead of the
  old 189 MiB lazy image), tunes MariaDB for the single-CPU VM, removes locale
  docs and masks login/dbus/sshd/modprobe boot costs. Local load dropped from
  ~12.7s to ~6.7s (image bytes requested 161 MiB -> 63 MiB) and live Pages
  load from ~14.2s to ~9.5s (health wait ~5.8s).
- Demo source in `web/demo.html`, `web/demo-src/`, `vite.demo.config.ts` and
  `scripts/unkernel-demo/` (image build, Node SDK verify, Pages assembly,
  browser smoke), with a raw vsock HTTP/1.1 proxy and cookie jar for the
  browser API. Mutating API calls sync the guest filesystems/disk before
  resolving so reloads cannot lose saved state.
- Shared non-dismissible top demo banner (`browser-demo-banner.js`) used by the
  r3panel demo and, via the `demoBanner` option added to
  `php-wasm-static-template`, by the Adminer default and Adminer r3panel-theme
  browser demos. The flat solid banner ends with a GitHub SVG icon and
  "Source Code" link to each demo's repository; demo loader/page backgrounds
  are flat (no gradients or blurred chrome).

### Changed

- Demo boot progress now eases smoothly from 52% toward 90% while systemd
  services start (instead of holding at 55% and jumping to 100%), followed by
  the login/opening stages.
- The demo manifest now includes the unkernel kernel size, and the loader
  shows `unkernel: 12.7 MiB` from it instead of relying on partial download
  progress totals.
- WebUI routing, API fetches, file/adminer/metrics/cron links, favicons, role
  suffix handling, account-switch links, add-account detection and the
  add-account link are base-path aware via new `lib/base.ts` helpers, so the
  panel runs under `/r3panel/` on GitHub Pages (including account links such as
  `/r3panel/user/<name>/account` instead of `/user/<name>/account`) while
  keeping `/` behavior unchanged.

## v0.17.0 — 2026-12-28

### Changed

- Bumped the r3panel release version to 0.17.0 so installations running
  v0.16.0 can verify the focus/visibility-aware dashboard update polling and
  live terminal-log observability.

## v0.16.0 — 2026-12-28

### Fixed

- Root dashboard update status now refreshes immediately when the browser tab
  regains focus or visibility, and polling continues across the brief panel
  restart during an update, so the open tab cannot stay stuck on an earlier
  progress stage while a new tab shows the completed job.
- Update files/cards show persisted terminal logs alongside the explicit
  percentage progress bar.

## v0.15.0 — 2026-12-28

### Changed

- Bumped the r3panel release version to 0.15.0 so installations running
  v0.14.1 can verify live percentage and terminal-log observability during a
  dashboard-driven update.

## v0.14.1 — 2026-12-28

### Fixed

- Normalize completed update jobs recorded before schema v22 (`percent: 0`)
  to 100% in API/CLI/WebUI presentation and backfill them during fresh v22
  migrations, so the root dashboard never shows a completed update at 0%.

## v0.14.0 — 2026-12-28

### Changed

- Bumped the r3panel release version to 0.14.0 so installations running
  v0.13.0 can exercise the dashboard latest-version check and full
  percentage/terminal-log update flow from the root dashboard.

## v0.13.0 — 2026-12-28

### Added

- Root dashboard update observability: update jobs now record an explicit
  numeric progress percentage (0–100) and a bounded terminal-style log stream
  (`update_job_logs`, schema v22) with timestamps, stage and message. The
  dashboard polls once per second while a check/update is active, displays the
  live percentage text alongside the stage and progress bar, and renders the
  persisted terminal log console so fast updates remain fully inspectable
  after completion. `r3panel update progress` accepts `--percent` and
  `--message`; `GET /v1/update` and `r3panel update info` expose `percent` and
  `logs`; the updater logs signed-verification, extraction, asset download,
  backup, preflight, activation, migration, health-check, rollback and failure
  events.

## v0.12.0 — 2026-12-28

### Changed

- Bumped the r3panel release version to 0.12.0 so installations running
  v0.11.0 can verify the root-dashboard latest-version check and complete a
  signed background update from the dashboard.

## v0.11.0 — 2026-12-28

### Added

- Reusable WebUI form controls: right-aligned `Toggle`/`ToggleRow` switches with
  live Enabled/Disabled state, `SegmentedControl`, `FormSection`, optional modal
  kickers/sizes with body scroll locking, and sticky editor action bars.
- Hosting packages are now managed through a responsive card grid and a wide
  policy editor. Each package card exposes live PHP, SFTP, WebDAV & Files,
  SSH shell, Cron and Apps toggles that PATCH single fields directly (turning
  SFTP off also disables SSH shell, and Apps toggles `max_apps`), while the
  editor groups identity, service switches, quotas, compute limits and resource
  counts with a live package summary.
- Per-user limit overrides use a dedicated modal with inherited/overridden
  badges, per-gate "Use package" reset buttons, PHP version and mode overrides,
  blank-to-inherit numeric fields and one-click Reset all overrides. The Limits
  & bandwidth panel now shows effective feature gates, limit metric tiles,
  detailed limits, override chips and a redesigned bandwidth meter.
- Generic `FormModal` checkbox fields and the SPA fallback domain option now
  render as right-aligned toggle rows.
- `scripts/install.sh` accepts `R3PANEL_OFFLINE_ASSETS` to install
  pre-fetched Dufs, Adminer and Adminer theme files instead of contacting
  GitHub, used by the manual `unkernel-spike` workflow's Debian 13 aarch64 VM.

### Changed

- Refreshed light/dark design tokens and styling for both the root (sage-slate)
  and user (blue-slate) palettes: layered page backgrounds, translucent sticky
  header and mobile navigation, modernized cards and stat cards, rounded inputs
  and pill tabs, richer badges and override chips, larger responsive modals,
  and updated tables, toasts and spacing for desktop and mobile.

## v0.10.10 — 2026-12-27

### Fixed

- Isolated PHP extension scan files now emit Debian's internal `pdo` and
  `mysqlnd` dependency modules before `pdo_mysql`/`pdo_sqlite`/`mysqli`, so
  selected database extensions (and Adminer) load in per-user isolated FPM
  instead of failing with undefined symbols.

## v0.10.9 — 2026-12-27

### Fixed

- Reload shared PHP-FPM masters before starting isolated per-user FPM units so
  the removed shared pool releases the unified `/run/php` socket path first,
  and restart isolated units when their config/extension files change instead
  of leaving an old process active. Added ordering assertions to the helper
  isolated-PHP test.

## v0.10.8 — 2026-12-27

### Fixed

- Isolated per-user PHP-FPM configs now use `;` for the generated-file header
  comment (PHP-FPM rejects `#` as a `ZEND_INI_PARSER_ENTRY`), so isolated mode
  validates and starts correctly; added a plan regression assertion.

## v0.10.7 — 2026-12-27

### Fixed

- Apply app directory ACLs after the `logs/apps` directory mode normalization,
  so the `r3panel` log ACLs keep effective read/traverse bits while home/log
  modes stay private.

## v0.10.6 — 2026-12-27

### Fixed

- Helper grants the unprivileged `r3panel` service path-specific ACLs
  (`setfacl`) through the private home/log directory to read app log files
  (`logs/apps/<app>.log`), keeping home `0700` and log `0600` modes while making
  `app logs` / `GET /v1/users/{id}/apps/{app}/logs` return live output.
  Integration CI installs the `acl` package explicitly.

## v0.10.5 — 2026-12-27

### Fixed

- Write app and isolated PHP units to the correct single-`.service` filename
  (the naming helpers already include `.service`) instead of
  `...service.service`/a missing unit, and reload systemd immediately after
  writing a changed or new app unit before `systemctl enable --now`. Adds
  helper regression tests for app reload ordering and isolated PHP unit
  creation/cleanup.

## v0.10.4 — 2026-12-27

### Fixed

- Static `r3panel-sftp` Match Group now uses `ForceCommand internal-sftp -d
  /%u` so each SFTP session starts in the user's chroot-relative home
  (`/r3check` under `/home`) instead of the traverse-only `/home` chroot root,
  restoring normal SFTP listing and uploads.

## v0.10.3 — 2026-12-27

### Fixed

- Run the helper and boot units without a private mount namespace
  (`PrivateTmp=no`, `ProtectSystem=no`, `ProtectControlGroups=no`,
  `ProtectKernelModules=no`, no `ReadWritePaths`) so `ip netns add` bind mounts
  under `/run/netns` propagate to the host and systemd app/PHP units can enter
  the per-user namespaces; syscall/address/namespace filters and
  `NoNewPrivileges` remain enabled.

## v0.10.2 — 2026-12-27

### Fixed

- Allow the helper systemd sandbox to use the `@mount` syscall group so
  `ip netns add`/`ip netns exec` can create and enter per-user network
  namespaces instead of failing with `Operation not permitted`; boot and
  reconcile units both receive the filter.
- Reconcile the host-wide nftables `r3panel-nat` table/chain/masquerade rule
  idempotently and remove stale veth links/partial namespaces before rebuilding
  a user's namespace, avoiding duplicate masquerade rules per user.

## v0.10.1 — 2026-12-27

### Fixed

- Keep a user's default PHP-FPM pool (shared or isolated) and Adminer socket
  map entry when `php_enabled` is true even if the account has no PHP domain.
  Existing database-only, static or app accounts retain passwordless Adminer
  access after upgrading to schema v20; `php_enabled=false` still removes the
  pool and socket entry.

## v0.10.0 — 2026-12-27

### Added

- Schema v20 modular hosting model: package/per-user feature gates
  (`sftp_enabled`, `webdav_enabled`, `ssh_shell_enabled`, `php_enabled`,
  `php_mode`, `max_apps`, `cron_enabled` plus existing count limits),
  first-class `apps`, three-kind `domains` (`php`/`static`/`app`) and
  `domain_path_routes` for sub-path app/static routing. Defaults keep SFTP,
  WebDAV, PHP (shared) and cron enabled, SSH shell disabled, `max_domains`/
  `max_databases` 1, and app hosting disabled (`max_apps` 0).
- Long-running app hosting for Python, Node.js, Lua, binary and custom commands:
  systemd units in the user slice/network namespace, direct-argv execution with
  approved paths, environment JSON, optional TCP port, autostart/enable flags,
  logs, CLI `app add|update|delete|list|start|stop|restart|logs`, API endpoints,
  TUI actions and WebUI Apps page/panel.
- Multi-version PHP support (`GET /v1/php/versions`, `r3panel php versions`),
  global extension baseline installed through apt, hardened per-version
  `/etc/php/<ver>/fpm/conf.d/99-r3panel.ini`, unified
  `/run/php/php<ver>-fpm-<username>.sock` pools, per-domain whitelisted PHP INI
  settings, and isolated per-user FPM masters with private
  `PHP_INI_SCAN_DIR` under `/etc/r3panel/php/<user>-<ver>/conf.d` for approved
  extension toggles.
- Per-user network namespaces/veth/nftables plan and hardened app/PHP units so
  apps can bind local ports and be reverse-proxied by nginx through the
  generated tenant maps; MariaDB listens on the veth subnet and netns DNAT maps
  loopback `127.0.0.1:3306` into it. Boot convergence restores netns/runtime
  state before services.
- Static two-group SSH access (`r3panel-sftp` SFTP chroot and `r3panel-ssh`
  shell group) with helper-managed group membership, nologin/bash shells and
  lock/unlock, replacing per-user `Match User` blocks. `/home` is `0711`
  root:root; homes are `0711` when web-accessible (Nginx can traverse) and
  `0700` otherwise; managed keys live under `/etc/r3panel/ssh/authorized_keys`.
- Data-only nginx route maps (`$r3panel_route`, suffix/kind/proxy/root) with
  longest-prefix precedence for per-domain sub-path static and app targets,
  plus static/PHP/app domain dispatch and WebSocket-capable app proxying.
- WebUI feature gating driven by effective limits (Files/Adminer/Domains/Apps/
  Databases/Cron/SSH visibility), three-kind domain forms with per-domain INI
  settings/extensions and route management, package/override gate fields and
  CLI/TUI/OpenAPI parity coverage.
- Optional `GITHUB_TOKEN` authentication for installer/updater GitHub API
  downloads so CI and high-volume hosts avoid anonymous rate limits.

### Changed

- The WebUI palette now defaults to the Adminer blue-slate user palette for
  login/loading and `/user/...`, avoiding a recolor splash when opening a user
  dashboard. `/root/...` keeps the existing green-slate operator palette,
  loaded only for root views. The user mark/favicon is now a distinct blue
  database-stack icon while root keeps the hexagon mark; root-configured
  `brand_logo` still overrides both default marks.
- Added multi-account browser sessions and an account switcher in the user menu:
  logins are stored under per-account HttpOnly cookies, account cards open in
  new tabs, root accounts appear as separate Root and User cards with distinct
  avatar borders/badges, and Add account opens `/add-account` in a new tab.
  Selected sessions are addressed by `X-R3Panel-Account`; Adminer/Files
  auth_request selects the matching account from the cookie jar.
- Added SVG icons to the WebUI account menu theme options, logout, language,
  account settings, change-password and add-account actions.
- The Adminer wrapper sets `window.AdminerThemeConfig = { showDonationNote: false, showCreateDatabase: false, showLogout: false }`
  before loading the external theme, hiding the account-menu Adminer donation note,
  the database-creation `+` action, and the Adminer logout action in official r3panel
  usage while keeping the theme generic and its branding/token configuration untouched.
- Adminer and Dufs are resolved from their latest GitHub Releases at install and
  update time and verified against the release asset SHA-256 digests; the pinned
  upstream Adminer 6.3.2 / Dufs 0.47.0 versions were removed so security updates
  are picked up automatically. The updater replaces Adminer/Dufs atomically without
  restarting hosted services.

## v0.9.31 — 2026-12-25

### Changed

- Re-created the isolated public `padidnet/adminer-r3panel-theme` project as a
  generic darker dark-slate SolidJS theme under
  `~/Code/padid/adminer-r3panel-theme`; theme CI typechecks/builds, validates
  `adminer.js`/`adminer.css` syntax/markers and auto-publishes rebuilt root
  artifacts on `main` before r3panel consumes them.
- r3panel install/update now download the latest validated `main` theme files
  from GitHub rather than pinning a commit/SHA, and sanity-check theme markers
  before installing them root-owned.
- Removed the r3panel-specific branding/token patch from the wrapper; the
  generic theme is darker by default and the wrapper only emits the external
  nonce script tag plus its existing r3panel-specific guards/defaults.

## v0.9.30 — 2026-12-25

### Changed

- Moved the Adminer theme out of r3panel into the isolated public SolidJS
  repository `padidnet/adminer-r3panel-theme`, with neutral branding/token
  defaults, local UI primitives, generic soft-navigation/adapter logic and CI
  that rebuilds and verifies root `adminer.js` + `adminer.css` on every commit.
  r3panel no longer embeds theme source, build config or generated theme files.
- r3panel now pins the theme to an immutable commit SHA plus SHA-256 hashes of
  `adminer.js`/`adminer.css` in `scripts/install.sh`; install downloads and
  verifies both files server-side, then installs them root-owned. The signed
  updater reads the pins from the staged package, downloads/verifies the theme
  before stopping services, and installs wrapper/JS/CSS atomically with backup
  and rollback.
- The r3panel wrapper supplies r3panel branding (title/subtitle/default logo)
  and panel palette light/dark tokens through `window.AdminerThemeConfig`;
  the theme stays generic and can be used with its neutral defaults elsewhere.
- Removed the r3panel theme Vite build/target, root theme assets and the panel
  TabBar badge extension.

## v0.9.29 — 2026-12-25

### Changed

- Reused the panel's presentational Solid components in the Adminer shell:
  `Logo`, `Avatar`, `Button`, `Badge` and `TabBar` (with optional badge
  support), plus the panel's branding signal and component CSS primitives, so
  the Adminer header, user menu, buttons, badges and structure tabs share the
  same look and implementation. Router/session-bound panel components are not
  imported into the Adminer bundle.
- Replaced the custom header brand mark, user trigger/dropdown styling,
  structure tabs and pagination buttons with the shared panel components and
  classes; kept only Adminer-specific layout/adapter styles.

## v0.9.28 — 2026-12-25

### Changed

- Rewrote the Adminer theme as a typed SolidJS application in
  `web/src/adminer/` built by `web/adminer.vite.config.ts` into root-owned
  `scripts/adminer.js` and `scripts/adminer.css`, sharing the WebUI design
  tokens from `web/src/tokens.css`. The Solid shell mounts the header,
  sidebar, custom dropdowns, structure tabs, Excel-like data explorer and
  pagination, portals native Adminer forms/tables into stable slots, and keeps
  Adminer auth/CSRF/forms/inline scripts and soft GET navigation intact.
- Replaced the giant inline wrapper enhancement heredoc with the thin
  standalone `scripts/adminer-wrapper.php` (installed as `/usr/share/r3panel/index.php`);
  it emits a nonce-protected external `adminer.js` tag and keeps server-side
  permission blocks, auto-login, InnoDB defaults and the 100-row default.
- Wired build/install/update/release/integration/parity for `adminer.js`:
  nginx serves both theme assets auth-gated beside Adminer, and `r3panel
  update` now atomically installs the root-owned Adminer wrapper/JS/CSS with
  backup and rollback.

## v0.9.27 — 2026-12-25

### Changed

- Removed the extra Adminer data-page toolbar and its duplicate all-column
  search field; the existing breadcrumb search field remains the only search
  bar, and the `Add row` button now sits directly beside it.
- Removed Adminer's filter form and query line from data pages so the card
  contains only the Excel-like grid, pagination and compact bulk footer;
  advanced query/filtering stays available from the sidebar SQL/query action.

## v0.9.26 — 2026-12-25

### Changed

- Reworked the Adminer data page into an Excel-like table explorer: removed
  the redundant page title and Data/Structure toolbar/tabs to free space for
  the grid; added a compact toolbar with a visible all-column search field and
  an adjacent `Add row` button; removed the SQL query line and kept advanced
  Columns/Search/Sort behind the Filters toggle; restyled the grid with
  horizontal/vertical grid lines and sticky headers.
- Moved pagination directly under the data grid with a rows-per-page dropdown
  (25/50/100), numbered page buttons with ellipses and Previous/Next arrows;
  the wrapper now defaults table queries to 100 rows.
- Replaced the table-list structure button with a pencil edit-table button
  (opens Adminer's Alter table page) while keeping the table name as the data
  link; table structure pages keep their section tabs without the extra title
  or action toolbar.

## v0.9.25 — 2026-12-25

### Changed

- Replaced the Adminer data-page filter fieldset row with a modern filter
  toolbar: `Filters` toggle (badge for active filters), collapsible advanced
  panel for Columns/Search/Sort controls, compact Rows limit and Apply button.
- Soft-navigation script re-execution no longer tries to redeclare persistent
  Adminer globals: one-time bootstrap constants are skipped, `indexColumns` is
  updated in place, and other top-level `const`/`let` scripts run in isolated
  function scopes. This resolves the repeated `offlineMessage` / `indexColumns`
  redeclaration console errors after soft navigation.

## v0.9.24 — 2026-12-25

### Fixed

- Adminer data pages now render as one cohesive explorer card instead of
  separate filter/query/result cards: compact filter toolbar, SQL query bar,
  grid, compact bulk-action footer and a pagination bar (rows per page
  25/50/100, Previous/Next, row range/page status). Inline Import toggle was
  removed from the data page (Import stays in the sidebar `…` menu); empty
  result pages show a clean card empty state.
- Removed the external adminer.org link from the Adminer logo; added a visible
  `Database:` label beside the custom header database dropdown and removed the
  empty database option from that menu.
- Soft-navigation inline script re-execution now rewrites top-level
  `const`/`let` declarations to `var`, preventing repeated-page
  `SyntaxError: redeclaration of const offlineMessage / indexColumns` errors.

## v0.9.23 — 2026-12-25

### Changed

- Reworked Adminer table pages into a cleaner explorer workspace:
  - page title becomes table name with `Table data` / `Table structure` kicker;
  - Data and Structure are now clear tabs instead of action buttons;
  - Alter table / New item renamed to `Edit table` / `Add row` with clear icons;
  - structure page stacks in tabbed panels for Columns, Indexes, Foreign keys,
    Checks and Triggers with row counts, hidden duplicate headings, empty-state
    messages and clearer actions (`Manage indexes`, `Add foreign key`,
    `Add check`, `Add trigger`);
  - Columns table and data grid share modern sticky-header, bordered-row styling.
- Added a shield icon for Checks tabs and updated docs/parity/integration.

## v0.9.22 — 2026-12-25

### Changed

- Normalized Adminer header control heights/alignment (logo, sidebar toggle,
  custom database selector and user capsule all 34px centered).
- Replaced the search-bar `+` button with a `…` actions menu containing New
  table, New query, Import and Export; removed Import/Export from the
  breadcrumb.
- Right-aligned the jump/search field in the breadcrumb with a search icon.
- Added a modern data grid for table result pages: sticky header row, row
  numbers, zebra rows, aligned numeric columns, hover highlight and clickable
  cells that open the existing Adminer edit page (Enter key supported).

## v0.9.21 — 2026-12-25

### Fixed

- Adminer clicks no longer trigger a full page reload/flicker for normal
  same-origin admin navigation: GET links prefetch on hover/focus and soft
  navigate via fetch + DOMParser + History API, swapping the body DOM
  synchronously, re-running inline Adminer scripts with the current CSP nonce,
  updating sidebar/current-state UI, and restoring scroll on back/forward.
  POST forms, downloads, external links, modifier/middle clicks and hash links
  keep normal browser behavior; non-HTML/unexpected responses fall back to a
  normal load.
- Removed the initial un-enhanced layout flash with an early boot visibility
  guard (with timeout fallback) and added a slim top loading progress bar
  during soft navigation.

## v0.9.20 — 2026-12-25

### Changed

- Moved the custom Adminer database dropdown into the top header beside the
  Adminer logo mark (sidebar now starts with table tools/search).
- Moved Import and Export actions to the end of the breadcrumb row.
- Moved sidebar refresh and `+ New` controls inside the table search field;
  New remains a compact dropdown (New table, New query).
- Gave sidebar table entries borders and shaded surfaces so selections are much
  more visible, with stronger active/hover states.

### Deferred

- Full SPA-style DOM replacement navigation for Adminer links is not enabled;
  see deployment/design notes on script/CSP/history complexity. Normal Adminer
  navigation remains server-rendered and authoritative.

## v0.9.19 — 2026-12-24

### Changed

- Adminer layout redesigned around a **sidebar + table view**: slim top header
  (logo, sidebar toggle, user dropdown), left sidebar with custom database
  dropdown, table search filter, refresh button, `+ New` menu (New table, New
  query, Import, Export), collapsible table list with browse/structure icons,
  and a wider centered main content/table canvas.
- Database and language pickers are now custom dropdown menus backed by
  Adminer's existing native selects and change handlers. Language lives in the
  user dropdown alongside the donation link; Adminer logout remains removed.
- Responsive mobile sidebar becomes an off-canvas drawer with backdrop; desktop
  sidebar can be collapsed and remembers state locally.
- All wrapper enhancement remains root-owned, nonce-bound, same-origin DOM-only
  with no external requests, no eval and no new database access; public theme
  CSS stays self-hosted and asset-free.

## v0.9.18 — 2026-12-24

### Fixed

- Adminer user-menu chevron now lays out as a normal flex item in the capsule
  instead of an absolutely-positioned pseudo-element, keeping it vertically
  centered next to the username.

## v0.9.17 — 2026-12-24

### Changed

- Adminer header cleanup: removed the Adminer name/version labels so the
  logical left-hand context is the database dropdown (with logo mark), centered
  the SQL/Import/Export/Create actions, added measured overflow into a `… More`
  dropdown when items do not fit, and moved language and donation into a
  clickable user dropdown. Removed the Adminer logout button/form.
- Redesigned the table menu into clean table tabs (table name + separate
  structure icon, active state, no duplicated `SELECT` labels) and hid the
  empty "No tables." header entry. Select-page filters now render as compact
  inline toolbar segments, query lines as a highlighted bar, and table/result
  areas as centered card surfaces closer to modern SQL browsers.
- Added header-enhancement script to the root-owned wrapper; all changes remain
  additive over stock upstream Adminer.

## v0.9.16 — 2026-12-24

### Changed

- Reworked the Adminer theme layout into an r3panel-style app shell using CSS
  only over stock upstream Adminer: sticky top header (brand, database selector,
  SQL/Import/Export navigation, horizontal table strip, compact language
  selector and user/logout capsule), centered max-width 1400px content canvas,
  card-style main forms and a responsive wrapping header instead of the dark
  left sidebar.
- Added self-hosted inline SVG mask icons to Adminer header controls,
  navigation links, content action links, table/login lists and logout/user
  capsule, with light/dark theme-aware icons and no external assets.

## v0.9.15 — 2026-12-24

### Fixed

- Isolated admin-only account controls (change role, set password, rename,
  delete, disable, assign package, edit overrides) to the root user-detail tab
  under `/root/<username>/users/<id>`. The `/user/<username>/account` and
  limits tabs now remain self-scoped profile/usage views even when signed in as
  a root account; the admin controls and modals are not rendered there.
- Adminer create-table UX: new tables default to InnoDB (labelled
  `InnoDB (MySQL default)`) instead of the ambiguous `(engine)` placeholder,
  show a short create-table hint, and block submission in the browser when no
  column name is filled, avoiding the confusing `CREATE TABLE name ();` SQL
  error. Stock upstream Adminer remains unmodified.

### Added

- Inline SVG icons for all WebUI navigation items, mobile navigation, account
  detail tabs, and `+` icons on add/create buttons and add-form submits.
- Parity/integration markers for the Adminer create-table hints, default
  engine cookie and validation script.

## v0.9.14 — 2026-12-24

### Added

- Role/username-scoped WebUI routes: root administration lives under
  `/root/<username>/{dashboard,users,users/<id>,packages,jobs,audit,metrics}`
  and hosting account pages under
  `/user/<username>/{files,account,databases,domains,cronjobs,security}`.
  Legacy unprefixed routes redirect to the matching role URL. The root user
  capsule dropdown now has separate clickable **Root** and **User** role
  entries; the session role remains authoritative and URL username/role
  mismatches canonicalize. Role URLs let a root account keep root and user
  views open in separate tabs.
- TUI role view: `v` switches between the root operator screens and a
  read-only user view scoped to the selected hosting account (Dashboard,
  Domains, Databases, Keys, Cron), with the active role shown in the header.

### Fixed

- Adminer table creation no longer shows the misleading “Databases are managed
  from the r3panel panel” message or hides the create-table form; the broad
  form-hiding selector was removed.
- Adminer table actions (create, alter, move, truncate, drop) are enabled in
  the theme and wrapper again; only database creation/deletion and unavailable
  server/user controls are blocked. The wrapper returns `403` for the
  create-database route and database-list drop, while table-context actions
  pass through.
- Tenant MariaDB grants include database-scoped `DROP` so tables can be
  dropped/truncated normally; global `CREATE` remains absent, so
  `CREATE DATABASE` is still denied. Database creation/deletion stay blocked in
  the Adminer UI/wrapper and panel lifecycle. Existing grants converge on the
  next helper run or user update.

## v0.9.13 — 2026-12-24

### Fixed

- Adminer dark-mode table rendering: reset sticky header offset inside
  `.scrollable` tables so headers no longer overlap the first data row, force
  table-header links to inherit the theme text color instead of Adminer's
  bundled dark stylesheet yellow, reset the bundled dark `.icon` invert filter,
  and normalize checked/edited row colors.

## v0.9.12 — 2026-12-24

### Changed

- Root-owned Adminer wrapper now blocks panel-managed/unavailable Adminer
  actions server-side with `403` instead of relying on CSS hiding alone:
  create-database (`database=` without `db=`), privilege/user routes,
  process list/variables/status pages, and POST `drop`, `truncate`, `move`,
  `kill`, `grant` or `revoke` actions. Allowed database/table/schema/SQL,
  import/export and row operations remain available and are still enforced by
  MariaDB's explicit no-`DROP` tenant grants. CSS hiding remains as UI polish.

## v0.9.11 — 2026-12-24

### Changed

- Adminer theme now hides panel-managed/unavailable tenant controls that are
  blocked by MariaDB grants: Create database (link, form and jump entry),
  database drop/truncate/move buttons, database selection checkboxes and empty
  drop footer, Privileges/Process list/Variables/Status server links, Kill
  actions and privilege-edit controls. Normal table DDL/DML, row editing,
  import/export and SQL console remain visible. MariaDB grants remain the
  enforcement boundary.

## v0.9.10 — 2026-12-24

### Changed

- Tenant database grants are now an explicit MariaDB privilege list instead of
  `ALL PRIVILEGES`: tenants can use tables, rows, alter/index/views/routines and
  normal SQL, but lack global `CREATE DATABASE` and database-level `DROP`.
  `DROP DATABASE`, `DROP TABLE` and `TRUNCATE` are denied by MariaDB, keeping
  database deletion in the audited panel/helper workflow. The helper converges
  existing accounts with an idempotent `REVOKE DROP`; the optional per-database
  password account receives the same restricted list.

## v0.9.9 — 2026-12-24

### Added

- Optional normalized `email` field on hosting users (schema v19), exposed as
  `email` in API/presenter JSON and editable by root through
  `PATCH /v1/users/<id>`, `r3panel user add --email`, `r3panel user email`,
  TUI actions, and the Users/Account WebUI. Invalid addresses are rejected and
  an empty value clears the field.
- User-menu **System / Light / Dark** theme selector backed by CSS variables and
  OS `prefers-color-scheme` media rules by default; explicit overrides persist
  in local storage.

### Changed

- User avatars use Gravatar (with `referrerpolicy="no-referrer"` and an
  initials fallback) when an email is set. The panel CSP `img-src` allowlist
  adds `https://secure.gravatar.com` and `https://www.gravatar.com`.
- Updated the self-hosted Adminer CSS theme to mirror the current WebUI palette
  and follow OS light/dark preferences, including dark SQL syntax colors.

## v0.9.8 — 2026-12-24

### Added

- Root-configurable WebUI branding via `r3panel.conf` (`brand_title`,
  `brand_description`, `brand_logo`) and the public read-only
  `GET /v1/branding` endpoint. Defaults are the embedded r3panel SVG data URI
  (`brand_logo` empty), title `r3panel` and description `rock-style control
  panel`; logo values accept a URL-encoded `data:image/...` URI or absolute
  panel path.

### Changed

- Replaced the sidebar/topbar shell with a responsive top header: brand
  logo/title/description on the left, centered navigation with measured
  overflow into a `… More` menu (never a one-item More menu), and a clickable
  display-name/`@username` capsule on the right. The capsule dropdown contains
  account settings, self-service password change and logout; the old in-page
  "Change my password" button and topbar logout were removed.
- Mobile widths now keep the header and show a fixed bottom navigation bar for
  every available panel destination.

## v0.9.7 — 2026-12-24

### Added

- Self-hosted **r3panel Adminer theme** (`scripts/adminer.css`, installed
  root-owned at `/usr/share/r3panel/adminer.css`) using the WebUI palette and
  logo. Stock upstream `adminer.php` stays untouched: Adminer auto-loads the
  stylesheet beside it, nginx serves it only after `/v1/adminer/authorize`,
  and the light-only theme has no external assets or third-party theme
  dependency. Installer, release archive, parity and integration checks cover
  the theme and its unauthenticated 401 response.

## v0.9.6 — 2026-12-24

### Added

- Native SolidJS **Files** page (`/files`) implementing the original upstream
  Dufs built-in UI feature set against the existing Dufs HTTP endpoints:
  breadcrumbs, sortable directory listings, search, upload queue with progress
  and resume, drag/drop files and folders, new file/folder, move/rename,
  delete, download/zip, readonly/edit text view, and image/audio/video/sandboxed
  PDF preview. The Files nav item now stays inside the panel.

### Changed

- Removed the Strata Dufs theme download/patch and `--no-theme` installer flag;
  `R3PANEL_DUFS_ASSETS` is empty so Dufs's unmodified built-in UI remains an
  optional direct-URL fallback.
- Panel CSP now allows `media-src 'self'` and `frame-src 'self'` for native
  audio/video and sandboxed PDF previews.

## v0.9.5 — 2026-12-24

### Changed

- WebUI self-service navigation is now Files (Dufs, opens a new tab with an
  external-arrow indicator), Databases (with an Open database dashboard button
  for Adminer), Domains, Cronjobs, Security (SSH keys + API tokens) and Account
  (profile + limits + bandwidth). Root administration pages are appended after
  the user menus; the old Shortcuts section and sidebar footer are removed.
- Tables use container-query card rows with field labels when their available
  width is narrow, while keeping normal tables on wider screens.
- Added the r3panel logo to the brand/login/favicon and based the light and dark
  UI palette on its `#707F7D` and `#617270` colors.

## v0.9.4 — 2026-12-24

### Added

- ACME HTTP-01 readiness for trusted IP certificates: `r3panel-site.conf`
  serves `/.well-known/acme-challenge/` from root-owned
  `/var/lib/r3panel-acme-www` before host-map routing (so nginx/hosted sites
  stay up), tmpfiles/installer maintain root-owned ACME state/webroot dirs, and
  `/usr/local/sbin/r3panel-acme-deploy` validates and installs renewed
  certificate/key pairs atomically with nginx test/reload and rollback.
  Documentation adds a pinned lego v5.10.3 Let's Encrypt IP-certificate recipe
  and systemd renewal timer (no ACME client is bundled in the panel/helper).

### Fixed

- Dufs Strata theme hides upload/new file/new folder/edit/rename/delete controls
  when Dufs runs without `--auth` (r3panel's nginx `auth_request` model). The
  installer now patches the pinned v1.0.0 bundle with exact-match verification
  so write controls follow `allow_upload`/`allow_delete` and hides the unusable
  Dufs sign-in button; integration checks assert the patched UI.

## v0.9.3 — 2026-12-24

### Added

- `r3panel user add --allow-weak-password` and API
  `allow_weak_password: true` (plus TUI/WebUI forms) explicitly bypass only
  the 12-character password minimum for new legacy/import accounts; the
  override is audited and empty/control-character/over-1024-byte passwords
  remain rejected.

### Fixed

- Reserved OS/service usernames are rejected before password prompting or
  hashing, with a clearer error pointing administrators to `--role root`.
- Dufs and Adminer work again behind the panel HTTPS server: the strict CSP is
  scoped to the static WebUI/API locations instead of being inherited by
  `/files/` and `/adminer/` (Dufs inline UI assets and Adminer's own nonce CSP
  plus auto-login script were being blocked).
- Default self-signed panel certificates now include the host's non-loopback
  IP SANs (so IP-based URLs match a SAN) in addition to hostname/loopback.

## v0.9.1 — 2026-12-23

### Changed

- Version-only release used to exercise the unprivileged `r3panel update
  0.9.1` CLI job and root-helper claim/worker flow on the deployed panel
  instance. No schema, API, WebUI or configuration changes.

## v0.9.2 — 2026-12-24

### Fixed

- Update worker job-result recording failures are no longer silently ignored:
  the worker rolls back/fails if it cannot record `completed`, the failure path
  reports a critical error, and the helper marks an orphaned active job failed
  (`worker_failed`/`spawn_failed`) through a post-exit SQLite reopen instead of
  spawning an unchecked CLI fallback.
- Removed the unused update-marker job-id payload; `/run/r3panel/queue/update.req`
  is now an empty trigger and the target version comes only from validated
  SQLite state.
- Removed redundant post-claim/post-finish update-job re-reads, duplicate
  service-state capture in `r3panel-update`, and the generic `result` local.
- Update claim/finish are single atomic SQLite `UPDATE ... RETURNING` calls;
  request/claim cleanup errors are propagated (or recorded in the audit detail)
  instead of discarded; `queue::request_update` returns `()`; updater
  transaction steps are split into smaller single-purpose functions.
- Shared `control::fail_update_job` now handles control request/helper claim
  failure cleanup consistently; removed the unused `Store::update_job` lookup
  and unused updater mode/rollback globals.

## v0.9.0 — 2026-12-23

### Added

- Unprivileged local update jobs: `r3panel update <version>` validates the
  target, queues one pending `update_jobs` row (schema v18), writes an
  empty `/run/r3panel/queue/update.req` trigger marker and returns the job. The
  existing `r3panel-queue.path` triggers the root helper, which drains tenant
  work, claims the pending job, drops its database handle and runs the signed
  updater worker with fixed argv (`--helper-job <id> --version <version>`).
  `r3panel update status [--json]` shows the latest job; the worker records
  completion/failure, stage, error and backup through
  `r3panel update record`.
- `r3panel-update --helper-job <id> --version <version>` worker mode: skips
  stopping/starting the helper service itself (the root helper stays active),
  drains any late queue requests via the helper's fixed `drain` command, and
  records the terminal job result. Direct `r3panel-update` remains available
  for root-only maintenance/offline packages and explicit rollback.
- Helper service sandbox now permits only the updater artifacts/backups/staging
  it needs (`/usr/local/bin`, `/usr/local/libexec`, `/usr/local/sbin`,
  `/usr/share/r3panel`, `/run/lock`, `/var/tmp`, `/var/backups/r3panel`);
  installer creates `/var/backups/r3panel` (`0700 root:root`) and tmpfiles
  maintains it.
- Integration rehearsal adds an unprivileged `runuser -u r3panel -- r3panel
  update ...` request, waits for the queue-path helper to claim it, checks
  running status and audit transitions, and verifies the worker record/marker
  cleanup without touching hosted-service PIDs.

### Changed

- Schema v18 adds `update_jobs` (one active pending/running job enforced by a
  partial unique index) and OpenAPI `x-r3panel-schema-version` is 18.
- Helper unit tests cover update job claim/marker cleanup/stale marker
  handling; CLI parity tests cover update request/status/record and invalid
  versions/arguments; parity tests assert the helper/CLI/updater wiring.

## v0.8.1 — 2026-12-23

### Changed

- Version-only release to validate the signed `r3panel-update` in-place flow
  from `v0.8.0` on the deployed panel instance. No schema, API, WebUI or
  configuration changes.

## v0.8.0 — 2026-12-23

### Added

- Static operator WebUI built from `web/` with SolidJS, TypeScript and Vite:
  shared components, typed API client generated from OpenAPI, login/session/
  CSRF handling, dashboard, users and per-user account limits/domains/databases/
  cron/SSH keys/tokens, packages, jobs, audit and metrics pages, plus links to
  Dufs and Adminer.
- Release CI builds the WebUI once, publishes `r3panel-web-<version>.tar.gz`
  with SHA-256 and bundles `web/` in target release packages. `install.sh`
  installs static assets to `/usr/share/r3panel/web` (`--web-dir DIR` for local
  builds), adds `Cache-Control`/strict CSP/security headers and serves the SPA
  only on the panel HTTPS server; `uninstall.sh` removes manifest-tracked files.
- WebUI/OpenAPI parity script and Rust snapshot test, plus integration checks
  for static assets, CSP headers, caching and SPA fallback.

### Added — safe signed updates

- New root-only `r3panel-update` (`scripts/update.sh`, installed at
  `/usr/local/sbin/r3panel-update` and shipped in release packages):
  verifies Ed25519-signed `SHA256SUMS` against pinned
  `/etc/r3panel/release-key.pub.pem`, checks SHA-256 and staged versions,
  rejects unsafe archive contents and downgrades, and supports `--dry-run`
  and offline `--package` updates.
- Updates replace only `r3panel`, `r3panel-helper`, the updater and
  `/usr/share/r3panel/web`; they never edit config/nginx/units or restart
  nginx, php-fpm, MariaDB, cron, sshd, Dufs/files units or hosted sites.
- Transaction safety: `flock` serialization, control-plane-only quiesce and
  helper queue drain, root-only `0700` backups under
  `/var/backups/r3panel/updates/`, migration preflight against a state copy,
  atomic binary and zero-downtime-style WebUI replacement, live `init`,
  `/v1/health` verification, automatic rollback on failure, explicit
  `--rollback [--backup DIR]`, five-backup retention and `--purge-data`
  cleanup via manifest `data_dir`.
- Release workflow publishes `SHA256SUMS` and `SHA256SUMS.sig` signed with
  `R3PANEL_RELEASE_SIGNING_KEY` and verified against the committed public key;
  target packages now include `scripts/update.sh` and the pinned public key.
  `scripts/install.sh` installs the updater and trust anchor; `uninstall.sh`
  removes them and purge removes update backups.
- Integration rehearsal covers dry-run, checksum/signature tamper refusal,
  downgrade refusal, successful live update with hosted service PIDs/site
  response unchanged, failed-update automatic rollback, explicit rollback and
  uninstall cleanup.

### Build

- CI adds a Node 22 `web` job (`npm ci`, parity, `tsc --noEmit`, `vite build`)
  and builds the WebUI before integration; Node is build-time only.
- `scripts/ci.sh` syntax-checks `scripts/update.sh`; Rust parity tests cover
  updater wiring, release signing and the no-hosted-service-restart contract.

## v0.7.0 — 2026-12-20

### Added

- Cron execution now enters the user's standard systemd slice without a custom
  scheduler daemon or per-job unit files:
  - helper renders one root-owned `/etc/cron.d/r3panel` include
    (`cron_include`) and invokes `systemd-run` (`systemd_run_bin`) with a fixed
    argv for transient `r3panel-cron-<uid>-<job>.service` units in
    `user-<uid>.slice` as the tenant uid, with working directory and
    `HOME`/`USER`/`LOGNAME`;
  - root-owned per-job wrappers keep `timeout(1)`, `ulimit -v`, and timestamped
    logs under `/home/<username>/logs/cron/<job>.log`;
  - duplicate active starts are ignored, `--collect` forgets finished units,
    boot/reconcile recreate volatile wrappers and the include, stop removes
    schedule lines/wrappers, delete/rename clean up, and uninstall removes the
    include;
  - first creation of the include clears legacy per-user crontabs so upgrades
    do not double-run jobs. `crontab_bin` remains for legacy cleanup.
- Active-slice limit changes are applied safely via `systemctl daemon-reload`
  plus runtime property updates to an already-active slice; clearing every
  limit removes the slice drop-in and resets kernel controls.
- Integration now verifies:
  - an actual cron tick starts the transient job unit inside
    `user-<uid>.slice` with log output and exit status;
  - an SFTP session's sshd process joins the standard user slice;
  - a second live limit update changes kernel `cpu.max`, `memory.max` and
    `pids.max`, then clearing all limits resets them to `max`.
- Added config keys `cron_include` and `systemd_run_bin` with installer/docs/
  parser parity (39 config keys).

### Changed

- README/design/security/audit documentation updated for cron slice dispatch and
  the intentional PHP-FPM scope decision (ADR-059): shared per-version PHP-FPM
  masters remain the dense-host default with per-pool limits; per-user PHP
  masters and a second enforcement backend are not added to core. Larger
  isolation needs remain external (CloudLinux LVE, containers/VMs, or more
  hosts).
- `TODO.md` follow-ups for cron, live update/clear, SFTP slice membership and
  scope decisions are completed; release/deploy tracking remains explicit.

## v0.6.0 — 2026-12-19

### Changed

- Replaced custom helper-generated `r3panel-user-<username>.slice` units with
  systemd's standard per-user slice drop-ins:
  - `/etc/systemd/system/user-<uid>.slice.d/50-r3panel.conf` carries
    `CPUQuota`, `MemoryMax` (+ `MemorySwapMax=0`), `IOWeight` and `TasksMax`
    using the stable numeric UID, so username renames do not move limits.
  - `r3panel-dufs@<username>.service` and `r3panel-files@<username>.service`
    receive small root-owned per-instance drop-ins setting
    `Slice=user-<uid>.slice`; installed unit templates no longer hard-code a
    custom slice.
  - Clearing all slice limits removes the slice drop-in; deleted users' drop-ins
    are removed. Reconcile and uninstall prune legacy v0.5.0 custom slice files
    and remove only r3panel-owned `50-r3panel.conf` files/empty generated
    directories, leaving unrelated operator drop-ins untouched.
  - Helper runs one `systemctl daemon-reload` per changed reconcile and
    try-restarts only per-user file units whose `Slice=` drop-in changed.
  - Standard `user-<uid>.slice` means SSH/SFTP sessions managed by
    `pam_systemd` share the same limits automatically on standard systemd hosts.
    Shared PHP-FPM masters and cron jobs remain outside the per-user slice and
    are documented as such.
- Integration now asserts the generated drop-ins, legacy slice removal, Dufs
  process cgroup membership, kernel cgroup v2 values (`cpu.max`, `memory.max`,
  `memory.swap.max`, `pids.max`) and uninstall cleanup.

### Documentation

- Updated deployment, design, security and audit documentation plus added
  `TODO.md` with the follow-up isolation backlog.

## v0.5.0 — 2026-12-17

### Added

- Observability metrics on existing JSON `/v1/metrics` and Prometheus
  `/v1/metrics/prometheus` endpoints:
  - in-process API request counters by matched route pattern, method and status,
    plus API failure counters (4xx/5xx);
  - persisted helper run/failure counters, consecutive failures and last
    run/success timestamps (`helper_state`, schema v17);
  - helper queue/active-rename gauges, user lifecycle-state gauges, domain
    verification-status gauges and monthly bandwidth used/limited-user gauges.
  JSON metrics remain root-only; Prometheus remains aggregate/label-bounded with
  no raw paths/usernames/secrets.
- Per-user resource isolation policy on packages and overrides:
  - `cpu_quota_percent`, `memory_limit_mb`, `io_weight`, `max_processes` generate
    root-owned per-user systemd slices (`r3panel-user-<username>.slice`) applied
    to the user's Dufs and files-proxy services; helper daemon-reloads and
    restarts running file units on limit changes, and removes slices on
    delete/uninstall;
  - `bandwidth_rate_kbps` drives a generated nginx `$r3panel_rate` map and
    `limit_rate` HTTP response shaping for hosted sites.
- CLI/TUI/API/OpenAPI parity for new package/override fields, plus integration
  rehearsal for live slice limits and shaped downloads.

### Changed

- Schema v17 adds resource-policy columns and the helper observability row;
  existing schema v16 data migrates in place.

### Documentation

- Documented metrics semantics (API counters in-process, helper counters
  persisted, public Prometheus boundaries), cgroup slice coverage and cleanup,
  nginx rate-shaping limits, and the shared PHP-FPM/cron limitation.

## v0.4.0 — 2026-12-16

### Added

- Scoped API tokens for third-party automation (schema v16, `api_tokens`):
  per-user `r3t_...` secrets shown once, stored only as SHA-256 hashes, with
  labels, optional expiry, last-used metadata, immediate revocation and audit
  events (`token.create`/`token.revoke`).
- Explicit capability scopes: `files:read`/`files:write`,
  `account:read`/`account:write`, and `admin:read`/`admin:write`; normal
  account root/self authorization still applies in addition.
- Token management API under `POST/GET /v1/auth/tokens` and
  `DELETE /v1/auth/tokens/<id>` (password session + CSRF only), plus local
  root CLI `r3panel token list|add|revoke`.
- JSON API token auth via `Authorization: Bearer` (or Basic
  `username:<token>`), with CSRF skipped only for token-authenticated requests;
  tokens cannot manage tokens, log out sessions or change passwords.
- Dufs HTTP API/WebDAV automation auth through the existing nginx
  `auth_request`: `files:read` allows GET/HEAD/OPTIONS/PROPFIND and
  `files:write` allows mutating methods; WebDAV clients can use Basic
  `username:<token>` and curl/API clients can use Bearer. nginx forwards the
  original method via `X-Original-Method`, and scoped tokens are still checked
  against ownership before credentials are stripped before Dufs.
- OpenAPI schemas/security for token routes, `bearerAuth`, `TokenId`, and
  expanded token-auth documentation.

### Documentation

- Documented cPanel-style separation from session/password auth, minimal scope
  model, Dufs/WebDAV token usage, schema v16, security invariants and audit
  evidence.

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
