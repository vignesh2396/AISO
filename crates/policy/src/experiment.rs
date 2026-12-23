//! Policy comparison experiment: learned policy vs. three baselines.
//!
//! Runs entirely in the deterministic simulator. Numbers from here are
//! **simulated**, never real-hardware results.

use serde::{Deserialize, Serialize};

use crate::context::ContextSpec;
use crate::policy::{LinUcbPolicy, NO_ACTION, NoActionPolicy, RuleBasedPolicy, StaticPolicy};
use crate::simulation::{Evaluation, ExperimentConfig, evaluate_policy};

/// One policy's measured result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PolicyResult {
    /// Policy name.
    pub policy: String,
    /// Aggregate evaluation.
    pub evaluation: Evaluation,
}

/// Outcome of comparing the learned policy against the best baseline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegressionVerdict {
    /// The learned policy is better by more than the tolerance.
    Improved {
        /// Learned mean reward.
        learned: f64,
        /// Best baseline mean reward.
        baseline: f64,
    },
    /// Within tolerance: no evidence of improvement or regression.
    NoChange {
        /// Learned mean reward.
        learned: f64,
        /// Best baseline mean reward.
        baseline: f64,
    },
    /// The learned policy is worse by more than the tolerance.
    Regressed {
        /// Learned mean reward.
        learned: f64,
        /// Best baseline mean reward.
        baseline: f64,
    },
}

impl RegressionVerdict {
    /// Whether the policy must not be promoted.
    pub fn is_regression(&self) -> bool {
        matches!(self, Self::Regressed { .. })
    }

    /// One-line explanation.
    pub fn summary(&self) -> String {
        match self {
            Self::Improved { learned, baseline } => {
                format!("improved: learned {learned:.4} vs best baseline {baseline:.4}")
            }
            Self::NoChange { learned, baseline } => {
                format!("no measured change: learned {learned:.4} vs best baseline {baseline:.4}")
            }
            Self::Regressed { learned, baseline } => {
                format!("regressed: learned {learned:.4} vs best baseline {baseline:.4}")
            }
        }
    }
}

/// Classifies the learned-vs-baseline difference.
pub fn detect_regression(learned: f64, baseline: f64, tolerance: f64) -> RegressionVerdict {
    let tolerance = tolerance.abs();
    if learned > baseline + tolerance {
        RegressionVerdict::Improved { learned, baseline }
    } else if learned < baseline - tolerance {
        RegressionVerdict::Regressed { learned, baseline }
    } else {
        RegressionVerdict::NoChange { learned, baseline }
    }
}

/// Full, reproducible experiment report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExperimentReport {
    /// Knobs used.
    pub config: ExperimentConfig,
    /// Approved action set.
    pub actions: Vec<String>,
    /// Every policy's result, baselines first.
    pub results: Vec<PolicyResult>,
    /// The learned (LinUCB) result.
    pub learned: PolicyResult,
    /// Best of the three baselines.
    pub best_baseline: PolicyResult,
    /// Promotion verdict.
    pub verdict: RegressionVerdict,
}

impl ExperimentReport {
    /// Looks up a policy result by name.
    pub fn result(&self, policy: &str) -> Option<&PolicyResult> {
        self.results.iter().find(|result| result.policy == policy)
    }
}

/// Errors raised while running an experiment.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ExperimentError {
    /// Baselines need at least one actionable (non-`no_action`) choice.
    #[error("experiment needs at least one actionable optimization next to `no_action`")]
    NotEnoughActions,
    /// The policy configuration was internally inconsistent.
    #[error("internal policy error: {0}")]
    Policy(String),
}

/// Runs all four policies on the same seeds and compares them.
pub fn run_experiment(
    actions: &[String],
    config: &ExperimentConfig,
) -> Result<ExperimentReport, ExperimentError> {
    let primary = actions
        .iter()
        .find(|action| action.as_str() != NO_ACTION)
        .cloned()
        .ok_or(ExperimentError::NotEnoughActions)?;
    let dimension = ContextSpec::default().dimension();

    let results = vec![
        PolicyResult {
            policy: "no_action".to_string(),
            evaluation: evaluate_policy(|| NoActionPolicy, actions, config),
        },
        PolicyResult {
            policy: "static_profile".to_string(),
            evaluation: evaluate_policy(|| StaticPolicy::new(primary.clone()), actions, config),
        },
        PolicyResult {
            policy: "rule_based".to_string(),
            evaluation: evaluate_policy(
                || RuleBasedPolicy::new(0.6, primary.clone()),
                actions,
                config,
            ),
        },
        PolicyResult {
            policy: "linucb".to_string(),
            evaluation: evaluate_policy(
                || {
                    LinUcbPolicy::new(0.5, 1.0, dimension, actions.to_vec())
                        .map_err(|err| ExperimentError::Policy(err.to_string()))
                        .expect("validated policy configuration")
                },
                actions,
                config,
            ),
        },
    ];

    let learned = results
        .last()
        .cloned()
        .ok_or(ExperimentError::NotEnoughActions)?;
    let best_baseline = results[..results.len() - 1]
        .iter()
        .cloned()
        .max_by(|a, b| {
            a.evaluation
                .mean_reward
                .total_cmp(&b.evaluation.mean_reward)
        })
        .ok_or(ExperimentError::NotEnoughActions)?;
    let verdict = detect_regression(
        learned.evaluation.mean_reward,
        best_baseline.evaluation.mean_reward,
        config.tolerance,
    );

    Ok(ExperimentReport {
        config: config.clone(),
        actions: actions.to_vec(),
        results,
        learned,
        best_baseline,
        verdict,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actions() -> Vec<String> {
        vec![
            NO_ACTION.to_string(),
            "self.sampling_interval".to_string(),
            "power.plan.switch".to_string(),
        ]
    }

    fn fast_config() -> ExperimentConfig {
        ExperimentConfig {
            seeds: 3,
            train_steps: 200,
            eval_steps: 100,
            noise: 0.05,
            tolerance: 0.02,
        }
    }

    #[test]
    fn detects_each_verdict() {
        assert!(matches!(
            detect_regression(0.5, 0.4, 0.02),
            RegressionVerdict::Improved { .. }
        ));
        assert!(matches!(
            detect_regression(0.41, 0.4, 0.02),
            RegressionVerdict::NoChange { .. }
        ));
        assert!(matches!(
            detect_regression(0.3, 0.4, 0.02),
            RegressionVerdict::Regressed { .. }
        ));
        assert!(detect_regression(0.3, 0.4, 0.02).is_regression());
    }

    #[test]
    fn experiment_is_reproducible() {
        let first = run_experiment(&actions(), &fast_config()).expect("experiment");
        let second = run_experiment(&actions(), &fast_config()).expect("experiment");
        assert_eq!(first, second);
    }

    #[test]
    fn experiment_has_all_policies_and_a_consistent_verdict() {
        let report = run_experiment(&actions(), &fast_config()).expect("experiment");
        for name in ["no_action", "static_profile", "rule_based", "linucb"] {
            assert!(report.result(name).is_some(), "missing {name}");
        }
        assert_eq!(report.learned.policy, "linucb");
        assert!(!report.best_baseline.policy.is_empty());
        let expected = detect_regression(
            report.learned.evaluation.mean_reward,
            report.best_baseline.evaluation.mean_reward,
            report.config.tolerance,
        );
        assert_eq!(report.verdict, expected);
    }

    #[test]
    fn requires_an_actionable_choice() {
        let only_no_action = vec![NO_ACTION.to_string()];
        assert_eq!(
            run_experiment(&only_no_action, &fast_config()).expect_err("no action"),
            ExperimentError::NotEnoughActions
        );
    }
}
