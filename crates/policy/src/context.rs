//! Context features for the AISO bandit.
//!
//! A context is a fixed-order, normalized numeric vector. The order is part of
//! the policy's identity: a policy trained on one schema must never be applied
//! to another, so [`ContextSpec::version`] is stored with every policy.
//!
//! Layout (version 1), 22 values:
//!  - 8 workload features (see `aiso_workload::WorkloadFeatures`)
//!  - 10 one-hot workload categories (`WorkloadCategory::ALL`)
//!  - 3 one-hot optimization profiles
//!  - 1 recent normalized reward

use aiso_workload::{WorkloadCategory, WorkloadFeatures};

/// Optimizer profile the machine is currently running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptimizationProfile {
    /// Few, low-risk changes.
    Conservative,
    /// Default mix.
    Balanced,
    /// More aggressive tuning.
    Aggressive,
}

impl OptimizationProfile {
    /// All profiles in one-hot order.
    pub const ALL: [Self; 3] = [Self::Conservative, Self::Balanced, Self::Aggressive];

    /// Stable label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Conservative => "conservative",
            Self::Balanced => "balanced",
            Self::Aggressive => "aggressive",
        }
    }

    /// Index in [`OptimizationProfile::ALL`].
    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|profile| *profile == self)
            .unwrap_or(0)
    }
}

/// Schema of a context vector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextSpec {
    /// Incremented whenever the layout changes.
    pub version: u32,
    /// Human-readable feature names, in order.
    pub feature_names: Vec<String>,
}

impl Default for ContextSpec {
    fn default() -> Self {
        let mut feature_names: Vec<String> = aiso_workload::FEATURE_NAMES
            .iter()
            .map(|name| name.to_string())
            .collect();
        feature_names.extend(
            WorkloadCategory::ALL
                .iter()
                .map(|category| format!("workload_{}", category.as_str())),
        );
        feature_names.extend(
            OptimizationProfile::ALL
                .iter()
                .map(|profile| format!("profile_{}", profile.as_str())),
        );
        feature_names.push("recent_reward".to_string());
        Self {
            version: 1,
            feature_names,
        }
    }
}

impl ContextSpec {
    /// Expected vector length.
    pub fn dimension(&self) -> usize {
        self.feature_names.len()
    }
}

/// One normalized context vector.
#[derive(Debug, Clone, PartialEq)]
pub struct Context {
    values: Vec<f32>,
}

impl Context {
    /// Builds a context, rejecting non-finite values.
    pub fn new(values: Vec<f32>) -> Result<Self, ContextError> {
        if values.is_empty() {
            return Err(ContextError::Empty);
        }
        if values.iter().any(|value| !value.is_finite()) {
            return Err(ContextError::NonFinite);
        }
        Ok(Self { values })
    }

    /// Values in schema order.
    pub fn values(&self) -> &[f32] {
        &self.values
    }

    /// Vector length.
    pub fn dimension(&self) -> usize {
        self.values.len()
    }
}

/// Errors raised by the context model.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ContextError {
    /// No features were supplied.
    #[error("context must have at least one feature")]
    Empty,
    /// A feature is NaN or infinite.
    #[error("context contains a non-finite feature")]
    NonFinite,
}

/// Builds the version-1 context from an observation.
///
/// `recent_reward` is normalized to `[-1, 1]` and then shifted to `[0, 1]`
/// so every feature lives on the same scale.
pub fn build_context(
    features: &WorkloadFeatures,
    category: WorkloadCategory,
    profile: OptimizationProfile,
    recent_reward: f32,
) -> Context {
    let mut values = Vec::with_capacity(ContextSpec::default().dimension());

    values.extend(
        aiso_workload::FEATURE_NAMES
            .iter()
            .map(|name| features.get(name).unwrap_or(0.0).clamp(0.0, 1.0)),
    );

    values.extend(
        WorkloadCategory::ALL
            .iter()
            .map(|candidate| if *candidate == category { 1.0 } else { 0.0 }),
    );

    values.extend(
        OptimizationProfile::ALL
            .iter()
            .map(|candidate| if *candidate == profile { 1.0 } else { 0.0 }),
    );

    let normalized_reward = if recent_reward.is_finite() {
        (recent_reward.clamp(-1.0, 1.0) + 1.0) / 2.0
    } else {
        0.5
    };
    values.push(normalized_reward);

    Context { values }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aiso_telemetry::Snapshot;

    #[test]
    fn spec_matches_builder_length() {
        let spec = ContextSpec::default();
        let context = build_context(
            &WorkloadFeatures::extract(&Snapshot::default()),
            WorkloadCategory::Idle,
            OptimizationProfile::Balanced,
            0.0,
        );
        assert_eq!(spec.dimension(), context.dimension());
        assert_eq!(spec.version, 1);
    }

    #[test]
    fn one_hot_blocks_have_exactly_one_active_value() {
        let context = build_context(
            &WorkloadFeatures::extract(&Snapshot::default()),
            WorkloadCategory::Gaming,
            OptimizationProfile::Aggressive,
            -1.0,
        );
        let values = context.values();
        let categories = &values[8..18];
        let profiles = &values[18..21];
        assert_eq!(categories.iter().filter(|value| **value == 1.0).count(), 1);
        assert_eq!(profiles.iter().filter(|value| **value == 1.0).count(), 1);
        assert_eq!(values[21], 0.0, "reward -1 maps to 0");
        assert_eq!(
            categories[WorkloadCategory::ALL
                .iter()
                .position(|c| *c == WorkloadCategory::Gaming)
                .unwrap()],
            1.0
        );
    }

    #[test]
    fn reward_is_normalized_to_unit_interval() {
        let features = WorkloadFeatures::extract(&Snapshot::default());
        let mid = build_context(
            &features,
            WorkloadCategory::Mixed,
            OptimizationProfile::Balanced,
            0.0,
        );
        let low = build_context(
            &features,
            WorkloadCategory::Mixed,
            OptimizationProfile::Balanced,
            -5.0,
        );
        let high = build_context(
            &features,
            WorkloadCategory::Mixed,
            OptimizationProfile::Balanced,
            5.0,
        );
        assert_eq!(mid.values()[21], 0.5);
        assert_eq!(low.values()[21], 0.0);
        assert_eq!(high.values()[21], 1.0);
    }

    #[test]
    fn rejects_empty_and_non_finite() {
        assert_eq!(
            Context::new(vec![]).expect_err("empty"),
            ContextError::Empty
        );
        assert_eq!(
            Context::new(vec![1.0, f32::NAN]).expect_err("nan"),
            ContextError::NonFinite
        );
        assert!(Context::new(vec![0.0, 1.0]).is_ok());
    }

    #[test]
    fn profile_labels_and_indexes_are_consistent() {
        for profile in OptimizationProfile::ALL {
            assert_eq!(OptimizationProfile::ALL[profile.index()], profile);
        }
    }
}
