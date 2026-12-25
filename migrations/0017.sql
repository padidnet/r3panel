-- Schema v17: resource-isolation policy columns on packages/overrides and a
-- single-row helper run-state table for observability.
ALTER TABLE packages ADD COLUMN cpu_quota_percent INTEGER NOT NULL DEFAULT 0 CHECK (cpu_quota_percent >= 0);
ALTER TABLE packages ADD COLUMN memory_limit_mb INTEGER NOT NULL DEFAULT 0 CHECK (memory_limit_mb >= 0);
ALTER TABLE packages ADD COLUMN io_weight INTEGER NOT NULL DEFAULT 0 CHECK (io_weight >= 0 AND io_weight <= 10000);
ALTER TABLE packages ADD COLUMN max_processes INTEGER NOT NULL DEFAULT 0 CHECK (max_processes >= 0);
ALTER TABLE packages ADD COLUMN bandwidth_rate_kbps INTEGER NOT NULL DEFAULT 0 CHECK (bandwidth_rate_kbps >= 0);

ALTER TABLE user_overrides ADD COLUMN cpu_quota_percent INTEGER CHECK (cpu_quota_percent IS NULL OR cpu_quota_percent >= 0);
ALTER TABLE user_overrides ADD COLUMN memory_limit_mb INTEGER CHECK (memory_limit_mb IS NULL OR memory_limit_mb >= 0);
ALTER TABLE user_overrides ADD COLUMN io_weight INTEGER CHECK (io_weight IS NULL OR (io_weight >= 0 AND io_weight <= 10000));
ALTER TABLE user_overrides ADD COLUMN max_processes INTEGER CHECK (max_processes IS NULL OR max_processes >= 0);
ALTER TABLE user_overrides ADD COLUMN bandwidth_rate_kbps INTEGER CHECK (bandwidth_rate_kbps IS NULL OR bandwidth_rate_kbps >= 0);

CREATE TABLE helper_state (
    id                    INTEGER PRIMARY KEY CHECK (id = 1),
    last_started_at       INTEGER,
    last_finished_at      INTEGER,
    last_success_at       INTEGER,
    last_error            TEXT NOT NULL DEFAULT '',
    consecutive_failures  INTEGER NOT NULL DEFAULT 0 CHECK (consecutive_failures >= 0),
    total_runs            INTEGER NOT NULL DEFAULT 0 CHECK (total_runs >= 0),
    total_failures        INTEGER NOT NULL DEFAULT 0 CHECK (total_failures >= 0)
) STRICT;

INSERT INTO helper_state (id) VALUES (1);

PRAGMA user_version = 17;
