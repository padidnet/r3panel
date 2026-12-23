-- Schema v18: unprivileged control-plane update job state consumed by the
-- privileged helper. One pending/running job may exist at a time.
CREATE TABLE update_jobs (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    target_version  TEXT NOT NULL CHECK (length(target_version) BETWEEN 5 AND 32),
    status          TEXT NOT NULL DEFAULT 'pending'
                    CHECK (status IN ('pending', 'running', 'completed', 'failed')),
    stage           TEXT NOT NULL DEFAULT '',
    backup_dir      TEXT NOT NULL DEFAULT '',
    error           TEXT NOT NULL DEFAULT '',
    requested_at    INTEGER NOT NULL,
    started_at      INTEGER,
    finished_at     INTEGER
) STRICT;

CREATE UNIQUE INDEX update_jobs_one_active
    ON update_jobs ((1))
 WHERE status IN ('pending', 'running');

CREATE INDEX update_jobs_latest ON update_jobs (id DESC);

PRAGMA user_version = 18;
