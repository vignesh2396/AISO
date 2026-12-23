# Slice 5 Benchmark: Bandit Policy Comparison

**SIMULATED results.** These come from the deterministic synthetic
environment in `crates/policy/src/simulation.rs`, not from real hardware or
real users. They prove the learning loop works and is reproducible; they do not
prove real-world improvement.

```
date:      2026-12-23
build:     debug (cargo run -p aiso -- experiment)
command:   aiso experiment --seeds 5 --steps 400 --eval-steps 200
actions:   no_action, power.plan.switch, self.defer_analysis, self.sampling_interval
config:    5 seeds x 400 training steps / 200 evaluation steps, noise 0.1
reward:    hidden per-action linear function of the 22-dim context, tanh-squashed
policy            mean reward    std dev
no_action              0.0244     0.2169
static_profile        -0.1231     0.4463
rule_based            -0.0137     0.2802
linucb                 0.7076     0.0891
verdict:   improved: learned 0.7076 vs best baseline 0.0244
```

## Reading this

- LinUCB learns a reward model per action from the same interaction budget as
  the baselines and is clearly ahead **in this simulator**.
- `static_profile` is worse than doing nothing, which is exactly why the
  no-action baseline exists.
- Standard deviations are across seeds, not confidence intervals.

## Limitations

- Synthetic reward function with 22-dimensional random weights; no real
  workload dynamics, no real telemetry, no real users.
- Only 5 seeds; a real evaluation needs far more data.
- Policy promotion in production still requires the safety controller and
  human approval; this report only informs it.
