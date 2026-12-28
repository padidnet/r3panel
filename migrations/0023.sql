-- Schema v23: per-domain automatic TLS state and HTTPS redirects.
--
-- The panel stores only desired mode/status metadata; root helper issuance and
-- certificate material stay outside the panel database and user homes.
ALTER TABLE domains ADD COLUMN tls_mode TEXT NOT NULL DEFAULT 'off';
ALTER TABLE domains ADD COLUMN tls_status TEXT NOT NULL DEFAULT 'disabled';
ALTER TABLE domains ADD COLUMN tls_expires_at INTEGER;
ALTER TABLE domains ADD COLUMN tls_checked_at INTEGER;
ALTER TABLE domains ADD COLUMN tls_error TEXT NOT NULL DEFAULT '';

PRAGMA user_version = 23;
