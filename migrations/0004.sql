-- Panel API sessions and idempotency.
--
-- Sessions gain an idle deadline and an absolute deadline; the API milestone
-- creates them from scratch, so old rows are cleared. Idempotency stores the
-- result of tenant provisioning keyed by actor and key.

PRAGMA foreign_keys = OFF;

DELETE FROM sessions;

ALTER TABLE sessions ADD COLUMN last_seen_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE sessions ADD COLUMN absolute_expires_at INTEGER NOT NULL DEFAULT 0;

CREATE TABLE idempotency (
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    key        TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    status     INTEGER NOT NULL,
    body       TEXT NOT NULL,
    PRIMARY KEY (user_id, key)
) STRICT;

CREATE INDEX idempotency_created ON idempotency (created_at);

PRAGMA user_version = 4;
PRAGMA foreign_keys = ON;
