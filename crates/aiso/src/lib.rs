//! Application layer for AISO: wires telemetry sources to persistent memory.

pub mod mcp;
pub mod pipeline;
pub mod power;

pub use pipeline::{AppError, purge_before, render_report, run_once};
pub use power::{WindowsPowerScheme, app_registry};
