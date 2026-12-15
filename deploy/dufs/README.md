# Dufs

Dufs is the per-user web file manager and WebDAV server. It is a separate
root-owned binary, not vendored here.

- Version: `0.47.0` (same version used for testing)
- Source: https://github.com/sigoden/dufs
- License: MIT
- Fetcher: [`fetch.sh`](fetch.sh) downloads the pinned release tarball,
  verifies the tarball and extracted binary SHA-256, and installs the binary
  root-owned `0755`.

Pinned assets:

| Architecture | Asset | Tarball SHA-256 | Binary SHA-256 |
|---|---|---|---|
| x86_64 | `dufs-v0.47.0-x86_64-unknown-linux-musl.tar.gz` | `c715c44b195f6133ca0f47e6fdc8d6015ec64b7fd9ac8e1c578ca23a92206aa4` | `25d56e3feecf14face7b3216abcfafdf327800177a74b1e47e3e4e06df1483d7` |
| aarch64 | `dufs-v0.47.0-aarch64-unknown-linux-musl.tar.gz` | `faf1c961ad47c5d636b14956b6279e1278453517cd5d3c274d21d522b495800a` | `c9b6d24f7c81e73813b80c38ece3d8d2d13383bf353ecbf7811582f061716f5a` |

Install root-owned:

```sh
deploy/dufs/fetch.sh /usr/bin/dufs
```

`fetch.sh` requires `curl` or `wget`, `sha256sum`, `tar` and root (the
installed binary must stay root-owned). It supports x86_64 and aarch64; add a
pinned asset/checksum for another architecture before using it. To upgrade,
review the upstream release, update `VERSION` and the per-architecture
checksums in `fetch.sh`, then re-run it.

The static systemd template `r3panel-dufs@.service` reads
`/etc/r3panel/files.env` and runs Dufs as `<username>:<username>` against
`/home/<username>`. It binds a user-private Unix socket
(`/run/r3panel/<username>/dufs/dufs.sock`); the public nginx-facing socket
`/run/r3panel/<username>/files.sock` is owned by `r3panel-files@<username>.socket` and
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
