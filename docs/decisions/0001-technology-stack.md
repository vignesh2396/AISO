# ADR 0001: Technology stack

- Status: accepted (core), partially evaluated (UI/ML deliberate choice per slice)
- Date: 2026-12-23

## Context

AISO is a Windows-first, offline, low-overhead system optimizer with a
learning engine, a persistent memory, a desktop dashboard and an ML component.
It must run on 4 GB laptops and high-end desktops without administrator rights.

The development machine has git, Node 24, npm 10, Python 3.15; Rust was
installed during this slice (rustup 1.29.3, cargo 1.100.1, MSVC Build Tools).

## Decision

Core service: **Rust** (workspace of small crates). Desktop: **Tauri v2 +
TypeScript** (WebView2). Storage: **SQLite via rusqlite** (bundled). Telemetry:
**sysinfo** for portable basics plus the Microsoft **windows** crate for
Windows-specific counters. ML: **Python + scikit-learn** for offline training,
inference in Rust (**tract**, pure Rust, unless a model needs ONNX Runtime).
Bandits: implemented natively in Rust.

## Alternatives evaluated

| Area | Chosen | Alternatives | Why rejected |
|------|--------|--------------|--------------|
| Core language | Rust | Python, Node/TS, C#, Go | Python: higher steady-state memory and packaging cost for a background service; Node: weak direct Win32 story without native addons; C#: heavier runtime and less portable testing; Go: fine, but Rust has stronger type-level safety for the safety controller and first-class Windows bindings |
| Telemetry | `sysinfo` + `windows` crate | WMI only, ETW only, LibreHardwareMonitor | WMI is slow and fragile per query; ETW is high-overhead and needs sessions; LHM needs a driver/admin. Hybrid keeps the common path cheap and adds PDH/WMI only where required |
| Storage | rusqlite (bundled SQLite) | sqlx, sled, redb | sqlx is async and heavier than needed for a single-writer local service; sled/redb lack SQL for retention/export and are less mature for ad-hoc queries. Bundled SQLite removes system version drift |
| Desktop UI | Tauri v2 | Electron, WPF/WinUI, Avalonia | Electron ships a full Chromium (memory); WPF/WinUI lock the UI to Windows and C#; Avalonia is fine but Tauri reuses WebView2 and keeps the UI in TypeScript |
| Charts | uPlot | Chart.js, Recharts, ECharts | uPlot is the smallest and fastest for time series; Recharts pulls React-specific abstractions, ECharts is large |
| ML training | scikit-learn | PyTorch, hand-rolled Rust | Interpretable, tiny models for tabular features; PyTorch is overkill before deep RL is justified |
| Bandits | Native Rust | Vowpal Wabbit, Python `contextualbandits` | Few hundred lines of well-tested code with persistence; avoids a second runtime in the hot path. VW remains the reference for offline evaluation |
| Inference | tract | ort (ONNX Runtime), candle, pure Rust linfa | `ort` adds a native runtime dependency; candle is heavy for small tabular models; linfa lacks ONNX import. tract is pure Rust and enough for scikit-learn exports |

## License notes

Rust crates in use: `sysinfo` MIT, `rusqlite` MIT, `serde` MIT/Apache-2.0,
`thiserror` MIT/Apache-2.0, `tracing` MIT, `toml` MIT/Apache-2.0, `proptest`
MIT/Apache-2.0, `tempfile` MIT/Apache-2.0, Microsoft `windows` crate MIT.
Tauri MIT/Apache-2.0; WebView2 is a Microsoft redistributable. uPlot MIT.
scikit-learn BSD-3-Clause. Re-verify licenses before each new dependency.

## Maintenance verification

- Versions checked against crates.io on 2026-12-23 with `cargo search`:
  sysinfo 0.40.5, rusqlite 0.44.0, serde 1.0.230, tracing 0.1.45,
  thiserror 2.0.23, proptest 1.12.0, tempfile 3.27.0, toml 1.2.3.
- Frontend and Python dependencies are verified when their slice starts.

## Amendment 2026-12-23: inference for linear models

The first shipped model is a multinomial logistic regression with 8 features.
Evaluating it in Rust is a dot product per class; pulling an ONNX runtime in
would add weight without benefit. Linear models are therefore evaluated
natively (`crates/workload`), and `tract` stays the plan for non-linear models
that actually need ONNX import. The model file is still treated as untrusted
input and fully validated before use.

## Consequences

- Two build toolchains (Rust + Node) for the full product; each slice stays
  runnable with only what it needs.
- The service can meet the memory/CPU budget and ship as a single small binary.
- MSVC Build Tools are required on Windows; documented in the README.
