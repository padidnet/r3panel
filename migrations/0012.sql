-- Schema v12: optional per-database password accounts, encrypted secret
-- storage/rotation metadata, and database backup metadata.
--
-- Secret plaintext never enters SQLite: database_secrets stores a ChaCha20-
-- Poly1305 ciphertext and nonce sealed with the panel state key
-- (`secrets.key` in state_dir, mode 0600). The key is separate from state.db
-- so database copies do not expose plaintext credentials.

ALTER TABLE databases
    ADD COLUMN password_user INTEGER NOT NULL DEFAULT 0
    CHECK (password_user IN (0, 1));

CREATE TABLE database_secrets (
    database_id INTEGER PRIMARY KEY REFERENCES databases (id) ON DELETE CASCADE,
    ciphertext  TEXT NOT NULL,
    nonce       TEXT NOT NULL,
    version     INTEGER NOT NULL CHECK (version >= 1),
    created_at  INTEGER NOT NULL,
    rotated_at  INTEGER NOT NULL,
    CHECK (length(ciphertext) >= 32),
    CHECK (length(nonce) = 24)
) STRICT;

CREATE TABLE database_backups (
    id              INTEGER PRIMARY KEY,
    database_id     INTEGER NOT NULL REFERENCES databases (id) ON DELETE CASCADE,
    label           TEXT NOT NULL,
    size_bytes      INTEGER NOT NULL DEFAULT 0 CHECK (size_bytes >= 0),
    checksum_sha256 TEXT NOT NULL DEFAULT '',
    status          TEXT NOT NULL DEFAULT 'recorded'
                    CHECK (status IN ('recorded', 'verified', 'failed')),
    created_at      INTEGER NOT NULL,
    completed_at    INTEGER,
    CHECK (length(label) BETWEEN 1 AND 64),
    CHECK (
        checksum_sha256 = ''
        OR (
            length(checksum_sha256) = 64
            AND checksum_sha256 NOT GLOB '*[^0-9a-f]*'
        )
    )
) STRICT;

CREATE INDEX database_backups_database ON database_backups (database_id);

PRAGMA user_version = 12;
