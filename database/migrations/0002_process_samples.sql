-- 0002: bounded process samples attached to a telemetry sample.
--
-- Only process identity and resource consumption are stored. Rows are removed
-- with their parent sample (ON DELETE CASCADE) so retention stays consistent.

CREATE TABLE IF NOT EXISTS process_samples (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    telemetry_sample_id INTEGER NOT NULL
                            REFERENCES telemetry_samples(id) ON DELETE CASCADE,
    pid                 INTEGER NOT NULL,
    name                TEXT NOT NULL,
    cpu_usage_pct       REAL,
    memory_bytes        INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_process_samples_sample
    ON process_samples (telemetry_sample_id);
