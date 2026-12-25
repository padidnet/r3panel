-- Tenant SSH public keys.
--
-- The panel stores validated public-key lines only; the root helper writes
-- them to the root-owned sshd AuthorizedKeysFile and never into tenant-owned
-- files. Key ids are immutable; names are labels unique per tenant.

CREATE TABLE tenant_keys (
    id          INTEGER PRIMARY KEY,
    tenant_id   INTEGER NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    public_key  TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    UNIQUE (tenant_id, name),
    UNIQUE (tenant_id, fingerprint),
    CHECK (length(name) BETWEEN 1 AND 64),
    CHECK (length(public_key) BETWEEN 8 AND 4096),
    CHECK (length(fingerprint) = 50),
    CHECK (fingerprint LIKE 'SHA256:%')
) STRICT;

CREATE INDEX tenant_keys_tenant ON tenant_keys (tenant_id);

PRAGMA user_version = 8;
