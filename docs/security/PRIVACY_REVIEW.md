# Privacy Review

Date: 2026-12-23. Scope: everything AISO collects and stores in this build.

## Data inventory

| Data | Where | Purpose | Retention |
|------|-------|---------|-----------|
| CPU/memory/disk/thermal/battery samples | `telemetry_samples` | performance history | pruned by `purge` / retention |
| Process id, name, CPU, memory (top 10) | `process_samples` | explain resource use | cascades with its sample |
| Executable name, foreground flag, category, duration | `activity_memory` | workload memory | pruned by `purge` |
| Memory entries (hardware, experience, policy, failure, preference) | `memory_entries` | learning and audit | policy/preference kept until deleted |
| Workload model, bandits, discovery registry | JSON in the same DB | local intelligence | until deleted |

Everything is stored in `%LOCALAPPDATA%\AISO\aiso.db`. Nothing is transmitted.

## Never collected

Keystrokes, passwords, clipboard, screenshots, document contents, browser
URLs, private messages, audio recordings, command lines, window titles.

## Controls (implemented)

- `export` writes all stored data as JSON to stdout or a file.
- `delete-data --yes` deletes memories, telemetry, processes and activity.
- `purge --before-ms` applies time-based retention; policy and preference
  knowledge are exempt until explicitly deleted.
- Corrupt records are reported, never used to crash the service.

## Controls (pending)

- Per-application exclusions and a persisted "pause monitoring" preference
  (the dashboard has a session-only pause button).
- Consent onboarding before any activity recording starts.
- Log-to-file is not implemented, so there is no log data to leak or rotate.

## Network

- Core crates make no network calls and have no HTTP dependencies.
- The desktop UI requests only `core:default`; no network, shell or filesystem
  plugin is enabled.

## Findings

No sensitive personal data is collected by design. The main residual concern
is the activity table: it records executable names, which can reveal habits.
It is local, bounded, exportable and deletable. Per-app exclusions remain to
be implemented.
