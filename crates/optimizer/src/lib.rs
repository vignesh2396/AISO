//! Safe optimization engine for AISO.
//!
//! Flow: a [`Proposal`] is created from the [`ActionRegistry`], the
//! [`aiso_safety`] controller decides, and [`Optimizer::execute`] either refuses,
//! dry-runs, applies and verifies, or rolls back. Every attempt is written to
//! an [`AuditSink`] (the Second Brain in production).
//!
//! Nothing here modifies the operating system: the shipped actions tune
//! AISO's own observer and (for the power-plan action) only simulate the
//! change until real-system execution is separately authorized.

pub mod actions;
pub mod audit;
pub mod executor;
pub mod registry;

pub use actions::{
    DeferAnalysisAction, PowerPlanAction, PowerSchemeController, PowerSchemeState,
    SamplingIntervalAction, SimulatedPowerScheme,
};
pub use audit::{AuditEntry, AuditError, AuditSink, AuditStatus, InMemoryAudit, SqliteAudit};
pub use executor::{ExecutionReport, Optimizer, OptimizerError, Proposal, default_registry};
pub use registry::{
    ActionError, ActionOutcome, ActionRegistry, OptimizationAction, OptimizationState,
};
