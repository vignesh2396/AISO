//! Deterministic simulated automation target.

use aiso_policy::{OptimizationProfile, SplitMix64};

use crate::engine::{AutomationError, AutomationTarget};
use crate::profile::Observation;

/// In-memory target with a hidden reward per profile.
///
/// Used to exercise scheduling, evaluation and rollback without touching the
/// real machine.
pub struct SimulatedTarget {
    observation: Observation,
    profile: OptimizationProfile,
    rewards: [f64; 3],
    noise: f64,
    rng: SplitMix64,
}

impl SimulatedTarget {
    /// Creates a target starting on the balanced profile.
    pub fn new(observation: Observation, rewards: [f64; 3], noise: f64, seed: u64) -> Self {
        Self {
            observation,
            profile: OptimizationProfile::Balanced,
            rewards,
            noise,
            rng: SplitMix64::new(seed),
        }
    }

    /// Changes the observed context.
    pub fn set_observation(&mut self, observation: Observation) {
        self.observation = observation;
    }

    /// Changes the hidden rewards.
    pub fn set_rewards(&mut self, rewards: [f64; 3]) {
        self.rewards = rewards;
    }
}

impl AutomationTarget for SimulatedTarget {
    fn observe(&mut self) -> Observation {
        self.observation
    }

    fn current_profile(&self) -> OptimizationProfile {
        self.profile
    }

    fn apply(&mut self, profile: OptimizationProfile) -> Result<(), AutomationError> {
        self.profile = profile;
        Ok(())
    }

    fn measure_reward(&mut self, _steps: u32) -> f64 {
        let base = self.rewards[self.profile.index()];
        if self.noise > 0.0 {
            base + self.noise * self.rng.gaussian()
        } else {
            base
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::HardwareClass;
    use aiso_workload::WorkloadCategory;

    fn observation() -> Observation {
        Observation {
            hardware: HardwareClass::Mainstream,
            workload: WorkloadCategory::Browsing,
            battery_percent: Some(80),
            on_battery: false,
            thermal_celsius: Some(50.0),
        }
    }

    #[test]
    fn applies_profiles_and_reports_rewards() {
        let mut target = SimulatedTarget::new(observation(), [0.1, 0.2, 0.3], 0.0, 1);
        assert_eq!(target.current_profile(), OptimizationProfile::Balanced);
        assert_eq!(target.measure_reward(1), 0.2);

        target
            .apply(OptimizationProfile::Aggressive)
            .expect("apply");
        assert_eq!(target.current_profile(), OptimizationProfile::Aggressive);
        assert_eq!(target.measure_reward(1), 0.3);
    }

    #[test]
    fn noise_is_reproducible_for_a_seed() {
        let mut first = SimulatedTarget::new(observation(), [0.0, 0.0, 0.0], 0.1, 42);
        let mut second = SimulatedTarget::new(observation(), [0.0, 0.0, 0.0], 0.1, 42);
        for _ in 0..10 {
            assert_eq!(first.measure_reward(1), second.measure_reward(1));
        }
    }
}
