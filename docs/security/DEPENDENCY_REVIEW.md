# Dependency Review

Date: 2026-12-23.

## Direct dependencies (Rust workspace)

| Crate | Version | License | Role |
|-------|---------|---------|------|
| serde / serde_json | 1.0.x / 1.x | MIT OR Apache-2.0 | serialization |
| toml | 1.2.3 | MIT OR Apache-2.0 | configuration |
| rusqlite (bundled SQLite) | 0.44.0 | MIT | local storage |
| sysinfo | 0.40.5 | MIT | portable telemetry |
| windows | 0.62.2 | MIT OR Apache-2.0 | Windows power API |
| thiserror | 2.0.23 | MIT OR Apache-2.0 | typed errors |
| tracing / tracing-subscriber | 0.1.45 / 0.3.x | MIT | observability |
| proptest | 1.12.0 | MIT OR Apache-2.0 | property tests |
| tempfile | 3.27.0 | MIT OR Apache-2.0 | test isolation |

Desktop (`apps/desktop/src-tauri`, separate lockfile): Tauri 2.13.x (MIT OR
Apache-2.0), React 19 + Vite 8 + uPlot (MIT), TypeScript (Apache-2.0).
Python training: scikit-learn (BSD-3-Clause), numpy (BSD-3-Clause), pytest (MIT).

## Supply-chain posture

- `Cargo.lock` and `package-lock.json` are committed: builds are pinned.
- No git or path dependency points outside this repository.
- The core has no HTTP client, so runtime supply-chain exposure is limited to
  the local binary and SQLite.
- Bundled SQLite is compiled from the crate's pinned amalgamation.

## Known risks

- Tauri/WebView2: large transitive tree and a Microsoft runtime dependency.
  Mitigated by using the official release and a minimal capability set.
- Rust dependencies update frequently; pinned lockfiles mean upgrades are
  deliberate.

## Pending

- **Advisory scan not run**: `cargo audit` (or `cargo deny check advisories`)
  is not installed in this environment. Run before any release:

  ```powershell
  cargo install cargo-audit --locked
  cargo audit
  cd apps/desktop/src-tauri; cargo audit
  ```

- License inventory should be regenerated with `cargo deny check licenses`
  before distribution.
- No SBOM is generated yet.
