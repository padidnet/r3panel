# Systemd rehearsal — 2026-12-13

Host: the retired Pizza zone (`85.17.118.197`), Debian 12, nginx 1.22,
PHP-FPM 8.2, MariaDB 10.11, ext4 root without project quota support.

Binary: `v0.1.0-rc.3` static musl, installed from the GitHub release.

## What was exercised

| Step | Result |
|---|---|
| `r3panel init` as the panel user | state and queue created; empty map written |
| `tenant add shop` | queue request → path unit → helper created group/user, tree, database account, pool, readiness, cron wrapper, timer |
| `domain add 30000 shop.test` | map written, helper reloaded nginx |
| `GET /` with `Host: shop.test` | **200** from the tenant PHP app |
| unknown host | **421** |
| `tenant stop` | readiness and pool removed; **503**, timer disabled |
| `tenant start` | pool and readiness restored; **200** |
| cron timer | tenant `cron.php` ran; output written |
| `tenant delete --yes` | domains removed, map emptied, tree moved to trash, database dropped; **421** |
| `purge` after backdating `deleted_at` | row, trash and Unix identity removed (`v0.1.0-rc.5`) |
| quota | not exercised: ext4 project quota is not enabled on this host; `quota_backend=none` |

## Findings that changed the code

1. **`/run` is `noexec`.** A wrapper executed directly from `/run` failed with
   `203/EXEC`; the cron unit now runs `/bin/sh /run/r3panel/<id>/cron`.
2. **Tenant trees must be readable by nginx.** The tree is now
   `r3panel_<id>:r3panel-web`, mode `2750`, so files inherit the group the
   nginx worker belongs to.
3. **`RestrictSUIDSGID` blocks setgid trees.** The helper unit disables that
   one restriction; the trade-off is documented in the unit.
4. **The helper needs `/var/log` and AF_INET.** `php-fpm -t` opens its error
   log, and `nginx -t` creates listening sockets; both are now allowed.
5. **Domain add was not idempotent.** A failure after the database insert left
   a duplicate; a retry now reconciles the same owner instead of erroring.
6. **The panel must never author routing policy.** The first version let the
   panel write the map, which meant a panel compromise could choose any root or
   FastCGI socket (confused deputy). The map is now root-owned and written only
   by the helper from validated, derived targets; the panel writes intent to
   SQLite. `disable_symlinks on` closes the tenant-symlink file-read path.

## Not covered

- Filesystem project quotas (needs XFS `pquota` or ext4 project feature).
- TLS (out of core scope).
- Panel web API (`r3panel serve` not implemented yet).
- aarch64 (built by CI, not run here).

## Host state after the rehearsal

- `nginx.service` enabled and listening on `:80` with the r3panel includes.
- `caddy.service` disabled; it held `:80`/`:443` before. The previous nginx
  configuration is backed up at
  `/root/r3panel-rehearsal/nginx-backup/etc-nginx.tgz`.
- `r3panel-queue.path` and `r3panel-helper.timer` enabled; no tenant timers.
- Panel database empty (schema 2), queue empty, generated map contains only
  defaults, verified store empty and `0600` in a `0700` root-owned directory.
