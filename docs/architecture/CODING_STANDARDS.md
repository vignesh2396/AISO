# Coding Standards

## Rust

- Format with `cargo fmt`; CI runs `cargo fmt --all --check`.
- Zero clippy warnings: `cargo clippy --workspace --all-targets -- -D warnings`.
- Libraries use `thiserror` for typed errors; binaries may use `anyhow` at the
  boundary. No `unwrap`/`expect` in library code on external input (tests and
  provably infallible cases are fine, with a reason).
- Never panic on missing hardware, denied permissions or corrupt data. Return
  an error or a `None` metric.
- Missing measurements are `None`, never `0.0`. Do not fabricate data.
- Unsigned values crossing SQLite go through checked conversion.
- Public items carry doc comments; comments explain *why*, not *what*.
- Avoid unbounded buffers: history queries are limited, logs rotate, retention
  is enforced.
- New dependencies require an ADR update: license, maintenance, Windows
  support, overhead.

## Testing

- Every behavior change ships with a test.
- Prefer table-driven unit tests plus one integration test of the real path.
- Property tests for invariants that must hold for all inputs.
- Tests must not depend on wall-clock timing or real hardware where avoidable;
  use the mock sources.
- Never run destructive experiments on the development machine. Use
  simulation.
- Report coverage honestly: `cargo llvm-cov` when available; the 80% target
  applies to meaningful logic, not generated glue.

## Architecture

- The safety controller never depends on the learning engine. Imports point
  one way.
- All system-changing operations go through the action registry.
- No network calls in the core crates.
- Platform-specific code lives in `windows-adapter` / `hardware`, behind
  traits in portable crates.

## Commits

- Conventional Commits: `feat:`, `fix:`, `refactor:`, `test:`, `docs:`,
  `chore:`, `perf:`, `build:`.
- One logical change per commit; tests pass before every commit.
- Local commits only unless the user authorizes a push.

## Documentation

- Architecture decisions as numbered ADRs in `docs/decisions`.
- Benchmark numbers require methodology, hardware, sample count and
  conditions. Simulated results are labeled as simulated.
