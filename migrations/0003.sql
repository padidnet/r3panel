-- Surface re-validation failures as a display status.
--
-- `failing` means the proof is still valid and routing continues through the
-- grace window. It is advisory: the map is rendered from the root-owned proof
-- store, never from this column.

PRAGMA foreign_keys = OFF;

CREATE TABLE domains_v3 (
    host          TEXT PRIMARY KEY,
    tenant_id     INTEGER NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    verify_token  TEXT NOT NULL,
    verify_status TEXT NOT NULL DEFAULT 'pending'
                  CHECK (verify_status IN ('pending', 'verified', 'failing')),
    verified_at   INTEGER,
    checked_at    INTEGER,
    failed_at     INTEGER,
    CHECK (length(verify_token) = 64),
    CHECK (verify_token NOT GLOB '*[^0-9a-f]*'),
    CHECK ((verify_status IN ('verified', 'failing')) = (verified_at IS NOT NULL)),
    CHECK ((verify_status = 'failing') = (failed_at IS NOT NULL))
) STRICT;

INSERT INTO domains_v3
    (host, tenant_id, verify_token, verify_status, verified_at, checked_at, failed_at)
    SELECT host, tenant_id, verify_token, verify_status, verified_at, checked_at, NULL
      FROM domains;

DROP TABLE domains;
ALTER TABLE domains_v3 RENAME TO domains;
CREATE INDEX domains_tenant ON domains (tenant_id);

PRAGMA user_version = 3;
PRAGMA foreign_keys = ON;
