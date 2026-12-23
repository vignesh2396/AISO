# AISO Roadmap

Execution model: DISCOVER → PLAN → IMPLEMENT → TEST → EVALUATE → REPORT →
CHECKPOINT. Each slice is a thin vertical path with tests and a local
`feat:` commit. Gates: **GATE 1** approves the slice plan, **GATE 2** confirms
commits (pre-authorized for local commits after green tests in this project;
never pushes).

| Slice | Milestone | Outcome | Status |
|-------|-----------|---------|--------|
| 0 | M0 Foundation | repo, docs, build/test harness, walking skeleton observe→SQLite→report | **done** |
| 1 | M1 System Observer | full telemetry, capability detection, dashboard, overhead measurement, robustness tests | **done** (dashboard compiled+unit-tested; PDH latency, WMI thermal and hardware matrix pending) |
| 2 | M2 Second Brain | six memory domains, retention, export/delete, migrations, integrity tests | **done** |
| 3 | M3 Workload Intelligence | features, rule baseline, ML classifier, confidence, unknown handling, user correction, measured accuracy | **done** (synthetic-data evaluation only; real-world validation pending) |
| 4 | M4 Safe Optimization Engine | action registry, safety controller, dry-run, audit, rollback, cooldowns, `OBSERVE_ONLY` | **done** (power-plan execution simulated; real-system validation pending authorization) |
| 5 | M5 Contextual Bandits | context/reward/replay, policy versioning, baselines, regression detection | **done** (simulated evaluation only) |
| 6 | M6 Adaptive Automation | hardware/workload/battery/thermal profiles, scheduling, auto-rollback, explainable history (simulation first) | **done** (simulated target only) |
| 7 | M7 Autonomous Discovery | template-bounded candidates, strategy registries, evidence-gated promotion, audit history | **done** (offline/simulated evaluation) |
| 8 | M8 Local Assistant | offline command parser, intents, evidence-backed explanations | **done** (CLI surface; desktop chat panel pending) |
| 9 | M9 Hardware Compatibility | capability classes A–D, VM tests, honest benchmark report | **done** (functional matrix + measurement script; classes A/B/D and VM runs pending) |
| 10 | M10 Release Hardening | packaging, migrations, crash/config recovery, security/privacy review, guides, checklist | **done** (docs/reviews/recovery); installer, signing, advisory scan and hardware matrix pending |

## Acceptance gates per milestone

Each milestone must pass its own acceptance criteria (see the project
specification) before the next begins. A failed safety gate blocks only the
dependent work; independent slices may continue.

## Explicitly deferred until separately authorized

- `AUTONOMOUS_SAFE` mode on a real machine
- Elevated operations, Windows service installation, startup persistence
- Any remote Git push or release publication
