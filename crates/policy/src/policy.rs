//! Bandit policies over an approved action set.
//!
//! Every policy always has `no_action` available, so "do nothing" is a
//! first-class choice. Policies never see unapproved actions: the caller
//! builds the action set from the safety-reviewed registry.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::context::Context;

/// Always-available action that changes nothing.
pub const NO_ACTION: &str = "no_action";

/// One action choice.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionChoice {
    /// Chosen action id.
    pub action: String,
    /// 0.0-1.0 confidence in the choice.
    pub confidence: f32,
    /// Raw score used for the choice.
    pub score: f64,
}

/// A contextual policy.
///
/// `select` must be cheap and `update` must learn from the observed reward.
pub trait Policy {
    /// Stable name for reports.
    fn name(&self) -> &str;

    /// Chooses an action for a context.
    fn select(&mut self, context: &Context, explore: bool) -> ActionChoice;

    /// Learns from the outcome of a previous choice.
    fn update(&mut self, context: &Context, action: &str, reward: f32);
}

/// Errors raised when constructing a policy.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PolicyError {
    /// No actions were supplied.
    #[error("action set must not be empty")]
    EmptyActionSet,
    /// `no_action` must always be selectable.
    #[error("action set must contain `no_action`")]
    MissingNoAction,
    /// The same action was supplied twice.
    #[error("duplicate action: {0}")]
    DuplicateAction(String),
    /// A context has a different dimension than the policy.
    #[error("context dimension {found} does not match policy dimension {expected}")]
    DimensionMismatch { expected: usize, found: usize },
    /// The action is not part of this policy's action set.
    #[error("unknown action: {0}")]
    UnknownAction(String),
    /// The linear system was not solvable (should not happen with a ridge).
    #[error("linear system is singular")]
    Singular,
    /// Hyperparameters are invalid.
    #[error("invalid hyperparameter: {0}")]
    InvalidHyperparameter(String),
}

/// Never optimizes: the baseline that proves an action earned its keep.
pub struct NoActionPolicy;

impl Policy for NoActionPolicy {
    fn name(&self) -> &str {
        "no_action"
    }

    fn select(&mut self, _context: &Context, _explore: bool) -> ActionChoice {
        ActionChoice {
            action: NO_ACTION.to_string(),
            confidence: 1.0,
            score: 0.0,
        }
    }

    fn update(&mut self, _context: &Context, _action: &str, _reward: f32) {}
}

/// Always picks the same action.
pub struct StaticPolicy {
    action: String,
}

impl StaticPolicy {
    /// Creates the policy.
    pub fn new(action: impl Into<String>) -> Self {
        Self {
            action: action.into(),
        }
    }
}

impl Policy for StaticPolicy {
    fn name(&self) -> &str {
        "static_profile"
    }

    fn select(&mut self, _context: &Context, _explore: bool) -> ActionChoice {
        ActionChoice {
            action: self.action.clone(),
            confidence: 1.0,
            score: 0.0,
        }
    }

    fn update(&mut self, _context: &Context, _action: &str, _reward: f32) {}
}

/// Deterministic heuristic: act only under high CPU pressure.
pub struct RuleBasedPolicy {
    threshold: f32,
    action: String,
}

impl RuleBasedPolicy {
    /// Creates the policy with a CPU threshold on the first context feature.
    pub fn new(threshold: f32, action: impl Into<String>) -> Self {
        Self {
            threshold,
            action: action.into(),
        }
    }
}

impl Policy for RuleBasedPolicy {
    fn name(&self) -> &str {
        "rule_based"
    }

    fn select(&mut self, context: &Context, _explore: bool) -> ActionChoice {
        let cpu = context.values().first().copied().unwrap_or(0.0);
        let action = if cpu > self.threshold {
            self.action.clone()
        } else {
            NO_ACTION.to_string()
        };
        ActionChoice {
            action,
            confidence: 0.5,
            score: f64::from(cpu),
        }
    }

    fn update(&mut self, _context: &Context, _action: &str, _reward: f32) {}
}

/// LinUCB: independent ridge regression per action with an optimism bonus.
///
/// `A_a = lambda * I + sum(x x^T)`, `b_a = sum(r x)`,
/// `UCB_a = theta_a^T x + alpha * sqrt(x^T A_a^-1 x)` with `theta_a = A_a^-1 b_a`.
///
/// The matrix solve is a small in-crate Cholesky decomposition (dimensions are
/// tens, not thousands); see [`solve_spd`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinUcbPolicy {
    alpha: f64,
    lambda: f64,
    dimension: usize,
    actions: Vec<String>,
    a: BTreeMap<String, Vec<Vec<f64>>>,
    b: BTreeMap<String, Vec<f64>>,
}

impl LinUcbPolicy {
    /// Creates a policy over `actions` (must include `no_action`).
    pub fn new(
        alpha: f64,
        lambda: f64,
        dimension: usize,
        actions: Vec<String>,
    ) -> Result<Self, PolicyError> {
        if actions.is_empty() {
            return Err(PolicyError::EmptyActionSet);
        }
        if !actions.iter().any(|action| action == NO_ACTION) {
            return Err(PolicyError::MissingNoAction);
        }
        let mut seen = std::collections::BTreeSet::new();
        for action in &actions {
            if !seen.insert(action.clone()) {
                return Err(PolicyError::DuplicateAction(action.clone()));
            }
        }
        if dimension == 0 {
            return Err(PolicyError::InvalidHyperparameter(
                "dimension must be positive".to_string(),
            ));
        }
        if !alpha.is_finite() || alpha < 0.0 {
            return Err(PolicyError::InvalidHyperparameter(
                "alpha must be finite and non-negative".to_string(),
            ));
        }
        if !lambda.is_finite() || lambda <= 0.0 {
            return Err(PolicyError::InvalidHyperparameter(
                "lambda must be finite and positive".to_string(),
            ));
        }

        let a = actions
            .iter()
            .map(|action| (action.clone(), identity(dimension, lambda)))
            .collect();
        let b = actions
            .iter()
            .map(|action| (action.clone(), vec![0.0; dimension]))
            .collect();

        Ok(Self {
            alpha,
            lambda,
            dimension,
            actions,
            a,
            b,
        })
    }

    /// Action set, in stable order.
    pub fn actions(&self) -> &[String] {
        &self.actions
    }

    /// Upper confidence bound for one action.
    fn upper_bound(&self, action: &str, x: &[f64]) -> Result<(f64, f64), PolicyError> {
        let a = self.a.get(action).ok_or(PolicyError::Singular)?;
        let b = self.b.get(action).ok_or(PolicyError::Singular)?;
        let theta = solve_spd(a, b).ok_or(PolicyError::Singular)?;
        let mean: f64 = theta.iter().zip(x).map(|(t, v)| t * v).sum();
        let z = solve_spd(a, x).ok_or(PolicyError::Singular)?;
        let variance: f64 = x.iter().zip(&z).map(|(xi, zi)| xi * zi).sum();
        Ok((mean, self.alpha * variance.max(0.0).sqrt()))
    }
}

impl Policy for LinUcbPolicy {
    fn name(&self) -> &str {
        "linucb"
    }

    fn select(&mut self, context: &Context, _explore: bool) -> ActionChoice {
        if context.dimension() != self.dimension {
            return ActionChoice {
                action: NO_ACTION.to_string(),
                confidence: 0.0,
                score: f64::NEG_INFINITY,
            };
        }
        let x: Vec<f64> = context
            .values()
            .iter()
            .map(|value| f64::from(*value))
            .collect();

        let mut scored: Vec<(String, f64)> = self
            .actions
            .iter()
            .filter_map(|action| {
                self.upper_bound(action, &x)
                    .ok()
                    .map(|(mean, bonus)| (action.clone(), mean + bonus))
            })
            .collect();
        if scored.is_empty() {
            return ActionChoice {
                action: NO_ACTION.to_string(),
                confidence: 0.0,
                score: f64::NEG_INFINITY,
            };
        }
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let max = scored[0].1;
        let exp_sum: f64 = scored.iter().map(|(_, score)| (score - max).exp()).sum();
        let confidence = if exp_sum > 0.0 { 1.0 / exp_sum } else { 0.0 };

        ActionChoice {
            action: scored[0].0.clone(),
            confidence: confidence as f32,
            score: max,
        }
    }

    fn update(&mut self, context: &Context, action: &str, reward: f32) {
        if context.dimension() != self.dimension || !reward.is_finite() {
            return;
        }
        let Some(a) = self.a.get_mut(action) else {
            return;
        };
        let Some(b) = self.b.get_mut(action) else {
            return;
        };
        let x: Vec<f64> = context
            .values()
            .iter()
            .map(|value| f64::from(*value))
            .collect();
        for row in 0..self.dimension {
            for col in 0..self.dimension {
                a[row][col] += x[row] * x[col];
            }
            b[row] += f64::from(reward) * x[row];
        }
    }
}

fn identity(dimension: usize, scale: f64) -> Vec<Vec<f64>> {
    (0..dimension)
        .map(|row| {
            (0..dimension)
                .map(|col| if row == col { scale } else { 0.0 })
                .collect()
        })
        .collect()
}

/// Solves `A x = b` for a symmetric positive-definite `A` via Cholesky.
///
/// Returns `None` when `A` is not positive definite (which the ridge term
/// prevents for real inputs).
pub fn solve_spd(a: &[Vec<f64>], b: &[f64]) -> Option<Vec<f64>> {
    let n = a.len();
    if n == 0 || b.len() != n || a.iter().any(|row| row.len() != n) {
        return None;
    }

    // Cholesky: A = L L^T
    let mut l = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in 0..=i {
            let mut sum = a[i][j];
            for k in 0..j {
                sum -= l[i][k] * l[j][k];
            }
            if i == j {
                if sum <= 0.0 || !sum.is_finite() {
                    return None;
                }
                l[i][j] = sum.sqrt();
            } else {
                l[i][j] = sum / l[j][j];
            }
        }
    }

    // Forward: L y = b
    let mut y = vec![0.0; n];
    for i in 0..n {
        let mut sum = b[i];
        for k in 0..i {
            sum -= l[i][k] * y[k];
        }
        y[i] = sum / l[i][i];
    }

    // Backward: L^T x = y
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        let mut sum = y[i];
        for k in (i + 1)..n {
            sum -= l[k][i] * x[k];
        }
        x[i] = sum / l[i][i];
    }
    Some(x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{OptimizationProfile, build_context};
    use aiso_telemetry::Snapshot;
    use aiso_workload::{WorkloadCategory, WorkloadFeatures};

    fn context(cpu: f32) -> Context {
        let features = WorkloadFeatures {
            cpu_usage: cpu,
            ..WorkloadFeatures::extract(&Snapshot::default())
        };
        build_context(
            &features,
            WorkloadCategory::Mixed,
            OptimizationProfile::Balanced,
            0.0,
        )
    }

    fn actions() -> Vec<String> {
        vec![NO_ACTION.to_string(), "self.sampling_interval".to_string()]
    }

    #[test]
    fn requires_no_action_and_unique_actions() {
        assert_eq!(
            LinUcbPolicy::new(1.0, 1.0, 2, vec![]).expect_err("empty"),
            PolicyError::EmptyActionSet
        );
        assert_eq!(
            LinUcbPolicy::new(1.0, 1.0, 2, vec!["x".to_string()]).expect_err("missing no_action"),
            PolicyError::MissingNoAction
        );
        assert_eq!(
            LinUcbPolicy::new(
                1.0,
                1.0,
                2,
                vec![NO_ACTION.to_string(), NO_ACTION.to_string()]
            )
            .expect_err("duplicate"),
            PolicyError::DuplicateAction(NO_ACTION.to_string())
        );
    }

    #[test]
    fn rejects_bad_hyperparameters() {
        assert!(LinUcbPolicy::new(-1.0, 1.0, 2, actions()).is_err());
        assert!(LinUcbPolicy::new(1.0, 0.0, 2, actions()).is_err());
        assert!(LinUcbPolicy::new(1.0, 1.0, 0, actions()).is_err());
    }

    #[test]
    fn selection_is_deterministic_and_returns_known_action() {
        let mut policy =
            LinUcbPolicy::new(0.5, 1.0, context(0.5).dimension(), actions()).expect("policy");
        let first = policy.select(&context(0.5), true);
        let second = policy.select(&context(0.5), true);
        assert_eq!(first, second);
        assert!(actions().contains(&first.action));
        assert!((0.0..=1.0).contains(&first.confidence));
    }

    #[test]
    fn update_moves_the_value_toward_a_rewarded_action() {
        let mut policy =
            LinUcbPolicy::new(0.0, 1.0, context(0.5).dimension(), actions()).expect("policy");
        let ctx = context(0.9);
        for _ in 0..20 {
            policy.update(&ctx, "self.sampling_interval", 1.0);
            policy.update(&ctx, NO_ACTION, -1.0);
        }
        let choice = policy.select(&ctx, false);
        assert_eq!(choice.action, "self.sampling_interval");
    }

    #[test]
    fn update_ignores_unknown_actions_and_bad_rewards() {
        let mut policy =
            LinUcbPolicy::new(0.5, 1.0, context(0.5).dimension(), actions()).expect("policy");
        policy.update(&context(0.5), "not_registered", 1.0);
        policy.update(&context(0.5), NO_ACTION, f32::NAN);
    }

    #[test]
    fn wrong_dimension_falls_back_to_no_action() {
        let mut policy = LinUcbPolicy::new(0.5, 1.0, 3, actions()).expect("policy");
        let choice = policy.select(&context(0.5), false);
        assert_eq!(choice.action, NO_ACTION);
        assert_eq!(choice.confidence, 0.0);
    }

    #[test]
    fn baseline_policies_are_stable() {
        let ctx = context(0.2);
        assert_eq!(NoActionPolicy.select(&ctx, true).action, NO_ACTION);
        assert_eq!(StaticPolicy::new("x").select(&ctx, true).action, "x");
        let mut rule = RuleBasedPolicy::new(0.5, "x");
        assert_eq!(rule.select(&context(0.2), true).action, NO_ACTION);
        assert_eq!(rule.select(&context(0.9), true).action, "x");
    }

    #[test]
    fn cholesky_solves_a_known_system() {
        // A = [[4, 1], [1, 3]], b = [1, 2]  =>  x = [1/11, 7/11]
        let a = vec![vec![4.0, 1.0], vec![1.0, 3.0]];
        let x = solve_spd(&a, &[1.0, 2.0]).expect("solve");
        assert!((x[0] - 1.0 / 11.0).abs() < 1e-12);
        assert!((x[1] - 7.0 / 11.0).abs() < 1e-12);
    }

    #[test]
    fn cholesky_rejects_non_spd_and_malformed_input() {
        assert_eq!(solve_spd(&[vec![0.0]], &[1.0]), None);
        assert_eq!(solve_spd(&[vec![-1.0]], &[1.0]), None);
        assert_eq!(solve_spd(&[], &[]), None);
        assert_eq!(solve_spd(&[vec![1.0, 0.0]], &[1.0]), None);
        assert_eq!(solve_spd(&[vec![1.0]], &[1.0, 2.0]), None);
    }
}
