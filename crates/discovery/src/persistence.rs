//! Durable registry snapshots in the Second Brain.
//!
//! The whole registry (records plus transition history) is stored as one
//! versioned JSON document in policy memory. Latest wins; older snapshots stay
//! in the append-only history for inspection.

use aiso_memory::{MemoryDomain, Store};

use crate::registry::DiscoveryRegistry;

/// Key under which registry snapshots are stored.
pub const DISCOVERY_KEY: &str = "discovery_registry";

/// Errors raised by discovery persistence.
#[derive(Debug, thiserror::Error)]
pub enum DiscoveryStoreError {
    /// The Second Brain failed.
    #[error("memory error: {0}")]
    Memory(#[from] aiso_memory::MemoryError),
    /// The stored snapshot cannot be interpreted.
    #[error("discovery registry is corrupt: {0}")]
    Corrupt(String),
}

/// Appends the current registry snapshot and returns its memory id.
pub fn save_registry(
    store: &Store,
    registry: &DiscoveryRegistry,
) -> Result<i64, DiscoveryStoreError> {
    let content = serde_json::to_value(registry)
        .map_err(|err| DiscoveryStoreError::Corrupt(err.to_string()))?;
    store
        .remember(MemoryDomain::Policy, Some(DISCOVERY_KEY), &content, 0.8)
        .map_err(Into::into)
}

/// Loads the most recent registry snapshot, if any was saved.
pub fn load_latest_registry(
    store: &Store,
) -> Result<Option<DiscoveryRegistry>, DiscoveryStoreError> {
    let Some(record) = store.latest(MemoryDomain::Policy, DISCOVERY_KEY)? else {
        return Ok(None);
    };
    serde_json::from_value(record.content)
        .map(Some)
        .map_err(|err| DiscoveryStoreError::Corrupt(err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::StrategyState;
    use crate::template::CandidateStrategy;
    use serde_json::json;

    fn candidate() -> CandidateStrategy {
        CandidateStrategy {
            id: "sampling#0".to_string(),
            template_id: "sampling".to_string(),
            action_id: "self.sampling_interval".to_string(),
            params: json!({ "seconds": 10 }),
        }
    }

    #[test]
    fn roundtrips_records_and_history() {
        let store = Store::open_in_memory().expect("store");
        let mut registry = DiscoveryRegistry::new();
        registry.register(candidate(), 1).expect("register");
        registry
            .reject("sampling#0", "not better", 2)
            .expect("reject");

        save_registry(&store, &registry).expect("save");
        let loaded = load_latest_registry(&store).expect("load").expect("some");

        assert_eq!(loaded, registry);
        assert_eq!(loaded.state("sampling#0"), Some(StrategyState::Rejected));
        assert_eq!(loaded.history().len(), 2);
    }

    #[test]
    fn empty_store_loads_none() {
        let store = Store::open_in_memory().expect("store");
        assert!(load_latest_registry(&store).expect("load").is_none());
    }

    #[test]
    fn latest_snapshot_wins() {
        let store = Store::open_in_memory().expect("store");
        let first = DiscoveryRegistry::new();
        save_registry(&store, &first).expect("save");

        let mut second = DiscoveryRegistry::new();
        second.register(candidate(), 1).expect("register");
        save_registry(&store, &second).expect("save");

        let loaded = load_latest_registry(&store).expect("load").expect("some");
        assert_eq!(loaded.records().count(), 1);
    }

    #[test]
    fn corrupt_snapshot_is_an_error() {
        let store = Store::open_in_memory().expect("store");
        store
            .remember(
                MemoryDomain::Policy,
                Some(DISCOVERY_KEY),
                &json!({ "records": "nope" }),
                0.5,
            )
            .expect("remember");
        assert!(matches!(
            load_latest_registry(&store),
            Err(DiscoveryStoreError::Corrupt(_))
        ));
    }
}
