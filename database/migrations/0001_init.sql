-- 0001: telemetry samples and schema bookkeeping.
--
-- The schema_migrations table is created by the migration runner itself; this
-- file only contains the objects introduced by migration 1.

CREATE TABLE IF NOT EXISTS telemetry_samples (
    id                          INTEGER PRIMARY KEY AUTOINCREMENT,
    captured_at_ms              INTEGER NOT NULL,
    cpu_usage_pct               REAL,
    memory_used_bytes           INTEGER,
    memory_total_bytes          INTEGER,
    disk_read_bytes_per_sec     INTEGER,
    disk_write_bytes_per_sec    INTEGER,
    battery_percent             INTEGER,
    power_source                TEXT,
    thermal_celsius             REAL
);

CREATE INDEX IF NOT EXISTS idx_telemetry_samples_captured_at
    ON telemetry_samples (captured_at_ms);

-- Activity memory stores only application identity, resource use and
-- duration. No keystrokes, screenshots, URLs or document contents.
CREATE TABLE IF NOT EXISTS activity_memory (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    observed_at_ms      INTEGER NOT NULL,
    executable_name     TEXT NOT NULL,
    is_foreground       INTEGER NOT NULL DEFAULT 0,
    workload_category   TEXT,
    duration_ms         INTEGER,
    cpu_usage_pct       REAL,
    memory_used_bytes   INTEGER
);

CREATE INDEX IF NOT EXISTS idx_activity_memory_observed_at
    ON activity_memory (observed_at_ms);
