//! Thin, safe wrappers around the Windows APIs AISO relies on.
//!
//! Every function degrades to `None` when the platform or the OS refuses the
//! call. Nothing in this crate changes system state.

pub mod power;

pub use power::{
    PowerScheme, PowerSchemeError, PowerStatus, active_power_scheme, power_scheme_for,
    power_status, set_power_scheme,
};
