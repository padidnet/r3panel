-- Schema v20: modular hosting feature gates, first-class apps, three-kind
-- domains, optional sub-path routes and per-domain PHP settings.
--
-- Feature flags live on packages and nullable per-user overrides. Effective
-- values are resolved by the shared control service and checked by the
-- privileged helper before provisioning/starting any unit, socket or group.

PRAGMA foreign_keys = OFF;

CREATE TABLE packages_v20 (
    id                  INTEGER PRIMARY KEY,
    name                TEXT NOT NULL UNIQUE,
    quota_mb            INTEGER NOT NULL DEFAULT 0 CHECK (quota_mb >= 0),
    quota_inodes        INTEGER NOT NULL DEFAULT 0 CHECK (quota_inodes >= 0),
    bandwidth_mb        INTEGER NOT NULL DEFAULT 0 CHECK (bandwidth_mb >= 0),
    max_domains         INTEGER NOT NULL DEFAULT 1 CHECK (max_domains >= 0),
    max_databases       INTEGER NOT NULL DEFAULT 1 CHECK (max_databases >= 0),
    max_ssh_keys        INTEGER NOT NULL DEFAULT 0 CHECK (max_ssh_keys >= 0),
    max_cron_jobs       INTEGER NOT NULL DEFAULT 0 CHECK (max_cron_jobs >= 0),
    default_php         TEXT NOT NULL,
    created_at          INTEGER NOT NULL,
    updated_at          INTEGER NOT NULL,
    cpu_quota_percent   INTEGER NOT NULL DEFAULT 0 CHECK (cpu_quota_percent >= 0),
    memory_limit_mb     INTEGER NOT NULL DEFAULT 0 CHECK (memory_limit_mb >= 0),
    io_weight           INTEGER NOT NULL DEFAULT 0 CHECK (io_weight >= 0 AND io_weight <= 10000),
    max_processes       INTEGER NOT NULL DEFAULT 0 CHECK (max_processes >= 0),
    bandwidth_rate_kbps INTEGER NOT NULL DEFAULT 0 CHECK (bandwidth_rate_kbps >= 0),
    sftp_enabled        INTEGER NOT NULL DEFAULT 1 CHECK (sftp_enabled IN (0, 1)),
    webdav_enabled      INTEGER NOT NULL DEFAULT 1 CHECK (webdav_enabled IN (0, 1)),
    ssh_shell_enabled   INTEGER NOT NULL DEFAULT 0 CHECK (ssh_shell_enabled IN (0, 1)),
    php_enabled         INTEGER NOT NULL DEFAULT 1 CHECK (php_enabled IN (0, 1)),
    php_mode            TEXT NOT NULL DEFAULT 'shared' CHECK (php_mode IN ('shared', 'isolated')),
    max_apps            INTEGER NOT NULL DEFAULT 0 CHECK (max_apps >= 0),
    cron_enabled        INTEGER NOT NULL DEFAULT 1 CHECK (cron_enabled IN (0, 1)),
    CHECK (length(name) BETWEEN 2 AND 32),
    CHECK (name GLOB '[a-z]*'),
    CHECK (name NOT GLOB '*[^a-z0-9_-]*'),
    CHECK (length(default_php) BETWEEN 3 AND 16),
    CHECK (NOT (ssh_shell_enabled = 1 AND sftp_enabled = 0))
) STRICT;

INSERT INTO packages_v20
    (id, name, quota_mb, quota_inodes, bandwidth_mb, max_domains, max_databases,
     max_ssh_keys, max_cron_jobs, default_php, created_at, updated_at,
     cpu_quota_percent, memory_limit_mb, io_weight, max_processes,
     bandwidth_rate_kbps)
SELECT id, name, quota_mb, quota_inodes, bandwidth_mb, max_domains, max_databases,
       max_ssh_keys, max_cron_jobs, default_php, created_at, updated_at,
       cpu_quota_percent, memory_limit_mb, io_weight, max_processes,
       bandwidth_rate_kbps
  FROM packages;

DROP TABLE packages;
ALTER TABLE packages_v20 RENAME TO packages;

CREATE TABLE user_overrides_v20 (
    user_id             INTEGER PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    quota_mb            INTEGER CHECK (quota_mb IS NULL OR quota_mb >= 0),
    quota_inodes        INTEGER CHECK (quota_inodes IS NULL OR quota_inodes >= 0),
    bandwidth_mb        INTEGER CHECK (bandwidth_mb IS NULL OR bandwidth_mb >= 0),
    max_domains         INTEGER CHECK (max_domains IS NULL OR max_domains >= 0),
    max_databases       INTEGER CHECK (max_databases IS NULL OR max_databases >= 0),
    max_ssh_keys        INTEGER CHECK (max_ssh_keys IS NULL OR max_ssh_keys >= 0),
    max_cron_jobs       INTEGER CHECK (max_cron_jobs IS NULL OR max_cron_jobs >= 0),
    php                 TEXT CHECK (php IS NULL OR length(php) BETWEEN 3 AND 16),
    cpu_quota_percent   INTEGER CHECK (cpu_quota_percent IS NULL OR cpu_quota_percent >= 0),
    memory_limit_mb     INTEGER CHECK (memory_limit_mb IS NULL OR memory_limit_mb >= 0),
    io_weight           INTEGER CHECK (io_weight IS NULL OR (io_weight >= 0 AND io_weight <= 10000)),
    max_processes       INTEGER CHECK (max_processes IS NULL OR max_processes >= 0),
    bandwidth_rate_kbps INTEGER CHECK (bandwidth_rate_kbps IS NULL OR bandwidth_rate_kbps >= 0),
    sftp_enabled        INTEGER CHECK (sftp_enabled IS NULL OR sftp_enabled IN (0, 1)),
    webdav_enabled      INTEGER CHECK (webdav_enabled IS NULL OR webdav_enabled IN (0, 1)),
    ssh_shell_enabled   INTEGER CHECK (ssh_shell_enabled IS NULL OR ssh_shell_enabled IN (0, 1)),
    php_enabled         INTEGER CHECK (php_enabled IS NULL OR php_enabled IN (0, 1)),
    php_mode            TEXT CHECK (php_mode IS NULL OR php_mode IN ('shared', 'isolated')),
    max_apps            INTEGER CHECK (max_apps IS NULL OR max_apps >= 0),
    cron_enabled        INTEGER CHECK (cron_enabled IS NULL OR cron_enabled IN (0, 1)),
    CHECK (NOT (ssh_shell_enabled = 1 AND sftp_enabled = 0))
) STRICT;

INSERT INTO user_overrides_v20
    (user_id, quota_mb, quota_inodes, bandwidth_mb, max_domains, max_databases,
     max_ssh_keys, max_cron_jobs, php, cpu_quota_percent, memory_limit_mb,
     io_weight, max_processes, bandwidth_rate_kbps)
SELECT user_id, quota_mb, quota_inodes, bandwidth_mb, max_domains, max_databases,
       max_ssh_keys, max_cron_jobs, php, cpu_quota_percent, memory_limit_mb,
       io_weight, max_processes, bandwidth_rate_kbps
  FROM user_overrides;

DROP TABLE user_overrides;
ALTER TABLE user_overrides_v20 RENAME TO user_overrides;

CREATE TABLE apps (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    runtime     TEXT NOT NULL CHECK (runtime IN ('python', 'node', 'lua', 'binary', 'custom')),
    working_dir TEXT NOT NULL DEFAULT '.' CHECK (length(working_dir) BETWEEN 1 AND 512),
    command     TEXT NOT NULL CHECK (length(command) BETWEEN 1 AND 1024),
    env_json    TEXT NOT NULL DEFAULT '{}' CHECK (length(env_json) <= 16384),
    port        INTEGER CHECK (port IS NULL OR (port BETWEEN 1024 AND 65535)),
    autostart   INTEGER NOT NULL DEFAULT 1 CHECK (autostart IN (0, 1)),
    enabled     INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    UNIQUE (user_id, name),
    CHECK (length(name) BETWEEN 1 AND 32),
    CHECK (name GLOB '[a-z0-9]*'),
    CHECK (name NOT GLOB '*[^a-z0-9_-]*')
) STRICT;

CREATE INDEX apps_user ON apps (user_id);

CREATE TABLE domains_v20 (
    host                 TEXT PRIMARY KEY,
    user_id              INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    target_kind          TEXT NOT NULL DEFAULT 'php'
                         CHECK (target_kind IN ('php', 'static', 'app')),
    web_path             TEXT NOT NULL DEFAULT 'public_html'
                         CHECK (length(web_path) BETWEEN 1 AND 512),
    php                  TEXT NOT NULL DEFAULT ''
                         CHECK (length(php) <= 16),
    php_settings_json    TEXT NOT NULL DEFAULT '{}'
                         CHECK (length(php_settings_json) <= 4096),
    php_extensions_json  TEXT NOT NULL DEFAULT '[]'
                         CHECK (length(php_extensions_json) <= 4096),
    spa_fallback         INTEGER NOT NULL DEFAULT 0 CHECK (spa_fallback IN (0, 1)),
    app_id               INTEGER REFERENCES apps (id) ON DELETE SET NULL,
    target_port          INTEGER CHECK (target_port IS NULL OR (target_port BETWEEN 1024 AND 65535)),
    verify_token         TEXT NOT NULL,
    verify_status        TEXT NOT NULL DEFAULT 'pending'
                         CHECK (verify_status IN ('pending', 'verified', 'failing')),
    verified_at          INTEGER,
    checked_at           INTEGER,
    failed_at            INTEGER,
    CHECK (length(verify_token) = 64),
    CHECK (verify_token NOT GLOB '*[^0-9a-f]*'),
    CHECK ((verify_status IN ('verified', 'failing')) = (verified_at IS NOT NULL)),
    CHECK ((verify_status = 'failing') = (failed_at IS NOT NULL)),
    CHECK (target_kind != 'php' OR length(php) BETWEEN 3 AND 16),
    CHECK (target_kind != 'app' OR (app_id IS NOT NULL OR target_port IS NOT NULL))
) STRICT;

INSERT INTO domains_v20
    (host, user_id, target_kind, web_path, php, php_settings_json,
     php_extensions_json, spa_fallback, app_id, target_port, verify_token,
     verify_status, verified_at, checked_at, failed_at)
SELECT host, user_id, 'php', web_path, php, '{}', '[]', 0, NULL, NULL,
       verify_token, verify_status, verified_at, checked_at, failed_at
  FROM domains;

DROP TABLE domains;
ALTER TABLE domains_v20 RENAME TO domains;
CREATE INDEX domains_user ON domains (user_id);
CREATE INDEX domains_app ON domains (app_id);

CREATE TABLE domain_path_routes (
    id           INTEGER PRIMARY KEY,
    domain_host  TEXT NOT NULL REFERENCES domains (host) ON DELETE CASCADE,
    path_prefix  TEXT NOT NULL,
    target_kind  TEXT NOT NULL CHECK (target_kind IN ('app', 'static')),
    app_id       INTEGER REFERENCES apps (id) ON DELETE SET NULL,
    target_port  INTEGER CHECK (target_port IS NULL OR (target_port BETWEEN 1024 AND 65535)),
    web_path     TEXT NOT NULL DEFAULT '',
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    UNIQUE (domain_host, path_prefix),
    CHECK (length(path_prefix) BETWEEN 1 AND 255),
    CHECK (path_prefix GLOB '/*' AND path_prefix GLOB '*/'),
    CHECK (target_kind != 'app' OR (app_id IS NOT NULL OR target_port IS NOT NULL)),
    CHECK (target_kind != 'static' OR (length(web_path) BETWEEN 1 AND 512))
) STRICT;

CREATE INDEX domain_path_routes_domain ON domain_path_routes (domain_host);

PRAGMA user_version = 20;
PRAGMA foreign_keys = ON;
