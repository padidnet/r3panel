# r3panel TODO

Focused resource-isolation and operational follow-ups. Keep this list short:
each item is a concrete change, not a framework.

## Done — root dashboard version checks and background updates

- [x] Root dashboard shows current/latest r3panel version, check state,
  update availability and live update job progress/stage/status. Root-only
  API/CLI/TUI parity actions queue helper-backed `update check` and signed
  `update` jobs via empty markers; helper executes fixed
  `r3panel-update --check-latest`/`--helper-job` paths; schema v21 stores the
  singleton `update_check` row; updater records in-progress stages.

## Done in v0.6.0 — standard systemd user-slice drop-ins

- [x] Replace custom `r3panel-user-<username>.slice` units with systemd's
      standard `/etc/systemd/system/user-<uid>.slice.d/50-r3panel.conf`.
- [x] Derive the slice path from the stable numeric UID (`users.id`) so username
      renames do not move limits.
- [x] Map `cpu_quota_percent` → `CPUQuota`, `memory_limit_mb` → `MemoryMax` +
      `MemorySwapMax=0`, `io_weight` → `IOWeight`, `max_processes` → `TasksMax`;
      omit zero limits and remove the drop-in when all are cleared.
- [x] Place `r3panel-dufs@<username>.service` and
      `r3panel-files@<username>.service` in `user-<uid>.slice` via per-instance
      `[Service] Slice=` drop-ins; remove hard-coded custom `Slice=` from the
      installed templates.
- [x] Reconcile incrementally: write only changed drop-ins, one
      `systemctl daemon-reload`, try-restart only units whose `Slice=` drop-in
      changed.
- [x] Prune legacy v0.5.0 `r3panel-user-*.slice` files and stale r3panel-owned
      `50-r3panel.conf` files/directories without touching unrelated operator
      drop-ins; do the same in uninstall.
- [x] Update helper/integration tests and docs/design/security/audit/changelog.
- [x] Verify in integration: drop-in contents, Dufs cgroup membership via
      `/proc/<pid>/cgroup`, and kernel cgroup v2 values (`cpu.max`, `memory.max`,
      `memory.swap.max`, `pids.max`).

## Next — release/deploy the standard slice change

- [x] Run full `./scripts/ci.sh` and GitHub CI (including real integration).
- [x] Tag/release `v0.6.0` and verify release checksums.
- [x] Upgrade the test server preserving config and verify live `user-<uid>.slice`
      limits, legacy slice cleanup, helper metrics, and uninstall behavior.

## Done in v0.7.0 — cron slice dispatch and live isolation verification

- [x] **Cron coverage:** removed tenant command execution from `cron.service`;
      helper renders one root-owned `/etc/cron.d/r3panel` include and fixed
      `systemd-run` transient units (`r3panel-cron-<uid>-<job>.service`) inside
      `user-<uid>.slice` as the tenant uid, with no per-job persistent unit
      files and no duplicate active runs.
- [x] Root-owned per-job wrappers keep `timeout(1)`, `ulimit -v` and logs;
      boot/reconcile recreate wrappers and include; stop/delete/rename and
      uninstall clean up schedule state; first include creation clears legacy
      per-user crontabs.
- [x] Add `cron_include` and `systemd_run_bin` config keys with installer,
      parser, docs-template and parity updates (39 keys).
- [x] **Live limit-change assertion:** integration now changes limits a second
      time on the active slice, checks kernel `cpu.max`/`memory.max`/`pids.max`,
      then clears all limits, removes the slice drop-in, and checks the kernel
      controls return to `max`.
- [x] **SSH/SFTP slice assertion:** integration holds an SFTP session open and
      verifies its server process cgroup is under `user-<uid>.slice`.
- [x] **PHP-FPM decision:** keep shared per-version PHP-FPM masters with
      per-user pools as the dense-host default; no per-user PHP masters in core,
      no fake full-PHP guarantee. Stronger isolation is external (CloudLinux LVE,
      containers/VMs, or separate hosts). Recorded in ADR-059.
- [x] **Backend capability reporting decision:** the only built-in backend is
      the stock-Linux systemd backend; no backend switch/config framework or
      status/OpenAPI capability surface is added until a second backend exists.
      Current coverage is stated explicitly in docs and audit.
- [x] **Fleet scaling:** keep r3panel a single-host local control plane; scale
      dense fleets by sharding tenants across independently managed hosts rather
      than adding multi-server orchestration or per-user PHP masters to core.

## Done in v0.7.0 — release/deploy

- [x] Run full `./scripts/ci.sh` and GitHub CI (including real integration).
- [x] Tag/release `v0.7.0` and verify release checksums.
- [x] Upgrade the test server preserving config and verify cron slice dispatch
      configuration, live limit update/clear integration, SFTP slice membership
      and helper metrics.


## Done — static WebUI foundation

- [x] SolidJS/TypeScript/Vite static build in `web/` with shared components,
      typed API client from OpenAPI and strict CSP-compatible markup.
- [x] Checked-in `web/openapi.json` snapshot with Rust parity test; generated
      `api-types.d.ts`; WebUI action manifest parity against OpenAPI.
- [x] Installer installs `/usr/share/r3panel/web` (including `--web-dir`),
      nginx panel-only static serving with cache headers/CSP/security headers
      and SPA fallback; uninstaller removes assets via manifest.
- [x] CI/release build the WebUI with Node 22 and locked npm dependencies;
      release publishes `r3panel-web-<version>.tar.gz` + SHA-256 and embeds the
      static build in target packages.
- [x] Integration assertions for static assets, headers, caching, deep links
      and uninstall cleanup.


## Done — safe signed update flow

- [x] Add root-only `r3panel-update` (`scripts/update.sh`) with `flock`,
      pinned Ed25519 `SHA256SUMS.sig` verification, SHA-256 package check,
      hardened extraction, version matching and downgrade refusal.
- [x] Support HTTPS `--version` downloads, signed local `--package` bundles,
      `--dry-run`, `--rollback [--backup DIR]`, automatic rollback and root-only
      backup retention under `/var/backups/r3panel/updates`.
- [x] Stop/drain only r3panel control-plane units; back up config/state/binaries/
      web; preflight migrations on a state copy; install binaries/updater/static
      WebUI atomically; run live `init`; verify `/v1/health`; never touch or
      restart nginx, php-fpm, MariaDB, cron, sshd, Dufs/files or hosted sites.
- [x] Wire installer (updater + pinned key + manifest/data_dir), uninstaller
      (`--purge-data` removes update backups), release workflow (`SHA256SUMS` +
      `SHA256SUMS.sig` signed via `R3PANEL_RELEASE_SIGNING_KEY`, verified
      against pinned key, target packages include updater/key), CI syntax and
      Rust parity tests.
- [x] Integration rehearsal: dry-run, tampered package, bad signature,
      downgrade refusal, successful live update with unchanged nginx/PHP/
      MariaDB/cron/sshd/Dufs PIDs and site response, failed-update rollback,
      explicit rollback, backup contents/modes and uninstall cleanup.

## Done — v0.8.0/v0.8.1 release and live update verification

- [x] GitHub CI (`web`, `check`, `deps`, root `integration` with signed
      updater rehearsal) passed on main before tagging.
- [x] Configured `R3PANEL_RELEASE_SIGNING_KEY`; `v0.8.0` release assets,
      `SHA256SUMS` and `SHA256SUMS.sig` verified against the pinned key.
- [x] Deployed `v0.8.0` to `botsaz-pizza` from the release package via
      `scripts/install.sh --no-packages`; config preserved, WebUI/CSP/cache
      served, updater and pinned key installed, hosted service PIDs unchanged.
- [x] Released `v0.8.1` and verified the signed in-place updater on
      `botsaz-pizza`: dry-run then `r3panel-update --version 0.8.1` updated
      `0.8.0 -> 0.8.1` with `/v1/health` ok, config unchanged, root-only backup
      created, and nginx/php-fpm/MariaDB/cron/sshd PIDs unchanged; downgrade
      refusal also verified.

## Done — v0.9.0 CLI/helper update job flow and v0.9.1 live verification

- [x] Schema v18 `update_jobs` + `r3panel update <version>` unprivileged job
      CLI (`status`, helper-only `record`); empty trigger marker triggers the
      root helper, which validates/claims the job, drops its DB handle and runs
      `r3panel-update --helper-job ID --version V`; worker records result.
- [x] Helper `reconcile`/`drain` split and helper-job worker mode (does not
      stop itself, drains late queue via `drain`, records success/rolled-back
      failure); helper sandbox ReadWritePaths covers fixed updater paths;
      installer creates `/var/backups/r3panel` and tmpfiles maintains it.
- [x] CI green including real root integration (unprivileged CLI job →
      queue path → helper claim/running status → worker record/audit/marker
      cleanup + direct updater dry-run/tamper/signature/downgrade/update/rollback).
- [x] Local systemd sandbox E2E verified helper success job and failing job
      automatic rollback; release `v0.9.0` published and signed.
- [x] Deployed `v0.9.0` to `botsaz-pizza` via release `scripts/install.sh
      --no-packages`; config preserved, schema migrated 17→18, helper unit
      sandbox updated, hosted service PIDs unchanged.
- [x] Released `v0.9.1` and updated `botsaz-pizza` with `r3panel update 0.9.1`:
      root CLI created unprivileged job id 1 (`pending`) and marker; queue path
      started helper; job went `claimed/running` then `completed`; server now
      `0.9.1`, `/v1/health` ok, config unchanged, hosted service PIDs unchanged,
      root-only backup retained, audit rows `update.request`,
      `update.helper.start`, `update.complete`.

## Done — v0.9.2 release and live verification

- [x] Bumped to `0.9.2`, moved changelog entries, passed local CI/web checks.
- [x] Tagged `v0.9.2`; release workflow built and signed all assets; verified
      `SHA256SUMS.sig` with the pinned public key and tarball SHA-256.
- [x] Updated `botsaz-pizza` via `r3panel update 0.9.2`: job id 2 went
      `pending` → `claimed/running` → `completed`; version/helper now `0.9.2`,
      `/v1/health` ok, schema 18, config unchanged, hosted service PIDs
      unchanged, root-only backup retained at
      `/var/backups/r3panel/updates/20261224T123913Z-0.9.1-to-0.9.2`.

## Done — v0.9.3 route CSP, weak-password override and live verification

- [x] Added `user add --allow-weak-password` / API `allow_weak_password: true`
      (CLI/API/TUI/WebUI parity) that explicitly bypasses only the 12-character
      minimum for a new account; override is audited and empty, newline/NUL or
      >1024-byte passwords stay rejected. Default and password-change policy
      remains 12 characters.
- [x] Reserved OS/service usernames are rejected before password prompting or
      hashing with a message pointing administrators to `--role root`.
- [x] Scoped the strict panel CSP to static WebUI/API locations so `/files/`
      and `/adminer/` no longer inherit it; Dufs inline UI and Adminer's
      nonce-CSP auto-login script work again.
- [x] Default self-signed installer cert now includes non-loopback host IP SANs.
- [x] Released `v0.9.3` signed artifacts; verified `SHA256SUMS.sig` with the
      pinned key and tarball SHA-256.
- [x] Synced the nginx CSP/cert changes on `botsaz-pizza` (backup at
      `/root/r3panel-tls-before-san-fix`; config pre-change copies in `/tmp`),
      regenerated panel cert with IP SAN `85.17.118.197` (still self-signed),
      and reloaded nginx gracefully with no hosted-service PID changes.
- [x] Updated `botsaz-pizza` via `r3panel update 0.9.3`: job id 3 went
      `pending` -> `claimed/running` -> `completed`; versions/helper now `0.9.3`,
      `/v1/health` ok, schema 18, config sha unchanged, hosted PIDs unchanged
      (`nginx=679937`, `php8.2-fpm=657`, `mariadb=797`, `cron=642`, `ssh=751`),
      root-only backup retained at
      `/var/backups/r3panel/updates/20261224T130930Z-0.9.2-to-0.9.3`.
- [x] Live verification with a temporary session (deleted afterward): Dufs
      `/files/owner/` 200 with 4 scripts and no blocking CSP; Adminer
      `/adminer/owner/` login page has inline auto-submit script with matching
      nonce, POST returns 303 `?server=localhost&username=owner`, and database
      page returns 200 `Select database - Adminer`; unauthenticated `/files/`
      and `/adminer/` remain 401.
- [x] Note: `r3panel update` intentionally does not edit nginx/cert files; the
      live nginx and cert changes were applied separately and match the
      updated installer for future installs.

## Done — trusted Let's Encrypt IP cert and Dufs theme write controls

- [x] Added ACME HTTP-01 challenge routing before host-map routing in
      `r3panel-site.conf`, root-owned `/var/lib/r3panel-acme` +
      `/var/lib/r3panel-acme-www` dirs/tmpfiles, and `scripts/acme-deploy.sh`
      installed as `/usr/local/sbin/r3panel-acme-deploy` (validates pair,
      atomic install, `nginx -t`, reload, rollback). Release packages include
      the hook; docs add pinned lego v5.10.3 IP-cert recipe + renewal timer.
- [x] On `botsaz-pizza`: installed static lego 5.10.3, obtained a trusted
      Let's Encrypt IP certificate for `85.17.118.197` (`shortlived` profile,
      issuer `YE1`, SAN `IP:85.17.118.197`, expires 2026-12-31 04:35 UTC),
      installed via deploy hook, and enabled `r3panel-acme-renew.timer`
      (oneshot service verified `Result=success`, renewal skipped until due).
      Public `https://85.17.118.197:8443/` returns `200` with
      `ssl_verify_result=0`; old self-signed cert backed up under
      `/root/r3panel-tls-before-letsencrypt`.
- [x] Fixed Dufs Strata v1.0.0 theme write UI: the bundle gated upload/new
      file/new folder/edit/rename/delete on Dufs `user` from `--auth`, but
      r3panel uses nginx `auth_request` with Dufs `auth:false,user:null`.
      Installer now applies two exact-match verified replacements so write
      controls follow `allow_upload`/`allow_delete` and hides the unusable
      Dufs sign-in button; live theme patched and Dufs restarted (backup at
      `/root/dufs-strata-index.before-write-fix`). Integration test asserts the
      patched UI and ACME challenge route.
- [x] Committed as `7a184ab`; local `scripts/ci.sh` and GitHub CI
      `51604241330` passed (`web`, `check`, `deps`, `integration`).

## Done — v0.9.7 self-hosted Adminer theme and live verification

- [x] Added `scripts/adminer.css` (`r3panel-theme-adminer`) using the WebUI
      palette/logo and light-only styling; stock `adminer.php` stays untouched
      and Adminer auto-loads the root-owned file beside it.
- [x] Wired the theme into `scripts/install.sh`, release packages, docs,
      parity assertions and integration checks (authenticated CSS 200 matching
      the source, unauthenticated 401, dark stylesheet suppressed).
- [x] Committed as `b354f47`; local `scripts/ci.sh`, web checks and GitHub CI
      `51618526782` passed (`web`, `check`, `deps`, `integration`). Released
      `v0.9.7`; verified signed `SHA256SUMS.sig` with the pinned key and the
      target package containing `scripts/adminer.css`.
- [x] Installed `/usr/share/r3panel/adminer.css` root-owned `0644` on
      `botsaz-pizza` (recorded in the install manifest) and updated via
      `r3panel update 0.9.7`: job id 7 went `pending` → `running` →
      `completed`; versions/helper now `0.9.7`, `/v1/health` ok, config hash
      unchanged, ACME renewal timer active, hosted PIDs unchanged
      (`nginx=679937`, `php8.2-fpm=657`, `mariadb=797`, `cron=642`, `ssh=751`),
      backup retained at
      `/var/backups/r3panel/updates/20261224T155611Z-0.9.6-to-0.9.7`.
- [x] Live verification with a temporary session (removed afterward): Adminer
      emits `default.css` plus `adminer.css?v=...` (no bundled dark
      stylesheet), authenticated theme CSS returns 200 with matching hash and
      `root:root 0644`, and unauthenticated `/adminer/<user>/adminer.css` and
      `/adminer/<user>/` return 401.

## Done — v0.9.8 responsive header, user menu and root branding

- [x] Added root config branding keys (`brand_title`, `brand_description`,
      `brand_logo`) with embedded r3panel SVG data-URI default and public
      `GET /v1/branding`; installer template, docs, parity and API/config tests
      updated.
- [x] Rebuilt the WebUI shell as a top header with brand, measured centered
      navigation overflowing into `… More` (minimum two hidden items), user
      capsule dropdown (display name/`@username`, account, password change,
      logout), and mobile bottom navigation. Self password change moved from
      the Account page into the user menu.
- [x] Committed as `4b4046f` (+ integration readiness fix `7090902`); local
      checks and GitHub CI `51623285800` passed (`web`, `check`, `deps`,
      `integration`). Released `v0.9.8`; verified signed `SHA256SUMS.sig` and
      web/target packages.
- [x] Updated `botsaz-pizza` via `r3panel update 0.9.8`: job id 8 completed,
      backup `/var/backups/r3panel/updates/20261224T162451Z-0.9.7-to-0.9.8`,
      versions/helper now `0.9.8`, `/v1/health` ok, config hash unchanged,
      ACME timer active, hosted PIDs unchanged (`nginx=679937`,
      `php8.2-fpm=657`, `mariadb=797`, `cron=642`, `ssh=751`). Verified public
      `/v1/branding` defaults (`r3panel` / `rock-style control panel` /
      embedded SVG data URI) and the new header/user-menu/mobile-nav asset
      strings served from the panel.
- [x] Live config uses built-in brand defaults; root can add `brand_title`,
      `brand_description`, `brand_logo` to `/etc/r3panel/r3panel.conf` and
      restart `r3panel.service` to override them (updater intentionally does
      not edit config; fresh installs/installer upgrades include the keys).

## Done — v0.9.9 user email/Gravatar, OS themes and Adminer dark mode

- [x] Added schema v19 optional user email (normalized lowercase/validated,
  empty clears) across store/control/API/CLI/TUI/WebUI, with Users/Account
  fields and Gravatar avatars using an initials fallback and no-referrer.
- [x] Added CSS-variable OS `prefers-color-scheme` light/dark themes plus a
  persisted System/Light/Dark switcher in the user menu, and updated the
  Adminer theme with matching light/dark palette and SQL syntax variables.
- [x] Updated CSP allowlist for Gravatar, schema/migration/config docs, API
  snapshot/types, parity/action tests, integration checks and changelog.
- [x] Committed as `36aa6e8` (+ integration schema fixture fix `81db780`);
  local checks and GitHub CI `51629537172` passed (`web`, `check`, `deps`,
  `integration`). Released `v0.9.9`; verified signed `SHA256SUMS.sig` and
  target/web packages.
- [x] Updated `botsaz-pizza` manually for host assets (updater intentionally
  leaves them alone): installed release `adminer.css` root-owned `0644` and
  added Gravatar hosts to `/etc/nginx/r3panel/security-headers.conf` with
  backup `/root/r3panel-security-headers.before-gravatar`; `nginx -t` + graceful
  reload. Updated via `r3panel update 0.9.9`: job id 9 completed, backup
  `/var/backups/r3panel/updates/20261224T170325Z-0.9.8-to-0.9.9`, schema
  migrated 18→19, versions/helper `0.9.9`, `/v1/health` ok, config hash
  unchanged, ACME timer active, hosted PIDs unchanged (`nginx=679937`,
  `php8.2-fpm=657`, `mariadb=797`, `cron=642`, `ssh=751`).
- [x] Live verification: panel CSP allows Gravatar, built assets contain the
  theme switcher/Gravatar/email controls and dark media CSS, `/v1/branding`
  defaults intact, `/v1/auth/me` includes empty `email`, and Adminer emits
  bundled `dark.css` (media) before the updated custom `adminer.css` with dark
  `prefers-color-scheme` palette (`401` unauthenticated).

## Done — v0.9.10 tenant database grants without DROP

- [x] Replaced tenant `GRANT ALL PRIVILEGES ON db.*` with an explicit list
  (SELECT/INSERT/UPDATE/DELETE/CREATE/REFERENCES/INDEX/ALTER/temp tables/locks/
  EXECUTE/views/routines/EVENT/TRIGGER/DELETE HISTORY) plus idempotent
  `REVOKE DROP` for both unix_socket and optional password database accounts.
- [x] Updated helper/plan tests, docs, security/audit notes and integration
  checks verifying DROP TABLE/TRUNCATE/DROP DATABASE/CREATE DATABASE denial and
  normal table/alter/index SQL.
- [x] Committed as `3e31c45`; GitHub CI `51632702856` passed (`web`, `check`,
  `deps`, `integration`). Released `v0.9.10`; verified signed release checksums.
- [x] Updated `botsaz-pizza` via `r3panel update 0.9.10`: job id 10 completed,
  backup `/var/backups/r3panel/updates/20261224T172243Z-0.9.9-to-0.9.10`,
  versions/helper `0.9.10`, `/v1/health` ok, config hash unchanged, hosted PIDs
  unchanged. Tightened existing `test@localhost` grant on `test_test` to the
  explicit privilege list without `DROP` (helper reconcile is queue-driven);
  verified live `DROP TABLE`/`TRUNCATE`/`DROP DATABASE`/`CREATE DATABASE` are
  denied while CREATE/INSERT/ALTER/index work. Removed the temporary probe
  table; `test_test` remains intact.

## Done — v0.9.11 hide unavailable Adminer controls

- [x] Added CSS rules in `scripts/adminer.css` to hide Create database (link,
  form and jump entry), drop/truncate/move database/table actions, database
  selection checkboxes/drop footer, Privileges/Process list/Variables/Status
  server links, Kill actions and privilege-edit controls while keeping allowed
  SQL/schema/row/import/export actions visible.
- [x] Added parity/integration assertions and deployment notes; MariaDB grants
  remain the security boundary (UI hiding is cosmetic).
- [x] Committed as `20991bc`; CI `51640003154` passed including integration.
  Released `v0.9.11` with signed artifacts verified.
- [x] Installed the updated `adminer.css` root-owned `0644` on `botsaz-pizza`
  and updated via `r3panel update 0.9.11` (job id 11 completed, backup
  `/var/backups/r3panel/updates/20261224T180833Z-0.9.10-to-0.9.11`, config
  hash unchanged, hosted PIDs unchanged, health ok, ACME timer active).
  Verified the served stylesheet contains the hide rules; cleaned up temporary
  session/probe table.

## Done — v0.9.12 server-side Adminer action guard

- [x] Extended the root-owned Adminer wrapper to return `403` for create
  database (`database=` without `db=`), privileges/user, processlist,
  variables/status routes and POST `drop`/`truncate`/`move`/`kill`/`grant`/
  `revoke`; allowed db/table/schema/SQL/import/export/row operations remain.
- [x] Added parity markers, integration 403/200 checks and deployment/security
  docs; CSS hiding remains UI polish while wrapper+MariaDB grants enforce.
- [x] Committed as `330565a` (plus CI rerun commit `ef88415` after an unrelated
  runner apt hang); CI `51645015020` passed including integration. Released
  `v0.9.12` with signed artifacts verified.
- [x] Installed the updated root-owned `/usr/share/r3panel/index.php` wrapper
  on `botsaz-pizza` (backup
  `/root/r3panel-adminer-wrapper.before-action-guard`) and updated via
  `r3panel update 0.9.12`: job id 12 completed, backup
  `/var/backups/r3panel/updates/20261224T184113Z-0.9.11-to-0.9.12`, config
  unchanged, hosted PIDs unchanged, health ok, ACME timer active. Live checks:
  blocked GET routes and POST actions return `403` with the wrapper message,
  while database/alter/create-table/SQL/select pages return `200` with a
  logged-in Adminer session; temporary session/probe table cleaned up.

## Done — v0.9.13 fix Adminer dark table rendering

- [x] Fixed `.scrollable thead` sticky `top: 0` to stop header/first-row overlap.
- [x] Overrode bundled dark.css `thead th a` yellow links, `.icon` invert filter,
  checked-row hover and edit-fields hover colors with r3panel theme tokens.
- [x] Added parity markers; released/deployed updated `adminer.css`.
- [x] Committed as `4684dd2`; CI `51646396628` passed including integration.
  Released `v0.9.13` with signed assets verified. Installed `adminer.css`
  root-owned `0644` on `botsaz-pizza` and updated via `r3panel update 0.9.13`
  (job id 13 completed, backup
  `/var/backups/r3panel/updates/20261224T185047Z-0.9.12-to-0.9.13`, config
  unchanged, hosted PIDs unchanged, health ok); verified served CSS contains
  `.scrollable thead`, `thead th a`, and `filter: none` fixes.


## Done — v0.9.14 role routes, Adminer table actions, TUI role view

- [x] Fixed Adminer create-table form: removed the broad CSS form/message
      selector and misleading wording; kept database create/delete hidden.
- [x] Relaxed Adminer CSS/wrapper so table create/alter/move/truncate/drop are
      allowed; wrapper blocks only database creation/deletion plus server/user
      administration actions (`403`). Restored database-scoped MariaDB `DROP`
      so table DDL works; global `CREATE` remains denied.
- [x] Added WebUI `/{root|user}/{username}/...` role routes, legacy redirects,
      session/URL canonicalization, role-scoped navigation, role-aware internal
      links/Files URLs, and clickable Root/User entries in the root dropdown.
- [x] Added TUI `v` role switch with read-only tenant view scoped to the
      selected account and role indicator.
- [x] Updated docs/parity/integration tests; version bumped to 0.9.14.
- [x] CI run `51650897811` passed on main `5cbccc0`; released signed
      **v0.9.14** after release workflow `51651443013` passed. Installed
      root-owned wrapper `0644` (`c1266ec3…`), `adminer.css` `0644`
      (`0617075b…`) and ran `r3panel update 0.9.14` on `botsaz-pizza`
      (job 14 completed, backup
      `/var/backups/r3panel/updates/20261224T192131Z-0.9.13-to-0.9.14`).
      Verified health ok, config hash and hosted PIDs unchanged, ACME timer
      active, role-prefixed SPA routes serve `index.html`, Adminer create-table
      and table-drop POSTs work, table SQL DDL works as `test`, `CREATE
      DATABASE` is denied, Adminer create-database/database-list-drop return
      `403`, and existing `test` grant includes database-scoped `DROP`.


## Done — v0.9.15 scope isolation, icons, Adminer create-table UX

- [x] Root user-role `/user/<username>/account` and limits tabs no longer show
      admin account actions/modals; admin controls remain only on
      `/root/<username>/users/<id>` (explicit `admin` prop, not session role).
- [x] Added self-hosted inline SVG icons to desktop/mobile nav, account detail
      tabs, and `+` icons on all add/create buttons and add-form submits.
- [x] Adminer new-table page defaults to InnoDB (`InnoDB (MySQL default)`),
      adds a create-table hint and client-side empty-column validation to avoid
      `CREATE TABLE name ();` errors.
- [x] Updated docs/parity/integration markers; version bumped to 0.9.15.
- [x] CI run `51656801303` passed on main `91506db`; release workflow
      `51657228633` published signed **v0.9.15**. Installed root-owned wrapper
      `0644` (`d8e6e7f2…`), `adminer.css` `0644` (`03f8eadd…`) and ran
      `r3panel update 0.9.15` on `botsaz-pizza` (job 15 completed, backup
      `/var/backups/r3panel/updates/20261224T200049Z-0.9.14-to-0.9.15`).
      Verified health ok, config hash and hosted PIDs unchanged, ACME timer
      active, new WebUI assets served, and live Adminer create-table page
      includes the hint/validation script with InnoDB selected by default.


## Done — v0.9.16 Adminer theme layout and icons

- [x] Restyled stock Adminer via CSS into an r3panel-like top-header shell:
      sticky header, centered 1400px content, card-style main forms, horizontal
      table strip, compact language/db controls and user/logout capsule.
- [x] Added self-hosted inline SVG mask icons for Adminer navigation, SQL/
      import/export, table/login lists, header db/language controls and logout.
- [x] Added parity markers; version bumped to 0.9.16.
- [x] CI run `51661063498` passed on main `c6044c0`; release workflow
      `51661462993` published signed **v0.9.16**. Installed root-owned
      `adminer.css` `0644` (`0bed8d75…`) and ran `r3panel update 0.9.16` on
      `botsaz-pizza` (job 16 completed, backup
      `/var/backups/r3panel/updates/20261224T203008Z-0.9.15-to-0.9.16`).
      Verified health ok, config hash and PIDs unchanged, ACME active, and
      served Adminer theme hash/markers match the new top-header icon layout.


## Done — v0.9.17 Adminer header cleanup and table navigation

- [x] Hid Adminer name/version labels; left header is logo mark + database
      selector.
- [x] Centered header actions with measured `… More` overflow menu.
- [x] Moved language picker and donation link into clickable user dropdown;
      removed Adminer logout button/form.
- [x] Replaced duplicated table `SELECT`/name list with clean table tabs
      (name link + structure icon); hid empty "No tables." header entry.
- [x] Styled select-page filters as inline toolbar segments and query line as
      a highlighted bar; centered card/table layout closer to modern SQL UI.
- [x] Updated wrapper script/theme markers, docs and version 0.9.17.

- [x] v0.9.18: fixed Adminer user capsule chevron alignment (flex item).
- [x] CI run `51664154132` passed on main `ee6232e`; release workflow
      `51664616786` published signed **v0.9.17**. Installed root-owned wrapper
      `0644` (`4a45e526…`), `adminer.css` and ran `r3panel update 0.9.17`
      (job 17 completed, backup
      `/var/backups/r3panel/updates/20261224T205208Z-0.9.16-to-0.9.17`).
      Verified header-enhancement script/CSS markers served live.
- [x] CI run `51665076524` passed on main `69caa8b`; release workflow
      `51665558789` published signed **v0.9.18**. Updated `adminer.css`
      (`064f5e02…`) and ran `r3panel update 0.9.18` (job 18 completed, backup
      `/var/backups/r3panel/updates/20261224T205850Z-0.9.17-to-0.9.18`);
      verified health, config hash/PIDs unchanged, ACME active, served CSS hash.


## Done — v0.9.19 Adminer sidebar + table view

- [x] Replaced header navigation with slim header + left sidebar containing
      custom database dropdown, table search, refresh, + New menu and
      collapsible table list; main content remains table view.
- [x] Converted database and language selectors to custom dropdown menus while
      keeping native Adminer selects/change handlers for navigation.
- [x] Added mobile off-canvas sidebar/backdrop and desktop collapse state.
- [x] Kept wrapper JS same-origin/nonce-bound/DOM-only, no new network or DB
      access; updated docs/parity/integration and version 0.9.19.
- [x] CI run `51741171091` passed on main `02ff5b4`; release workflow
      `51741470739` published signed **v0.9.19**. Installed root-owned wrapper
      `0644` (`b9e052fe…`) and `adminer.css` `0644` (`02d0e8ed…`) then ran
      `r3panel update 0.9.19` on `botsaz-pizza` (job 19 completed, backup
      `/var/backups/r3panel/updates/20261225T064532Z-0.9.18-to-0.9.19`).
      Verified health, config hash/PIDs unchanged, ACME active, and live
      served Adminer page/CSS markers for sidebar, custom dropdowns and user
      menu.


## Done — v0.9.20 Adminer header/breadcrumb/search refinements

- [x] Database custom dropdown moved to header beside logo mark.
- [x] Import/Export moved to end of breadcrumb.
- [x] Refresh and +New controls placed inside sidebar search field.
- [x] Sidebar table list entries given borders/background shading and stronger
      active/hover visibility.
- [x] Docs/parity/integration updated; version bumped 0.9.20.
- [x] CI run `51746926918` passed on main `8fdb89b`; release workflow
      `51747360768` published signed **v0.9.20**. Installed root-owned wrapper
      `0644` (`a4f2ff89…`) and `adminer.css` `0644` (`fc4ff317…`) then ran
      `r3panel update 0.9.20` on `botsaz-pizza` (job 20 completed, backup
      `/var/backups/r3panel/updates/20261225T073010Z-0.9.19-to-0.9.20`).
      Verified health, config/PIDs unchanged, ACME active and live served
      Adminer v0.9.20 markers.


## Done — v0.9.21 Adminer soft navigation and anti-flicker

- [x] Added prefetched fetch/DOMParser/History soft navigation for same-origin
      Adminer GET links with synchronous body swap, current-nonce script
      re-execution, sidebar/UI re-enhancement, and scroll restore.
- [x] Added early boot hiding guard and top navigation progress bar; kept
      forms/downloads/external/meta clicks on normal navigation with safe
      full-page fallback.
- [x] Updated docs/parity/integration markers; version 0.9.21.
- [x] CI run `51751067148` passed on main `c1cdbd6`; release workflow
      `51751471558` published signed **v0.9.21**. Installed root-owned wrapper
      `0644` (`0acdb062…`) and `adminer.css` `0644` (`2cf17014…`) then ran
      `r3panel update 0.9.21` on `botsaz-pizza` (job 21 completed, backup
      `/var/backups/r3panel/updates/20261225T080210Z-0.9.20-to-0.9.21`).
      Verified health, config/PIDs unchanged, ACME active.


## Done — v0.9.22 Adminer alignment, ellipsis actions and clickable grid

- [x] Aligned header database selector/logo/toggle/user capsule to 34px center.
- [x] Replaced search-bar + with `…` menu containing New table/New query/
      Import/Export; removed breadcrumb import/export buttons.
- [x] Right-aligned breadcrumb jump search with icon.
- [x] Added clickable modern data grid (row numbers, sticky headers, zebra
      rows, hover, cell click/Enter opens Adminer edit page).
- [x] Docs/parity/integration updated; version 0.9.22.
- [x] CI run `51754479077` passed on main `bab7e1f`; release workflow
      `51754902837` published signed **v0.9.22**. Installed root-owned wrapper
      `0644` (`f4057fe9…`) and `adminer.css` `0644` (`05bde668…`) then ran
      `r3panel update 0.9.22` on `botsaz-pizza` (job 22 completed, backup
      `/var/backups/r3panel/updates/20261225T082752Z-0.9.21-to-0.9.22`).
      Verified health, config/PIDs unchanged, ACME active and served markers.


## Done — v0.9.23 Adminer table workspace audit

- [x] Table pages now have table title kicker, Data/Structure tabs, clearer
      Edit table/Add row actions.
- [x] Structure page converted to tabbed Columns/Indexes/Foreign keys/Checks/
      Triggers panels with counts, empty states and renamed actions.
- [x] Styled structure grid and panel cards; docs/parity/integration/version
      updated to 0.9.23.
- [x] CI run `51757130958` passed on main `759119f`; release workflow
      `51757482593` published signed **v0.9.23**. Installed root-owned wrapper
      `0644` (`b5a15172…`) and `adminer.css` `0644` (`7f4a191f…`) then ran
      `r3panel update 0.9.23` on `botsaz-pizza` (job 23 completed, backup
      `/var/backups/r3panel/updates/20261225T084825Z-0.9.22-to-0.9.23`).
      Verified health, config/PIDs unchanged, ACME active and served markers.


## Done — v0.9.24 Adminer data explorer card and script fixes

- [x] Merged data page filter/query/grid/footer/pagination into a single card;
      removed inline Import button; pagination with page sizes/prev/next/info;
      clean empty state.
- [x] Removed adminer.org logo link; added Database: label beside db dropdown;
      hid empty database option.
- [x] Rewrote top-level const/let to var when re-executing body scripts under
      soft navigation to prevent redeclaration errors.
- [x] Docs/parity/integration/version updated to 0.9.24.
- [x] CI run `51760063600` passed on main `057aea8`; release workflow
      `51760567384` published signed **v0.9.24**. Installed root-owned wrapper
      `0644` (`e341b536…`) and `adminer.css` `0644` (`f6c3b5e8…`) then ran
      `r3panel update 0.9.24` on `botsaz-pizza` (job 24 completed, backup
      `/var/backups/r3panel/updates/20261225T091207Z-0.9.23-to-0.9.24`).
      Verified health, config/PIDs unchanged, ACME active and served markers.


## Done — v0.9.25 Adminer modern filter toolbar and global script fix

- [x] Reworked data-page filter form into Filter toggle + collapsible advanced
      panel + Rows/Apply toolbar with active-filter badge.
- [x] Fixed repeated inline script globals on soft navigation (skip one-time
      bootstrap consts, mutate indexColumns in place, scope other const/let).
- [x] Docs/parity/integration/version updated to 0.9.25.
- [x] CI run `51765414596` passed on main `42f7380`; release workflow
      `51765788340` published signed **v0.9.25**. Installed root-owned wrapper
      `0644` (`0d82a842…`) and `adminer.css` `0644` (`a6d6415a…`) then ran
      `r3panel update 0.9.25` on `botsaz-pizza` (job 25 completed, backup
      `/var/backups/r3panel/updates/20261225T095332Z-0.9.24-to-0.9.25`).
      Verified health, config/PIDs unchanged, ACME active.


## Done — v0.9.26 Excel-like Adminer data page and table-list edit button

- [x] Removed Adminer table page title/toolbar and Data/Structure tabs; kept
      structure section tabs/panels and freed vertical space for table data.
- [x] Data page: single Excel-like grid card with all-column search field +
      adjacent Add row button, Apply and collapsible Filters panel; removed
      query line; pagination directly under grid with per-page dropdown and
      numbered page controls; wrapper default limit 100.
- [x] Table listing: table name browses data, pencil button edits table
      (replaced structure button).
- [x] CI run `51768897825` passed on main `4c38c4c`; release workflow
      `51769272876` published signed **v0.9.26**. Installed root-owned wrapper
      `0644` (`8403e1f5…`) and `adminer.css` `0644` (`47bbb27d…`) then ran
      `r3panel update 0.9.26` on `botsaz-pizza` (job 26 completed, backup
      `/var/backups/r3panel/updates/20261225T102108Z-0.9.25-to-0.9.26`).
      Verified health, config/PIDs unchanged, ACME active, served CSS markers
      and default table query limit 100.


## Done — v0.9.27 Remove extra Adminer data toolbar/search bar

- [x] Removed r3-data-toolbar, duplicate all-column search field and filter
      form/query line from Adminer data pages; grid + pagination card only.
- [x] Placed Add row button beside the existing breadcrumb search field.
- [x] Docs/parity/integration/version updated to 0.9.27.
- [x] CI run `51770665441` passed on main `20b0241`; release workflow
      `51771151222` published signed **v0.9.27**. Installed root-owned wrapper
      `0644` (`c5ed2251…`) and `adminer.css` `0644` (`f4d15280…`) then ran
      `r3panel update 0.9.27` on `botsaz-pizza` (job 27 completed, backup
      `/var/backups/r3panel/updates/20261225T103540Z-0.9.26-to-0.9.27`).
      Verified health, config/PIDs unchanged, ACME active, old toolbar/search
      markers gone from served wrapper/CSS, breadcrumb add-row marker present.


## Done — v0.9.28 SolidJS Adminer theme and thin wrapper

- [x] Added shared `web/src/tokens.css` imported by panel WebUI and Adminer.
- [x] Added typed SolidJS Adminer shell (`web/src/adminer/`), Vite library
      build emitting root-owned `scripts/adminer.js` + `scripts/adminer.css`.
- [x] Added thin `scripts/adminer-wrapper.php`; removed embedded JS heredoc;
      wrapper emits nonce external adminer.js and keeps server-side guards.
- [x] Installer/update/nginx/release/integration/parity wired for JS+CSS+
      wrapper assets; update backs up/restores atomically.
- [x] Redesigned shell layout with shared tokens; native content portaled into
      slots; deleted accumulated theme override scripts/styles.
- [x] CI run `51774800488` passed on main `2f4185d` (including full real
      integration/update tests); release workflow `51775205648` published
      signed **v0.9.28**. Installed root-owned wrapper `0644`
      (`196d7390…`), `adminer.js` `0644` (`0f07237d…`), `adminer.css` `0644`
      (`c1241b7a…`) then ran `r3panel update 0.9.28` on `botsaz-pizza` (job 28
      completed, backup `/var/backups/r3panel/updates/20261225T110942Z-0.9.27-to-0.9.28`).
      Verified health, config/PIDs unchanged, ACME active, served JS/CSS match
      installed hashes, nonce script tag present, unauth asset requests 401.


## Done — v0.9.29 Reuse panel Solid components in Adminer shell

- [x] Adminer shell imports panel Logo, Avatar, Button, Badge, TabBar and
      branding; added optional TabBar badge prop for Adminer section counts.
- [x] Copied required panel component CSS primitives into Adminer stylesheet;
      removed duplicate custom user/dropdown/tab/pagination styling.
- [x] Updated parity/integration markers/docs/version to 0.9.29.
- [x] CI run `51778880220` passed on main `6a0a2b6`; release workflow
      `51779329833` published signed **v0.9.29**. Ran `r3panel update 0.9.29`
      on `botsaz-pizza` (job 29 completed via the new updater asset sync; backup
      `/var/backups/r3panel/updates/20261225T114320Z-0.9.28-to-0.9.29`).
      Verified health, config/PIDs unchanged, ACME active, updater installed
      wrapper `196d7390…` / JS `a00169a1…` / CSS `b9ca3662…`, served hashes
      match and shared panel component markers are present.


## Done — v0.9.30 Extract public generic adminer-r3panel-theme

- [x] Created public `padidnet/adminer-r3panel-theme` (all commits by
      padidadmin) with generic SolidJS theme source, local primitives, neutral
      tokens/brand config, root built adminer.js/css and CI verification.
- [x] r3panel pins theme commit `b33197db...` and SHA-256s in install.sh;
      install/update download raw files server-side, verify SHA, install
      root-owned; updater downloads/verifies before stopping services.
- [x] r3panel wrapper passes r3panel brand + light/dark tokens via
      `window.AdminerThemeConfig`; wrapper/updater docs/parity/integration
      updated; embedded theme source/assets removed from r3panel.
- [x] Public generic theme repo `padidnet/adminer-r3panel-theme` created and
      maintained by `padidadmin`; pinned commit
      `b33197db6755e9566e00d9d00a2ab6ced7f494c7` with `adminer.js`
      `a849394d…` and `adminer.css` `5ddf0f8a…`; theme CI green, migrated
      off the temporary MehrWizard collaborator.
- [x] CI run `51782386971` passed on main `429d13a`; release workflow
      `51782733184` published signed **v0.9.30**. One-time transition installed
      the new verified updater then ran `r3panel update 0.9.30` on
      `botsaz-pizza` (job 30 completed, updater downloaded/verified pinned raw
      theme during prepare, backup
      `/var/backups/r3panel/updates/20261225T121152Z-0.9.29-to-0.9.30`).
      Verified health, config/PIDs unchanged, ACME active, wrapper/JST/CSS
      hashes match pinned values, config script + nonce tag served, generic
      theme markers present, unauth asset 401.


## Done — v0.9.31 Darker generic theme on latest main, no branding patch

- [x] Recreate public `padidnet/adminer-r3panel-theme` with generic darker
      dark-slate defaults, CI validation of JS syntax/CSS parse/markers and
      automatic rebuild/publish of root adminer.js/css on main.
- [x] r3panel installer/updater download latest validated main raw theme files
      from GitHub (no commit/SHA pin), marker-check, install root-owned.
- [x] Removed r3panel wrapper branding/token patch; wrapper back to thin
      nonce script-tag emitter with existing guards/defaults.
- [x] Theme repo `padidnet/adminer-r3panel-theme` repaired via fresh branch
      reset (default branch switched to clean orphan branch, old `main`
      deleted, clean `main` recreated, `fresh` removed; old workflow runs
      deleted): only commit `ff5cbf9` authored/committed by padidadmin, only
      collaborator padidadmin, no MehrWizard commit/author/collaborator.
      Directory at `~/Code/padid/adminer-r3panel-theme`; CI (`51786853874`)
      typechecks/builds/validates JS syntax + CSS parse/markers and auto-
      publishes rebuilt root `adminer.js`/`adminer.css` on main; default theme
      is darker dark-slate.
- [x] r3panel install/updater now download latest `main` raw `adminer.js`/
      `adminer.css` (no commit/SHA pin), marker-check, install root-owned;
      wrapper branding/token patch removed (thin wrapper only emits nonce
      script tag + existing guards/defaults).
- [x] CI run `51787283208` passed on main `28e7692`; release workflow
      `51787612042` published signed **v0.9.31**. One-time verified updater
      transition then `r3panel update 0.9.31` on `botsaz-pizza` (job 31 backed
      up to `/var/backups/r3panel/updates/20261225T125152Z-0.9.30-to-0.9.31`)
      downloaded latest main theme; verified health, config/PIDs unchanged,
      ACME active, darker CSS (`607854be…`) + JS (`a849394d…`) served/installed,
      no branding config in HTML, generic markers, unauth asset 401.

## Done — schema v20 modular hosting engine (CI and live verified)

- [x] Schema v20 feature gates on packages/user overrides (`sftp_enabled`,
      `webdav_enabled`, `ssh_shell_enabled`, `php_enabled`, `php_mode`,
      `max_apps`, `max_domains`, `max_databases`, `cron_enabled`), first-class
      `apps`, three-kind `domains` and `domain_path_routes`; defaults preserve
      existing behavior with app hosting off and SSH shell off.
- [x] Long-running app engine: validated direct-argv commands for
      Python/Node/Lua/binary/custom runtimes, systemd units in the user
      slice/netns, env files, logs, start/stop/restart/delete, CLI/API/TUI/WebUI
      parity and feature-gate enforcement.
- [x] Multi-version PHP baseline: installer apt extension baseline and hardened
      `99-r3panel.ini`, unified `/run/php/php<ver>-fpm-<user>.sock` pools,
      per-domain whitelisted INI settings, isolated per-user FPM masters with
      private `PHP_INI_SCAN_DIR` and approved extension toggles.
- [x] Per-user netns/veth/nftables plan with MariaDB veth listener/DNAT and
      boot restore; helper tolerates denied namespace creation in CI with
      warnings while keeping the full plan.
- [x] Static two-group sshd (`r3panel-sftp`/`r3panel-ssh`), helper-managed
      group/shell/lock state, `/home` `0711` root:root, web-traversable homes
      `0711`/private `0700`, managed keys under `/etc/r3panel/ssh/authorized_keys`.
- [x] Data-only nginx route maps for per-domain static/app sub-paths with
      longest-prefix precedence, static prefix stripping and app URI/WebSocket
      proxying; helper creates static route directories; integration exercises
      a live static route and rename/route map regeneration.
- [x] WebUI Apps page/panel, gated user navigation/tabs, three-kind domain
      form with PHP INI/extensions and route management, package/override gate
      fields; OpenAPI snapshot/types/actions regenerated and parity tests
      updated; integration now covers static sub-path route and uses
      `GITHUB_TOKEN` for rate-limited GitHub API downloads.
- [x] Final CI green on schema v20 (GitHub check/web/deps/integration run
      `52171045363`); tagged and published signed **v0.10.0** (release run
      `52171479617`, all x86_64/aarch64/web assets present and
      `SHA256SUMS.sig` verified with the pinned release key).
- [x] Live deploy verification on `botsaz-pizza`: upgraded
      v0.9.31/schema 19 to v0.10.10/schema 20 with the signed release package
      via `scripts/install.sh --no-packages`, preserving the existing
      Let's Encrypt certificate, config, users and services. Fixed and released
      the live-discovered follow-ups: default Adminer pool without a PHP domain
      (v0.10.1); helper `@mount` syscall/netns sandbox and idempotent nftables
      reconciliation (v0.10.2); host-visible netns mount namespace (v0.10.3);
      SFTP start directory `-d /%u` (v0.10.4); app/isolated unit filenames and
      app daemon-reload ordering (v0.10.5); app-log ACL read access and ordering
      (v0.10.6/7); isolated PHP-FPM config comment syntax (v0.10.8); shared FPM
      reload before isolated start/config restart (v0.10.9); and isolated
      `pdo`/`mysqlnd` extension dependencies (v0.10.10).
- [x] Verified on the live host with a temporary `r3check` account (deleted and
      purged afterward, including OS user, home/trash, DBs, rows, units, pools,
      keys, netns/veth and nft rules): static SFTP login in
      `/r3check` with uploads, shell group gate spawn, Dufs/WebDAV PUT/GET,
      passwordless Adminer with and without a PHP domain, app HTTP through the
      user netns with logs and stop/start/restart, isolated PHP master and
      per-domain INI/extension (`mysqli`/`zip`) reload, WebDAV/SFTP/PHP/cron
      feature gates, and boot convergence. Confirmed both existing users remain
      running with updated pools/sockets/adminer map, netns/veth up, nginx and
      sshd config tests passing, ACME timer and health endpoint green.

## Done — v0.11.0 WebUI overhaul

- [x] Added reusable `Toggle`/`ToggleRow` switches (label/description left,
  state text and switch right), `SegmentedControl`, `FormSection`, modal sizes,
  scroll locking and sticky editor action bars.
- [x] Rebuilt the Packages page as a responsive overview/card grid with live
  per-feature toggles that PATCH single fields directly (PHP, SFTP, WebDAV,
  SSH shell, Cron, Apps) and a wide policy editor with live summary.
- [x] Added a dedicated per-user overrides modal (inherited/override badges,
  per-gate reset, PHP version/mode, blank-to-inherit numbers, reset-all) and
  redesigned the Limits & bandwidth effective-gates, metrics and bandwidth UI.
- [x] Converted generic `FormModal` checkboxes and the SPA fallback option to
  toggle rows; refreshed tokens and global styles for light/dark root and user
  themes, header/mobile nav, cards, forms, tables, tabs, modal and toasts.

## Done — unkernel in-browser spike (minimal Debian 13 stack)

- [x] Added manual GitHub Actions workflow `unkernel-spike.yml` with
  `scripts/unkernel-spike/` harness using unkernel `0.3.0-261211-8c60aa6`,
  Debian 13.7 aarch64, 2 CPUs / 4 GiB RAM and a persistent 4 GiB data disk
  (no local checks or mock servers).
- [x] Boot 1 under `kw-init` installed nginx, MariaDB 11.8, PHP 8.4,
  OpenSSH, cron, nftables and systemd 257.13, then switched `/sbin/init` to
  systemd with kw-layer/kw-net/kwtty units (run 52235211750, ~6m30s end-to-end
  across two boots).
- [x] Boot 2 ran systemd as PID 1 and installed r3panel with
  `scripts/install.sh --no-packages` using the new offline asset cache,
  `quota_backend=none`, `domain_verify_interval=0`, seeded package `starter`
  (PHP 8.4, CPU 100%, 512 MiB RAM, IO 100, TasksMax=64) and
  user `demo`.
- [x] Verified real helper boot + reconcile (user `running`), user home/pool
  socket/MariaDB account, nginx/PHP-FPM/MariaDB/r3panel services active, panel
  HTTPS 200, API health/login 200, and systemd accepting the user slice drop-in
  (`CPUQuotaPerSecUSec=1s`, `MemoryMax=536870912`, `IOWeight=100`, `TasksMax=64`).
- [x] Observations: Debian's default nginx fails initially on IPv6 `[::]:80`
  (no IPv6 in unkernel) until r3panel replaces its config;
  `systemd-modules-load.service` fails harmlessly; browser build still needs
  COI/SMP check, snapshot/rootfs size measurement and UI API proxy wiring.


## Done — unkernel browser demo on GitHub Pages

- [x] Added manual `unkernel-demo.yml` workflow that builds the custom Debian 13
  aarch64 demo root filesystem in Actions (Boot 1 Debian package stack +
  systemd PID1 setup, Boot 2 offline r3panel install, `quota_backend=none`,
  `domain_verify_interval=0`, seeded package `starter` and accounts `siteadmin`
  + `demo`, HTTP 8080→8443 nginx bridge), exports the root tar, builds
  `r3panel-demo.erofs` (now with the patched unkernel mkfs.erofs: zstd level
  15, 128 KiB pclusters, fragments, metadata/boot-file layout and a traced
  `KWDISTRO` prefetch header), and verifies the image in the Node unkernel SDK.
- [x] Added browser demo frontend (`web/demo.html`, `web/demo-src/`,
  `vite.demo.config.ts`, `tsconfig.demo.json`) with loader stages, unkernel
  boot (inline single CPU, 2048 MiB with 1536/1024 fallbacks, offline net,
  persistent IndexedDB data disk `kwdisk:r3panel-demo-v1` with a one-tab Web
  Lock and snapshot fallback for extra tabs), raw vsock HTTP/1.1 proxy + cookie
  jar, auto-login as `siteadmin`, and guarded Files/Adminer/Prometheus/
  add-account links. Mutation responses wait for `vm.sync()` before resolving.
- [x] Made WebUI Router, API fetches, file/adminer/metrics/cron links, branding
  favicons, RoleLayout suffix, account-switch anchors, add-account detection
  and add-account link base-path aware via `web/src/lib/base.ts`. Account switch
  links now stay under `/r3panel/` (for example
  `/r3panel/user/siteadmin/account`, fixing `/user/siteadmin/account`);
  `prepare-site.mjs` writes hashed `demo.json`/image/kernel assets plus
  `index.html`/`404.html` SPA fallback and `.nojekyll`.
- [x] Added the shared non-dismissible fixed top demo banner (blue DEMO badge,
  title, persistence message, GitHub SVG + "Source Code" repository link) on a
  flat solid background on the loader and app for
  r3panel, Adminer default demo and Adminer r3panel-theme demo. Template
  `php-wasm-static-template` gained the optional `demoBanner` config and
  `runtime/browser-demo-banner.js`; both Adminer demos enable it and their
  deployed `index.html`/`demo-shim.js` carry it. Remote theme layout offsets
  account for the 40px banner; theme visual tests hide the banner as chrome.
  Simplified the demo loader/page styling to flat backgrounds with no
  gradient/blurred chrome and smoothed boot progress (ease 52%→90% during
  systemd boot; live smoke observed a peak of 83% before login/opening).
- [x] Enabled GitHub Pages (`build_type=workflow`) and deployed the demo at
  <https://padidnet.github.io/r3panel/>. Full fresh-image build run
  `52258490948` baked `/usr/lib/kw-distro`=`r3panel` and a build-specific
  `/usr/lib/kw-image` id (`r3panel-demo-<run>-<attempt>`) so the attached data
  disk keeps root changes under `/data/distros/r3panel`; live deploy/smoke run
  `52260132247` passed with live image
  Earlier image `r3panel-demo-c6269edd2037a580.erofs` (198,041,600 bytes) was
  superseded by the optimized image `r3panel-demo-a0ebd33e7db1512f.erofs`
  (120,242,176 bytes, sha256
  `a0ebd33e7db1512f3fd4adf46489e25b27d5445fce4b91ceea5cbffa07c28eba`) from
  run `52280668569`:
  - Erofs image built with patched unkernel `mkfs.erofs` (zstd level 15,
    128 KiB pclusters, fragments, `--sort=tar`, `--MZ-front`, boot files
    first); boot trace reduced image reads from 217 MB to 29 MB and the
    `KWDISTRO` header prefetches 31,457,280 bytes.
  - Masked `modprobe@`, `ssh`, `systemd-logind`, `systemd-user-sessions`, `dbus`
    and removed locale/i18n docs; MariaDB buffer pool tuned to 32M/doublewrite
    off. Node verify health after 7.9s; systemd blame still shows
    `r3panel-helper-boot` ~2.0s, nginx ~1.6s, php-fpm ~1.3s.
  - Local browser smoke: app loaded 6.7s (was ~12.7s), image bytes requested
    62,914,560 (was ~161 MB), panel healthy 5.7s, boot progress peak 76%.
  - Live Pages smoke: app loaded 9.5s (was ~14.2s), panel healthy 5.9s;
    banner/source link, base-path URLs, PHP toggle persistence and deep-link
    reload all pass. `demo.json` points at the new image.
  Earlier live smoke also verified: banner visible on loader and app, fixed,
  zero dismiss controls; dashboard URL `/r3panel/root/siteadmin/dashboard`;
  account switch hrefs `/r3panel/root/siteadmin/dashboard` and
  `/r3panel/user/siteadmin/account`; PHP toggle PATCH off, `vm.sync()` flushed
  true, and after deep-link reload the PHP toggle was still off.
- [x] Workflow inputs `image_run_id` (reuse image artifact, ~2–3m deploy) and
  `deploy=false` (skip Pages publication) verified; static and live Playwright
  smoke artifacts uploaded.
- [x] Persistent state verified across reloads in r3panel (guest MariaDB/root
  overlay on the IndexedDB data disk; browser storage persistence requested via
  `navigator.storage.persist()`), and in the Adminer theme demo smoke test
  (inline-edited SQLite row survived page reload; both Adminer demos seed
  SQLite into `/persist/demo.sqlite` in IndexedDB via the template).
- [x] Adminer default demo and Adminer r3panel-theme demo now deploy
  identically to r3panel via GitHub Actions Pages artifacts
  (`actions/configure-pages`, `actions/upload-pages-artifact`,
  `actions/deploy-pages`), with Pages `build_type` set to `workflow` and the
  orphan `gh-pages` branches deleted from both repos. README docs updated; the
  theme screenshots workflow no longer publishes to `gh-pages`. The shared
  template repo still hosts the shared PHP-WASM runtime from its own Pages
  deployment.
- [x] Notes/limits: requires WebAssembly JSPI (Chrome/Edge 137+, Firefox 153+,
  Safari 27+ desktop); single CPU inline; state is per-browser and survives
  reloads (clear site data to reset; a second tab gets a temporary snapshot);
  no guest network. GitHub Pages returns HTTP 404 with `404.html` for SPA deep
  links (benign console error, handled by smoke). The Adminer demos use
  IndexedDB for SQLite state (localStorage is too small for binary databases
  and VM disks). Follow-ups: worker/COI/SMP or snapshot boot to cut load time,
  richer image download progress, optional Files/Adminer proxying, and a
  demo-reset action.


## Done — multi-tenant hardening, capacity metrics and load validation

- [x] Host-keyed nginx connection/request-rate limits and bounded timeouts in
      installer templates (`limit_conn` 32, `limit_req` 20 r/s burst 40,
      503/429, panel timeouts, 64 KiB API body cap retained).
- [x] Bounded notification growth (newest 200 per user) and 90-day prune of
      read notifications/audit rows on API open and helper reconcile.
- [x] Capacity/API metrics in JSON `/v1/metrics`, Prometheus and WebUI Metrics
      (usage snapshots/disk/database totals, restricted DB users, apps, active
      deployments/backups, API request/failure totals, suspended state).
- [x] Dependency-free `scripts/load-test.sh` and integration validation with a
      second tenant: filesystem/database/API isolation, panel and authenticated
      API load, tenant burst protection (429/503), second-tenant and panel
      responsiveness, and recovery.
