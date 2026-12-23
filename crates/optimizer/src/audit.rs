//! Audit trail for every optimization attempt.
//!
//! Entries are structured and append-only. In production they are stored in
//! the Second Brain's experience memory (SQLite); tests use the in-memory sink.

use std::sync::Mutex;

use aiso_memory::{MemoryDomain, Store};
use aiso_safety::OperatingMode;
use serde::{Deserialize, Serialize};

/// Final status of one optimization attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditStatus {
    /// OBSERVE_ONLY refused to apply anything.
    ObserveOnly,
    /// The safety controller rejected the action.
    Rejected,
    /// ASSISTED mode is waiting for the user.
    PendingApproval,
    /// Validated but intentionally not applied.
    DryRun,
    /// Applied and verified.
    Executed,
    /// Applied, then undone (automatically or by the user).
    RolledBack,
    /// Applied but verification or rollback failed.
    Failed,
}

impl AuditStatus {
    /// Whether this entry represents an applied change.
    pub fn was_applied(self) -> bool {
        matches!(self, Self::Executed | Self::RolledBack | Self::Failed)
    }
}

/// One audit record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditEntry {
    /// When the entry was written.
    pub recorded_at_ms: i64,
    /// Action id.
    pub action_id: String,
    /// Mode active at the time.
    pub mode: OperatingMode,
    /// Whether this was a dry run.
    pub dry_run: bool,
    /// Whether the user approved the action.
    pub user_approved: bool,
    /// Final status.
    pub status: AuditStatus,
    /// One-line explanation.
    pub summary: String,
    /// Parameters the action was called with.
    pub params: serde_json::Value,
    /// State before the action, when one ran.
    pub before: Option<serde_json::Value>,
    /// State after the action, when one ran.
    pub after: Option<serde_json::Value>,
    /// Error detail for failed or rolled-back attempts.
    pub error: Option<String>,
    /// Whether the action only simulated its effect.
    pub simulated: bool,
}

/// Errors raised by the audit layer.
#[derive(Debug, thiserror::Error)]
pub enum AuditError {
    /// The backing store failed.
    #[error("audit storage failed: {0}")]
    Storage(String),
    /// The stored record could not be interpreted.
    #[error("audit record is corrupt: {0}")]
    Corrupt(String),
}

/// Append-only audit destination.
pub trait AuditSink {
    /// Writes one entry and returns its id.
    fn record(&self, entry: &AuditEntry) -> Result<i64, AuditError>;

    /// Timestamp of the last applied attempt for an action (for cooldowns).
    fn last_executed_ms(&self, action_id: &str) -> Result<Option<i64>, AuditError>;
}

/// In-memory audit sink for tests and simulations.
#[derive(Default)]
pub struct InMemoryAudit {
    entries: Mutex<Vec<AuditEntry>>,
}

impl InMemoryAudit {
    /// Creates an empty sink.
    pub fn new() -> Self {
        Self::default()
    }

    /// Copies of all entries, oldest first.
    pub fn entries(&self) -> Vec<AuditEntry> {
        self.entries
            .lock()
            .map(|entries| entries.clone())
            .unwrap_or_default()
    }
}

impl AuditSink for InMemoryAudit {
    fn record(&self, entry: &AuditEntry) -> Result<i64, AuditError> {
        let mut entries = self
            .entries
            .lock()
            .map_err(|_| AuditError::Storage("audit lock poisoned".to_string()))?;
        entries.push(entry.clone());
        Ok(entries.len() as i64)
    }

    fn last_executed_ms(&self, action_id: &str) -> Result<Option<i64>, AuditError> {
        let entries = self
            .entries
            .lock()
            .map_err(|_| AuditError::Storage("audit lock poisoned".to_string()))?;
        Ok(entries
            .iter()
            .rev()
            .find(|entry| entry.action_id == action_id && entry.status.was_applied())
            .map(|entry| entry.recorded_at_ms))
    }
}

/// Second Brain-backed audit sink (experience memory).
pub struct SqliteAudit<'a> {
    store: &'a Store,
}

impl<'a> SqliteAudit<'a> {
    /// Creates a sink writing into `store`.
    pub fn new(store: &'a Store) -> Self {
        Self { store }
    }
}

impl AuditSink for SqliteAudit<'_> {
    fn record(&self, entry: &AuditEntry) -> Result<i64, AuditError> {
        let content =
            serde_json::to_value(entry).map_err(|err| AuditError::Storage(err.to_string()))?;
        self.store
            .remember(
                MemoryDomain::Experience,
                Some(&entry.action_id),
                &content,
                0.8,
            )
            .map_err(|err| AuditError::Storage(err.to_string()))
    }

    fn last_executed_ms(&self, action_id: &str) -> Result<Option<i64>, AuditError> {
        let history = self
            .store
            .history(MemoryDomain::Experience, action_id, 20)
            .map_err(|err| AuditError::Storage(err.to_string()))?;
        Ok(history
            .into_iter()
            .filter_map(
                |record| match serde_json::from_value::<AuditEntry>(record.content) {
                    Ok(entry) => Some(entry),
                    Err(err) => {
                        tracing::warn!(%err, "skipping corrupt audit record");
                        None
                    }
                },
            )
            .filter(|entry| entry.status.was_applied())
            .map(|entry| entry.recorded_at_ms)
            .max())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(status: AuditStatus, recorded_at_ms: i64) -> AuditEntry {
        AuditEntry {
            recorded_at_ms,
            action_id: "self.sampling_interval".to_string(),
            mode: OperatingMode::Assisted,
            dry_run: false,
            user_approved: true,
            status,
            summary: "test".to_string(),
            params: serde_json::json!({}),
            before: None,
            after: None,
            error: None,
            simulated: false,
        }
    }

    #[test]
    fn in_memory_records_and_finds_last_applied() {
        let audit = InMemoryAudit::new();
        audit
            .record(&entry(AuditStatus::Executed, 100))
            .expect("record");
        audit
            .record(&entry(AuditStatus::Rejected, 200))
            .expect("record");
        audit
            .record(&entry(AuditStatus::RolledBack, 300))
            .expect("record");

        assert_eq!(audit.entries().len(), 3);
        assert_eq!(
            audit
                .last_executed_ms("self.sampling_interval")
                .expect("query"),
            Some(300)
        );
        assert_eq!(audit.last_executed_ms("other").expect("query"), None);
    }

    #[test]
    fn persisted_audit_survives_a_new_sink() {
        let store = Store::open_in_memory().expect("store");
        {
            let audit = SqliteAudit::new(&store);
            audit
                .record(&entry(AuditStatus::Executed, 500))
                .expect("record");
        }
        let fresh = SqliteAudit::new(&store);
        assert_eq!(
            fresh
                .last_executed_ms("self.sampling_interval")
                .expect("query"),
            Some(500)
        );
    }

    #[test]
    fn status_knows_what_was_applied() {
        assert!(AuditStatus::Executed.was_applied());
        assert!(AuditStatus::RolledBack.was_applied());
        assert!(!AuditStatus::DryRun.was_applied());
        assert!(!AuditStatus::Rejected.was_applied());
    }
}
