-- Schema v14: hosting packages with per-user override columns and effective
-- values kept on users for helper/provisioning compatibility.
CREATE TABLE packages (
    id             INTEGER PRIMARY KEY,
    name           TEXT NOT NULL UNIQUE,
    quota_mb       INTEGER NOT NULL DEFAULT 0 CHECK (quota_mb >= 0),
    quota_inodes   INTEGER NOT NULL DEFAULT 0 CHECK (quota_inodes >= 0),
    bandwidth_mb   INTEGER NOT NULL DEFAULT 0 CHECK (bandwidth_mb >= 0),
    max_domains    INTEGER NOT NULL DEFAULT 0 CHECK (max_domains >= 0),
    max_databases  INTEGER NOT NULL DEFAULT 0 CHECK (max_databases >= 0),
    max_ssh_keys   INTEGER NOT NULL DEFAULT 0 CHECK (max_ssh_keys >= 0),
    max_cron_jobs  INTEGER NOT NULL DEFAULT 0 CHECK (max_cron_jobs >= 0),
    default_php    TEXT NOT NULL,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    CHECK (length(name) BETWEEN 2 AND 32),
    CHECK (name GLOB '[a-z]*'),
    CHECK (name NOT GLOB '*[^a-z0-9_-]*'),
    CHECK (length(default_php) BETWEEN 3 AND 16)
) STRICT;

ALTER TABLE users ADD COLUMN package_id INTEGER REFERENCES packages (id) ON DELETE SET NULL;
CREATE INDEX users_package ON users (package_id);

CREATE TABLE user_overrides (
    user_id        INTEGER PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    quota_mb       INTEGER CHECK (quota_mb IS NULL OR quota_mb >= 0),
    quota_inodes   INTEGER CHECK (quota_inodes IS NULL OR quota_inodes >= 0),
    bandwidth_mb   INTEGER CHECK (bandwidth_mb IS NULL OR bandwidth_mb >= 0),
    max_domains    INTEGER CHECK (max_domains IS NULL OR max_domains >= 0),
    max_databases  INTEGER CHECK (max_databases IS NULL OR max_databases >= 0),
    max_ssh_keys   INTEGER CHECK (max_ssh_keys IS NULL OR max_ssh_keys >= 0),
    max_cron_jobs  INTEGER CHECK (max_cron_jobs IS NULL OR max_cron_jobs >= 0),
    php            TEXT CHECK (php IS NULL OR length(php) BETWEEN 3 AND 16)
) STRICT;

PRAGMA user_version = 14;
