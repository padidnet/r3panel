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

- [ ] Run full `./scripts/ci.sh` and GitHub CI (including real integration).
- [ ] Tag/release `v0.6.0` and verify release checksums.
- [ ] Upgrade the test server preserving config and verify live `user-<uid>.slice`
      limits, legacy slice cleanup, helper metrics, and uninstall behavior.

## Follow-ups — only when required

- [ ] **Cron coverage:** move cron job execution out of `cron.service` into
      `user-<uid>.slice` using a minimal fixed dispatcher/transient systemd unit
      (one root-owned cron include; no per-job unit files). Until then, keep cron
      explicitly documented as outside the per-user slice.
- [ ] **PHP-FPM coverage:** shared per-version masters cannot isolate workers per
      user with cgroups. Decide between keeping the current shared-master model
      (with pool limits and honest docs) and an optional isolated tier running a
      root-owned PHP-FPM master per user/used-version inside `user-<uid>.slice`.
      Do not make per-user masters the default for dense hosts.
- [ ] **Optional backend capability reporting:** if a second enforcement backend
      is added (for example a licensed CloudLinux LVE host), expose configured
      backend/capabilities and per-field support through status/OpenAPI, with
      backend-specific validation. Keep the default stock-Linux systemd backend
      untouched and dependency-free.
- [ ] **Live limit-change integration assertion:** extend integration to change
      limits a second time on an active slice and assert the kernel cgroup values
      update after reconcile, plus clearing a limit removes the kernel cap.
- [ ] **SSH/SFTP slice assertion:** verify in integration that a PAM/logind SFTP
      session joins `user-<uid>.slice` on supported hosts.
- [ ] **Fleet scaling:** keep one r3panel per host and shard tenants across hosts
      for large fleets; no multi-server orchestrator or per-user PHP master fleet
      inside the panel.
