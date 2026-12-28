-- Schema v24: account backup and restore jobs.
--
-- Each row is either a full account backup (files + every active database) or
-- a restore/import job from a r3panel portable archive under the user's home.
-- Backup files live in <home>/.r3panel/backups and count against the user's
-- quota; the root helper performs archive/dump/restore work.
CREATE TABLE account_backups (
    id              INTEGER PRIMARY KEY,
    user_id         INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    operation       TEXT NOT NULL CHECK (operation IN ('backup', 'restore')),
    status          TEXT NOT NULL DEFAULT 'pending'
                    CHECK (status IN ('pending', 'running', 'completed', 'failed')),
    archive_path    TEXT NOT NULL DEFAULT ''
                    CHECK (length(archive_path) <= 512),
    size_bytes      INTEGER NOT NULL DEFAULT 0 CHECK (size_bytes >= 0),
    checksum_sha256 TEXT NOT NULL DEFAULT ''
                    CHECK (
                        checksum_sha256 = ''
                        OR (
                            length(checksum_sha256) = 64
                            AND checksum_sha256 NOT GLOB '*[^0-9a-f]*'
                        )
                    ),
    stage           TEXT NOT NULL DEFAULT '' CHECK (length(stage) <= 64),
    progress        INTEGER NOT NULL DEFAULT 0 CHECK (progress BETWEEN 0 AND 100),
    error           TEXT NOT NULL DEFAULT '' CHECK (length(error) <= 512),
    created_at      INTEGER NOT NULL,
    started_at      INTEGER,
    finished_at     INTEGER
) STRICT;

CREATE INDEX account_backups_user ON account_backups (user_id, id);
CREATE UNIQUE INDEX account_backups_one_active_per_user
    ON account_backups (user_id) WHERE status IN ('pending', 'running');

PRAGMA user_version = 24;
