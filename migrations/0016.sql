-- Schema v16: scoped API tokens for third-party automation. Only SHA-256
-- hashes of the high-entropy token secrets are stored; scopes are canonical
-- comma-separated capability names.
CREATE TABLE api_tokens (
    id           INTEGER PRIMARY KEY,
    user_id      INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name         TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 50),
    token_hash   BLOB NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    scopes       TEXT NOT NULL CHECK (length(scopes) > 0),
    created_at   INTEGER NOT NULL,
    expires_at   INTEGER,
    last_used_at INTEGER,
    UNIQUE (user_id, name)
) STRICT;

CREATE INDEX api_tokens_user ON api_tokens (user_id);

PRAGMA user_version = 16;
