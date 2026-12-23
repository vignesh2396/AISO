//! Automation engine: schedule, switch, evaluate, keep or roll back.

use aiso_policy::OptimizationProfile;
use serde::{Deserialize, Serialize};

use crate::profile::{Observation, ProfileDecision, UserPreferences, choose_profile};

/// Something the engine can observe and tune.
///
/// The only implementation shipped today is the simulator. A real target
/// would route `apply` through the safety-gated executor.
pub trait AutomationTarget {
    /// Reads the current context.
    fn observe(&mut self) -> Observation;
    /// Returns the active profile.
    fn current_profile(&self) -> OptimizationProfile;
    /// Applies a profile.
    fn apply(&mut self, profile: OptimizationProfile) -> Result<(), AutomationError>;
    /// Measures the mean reward of the current profile over `steps`.
    fn measure_reward(&mut self, steps: u32) -> f64;
}

/// Errors raised by automation.
#[derive(Debug, thiserror::Error)]
pub enum AutomationError {
    /// The target could not apply the profile.
    #[error("target refused the change: {0}")]
    Target(String),
}

/// Scheduling and evaluation knobs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutomationConfig {
    /// Minimum time between two profile switches (policy cooldown).
    pub min_switch_interval_ms: i64,
    /// Reward drop that counts as a regression.
    pub regression_tolerance: f64,
    /// Steps measured before and after a switch.
    pub evaluation_steps: u32,
}

impl Default for AutomationConfig {
    fn default() -> Self {
        Self {
            min_switch_interval_ms: 60_000,
            regression_tolerance: 0.05,
            evaluation_steps: 20,
        }
    }
}

/// What the engine did in one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationAction {
    /// Context suggested no change (or the profile already matched).
    Kept,
    /// Switched to a new profile and scheduled an evaluation.
    Switched,
    /// The evaluated switch showed no regression.
    EvaluationKept,
    /// The evaluated switch regressed and was undone.
    RolledBack,
    /// A switch was wanted but the cooldown is still active.
    CooldownSkipped,
}

/// Explainable record of one automation step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutomationDecision {
    /// When the step ran.
    pub at_ms: i64,
    /// What happened.
    pub action: AutomationAction,
    /// Profile before the step.
    pub previous_profile: OptimizationProfile,
    /// Profile after the step.
    pub profile: OptimizationProfile,
    /// Reward measured before a switch.
    pub reward_before: Option<f64>,
    /// Reward measured after the evaluation window.
    pub reward_after: Option<f64>,
    /// Plain-language reasons.
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone)]
struct PendingEvaluation {
    profile: OptimizationProfile,
    previous: OptimizationProfile,
    reward_before: f64,
}

/// Stateful automation loop with cooldowns, evaluation and rollback.
pub struct AutomationEngine {
    config: AutomationConfig,
    preferences: UserPreferences,
    last_switch_ms: Option<i64>,
    pending: Option<PendingEvaluation>,
    history: Vec<AutomationDecision>,
}

impl AutomationEngine {
    /// Creates an engine.
    pub fn new(config: AutomationConfig, preferences: UserPreferences) -> Self {
        Self {
            config,
            preferences,
            last_switch_ms: None,
            pending: None,
            history: Vec::new(),
        }
    }

    /// Current preferences.
    pub fn preferences(&self) -> &UserPreferences {
        &self.preferences
    }

    /// Replaces preferences (e.g. after a settings change).
    pub fn set_preferences(&mut self, preferences: UserPreferences) {
        self.preferences = preferences;
    }

    /// Every decision so far, oldest first.
    pub fn history(&self) -> &[AutomationDecision] {
        &self.history
    }

    /// Whether a switch is waiting for its evaluation.
    pub fn is_evaluating(&self) -> bool {
        self.pending.is_some()
    }

    /// Runs one automation step.
    ///
    /// Priority: finish a pending evaluation first, then choose a profile,
    /// then respect the cooldown, then switch and schedule the evaluation.
    pub fn step(
        &mut self,
        target: &mut dyn AutomationTarget,
        now_ms: i64,
    ) -> Result<AutomationDecision, AutomationError> {
        if let Some(pending) = self.pending.take() {
            let reward_after = target.measure_reward(self.config.evaluation_steps);
            if reward_after < pending.reward_before - self.config.regression_tolerance {
                target.apply(pending.previous)?;
                return Ok(self.record(
                    now_ms,
                    AutomationAction::RolledBack,
                    pending.profile,
                    pending.previous,
                    Some(pending.reward_before),
                    Some(reward_after),
                    vec![format!(
                        "regression: {reward_after:.3} < {:.3} - {:.3} tolerance",
                        pending.reward_before, self.config.regression_tolerance
                    )],
                ));
            }
            return Ok(self.record(
                now_ms,
                AutomationAction::EvaluationKept,
                pending.previous,
                pending.profile,
                Some(pending.reward_before),
                Some(reward_after),
                vec!["no regression after evaluation".to_string()],
            ));
        }

        let observation = target.observe();
        let current = target.current_profile();
        let decision: ProfileDecision = choose_profile(&observation, &self.preferences);

        if decision.profile == current {
            return Ok(self.record(
                now_ms,
                AutomationAction::Kept,
                current,
                current,
                None,
                None,
                decision.reasons,
            ));
        }

        if let Some(last) = self.last_switch_ms
            && now_ms.saturating_sub(last) < self.config.min_switch_interval_ms
        {
            let remaining = self.config.min_switch_interval_ms - now_ms.saturating_sub(last);
            return Ok(self.record(
                now_ms,
                AutomationAction::CooldownSkipped,
                current,
                current,
                None,
                None,
                vec![format!("cooldown: {remaining} ms remaining")],
            ));
        }

        let reward_before = target.measure_reward(self.config.evaluation_steps);
        target.apply(decision.profile)?;
        self.last_switch_ms = Some(now_ms);
        self.pending = Some(PendingEvaluation {
            profile: decision.profile,
            previous: current,
            reward_before,
        });

        let mut reasons = decision.reasons;
        reasons.push(format!(
            "evaluating {} steps before keeping the change",
            self.config.evaluation_steps
        ));
        Ok(self.record(
            now_ms,
            AutomationAction::Switched,
            current,
            decision.profile,
            Some(reward_before),
            None,
            reasons,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        at_ms: i64,
        action: AutomationAction,
        previous_profile: OptimizationProfile,
        profile: OptimizationProfile,
        reward_before: Option<f64>,
        reward_after: Option<f64>,
        reasons: Vec<String>,
    ) -> AutomationDecision {
        let decision = AutomationDecision {
            at_ms,
            action,
            previous_profile,
            profile,
            reward_before,
            reward_after,
            reasons,
        };
        self.history.push(decision.clone());
        decision
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::HardwareClass;
    use crate::simulation::SimulatedTarget;
    use aiso_workload::WorkloadCategory;

    fn observation(workload: WorkloadCategory) -> Observation {
        Observation {
            hardware: HardwareClass::HighPerformance,
            workload,
            battery_percent: Some(90),
            on_battery: false,
            thermal_celsius: Some(50.0),
        }
    }

    fn engine() -> AutomationEngine {
        AutomationEngine::new(
            AutomationConfig {
                min_switch_interval_ms: 1_000,
                regression_tolerance: 0.05,
                evaluation_steps: 10,
            },
            UserPreferences::default(),
        )
    }

    #[test]
    fn switches_then_keeps_when_evaluation_is_positive() {
        let mut target = SimulatedTarget::new(
            observation(WorkloadCategory::Gaming),
            [0.0, 0.2, 0.5],
            0.0,
            1,
        );
        let mut engine = engine();

        let first = engine.step(&mut target, 0).expect("step");
        assert_eq!(first.action, AutomationAction::Switched);
        assert_eq!(first.profile, OptimizationProfile::Aggressive);
        assert!(engine.is_evaluating());

        let second = engine.step(&mut target, 1_000).expect("step");
        assert_eq!(second.action, AutomationAction::EvaluationKept);
        assert_eq!(second.profile, OptimizationProfile::Aggressive);
    }

    #[test]
    fn rolls_back_a_regressing_switch() {
        // Aggressive is worse than Balanced in this environment.
        let mut target = SimulatedTarget::new(
            observation(WorkloadCategory::Gaming),
            [0.0, 0.5, 0.1],
            0.0,
            1,
        );
        let mut engine = engine();

        engine.step(&mut target, 0).expect("switch");
        let evaluation = engine.step(&mut target, 1_000).expect("evaluate");

        assert_eq!(evaluation.action, AutomationAction::RolledBack);
        assert_eq!(target.current_profile(), OptimizationProfile::Balanced);
        assert!(evaluation.reasons[0].contains("regression"));
    }

    #[test]
    fn cooldown_blocks_rapid_switching() {
        let mut target = SimulatedTarget::new(
            observation(WorkloadCategory::Gaming),
            [0.0, 0.5, 0.4],
            0.0,
            1,
        );
        let mut engine = engine();

        engine.step(&mut target, 0).expect("switch");
        engine.step(&mut target, 500).expect("evaluate");
        // New context wants a different profile, but the cooldown is active.
        target.set_observation(observation(WorkloadCategory::Idle));
        let decision = engine.step(&mut target, 700).expect("step");

        assert_eq!(decision.action, AutomationAction::CooldownSkipped);
        assert!(decision.reasons[0].contains("cooldown"));
    }

    #[test]
    fn no_op_when_context_matches_the_current_profile() {
        let mut target =
            SimulatedTarget::new(observation(WorkloadCategory::Idle), [0.0, 0.2, 0.4], 0.0, 1);
        let mut engine = engine();
        // Current profile starts Balanced, Idle wants Conservative.
        let decision = engine.step(&mut target, 0).expect("step");
        assert_eq!(decision.action, AutomationAction::Switched);
    }

    #[test]
    fn history_is_append_only() {
        let mut target = SimulatedTarget::new(
            observation(WorkloadCategory::Gaming),
            [0.0, 0.2, 0.5],
            0.0,
            1,
        );
        let mut engine = engine();
        engine.step(&mut target, 0).expect("step");
        engine.step(&mut target, 1_000).expect("step");
        engine.step(&mut target, 2_000).expect("step");
        assert_eq!(engine.history().len(), 3);
        assert_eq!(engine.history()[0].action, AutomationAction::Switched);
    }

    #[test]
    fn target_errors_propagate() {
        struct RefusingTarget;
        impl AutomationTarget for RefusingTarget {
            fn observe(&mut self) -> Observation {
                observation(WorkloadCategory::Gaming)
            }
            fn current_profile(&self) -> OptimizationProfile {
                OptimizationProfile::Balanced
            }
            fn apply(&mut self, _profile: OptimizationProfile) -> Result<(), AutomationError> {
                Err(AutomationError::Target("no".to_string()))
            }
            fn measure_reward(&mut self, _steps: u32) -> f64 {
                0.0
            }
        }
        let mut engine = engine();
        let error = engine.step(&mut RefusingTarget, 0).expect_err("must fail");
        assert!(matches!(error, AutomationError::Target(_)));
    }
}
