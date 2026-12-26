# AISO Architecture Overview

Status: slice 1 implemented (System Observer). This document describes the
target architecture and marks what actually exists today.

## 1. Purpose

AISO improves the user's experience of a Windows machine by observing system
state, learning which safe optimizations help in which context, measuring the
outcome, and rolling back what does not help. Success is measured by
responsiveness, workload completion, energy efficiency, thermal stability and
stability of the machine — not by the cosmetic size of a CPU number.

## 2. Principles

1. **LLM-independent core.** RL, contextual bandits, classic ML, statistics,
   structured memory and deterministic rules. No network dependency.
2. **Windows-first, capability-detected.** Windows 11 primary, Windows 10 where
   the APIs allow; features probe the OS instead of assuming.
3. **Hardware-adaptive.** 4 GB laptops and 32 GB desktops get the same binary
   with different capabilities.
4. **Safety before autonomy.** Every system-changing action passes a
   deterministic safety controller that the learning engine cannot override.
5. **Bounded self-evolution.** Policies, models and memory may evolve; the
   executable itself only changes through a normal reviewed release.
6. **Isolated project.** No dependency on AI Mesh or assistant repositories;
   future integration only through versioned APIs.

## 3. Logical components

| Component | Responsibility | Crate / path | Status |
|-----------|----------------|--------------|--------|
| System Observer | hardware inventory, CPU/RAM/disk/process/battery/thermal telemetry, capability detection | `crates/telemetry`, `crates/hardware`, `crates/windows-adapter` | CPU/RAM/processes/thermal/disk deltas via `sysinfo`; battery/power via `windows-adapter`; PDH disk latency pending |
| Diagnostic Module Catalog | discoverable, validated read-only diagnostic descriptors and explicit Rust implementations | `crates/diagnostics` | JSON catalog, typed options, capability gate and `system.health` implementation |
| Workload Classifier | map activity signals to workload categories | `crates/workload`, `intelligence/classification` (planned) | normalized features, validated linear model, confidence threshold + unknown handling, rule baseline, user corrections; Python training/export with synthetic evaluation only |
| Second Brain | persistent structured memory: hardware, activity, experience, policy, failure, preferences | `crates/memory`, `database/migrations` | six versioned memory domains, activity table, retention, export, delete-all, integrity checks (migrations 0001-0003) |
| Optimization Engine | versioned action registry with preconditions, risks, verification, rollback, cooldown | `crates/optimizer` | registry, gated executor, dry-run, approval, cooldown, conflict detection, verification, rollback and Second Brain audit; power-plan action simulated |
| Learning Engine | contextual bandits, reward model, policy persistence/versioning | `crates/policy`, `intelligence/` | LinUCB with tested Cholesky solver, configurable reward model, deterministic simulator, baseline comparison with regression verdict, policy versioning/rollback in the Second Brain; simulated evaluation only |
| Automation Engine | context-aware profile selection, scheduling, regression rollback | `crates/automation` | hardware/workload/battery/thermal/preference rules, switch cooldowns, before/after evaluation with automatic rollback, explainable history persisted in the Second Brain; simulated target only |
| Discovery Engine | bounded candidate generation and evidence-gated promotion | `crates/discovery` | reviewed templates over approved actions only, experimental/validated/active/rejected lifecycle, audited transitions, explicit-approval promotion, registry persisted in the Second Brain; simulated evaluation |
| Safety Controller | independent validation of every proposed action | `crates/safety` | deterministic capability/permission/OS/precondition/cooldown/conflict/mode evaluation, independent of the learning engine |
| Desktop Assistant | offline command parsing, intents, evidence-backed explanations | `crates/assistant`, `apps/desktop` | deterministic parser + intent classification, evidence-backed slow/CPU/memory/battery/hardware/history/activity/error answers, workload profile recommendations, safe refusal for acting requests and unknown input; no LLM; desktop chat panel pending |

## 4. Data flow

```
          ┌──────────────┐
 Windows  │ telemetry    │  Snapshot { cpu, mem, disk, battery, thermal, ... }
 APIs ───▶│ sources      │──────────────┐
 (PDH,    │ (sysinfo,    │              │
  WMI,    │  windows)    │              ▼
  power)  └──────────────┘        ┌───────────┐
                                 │  memory   │  SQLite (WAL, migrations,
                                 │ (Second   │  retention, export/delete)
                                 │  Brain)   │
                                 └─────┬─────┘
                                       │ history
                                       ▼
                              ┌─────────────────┐
                              │ classifier +    │
                              │ learning engine │  context → action scores
                              │ (bandits, ML)   │
                              └────────┬────────┘
                                       │ proposed action
                                       ▼
                              ┌─────────────────┐   reject
                              │ safety          │─────────▶ audit log
                              │ controller      │
                              └────────┬────────┘
                                       │ approved
                                       ▼
                              ┌─────────────────┐
                              │ action executor │──▶ verify ──▶ rollback if
                              │ (registry)      │                regression
                              └─────────────────┘

 Desktop UI / assistant ── read-only queries + user intents ──▶ core API
```

The learning engine only *proposes*. The safety controller decides. The action
executor records every attempt, approval, rejection, outcome and rollback.

## 5. Crate map (target)

```
crates/
  core/            vocabulary, config, errors          [implemented]
  telemetry/       observation traits + backends       [implemented: sysinfo]
  diagnostics/     catalog-driven read-only diagnostics [implemented: system.health]
  hardware/        inventory, capability detection     [implemented]
  memory/          Second Brain storage                [implemented: base]
  optimizer/       action registry, executor           [planned]
  safety/          deterministic policy checks          [planned]
  policy/          bandit policy, reward, versioning   [planned]
  windows-adapter/ PDH, WMI, power, thermal APIs        [implemented: power]
  aiso/            application pipeline + binary       [implemented: observer]
apps/desktop/      Tauri + TypeScript dashboard         [implemented: observe-only]
intelligence/      Python training / experiments       [planned]
```

## 6. Windows capability detection

Each capability is probed once and cached with the rest of the hardware profile:

- OS build and edition (Windows 10/11 feature availability)
- Presence of battery / AC power (`GetSystemPowerStatus`)
- Available PDH counter sets (disk latency, per-process I/O)
- Thermal sensors (WMI `MSAcpi_ThermalZoneTemperature`, LibreHardwareMonitor if adopted)
- GPU adapters (WMI / vendor APIs)
- Administrator rights (AISO must work without them)

Missing capabilities produce `None` metrics, not errors and never fake zeros.
The data model in `crates/telemetry` already encodes this: every metric is an
`Option`.

## 7. Storage and migrations

- SQLite in WAL mode, one writer guarded by a mutex, bundled SQLite (`rusqlite`).
- Versioned migrations in `database/migrations`, applied once and recorded in
  `schema_migrations`; migrations are append-only.
- Retention is a first-class operation (`Store::purge_before`), tested.
- Corrupt files fail with an error instead of panicking; `PRAGMA integrity_check`
  is exposed for the health dashboard.
- Byte counts are stored in SQLite's signed 64-bit integers with checked
  conversion; values that cannot fit are rejected, never truncated.

## 8. Performance budget

| Metric | Target | How it is measured |
|--------|--------|--------------------|
| Idle CPU | < 1% average | sampler thread CPU time over 10 min, reference hardware |
| Core RSS | < 100 MB | working set after 1 h steady state |
| Sampling default | 5 s | configuration default; sub-second rejected |
| DB growth | bounded | retention purge + size check |

Targets are engineering goals, not claims. The benchmark report will only state
numbers that were actually measured on named hardware.

## 9. Safety architecture

- Optimization actions live in a **registry**: id, preconditions, required
  permissions, supported OS/hardware, expected impact, risks, execution,
  verification, rollback, timeout, cooldown, audit requirements.
- Modes: `OBSERVE_ONLY` (default), `ASSISTED` (user approves each action),
  `AUTONOMOUS_SAFE` (disabled until separately authorized and validated).
- Forbidden actions are encoded in the safety controller, not in the UI.
- Every action has a dry run, a transaction record and a rollback path.

## 10. Privacy architecture

Collected: executable identity, foreground status, resource consumption,
duration, workload category, timestamps. Not collected: keystrokes, passwords,
clipboard, screenshots, document contents, browser URLs, messages, audio.
Everything stays local; export, deletion, pause and per-application exclusions
are user-facing operations.

## 11. Testing strategy

- Unit tests next to each module.
- Integration tests per crate (`crates/*/tests`).
- Property tests for invariants (storage round-trip, safety rules later).
- Simulation for anything that would touch the real system.
- Real-hardware validation is reported separately from simulated results.
