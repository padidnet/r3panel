-- Schema v19: optional per-user email address for avatars/contact and future
-- account recovery workflows.
ALTER TABLE users ADD COLUMN email TEXT NOT NULL DEFAULT '';

PRAGMA user_version = 19;
