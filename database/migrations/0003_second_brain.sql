-- 0003: Second Brain memory domains.
--
-- One append-only table holds all knowledge domains as versioned JSON
-- documents. History is never overwritten: "latest" picks the newest version
-- and older versions stay available for comparison and rollback.
--
-- Domains: hardware, activity, experience, policy, failure, preference.

CREATE TABLE IF NOT EXISTS memory_entries (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    domain        TEXT NOT NULL,
    key           TEXT,
    content_json  TEXT NOT NULL,
    confidence    REAL NOT NULL DEFAULT 0.5,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_memory_entries_domain_created
    ON memory_entries (domain, created_at_ms DESC);

CREATE INDEX IF NOT EXISTS idx_memory_entries_domain_key
    ON memory_entries (domain, key, created_at_ms DESC);
