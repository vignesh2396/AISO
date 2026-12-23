//! Persistent memory for AISO.
//!
//! The Second Brain starts as a SQLite database with versioned migrations.
//! Every knowledge domain (hardware, activity, experience, policy, failure,
//! preference) is a versioned JSON record in [`domains`]; telemetry and raw
//! activity observations keep their typed tables. This crate owns the
//! connection lifecycle, migration runner and integrity handling.

pub mod domains;
pub mod store;

pub use domains::{
    ActivityRecord, MemoryDomain, MemoryEntry, MemoryExport, NewActivity, cutoff_for_retention,
};
pub use store::{MemoryError, RetentionReport, Store, StoredSample};
