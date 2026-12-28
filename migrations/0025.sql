-- Schema v25: per-database size accounting and per-user usage snapshots.
--
-- The hourly helper measures home disk usage, MariaDB database sizes, systemd
-- slice CPU/memory/task/IO counters and app/cron log bytes. Database bytes are
-- included in the account quota; over-quota accounts get restricted database
-- write grants until usage falls below the limit.
ALTER TABLE databases ADD COLUMN size_bytes INTEGER NOT NULL DEFAULT 0
    CHECK (size_bytes >= 0);

CREATE TABLE user_usage (
    user_id               INTEGER PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    disk_bytes            INTEGER NOT NULL DEFAULT 0 CHECK (disk_bytes >= 0),
    database_bytes        INTEGER NOT NULL DEFAULT 0 CHECK (database_bytes >= 0),
    database_over_quota   INTEGER NOT NULL DEFAULT 0
                          CHECK (database_over_quota IN (0, 1)),
    cpu_usage_usec        INTEGER NOT NULL DEFAULT 0 CHECK (cpu_usage_usec >= 0),
    memory_bytes          INTEGER NOT NULL DEFAULT 0 CHECK (memory_bytes >= 0),
    tasks                 INTEGER NOT NULL DEFAULT 0 CHECK (tasks >= 0),
    io_read_bytes         INTEGER NOT NULL DEFAULT 0 CHECK (io_read_bytes >= 0),
    io_write_bytes        INTEGER NOT NULL DEFAULT 0 CHECK (io_write_bytes >= 0),
    app_log_bytes         INTEGER NOT NULL DEFAULT 0 CHECK (app_log_bytes >= 0),
    cron_log_bytes        INTEGER NOT NULL DEFAULT 0 CHECK (cron_log_bytes >= 0),
    updated_at            INTEGER NOT NULL
) STRICT;

CREATE INDEX user_usage_over_quota ON user_usage (database_over_quota);

PRAGMA user_version = 25;
