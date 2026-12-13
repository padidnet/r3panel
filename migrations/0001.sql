-- r3panel schema v1.
--
-- Panel state only. Each tenant's application database lives in its own
-- MariaDB database; the panel stores no application passwords.
--
-- Identity rules:
--   * tenants.id is immutable and is also the Unix uid and gid
--   * tenants.username is a changeable human label, unique only for display
--   * users.id is immutable; users.username is the changeable login name

PRAGMA user_version = 1;

CREATE TABLE meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT;

INSERT INTO meta (key, value) VALUES
    ('schema_version', '1'),
    ('next_id', '30000');

CREATE TABLE tenants (
    id           INTEGER PRIMARY KEY,
    username     TEXT NOT NULL UNIQUE,
    root         TEXT NOT NULL UNIQUE,
    php          TEXT NOT NULL,
    state        TEXT NOT NULL DEFAULT 'stopped'
                 CHECK (state IN ('starting', 'running', 'stopping', 'stopped',
                                  'deleting', 'deleted', 'error')),
    deleted_at   INTEGER,
    quota_mb     INTEGER NOT NULL DEFAULT 0 CHECK (quota_mb >= 0),
    quota_inodes INTEGER NOT NULL DEFAULT 0 CHECK (quota_inodes >= 0),
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    CHECK (id BETWEEN 20000 AND 59999),
    CHECK (length(username) BETWEEN 2 AND 32),
    CHECK (username GLOB '[a-z0-9]*'),
    CHECK (username NOT GLOB '*[^a-z0-9_-]*'),
    CHECK (php IN ('8.2', '8.5')),
    CHECK (root LIKE '/%'),
    CHECK ((state = 'deleted') = (deleted_at IS NOT NULL))
) STRICT;

CREATE TABLE domains (
    host          TEXT PRIMARY KEY,
    tenant_id     INTEGER NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    verify_token  TEXT NOT NULL,
    verify_status TEXT NOT NULL DEFAULT 'pending'
                  CHECK (verify_status IN ('pending', 'verified')),
    verified_at   INTEGER,
    checked_at    INTEGER,
    CHECK (length(verify_token) = 64),
    CHECK (verify_token NOT GLOB '*[^0-9a-f]*'),
    CHECK ((verify_status = 'verified') = (verified_at IS NOT NULL))
) STRICT;

CREATE INDEX domains_tenant ON domains (tenant_id);

CREATE TABLE users (
    id            INTEGER PRIMARY KEY,
    username      TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    role          TEXT NOT NULL DEFAULT 'user' CHECK (role IN ('root', 'user')),
    disabled      INTEGER NOT NULL DEFAULT 0 CHECK (disabled IN (0, 1)),
    created_at    INTEGER NOT NULL,
    CHECK (length(username) BETWEEN 2 AND 32)
) STRICT;

CREATE TABLE user_tenants (
    user_id   INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    tenant_id INTEGER NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, tenant_id)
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
    id        INTEGER PRIMARY KEY,
    ts        INTEGER NOT NULL,
    user_id   INTEGER,
    tenant_id INTEGER,
    action    TEXT NOT NULL,
    detail    TEXT NOT NULL DEFAULT ''
) STRICT;

CREATE INDEX audit_ts ON audit (ts);
