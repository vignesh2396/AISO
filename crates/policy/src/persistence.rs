//! Policy persistence, versioning and rollback through the Second Brain.
//!
//! Every saved policy is immutable (`v1`, `v2`, ...) and an `active` pointer
//! selects the one in use. Rolling back is just re-pointing `active` at an
//! older version: nothing is deleted, so the history stays auditable.

use aiso_memory::{MemoryDomain, Store};
use serde::{Deserialize, Serialize};

use crate::context::ContextSpec;
use crate::policy::LinUcbPolicy;
use crate::simulation::Evaluation;

/// A persisted, fully reloadable policy version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PolicySnapshot {
    /// Monotonic version assigned on save.
    pub version: u32,
    /// Algorithm name (currently always `linucb`).
    pub algorithm: String,
    /// Context schema this policy was trained for.
    pub context_schema_version: u32,
    /// When the policy was saved.
    pub trained_at_ms: i64,
    /// Measured simulator evaluation.
    pub evaluation: Evaluation,
    /// Baselines and verdict at save time (free-form, untrusted display data).
    pub baseline_comparison: serde_json::Value,
    /// Complete policy state, so it can be reloaded exactly.
    pub parameters: LinUcbPolicy,
}

impl PolicySnapshot {
    /// Creates a snapshot ready to be saved (version is assigned by the store).
    pub fn new(
        evaluation: Evaluation,
        baseline_comparison: serde_json::Value,
        parameters: LinUcbPolicy,
    ) -> Self {
        Self {
            version: 0,
            algorithm: "linucb".to_string(),
            context_schema_version: ContextSpec::default().version,
            trained_at_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_millis() as i64)
                .unwrap_or(0),
            evaluation,
            baseline_comparison,
            parameters,
        }
    }
}

/// Errors raised by policy persistence.
#[derive(Debug, thiserror::Error)]
pub enum PolicyStoreError {
    /// The Second Brain failed.
    #[error("memory error: {0}")]
    Memory(#[from] aiso_memory::MemoryError),
    /// A stored record cannot be interpreted.
    #[error("policy record is corrupt: {0}")]
    Corrupt(String),
    /// The requested version was never saved.
    #[error("policy version {0} does not exist")]
    UnknownVersion(u32),
}

fn parse_version(key: &str) -> Option<u32> {
    key.strip_prefix('v')?.parse().ok()
}

/// Saves a new immutable version, makes it active, and returns its number.
pub fn save_policy(store: &Store, snapshot: &PolicySnapshot) -> Result<u32, PolicyStoreError> {
    let existing = store.recall(MemoryDomain::Policy, 500)?;
    let version = existing
        .iter()
        .filter_map(|entry| entry.key.as_deref())
        .filter_map(parse_version)
        .max()
        .unwrap_or(0)
        + 1;

    let mut snapshot = snapshot.clone();
    snapshot.version = version;
    let content = serde_json::to_value(&snapshot)
        .map_err(|err| PolicyStoreError::Corrupt(err.to_string()))?;

    store.remember(
        MemoryDomain::Policy,
        Some(&format!("v{version}")),
        &content,
        0.8,
    )?;
    store.remember(
        MemoryDomain::Policy,
        Some("active"),
        &serde_json::json!({ "version": version }),
        1.0,
    )?;
    Ok(version)
}

/// Loads one saved version.
pub fn load_policy(store: &Store, version: u32) -> Result<PolicySnapshot, PolicyStoreError> {
    let record = store
        .latest(MemoryDomain::Policy, &format!("v{version}"))?
        .ok_or(PolicyStoreError::UnknownVersion(version))?;
    serde_json::from_value(record.content).map_err(|err| PolicyStoreError::Corrupt(err.to_string()))
}

/// Returns the currently active policy.
pub fn active_policy(store: &Store) -> Result<Option<PolicySnapshot>, PolicyStoreError> {
    let Some(pointer) = store.latest(MemoryDomain::Policy, "active")? else {
        return Ok(None);
    };
    let version = pointer
        .content
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| PolicyStoreError::Corrupt("active pointer".to_string()))?;
    load_policy(store, version).map(Some)
}

/// Re-activates an older version (rollback).
pub fn activate_policy(store: &Store, version: u32) -> Result<PolicySnapshot, PolicyStoreError> {
    let snapshot = load_policy(store, version)?;
    store.remember(
        MemoryDomain::Policy,
        Some("active"),
        &serde_json::json!({ "version": version }),
        1.0,
    )?;
    Ok(snapshot)
}

/// Saved versions, newest first.
pub fn policy_versions(store: &Store, limit: u32) -> Result<Vec<u32>, PolicyStoreError> {
    let records = store.recall(MemoryDomain::Policy, limit)?;
    Ok(records
        .iter()
        .filter_map(|entry| entry.key.as_deref())
        .filter_map(parse_version)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> PolicySnapshot {
        let parameters = LinUcbPolicy::new(
            0.5,
            1.0,
            ContextSpec::default().dimension(),
            vec![
                crate::policy::NO_ACTION.to_string(),
                "self.sampling_interval".to_string(),
            ],
        )
        .expect("policy");
        PolicySnapshot::new(
            Evaluation {
                mean_reward: 0.1,
                std_dev: 0.01,
                steps: 100,
                seeds: 3,
            },
            serde_json::json!({ "verdict": "no_change" }),
            parameters,
        )
    }

    #[test]
    fn saves_versions_and_moves_the_active_pointer() {
        let store = Store::open_in_memory().expect("store");

        let first = save_policy(&store, &snapshot()).expect("save");
        let second = save_policy(&store, &snapshot()).expect("save");
        assert_eq!((first, second), (1, 2));
        assert_eq!(
            active_policy(&store)
                .expect("active")
                .expect("some")
                .version,
            2
        );

        activate_policy(&store, first).expect("activate");
        assert_eq!(
            active_policy(&store)
                .expect("active")
                .expect("some")
                .version,
            1
        );
    }

    #[test]
    fn reloaded_policy_is_identical() {
        let store = Store::open_in_memory().expect("store");
        let original = snapshot();
        let version = save_policy(&store, &original).expect("save");

        let loaded = load_policy(&store, version).expect("load");

        assert_eq!(loaded.parameters, original.parameters);
        assert_eq!(loaded.evaluation, original.evaluation);
        assert_eq!(loaded.version, version);
    }

    #[test]
    fn versions_are_listed_newest_first() {
        let store = Store::open_in_memory().expect("store");
        save_policy(&store, &snapshot()).expect("save");
        save_policy(&store, &snapshot()).expect("save");
        assert_eq!(policy_versions(&store, 10).expect("list"), vec![2, 1]);
    }

    #[test]
    fn unknown_version_is_an_error() {
        let store = Store::open_in_memory().expect("store");
        assert!(matches!(
            load_policy(&store, 99),
            Err(PolicyStoreError::UnknownVersion(99))
        ));
        assert!(matches!(
            activate_policy(&store, 99),
            Err(PolicyStoreError::UnknownVersion(99))
        ));
    }

    #[test]
    fn no_active_policy_before_the_first_save() {
        let store = Store::open_in_memory().expect("store");
        assert!(active_policy(&store).expect("query").is_none());
    }
}
