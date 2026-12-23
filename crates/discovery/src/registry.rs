//! Strategy lifecycle: experimental -> validated -> active, or rejected.
//!
//! Every state change is appended to an auditable history. Promotion is
//! evidence-gated and needs explicit user approval; nothing is promoted
//! automatically. A promoted strategy still has to pass the safety controller
//! when it is actually executed.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::template::CandidateStrategy;

/// Lifecycle state of a candidate strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrategyState {
    /// Generated, not yet validated.
    Experimental,
    /// Evidence meets the promotion criteria.
    Validated,
    /// Currently selected strategy (at most one).
    Active,
    /// Explicitly discarded, with a reason.
    Rejected,
}

impl StrategyState {
    /// Stable label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Experimental => "experimental",
            Self::Validated => "validated",
            Self::Active => "active",
            Self::Rejected => "rejected",
        }
    }
}

/// Measured result of one offline experiment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    /// Unique experiment identifier.
    pub experiment_id: String,
    /// Mean reward across seeds.
    pub mean_reward: f64,
    /// Standard deviation across seeds.
    pub std_dev: f64,
    /// Independent seeds.
    pub seeds: u64,
    /// Evaluation steps per seed.
    pub steps: u32,
    /// When the experiment was recorded.
    pub recorded_at_ms: i64,
}

/// Requirements for moving from experimental to validated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromotionCriteria {
    /// Minimum independent seeds.
    pub min_seeds: u64,
    /// Minimum evaluation steps per seed.
    pub min_steps: u32,
    /// Required improvement over the no-action baseline.
    pub min_margin_over_baseline: f64,
}

impl Default for PromotionCriteria {
    fn default() -> Self {
        Self {
            min_seeds: 3,
            min_steps: 100,
            min_margin_over_baseline: 0.0,
        }
    }
}

/// Result of a validation attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationOutcome {
    /// The strategy moved to `validated`.
    Validated,
    /// It stays experimental; each entry explains what is missing.
    NotValidated(Vec<String>),
}

/// One audited state change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    /// Strategy concerned.
    pub candidate_id: String,
    /// When it happened.
    pub at_ms: i64,
    /// Previous state (`None` at registration).
    pub from: Option<StrategyState>,
    /// New state.
    pub to: StrategyState,
    /// Why.
    pub reason: String,
}

/// Everything known about one strategy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrategyRecord {
    /// The bounded strategy itself.
    pub candidate: CandidateStrategy,
    /// Current lifecycle state.
    pub state: StrategyState,
    /// All recorded experiments.
    pub evidence: Vec<Evidence>,
    /// Why it was rejected, if it was.
    pub rejection_reason: Option<String>,
    /// Last change.
    pub updated_at_ms: i64,
}

impl StrategyRecord {
    /// The strongest evidence recorded so far.
    pub fn best_evidence(&self) -> Option<&Evidence> {
        self.evidence
            .iter()
            .max_by(|a, b| a.mean_reward.total_cmp(&b.mean_reward))
    }
}

/// In-memory registry with a complete transition history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct DiscoveryRegistry {
    records: BTreeMap<String, StrategyRecord>,
    history: Vec<Transition>,
}

/// Errors raised by the registry.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DiscoveryError {
    /// The same candidate id was registered twice.
    #[error("strategy already registered: {0}")]
    DuplicateStrategy(String),
    /// Unknown candidate id.
    #[error("unknown strategy: {0}")]
    UnknownStrategy(String),
    /// The requested state change is not part of the lifecycle.
    #[error("invalid transition for {id}: {from} -> {to}")]
    InvalidTransition {
        /// Strategy id.
        id: String,
        /// Current state.
        from: &'static str,
        /// Requested state.
        to: &'static str,
    },
    /// Promotion was attempted without explicit human approval.
    #[error("promotion needs explicit user approval")]
    ApprovalRequired,
    /// Rollback was requested with no active strategy.
    #[error("no active strategy to roll back")]
    NothingActive,
}

impl DiscoveryRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// All records in id order.
    pub fn records(&self) -> impl Iterator<Item = &StrategyRecord> {
        self.records.values()
    }

    /// Looks up one record.
    pub fn record(&self, candidate_id: &str) -> Option<&StrategyRecord> {
        self.records.get(candidate_id)
    }

    /// Current state of a candidate.
    pub fn state(&self, candidate_id: &str) -> Option<StrategyState> {
        self.records.get(candidate_id).map(|record| record.state)
    }

    /// Full transition history, oldest first.
    pub fn history(&self) -> &[Transition] {
        &self.history
    }

    /// Records in a given state.
    pub fn by_state(&self, state: StrategyState) -> Vec<&StrategyRecord> {
        self.records
            .values()
            .filter(|record| record.state == state)
            .collect()
    }

    /// The single active strategy, if any.
    pub fn active(&self) -> Option<&StrategyRecord> {
        self.records
            .values()
            .find(|record| record.state == StrategyState::Active)
    }

    /// Registers a candidate as experimental.
    pub fn register(
        &mut self,
        candidate: CandidateStrategy,
        at_ms: i64,
    ) -> Result<(), DiscoveryError> {
        if self.records.contains_key(&candidate.id) {
            return Err(DiscoveryError::DuplicateStrategy(candidate.id));
        }
        let id = candidate.id.clone();
        self.records.insert(
            id.clone(),
            StrategyRecord {
                candidate,
                state: StrategyState::Experimental,
                evidence: Vec::new(),
                rejection_reason: None,
                updated_at_ms: at_ms,
            },
        );
        self.history.push(Transition {
            candidate_id: id,
            at_ms,
            from: None,
            to: StrategyState::Experimental,
            reason: "candidate generated from an approved template".to_string(),
        });
        Ok(())
    }

    /// Attaches experiment evidence. Only experimental or validated
    /// strategies can receive evidence.
    pub fn record_evidence(
        &mut self,
        candidate_id: &str,
        evidence: Evidence,
        at_ms: i64,
    ) -> Result<(), DiscoveryError> {
        let record = self
            .records
            .get_mut(candidate_id)
            .ok_or_else(|| DiscoveryError::UnknownStrategy(candidate_id.to_string()))?;
        if !matches!(
            record.state,
            StrategyState::Experimental | StrategyState::Validated
        ) {
            return Err(DiscoveryError::InvalidTransition {
                id: candidate_id.to_string(),
                from: record.state.as_str(),
                to: "evidence",
            });
        }
        record.evidence.push(evidence);
        record.updated_at_ms = at_ms;
        Ok(())
    }

    /// Checks the best evidence against `criteria` and validates on success.
    pub fn validate(
        &mut self,
        candidate_id: &str,
        criteria: &PromotionCriteria,
        baseline_reward: f64,
        at_ms: i64,
    ) -> Result<ValidationOutcome, DiscoveryError> {
        let (state, best) = {
            let record = self
                .records
                .get(candidate_id)
                .ok_or_else(|| DiscoveryError::UnknownStrategy(candidate_id.to_string()))?;
            (record.state, record.best_evidence().cloned())
        };
        if !matches!(
            state,
            StrategyState::Experimental | StrategyState::Validated
        ) {
            return Err(DiscoveryError::InvalidTransition {
                id: candidate_id.to_string(),
                from: state.as_str(),
                to: StrategyState::Validated.as_str(),
            });
        }

        let Some(evidence) = best else {
            return Ok(ValidationOutcome::NotValidated(vec![
                "no evidence recorded".to_string(),
            ]));
        };

        let mut problems = Vec::new();
        if evidence.seeds < criteria.min_seeds {
            problems.push(format!(
                "only {} seeds, need {}",
                evidence.seeds, criteria.min_seeds
            ));
        }
        if evidence.steps < criteria.min_steps {
            problems.push(format!(
                "only {} steps, need {}",
                evidence.steps, criteria.min_steps
            ));
        }
        let margin = evidence.mean_reward - baseline_reward;
        if margin < criteria.min_margin_over_baseline {
            problems.push(format!(
                "margin {margin:.4} below required {:.4}",
                criteria.min_margin_over_baseline
            ));
        }

        if !problems.is_empty() {
            return Ok(ValidationOutcome::NotValidated(problems));
        }

        self.transition(
            candidate_id,
            StrategyState::Validated,
            at_ms,
            format!(
                "evidence meets criteria (mean {:.4}, baseline {baseline_reward:.4})",
                evidence.mean_reward
            ),
        )?;
        Ok(ValidationOutcome::Validated)
    }

    /// Promotes a validated strategy to active with explicit user approval.
    ///
    /// Any previously active strategy returns to `validated`; at most one
    /// strategy is active at a time.
    pub fn promote(
        &mut self,
        candidate_id: &str,
        user_approved: bool,
        at_ms: i64,
    ) -> Result<(), DiscoveryError> {
        if !user_approved {
            return Err(DiscoveryError::ApprovalRequired);
        }
        let state = self
            .state(candidate_id)
            .ok_or_else(|| DiscoveryError::UnknownStrategy(candidate_id.to_string()))?;
        if state != StrategyState::Validated {
            return Err(DiscoveryError::InvalidTransition {
                id: candidate_id.to_string(),
                from: state.as_str(),
                to: StrategyState::Active.as_str(),
            });
        }

        if let Some(active_id) = self.active().map(|record| record.candidate.id.clone()) {
            self.transition(
                &active_id,
                StrategyState::Validated,
                at_ms,
                format!("superseded by {candidate_id}"),
            )?;
        }
        self.transition(
            candidate_id,
            StrategyState::Active,
            at_ms,
            "validated strategy promoted with user approval",
        )
    }

    /// Rejects a strategy with a reason. Active strategies must be rolled
    /// back first.
    pub fn reject(
        &mut self,
        candidate_id: &str,
        reason: impl Into<String>,
        at_ms: i64,
    ) -> Result<(), DiscoveryError> {
        let state = self
            .state(candidate_id)
            .ok_or_else(|| DiscoveryError::UnknownStrategy(candidate_id.to_string()))?;
        if matches!(state, StrategyState::Active | StrategyState::Rejected) {
            return Err(DiscoveryError::InvalidTransition {
                id: candidate_id.to_string(),
                from: state.as_str(),
                to: StrategyState::Rejected.as_str(),
            });
        }
        let reason = reason.into();
        if let Some(record) = self.records.get_mut(candidate_id) {
            record.rejection_reason = Some(reason.clone());
        }
        self.transition(candidate_id, StrategyState::Rejected, at_ms, reason)
    }

    /// Deactivates the active strategy, returning it to `validated`.
    pub fn rollback(&mut self, at_ms: i64) -> Result<String, DiscoveryError> {
        let active_id = self
            .active()
            .map(|record| record.candidate.id.clone())
            .ok_or(DiscoveryError::NothingActive)?;
        self.transition(
            &active_id,
            StrategyState::Validated,
            at_ms,
            "active strategy rolled back",
        )?;
        Ok(active_id)
    }

    /// Strategies ordered by their best measured reward, best first.
    pub fn ranked(&self) -> Vec<&StrategyRecord> {
        let mut records: Vec<&StrategyRecord> = self.records.values().collect();
        records.sort_by(|a, b| {
            let score = |record: &StrategyRecord| {
                record
                    .best_evidence()
                    .map(|evidence| evidence.mean_reward)
                    .unwrap_or(f64::NEG_INFINITY)
            };
            score(b)
                .total_cmp(&score(a))
                .then_with(|| a.candidate.id.cmp(&b.candidate.id))
        });
        records
    }

    fn transition(
        &mut self,
        candidate_id: &str,
        to: StrategyState,
        at_ms: i64,
        reason: impl Into<String>,
    ) -> Result<(), DiscoveryError> {
        let from = {
            let record = self
                .records
                .get_mut(candidate_id)
                .ok_or_else(|| DiscoveryError::UnknownStrategy(candidate_id.to_string()))?;
            let from = record.state;
            record.state = to;
            record.updated_at_ms = at_ms;
            from
        };
        self.history.push(Transition {
            candidate_id: candidate_id.to_string(),
            at_ms,
            from: Some(from),
            to,
            reason: reason.into(),
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::CandidateStrategy;
    use serde_json::json;

    fn candidate(id: &str) -> CandidateStrategy {
        CandidateStrategy {
            id: id.to_string(),
            template_id: "sampling".to_string(),
            action_id: "self.sampling_interval".to_string(),
            params: json!({ "seconds": 10 }),
        }
    }

    fn evidence(reward: f64, seeds: u64) -> Evidence {
        Evidence {
            experiment_id: format!("exp-{reward}"),
            mean_reward: reward,
            std_dev: 0.01,
            seeds,
            steps: 200,
            recorded_at_ms: 1,
        }
    }

    fn registry_with(id: &str) -> DiscoveryRegistry {
        let mut registry = DiscoveryRegistry::new();
        registry.register(candidate(id), 0).expect("register");
        registry
    }

    #[test]
    fn register_starts_experimental_and_duplicates_fail() {
        let mut registry = registry_with("a");
        assert_eq!(registry.state("a"), Some(StrategyState::Experimental));
        assert_eq!(
            registry.register(candidate("a"), 1).expect_err("duplicate"),
            DiscoveryError::DuplicateStrategy("a".to_string())
        );
        assert_eq!(registry.history().len(), 1);
        assert_eq!(registry.history()[0].from, None);
    }

    #[test]
    fn validation_requires_evidence() {
        let mut registry = registry_with("a");
        let outcome = registry
            .validate("a", &PromotionCriteria::default(), 0.0, 1)
            .expect("validate");
        assert!(matches!(outcome, ValidationOutcome::NotValidated(_)));
        assert_eq!(registry.state("a"), Some(StrategyState::Experimental));
    }

    #[test]
    fn validation_requires_enough_seeds_and_baseline_margin() {
        let mut registry = registry_with("a");
        registry
            .record_evidence("a", evidence(0.1, 1), 1)
            .expect("evidence");
        let outcome = registry
            .validate("a", &PromotionCriteria::default(), 0.5, 2)
            .expect("validate");
        let ValidationOutcome::NotValidated(problems) = outcome else {
            panic!("must not validate");
        };
        assert_eq!(problems.len(), 2, "{problems:?}");
    }

    #[test]
    fn passing_validation_moves_to_validated() {
        let mut registry = registry_with("a");
        registry
            .record_evidence("a", evidence(0.5, 5), 1)
            .expect("evidence");
        let outcome = registry
            .validate("a", &PromotionCriteria::default(), 0.1, 2)
            .expect("validate");
        assert_eq!(outcome, ValidationOutcome::Validated);
        assert_eq!(registry.state("a"), Some(StrategyState::Validated));
    }

    #[test]
    fn promotion_needs_approval_and_validation() {
        let mut registry = registry_with("a");
        assert_eq!(
            registry.promote("a", true, 1).expect_err("not validated"),
            DiscoveryError::InvalidTransition {
                id: "a".to_string(),
                from: "experimental",
                to: "active",
            }
        );

        registry
            .record_evidence("a", evidence(0.5, 5), 1)
            .expect("evidence");
        registry
            .validate("a", &PromotionCriteria::default(), 0.0, 2)
            .expect("validate");

        assert_eq!(
            registry.promote("a", false, 3).expect_err("no approval"),
            DiscoveryError::ApprovalRequired
        );
        registry.promote("a", true, 4).expect("promote");
        assert_eq!(registry.state("a"), Some(StrategyState::Active));
        assert!(registry.active().is_some());
    }

    #[test]
    fn only_one_strategy_is_active() {
        let mut registry = DiscoveryRegistry::new();
        for id in ["a", "b"] {
            registry.register(candidate(id), 0).expect("register");
            registry
                .record_evidence(id, evidence(0.5, 5), 1)
                .expect("evidence");
            registry
                .validate(id, &PromotionCriteria::default(), 0.0, 2)
                .expect("validate");
        }
        registry.promote("a", true, 3).expect("promote a");
        registry.promote("b", true, 4).expect("promote b");

        assert_eq!(registry.state("a"), Some(StrategyState::Validated));
        assert_eq!(registry.state("b"), Some(StrategyState::Active));
    }

    #[test]
    fn reject_records_reason_and_history() {
        let mut registry = registry_with("a");
        registry
            .reject("a", "no measurable benefit", 5)
            .expect("reject");
        let record = registry.record("a").expect("record");
        assert_eq!(record.state, StrategyState::Rejected);
        assert_eq!(
            record.rejection_reason.as_deref(),
            Some("no measurable benefit")
        );
        assert_eq!(
            registry.history().last().expect("last").to,
            StrategyState::Rejected
        );
        assert_eq!(
            registry
                .reject("a", "again", 6)
                .expect_err("already rejected"),
            DiscoveryError::InvalidTransition {
                id: "a".to_string(),
                from: "rejected",
                to: "rejected",
            }
        );
    }

    #[test]
    fn active_strategies_cannot_be_rejected_directly() {
        let mut registry = registry_with("a");
        registry
            .record_evidence("a", evidence(0.5, 5), 1)
            .expect("evidence");
        registry
            .validate("a", &PromotionCriteria::default(), 0.0, 2)
            .expect("validate");
        registry.promote("a", true, 3).expect("promote");

        assert!(matches!(
            registry.reject("a", "changed my mind", 4),
            Err(DiscoveryError::InvalidTransition { .. })
        ));
        assert_eq!(registry.rollback(5).expect("rollback"), "a");
        assert_eq!(registry.state("a"), Some(StrategyState::Validated));
    }

    #[test]
    fn rollback_without_active_is_an_error() {
        let mut registry = DiscoveryRegistry::new();
        assert_eq!(
            registry.rollback(1).expect_err("nothing active"),
            DiscoveryError::NothingActive
        );
    }

    #[test]
    fn ranking_uses_best_evidence() {
        let mut registry = DiscoveryRegistry::new();
        for (id, reward) in [("a", 0.1), ("b", 0.9), ("c", -0.2)] {
            registry.register(candidate(id), 0).expect("register");
            registry
                .record_evidence(id, evidence(reward, 5), 1)
                .expect("evidence");
        }
        let ranked: Vec<&str> = registry
            .ranked()
            .iter()
            .map(|record| record.candidate.id.as_str())
            .collect();
        assert_eq!(ranked, vec!["b", "a", "c"]);
    }

    #[test]
    fn unknown_strategy_is_reported() {
        let mut registry = DiscoveryRegistry::new();
        assert_eq!(
            registry
                .validate("nope", &PromotionCriteria::default(), 0.0, 1)
                .expect_err("unknown"),
            DiscoveryError::UnknownStrategy("nope".to_string())
        );
        assert_eq!(registry.state("nope"), None);
    }
}
