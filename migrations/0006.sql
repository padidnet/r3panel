-- Persistent per-IP login throttle.
--
-- The API trusts nginx's X-Real-IP header; the unix socket group is the trust
-- boundary. A successful login does not clear an IP row, so rotating usernames
-- cannot reset the source limit.

CREATE TABLE login_throttle_ip (
    ip           TEXT PRIMARY KEY,
    failures     INTEGER NOT NULL CHECK (failures >= 0),
    window_start INTEGER NOT NULL
) STRICT;

PRAGMA user_version = 6;
