//! Contextual bandit learning engine for AISO.
//!
//! Offline-first: policies learn in a deterministic simulator or from recorded
//! experience, are compared against three baselines, and are only promoted
//! after the measured comparison is not a regression. Nothing here touches the
//! operating system, and only actions approved by the safety controller can
//! enter an action set.

pub mod context;
pub mod experiment;
pub mod persistence;
pub mod policy;
pub mod reward;
pub mod simulation;

pub use context::{Context, ContextError, ContextSpec, OptimizationProfile, build_context};
pub use experiment::{
    ExperimentError, ExperimentReport, PolicyResult, RegressionVerdict, detect_regression,
    run_experiment,
};
pub use persistence::{
    PolicySnapshot, PolicyStoreError, activate_policy, active_policy, load_policy, policy_versions,
    save_policy,
};
pub use policy::{
    ActionChoice, LinUcbPolicy, NO_ACTION, NoActionPolicy, Policy, PolicyError, RuleBasedPolicy,
    StaticPolicy, solve_spd,
};
pub use reward::{RewardError, RewardSignals, RewardWeights, compute as compute_reward};
pub use simulation::{Environment, Evaluation, ExperimentConfig, SplitMix64, evaluate_policy};
