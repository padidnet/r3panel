-- Consolidate throttle buckets and drop the write-only session timestamp.
--
-- Username and source-address throttles share one scoped table, and sessions
-- are rebuilt without `last_seen_at` (it was never read).

PRAGMA foreign_keys = OFF;

CREATE TABLE login_throttle_v7 (
    scope        TEXT NOT NULL CHECK (scope IN ('username', 'ip')),
    subject      TEXT NOT NULL,
    failures     INTEGER NOT NULL CHECK (failures >= 0),
    window_start INTEGER NOT NULL,
    PRIMARY KEY (scope, subject)
) STRICT;

INSERT INTO login_throttle_v7 (scope, subject, failures, window_start)
    SELECT 'username', username, failures, window_start FROM login_throttle;
INSERT INTO login_throttle_v7 (scope, subject, failures, window_start)
    SELECT 'ip', ip, failures, window_start FROM login_throttle_ip;

DROP TABLE login_throttle;
DROP TABLE login_throttle_ip;
ALTER TABLE login_throttle_v7 RENAME TO login_throttle;
CREATE INDEX login_throttle_window ON login_throttle (window_start);

CREATE TABLE sessions_v7 (
    token_hash          BLOB PRIMARY KEY,
    user_id             INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    csrf                BLOB NOT NULL,
    created_at          INTEGER NOT NULL,
    expires_at          INTEGER NOT NULL,
    absolute_expires_at INTEGER NOT NULL
) STRICT;

INSERT INTO sessions_v7
    (token_hash, user_id, csrf, created_at, expires_at, absolute_expires_at)
    SELECT token_hash, user_id, csrf, created_at, expires_at, absolute_expires_at
      FROM sessions;

DROP TABLE sessions;
ALTER TABLE sessions_v7 RENAME TO sessions;
CREATE INDEX sessions_expiry ON sessions (expires_at);

PRAGMA user_version = 7;
PRAGMA foreign_keys = ON;
