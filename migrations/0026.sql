-- Schema v26: PHP app workers, helper-measured worker status, and Composer
-- deployment jobs.
--
-- The apps table is rebuilt to allow the `php` runtime label. Worker status
-- holds the latest systemd sample (state/restarts/result/memory) written by the
-- root helper; app_deployments records one active Composer deploy per app.
PRAGMA foreign_keys = OFF;

CREATE TABLE apps_v26 (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    runtime     TEXT NOT NULL CHECK (runtime IN ('python', 'node', 'lua', 'binary', 'custom', 'php')),
    working_dir TEXT NOT NULL DEFAULT '.' CHECK (length(working_dir) BETWEEN 1 AND 512),
    command     TEXT NOT NULL CHECK (length(command) BETWEEN 1 AND 1024),
    env_json    TEXT NOT NULL DEFAULT '{}' CHECK (length(env_json) <= 16384),
    port        INTEGER CHECK (port IS NULL OR (port BETWEEN 1024 AND 65535)),
    autostart   INTEGER NOT NULL DEFAULT 1 CHECK (autostart IN (0, 1)),
    enabled     INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    UNIQUE (user_id, name),
    CHECK (length(name) BETWEEN 1 AND 32),
    CHECK (name GLOB '[a-z0-9]*'),
    CHECK (name NOT GLOB '*[^a-z0-9_-]*')
) STRICT;

INSERT INTO apps_v26
    (id, user_id, name, runtime, working_dir, command, env_json, port,
     autostart, enabled, created_at, updated_at)
SELECT id, user_id, name, runtime, working_dir, command, env_json, port,
       autostart, enabled, created_at, updated_at
  FROM apps;

DROP TABLE apps;
ALTER TABLE apps_v26 RENAME TO apps;
CREATE INDEX apps_user ON apps (user_id);

CREATE TABLE app_status (
    app_id        INTEGER PRIMARY KEY REFERENCES apps (id) ON DELETE CASCADE,
    state         TEXT NOT NULL DEFAULT 'unknown' CHECK (length(state) <= 32),
    sub_state     TEXT NOT NULL DEFAULT '' CHECK (length(sub_state) <= 64),
    pid           INTEGER NOT NULL DEFAULT 0 CHECK (pid >= 0),
    restarts      INTEGER NOT NULL DEFAULT 0 CHECK (restarts >= 0),
    result        TEXT NOT NULL DEFAULT '' CHECK (length(result) <= 64),
    exit_code     INTEGER NOT NULL DEFAULT 0,
    memory_bytes  INTEGER NOT NULL DEFAULT 0 CHECK (memory_bytes >= 0),
    tasks         INTEGER NOT NULL DEFAULT 0 CHECK (tasks >= 0),
    last_error    TEXT NOT NULL DEFAULT '' CHECK (length(last_error) <= 512),
    log_tail      TEXT NOT NULL DEFAULT '' CHECK (length(log_tail) <= 16384),
    updated_at    INTEGER NOT NULL
) STRICT;

CREATE TABLE app_deployments (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    app_id        INTEGER NOT NULL REFERENCES apps (id) ON DELETE CASCADE,
    user_id       INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    status        TEXT NOT NULL DEFAULT 'pending'
                  CHECK (status IN ('pending', 'running', 'completed', 'failed')),
    stage         TEXT NOT NULL DEFAULT '' CHECK (length(stage) <= 64),
    error         TEXT NOT NULL DEFAULT '' CHECK (length(error) <= 512),
    output        TEXT NOT NULL DEFAULT '' CHECK (length(output) <= 8192),
    requested_at  INTEGER NOT NULL,
    started_at    INTEGER,
    finished_at   INTEGER
) STRICT;

CREATE UNIQUE INDEX app_deployments_one_active
    ON app_deployments (app_id) WHERE status IN ('pending', 'running');
CREATE INDEX app_deployments_app ON app_deployments (app_id, id DESC);

PRAGMA foreign_keys = ON;
PRAGMA user_version = 26;
