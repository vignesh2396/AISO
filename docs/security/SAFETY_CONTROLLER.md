# Safety Controller Model

The safety controller (`crates/safety`) is the authority for every
optimization action. The learning engine may only *propose*; it cannot import
or bypass the controller.

## Decision pipeline

```
proposal (action id + params)
   │
   ├─ registry lookup ─── unknown action ──▶ rejected, audited
   ├─ parameter validation ────────────────▶ rejected, audited
   ├─ preconditions (action-specific)
   ├─ cooldown  (last applied run + descriptor cooldown)
   ├─ conflict  (same conflict group still cooling down)
   ├─ mode gate
   │    OBSERVE_ONLY      → never executes (dry runs allowed)
   │    ASSISTED          → executes only with explicit approval
   │    AUTONOMOUS_SAFE   → only if separately authorized, low risk, reversible
   └─ capability / permission / OS checks (non-negotiable, also for dry runs)
```

Every outcome, including refusals and dry runs, is written to the audit sink
(experience memory in SQLite).

## Non-negotiable deny list

These are denied in every mode, with or without approval, even during a dry
run: process termination, Windows service control, Defender/firewall/update
changes, kernel/driver/scheduler settings, file deletion, network access and
code execution. The shipped actions touch only `SelfConfig` (AISO's own
settings) and `PowerProfile` (simulated in this build).

Administrator-requiring actions are rejected outright: AISO runs as the
logged-in user.

## Hard invariants (tested)

1. `OBSERVE_ONLY` never changes state.
2. `ASSISTED` never changes state without approval.
3. A rejected action never runs, whatever the caller intends.
4. A forbidden capability is rejected even in an authorized autonomous mode.
5. Every applied action is verified and rolled back if verification fails.
6. Every attempt has an audit record.
7. Cooldowns survive process restarts through the persisted audit trail.
8. `AUTONOMOUS_SAFE` runs only when the caller explicitly authorizes it
   (`--mode autonomous_safe --authorize-autonomy`), and even then only
   low-risk, reversible, registered actions with allowed capabilities.

## What is simulated

`power.plan.switch` exercises the full path for a `PowerProfile` capability but
only changes in-memory state. Real execution (e.g. `powercfg /setactive`) is
pending explicit authorization and real-system validation. The audit entry
records `simulated: true` so no report can mistake it for a real change.
