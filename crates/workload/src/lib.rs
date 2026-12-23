//! Workload intelligence for AISO.
//!
//! Pipeline: [`WorkloadFeatures::extract`] normalizes a telemetry snapshot,
//! [`WorkloadClassifier`] maps it to a [`WorkloadCategory`] with a confidence,
//! and low-confidence results become [`WorkloadCategory::Unknown`] instead of
//! a guess. No optimization may depend on a prediction that was not validated.

pub mod classifier;
pub mod features;
pub mod model;

pub use classifier::{
    MIN_MODEL_CONFIDENCE, PredictionSource, WorkloadCategory, WorkloadClassifier,
    WorkloadPrediction, rule_based,
};
pub use features::{FEATURE_NAMES, WorkloadFeatures};
pub use model::{ModelError, ModelPrediction, WorkloadModel};
