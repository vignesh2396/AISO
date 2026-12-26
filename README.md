# AISO — Adaptive Intelligence System Optimizer

A lightweight, offline, self-learning system optimizer for Windows.

AISO observes the machine, learns from its own history, and applies only
validated, reversible optimizations through a deterministic safety controller.
It is **LLM-independent**: the core never calls OpenAI, Anthropic, Gemini, a
local language model, or the internet. An LLM adapter may exist later as an
optional plugin.

> **Status: slice 10 (release hardening).** Documentation, reviews and
> recovery paths are in place. AISO is a **development preview, not
> production-ready**: no installer, no code signing, no advisory scan and no
> multi-class hardware validation yet (see the release checklist). No command
> modifies the operating system.

## Safety stance

AISO will never disable Windows Defender, the firewall, security updates or
critical services; never touch BIOS/UEFI, drivers or the kernel scheduler;
never delete user files or kill applications with unsaved work; never bypass
Windows permissions or execute self-generated code. The default operating mode
is `OBSERVE_ONLY`, and the safety controller is independent of the learning
engine and always authoritative.

## Layout

```
crates/
  core/        domain types, configuration, shared errors
  hardware/    hardware inventory and capability detection
  telemetry/   system observation (Snapshot, TelemetrySource, sysinfo backend)
  diagnostics/ catalog-driven read-only diagnostics and module contracts
  memory/      Second Brain storage (SQLite, migrations, retention)
  windows-adapter/ safe wrappers around Windows APIs (power, later PDH/WMI)
  aiso/        application pipeline + service binary
apps/
  desktop/     Tauri 2 + React dashboard (own npm/cargo project)
database/
  migrations/  versioned SQL schema
docs/
  architecture/ design overview, coding standards
  security/     threat model, permission and privacy model
  decisions/    architecture decision records
  benchmarks/   measurement methodology and recorded results
tests/          (per crate: integration tests under crates/*/tests)
```

## Build and test

Requires a stable Rust toolchain (MSVC) and the Visual Studio C++ Build Tools.

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Try the walking skeleton

```powershell
cargo run -p aiso -- info            # hardware inventory + power status
cargo run -p aiso -- sample          # capture one sample into %LOCALAPPDATA%\AISO\aiso.db
cargo run -p aiso -- watch --interval 5 --duration 60
cargo run -p aiso -- report          # show recent samples
cargo run -p aiso -- optimize --list
cargo run -p aiso -- optimize --action self.sampling_interval --param seconds=10 --dry-run
cargo run -p aiso -- optimize --action self.sampling_interval --param seconds=10 --mode assisted --approve
cargo run -p aiso -- experiment --seeds 5 --steps 400 --eval-steps 200
cargo run -p aiso -- automate --rounds 6 --seed 1
cargo run -p aiso -- discover --candidates 6
cargo run -p aiso -- discover --approve
cargo run -p aiso -- diagnose --list
cargo run -p aiso -- diagnose --diagnostic system.health
cargo run -p aiso -- ask --query "why is my laptop slow"
cargo run -p aiso -- export --out memory.json
cargo run -p aiso -- delete-data --yes
cargo run -p aiso -- purge --before-ms 0
```

## Desktop dashboard

```powershell
cd apps/desktop
npm install
npm run tauri dev     # launches the Tauri window (WebView2)
npm test              # Vitest
npm run typecheck
```

The dashboard reads and writes the same database as the CLI
(`%LOCALAPPDATA%\AISO\aiso.db`) and samples through the same observer. It is
observe-only; nothing in it changes the operating system.

## Documentation

- [Architecture overview](docs/architecture/OVERVIEW.md)
- [Operations (install, lifecycle, recovery)](docs/architecture/OPERATIONS.md)
- [User guide](docs/user-guide/README.md) · [Troubleshooting](docs/user-guide/TROUBLESHOOTING.md)
- [Threat model](docs/security/THREAT_MODEL.md) · [Safety controller](docs/security/SAFETY_CONTROLLER.md)
- [Privacy review](docs/security/PRIVACY_REVIEW.md) · [Permission review](docs/security/PERMISSION_REVIEW.md) · [Dependency review](docs/security/DEPENDENCY_REVIEW.md)
- [Technology decisions](docs/decisions/0001-technology-stack.md)
- [Roadmap and milestones](docs/ROADMAP.md)
- [Benchmark methodology](docs/benchmarks/README.md) · [Benchmark summary](docs/benchmarks/SUMMARY.md)
- [Known limitations](docs/KNOWN_LIMITATIONS.md)
- [Release checklist](docs/RELEASE_CHECKLIST.md)

## License

MIT OR Apache-2.0.
