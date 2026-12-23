//! Persistent memory for AISO.
//!
//! The Second Brain starts as a SQLite database with versioned migrations.
//! Every knowledge domain (hardware, activity, experience, policy, failure,
//! preference) gets its own tables in later slices; this crate owns the
//! connection lifecycle, migration runner and integrity handling.

pub mod store;

pub use store::{MemoryError, RetentionReport, Store, StoredSample};
