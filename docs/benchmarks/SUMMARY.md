# Benchmark Summary

Every number below comes from a committed measurement record. Evidence tiers
are kept separate: **physical** (real machine), **simulated** (synthetic
environment) and **not measured**.

## Physical measurements

| What | Result | Conditions | Source |
|------|--------|------------|--------|
| Observer overhead | 0.08% CPU, 16.7 MiB RSS (peak 17.3) | i5-4570, 16 GB, Win10 19045, release, 20 s @ 5 s sampling | slice-1-observer.md |
| Observer overhead | 0.03% CPU, 16.1 MiB RSS (peak 16.7) | same machine, 12 s @ 5 s sampling, full build | hardware-matrix.md |
| Workload inference | 1.10 µs per prediction | release, 100k predictions, 9 classes x 8 features | slice-3-inference.md |

Targets: < 1% idle CPU, < 100 MB core RSS. Both are inside the targets on this
machine, but the windows are short and only one machine was used.

## Simulated measurements

| What | Result | Label |
|------|--------|-------|
| Bandit comparison (5 seeds) | LinUCB 0.7076 ± 0.0891 vs best baseline 0.0244 ± 0.2169 | SIMULATED |
| Workload classifier accuracy | 73.58% holdout | SYNTHETIC DATA ONLY |
| Discovery promotion | defer-analysis validated at 0.4292 vs no-action -0.0389 | SIMULATED |

## Not measured

- Hardware classes A, B, D; Windows 11; VM runs.
- Storage media performance.
- 10-minute idle overhead.
- Real-world workload accuracy and real optimization benefit.

No claim of real-world improvement is made anywhere in this repository.
