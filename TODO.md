# r3panel TODO

Focused resource-isolation and operational follow-ups. Keep this list short:
each item is a concrete change, not a framework.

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
