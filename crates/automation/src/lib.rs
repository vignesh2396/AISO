//! Adaptive automation for AISO.
//!
//! Chooses an optimization profile from the current context (hardware,
//! workload, battery, thermals, user preferences), switches only when the
//! cooldown allows it, measures the outcome, and rolls back automatically on a
//! regression. The safety controller remains authoritative: this crate only
//! proposes profiles, and the executor re-validates every concrete action.
//!
//! Everything is simulation-first. [`SimulatedTarget`] is the only target
//! shipped today; a real target requires explicit authorization.

pub mod engine;
pub mod history;
pub mod profile;
pub mod simulation;

pub use engine::{
    AutomationAction, AutomationConfig, AutomationDecision, AutomationEngine, AutomationError,
    AutomationTarget,
};
pub use history::{HistoryError, load_recent_decisions, persist_decision};
pub use profile::{HardwareClass, Observation, ProfileDecision, UserPreferences, choose_profile};
pub use simulation::SimulatedTarget;
