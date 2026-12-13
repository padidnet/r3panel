-- Domain ownership verification.
--
-- Existing bindings become pending with a fresh random token; no host is routed
-- until the helper proves the TXT record.

PRAGMA foreign_keys = OFF;

CREATE TABLE domains_v2 (
    host          TEXT PRIMARY KEY,
    tenant_id     INTEGER NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    verify_token  TEXT NOT NULL,
    verify_status TEXT NOT NULL DEFAULT 'pending'
                  CHECK (verify_status IN ('pending', 'verified')),
    verified_at   INTEGER,
    checked_at    INTEGER,
    CHECK (length(verify_token) = 64),
    CHECK (verify_token NOT GLOB '*[^0-9a-f]*'),
    CHECK ((verify_status = 'verified') = (verified_at IS NOT NULL))
) STRICT;

INSERT INTO domains_v2 (host, tenant_id, verify_token)
    SELECT host, tenant_id, lower(hex(randomblob(32))) FROM domains;

DROP TABLE domains;
ALTER TABLE domains_v2 RENAME TO domains;
CREATE INDEX domains_tenant ON domains (tenant_id);

PRAGMA user_version = 2;
PRAGMA foreign_keys = ON;
