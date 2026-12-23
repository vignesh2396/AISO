//! Action registry: the only executable capabilities AISO may ever use.

use std::collections::BTreeMap;

use aiso_safety::ActionDescriptor;
use serde_json::Value;

/// Tunable optimizer state. These are AISO's own settings; no OS setting is
/// stored here except the simulated power-plan value.
#[derive(Debug, Clone, PartialEq)]
pub struct OptimizationState {
    /// Observer sampling interval.
    pub sampling_interval_secs: u64,
    /// Background analysis is deferred until this timestamp, if set.
    pub analysis_deferred_until_ms: Option<i64>,
    /// Selected power plan. Simulated in this build.
    pub power_plan: String,
}

impl Default for OptimizationState {
    fn default() -> Self {
        Self {
            sampling_interval_secs: 5,
            analysis_deferred_until_ms: None,
            power_plan: "high performance".to_string(),
        }
    }
}

/// What an execution changed, kept for verification and rollback.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionOutcome {
    /// State before the action.
    pub before: Value,
    /// State after the action.
    pub after: Value,
    /// Human-readable description.
    pub details: String,
}

/// Errors raised by an action.
#[derive(Debug, thiserror::Error)]
pub enum ActionError {
    /// Parameters are missing or out of range.
    #[error("invalid parameters: {0}")]
    InvalidParams(String),
    /// The action cannot run on this state.
    #[error("precondition failed: {0}")]
    Precondition(String),
    /// Execution failed.
    #[error("execution failed: {0}")]
    Execution(String),
    /// The post-condition check failed.
    #[error("verification failed: {0}")]
    Verification(String),
    /// The action could not be undone.
    #[error("rollback failed: {0}")]
    Rollback(String),
}

/// One executable optimization capability.
///
/// Implementations are registered once and only reached through the safety
/// controller. They must never panic on bad parameters.
pub trait OptimizationAction: Send + Sync {
    /// Static description used by safety and the UI.
    fn descriptor(&self) -> &ActionDescriptor;

    /// Validates parameters before anything else runs.
    fn validate_params(&self, params: &Value) -> Result<(), ActionError>;

    /// Checks the current state allows the action.
    fn check_preconditions(&self, state: &OptimizationState) -> Result<(), ActionError>;

    /// Applies the action.
    fn execute(
        &self,
        params: &Value,
        state: &mut OptimizationState,
        now_ms: i64,
    ) -> Result<ActionOutcome, ActionError>;

    /// Confirms the action had the intended effect.
    fn verify(&self, outcome: &ActionOutcome, state: &OptimizationState)
    -> Result<(), ActionError>;

    /// Restores the state captured in `outcome`.
    fn rollback(
        &self,
        outcome: &ActionOutcome,
        state: &mut OptimizationState,
    ) -> Result<(), ActionError>;
}

/// Versioned registry of approved actions.
#[derive(Default)]
pub struct ActionRegistry {
    actions: BTreeMap<String, Box<dyn OptimizationAction>>,
}

impl ActionRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an action, returning any previous action with the same id.
    pub fn register(
        &mut self,
        action: Box<dyn OptimizationAction>,
    ) -> Option<Box<dyn OptimizationAction>> {
        self.actions.insert(action.descriptor().id.clone(), action)
    }

    /// Looks up an action by id.
    pub fn get(&self, id: &str) -> Option<&dyn OptimizationAction> {
        self.actions.get(id).map(|action| action.as_ref())
    }

    /// Registered ids, sorted.
    pub fn ids(&self) -> Vec<&str> {
        self.actions.keys().map(String::as_str).collect()
    }

    /// Descriptors of every registered action.
    pub fn descriptors(&self) -> Vec<&ActionDescriptor> {
        self.actions
            .values()
            .map(|action| action.descriptor())
            .collect()
    }

    /// Number of registered actions.
    pub fn len(&self) -> usize {
        self.actions.len()
    }

    /// Whether the registry is empty.
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }
}
