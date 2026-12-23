//! Configurable reward model.
//!
//! The weights are **not** universal constants: they encode user preferences
//! and hardware context and are stored with the policy. Every signal is
//! normalized to a comparable scale before weighting.
//!
//! `reward = w_resp * responsiveness
//!         + w_perf * performance
//!         + w_energy * energy
//!         - w_thermal * thermal_penalty
//!         - w_instability * instability
//!         - w_overhead * overhead`

use serde::{Deserialize, Serialize};

/// Relative importance of each outcome component.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RewardWeights {
    /// How much faster the machine feels to the user.
    pub responsiveness: f32,
    /// Measured workload completion improvement.
    pub workload_performance: f32,
    /// Energy saved per unit of work.
    pub energy_efficiency: f32,
    /// Penalty for running hotter than baseline.
    pub thermal_penalty: f32,
    /// Penalty for crashes, hangs or failed actions.
    pub instability_penalty: f32,
    /// Penalty for the optimizer's own cost.
    pub overhead_penalty: f32,
}

impl Default for RewardWeights {
    /// Balanced defaults for a general-purpose machine. Users and hardware
    /// profiles override these.
    fn default() -> Self {
        Self {
            responsiveness: 0.35,
            workload_performance: 0.30,
            energy_efficiency: 0.15,
            thermal_penalty: 0.10,
            instability_penalty: 0.08,
            overhead_penalty: 0.02,
        }
    }
}

impl RewardWeights {
    /// Validates that all weights are finite and non-negative.
    pub fn validate(&self) -> Result<(), RewardError> {
        let weights = [
            self.responsiveness,
            self.workload_performance,
            self.energy_efficiency,
            self.thermal_penalty,
            self.instability_penalty,
            self.overhead_penalty,
        ];
        if weights
            .iter()
            .any(|weight| !weight.is_finite() || *weight < 0.0)
        {
            return Err(RewardError::InvalidWeights);
        }
        if weights.iter().all(|weight| *weight == 0.0) {
            return Err(RewardError::ZeroWeights);
        }
        Ok(())
    }

    /// Sum of the (non-penalty) weights, for the weighted mean.
    pub fn total(&self) -> f32 {
        self.responsiveness
            + self.workload_performance
            + self.energy_efficiency
            + self.thermal_penalty
            + self.instability_penalty
            + self.overhead_penalty
    }
}

/// Measured signals for one episode, each already normalized.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct RewardSignals {
    /// Responsiveness improvement, `-1..=1`.
    pub responsiveness: f32,
    /// Workload performance improvement, `-1..=1`.
    pub workload_performance: f32,
    /// Energy efficiency improvement, `-1..=1`.
    pub energy_efficiency: f32,
    /// Temperature increase in degrees Celsius (0 or negative is good).
    pub thermal_delta_c: f32,
    /// Instability in `0..=1` (crashes, failed verification, throttling).
    pub instability: f32,
    /// Optimizer overhead in `0..=1` (share of the sampling budget).
    pub overhead: f32,
}

/// Errors raised by the reward model.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RewardError {
    /// A weight is NaN, infinite or negative.
    #[error("reward weights must be finite and non-negative")]
    InvalidWeights,
    /// Every weight is zero: the reward would be meaningless.
    #[error("at least one reward weight must be positive")]
    ZeroWeights,
    /// A signal is out of its documented range or not finite.
    #[error("reward signal out of range: {0}")]
    InvalidSignal(String),
}

impl RewardSignals {
    /// Clamps and validates all signals.
    pub fn validate(&self) -> Result<(), RewardError> {
        let bounded = [
            ("responsiveness", self.responsiveness),
            ("workload_performance", self.workload_performance),
            ("energy_efficiency", self.energy_efficiency),
            ("instability", self.instability),
            ("overhead", self.overhead),
        ];
        for (name, value) in bounded {
            if !value.is_finite() || !(-1.0..=1.0).contains(&value) {
                return Err(RewardError::InvalidSignal(format!("{name}={value}")));
            }
        }
        if !self.thermal_delta_c.is_finite() || !(-100.0..=100.0).contains(&self.thermal_delta_c) {
            return Err(RewardError::InvalidSignal(format!(
                "thermal_delta_c={}",
                self.thermal_delta_c
            )));
        }
        Ok(())
    }
}

/// Computes the normalized reward in `-1..=1`.
///
/// Lower CPU or more free RAM alone earns nothing: the performance and
/// responsiveness signals must actually improve.
pub fn compute(weights: &RewardWeights, signals: &RewardSignals) -> Result<f32, RewardError> {
    weights.validate()?;
    signals.validate()?;

    let thermal_penalty = (signals.thermal_delta_c.max(0.0) / 20.0).clamp(0.0, 1.0);
    let raw = weights.responsiveness * signals.responsiveness
        + weights.workload_performance * signals.workload_performance
        + weights.energy_efficiency * signals.energy_efficiency
        - weights.thermal_penalty * thermal_penalty
        - weights.instability_penalty * signals.instability
        - weights.overhead_penalty * signals.overhead;

    Ok((raw / weights.total()).clamp(-1.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        RewardWeights::default().validate().expect("valid");
    }

    #[test]
    fn rejects_bad_weights() {
        let negative = RewardWeights {
            responsiveness: -1.0,
            ..RewardWeights::default()
        };
        assert_eq!(negative.validate(), Err(RewardError::InvalidWeights));

        let not_a_number = RewardWeights {
            responsiveness: f32::NAN,
            ..RewardWeights::default()
        };
        assert_eq!(not_a_number.validate(), Err(RewardError::InvalidWeights));

        let zero = RewardWeights {
            responsiveness: 0.0,
            workload_performance: 0.0,
            energy_efficiency: 0.0,
            thermal_penalty: 0.0,
            instability_penalty: 0.0,
            overhead_penalty: 0.0,
        };
        assert_eq!(zero.validate(), Err(RewardError::ZeroWeights));
    }

    #[test]
    fn rejects_out_of_range_signals() {
        let weights = RewardWeights::default();
        let signals = RewardSignals {
            responsiveness: 2.0,
            ..RewardSignals::default()
        };
        assert!(matches!(
            compute(&weights, &signals),
            Err(RewardError::InvalidSignal(_))
        ));
    }

    #[test]
    fn improved_performance_is_positive() {
        let weights = RewardWeights::default();
        let signals = RewardSignals {
            responsiveness: 0.8,
            workload_performance: 0.6,
            energy_efficiency: 0.4,
            ..RewardSignals::default()
        };
        assert!(compute(&weights, &signals).expect("reward") > 0.0);
    }

    #[test]
    fn instability_and_heat_reduce_the_reward() {
        let weights = RewardWeights::default();
        let good = RewardSignals {
            responsiveness: 0.5,
            workload_performance: 0.5,
            ..RewardSignals::default()
        };
        let bad = RewardSignals {
            instability: 0.9,
            thermal_delta_c: 25.0,
            overhead: 0.8,
            ..good
        };
        assert!(compute(&weights, &good).expect("good") > compute(&weights, &bad).expect("bad"));
    }

    #[test]
    fn reward_is_bounded() {
        let weights = RewardWeights::default();
        let extremes = [
            RewardSignals {
                responsiveness: -1.0,
                workload_performance: -1.0,
                energy_efficiency: -1.0,
                thermal_delta_c: 100.0,
                instability: 1.0,
                overhead: 1.0,
            },
            RewardSignals {
                responsiveness: 1.0,
                workload_performance: 1.0,
                energy_efficiency: 1.0,
                thermal_delta_c: -100.0,
                instability: 0.0,
                overhead: 0.0,
            },
        ];
        for signals in extremes {
            let reward = compute(&weights, &signals).expect("reward");
            assert!((-1.0..=1.0).contains(&reward), "out of range: {reward}");
        }
    }
}
