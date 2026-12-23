//! Reviewed templates and bounded candidate generation.
//!
//! A template is the *only* way a candidate can exist: it names an approved
//! action, one parameter, and the finite set of values that parameter may
//! take. There is no code generation anywhere in this module.

use serde::{Deserialize, Serialize};

/// A reviewed parameter space over one approved action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrategyTemplate {
    /// Stable template id.
    pub id: String,
    /// Registered action this template tunes.
    pub action_id: String,
    /// Parameter name accepted by the action.
    pub parameter: String,
    /// Finite set of permitted values.
    pub allowed_values: Vec<serde_json::Value>,
}

impl StrategyTemplate {
    /// Creates a template.
    pub fn new(
        id: impl Into<String>,
        action_id: impl Into<String>,
        parameter: impl Into<String>,
        allowed_values: Vec<serde_json::Value>,
    ) -> Self {
        Self {
            id: id.into(),
            action_id: action_id.into(),
            parameter: parameter.into(),
            allowed_values,
        }
    }

    /// Checks the template is internally consistent.
    pub fn validate(&self) -> Result<(), DiscoveryTemplateError> {
        if self.id.trim().is_empty() || self.action_id.trim().is_empty() {
            return Err(DiscoveryTemplateError::EmptyIdentifier);
        }
        if self.parameter.trim().is_empty() {
            return Err(DiscoveryTemplateError::EmptyParameter);
        }
        if self.allowed_values.is_empty() {
            return Err(DiscoveryTemplateError::NoAllowedValues);
        }
        let mut seen = std::collections::BTreeSet::new();
        for value in &self.allowed_values {
            if !seen.insert(value.to_string()) {
                return Err(DiscoveryTemplateError::DuplicateValue(value.to_string()));
            }
        }
        Ok(())
    }

    /// Generates up to `max` candidates from this template.
    pub fn generate(&self, max: usize) -> Vec<CandidateStrategy> {
        self.allowed_values
            .iter()
            .take(max)
            .enumerate()
            .map(|(index, value)| CandidateStrategy {
                id: format!("{}#{}", self.id, index),
                template_id: self.id.clone(),
                action_id: self.action_id.clone(),
                params: serde_json::json!({ self.parameter.as_str(): value }),
            })
            .collect()
    }
}

/// One concrete, bounded strategy: an approved action plus fixed parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateStrategy {
    /// Stable candidate id.
    pub id: String,
    /// Template it came from.
    pub template_id: String,
    /// Approved action id.
    pub action_id: String,
    /// Parameters (all from the template's allowed values).
    pub params: serde_json::Value,
}

/// Errors raised while generating candidates.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DiscoveryTemplateError {
    /// Template or action id is blank.
    #[error("template and action ids must not be empty")]
    EmptyIdentifier,
    /// Parameter name is blank.
    #[error("template parameter must not be empty")]
    EmptyParameter,
    /// Template has no values to generate from.
    #[error("template has no allowed values")]
    NoAllowedValues,
    /// The same value is listed twice.
    #[error("duplicate template value: {0}")]
    DuplicateValue(String),
    /// The template targets an action that is not approved.
    #[error("action is not approved: {0}")]
    UnapprovedAction(String),
}

/// Generates bounded candidates from templates, keeping only approved actions.
///
/// Duplicate `(action, params)` combinations are dropped, so two templates can
/// never create the same executable strategy twice.
pub fn generate_candidates(
    templates: &[StrategyTemplate],
    approved_actions: &[String],
    max_per_template: usize,
) -> Result<Vec<CandidateStrategy>, DiscoveryTemplateError> {
    let mut seen = std::collections::BTreeSet::new();
    let mut candidates = Vec::new();

    for template in templates {
        template.validate()?;
        if !approved_actions
            .iter()
            .any(|action| action == &template.action_id)
        {
            return Err(DiscoveryTemplateError::UnapprovedAction(
                template.action_id.clone(),
            ));
        }
        for candidate in template.generate(max_per_template) {
            let key = format!("{}|{}", candidate.action_id, candidate.params);
            if seen.insert(key) {
                candidates.push(candidate);
            }
        }
    }
    Ok(candidates)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn approved() -> Vec<String> {
        vec![
            "no_action".to_string(),
            "self.sampling_interval".to_string(),
        ]
    }

    fn template() -> StrategyTemplate {
        StrategyTemplate::new(
            "sampling",
            "self.sampling_interval",
            "seconds",
            vec![json!(5), json!(10), json!(30)],
        )
    }

    #[test]
    fn generates_bounded_candidates_within_allowed_values() {
        let candidates = generate_candidates(&[template()], &approved(), 2).expect("generate");
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].params, json!({ "seconds": 5 }));
        assert_eq!(candidates[1].params, json!({ "seconds": 10 }));
        assert_eq!(candidates[0].template_id, "sampling");
        assert_eq!(candidates[0].action_id, "self.sampling_interval");
    }

    #[test]
    fn rejects_unapproved_actions() {
        let mut bad = template();
        bad.action_id = "system.disable_defender".to_string();
        assert_eq!(
            generate_candidates(&[bad], &approved(), 2).expect_err("must reject"),
            DiscoveryTemplateError::UnapprovedAction("system.disable_defender".to_string())
        );
    }

    #[test]
    fn rejects_invalid_templates() {
        let mut empty = template();
        empty.allowed_values.clear();
        assert_eq!(
            generate_candidates(&[empty], &approved(), 2).expect_err("must reject"),
            DiscoveryTemplateError::NoAllowedValues
        );

        let mut duplicate = template();
        duplicate.allowed_values = vec![json!(5), json!(5)];
        assert_eq!(
            generate_candidates(&[duplicate], &approved(), 2).expect_err("must reject"),
            DiscoveryTemplateError::DuplicateValue("5".to_string())
        );

        let mut blank = template();
        blank.parameter = "  ".to_string();
        assert_eq!(
            generate_candidates(&[blank], &approved(), 2).expect_err("must reject"),
            DiscoveryTemplateError::EmptyParameter
        );
    }

    #[test]
    fn deduplicates_identical_action_parameter_pairs() {
        let first =
            StrategyTemplate::new("a", "self.sampling_interval", "seconds", vec![json!(10)]);
        let second =
            StrategyTemplate::new("b", "self.sampling_interval", "seconds", vec![json!(10)]);

        let candidates = generate_candidates(&[first, second], &approved(), 1).expect("generate");

        assert_eq!(candidates.len(), 1);
    }
}
