//! Deterministic offline simulator for policy comparison.
//!
//! This is **not** a model of the real world. It is a fixed synthetic
//! environment with a hidden reward function, used to prove that the learning
//! loop works, that experiments are reproducible, and to compare policies on
//! equal footing. Real-world validation requires real recorded telemetry.
//!
//! Everything is driven by [`SplitMix64`], a tiny deterministic PRNG, so the
//! same seed always produces the same experiment.

use aiso_workload::{WorkloadCategory, WorkloadFeatures};

use crate::context::{Context, ContextSpec, OptimizationProfile, build_context};
use crate::policy::{NO_ACTION, Policy};

/// SplitMix64: small, fast, deterministic PRNG for simulations and tests.
///
/// Not cryptographic; never use it for keys or tokens.
#[derive(Debug, Clone)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// Creates a generator from a seed.
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform value in `[0, 1)`.
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform value in `[0, 1)` as `f32`.
    pub fn next_f32(&mut self) -> f32 {
        self.next_f64() as f32
    }

    /// Standard normal value (Box-Muller).
    pub fn gaussian(&mut self) -> f64 {
        let u1 = self.next_f64().max(f64::MIN_POSITIVE);
        let u2 = self.next_f64();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
}

/// Synthetic environment: random contexts, hidden per-action reward weights.
pub struct Environment {
    actions: Vec<String>,
    hidden: Vec<Vec<f64>>,
    rng: SplitMix64,
    noise: f64,
}

impl Environment {
    /// Creates an environment. The same seed always yields the same hidden
    /// reward function and the same context stream.
    pub fn new(seed: u64, actions: Vec<String>, noise: f64) -> Self {
        let dimension = ContextSpec::default().dimension();
        let mut weight_rng = SplitMix64::new(seed ^ 0xA150_5EED_1234);
        let hidden: Vec<Vec<f64>> = actions
            .iter()
            .map(|action| {
                let scale = if action == NO_ACTION { 0.25 } else { 0.6 };
                (0..dimension)
                    .map(|_| weight_rng.gaussian() * scale)
                    .collect()
            })
            .collect();

        Self {
            actions,
            hidden,
            rng: SplitMix64::new(seed),
            noise,
        }
    }

    /// Approved actions in this environment.
    pub fn actions(&self) -> &[String] {
        &self.actions
    }

    /// Draws a fresh context.
    pub fn context(&mut self) -> Context {
        let features = WorkloadFeatures {
            cpu_usage: self.rng.next_f32(),
            memory_pressure: self.rng.next_f32(),
            process_count: self.rng.next_f32(),
            top_process_cpu: self.rng.next_f32(),
            disk_activity: self.rng.next_f32(),
            on_battery: if self.rng.next_f64() < 0.3 { 1.0 } else { 0.0 },
            battery_level: self.rng.next_f32(),
            thermal: self.rng.next_f32(),
        };
        let category = WorkloadCategory::ALL[(self.rng.next_u64() % 10) as usize];
        let profile = OptimizationProfile::ALL[(self.rng.next_u64() % 3) as usize];
        let recent_reward = self.rng.next_f32() * 2.0 - 1.0;
        build_context(&features, category, profile, recent_reward)
    }

    /// Noise-free expected reward for an action in a context.
    pub fn expected_reward(&self, action: &str, context: &Context) -> f64 {
        let index = self
            .actions
            .iter()
            .position(|candidate| candidate == action)
            .unwrap_or(0);
        let dot: f64 = self.hidden[index]
            .iter()
            .zip(context.values())
            .map(|(weight, value)| weight * f64::from(*value))
            .sum();
        dot.tanh()
    }

    /// Samples a noisy reward.
    pub fn reward(&mut self, action: &str, context: &Context) -> f32 {
        let expected = self.expected_reward(action, context);
        (expected + self.noise * self.rng.gaussian()).clamp(-1.0, 1.0) as f32
    }
}

/// Aggregate result of one policy in the simulator.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Evaluation {
    /// Mean evaluation reward across seeds.
    pub mean_reward: f64,
    /// Standard deviation across seeds.
    pub std_dev: f64,
    /// Evaluation steps per seed.
    pub steps: u32,
    /// Number of independent seeds.
    pub seeds: u64,
}

/// Experiment knobs.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExperimentConfig {
    /// Independent environments.
    pub seeds: u64,
    /// Interaction steps used for learning in each seed.
    pub train_steps: u32,
    /// Held-out steps used for evaluation (same environment, no learning).
    pub eval_steps: u32,
    /// Reward noise standard deviation.
    pub noise: f64,
    /// Regression tolerance in reward units.
    pub tolerance: f64,
}

impl Default for ExperimentConfig {
    fn default() -> Self {
        Self {
            seeds: 5,
            train_steps: 400,
            eval_steps: 200,
            noise: 0.1,
            tolerance: 0.02,
        }
    }
}

/// Trains and evaluates one policy across seeds, returning aggregate reward.
pub fn evaluate_policy<P, F>(
    mut factory: F,
    actions: &[String],
    config: &ExperimentConfig,
) -> Evaluation
where
    P: Policy,
    F: FnMut() -> P,
{
    let mut per_seed = Vec::with_capacity(config.seeds as usize);
    for seed in 0..config.seeds {
        let mut environment = Environment::new(seed, actions.to_vec(), config.noise);
        let mut policy = factory();

        for _ in 0..config.train_steps {
            let context = environment.context();
            let choice = policy.select(&context, true);
            let reward = environment.reward(&choice.action, &context);
            policy.update(&context, &choice.action, reward);
        }

        let mut total = 0.0;
        for _ in 0..config.eval_steps {
            let context = environment.context();
            let choice = policy.select(&context, false);
            total += f64::from(environment.reward(&choice.action, &context));
        }
        per_seed.push(total / f64::from(config.eval_steps));
    }

    let count = per_seed.len() as f64;
    let mean = per_seed.iter().sum::<f64>() / count;
    let variance = per_seed
        .iter()
        .map(|value| (value - mean).powi(2))
        .sum::<f64>()
        / count;

    Evaluation {
        mean_reward: mean,
        std_dev: variance.sqrt(),
        steps: config.eval_steps,
        seeds: config.seeds,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::NoActionPolicy;

    #[test]
    fn prng_is_deterministic_and_in_range() {
        let mut a = SplitMix64::new(42);
        let mut b = SplitMix64::new(42);
        for _ in 0..100 {
            let value = a.next_f64();
            assert_eq!(value, b.next_f64());
            assert!((0.0..1.0).contains(&value));
        }
        assert_ne!(SplitMix64::new(1).next_u64(), SplitMix64::new(2).next_u64());
    }

    #[test]
    fn gaussian_is_roughly_centered() {
        let mut rng = SplitMix64::new(7);
        let samples: Vec<f64> = (0..10_000).map(|_| rng.gaussian()).collect();
        let mean = samples.iter().sum::<f64>() / samples.len() as f64;
        assert!(mean.abs() < 0.05, "mean drifted: {mean}");
    }

    #[test]
    fn environment_is_reproducible_for_a_seed() {
        let actions = vec![NO_ACTION.to_string(), "x".to_string()];
        let mut first = Environment::new(3, actions.clone(), 0.0);
        let mut second = Environment::new(3, actions, 0.0);
        for _ in 0..20 {
            let context = first.context();
            let mirrored = second.context();
            assert_eq!(context, mirrored);
            let reward = first.reward(NO_ACTION, &context);
            assert_eq!(reward, second.reward(NO_ACTION, &mirrored));
        }
    }

    #[test]
    fn reward_stays_bounded() {
        let actions = vec![NO_ACTION.to_string(), "x".to_string()];
        let mut environment = Environment::new(1, actions, 5.0);
        for _ in 0..500 {
            let context = environment.context();
            for action in [NO_ACTION, "x"] {
                let reward = environment.reward(action, &context);
                assert!((-1.0..=1.0).contains(&reward));
            }
        }
    }

    #[test]
    fn evaluation_is_reproducible() {
        let actions = vec![NO_ACTION.to_string(), "x".to_string()];
        let config = ExperimentConfig {
            seeds: 3,
            train_steps: 50,
            eval_steps: 20,
            ..ExperimentConfig::default()
        };
        let first = evaluate_policy(|| NoActionPolicy, &actions, &config);
        let second = evaluate_policy(|| NoActionPolicy, &actions, &config);
        assert_eq!(first, second);
    }
}
