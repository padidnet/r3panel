# Deployment

r3panel expects a host with systemd, nginx, php-fpm, MariaDB and filesystem
project quotas. Debian 12/13 are the reference platforms.

## 1. Host prerequisites

```sh
groupadd --system r3panel-web
useradd --system --no-create-home --home-dir /nonexistent \
    --shell /usr/sbin/nologin --gid r3panel-web r3panel
usermod -aG r3panel-web www-data        # the nginx worker
install -d -m 0750 /var/lib/r3panel /etc/r3panel
install -d -m 0755 /etc/nginx/r3panel /etc/nginx/r3panel/generated
install -d -m 0755 /srv/r3panel
chown r3panel:r3panel-web /var/lib/r3panel
install -m 0644 deploy/nginx/empty.map /etc/nginx/r3panel/generated/tenants.map
install -m 0644 deploy/tmpfiles/r3panel.conf /etc/tmpfiles.d/r3panel.conf
systemd-tmpfiles --create /etc/tmpfiles.d/r3panel.conf
```

`/run/r3panel` and its `queue` are recreated by tmpfiles at boot; `r3panel init`
also creates them for a first run. The runtime root is `0751` so a tenant can
traverse to its own cron wrapper, while each tenant directory stays `0750`.

The cron unit invokes the wrapper through `/bin/sh` because `/run` is commonly
mounted `noexec`.

## 2. Binaries and configuration

```sh
install -m 0755 r3panel /usr/local/bin/r3panel
install -m 0755 r3panel-helper /usr/local/libexec/r3panel-helper
install -m 0644 deploy/systemd/r3panel-*.* /etc/systemd/system/
systemctl daemon-reload
```

Create `/etc/r3panel/r3panel.conf` (mode `0640`):

```ini
state_dir       = /var/lib/r3panel
tenant_root     = /srv/r3panel
run_dir         = /run/r3panel
nginx_map       = /etc/nginx/r3panel/generated/tenants.map
id_base         = 30000

php_pool_dir    = /etc/php/{version}/fpm/pool.d
php_fpm_bin     = /usr/sbin/php-fpm{version}
php_fpm_service = php{version}-fpm
php_cli_bin     = /usr/bin/php{version}
nginx_bin       = /usr/sbin/nginx
nginx_service   = nginx
mysql_bin       = /usr/bin/mariadb
db_charset      = utf8mb4
db_collation    = utf8mb4_unicode_ci
retention_days  = 7
quota_backend   = ext4
```

## 3. nginx

Include the generated map and the static site inside `http {}`:

```nginx
include /etc/nginx/r3panel/generated/*.map;
include /etc/nginx/r3panel/site.conf;
```

Copy `deploy/nginx/r3panel-site.conf` to `/etc/nginx/r3panel/site.conf`
(root-owned, `0644`) and `deploy/nginx/empty.map` to
`/etc/nginx/r3panel/generated/tenants.map` so nginx starts before the first
reconcile. TLS is optional and operator-managed.

The generated directory is root-owned. The panel cannot write routing policy;
only `r3panel-helper` regenerates the map from validated, derived targets.

## 4. Units

```sh
systemctl enable --now r3panel-queue.path
systemctl enable --now r3panel-helper.timer
```

`r3panel-helper.service` is triggered by the path unit and the timer; it is not
enabled directly. `r3panel-cron@<id>.timer` instances are managed by the helper.

The `r3panel.service` unit is not shipped yet: it will appear with the web API
(`r3panel serve`). Until then the CLI is the only panel interface.

## 5. First tenant

```sh
r3panel doctor
r3panel tenant add shop --php 8.2 --quota-mb 2048
r3panel domain add 30000 shop.example.com
```

Adding the tenant writes a queue request; systemd starts the helper, which
creates the user, tree, quota, database account, pool and timer.
