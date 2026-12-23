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

fn descriptor(
    id: &str,
    name: &str,
    description: &str,
    cooldown_ms: i64,
    conflict_group: &str,
    simulated: bool,
) -> ActionDescriptor {
    ActionDescriptor {
        id: id.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        risk: RiskLevel::Low,
        reversible: true,
        permission: Permission::StandardUser,
        capabilities: if simulated {
            vec![Capability::PowerProfile]
        } else {
            vec![Capability::SelfConfig]
        },
        supported_os: OsSupport::Windows10Plus,
        cooldown_ms,
        timeout_ms: 1_000,
        conflict_group: Some(conflict_group.to_string()),
        simulated,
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
            descriptor: descriptor(
                "self.sampling_interval",
                "Adjust sampling interval",
                "Changes how often AISO samples system telemetry.",
                5_000,
                "self.observer",
                false,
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
            descriptor: descriptor(
                "self.defer_analysis",
                "Defer background analysis",
                "Postpones AISO's own background analysis to avoid competing with the user.",
                30_000,
                "self.observer",
                false,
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

/// Simulates switching the Windows power plan.
///
/// This action exists to exercise the full safety/audit/rollback path for a
/// `PowerProfile` capability without touching the OS. The descriptor is marked
/// `simulated` and every audit entry records that fact.
pub struct SimulatedPowerPlanAction {
    descriptor: ActionDescriptor,
}

impl SimulatedPowerPlanAction {
    /// Creates the action.
    pub fn new() -> Self {
        Self {
            descriptor: descriptor(
                "power.plan.switch",
                "Switch power plan (simulated)",
                "Selects an existing Windows power plan. SIMULATED in this build: no OS setting is changed.",
                60_000,
                "power.plan",
                true,
            ),
        }
    }
}

impl Default for SimulatedPowerPlanAction {
    fn default() -> Self {
        Self::new()
    }
}

const POWER_PLANS: [&str; 3] = ["balanced", "high performance", "power saver"];

impl OptimizationAction for SimulatedPowerPlanAction {
    fn descriptor(&self) -> &ActionDescriptor {
        &self.descriptor
    }

    fn validate_params(&self, params: &Value) -> Result<(), ActionError> {
        let plan = params
            .get("plan")
            .and_then(Value::as_str)
            .ok_or_else(|| ActionError::InvalidParams("missing string field `plan`".into()))?;
        if POWER_PLANS.contains(&plan) {
            Ok(())
        } else {
            Err(ActionError::InvalidParams(format!(
                "unknown power plan `{plan}`; expected one of {POWER_PLANS:?}"
            )))
        }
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
        let before = json!({ "plan": state.power_plan });
        state.power_plan = plan.to_string();
        let after = json!({ "plan": state.power_plan });
        Ok(ActionOutcome {
            before,
            after,
            details: format!("SIMULATED power plan switch to `{plan}` (no OS change)"),
        })
    }

    fn verify(
        &self,
        outcome: &ActionOutcome,
        state: &OptimizationState,
    ) -> Result<(), ActionError> {
        let expected = outcome.after.get("plan").and_then(Value::as_str);
        if Some(state.power_plan.as_str()) == expected {
            Ok(())
        } else {
            Err(ActionError::Verification(
                "power plan was not applied".to_string(),
            ))
        }
    }

    fn rollback(
        &self,
        outcome: &ActionOutcome,
        state: &mut OptimizationState,
    ) -> Result<(), ActionError> {
        let previous = outcome
            .before
            .get("plan")
            .and_then(Value::as_str)
            .ok_or_else(|| ActionError::Rollback("missing previous plan".to_string()))?;
        state.power_plan = previous.to_string();
        Ok(())
    }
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
        let action = SimulatedPowerPlanAction::new();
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
        let action = SimulatedPowerPlanAction::new();
        assert!(matches!(
            action.validate_params(&json!({ "plan": "ultra" })),
            Err(ActionError::InvalidParams(_))
        ));
    }
}
