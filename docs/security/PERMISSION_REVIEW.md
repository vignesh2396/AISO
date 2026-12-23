# Permission Review

Date: 2026-12-23.

## Principle of least privilege

AISO runs as the logged-in standard user and needs **no administrator
rights**. The safety controller rejects any action requiring elevation
(`Permission::Administrator`), and no shipped code requests elevation.

## What the process touches

| Surface | Access | Notes |
|---------|--------|-------|
| `GetSystemPowerStatus` | read-only | battery / AC state |
| `sysinfo` counters | read-only | CPU, memory, disks, processes, components |
| `%LOCALAPPDATA%\AISO` | read/write | its own database only |
| Tauri IPC | in-process | commands are read-only or write AISO's own DB |

No registry write, no service control, no process termination, no file
deletion outside its own data directory, no driver, no scheduled task, no
startup entry.

## Desktop app capabilities

`apps/desktop/src-tauri/capabilities/default.json` grants `core:default` only.
No `fs`, `shell`, `http`, `process` or updater plugin is enabled, so the
frontend cannot read files, spawn processes or reach the network even if it is
compromised.

## Audit

- Safety controller: capability deny-list checked in every mode (tested).
- Optimizer: registry-only actions; unknown ids rejected (tested).
- Assistant: answers only; acting intents return instructions (tested).
- Discovery: no code generation; templates over approved actions only.

## Pending

- If a Windows service is ever added, it must run as the user, not
  LocalSystem, and be installed only by explicit user action.
- Code signing and SmartScreen reputation are part of release hardening.
