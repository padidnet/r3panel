# Dufs

Dufs is the per-tenant web file manager and WebDAV server. It is a separate
root-owned binary, not vendored here.

- Version: `0.47.0` (same version used for testing)
- Source: https://github.com/sigoden/dufs
- License: MIT
- Release asset: `dufs-v0.47.0-x86_64-unknown-linux-musl.tar.gz`
- Tarball SHA-256: `c715c44b195f6133ca0f47e6fdc8d6015ec64b7fd9ac8e1c578ca23a92206aa4`
- x86_64 musl binary SHA-256: `25d56e3feecf14face7b3216abcfafdf327800177a74b1e47e3e4e06df1483d7`

Install root-owned:

```sh
install -m 0755 dufs /usr/bin/dufs
```

The static systemd template `r3panel-dufs@.service` reads
`/etc/r3panel/files.env` and runs Dufs as `r3panel_<id>:r3panel_<id>` against
`/srv/r3panel/<id>`. It binds a tenant-private Unix socket
(`/run/r3panel/<id>/dufs/dufs.sock`); the public nginx-facing socket
`/run/r3panel/<id>/files.sock` is owned by `r3panel-files@<id>.socket` and
bridged by `systemd-socket-proxyd`.

## Optional theme

The `dufs-strata` theme (https://github.com/mcking-07/dufs-strata, MIT) is
supported through Dufs's `--assets` option. Download a release, extract it into
a root-owned directory, and set the path in `/etc/r3panel/files.env`:

```sh
install -d -m 0755 /usr/share/r3panel/dufs-assets
# extract dufs-strata.zip contents here (index.html, config.json, ...)
# /etc/r3panel/files.env:
# R3PANEL_DUFS_ASSETS=/usr/share/r3panel/dufs-assets
systemctl restart 'r3panel-dufs@*.service'
```

Dufs reads `index.html` at startup and serves every file in the assets
directory without authentication. Keep only reviewed theme files there and
review the theme license before installing it.
