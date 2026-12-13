-- r3panel schema v1.
--
-- Panel state only. Each tenant's application database lives in its own
-- MariaDB database; panel secrets (application passwords) are deliberately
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
    slug         TEXT PRIMARY KEY,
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
    CHECK (length(slug) BETWEEN 2 AND 28),
    CHECK (slug GLOB '[a-z0-9]*'),
    CHECK (slug NOT GLOB '*[^a-z0-9_-]*'),
    CHECK (php IN ('8.2', '8.5')),
    CHECK (root LIKE '/%')
) STRICT;

CREATE TABLE domains (
    host   TEXT PRIMARY KEY,
    tenant TEXT NOT NULL REFERENCES tenants (slug) ON DELETE CASCADE
) STRICT;

CREATE INDEX domains_tenant ON domains (tenant);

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
    tenant  TEXT NOT NULL REFERENCES tenants (slug) ON DELETE CASCADE,
    role    TEXT NOT NULL DEFAULT 'owner' CHECK (role IN ('owner', 'viewer')),
    PRIMARY KEY (user_id, tenant)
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
    tenant  TEXT,
    action  TEXT NOT NULL,
    detail  TEXT NOT NULL DEFAULT ''
) STRICT;

CREATE INDEX audit_ts ON audit (ts);
