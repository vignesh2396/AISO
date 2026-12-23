//! Versioned linear workload model, trained offline in Python.
//!
//! The model is a multinomial logistic regression exported as JSON by
//! `intelligence/src/aiso_intelligence/train_workload.py`. JSON is untrusted
//! input: every field is validated before any prediction is made.

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::classifier::WorkloadCategory;
use crate::features::{FEATURE_NAMES, WorkloadFeatures};

/// Only this schema version is understood by this build.
pub const SUPPORTED_SCHEMA_VERSION: u32 = 1;

/// The model shipped with the binary. Retraining requires a rebuild (or
/// loading a newer file at runtime with [`WorkloadModel::load_from_path`]).
pub const EMBEDDED_WORKLOAD_MODEL: &str =
    include_str!("../../../intelligence/models/workload_logistic.json");

/// Multinomial logistic-regression model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkloadModel {
    /// Export format version.
    pub schema_version: u32,
    /// When the model was trained (informational).
    #[serde(default)]
    pub trained_at: String,
    /// Where the training data came from (e.g. "synthetic").
    #[serde(default)]
    pub training_data: String,
    /// Feature order used by the weight columns.
    pub feature_names: Vec<String>,
    /// Class label per weight row.
    pub classes: Vec<String>,
    /// Weight matrix: `classes × feature_names`.
    pub weights: Vec<Vec<f32>>,
    /// Bias per class.
    pub bias: Vec<f32>,
    /// Training metrics (informational, untrusted display data).
    #[serde(default)]
    pub metrics: serde_json::Value,
}

/// Outcome of one model prediction.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelPrediction {
    /// Most likely category.
    pub category: WorkloadCategory,
    /// Probability of that category.
    pub confidence: f32,
    /// Probability per known category.
    pub scores: Vec<(WorkloadCategory, f32)>,
}

/// Errors raised while loading or applying a model.
#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    /// The JSON document could not be parsed.
    #[error("model JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    /// The file could not be read.
    #[error("model file could not be read: {0}")]
    Io(#[from] std::io::Error),
    /// The model was exported by an incompatible version.
    #[error("unsupported model schema version: {0}")]
    UnsupportedSchema(u32),
    /// A required section is empty.
    #[error("model has no {0}")]
    Empty(&'static str),
    /// A feature name is not part of the canonical contract.
    #[error("unknown feature in model: {0}")]
    UnknownFeature(String),
    /// A feature appears twice in the model.
    #[error("duplicate feature in model: {0}")]
    DuplicateFeature(String),
    /// A class label is not a known workload category.
    #[error("unknown class in model: {0}")]
    UnknownClass(String),
    /// The class `unknown` must never be a model output.
    #[error("model must not contain the reserved class: unknown")]
    ReservedClass,
    /// Shapes of weights, bias, classes and features disagree.
    #[error("model shape mismatch: {0}")]
    Shape(String),
    /// Weights or bias contain NaN or infinity.
    #[error("model contains non-finite parameters")]
    NonFinite,
}

impl WorkloadModel {
    /// Parses and validates a model document.
    pub fn from_json(raw: &str) -> Result<Self, ModelError> {
        let model: Self = serde_json::from_str(raw)?;
        model.validate()?;
        Ok(model)
    }

    /// Loads the model embedded at build time.
    pub fn load_embedded() -> Result<Self, ModelError> {
        Self::from_json(EMBEDDED_WORKLOAD_MODEL)
    }

    /// Loads and validates a model from disk (for retrained models).
    pub fn load_from_path(path: impl AsRef<Path>) -> Result<Self, ModelError> {
        let raw = std::fs::read_to_string(path)?;
        Self::from_json(&raw)
    }

    /// Checks every invariant the runtime relies on.
    pub fn validate(&self) -> Result<(), ModelError> {
        if self.schema_version != SUPPORTED_SCHEMA_VERSION {
            return Err(ModelError::UnsupportedSchema(self.schema_version));
        }
        if self.feature_names.is_empty() {
            return Err(ModelError::Empty("feature names"));
        }
        if self.classes.is_empty() {
            return Err(ModelError::Empty("classes"));
        }
        if self.weights.len() != self.classes.len() || self.bias.len() != self.classes.len() {
            return Err(ModelError::Shape(format!(
                "{} classes, {} weight rows, {} biases",
                self.classes.len(),
                self.weights.len(),
                self.bias.len()
            )));
        }

        let mut seen = HashSet::new();
        for name in &self.feature_names {
            if !FEATURE_NAMES.contains(&name.as_str()) {
                return Err(ModelError::UnknownFeature(name.clone()));
            }
            if !seen.insert(name.as_str()) {
                return Err(ModelError::DuplicateFeature(name.clone()));
            }
        }

        for (index, class) in self.classes.iter().enumerate() {
            match WorkloadCategory::from_label(class) {
                Some(WorkloadCategory::Unknown) => return Err(ModelError::ReservedClass),
                Some(_) => {}
                None => return Err(ModelError::UnknownClass(class.clone())),
            }
            let row = &self.weights[index];
            if row.len() != self.feature_names.len() {
                return Err(ModelError::Shape(format!(
                    "class {class} has {} weights for {} features",
                    row.len(),
                    self.feature_names.len()
                )));
            }
            if !row.iter().all(|weight| weight.is_finite()) || !self.bias[index].is_finite() {
                return Err(ModelError::NonFinite);
            }
        }
        Ok(())
    }

    /// Predicts a workload category for extracted features.
    pub fn predict(&self, features: &WorkloadFeatures) -> Result<ModelPrediction, ModelError> {
        let vector = self
            .feature_names
            .iter()
            .map(|name| {
                features
                    .get(name)
                    .ok_or_else(|| ModelError::UnknownFeature(name.clone()))
            })
            .collect::<Result<Vec<f32>, _>>()?;

        let logits: Vec<f32> = self
            .weights
            .iter()
            .zip(&self.bias)
            .map(|(row, bias)| {
                row.iter()
                    .zip(&vector)
                    .map(|(weight, value)| weight * value)
                    .sum::<f32>()
                    + bias
            })
            .collect();

        let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let exponentials: Vec<f32> = logits.iter().map(|logit| (logit - max).exp()).collect();
        let total: f32 = exponentials.iter().sum();
        if !total.is_finite() || total <= 0.0 {
            return Err(ModelError::NonFinite);
        }

        let probabilities: Vec<f32> = exponentials.iter().map(|value| value / total).collect();
        let best = probabilities
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(index, _)| index)
            .unwrap_or(0);
        let category = WorkloadCategory::from_label(&self.classes[best])
            .ok_or_else(|| ModelError::UnknownClass(self.classes[best].clone()))?;

        let scores = self
            .classes
            .iter()
            .zip(&probabilities)
            .filter_map(|(label, probability)| {
                WorkloadCategory::from_label(label).map(|category| (category, *probability))
            })
            .collect();

        Ok(ModelPrediction {
            category,
            confidence: probabilities[best],
            scores,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toy_model() -> WorkloadModel {
        WorkloadModel {
            schema_version: SUPPORTED_SCHEMA_VERSION,
            trained_at: "test".into(),
            training_data: "synthetic".into(),
            feature_names: vec!["cpu_usage".into(), "memory_pressure".into()],
            classes: vec!["idle".into(), "gaming".into()],
            weights: vec![vec![-4.0, -2.0], vec![4.0, 2.0]],
            bias: vec![2.0, 0.0],
            metrics: serde_json::json!({}),
        }
    }

    fn features(cpu: f32) -> WorkloadFeatures {
        WorkloadFeatures {
            cpu_usage: cpu,
            memory_pressure: cpu,
            process_count: 0.5,
            top_process_cpu: 0.0,
            disk_activity: 0.0,
            on_battery: 0.0,
            battery_level: 1.0,
            thermal: 0.5,
        }
    }

    #[test]
    fn embedded_model_is_valid() {
        let model = WorkloadModel::load_embedded().expect("embedded model");
        model.validate().expect("valid");
        assert!(!model.classes.is_empty());
    }

    #[test]
    fn predicts_the_dominant_class() {
        let model = toy_model();
        let idle = model.predict(&features(0.0)).expect("predict");
        let gaming = model.predict(&features(1.0)).expect("predict");

        assert_eq!(idle.category, WorkloadCategory::Idle);
        assert_eq!(gaming.category, WorkloadCategory::Gaming);
        assert!(gaming.confidence > idle.confidence);
        let sum: f32 = gaming.scores.iter().map(|(_, p)| p).sum();
        assert!((sum - 1.0).abs() < 1e-5);
    }

    #[test]
    fn rejects_wrong_schema_version() {
        let mut model = toy_model();
        model.schema_version = 99;
        assert!(matches!(
            model.validate(),
            Err(ModelError::UnsupportedSchema(99))
        ));
    }

    #[test]
    fn rejects_unknown_feature() {
        let mut model = toy_model();
        model.feature_names = vec!["gpu_usage".into()];
        assert!(matches!(
            model.validate(),
            Err(ModelError::UnknownFeature(_))
        ));
    }

    #[test]
    fn rejects_duplicate_feature() {
        let mut model = toy_model();
        model.feature_names = vec!["cpu_usage".into(), "cpu_usage".into()];
        assert!(matches!(
            model.validate(),
            Err(ModelError::DuplicateFeature(_))
        ));
    }

    #[test]
    fn rejects_reserved_unknown_class() {
        let mut model = toy_model();
        model.classes = vec!["idle".into(), "unknown".into()];
        assert!(matches!(model.validate(), Err(ModelError::ReservedClass)));
    }

    #[test]
    fn rejects_shape_mismatch() {
        let mut model = toy_model();
        model.weights[0].push(1.0);
        assert!(matches!(model.validate(), Err(ModelError::Shape(_))));
    }

    #[test]
    fn rejects_non_finite_weights() {
        let mut model = toy_model();
        model.weights[0][0] = f32::NAN;
        assert!(matches!(model.validate(), Err(ModelError::NonFinite)));
    }

    #[test]
    fn rejects_empty_sections() {
        let mut model = toy_model();
        model.classes.clear();
        assert!(matches!(
            model.validate(),
            Err(ModelError::Empty("classes"))
        ));
    }

    #[test]
    fn rejects_garbage_json() {
        assert!(matches!(
            WorkloadModel::from_json("not json"),
            Err(ModelError::Json(_))
        ));
    }
}
