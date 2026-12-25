-- Persistent login throttle.
--
-- Failures are keyed by normalized panel username and survive service
-- restarts. A successful login clears the row; rows outside the window are
-- pruned.

CREATE TABLE login_throttle (
    username     TEXT PRIMARY KEY,
    failures     INTEGER NOT NULL CHECK (failures >= 0),
    window_start INTEGER NOT NULL
) STRICT;

PRAGMA user_version = 5;
