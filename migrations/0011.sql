-- Schema v11: username is the immutable OS identity and /home/<username> path.
--
-- This is a pre-1.0 clean break: old r3panel_<id> Unix accounts and
-- /srv/r3panel/<id> homes cannot be renamed transparently while preserving
-- operating-system files, MariaDB grants and backups. Existing RC data must be
-- recreated/migrated offline. Numeric users.id remains the internal UID/GID and
-- relational key; it is never used in an OS/path/database name after v11.

PRAGMA foreign_keys = OFF;

DROP TABLE IF EXISTS cron_jobs;
DROP TABLE IF EXISTS user_keys;
DROP TABLE IF EXISTS databases;
DROP TABLE IF EXISTS sessions;
DROP TABLE IF EXISTS idempotency;
DROP TABLE IF EXISTS audit;
DROP TABLE IF EXISTS domains;
DROP TABLE IF EXISTS users;
DROP TABLE IF EXISTS login_throttle;
DROP TABLE IF EXISTS meta;

CREATE TABLE meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT;

INSERT INTO meta (key, value) VALUES
    ('schema_version', '11'),
    ('next_id', '30000');

CREATE TABLE users (
    id             INTEGER PRIMARY KEY,
    username       TEXT NOT NULL UNIQUE,
    display_name   TEXT NOT NULL DEFAULT '',
    password_hash  TEXT NOT NULL,
    role           TEXT NOT NULL DEFAULT 'user' CHECK (role IN ('root', 'user')),
    disabled       INTEGER NOT NULL DEFAULT 0 CHECK (disabled IN (0, 1)),
    root           TEXT NOT NULL UNIQUE,
    php            TEXT NOT NULL,
    state          TEXT NOT NULL DEFAULT 'stopped'
                   CHECK (state IN ('starting', 'running', 'stopping', 'stopped',
                                    'deleting', 'deleted', 'error')),
    deleted_at     INTEGER,
    quota_mb       INTEGER NOT NULL DEFAULT 0 CHECK (quota_mb >= 0),
    quota_inodes   INTEGER NOT NULL DEFAULT 0 CHECK (quota_inodes >= 0),
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    CHECK (id BETWEEN 20000 AND 59999),
    CHECK (length(username) BETWEEN 2 AND 32),
    CHECK (username GLOB '[a-z][a-z0-9_]*'),
    CHECK (username NOT GLOB '*[^a-z0-9_]*'),
    CHECK (length(display_name) <= 64),
    CHECK (root LIKE '/%'),
    CHECK ((state = 'deleted') = (deleted_at IS NOT NULL))
) STRICT;

CREATE INDEX users_state ON users (state);

CREATE TABLE domains (
    host          TEXT PRIMARY KEY,
    user_id       INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    web_path      TEXT NOT NULL DEFAULT 'public_html',
    php           TEXT NOT NULL,
    verify_token  TEXT NOT NULL,
    verify_status TEXT NOT NULL DEFAULT 'pending'
                  CHECK (verify_status IN ('pending', 'verified', 'failing')),
    verified_at   INTEGER,
    checked_at    INTEGER,
    failed_at     INTEGER,
    CHECK (length(web_path) BETWEEN 1 AND 512),
    CHECK (length(php) BETWEEN 3 AND 16),
    CHECK (length(verify_token) = 64),
    CHECK (verify_token NOT GLOB '*[^0-9a-f]*'),
    CHECK ((verify_status IN ('verified', 'failing')) = (verified_at IS NOT NULL)),
    CHECK ((verify_status = 'failing') = (failed_at IS NOT NULL))
) STRICT;

CREATE INDEX domains_user ON domains (user_id);

CREATE TABLE databases (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name       TEXT NOT NULL UNIQUE,
    state      TEXT NOT NULL DEFAULT 'active' CHECK (state IN ('active', 'deleting')),
    created_at INTEGER NOT NULL,
    CHECK (length(name) BETWEEN 3 AND 64)
) STRICT;

CREATE INDEX databases_user ON databases (user_id);

CREATE TABLE user_keys (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    public_key  TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    UNIQUE (user_id, name),
    UNIQUE (user_id, fingerprint),
    CHECK (length(name) BETWEEN 1 AND 64),
    CHECK (length(public_key) BETWEEN 8 AND 4096),
    CHECK (length(fingerprint) = 50),
    CHECK (fingerprint LIKE 'SHA256:%')
) STRICT;

CREATE INDEX user_keys_user ON user_keys (user_id);

CREATE TABLE cron_jobs (
    id              INTEGER PRIMARY KEY,
    user_id         INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    schedule        TEXT NOT NULL,
    command         TEXT NOT NULL,
    enabled         INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    timeout_seconds INTEGER NOT NULL DEFAULT 3600 CHECK (timeout_seconds >= 0),
    memory_mb       INTEGER NOT NULL DEFAULT 512 CHECK (memory_mb >= 0),
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    CHECK (length(schedule) BETWEEN 9 AND 128),
    CHECK (length(command) BETWEEN 1 AND 1024)
) STRICT;

CREATE INDEX cron_jobs_user ON cron_jobs (user_id);

CREATE TABLE sessions (
    token_hash          BLOB PRIMARY KEY,
    user_id             INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    csrf                BLOB NOT NULL,
    created_at          INTEGER NOT NULL,
    expires_at          INTEGER NOT NULL,
    absolute_expires_at INTEGER NOT NULL
) STRICT;

CREATE INDEX sessions_expiry ON sessions (expires_at);

CREATE TABLE audit (
    id             INTEGER PRIMARY KEY,
    ts             INTEGER NOT NULL,
    user_id        INTEGER,
    target_user_id INTEGER,
    action         TEXT NOT NULL,
    detail         TEXT NOT NULL DEFAULT ''
) STRICT;

CREATE INDEX audit_ts ON audit (ts);

CREATE TABLE idempotency (
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    key        TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    status     INTEGER NOT NULL,
    body       TEXT NOT NULL,
    PRIMARY KEY (user_id, key)
) STRICT;

CREATE INDEX idempotency_created ON idempotency (created_at);

CREATE TABLE login_throttle (
    scope        TEXT NOT NULL CHECK (scope IN ('username', 'ip')),
    subject      TEXT NOT NULL,
    failures     INTEGER NOT NULL CHECK (failures >= 0),
    window_start INTEGER NOT NULL,
    PRIMARY KEY (scope, subject)
) STRICT;

CREATE INDEX login_throttle_window ON login_throttle (window_start);

PRAGMA user_version = 11;
PRAGMA foreign_keys = ON;
