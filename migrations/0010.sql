-- Per-domain PHP version and cron job resource/log controls.
--
-- Existing domains inherit their owner's default PHP version. Cron jobs get
-- default timeout and memory limits; their command output is logged by the
-- root-owned per-job wrapper written into /run/r3panel/<id>/cron.

PRAGMA foreign_keys = OFF;

CREATE TABLE domains_v10 (
    host          TEXT PRIMARY KEY,
    user_id       INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    web_path      TEXT NOT NULL DEFAULT 'public_html',
    php           TEXT NOT NULL CHECK (php IN ('8.2', '8.5')),
    verify_token  TEXT NOT NULL,
    verify_status TEXT NOT NULL DEFAULT 'pending'
                  CHECK (verify_status IN ('pending', 'verified', 'failing')),
    verified_at   INTEGER,
    checked_at    INTEGER,
    failed_at     INTEGER,
    CHECK (length(web_path) BETWEEN 1 AND 512),
    CHECK (length(verify_token) = 64),
    CHECK (verify_token NOT GLOB '*[^0-9a-f]*'),
    CHECK ((verify_status IN ('verified', 'failing')) = (verified_at IS NOT NULL)),
    CHECK ((verify_status = 'failing') = (failed_at IS NOT NULL))
) STRICT;

INSERT INTO domains_v10
    (host, user_id, web_path, php, verify_token, verify_status,
     verified_at, checked_at, failed_at)
    SELECT d.host, d.user_id, d.web_path, u.php, d.verify_token, d.verify_status,
           d.verified_at, d.checked_at, d.failed_at
      FROM domains d JOIN users u ON u.id = d.user_id;

DROP TABLE domains;
ALTER TABLE domains_v10 RENAME TO domains;
CREATE INDEX domains_user ON domains (user_id);

ALTER TABLE cron_jobs ADD COLUMN timeout_seconds INTEGER NOT NULL DEFAULT 3600
    CHECK (timeout_seconds >= 0);
ALTER TABLE cron_jobs ADD COLUMN memory_mb INTEGER NOT NULL DEFAULT 512
    CHECK (memory_mb >= 0);

PRAGMA user_version = 10;
PRAGMA foreign_keys = ON;
