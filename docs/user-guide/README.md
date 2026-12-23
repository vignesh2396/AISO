# AISO User Guide

## What AISO does

AISO watches your Windows machine (CPU, memory, disk, processes, battery,
thermals), remembers what it saw, learns which safe optimizations help in
which situation, and explains its decisions. It works offline and does not
need an LLM or an internet connection.

## Requirements

- Windows 10 or 11, x86_64
- Rust toolchain (MSVC) + Visual Studio C++ Build Tools to build from source
- Node.js 20+ for the desktop UI
- WebView2 runtime for the desktop UI (preinstalled on Windows 11)

## First run

```powershell
cargo run -p aiso -- info        # what machine do I have?
cargo run -p aiso -- sample     # record one telemetry sample
cargo run -p aiso -- report     # see what was recorded
cargo run -p aiso -- ask --query "why is my laptop slow"
```

Data lives in `%LOCALAPPDATA%\AISO\aiso.db` unless `--db` says otherwise.

## Commands

| Command | What it does |
|---------|--------------|
| `info` | hardware inventory and power status |
| `sample` | capture and store one telemetry sample |
| `watch [--interval 5] [--duration 60]` | sample in the foreground |
| `classify` | sample once and show workload classification |
| `report [--limit N]` | recent stored samples |
| `optimize --list` | list registered optimization actions |
| `optimize --action <id> [--param k=v] [--dry-run] [--mode assisted --approve]` | propose / dry-run / apply an action through the safety gate |
| `experiment` | compare bandit policy with baselines (simulated) |
| `automate` | adaptive profile loop (simulated target) |
| `discover [--approve]` | generate, evaluate and promote strategies (simulated) |
| `ask --query "<question>"` | offline assistant |
| `export [--out file.json]` | export memory, telemetry and activity |
| `delete-data --yes` | delete all locally stored data |
| `purge --before-ms <ts>` | retention cleanup |

## Safety modes

- `OBSERVE_ONLY` (default): AISO only observes and recommends.
- `ASSISTED`: an action runs only with explicit `--approve` (or the dashboard's
  approval).
- `AUTONOMOUS_SAFE`: **disabled** in this build. It requires separate
  authorization and validation.

AISO never disables Defender, the firewall or updates, never touches services,
drivers, BIOS or the scheduler, and never deletes user files.

## Desktop dashboard

```powershell
cd apps/desktop
npm install
npm run tauri dev
```

Shows live cards (CPU, memory, disk I/O, power, thermal), a history chart, the
top processes and the hardware panel. It samples through the same observer and
writes to the same database. It is observe-only.

## Your data

- Local only: `%LOCALAPPDATA%\AISO\aiso.db`.
- Collected: executable names, resource usage, durations, hardware inventory.
- Never collected: keystrokes, screenshots, URLs, clipboard, documents,
  messages, audio.
- Controls: `export`, `delete-data --yes`, `purge`, Pause in the dashboard.

## Uninstall

Stop AISO, delete the program files, then delete your data explicitly with
`delete-data --yes` (or remove `%LOCALAPPDATA%\AISO`). See
[Operations](../architecture/OPERATIONS.md).
