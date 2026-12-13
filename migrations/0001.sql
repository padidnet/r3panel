-- r3panel schema v1.
--
-- This database holds panel state only. Each tenant's bot data lives in its own
-- MariaDB database; panel secrets (bot tokens, webhook secrets) are deliberately
-- NOT stored here.

PRAGMA user_version = 1;

CREATE TABLE meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT;

INSERT INTO meta (key, value) VALUES
    ('schema_version', '1'),
    ('next_uid', '30000');

CREATE TABLE tenants (
    bot_id       TEXT PRIMARY KEY,
    uid          INTEGER NOT NULL UNIQUE,
    gid          INTEGER NOT NULL,
    root         TEXT NOT NULL UNIQUE,
    php          TEXT NOT NULL,
    state        TEXT NOT NULL DEFAULT 'stopped'
                 CHECK (state IN ('starting', 'running', 'stopping', 'stopped', 'error')),
    quota_mb     INTEGER NOT NULL DEFAULT 0 CHECK (quota_mb >= 0),
    quota_inodes INTEGER NOT NULL DEFAULT 0 CHECK (quota_inodes >= 0),
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    CHECK (length(bot_id) BETWEEN 6 AND 16),
    CHECK (bot_id NOT GLOB '*[^0-9]*'),
    CHECK (bot_id GLOB '[1-9]*'),
    CHECK (php IN ('8.2', '8.5')),
    CHECK (root LIKE '/%')
) STRICT;

CREATE TABLE domains (
    host   TEXT PRIMARY KEY,
    bot_id TEXT NOT NULL REFERENCES tenants (bot_id) ON DELETE CASCADE,
    kind   TEXT NOT NULL CHECK (kind IN ('site', 'webhook'))
) STRICT;

CREATE INDEX domains_bot ON domains (bot_id);

CREATE TABLE users (
    id            INTEGER PRIMARY KEY,
    username      TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    role          TEXT NOT NULL DEFAULT 'user' CHECK (role IN ('admin', 'user')),
    disabled      INTEGER NOT NULL DEFAULT 0 CHECK (disabled IN (0, 1)),
    created_at    INTEGER NOT NULL
) STRICT;

CREATE TABLE user_tenants (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    bot_id  TEXT NOT NULL REFERENCES tenants (bot_id) ON DELETE CASCADE,
    role    TEXT NOT NULL DEFAULT 'owner' CHECK (role IN ('owner', 'viewer')),
    PRIMARY KEY (user_id, bot_id)
) STRICT;

CREATE TABLE sessions (
    token_hash BLOB PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    csrf       BLOB NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
) STRICT;

CREATE INDEX sessions_expiry ON sessions (expires_at);

CREATE TABLE audit (
    id      INTEGER PRIMARY KEY,
    ts      INTEGER NOT NULL,
    user_id INTEGER,
    bot_id  TEXT,
    action  TEXT NOT NULL,
    detail  TEXT NOT NULL DEFAULT ''
) STRICT;

CREATE INDEX audit_ts ON audit (ts);
