# Adminer

`adminer.php` is Adminer 6.3.2, the single-file database manager.

- Source: https://github.com/vrana/adminer/releases/tag/v6.3.2
- File: `adminer-6.3.2.php`
- SHA-256: `ce483970a327d069b1e07e979b1e5fe201f5ba831a6f133b16edb8e404fc8ee3`
- License: Apache-2.0 or GPL-2.0 (see the header in `adminer.php`)

Install it root-owned outside every tenant tree:

```sh
install -d -m 0755 /usr/share/r3panel
install -m 0644 deploy/adminer/adminer.php /usr/share/r3panel/adminer.php
```

It is served by the tenant's PHP-FPM pool (the tenant uid), after the panel
API has authorized the request. No database password is needed: MariaDB's
`unix_socket` authentication maps the FPM uid to `r3panel_<id>`.

Open:

```text
https://panel.example.com/adminer/<id>/
```

Use server `localhost`, username `r3panel_<id>`, database `r3panel_<id>`, and
leave the password blank.

## Theme

Adminer automatically loads `adminer.css` when present beside `adminer.php`.
To use a theme, install its CSS as `/usr/share/r3panel/adminer.css` (root-owned
`0644`). Review the theme's license before installing it; for example:

- https://github.com/m-ristau/adminer-filamentish
- https://github.com/devknown/simple-theme
