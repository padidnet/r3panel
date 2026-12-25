-- Schema v13: admin-only username rename maintenance jobs with backup and
-- rollback state.
CREATE TABLE rename_jobs (
    id           INTEGER PRIMARY KEY,
    user_id      INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    old_username TEXT NOT NULL,
    new_username TEXT NOT NULL,
    status       TEXT NOT NULL DEFAULT 'pending'
                 CHECK (status IN ('pending', 'running', 'completed', 'failed')),
    stage        TEXT NOT NULL DEFAULT 'pending'
                 CHECK (stage IN (
                     'pending', 'backed_up', 'services_stopped', 'os_renamed',
                     'databases_ready', 'state_committed', 'completed', 'rolled_back'
                 )),
    backup_dir   TEXT NOT NULL DEFAULT '',
    error        TEXT NOT NULL DEFAULT '',
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    completed_at INTEGER,
    CHECK (length(old_username) BETWEEN 2 AND 32),
    CHECK (length(new_username) BETWEEN 2 AND 32),
    CHECK (old_username != new_username)
) STRICT;

CREATE UNIQUE INDEX rename_jobs_active
    ON rename_jobs (user_id) WHERE status IN ('pending', 'running');
CREATE INDEX rename_jobs_user ON rename_jobs (user_id, id);

PRAGMA user_version = 13;
