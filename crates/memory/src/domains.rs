//! Second Brain memory domains on top of the SQLite store.
//!
//! Memories are append-only, versioned JSON documents tagged with a domain,
//! an optional key and a confidence. This keeps history for comparison and
//! rollback while `latest` gives the current view. Nothing here leaves the
//! machine: export writes a JSON value that the caller serializes.

use std::time::Duration;

use aiso_telemetry::now_unix_ms;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::Store;
use crate::store::{MemoryError, StoredSample, from_sql_u64, sql_u64};

/// Knowledge domains of the Second Brain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryDomain {
    /// What machine AISO runs on.
    Hardware,
    /// Distilled application/workload knowledge.
    Activity,
    /// What happened when an optimization was tried.
    Experience,
    /// Learned or chosen policies and their versions.
    Policy,
    /// Things that went wrong, kept for diagnosis.
    Failure,
    /// Explicit user choices.
    Preference,
}

impl MemoryDomain {
    /// All domains, in a stable order.
    pub const ALL: [Self; 6] = [
        Self::Hardware,
        Self::Activity,
        Self::Experience,
        Self::Policy,
        Self::Failure,
        Self::Preference,
    ];

    /// Stable label stored in the database.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hardware => "hardware",
            Self::Activity => "activity",
            Self::Experience => "experience",
            Self::Policy => "policy",
            Self::Failure => "failure",
            Self::Preference => "preference",
        }
    }

    /// Parses a stored label; unknown labels are rejected by the caller.
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|domain| domain.as_str() == label)
    }

    /// Domains eligible for time-based retention.
    ///
    /// Policy and preference entries are kept until the user deletes them:
    /// silently forgetting a learned policy or an explicit choice would be
    /// surprising.
    pub(crate) fn is_ephemeral(self) -> bool {
        matches!(
            self,
            Self::Hardware | Self::Activity | Self::Experience | Self::Failure
        )
    }
}

/// One versioned memory record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryEntry {
    /// Row id.
    pub id: i64,
    /// Knowledge domain.
    pub domain: MemoryDomain,
    /// Optional lookup key (e.g. a preference name or policy id).
    pub key: Option<String>,
    /// Structured content.
    pub content: serde_json::Value,
    /// 0.0-1.0 confidence in this record.
    pub confidence: f32,
    /// When the record was created.
    pub created_at_ms: i64,
    /// When the record was last touched.
    pub updated_at_ms: i64,
}

/// One raw activity observation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivityRecord {
    /// Row id.
    pub id: i64,
    /// When the observation was made.
    pub observed_at_ms: i64,
    /// Executable identity only (no window title or command line).
    pub executable_name: String,
    /// Whether the application was in the foreground.
    pub is_foreground: bool,
    /// Workload category, when classified.
    pub workload_category: Option<String>,
    /// How long the observation window lasted.
    pub duration_ms: Option<i64>,
    /// CPU usage attributed to the process.
    pub cpu_usage_pct: Option<f32>,
    /// Memory used by the process.
    pub memory_used_bytes: Option<u64>,
}

/// A new activity observation to record.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewActivity {
    /// When the observation was made.
    pub observed_at_ms: i64,
    /// Executable identity only.
    pub executable_name: String,
    /// Whether the application was in the foreground.
    pub is_foreground: bool,
    /// Workload category, when classified.
    pub workload_category: Option<String>,
    /// How long the observation window lasted.
    pub duration_ms: Option<i64>,
    /// CPU usage attributed to the process.
    pub cpu_usage_pct: Option<f32>,
    /// Memory used by the process.
    pub memory_used_bytes: Option<u64>,
}

/// Everything the user can export in one document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryExport {
    /// When the export was produced.
    pub exported_at_ms: i64,
    /// Versioned knowledge records.
    pub entries: Vec<MemoryEntry>,
    /// Recent telemetry samples.
    pub telemetry: Vec<StoredSample>,
    /// Recent activity observations.
    pub activity: Vec<ActivityRecord>,
}

impl Store {
    /// Appends a versioned memory record and returns its id.
    ///
    /// # Errors
    ///
    /// Rejects a confidence outside `0.0..=1.0` (or NaN) with
    /// [`MemoryError::InvalidConfidence`].
    pub fn remember(
        &self,
        domain: MemoryDomain,
        key: Option<&str>,
        content: &serde_json::Value,
        confidence: f32,
    ) -> Result<i64, MemoryError> {
        validate_confidence(confidence)?;
        let content_json = serde_json::to_string(content).map_err(MemoryError::Json)?;
        let now = now_unix_ms();
        let conn = self.conn.lock()?;
        conn.execute(
            "INSERT INTO memory_entries
                 (domain, key, content_json, confidence, created_at_ms, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            params![domain.as_str(), key, content_json, confidence, now],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// Returns the newest records of a domain, newest first.
    pub fn recall(
        &self,
        domain: MemoryDomain,
        limit: u32,
    ) -> Result<Vec<MemoryEntry>, MemoryError> {
        let conn = self.conn.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, domain, key, content_json, confidence, created_at_ms, updated_at_ms
             FROM memory_entries
             WHERE domain = ?1
             ORDER BY created_at_ms DESC, id DESC
             LIMIT ?2",
        )?;
        let raw = stmt.query_map(params![domain.as_str(), limit], RawEntry::from_row)?;
        raw.collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(RawEntry::into_entry)
            .collect()
    }

    /// Returns the newest version of a keyed record.
    pub fn latest(
        &self,
        domain: MemoryDomain,
        key: &str,
    ) -> Result<Option<MemoryEntry>, MemoryError> {
        let conn = self.conn.lock()?;
        let raw = conn
            .query_row(
                "SELECT id, domain, key, content_json, confidence, created_at_ms, updated_at_ms
                 FROM memory_entries
                 WHERE domain = ?1 AND key = ?2
                 ORDER BY created_at_ms DESC, id DESC
                 LIMIT 1",
                params![domain.as_str(), key],
                RawEntry::from_row,
            )
            .optional()?;
        raw.map(RawEntry::into_entry).transpose()
    }

    /// Returns the version history of a keyed record, newest first.
    pub fn history(
        &self,
        domain: MemoryDomain,
        key: &str,
        limit: u32,
    ) -> Result<Vec<MemoryEntry>, MemoryError> {
        let conn = self.conn.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, domain, key, content_json, confidence, created_at_ms, updated_at_ms
             FROM memory_entries
             WHERE domain = ?1 AND key = ?2
             ORDER BY created_at_ms DESC, id DESC
             LIMIT ?3",
        )?;
        let raw = stmt.query_map(params![domain.as_str(), key, limit], RawEntry::from_row)?;
        raw.collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(RawEntry::into_entry)
            .collect()
    }

    /// Deletes every version of a keyed record; returns the rows removed.
    pub fn forget(&self, domain: MemoryDomain, key: &str) -> Result<usize, MemoryError> {
        let conn = self.conn.lock()?;
        Ok(conn.execute(
            "DELETE FROM memory_entries WHERE domain = ?1 AND key = ?2",
            params![domain.as_str(), key],
        )?)
    }

    /// Deletes an entire domain; returns the rows removed.
    pub fn forget_domain(&self, domain: MemoryDomain) -> Result<usize, MemoryError> {
        let conn = self.conn.lock()?;
        Ok(conn.execute(
            "DELETE FROM memory_entries WHERE domain = ?1",
            [domain.as_str()],
        )?)
    }

    /// Records one raw activity observation and returns its id.
    pub fn record_activity(&self, activity: &NewActivity) -> Result<i64, MemoryError> {
        let conn = self.conn.lock()?;
        conn.execute(
            "INSERT INTO activity_memory (
                 observed_at_ms, executable_name, is_foreground, workload_category,
                 duration_ms, cpu_usage_pct, memory_used_bytes
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                activity.observed_at_ms,
                activity.executable_name,
                activity.is_foreground,
                activity.workload_category,
                activity.duration_ms,
                activity.cpu_usage_pct,
                sql_u64("memory_used_bytes", activity.memory_used_bytes)?,
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// Returns recent activity observations, newest first.
    pub fn recent_activity(&self, limit: u32) -> Result<Vec<ActivityRecord>, MemoryError> {
        let conn = self.conn.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, observed_at_ms, executable_name, is_foreground,
                    workload_category, duration_ms, cpu_usage_pct, memory_used_bytes
             FROM activity_memory
             ORDER BY observed_at_ms DESC, id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], |row| {
            Ok(ActivityRecord {
                id: row.get(0)?,
                observed_at_ms: row.get(1)?,
                executable_name: row.get(2)?,
                is_foreground: row.get(3)?,
                workload_category: row.get(4)?,
                duration_ms: row.get(5)?,
                cpu_usage_pct: row.get(6)?,
                memory_used_bytes: from_sql_u64(row.get(7)?),
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Exports every domain plus recent telemetry and activity as one value.
    pub fn export_all(&self, limit_per_source: u32) -> Result<MemoryExport, MemoryError> {
        let mut entries = Vec::new();
        for domain in MemoryDomain::ALL {
            entries.extend(self.recall(domain, limit_per_source)?);
        }
        Ok(MemoryExport {
            exported_at_ms: now_unix_ms(),
            entries,
            telemetry: self.recent_samples(limit_per_source)?,
            activity: self.recent_activity(limit_per_source)?,
        })
    }

    /// Deletes all user data: memories, telemetry, processes and activity.
    ///
    /// This is the "delete my data" operation, not a retention policy.
    pub fn delete_all_user_data(&self) -> Result<(), MemoryError> {
        let conn = self.conn.lock()?;
        let tx = conn.unchecked_transaction()?;
        tx.execute("DELETE FROM memory_entries", [])?;
        tx.execute("DELETE FROM activity_memory", [])?;
        tx.execute("DELETE FROM telemetry_samples", [])?;
        // process_samples is removed by ON DELETE CASCADE.
        tx.commit()?;
        Ok(())
    }
}

/// Raw row before domain/JSON validation.
struct RawEntry {
    id: i64,
    domain: String,
    key: Option<String>,
    content_json: String,
    confidence: f32,
    created_at_ms: i64,
    updated_at_ms: i64,
}

impl RawEntry {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            domain: row.get(1)?,
            key: row.get(2)?,
            content_json: row.get(3)?,
            confidence: row.get(4)?,
            created_at_ms: row.get(5)?,
            updated_at_ms: row.get(6)?,
        })
    }

    fn into_entry(self) -> Result<MemoryEntry, MemoryError> {
        let domain = MemoryDomain::from_label(&self.domain)
            .ok_or_else(|| MemoryError::CorruptRecord(format!("unknown domain {}", self.domain)))?;
        let content = serde_json::from_str(&self.content_json).map_err(MemoryError::Json)?;
        Ok(MemoryEntry {
            id: self.id,
            domain,
            key: self.key,
            content,
            confidence: self.confidence,
            created_at_ms: self.created_at_ms,
            updated_at_ms: self.updated_at_ms,
        })
    }
}

fn validate_confidence(confidence: f32) -> Result<(), MemoryError> {
    if confidence.is_finite() && (0.0..=1.0).contains(&confidence) {
        Ok(())
    } else {
        Err(MemoryError::InvalidConfidence(confidence))
    }
}

/// Cutoff helper: rows older than `retention` relative to now.
pub fn cutoff_for_retention(retention: Duration) -> i64 {
    now_unix_ms().saturating_sub(retention.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn store() -> Store {
        Store::open_in_memory().expect("store")
    }

    #[test]
    fn remember_and_recall_roundtrip() {
        let store = store();
        let id = store
            .remember(
                MemoryDomain::Hardware,
                Some("current"),
                &json!({"cpu": "test"}),
                0.9,
            )
            .expect("remember");

        let entries = store.recall(MemoryDomain::Hardware, 10).expect("recall");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, id);
        assert_eq!(entries[0].content, json!({"cpu": "test"}));
        assert_eq!(entries[0].confidence, 0.9);
    }

    #[test]
    fn history_keeps_every_version_and_latest_picks_newest() {
        let store = store();
        store
            .remember(
                MemoryDomain::Policy,
                Some("active"),
                &json!({"version": 1}),
                0.5,
            )
            .expect("v1");
        store
            .remember(
                MemoryDomain::Policy,
                Some("active"),
                &json!({"version": 2}),
                0.8,
            )
            .expect("v2");

        let latest = store
            .latest(MemoryDomain::Policy, "active")
            .expect("latest")
            .expect("exists");
        assert_eq!(latest.content, json!({"version": 2}));

        let history = store
            .history(MemoryDomain::Policy, "active", 10)
            .expect("history");
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].content, json!({"version": 2}));
        assert_eq!(history[1].content, json!({"version": 1}));
    }

    #[test]
    fn rejects_invalid_confidence() {
        let store = store();
        for confidence in [-0.1, 1.1, f32::NAN] {
            let err = store
                .remember(MemoryDomain::Preference, None, &json!(true), confidence)
                .expect_err("must reject");
            assert!(matches!(err, MemoryError::InvalidConfidence(_)));
        }
    }

    #[test]
    fn forget_removes_only_the_keyed_history() {
        let store = store();
        store
            .remember(MemoryDomain::Preference, Some("theme"), &json!("dark"), 1.0)
            .expect("theme");
        store
            .remember(MemoryDomain::Preference, Some("other"), &json!(1), 1.0)
            .expect("other");

        let removed = store
            .forget(MemoryDomain::Preference, "theme")
            .expect("forget");

        assert_eq!(removed, 1);
        assert!(
            store
                .latest(MemoryDomain::Preference, "theme")
                .expect("query")
                .is_none()
        );
        assert!(
            store
                .latest(MemoryDomain::Preference, "other")
                .expect("query")
                .is_some()
        );
    }

    #[test]
    fn forget_domain_leaves_other_domains() {
        let store = store();
        store
            .remember(MemoryDomain::Failure, None, &json!("boom"), 0.5)
            .expect("failure");
        store
            .remember(MemoryDomain::Experience, None, &json!("tried"), 0.5)
            .expect("experience");

        let removed = store.forget_domain(MemoryDomain::Failure).expect("forget");

        assert_eq!(removed, 1);
        assert!(
            store
                .recall(MemoryDomain::Failure, 10)
                .expect("query")
                .is_empty()
        );
        assert_eq!(
            store
                .recall(MemoryDomain::Experience, 10)
                .expect("query")
                .len(),
            1
        );
    }

    #[test]
    fn activity_roundtrip() {
        let store = store();
        let activity = NewActivity {
            observed_at_ms: 1_000,
            executable_name: "code.exe".to_string(),
            is_foreground: true,
            workload_category: Some("development".to_string()),
            duration_ms: Some(5_000),
            cpu_usage_pct: Some(12.0),
            memory_used_bytes: Some(2048),
        };
        store.record_activity(&activity).expect("record");

        let rows = store.recent_activity(10).expect("recent");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].executable_name, "code.exe");
        assert_eq!(rows[0].workload_category.as_deref(), Some("development"));
        assert_eq!(rows[0].memory_used_bytes, Some(2048));
    }

    #[test]
    fn export_contains_all_domains_and_sources() {
        let store = store();
        for domain in MemoryDomain::ALL {
            store
                .remember(domain, None, &json!(domain.as_str()), 0.5)
                .expect("remember");
        }
        store
            .insert_sample(&aiso_telemetry::Snapshot {
                captured_at_ms: 1,
                ..Default::default()
            })
            .expect("sample");
        store
            .record_activity(&NewActivity {
                observed_at_ms: 1,
                executable_name: "app.exe".to_string(),
                ..Default::default()
            })
            .expect("activity");

        let export = store.export_all(10).expect("export");

        assert_eq!(export.entries.len(), 6);
        assert_eq!(export.telemetry.len(), 1);
        assert_eq!(export.activity.len(), 1);
    }

    #[test]
    fn delete_all_user_data_clears_every_table() {
        let store = store();
        store
            .remember(MemoryDomain::Experience, None, &json!("tried"), 0.5)
            .expect("remember");
        store
            .insert_sample(&aiso_telemetry::Snapshot {
                captured_at_ms: 1,
                ..Default::default()
            })
            .expect("sample");
        store
            .record_activity(&NewActivity {
                observed_at_ms: 1,
                executable_name: "app.exe".to_string(),
                ..Default::default()
            })
            .expect("activity");

        store.delete_all_user_data().expect("delete");

        assert!(
            store
                .recall(MemoryDomain::Experience, 10)
                .expect("query")
                .is_empty()
        );
        assert_eq!(store.sample_count().expect("count"), 0);
        assert_eq!(store.process_count().expect("count"), 0);
        assert!(store.recent_activity(10).expect("query").is_empty());
    }
}
