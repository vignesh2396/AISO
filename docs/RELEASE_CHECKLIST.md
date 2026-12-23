# Release Checklist

**AISO is not production-ready.** This checklist records what is verified and
what is still missing. Do not claim readiness until every required gate passes.

## Required gates

| # | Gate | Status | Evidence / blocker |
|---|------|--------|--------------------|
| 1 | Workspace builds and tests pass | **done** | `cargo test --workspace`, clippy `-D warnings`, fmt clean |
| 2 | Python training tests | **done** | 5 pytest tests |
| 3 | Frontend tests and typecheck | **done** | 6 Vitest tests, `tsc --noEmit` |
| 4 | Desktop app compiles (debug) | **done** | `cargo check` in `apps/desktop/src-tauri` |
| 5 | Desktop app release build | **done** | `tauri build --no-bundle` produced `apps/desktop/src-tauri/target/release/aiso-desktop.exe` (release, 7m50s, 2026-12-23) |
| 6 | Installer produced and test-installed | **partial** | `AISO_0.1.0_x64-setup.exe` (NSIS, per-user, 3.84 MiB) produced and installed; updater-enabled |
| 7 | Clean uninstall verified | **partial** | uninstaller tested once: removed program + registry entry, kept the database; re-run on a clean VM pending |
| 7b | Auto-updater wired | **done** | updater plugin, signed artifacts, manifest script, UI check/install/restart |
| 7c | Update feed reachable by installed apps | **pending** | repository is private; GitHub Releases URL needs public access or another host |
| 8 | Code signing | **pending** | no certificate configured |
| 9 | Dependency advisory scan (`cargo audit`) | **pending** | tool not installed; exact commands in DEPENDENCY_REVIEW.md |
| 10 | Permission review | **done** | PERMISSION_REVIEW.md |
| 11 | Privacy review | **done** (with pending controls) | PRIVACY_REVIEW.md |
| 12 | Physical hardware matrix A/B/D | **pending** | HARDWARE matrix doc; only the dev machine measured |
| 13 | VM functional matrix | **pending** | no VM available in this environment |
| 14 | Windows 11 validation | **pending** | dev machine is Windows 10 19045 |
| 15 | Desktop UI visual verification | **pending** | compiled + unit tested, never launched visually |
| 16 | 10-minute idle overhead run | **pending** | 12 s and 20 s windows measured |
| 17 | User guide and troubleshooting | **done** | docs/user-guide |
| 18 | Benchmark summary | **done** | docs/benchmarks/SUMMARY.md |
| 19 | Known limitations documented | **done** | docs/KNOWN_LIMITATIONS.md |
| 20 | Real optimization actions validated | **pending** | power-plan action is simulated; real execution needs explicit authorization and real-system validation |

## Release definition of done

- All required gates above pass on named hardware.
- No open CRITICAL/HIGH security or privacy finding.
- Installer signed and verified on a clean Windows 11 VM.
- Autonomous mode remains disabled unless separately authorized.

## Version

Current version `0.1.0` - development preview, not a release.
