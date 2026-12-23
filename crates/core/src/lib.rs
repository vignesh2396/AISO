//! Core domain types, configuration and shared errors for AISO.
//!
//! This crate is intentionally dependency-light: it is the vocabulary that
//! every other crate speaks, so it must not pull in platform or storage code.

pub mod config;

pub use config::{Config, ConfigError, default_data_dir, default_db_path};
