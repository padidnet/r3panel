-- Schema v21: helper-backed latest-version check state for the root dashboard.
--
-- The network-isolated panel only records a pending check request and writes an
-- empty queue marker; the privileged helper resolves the latest published
-- r3panel release and records the validated version/result here.
CREATE TABLE update_check (
    id              INTEGER PRIMARY KEY CHECK (id = 1),
    status          TEXT NOT NULL DEFAULT 'idle'
                    CHECK (status IN ('idle', 'pending', 'running', 'completed', 'failed')),
    latest_version  TEXT NOT NULL DEFAULT '' CHECK (length(latest_version) <= 32),
    error           TEXT NOT NULL DEFAULT '',
    requested_at    INTEGER,
    started_at      INTEGER,
    finished_at     INTEGER,
    checked_at      INTEGER
) STRICT;

INSERT INTO update_check (id) VALUES (1);

PRAGMA user_version = 21;
