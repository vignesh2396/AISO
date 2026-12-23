# Slice 3 Benchmark: Workload Model Inference

```
date:      2026-12-23
build:     release
hardware:  Intel Core i5-4570 @ 3.20 GHz (4 cores), 15.9 GiB RAM,
           Windows 10 Pro 19045, x86_64
model:     multinomial logistic regression, 9 classes x 8 features
command:   cargo test --release -p aiso-workload --test inference_overhead -- --ignored --nocapture
trials:    100,000 predictions, one run
result:    109.678 ms total -> 1.10 µs per prediction
```

## What is measured

Only `WorkloadClassifier::classify` (softmax over 9 classes, 8 features,
including the confidence threshold). Feature extraction from a snapshot is
cheap arithmetic and is not included.

## Verdict

Inference is far below any plausible sampling budget (one prediction per
5-second sample). Not a concern; no further optimization justified.

## Limitations

- Single machine, single run, debug assertions disabled by the release profile.
- The model is trained on synthetic data; this measures speed, not quality.
