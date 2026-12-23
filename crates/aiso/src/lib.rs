//! Application layer for AISO: wires telemetry sources to persistent memory.

pub mod pipeline;

pub use pipeline::{AppError, purge_before, render_report, run_once};
