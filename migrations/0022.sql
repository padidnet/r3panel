-- Schema v22: numeric update progress and bounded per-job terminal log rows.
--
-- The root dashboard polls the latest update job and shows the recorded
-- percentage and terminal-style log stream while the helper runs the signed
-- updater in the background.
ALTER TABLE update_jobs ADD COLUMN percent INTEGER NOT NULL DEFAULT 0;
UPDATE update_jobs SET percent = 100 WHERE status = 'completed';

CREATE TABLE update_job_logs (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    job_id      INTEGER NOT NULL REFERENCES update_jobs (id) ON DELETE CASCADE,
    ts          INTEGER NOT NULL,
    stage       TEXT NOT NULL,
    message     TEXT NOT NULL
) STRICT;

CREATE INDEX update_job_logs_job ON update_job_logs (job_id, id);

PRAGMA user_version = 22;
