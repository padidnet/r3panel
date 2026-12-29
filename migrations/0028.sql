-- Schema v28: scheduled/offsite backup metadata and custom TLS storage.
--
-- Custom certificate/key bundles are sealed with the local state key and
-- installed by the root helper; SQLite stores only ciphertext. `tls_source`
-- records whether the domain's active certificate is managed by ACME or was
-- imported by an operator/customer.
ALTER TABLE account_backups
    ADD COLUMN offsite_path TEXT NOT NULL DEFAULT ''
        CHECK (length(offsite_path) <= 1024);
ALTER TABLE domains
    ADD COLUMN tls_source TEXT NOT NULL DEFAULT 'acme'
        CHECK (tls_source IN ('acme', 'custom'));

CREATE TABLE domain_custom_tls (
    domain_host TEXT PRIMARY KEY REFERENCES domains (host) ON DELETE CASCADE,
    nonce       TEXT NOT NULL CHECK (length(nonce) = 24),
    ciphertext  TEXT NOT NULL CHECK (length(ciphertext) >= 32),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
) STRICT;

PRAGMA user_version = 28;
