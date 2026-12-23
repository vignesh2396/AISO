//! Workload categories, the model-backed classifier and the rule baseline.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::features::WorkloadFeatures;
use crate::model::{ModelError, WorkloadModel};

/// Coarse workload categories. `Unknown` is a decision outcome, never a model
/// class: it means "do not act on this prediction".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkloadCategory {
    /// Nothing meaningful running.
    Idle,
    /// Web browsing.
    Browsing,
    /// Coding, builds, terminals.
    Development,
    /// Documents, spreadsheets, mail.
    Office,
    /// Video calls and chat.
    Meeting,
    /// Games or other sustained GPU/CPU workloads.
    Gaming,
    /// Audio/video playback.
    Media,
    /// Disk-heavy background work.
    Background,
    /// Several things at once.
    Mixed,
    /// Not enough evidence to decide.
    Unknown,
}

impl WorkloadCategory {
    /// All categories, in a stable order.
    pub const ALL: [Self; 10] = [
        Self::Idle,
        Self::Browsing,
        Self::Development,
        Self::Office,
        Self::Meeting,
        Self::Gaming,
        Self::Media,
        Self::Background,
        Self::Mixed,
        Self::Unknown,
    ];

    /// Stable label used in JSON and the database.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Browsing => "browsing",
            Self::Development => "development",
            Self::Office => "office",
            Self::Meeting => "meeting",
            Self::Gaming => "gaming",
            Self::Media => "media",
            Self::Background => "background",
            Self::Mixed => "mixed",
            Self::Unknown => "unknown",
        }
    }

    /// Parses a stored label.
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|category| category.as_str() == label)
    }
}

/// Where a prediction came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PredictionSource {
    /// Deterministic intensity heuristics.
    RuleBased,
    /// The trained linear model.
    Model,
    /// An explicit user correction.
    UserCorrection,
}

/// A workload prediction with its confidence and a human-readable reason.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkloadPrediction {
    /// Predicted category.
    pub category: WorkloadCategory,
    /// 0.0-1.0 confidence.
    pub confidence: f32,
    /// Which mechanism produced it.
    pub source: PredictionSource,
    /// Why (short, evidence-referenced).
    pub explanation: String,
}

/// Minimum model probability before a label is trusted.
pub const MIN_MODEL_CONFIDENCE: f32 = 0.5;

/// Model-backed classifier with user corrections and an unknown threshold.
pub struct WorkloadClassifier {
    model: WorkloadModel,
    corrections: HashMap<String, WorkloadCategory>,
    min_confidence: f32,
}

impl WorkloadClassifier {
    /// Creates a classifier around a validated model.
    pub fn new(model: WorkloadModel) -> Self {
        Self {
            model,
            corrections: HashMap::new(),
            min_confidence: MIN_MODEL_CONFIDENCE,
        }
    }

    /// Overrides the confidence threshold (clamped to `0.0..=1.0`).
    pub fn with_min_confidence(mut self, min_confidence: f32) -> Self {
        self.min_confidence = if min_confidence.is_finite() {
            min_confidence.clamp(0.0, 1.0)
        } else {
            MIN_MODEL_CONFIDENCE
        };
        self
    }

    /// The model in use.
    pub fn model(&self) -> &WorkloadModel {
        &self.model
    }

    /// Records a user correction for an executable (case-insensitive).
    pub fn correct(&mut self, executable: &str, category: WorkloadCategory) {
        self.corrections
            .insert(executable.to_ascii_lowercase(), category);
    }

    /// Current corrections.
    pub fn corrections(&self) -> &HashMap<String, WorkloadCategory> {
        &self.corrections
    }

    /// Classifies features with the model, degrading to `Unknown` when the
    /// evidence is too weak.
    pub fn classify(&self, features: &WorkloadFeatures) -> Result<WorkloadPrediction, ModelError> {
        let prediction = self.model.predict(features)?;
        if prediction.confidence < self.min_confidence {
            return Ok(WorkloadPrediction {
                category: WorkloadCategory::Unknown,
                confidence: prediction.confidence,
                source: PredictionSource::Model,
                explanation: format!(
                    "low confidence ({:.2}) for best guess {}",
                    prediction.confidence,
                    prediction.category.as_str()
                ),
            });
        }
        Ok(WorkloadPrediction {
            category: prediction.category,
            confidence: prediction.confidence,
            source: PredictionSource::Model,
            explanation: format!(
                "model probability {:.2} for {}",
                prediction.confidence,
                prediction.category.as_str()
            ),
        })
    }

    /// Classifies with a known executable identity: a user correction wins
    /// over the model.
    pub fn classify_app(
        &self,
        features: &WorkloadFeatures,
        executable: Option<&str>,
    ) -> Result<WorkloadPrediction, ModelError> {
        if let Some(executable) = executable
            && let Some(category) = self.corrections.get(&executable.to_ascii_lowercase())
        {
            return Ok(WorkloadPrediction {
                category: *category,
                confidence: 1.0,
                source: PredictionSource::UserCorrection,
                explanation: format!("user correction for {executable}"),
            });
        }
        self.classify(features)
    }
}

/// Deterministic intensity-only baseline.
///
/// Without foreground application identity these rules can only separate
/// activity levels, so the categories are coarse by construction. They exist
/// as a baseline for the learned model, not as the product classifier.
pub fn rule_based(features: &WorkloadFeatures) -> WorkloadPrediction {
    let (category, confidence, rule) = if features.cpu_usage < 0.05 && features.disk_activity < 0.10
    {
        (
            WorkloadCategory::Idle,
            0.90,
            "very low CPU and disk activity",
        )
    } else if features.disk_activity >= 0.5 && features.cpu_usage < 0.4 {
        (
            WorkloadCategory::Background,
            0.60,
            "disk-heavy with moderate CPU",
        )
    } else if features.cpu_usage >= 0.70 {
        (WorkloadCategory::Gaming, 0.50, "sustained high CPU")
    } else if features.cpu_usage >= 0.40 {
        (WorkloadCategory::Development, 0.45, "moderate-high CPU")
    } else if features.memory_pressure >= 0.60 {
        (
            WorkloadCategory::Meeting,
            0.35,
            "high memory pressure with light CPU",
        )
    } else if features.cpu_usage >= 0.15 {
        (WorkloadCategory::Browsing, 0.35, "light interactive CPU")
    } else {
        (WorkloadCategory::Mixed, 0.30, "no clear signal")
    };

    WorkloadPrediction {
        category,
        confidence,
        source: PredictionSource::RuleBased,
        explanation: format!("rule: {rule}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn features(cpu: f32, disk: f32) -> WorkloadFeatures {
        WorkloadFeatures {
            cpu_usage: cpu,
            memory_pressure: 0.3,
            process_count: 0.5,
            top_process_cpu: cpu,
            disk_activity: disk,
            on_battery: 0.0,
            battery_level: 1.0,
            thermal: 0.4,
        }
    }

    fn toy_model() -> WorkloadModel {
        WorkloadModel {
            schema_version: crate::model::SUPPORTED_SCHEMA_VERSION,
            trained_at: "test".into(),
            training_data: "synthetic".into(),
            feature_names: vec!["cpu_usage".into()],
            classes: vec!["idle".into(), "gaming".into()],
            weights: vec![vec![-4.0], vec![4.0]],
            bias: vec![0.0, 0.0],
            metrics: serde_json::json!({}),
        }
    }

    #[test]
    fn category_labels_roundtrip() {
        for category in WorkloadCategory::ALL {
            assert_eq!(
                WorkloadCategory::from_label(category.as_str()),
                Some(category)
            );
        }
        assert_eq!(WorkloadCategory::from_label("nonsense"), None);
    }

    #[test]
    fn rules_separate_activity_levels() {
        assert_eq!(
            rule_based(&features(0.01, 0.01)).category,
            WorkloadCategory::Idle
        );
        assert_eq!(
            rule_based(&features(0.80, 0.2)).category,
            WorkloadCategory::Gaming
        );
        assert_eq!(
            rule_based(&features(0.30, 0.9)).category,
            WorkloadCategory::Background
        );
    }

    #[test]
    fn low_confidence_model_degrades_to_unknown() {
        let classifier = WorkloadClassifier::new(toy_model()).with_min_confidence(0.99);
        let prediction = classifier.classify(&features(0.5, 0.0)).expect("classify");
        assert_eq!(prediction.category, WorkloadCategory::Unknown);
        assert_eq!(prediction.source, PredictionSource::Model);
    }

    #[test]
    fn confident_model_predicts_a_category() {
        let classifier = WorkloadClassifier::new(toy_model()).with_min_confidence(0.5);
        let prediction = classifier.classify(&features(1.0, 0.0)).expect("classify");
        assert_eq!(prediction.category, WorkloadCategory::Gaming);
        assert!(prediction.confidence > 0.5);
    }

    #[test]
    fn user_correction_overrides_the_model() {
        let mut classifier = WorkloadClassifier::new(toy_model());
        classifier.correct("Code.EXE", WorkloadCategory::Development);

        let prediction = classifier
            .classify_app(&features(0.0, 0.0), Some("code.exe"))
            .expect("classify");

        assert_eq!(prediction.category, WorkloadCategory::Development);
        assert_eq!(prediction.source, PredictionSource::UserCorrection);
        assert_eq!(prediction.confidence, 1.0);
    }

    #[test]
    fn uncorrected_app_falls_back_to_the_model() {
        let classifier = WorkloadClassifier::new(toy_model());
        let prediction = classifier
            .classify_app(&features(1.0, 0.0), Some("game.exe"))
            .expect("classify");
        assert_eq!(prediction.source, PredictionSource::Model);
    }
}
