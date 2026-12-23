//! Built-in actions.
//!
//! All three are self-scoped or simulated:
//! - `self.sampling_interval` and `self.defer_analysis` only tune AISO's own
//!   observer state;
//! - `power.plan.switch` is **simulated**: it records the intended plan in
//!   memory and never calls the OS. Real `powercfg` execution is pending
//!   explicit authorization and real-system validation.

use aiso_safety::{ActionDescriptor, Capability, OsSupport, Permission, RiskLevel};
use serde_json::{Value, json};

use crate::registry::{ActionError, ActionOutcome, OptimizationAction, OptimizationState};

fn self_descriptor(
    id: &str,
    name: &str,
    description: &str,
    cooldown_ms: i64,
    conflict_group: &str,
) -> ActionDescriptor {
    ActionDescriptor {
        id: id.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        risk: RiskLevel::Low,
        reversible: true,
        permission: Permission::StandardUser,
        capabilities: vec![Capability::SelfConfig],
        supported_os: OsSupport::Windows10Plus,
        cooldown_ms,
        timeout_ms: 1_000,
        conflict_group: Some(conflict_group.to_string()),
        simulated: false,
    }
}

fn required_u64(
    params: &Value,
    field: &str,
    range: std::ops::RangeInclusive<u64>,
) -> Result<u64, ActionError> {
    let value = params
        .get(field)
        .and_then(Value::as_u64)
        .ok_or_else(|| ActionError::InvalidParams(format!("missing integer field `{field}`")))?;
    if !range.contains(&value) {
        return Err(ActionError::InvalidParams(format!(
            "`{field}` must be in {range:?}, got {value}"
        )));
    }
    Ok(value)
}

/// Changes how often AISO samples telemetry.
pub struct SamplingIntervalAction {
    descriptor: ActionDescriptor,
}

impl SamplingIntervalAction {
    /// Creates the action.
    pub fn new() -> Self {
        Self {
            descriptor: self_descriptor(
                "self.sampling_interval",
                "Adjust sampling interval",
                "Changes how often AISO samples system telemetry.",
                5_000,
                "self.observer",
            ),
        }
    }
}

impl Default for SamplingIntervalAction {
    fn default() -> Self {
        Self::new()
    }
}

impl OptimizationAction for SamplingIntervalAction {
    fn descriptor(&self) -> &ActionDescriptor {
        &self.descriptor
    }

    fn validate_params(&self, params: &Value) -> Result<(), ActionError> {
        required_u64(params, "seconds", 1..=3600).map(|_| ())
    }

    fn check_preconditions(&self, _state: &OptimizationState) -> Result<(), ActionError> {
        Ok(())
    }

    fn execute(
        &self,
        params: &Value,
        state: &mut OptimizationState,
        _now_ms: i64,
    ) -> Result<ActionOutcome, ActionError> {
        let seconds = required_u64(params, "seconds", 1..=3600)?;
        let before = json!({ "seconds": state.sampling_interval_secs });
        state.sampling_interval_secs = seconds;
        let after = json!({ "seconds": state.sampling_interval_secs });
        Ok(ActionOutcome {
            before,
            after,
            details: format!("sampling interval set to {seconds}s"),
        })
    }

    fn verify(
        &self,
        outcome: &ActionOutcome,
        state: &OptimizationState,
    ) -> Result<(), ActionError> {
        let expected = outcome
            .after
            .get("seconds")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if state.sampling_interval_secs == expected {
            Ok(())
        } else {
            Err(ActionError::Verification(format!(
                "expected {expected}s, state is {}s",
                state.sampling_interval_secs
            )))
        }
    }

    fn rollback(
        &self,
        outcome: &ActionOutcome,
        state: &mut OptimizationState,
    ) -> Result<(), ActionError> {
        let previous = outcome
            .before
            .get("seconds")
            .and_then(Value::as_u64)
            .ok_or_else(|| ActionError::Rollback("missing previous interval".to_string()))?;
        state.sampling_interval_secs = previous;
        Ok(())
    }
}

/// Defers AISO's own background analysis for a while.
pub struct DeferAnalysisAction {
    descriptor: ActionDescriptor,
}

impl DeferAnalysisAction {
    /// Creates the action.
    pub fn new() -> Self {
        Self {
            descriptor: self_descriptor(
                "self.defer_analysis",
                "Defer background analysis",
                "Postpones AISO's own background analysis to avoid competing with the user.",
                30_000,
                "self.observer",
            ),
        }
    }
}

impl Default for DeferAnalysisAction {
    fn default() -> Self {
        Self::new()
    }
}

impl OptimizationAction for DeferAnalysisAction {
    fn descriptor(&self) -> &ActionDescriptor {
        &self.descriptor
    }

    fn validate_params(&self, params: &Value) -> Result<(), ActionError> {
        required_u64(params, "minutes", 1..=120).map(|_| ())
    }

    fn check_preconditions(&self, _state: &OptimizationState) -> Result<(), ActionError> {
        Ok(())
    }

    fn execute(
        &self,
        params: &Value,
        state: &mut OptimizationState,
        now_ms: i64,
    ) -> Result<ActionOutcome, ActionError> {
        let minutes = required_u64(params, "minutes", 1..=120)?;
        let before = json!({ "deferred_until_ms": state.analysis_deferred_until_ms });
        let until = now_ms.saturating_add((minutes as i64).saturating_mul(60_000));
        state.analysis_deferred_until_ms = Some(until);
        let after = json!({ "deferred_until_ms": state.analysis_deferred_until_ms });
        Ok(ActionOutcome {
            before,
            after,
            details: format!("analysis deferred for {minutes} minute(s)"),
        })
    }

    fn verify(
        &self,
        outcome: &ActionOutcome,
        state: &OptimizationState,
    ) -> Result<(), ActionError> {
        let expected = outcome
            .after
            .get("deferred_until_ms")
            .and_then(Value::as_i64);
        if state.analysis_deferred_until_ms == expected {
            Ok(())
        } else {
            Err(ActionError::Verification(
                "deferral timestamp was not applied".to_string(),
            ))
        }
    }

    fn rollback(
        &self,
        outcome: &ActionOutcome,
        state: &mut OptimizationState,
    ) -> Result<(), ActionError> {
        state.analysis_deferred_until_ms = outcome
            .before
            .get("deferred_until_ms")
            .and_then(Value::as_i64);
        Ok(())
    }
}

/// Snapshot of one OS power scheme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerSchemeState {
    /// Friendly name when known.
    pub name: Option<String>,
    /// Canonical GUID string.
    pub guid: String,
}

/// Read/write access to the OS power scheme.
///
/// The optimizer never calls the OS itself: the application injects a
/// controller (real Windows in production, in-memory in tests/simulation).
pub trait PowerSchemeController: Send + Sync {
    /// Current scheme.
    fn active(&self) -> Result<PowerSchemeState, ActionError>;
    /// Resolves a well-known plan name.
    fn resolve(&self, plan: &str) -> Option<PowerSchemeState>;
    /// Applies a scheme.
    fn apply(&self, scheme: &PowerSchemeState) -> Result<(), ActionError>;
}

/// In-memory controller for tests and simulation mode.
#[derive(Debug)]
pub struct SimulatedPowerScheme {
    current: std::sync::Mutex<PowerSchemeState>,
}

impl SimulatedPowerScheme {
    /// Starts on `plan`.
    pub fn new(plan: &str) -> Self {
        Self {
            current: std::sync::Mutex::new(simulated_scheme(plan)),
        }
    }
}

impl Default for SimulatedPowerScheme {
    fn default() -> Self {
        Self::new("high performance")
    }
}

fn simulated_scheme(plan: &str) -> PowerSchemeState {
    PowerSchemeState {
        name: Some(plan.to_string()),
        guid: format!("sim-{plan}"),
    }
}

impl PowerSchemeController for SimulatedPowerScheme {
    fn active(&self) -> Result<PowerSchemeState, ActionError> {
        self.current
            .lock()
            .map(|scheme| scheme.clone())
            .map_err(|_| ActionError::Execution("power scheme lock poisoned".to_string()))
    }

    fn resolve(&self, plan: &str) -> Option<PowerSchemeState> {
        POWER_PLANS.contains(&plan).then(|| simulated_scheme(plan))
    }

    fn apply(&self, scheme: &PowerSchemeState) -> Result<(), ActionError> {
        let mut current = self
            .current
            .lock()
            .map_err(|_| ActionError::Execution("power scheme lock poisoned".to_string()))?;
        *current = scheme.clone();
        Ok(())
    }
}

const POWER_PLANS: [&str; 3] = ["balanced", "high performance", "power saver"];

fn power_descriptor(simulated: bool) -> ActionDescriptor {
    ActionDescriptor {
        id: "power.plan.switch".to_string(),
        name: if simulated {
            "Switch power plan (simulated)".to_string()
        } else {
            "Switch power plan".to_string()
        },
        description: if simulated {
            "Selects an existing Windows power plan. SIMULATED: no OS setting is changed."
                .to_string()
        } else {
            "Selects an existing Windows power plan and restores it on rollback.".to_string()
        },
        risk: RiskLevel::Low,
        reversible: true,
        permission: Permission::StandardUser,
        capabilities: vec![Capability::PowerProfile],
        supported_os: OsSupport::Windows10Plus,
        cooldown_ms: 60_000,
        timeout_ms: 5_000,
        conflict_group: Some("power.plan".to_string()),
        simulated,
    }
}

/// Switches the OS power plan.
///
/// With [`SimulatedPowerScheme`] it changes in-memory state only (marked
/// `simulated` in the descriptor and audit). With a real controller it changes
/// the active Windows scheme, verifies it by reading it back, and restores the
/// previous scheme on rollback.
pub struct PowerPlanAction {
    descriptor: ActionDescriptor,
    controller: Box<dyn PowerSchemeController>,
}

impl PowerPlanAction {
    /// In-memory action used by the default registry.
    pub fn simulated() -> Self {
        Self::from_controller(Box::new(SimulatedPowerScheme::default()), true)
    }

    /// Action backed by a real controller (the Windows adapter in the app).
    pub fn with_controller(controller: Box<dyn PowerSchemeController>) -> Self {
        Self::from_controller(controller, false)
    }

    fn from_controller(controller: Box<dyn PowerSchemeController>, simulated: bool) -> Self {
        Self {
            descriptor: power_descriptor(simulated),
            controller,
        }
    }
}

impl OptimizationAction for PowerPlanAction {
    fn descriptor(&self) -> &ActionDescriptor {
        &self.descriptor
    }

    fn validate_params(&self, params: &Value) -> Result<(), ActionError> {
        let plan = params
            .get("plan")
            .and_then(Value::as_str)
            .ok_or_else(|| ActionError::InvalidParams("missing string field `plan`".into()))?;
        if self.controller.resolve(plan).is_none() {
            return Err(ActionError::InvalidParams(format!(
                "unknown power plan `{plan}`; expected one of {POWER_PLANS:?}"
            )));
        }
        Ok(())
    }

    fn check_preconditions(&self, _state: &OptimizationState) -> Result<(), ActionError> {
        Ok(())
    }

    fn execute(
        &self,
        params: &Value,
        state: &mut OptimizationState,
        _now_ms: i64,
    ) -> Result<ActionOutcome, ActionError> {
        let plan = params
            .get("plan")
            .and_then(Value::as_str)
            .ok_or_else(|| ActionError::InvalidParams("missing `plan`".into()))?;
        let before = self.controller.active()?;
        let target = self
            .controller
            .resolve(plan)
            .ok_or_else(|| ActionError::InvalidParams(format!("unknown power plan `{plan}`")))?;
        self.controller.apply(&target)?;
        state.power_plan = plan.to_string();

        Ok(ActionOutcome {
            before: scheme_json(&before),
            after: scheme_json(&target),
            details: if self.descriptor.simulated {
                format!("SIMULATED power plan switch to `{plan}` (no OS change)")
            } else {
                format!("power plan switched to `{plan}`")
            },
        })
    }

    fn verify(
        &self,
        outcome: &ActionOutcome,
        _state: &OptimizationState,
    ) -> Result<(), ActionError> {
        let expected = outcome
            .after
            .get("guid")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let active = self.controller.active()?;
        if active.guid == expected {
            Ok(())
        } else {
            Err(ActionError::Verification(format!(
                "expected scheme {expected}, active is {}",
                active.guid
            )))
        }
    }

    fn rollback(
        &self,
        outcome: &ActionOutcome,
        state: &mut OptimizationState,
    ) -> Result<(), ActionError> {
        let previous = PowerSchemeState {
            name: outcome
                .before
                .get("plan")
                .and_then(Value::as_str)
                .map(str::to_string),
            guid: outcome
                .before
                .get("guid")
                .and_then(Value::as_str)
                .ok_or_else(|| ActionError::Rollback("missing previous scheme".to_string()))?
                .to_string(),
        };
        self.controller.apply(&previous)?;
        state.power_plan = previous.name.unwrap_or_else(|| "unknown".to_string());
        Ok(())
    }
}

fn scheme_json(scheme: &PowerSchemeState) -> Value {
    json!({ "plan": scheme.name, "guid": scheme.guid })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampling_interval_applies_verifies_and_rolls_back() {
        let action = SamplingIntervalAction::new();
        let mut state = OptimizationState::default();
        let params = json!({ "seconds": 15 });

        action.validate_params(&params).expect("valid");
        let outcome = action.execute(&params, &mut state, 0).expect("execute");
        assert_eq!(state.sampling_interval_secs, 15);
        action.verify(&outcome, &state).expect("verified");

        action.rollback(&outcome, &mut state).expect("rollback");
        assert_eq!(state.sampling_interval_secs, 5);
    }

    #[test]
    fn sampling_interval_rejects_out_of_range() {
        let action = SamplingIntervalAction::new();
        for params in [
            json!({}),
            json!({ "seconds": 0 }),
            json!({ "seconds": 3601 }),
        ] {
            assert!(matches!(
                action.validate_params(&params),
                Err(ActionError::InvalidParams(_))
            ));
        }
    }

    #[test]
    fn defer_analysis_sets_and_restores_deadline() {
        let action = DeferAnalysisAction::new();
        let mut state = OptimizationState::default();
        let params = json!({ "minutes": 5 });

        let outcome = action.execute(&params, &mut state, 1_000).expect("execute");
        assert_eq!(state.analysis_deferred_until_ms, Some(301_000));
        action.verify(&outcome, &state).expect("verified");

        action.rollback(&outcome, &mut state).expect("rollback");
        assert_eq!(state.analysis_deferred_until_ms, None);
    }

    #[test]
    fn power_plan_is_simulated_and_reversible() {
        let action = PowerPlanAction::simulated();
        assert!(action.descriptor().simulated);
        let mut state = OptimizationState::default();
        let params = json!({ "plan": "balanced" });

        let outcome = action.execute(&params, &mut state, 0).expect("execute");
        assert_eq!(state.power_plan, "balanced");
        assert!(outcome.details.contains("SIMULATED"));
        action.verify(&outcome, &state).expect("verified");

        action.rollback(&outcome, &mut state).expect("rollback");
        assert_eq!(state.power_plan, "high performance");
    }

    #[test]
    fn power_plan_rejects_unknown_plan() {
        let action = PowerPlanAction::simulated();
        assert!(matches!(
            action.validate_params(&json!({ "plan": "ultra" })),
            Err(ActionError::InvalidParams(_))
        ));
    }

    struct RecordingScheme {
        current: std::sync::Mutex<PowerSchemeState>,
        applied: std::sync::Mutex<Vec<String>>,
    }

    impl RecordingScheme {
        fn new(plan: &str) -> Self {
            Self {
                current: std::sync::Mutex::new(PowerSchemeState {
                    name: Some(plan.to_string()),
                    guid: format!("real-{plan}"),
                }),
                applied: std::sync::Mutex::new(Vec::new()),
            }
        }
    }

    impl PowerSchemeController for std::sync::Arc<RecordingScheme> {
        fn active(&self) -> Result<PowerSchemeState, ActionError> {
            Ok(self.current.lock().expect("lock").clone())
        }

        fn resolve(&self, plan: &str) -> Option<PowerSchemeState> {
            POWER_PLANS.contains(&plan).then(|| PowerSchemeState {
                name: Some(plan.to_string()),
                guid: format!("real-{plan}"),
            })
        }

        fn apply(&self, scheme: &PowerSchemeState) -> Result<(), ActionError> {
            self.applied.lock().expect("lock").push(scheme.guid.clone());
            *self.current.lock().expect("lock") = scheme.clone();
            Ok(())
        }
    }

    #[test]
    fn real_controller_applies_verifies_and_restores() {
        let controller = std::sync::Arc::new(RecordingScheme::new("high performance"));
        let action = PowerPlanAction::with_controller(Box::new(controller.clone()));
        assert!(!action.descriptor().simulated);
        let mut state = OptimizationState::default();

        let outcome = action
            .execute(&json!({ "plan": "balanced" }), &mut state, 0)
            .expect("execute");
        action.verify(&outcome, &state).expect("verified");
        assert_eq!(controller.active().expect("active").guid, "real-balanced");

        action.rollback(&outcome, &mut state).expect("rollback");
        assert_eq!(
            controller.active().expect("active").guid,
            "real-high performance"
        );
        assert_eq!(controller.applied.lock().expect("lock").len(), 2);
    }
}
