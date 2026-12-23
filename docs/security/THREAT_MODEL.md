# AISO Threat Model

Scope: the AISO core service, its local database, its desktop UI, and the
optimization actions it is allowed to perform on a user's Windows machine.

## 1. Assets

| Asset | Why it matters |
|-------|----------------|
| System stability | A bad optimization can hang or crash the machine |
| User data | Files, open applications, unsaved work |
| Privacy | Activity and hardware history stored locally |
| Policy integrity | A manipulated policy could propose harmful actions |
| Audit trail | Must explain what was done and allow rollback |
| Credentials | None required by design; must never be stored |

## 2. Trust boundaries

1. **UI ↔ core.** The UI is untrusted input: every command is validated.
2. **Core ↔ Windows APIs.** OS calls can fail, lie or change between versions.
3. **Learning engine ↔ safety controller.** The learning engine is untrusted;
   the safety controller is the authority.
2. **Config/DB ↔ process.** A modified config or database is untrusted input.
5. **External data ↔ core.** Imported telemetry/export files are untrusted.

## 3. Assumptions and attacker capabilities

- The user is non-administrator by default; AISO must work without elevation.
- A local unprivileged process may try to influence AISO through its config,
  database, or IPC.
- Hardware/OS may be buggy or unsupported.
- The learning model can be wrong, overfit or reward-hacked; it is treated as
  an unreliable advisor, not a trusted component.
- No remote attacker is assumed in the offline core (no network).

## 4. Threats and mitigations

| ID | Threat | Impact | Mitigations | Verification |
|----|--------|--------|-------------|--------------|
| T1 | Optimizer performs a destructive system change | High | Registry-only actions; deterministic safety controller; forbidden-action list; dry-run; rollback; `OBSERVE_ONLY` default; no autonomous mode without separate authorization | Adversarial safety tests (slice 4) |
| T2 | Learning engine proposes an unsafe or out-of-distribution action | High | Safety controller validation independent of policy; action allow-list; bounded exploration; cooldowns; regression detection | Policy fuzz tests + replay tests (slice 5) |
| T3 | Malicious/corrupt config enables dangerous behavior | Medium | `deny_unknown_fields`; explicit validation; no config can grant an action that the safety controller forbids | Config tests (implemented) |
| T4 | Corrupted or tampered SQLite database | Medium | Integrity errors surfaced, not panics; WAL; integrity check; migrations append-only; backup/export | Corruption test (implemented) |
| T5 | Privacy leak of activity data | High | Local-only storage; minimal fields; no keystrokes/screenshots/URLs; user export/delete/pause; per-app exclusions; no network in core | Privacy review + schema test (slice 2) |
| T6 | Privilege escalation via AISO | High | Never requests elevation by default; never bypasses ACLs; no service installation without explicit user action; least privilege | Permission review (slice 10) |
| T7 | Self-modification / generated code execution | High | No self-modifying source; candidate strategies are parameter combinations of reviewed templates; promotion requires human approval; no script execution | Architecture review + tests (slice 7) |
| T8 | Resource exhaustion by the optimizer itself | Medium | Bounded queues, retention, sampling floor, backpressure, overhead budget tests | Overhead benchmarks (slices 1, 9) |
| T9 | Sensor lies or is unavailable, causing bad decisions | Medium | `Option` metrics; confidence; capability detection; never optimize on unvalidated predictions | Graceful-degradation tests |
| T10 | Untrusted import/export file exploits parser | Medium | Strict schema, size limits, serde deny-unknown; no code execution from data | Round-trip + malformed input tests (slice 2) |
| T11 | Unsigned or tampered update replaces the binary | High | Out of scope for slice 0; release pipeline must sign artifacts and verify before install | Release checklist (slice 10) |

## 5. Safety invariants

These must hold in every mode, including future autonomous ones:

1. No action outside the versioned registry.
2. No action that disables Defender, firewall, updates or critical services.
3. No BIOS/UEFI, driver, kernel-scheduler or overclock changes.
4. No deletion of user files, no killing apps with unsaved work.
5. No pagefile disabling, no forced working-set trimming.
6. Every action has verification and rollback.
7. The safety controller cannot be disabled by the learning engine or config.
8. No network access from the core.
9. No self-generated executable code.
10. Every action attempt is audited.

## 6. Permission model

- Runs as the logged-in user; no administrator rights required for observation.
- Any future elevated action must be a separate, explicitly enabled capability
  with its own consent UI and audit trail.
- No Windows service, startup task or driver is installed by the developer
  commands; packaging is a release milestone with explicit user consent.

## 7. Privacy model

Collected by default: executable identity, foreground flag, resource usage,
duration, workload category, timestamps, hardware inventory.

Never collected: keystrokes, passwords, clipboard, screenshots, document
contents, browser URLs, messages, audio.

Local-only storage; export, delete, pause and retention controls are part of the
product.

## 8. Residual risks

- Contextual bandits can learn spurious correlations from short histories;
  mitigated by evidence thresholds, offline evaluation and rollback.
- Thermal and GPU data are inconsistent across vendors; AISO must report them
  as unavailable rather than guess.
- VM results are not physical-hardware results; performance claims require
  real measurements.
