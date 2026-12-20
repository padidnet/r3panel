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
