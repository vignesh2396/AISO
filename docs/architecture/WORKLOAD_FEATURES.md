# Workload Feature Contract

Every workload feature is normalized to `[0, 1]` before it reaches the model.
The Rust runtime (`crates/workload/src/features.rs`) and the Python trainer
(`intelligence/src/aiso_intelligence/features.py`) implement the same formulas;
changing one without the other invalidates the model.

| Feature | Formula | Missing data |
|---------|---------|--------------|
| `cpu_usage` | `clamp(cpu_percent / 100, 0, 1)` | `0.0` |
| `memory_pressure` | `clamp(used_bytes / total_bytes, 0, 1)` | `0.0` |
| `process_count` | `clamp(process_count / 200, 0, 1)` | `0.0` |
| `top_process_cpu` | `clamp(max_process_cpu_percent / 100, 0, 1)` | `0.0` |
| `disk_activity` | `clamp(log1p(read_bps + write_bps) / log1p(1e9), 0, 1)` | `0.0` |
| `on_battery` | `1.0` on battery, `0.0` on AC | `0.5` (unknown) |
| `battery_level` | `clamp(battery_percent / 100, 0, 1)` | `0.5` |
| `thermal` | `clamp((celsius - 30) / 70, 0, 1)` | `0.5` |

## Model export format (schema version 1)

`intelligence/models/workload_logistic.json`:

```json
{
  "schema_version": 1,
  "trained_at": "2026-12-23T00:00:00Z",
  "training_data": "synthetic",
  "feature_names": ["cpu_usage", "..."],
  "classes": ["idle", "browsing", "..."],
  "weights": [[0.1, 0.2, "..."]],
  "bias": [0.0],
  "metrics": {"accuracy": 0.0}
}
```

The Rust loader rejects: unsupported schema versions, unknown or duplicate
features, unknown classes, the reserved `unknown` class, shape mismatches and
non-finite weights. `unknown` is produced by the classifier when confidence is
below the threshold, never by the model.

## Honesty note

The current training data is **synthetic** (hand-written distributions). Its
accuracy validates the pipeline only. Real-world accuracy requires labeled
real telemetry collected with user consent, which does not exist yet.
