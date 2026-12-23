# Known Limitations

Honest list for the current development preview (`0.1.0`).

## Platform and hardware

- Only tested on one physical machine: Intel i5-4570, 16 GB RAM, Windows 10
  Pro 19045. Windows 11, 4 GB, 8 GB and 32 GB+ classes are not yet measured.
- No VM runs; VM results would not be physical results anyway.
- Storage media (HDD/SATA SSD/NVMe) are not characterized.
- GPU telemetry is not implemented; thermal data depends on what `sysinfo`
  exposes (varies per vendor).
- Disk throughput is approximated from process counters, not PDH device
  counters; disk latency is not implemented.

## Intelligence

- The workload model is trained on **synthetic** data. Its accuracy validates
  the pipeline, not real-world quality.
- The bandit is evaluated only in a synthetic simulator; there is no replay of
  real recorded episodes yet.
- Discovery's simulator identifies actions by id, so parameter variants of the
  same action score identically until the environment is parameter-aware.
- Automation runs against a simulated target; no real profile switching.
- The assistant is rule-based (English keywords) and answers from a single
  latest sample for health questions.

## Optimization

- Only three actions exist: two tuning AISO itself, one simulated power-plan
  switch. No real OS optimization is executed.
- `AUTONOMOUS_SAFE` is intentionally disabled.
- No user-approval dialog in the UI (CLI `--approve` stands in).

## Desktop

- The dashboard was compiled, typechecked and unit tested; its layout has not
  been reviewed visually in this session.
- No assistant chat panel, no approval workflow UI.
- No code signing, and the auto-updater cannot fetch updates while the update
  feed (GitHub Releases of a private repository) is not publicly reachable.
  There is no end-to-end update test yet.

## Operations

- No Windows service, scheduled task or startup entry (by design, not yet a
  product decision).
- No log-to-file with rotation.
- No backup/restore command (the DB file can be copied).
- `cargo audit`/SBOM have not been run.

## Privacy controls

- Per-application exclusions and a persisted pause preference are documented
  but not implemented.
- Activity collection has no consent onboarding yet (nothing collects
  activity automatically in this build).
