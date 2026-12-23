//! SQLite-backed storage for telemetry samples and future memory domains.

use std::path::Path;
use std::sync::Mutex;

use aiso_telemetry::{PowerSource, Snapshot};
use rusqlite::{Connection, OptionalExtension, params};

/// Ordered list of schema migrations.
///
/// Each entry is `(version, SQL)`. Versions are applied exactly once and
/// recorded in `schema_migrations`. Never edit an applied migration; add a new
/// one instead.
const MIGRATIONS: &[(i64, &str)] = &[(
    1,
    include_str!("../../../database/migrations/0001_init.sql"),
)];

/// A telemetry sample as stored in the database.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredSample {
    /// Database row id.
    pub id: i64,
    /// The captured snapshot.
    pub snapshot: Snapshot,
}

/// Outcome of a retention cleanup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionReport {
    /// Number of telemetry rows deleted.
    pub deleted_samples: usize,
    /// Number of activity rows deleted.
    pub deleted_activities: usize,
}

/// Errors raised by the memory layer.
#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    /// Underlying database error.
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    /// A migration failed.
    #[error("migration {version} failed: {source}")]
    Migration {
        /// Migration version.
        version: i64,
        /// Underlying database error.
        source: rusqlite::Error,
    },
    /// The connection mutex was poisoned by a panicking thread.
    #[error("database connection poisoned")]
    Poisoned,
    /// An unsigned value does not fit in SQLite's signed 64-bit integer.
    #[error("value for {field} is out of range: {value}")]
    ValueOutOfRange {
        /// Column or field name.
        field: &'static str,
        /// Offending value.
        value: u64,
    },
}

impl From<std::sync::PoisonError<std::sync::MutexGuard<'_, Connection>>> for MemoryError {
    fn from(_: std::sync::PoisonError<std::sync::MutexGuard<'_, Connection>>) -> Self {
        Self::Poisoned
    }
}

/// Thread-safe handle to the AISO SQLite database.
pub struct Store {
    conn: Mutex<Connection>,
}

impl Store {
    /// Opens (or creates) the database at `path` and applies pending migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, MemoryError> {
        let conn = Connection::open(path)?;
        Self::prepare(conn)
    }

    /// Opens a private in-memory database. Used by tests and simulations.
    pub fn open_in_memory() -> Result<Self, MemoryError> {
        let conn = Connection::open_in_memory()?;
        Self::prepare(conn)
    }

    fn prepare(conn: Connection) -> Result<Self, MemoryError> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Self::migrate(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Applies every migration that has not been recorded yet.
    fn migrate(conn: &Connection) -> Result<(), MemoryError> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                 version       INTEGER PRIMARY KEY,
                 applied_at_ms INTEGER NOT NULL
             );",
        )?;

        for (version, sql) in MIGRATIONS {
            let applied: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
                [version],
                |row| row.get(0),
            )?;
            if applied {
                continue;
            }

            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(sql)
                .map_err(|source| MemoryError::Migration {
                    version: *version,
                    source,
                })?;
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at_ms) VALUES (?1, ?2)",
                params![version, aiso_telemetry::now_unix_ms()],
            )
            .map_err(|source| MemoryError::Migration {
                version: *version,
                source,
            })?;
            tx.commit()?;
            tracing::info!(version, "applied database migration");
        }
        Ok(())
    }

    /// Inserts one telemetry sample and returns its row id.
    pub fn insert_sample(&self, snapshot: &Snapshot) -> Result<i64, MemoryError> {
        let conn = self.conn.lock()?;
        conn.execute(
            "INSERT INTO telemetry_samples (
                 captured_at_ms, cpu_usage_pct, memory_used_bytes, memory_total_bytes,
                 disk_read_bytes_per_sec, disk_write_bytes_per_sec, battery_percent,
                 power_source, thermal_celsius
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                snapshot.captured_at_ms,
                snapshot.cpu_usage_pct,
                sql_u64("memory_used_bytes", snapshot.memory_used_bytes)?,
                sql_u64("memory_total_bytes", snapshot.memory_total_bytes)?,
                sql_u64("disk_read_bytes_per_sec", snapshot.disk_read_bytes_per_sec)?,
                sql_u64(
                    "disk_write_bytes_per_sec",
                    snapshot.disk_write_bytes_per_sec
                )?,
                snapshot.battery_percent,
                snapshot.power_source.map(PowerSource::as_str),
                snapshot.thermal_celsius,
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// Returns up to `limit` samples, newest first.
    pub fn recent_samples(&self, limit: u32) -> Result<Vec<StoredSample>, MemoryError> {
        let conn = self.conn.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, captured_at_ms, cpu_usage_pct, memory_used_bytes, memory_total_bytes,
                    disk_read_bytes_per_sec, disk_write_bytes_per_sec, battery_percent,
                    power_source, thermal_celsius
             FROM telemetry_samples
             ORDER BY captured_at_ms DESC, id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], |row| {
            let power_source: Option<String> = row.get(8)?;
            Ok(StoredSample {
                id: row.get(0)?,
                snapshot: Snapshot {
                    captured_at_ms: row.get(1)?,
                    cpu_usage_pct: row.get(2)?,
                    memory_used_bytes: from_sql_u64(row.get(3)?),
                    memory_total_bytes: from_sql_u64(row.get(4)?),
                    disk_read_bytes_per_sec: from_sql_u64(row.get(5)?),
                    disk_write_bytes_per_sec: from_sql_u64(row.get(6)?),
                    battery_percent: row.get(7)?,
                    power_source: power_source.map(|value| PowerSource::from_label(&value)),
                    thermal_celsius: row.get(9)?,
                },
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Total number of stored telemetry samples.
    pub fn sample_count(&self) -> Result<u64, MemoryError> {
        let conn = self.conn.lock()?;
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM telemetry_samples", [], |row| {
            row.get(0)
        })?;
        Ok(count as u64)
    }

    /// Deletes telemetry and activity rows older than `cutoff_ms`.
    pub fn purge_before(&self, cutoff_ms: i64) -> Result<RetentionReport, MemoryError> {
        let conn = self.conn.lock()?;
        let deleted_samples = conn.execute(
            "DELETE FROM telemetry_samples WHERE captured_at_ms < ?1",
            [cutoff_ms],
        )?;
        let deleted_activities = conn.execute(
            "DELETE FROM activity_memory WHERE observed_at_ms < ?1",
            [cutoff_ms],
        )?;
        Ok(RetentionReport {
            deleted_samples,
            deleted_activities,
        })
    }

    /// Runs a cheap SQLite integrity check, returning the reported status.
    ///
    /// Returns `Ok(None)` when the check could not produce a row.
    pub fn integrity_check(&self) -> Result<Option<String>, MemoryError> {
        let conn = self.conn.lock()?;
        conn.query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .optional()
            .map_err(Into::into)
    }
}

/// Converts an optional unsigned metric into SQLite's signed 64-bit space.
fn sql_u64(field: &'static str, value: Option<u64>) -> Result<Option<i64>, MemoryError> {
    value
        .map(|value| {
            i64::try_from(value).map_err(|_| MemoryError::ValueOutOfRange { field, value })
        })
        .transpose()
}

/// Inverse of [`sql_u64`]; negative (corrupt) values are treated as missing.
fn from_sql_u64(value: Option<i64>) -> Option<u64> {
    let value = value?;
    match u64::try_from(value) {
        Ok(value) => Some(value),
        Err(_) => {
            tracing::warn!(value, "discarding negative value in unsigned column");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aiso_telemetry::PowerSource;
    use proptest::prelude::*;

    fn sample(ts: i64) -> Snapshot {
        Snapshot {
            captured_at_ms: ts,
            cpu_usage_pct: Some(12.5),
            memory_used_bytes: Some(1024),
            memory_total_bytes: Some(4096),
            battery_percent: Some(80),
            power_source: Some(PowerSource::Ac),
            ..Snapshot::default()
        }
    }

    #[test]
    fn roundtrips_a_sample() {
        let store = Store::open_in_memory().expect("open");
        store.insert_sample(&sample(1000)).expect("insert");

        let rows = store.recent_samples(10).expect("query");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].snapshot, sample(1000));
    }

    #[test]
    fn recent_samples_are_newest_first_and_limited() {
        let store = Store::open_in_memory().expect("open");
        for ts in [100, 300, 200] {
            store.insert_sample(&sample(ts)).expect("insert");
        }
        let rows = store.recent_samples(2).expect("query");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].snapshot.captured_at_ms, 300);
        assert_eq!(rows[1].snapshot.captured_at_ms, 200);
    }

    #[test]
    fn purge_removes_old_rows_only() {
        let store = Store::open_in_memory().expect("open");
        for ts in [100, 200, 300] {
            store.insert_sample(&sample(ts)).expect("insert");
        }
        let report = store.purge_before(250).expect("purge");
        assert_eq!(report.deleted_samples, 2);
        assert_eq!(store.sample_count().expect("count"), 1);
    }

    #[test]
    fn migrations_are_idempotent() {
        let store = Store::open_in_memory().expect("open");
        store.insert_sample(&sample(1)).expect("insert");
        // Re-running the migration runner must not fail or duplicate objects.
        let conn = store.conn.lock().expect("lock");
        Store::migrate(&conn).expect("second migration run");
        drop(conn);
        assert_eq!(store.sample_count().expect("count"), 1);
    }

    #[test]
    fn corrupt_database_returns_error_not_panic() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("corrupt.db");
        std::fs::write(&path, b"this is definitely not a sqlite database").expect("write");

        let result = Store::open(&path);
        assert!(matches!(result, Err(MemoryError::Database(_))));
    }

    #[test]
    fn integrity_check_passes_on_fresh_db() {
        let store = Store::open_in_memory().expect("open");
        assert_eq!(
            store.integrity_check().expect("check").as_deref(),
            Some("ok")
        );
    }

    #[test]
    fn rejects_values_that_do_not_fit_sqlite() {
        let store = Store::open_in_memory().expect("open");
        let snapshot = Snapshot {
            memory_used_bytes: Some(u64::MAX),
            ..Snapshot::default()
        };
        let err = store.insert_sample(&snapshot).expect_err("must reject");
        assert!(matches!(
            err,
            MemoryError::ValueOutOfRange {
                field: "memory_used_bytes",
                ..
            }
        ));
    }

    fn snapshot_strategy() -> impl Strategy<Value = Snapshot> {
        (
            0i64..5_000_000,
            prop::option::of(0.0f32..=100.0),
            prop::option::of(0u64..=(i64::MAX as u64)),
            prop::option::of(0u64..=(i64::MAX as u64)),
            prop::option::of(0u8..=100),
            prop::option::of(prop_oneof![
                Just(PowerSource::Ac),
                Just(PowerSource::Battery),
                Just(PowerSource::Unknown)
            ]),
            prop::option::of(-40.0f32..=150.0),
        )
            .prop_map(
                |(
                    captured_at_ms,
                    cpu_usage_pct,
                    memory_used_bytes,
                    memory_total_bytes,
                    battery_percent,
                    power_source,
                    thermal_celsius,
                )| Snapshot {
                    captured_at_ms,
                    cpu_usage_pct,
                    memory_used_bytes,
                    memory_total_bytes,
                    battery_percent,
                    power_source,
                    thermal_celsius,
                    ..Snapshot::default()
                },
            )
    }

    proptest! {
        #[test]
        fn stored_samples_roundtrip_unchanged(snapshot in snapshot_strategy()) {
            let store = Store::open_in_memory().expect("open");
            store.insert_sample(&snapshot).expect("insert");
            let rows = store.recent_samples(1).expect("query");
            prop_assert_eq!(&rows[0].snapshot, &snapshot);
        }
    }
}
