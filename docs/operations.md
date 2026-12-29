# Host operations, hardening and on-call runbook

This is the operator runbook for a single r3panel host. It complements
`docs/deployment.md` (installation/configuration) and `docs/security.md`
(trust boundaries). Root owns these procedures; customers never receive shell
access to host configuration.

## 1. Patch cadence

| Surface | Cadence | Procedure |
|---|---|---|
| OS security updates | daily, automatic | Run `scripts/harden-host.sh --install-packages` once; it enables Debian/Ubuntu security `unattended-upgrades`. Review `/var/log/unattended-upgrades/unattended-upgrades.log` weekly. |
| Kernel / libc / systemd | monthly maintenance window or immediately for critical CVEs | `apt-get update && apt-get full-upgrade -y`, schedule reboot in a window (`/var/run/reboot-required`), then verify panel + hosted sites + databases. |
| nginx | monthly, after staging `nginx -t` | Upgrade package, run `nginx -t`, `systemctl reload nginx`; roll back package + config snapshot if tests fail. `r3panel-helper` regenerates map/TLS includes on its next run. |
| PHP (`php_versions`) | monthly, or within 7 days of a PHP security release | Upgrade FPM/CLI/extensions, run `php-fpm{version} -t`, reload pools. Follow the upstream supported-version lifecycle; retire EOL versions from `php_versions` and packages. |
| MariaDB | monthly, plus security releases | Upgrade packages in a window; run `mariadb-check`/test restore before and after; verify tenant `unix_socket` grants and panel database queries. |
| r3panel | follow releases, at least monthly | Root `r3panel update check` / dashboard update check, then queue the signed update (`r3panel update <version> --confirm` or dashboard). Updates stop only panel/helper units, verify signatures/checksums, back up state and roll back on health failure; hosted nginx/PHP-FPM/MariaDB/cron/sshd/Dufs services keep running. Installer re-runs preserve live generated routing/TLS maps and reload nginx gracefully. |
| ACME client (`lego`) | quarterly and on ACME API changes | Replace `/usr/local/bin/lego` root-owned; verify certificate renewal + `nginx -t`. |
| Dufs / Adminer theme | with r3panel installer/updater | Installer/updater verifies release digests; do not hand-copy into `/usr/share/r3panel` or `/usr/bin/dufs`. |

Pre/post checks for every patch window:

```sh
r3panel version
r3panel doctor
r3panel status --json
r3panel --config /etc/r3panel/r3panel.conf metrics --json
nginx -t
systemctl --failed
journalctl -u r3panel-helper.service -n 100 --no-pager
```

If a PHP/nginx/MariaDB upgrade changes a file under `/etc/r3panel`, do not
hand-edit generated maps or TLS includes; fix the root configuration/package
and let the helper converge. Roll back with the package manager and restore the
previous `/etc` snapshot; keep `/var/lib/r3panel/state.db` and
`/var/lib/r3panel/secrets.key` together (a database copy without its key cannot
decrypt passwords/TOTP/custom certificates).

## 2. Host hardening

Baseline:

1. Run `scripts/harden-host.sh --install-packages` as root (idempotent; use
   `--dry-run` first). It enables unattended security upgrades and a fail2ban
   SSH jail using the systemd journal, and writes a sample login filter. Then
   `systemctl enable --now fail2ban` and `fail2ban-client status sshd`.
2. Firewall: expose only TCP 80/443 (hosted sites + ACME HTTP-01), TCP 8443
   (panel; restrict to operator IPs/VPN where possible), and SSH (restrict to
   bastion/VPN). Never expose MariaDB (3306), Dufs sockets, `/run/r3panel`, or
   php-fpm to the internet. r3panel's API listens only on the Unix socket
   `/run/r3panel/api.sock`.
3. r3panel already enforces per-host connection/request limits, body/timeout
   caps, per-user systemd slices, nginx `disable_symlinks on`, PHP
   `open_basedir`/disabled functions, SFTP chroot, and login throttling. Add a
   WAF in front only if you can keep it off the panel control path: put
   ModSecurity/Coraza + OWASP CRS at the edge or nginx HTTP layer and test
   `nginx -t`; for public customer traffic an upstream provider WAF/DDoS
   shield is lower risk than changing the panel socket path.
4. Keep `r3panel.service` hardened (`ProtectHome=yes`, `AF_UNIX` only,
   `IPAddressDeny=any`). Do not run `r3panel` or `r3panel-helper` with a shell.
5. Make sure `/var/lib/r3panel/secrets.key` is root-only (`0600`), backups of it
   are encrypted/controlled, and `/var/backups/r3panel` is `0700 root:root`.
   Restrict webhook/API token scopes; revoke unused tokens.
6. **Apps trust warning:** long-running apps (`python`, `node`, `lua`, `binary`,
   `custom`, `php` workers) execute arbitrary tenant code on the shared host
   kernel. systemd slices/namespaces limit resources and network reachability
   but are **not** containers or microVMs, and r3panel does not provide CageFS.
   Offer app hosting only to trusted accounts unless you place untrusted apps in
   external containers/microVMs (for example Firecracker/gVisor or a separate
   host). PHP shared pools also share the kernel; use isolated PHP mode for
   untrusted accounts and enable filesystem project quotas.

## 3. Scheduled backups, off-host storage and restore drill

Root configuration keys (see `docs/deployment.md`):

```ini
backup_work_dir      = /var/backups/r3panel/work
backup_schedule_hours = 0          # 0 disables; e.g. 24 = daily
backup_offsite_dir   =             # absolute root-owned dir, e.g. /mnt/offsite/r3panel
backup_offsite_keep  = 14          # newest copies per account; 0 keeps all
```

The hourly `r3panel-helper.timer` runs `sync_backup_jobs`: when
`backup_schedule_hours > 0`, every running/stopped non-deleted, non-suspended
account without an active backup/restore gets a backup job once its latest
backup job is older than the interval. Each backup archives home files
(excluding `.r3panel`) plus active database dumps, writes the archive under
`<home>/.r3panel/backups/`, and stores manifest/checksum/size in
`account_backups`. When `backup_offsite_dir` is configured, the helper copies
the archive atomically into `<offsite>/<username>/<archive-name>`, verifies
size and SHA-256 against the local archive, keeps the newest
`backup_offsite_keep` copies, and records `offsite_path`. Offsite copy/verify
failure marks the backup job failed (visible in `r3panel backup list <user>`,
WebUI, audit `backup.failed`, and the user's notification inbox). Offsite
copies are root-owned `0600` in `0700` directories; mount the offsite directory
on separate storage/NFS/S3-backed filesystem so a host disk loss does not take
both copies. Back up `state.db` + `secrets.key` separately with the same
schedule (root-only), because the account archive does not contain panel state.

Restore drill (run monthly/quarterly and after changes):

```sh
# 1. Pick a verifying backup row; note archive_path and offsite_path.
r3panel backup list shop --json

# 2. Simulate loss of the local archive by copying the offsite file back into
#    the account's allowed backup directory as root, owned by the tenant.
offsite=/mnt/offsite/r3panel/shop/r3panel-backup-<job>-<created>.tar.gz
install -o shop -g shop -m 0600 \
  "$offsite" /home/shop/.r3panel/backups/restore-drill.tar.gz

# 3. Restore from the relative path (destructive; requires --confirm).
r3panel backup restore shop \
  --archive-path .r3panel/backups/restore-drill.tar.gz --confirm --json

# 4. Wait for helper completion, then verify files, databases and panel health.
r3panel backup list shop --json
ls -la /home/shop/public_html
mariadb --protocol=socket -uroot -e "SELECT 1"
r3panel status
```

`scripts/integration.sh` exercises this exact offsite-copy → local restore →
file/database verification drill on every CI run. Keep a record of each drill
(date, backup id, offsite path checksum, verifier) in your operations log. If a
restore fails, keep the failed archive and logs, mark the on-call incident, and
do not delete other backups until the cause is known. The per-domain TLS custom
certificates are sealed in SQLite and keyed by `secrets.key`; back them up
together.

## 4. Monitoring and alerting

Minimum checks (scrape every 1–5 minutes):

| Signal | Source | Alert threshold / action |
|---|---|---|
| Panel liveness | `GET /v1/health` through nginx or `curl --unix-socket /run/r3panel/api.sock` | non-200 twice → page on-call; restart `r3panel.service` after checking `journalctl` |
| Helper health | `r3panel-helper.service` timers + metrics `r3panel_helper_failures_total`, `r3panel_helper_consecutive_failures` | any failure/wrong hourly run → inspect `journalctl -u r3panel-helper` and queue |
| Host capacity | `GET /v1/metrics` / `r3panel metrics --json`, `/prometheus` text `r3panel_usage_*` | disk >80% or inode >80%, memory/CPU pressure, quotas restricted → notify capacity owner |
| Backups | `account_backups` failed rows, `backup.failed` audit, offsite file mtime | missed schedule or failed offsite copy → fix mount/space and rerun; test restore |
| TLS | domain `tls_status=error`/expiry, `tls_checked_at` | error or <14 days expiry → renew/reimport cert; verify port 80/ACME |
| Services | `systemctl is-active nginx php*-fpm mariadb cron ssh`; `nginx -t` in health check | failed unit → on-call page; use `systemctl status`/logs |
| Security | login throttle metrics, fail2ban, unusual audit actions | brute force/abuse → block at firewall/WAF, suspend account via panel with reason |
| Logs | journald, `/var/log/nginx`, app log rotation, `/var/log/r3panel/apps` | disk pressure or missing cron/app logs → inspect; rotation is bounded by `log_max_mb`/`log_retention_days` |

On-call workflow:

1. Acknowledge alert and record start time; check `r3panel status`,
   `r3panel metrics --json`, `systemctl --failed`, `journalctl -u r3panel-helper -n 200`.
2. Mitigate customer impact first: stop/suspend abusive tenant (`r3panel user
   suspend <user> --reason ...`), clear a bad domain binding, or restore the last
   verified backup; avoid deleting state or keys.
3. Escalate to host owner/security owner for suspected compromise, kernel
   escape/container escape, or data loss. Preserve logs and `state.db` snapshot
   (without printing secrets) before rotating credentials.
4. Post-incident: write timeline, decide patch/hardening updates, add a test or
   runbook step, and verify the next backup restore drill.

## 5. Migrating from cPanel

`scripts/import-cpanel.sh` is a root-run importer for cPanel `cpmove` archives:

```sh
sudo scripts/import-cpanel.sh   --archive cpmove-olduser.tar.gz --username newuser   --password-file /root/newuser.password
```

Supported subset: `cpmove-<source>/homedir/`, `userdata/<source>`
(`main_domain`, `addon_domains`, `sub_domains`, optional `--domain` overrides),
`mysql/` or `mysql5/` `<source>_<suffix>.sql[.gz]` dumps, standard 5-field
`cron/<source>` entries, and `sslcerts/` or `ssl/` `<host>.crt` + `.key` (+
optional `.cabundle`). The importer rejects symlinks/hardlinks/special files,
absolute paths and `..` members, stages the archive under a root-only `0700`
directory, copies home files as the target uid, imports SQL as the target user
into prefixed databases, and seals custom TLS through the panel control layer.
`--domain HOST[:WEB_PATH]` (and `host:path` userdata entries) binds per-domain
document roots, `--package`/`--quota-mb`/`--quota-inodes`/`--bandwidth-mb` pass
package/quota settings to a newly created account, identical cron entries are
skipped on reruns, non-`cpmove-*` archive roots are accepted with
`--source-user`, and `--report FILE` writes a machine-readable summary. Run
`r3panel domain verify <host>` after publishing `_r3panel.<host>` TXT records.
Remaining limitations: archive symlinks are rejected (including home addon
symlinks), archives are staged on local temporary storage (not streamed),
`@reboot`/special cron and environment lines are skipped, and email/IMAP/SMTP,
DNS zones, FTP, reseller/package hierarchy, remote MySQL users, wildcard or
multiple certificates per host, app-level configs and cPanel PHP INI/extension
mapping are not imported. `.htaccess` files copied into the imported web root
are applied only through the managed safe subset in section 6. Take a
`r3panel backup create newuser` and verify a restore drill after migration.

## 6. Managed `.htaccess` rewrite subset

nginx never executes raw `.htaccess` directives. On every helper reconcile the
root helper reads `<web_path>/.htaccess` (regular file, no symlinks, 64 KiB max)
and derives only safe data values into `/etc/nginx/r3panel/generated/rewrites.map`:

- `RewriteEngine On/Off`, `RewriteBase`
- catch-all `RewriteRule` to a root-relative PHP front controller (`/index.php`, `/install.php`, ...); existing files/directories are served first and, without a rule or error document, missing PHP-domain paths fall back to `/index.php`
- `RewriteCond %{REQUEST_FILENAME} !-f|!-d` and `%{HTTPS} off|!on`
- `RewriteRule ... https://%{HTTP_HOST}%{REQUEST_URI}` (HTTPS redirect, only emitted while TLS is active)
- `Options -Indexes`
- `ErrorDocument 404 /relative-file` (must exist inside the web root)

Unsupported directives (`php_value`, `php_flag`, `Header`, `Auth*`, `SetEnv`,
arbitrary `RewriteRule` targets, loops, proxy flags) are ignored with a helper
warning; nothing from `.htaccess` is copied into nginx as raw directives. Edit
`.htaccess` through Files, then trigger a helper reconcile by running
`systemctl start r3panel-helper.service`, or wait for the hourly helper timer
(any panel mutation for the tenant also wakes the helper queue).

## 7. Tenant crontab wrapper

`/usr/local/bin/crontab` is a restricted r3panel wrapper, not the system cron
spool client. `crontab FILE`, `crontab -`, `crontab -e`, `crontab -l`, and
`crontab -r` write `<run_dir>/cron-submit/<user>.crontab` in a root-owned
sticky `1733` spool directory and wait for the helper. `r3panel-cron.path`
watches `cron-submit/*.crontab` (fixed parent directory, so nested paths cannot
miss inotify triggers) and wakes the helper, which validates the file owner,
size (64 KiB max), five-field entries only, rejects `@special`, replaces the
user's SQLite cron jobs, publishes the current list/result under
`<run_dir>/<user>/cron/`, and regenerates the root-owned `/etc/cron.d/r3panel`
dispatcher. Requests arriving while a helper pass is running are drained in
follow-up helper passes. Jobs still run through `systemd-run` in the
user's slice with timeout/memory limits. `/var/spool/cron/crontabs` remains
unused for tenants.

Installers such as Mirzabot/Faoxima may invoke `crontab` from PHP via
`shell_exec`/`exec`; r3panel PHP pools disable those functions by default. For
trusted hosts/installers set `php_shell_exec = true` in `r3panel.conf` and
restart/reconcile the helper (this allows shell/exec functions in PHP-FPM pools;
do not enable it for untrusted multi-tenant accounts). Keep `/usr/local/bin`
ahead of `/usr/bin` in PATH as configured by the PHP pool.

## 8. PHP platform inventory and management

`r3panel php versions [--json]` reports actually enabled modules detected from
`/etc/php/<version>/{fpm,cli}/conf.d` (falling back to the documented baseline
only when no host PHP configuration is present, e.g. tests) and per-domain
extension validation now rejects modules that are not installed/enabled on the
host. `r3panel php inventory [--json]` reports configured versions, binary/FPM
service/pool paths, actual `php -m` modules, missing baseline modules, and module
errors.

Root operators can use `scripts/php-manage.sh` for fixed, validated operations:

```sh
scripts/php-manage.sh list
scripts/php-manage.sh inventory 8.2
scripts/php-manage.sh install-version 8.3
scripts/php-manage.sh install-extension 8.2 redis
scripts/php-manage.sh enable-extension 8.2 redis
scripts/php-manage.sh test
scripts/php-manage.sh reload
scripts/php-manage.sh sync-config
```

Package/version names are validated (`8.2`, `[a-z0-9_]+`) and commands use
fixed `apt-get`/`phpenmod`/`php-fpm -t`/`systemctl reload` argv. `sync-config`
detects installed `/etc/php/*/fpm` versions and rewrites `php_versions` in
`/etc/r3panel/r3panel.conf` (mode `0640`, root:`r3panel-web`), then tells you
to restart `r3panel.service` and run `r3panel-helper.service` so the panel maps
and pools converge. FPM pool logs remain under journald/
`/run/r3panel/<user>/php-fpm-*.log`; per-domain app logs are bounded snapshots
and can be inspected with `r3panel app logs`/diagnostics.

## 9. Files UI operations (chmod, compress, extract)

Dufs itself provides upload/download/serving, archive download (`?zip`), delete,
search and WebDAV, but does not expose chmod, archive creation or extraction.
The WebUI Files page now adds **Change permissions**, **Compress to .tar.gz**
and **Extract archive** actions plus the matching API/CLI/TUI operation:

```sh
r3panel files chmod shop public_html/index.php 644
r3panel files compress shop public_html
r3panel files extract shop bundle.tar.gz
r3panel files operation shop --kind chmod --path public_html/index.php --mode 644 --json
```

API: `POST /v1/users/{user_id}/files/operations` with
`{"kind":"chmod|compress|extract","path":"...","mode":"644"}` (mode only for
chmod; scoped API tokens need `files:write`; root or owning user; WebDAV/Files
must be enabled for the account). Requests are written as bounded JSON files
in the private helper queue spool (`.fop`) and the helper is woken; the handler
revalidates the user state, relative path (`files::validate_relative`),
ownership and mode. `chmod` accepts 1-4 octal digits up to `0777` (no setuid/
setgid/sticky bits), opens the target through anchored no-follow `openat2`
descriptors, verifies the tenant owns it, and applies `fchmod`; it never follows
symlinks. `compress` creates `<name>.tar.gz` beside the file/folder using root
`tar` argv executed as the tenant uid/gid (refusing existing destinations).
`extract` supports `.tar.gz`, `.tgz` and `.zip` into a new sibling directory;
tar member types are rejected unless regular file/directory, zip paths are
validated for absolute/`..`/control entries, and extraction runs as the tenant
uid. The API waits briefly for the bounded result file and otherwise returns
`pending`; the CLI waits up to 30 seconds. Install `unzip` (the installer adds
it to the package list) for `.zip` extraction. Dufs/WebDAV remains the direct
file protocol; these helper operations preserve the existing shared-kernel
tenant trust boundary (they do not add a container/sandbox).

## 10. PHP-FPM runtime, logs and admin operations

Pool configs now include `request_slowlog_timeout = 5s`, per-pool slowlog and
PHP `error_log` paths under `<run_dir>/<username>/php-fpm-<version>-{slow,error}.log`
(pre-created mode `0640` owner user, group `r3panel-web` so the panel can read
bounded tails), `catch_workers_output = yes` and `log_errors = on`. The main
FPM error log path remains `/var/log/php<version>-fpm.log`.

`GET /v1/php/runtime` (root/admin read), `r3panel php status [--json]`, and the
Packages page **PHP-FPM runtime** card show:

- configured PHP binaries/services, running shared masters, installed modules
  and missing baseline modules;
- static PHP lifecycle/EOL status (`active`, `security`, `eol`, `unknown`) with
  active-support and security-support end dates from the built-in table;
- per-user/version pools from SQLite/package limits: mode, `max_children`,
  config path/existence, live master pid, active child count and resident
  memory (from `/proc`), and `failed` when a pool config exists without a live
  master;
- bounded slowlog and PHP error-log tails (last 40 lines / 8 KiB max).

`POST /v1/php/reload` (root/admin write), `r3panel php reload [--json]`, the
TUI **Test and reload PHP-FPM** action and the Packages page button write the
`php-reload.req` helper marker. The helper runs `php-fpm<ver> -t` for every
configured version, then `systemctl reload` for active FPM services, writes an
`ok:`/`error:` result to the queue result file and removes the marker. The
panel never invokes root commands directly. `scripts/php-manage.sh test|reload`
remains the root shell alternative for package/version changes.

`php_shell_exec` is a **host-global** trusted-host setting, not a per-package
flag, so one package cannot silently re-enable shell execution for all tenants;
when true the pool `disable_functions` becomes `pcntl_exec,dl` (and PATH starts
with `/usr/local/bin`). Keep it false for untrusted multi-tenant hosts.

Per-domain INI settings support the safe keys listed in `docs/deployment.md`
(memory/input/uploads/timezone/session cookie flags/charset/output buffering);
security-sensitive keys such as `open_basedir`, `auto_prepend_file`,
`disable_functions`, `extension_dir`, `error_log`, `upload_tmp_dir`,
`allow_url_fopen` and `expose_php` stay locked. Root package install/remove/
enable/disable remains `scripts/php-manage.sh`; a root panel API to mutate host
PHP packages is intentionally not exposed because package installation is a
host maintenance operation (update `php_versions` in `r3panel.conf` and converge
afterward). Per-domain nginx error/access logs are not split into separate
files yet: hosted-site access still flows through the shared JSON bandwidth log
and nginx errors to the host error log, while PHP pool errors/slow requests are
visible per pool as above. Static EOL dates are code constants and must be
updated with PHP lifecycle releases.
