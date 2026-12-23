//! Controlled strategy discovery for AISO.
//!
//! Discovery never writes code. Candidates are parameter combinations drawn
//! from reviewed [`StrategyTemplate`]s over already-registered actions, are
//! evaluated offline, and move through
//! `experimental -> validated -> active` (or `rejected`) only with evidence
//! and explicit human approval. The safety controller is untouched: a
//! promoted strategy still has to pass it at execution time.

pub mod persistence;
pub mod registry;
pub mod template;

pub use persistence::{DiscoveryStoreError, load_latest_registry, save_registry};
pub use registry::{
    DiscoveryError, DiscoveryRegistry, Evidence, PromotionCriteria, StrategyRecord, StrategyState,
    Transition, ValidationOutcome,
};
pub use template::{
    CandidateStrategy, DiscoveryTemplateError, StrategyTemplate, generate_candidates,
};
