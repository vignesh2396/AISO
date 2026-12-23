//! Explainable decision history persisted in the Second Brain.

use aiso_memory::{MemoryDomain, Store};

use crate::engine::AutomationDecision;

/// Key under which automation decisions are stored (experience memory).
pub const AUTOMATION_HISTORY_KEY: &str = "automation_decision";

/// Errors raised by history persistence.
#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    /// The Second Brain failed.
    #[error("memory error: {0}")]
    Memory(#[from] aiso_memory::MemoryError),
    /// A stored record cannot be interpreted.
    #[error("decision record is corrupt: {0}")]
    Corrupt(String),
}

/// Appends one decision to the durable history.
pub fn persist_decision(store: &Store, decision: &AutomationDecision) -> Result<i64, HistoryError> {
    let content =
        serde_json::to_value(decision).map_err(|err| HistoryError::Corrupt(err.to_string()))?;
    store
        .remember(
            MemoryDomain::Experience,
            Some(AUTOMATION_HISTORY_KEY),
            &content,
            0.7,
        )
        .map_err(Into::into)
}

/// Loads recent decisions, newest first.
pub fn load_recent_decisions(
    store: &Store,
    limit: u32,
) -> Result<Vec<AutomationDecision>, HistoryError> {
    let records = store.history(MemoryDomain::Experience, AUTOMATION_HISTORY_KEY, limit)?;
    records
        .into_iter()
        .map(|record| {
            serde_json::from_value(record.content)
                .map_err(|err| HistoryError::Corrupt(err.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::AutomationAction;
    use aiso_policy::OptimizationProfile;

    fn decision(at_ms: i64) -> AutomationDecision {
        AutomationDecision {
            at_ms,
            action: AutomationAction::Kept,
            previous_profile: OptimizationProfile::Balanced,
            profile: OptimizationProfile::Balanced,
            reward_before: None,
            reward_after: None,
            reasons: vec!["test".to_string()],
        }
    }

    #[test]
    fn persists_and_reloads_newest_first() {
        let store = Store::open_in_memory().expect("store");
        persist_decision(&store, &decision(1)).expect("persist");
        persist_decision(&store, &decision(2)).expect("persist");

        let loaded = load_recent_decisions(&store, 10).expect("load");

        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].at_ms, 2);
        assert_eq!(loaded[1].at_ms, 1);
    }

    #[test]
    fn empty_history_loads_as_empty() {
        let store = Store::open_in_memory().expect("store");
        assert!(load_recent_decisions(&store, 5).expect("load").is_empty());
    }
}
