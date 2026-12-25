-- Schema v15: monthly nginx-attributed bandwidth usage, an incremental log
-- cursor, and per-user warning/over-limit state. Enforcement is a separate
-- HTTP-only marker so the user lifecycle and non-HTTP services stay intact.
CREATE TABLE bandwidth_usage (
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    period     TEXT NOT NULL CHECK (length(period) = 7),
    bytes      INTEGER NOT NULL DEFAULT 0 CHECK (bytes >= 0),
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, period)
) STRICT;

CREATE INDEX bandwidth_usage_period ON bandwidth_usage (period);

CREATE TABLE bandwidth_user_state (
    user_id       INTEGER PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    limited_at    INTEGER,
    warned_period TEXT CHECK (warned_period IS NULL OR length(warned_period) = 7)
) STRICT;

CREATE TABLE bandwidth_state (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    path       TEXT NOT NULL,
    dev        INTEGER NOT NULL,
    inode      INTEGER NOT NULL,
    offset     INTEGER NOT NULL CHECK (offset >= 0),
    updated_at INTEGER NOT NULL
) STRICT;

PRAGMA user_version = 15;
