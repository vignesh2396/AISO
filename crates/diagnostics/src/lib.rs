//! Catalog-driven, read-only diagnostics for AISO.
//!
//! Diagnostics are deliberately separate from optimization actions. A
//! diagnostic may collect evidence, but it cannot change the operating system
//! and it cannot become an optimizer action by accident. The catalog is data,
//! while implementations are explicitly registered Rust modules.

mod system_health;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use system_health::SystemHealthDiagnostic;

const CATALOG_JSON: &str = include_str!("../catalog/diagnostics.json");

/// Current catalog schema version.
pub const CATALOG_VERSION: u32 = 1;

/// Diagnostic categories exposed to users.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticCategory {
    /// Machine-wide operating-system and hardware observations.
    System,
    /// Storage and filesystem observations.
    Storage,
    /// Workload and application observations.
    Workload,
    /// Battery and power observations.
    Power,
    /// Network observations. Not enabled by the offline core yet.
    Network,
    /// Security posture observations. Not enabled by the first catalog slice.
    Security,
}

/// Capabilities a diagnostic may require.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticCapability {
    /// Reads local state without changing it.
    ReadOnly,
    /// Makes network requests. Requires a separately enabled plugin boundary.
    Network,
    /// Calls an external provider API. Requires explicit provider consent.
    ExternalApi,
}

impl DiagnosticCapability {
    /// Capabilities available to the offline core.
    pub fn allowed_in_core(self) -> bool {
        matches!(self, Self::ReadOnly)
    }
}

/// The expected JSON type for a module option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticValueType {
    String,
    Integer,
    Boolean,
}

impl DiagnosticValueType {
    fn matches(self, value: &Value) -> bool {
        match self {
            Self::String => value.is_string(),
            Self::Integer => value.as_i64().is_some() || value.as_u64().is_some(),
            Self::Boolean => value.is_boolean(),
        }
    }
}

/// One user-configurable diagnostic option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticOption {
    /// Stable option name passed in the options object.
    pub name: String,
    /// User-facing explanation.
    pub description: String,
    /// Expected JSON type.
    pub value_type: DiagnosticValueType,
    /// Whether the option must be supplied.
    #[serde(default)]
    pub required: bool,
}

/// Catalog metadata for one diagnostic implementation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticDescriptor {
    /// Stable identifier used by the CLI, UI and persisted records.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Catalog category.
    pub category: DiagnosticCategory,
    /// What the diagnostic observes.
    pub description: String,
    /// Primary input kind, such as `machine`, `process` or `path`.
    pub primary_input: String,
    /// Supported options.
    #[serde(default)]
    pub options: Vec<DiagnosticOption>,
    /// Required capabilities.
    pub capabilities: Vec<DiagnosticCapability>,
    /// Maximum expected runtime in milliseconds.
    pub timeout_ms: u64,
    /// Internal implementation key. This is not executable code from the
    /// catalog; it is matched against an explicitly registered Rust module.
    pub implementation: String,
}

/// Versioned diagnostic catalog loaded from JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticCatalog {
    /// Catalog schema version.
    pub version: u32,
    /// Diagnostic descriptors.
    pub diagnostics: Vec<DiagnosticDescriptor>,
}

impl DiagnosticCatalog {
    /// Parses and validates a catalog document.
    pub fn from_json_str(raw: &str) -> Result<Self, DiagnosticError> {
        let catalog: Self = serde_json::from_str(raw)?;
        catalog.validate()?;
        Ok(catalog)
    }

    /// Loads the built-in catalog shipped with AISO.
    pub fn builtin() -> Result<Self, DiagnosticError> {
        Self::from_json_str(CATALOG_JSON)
    }

    /// Validates schema and safety invariants before registration.
    pub fn validate(&self) -> Result<(), DiagnosticError> {
        if self.version != CATALOG_VERSION {
            return Err(DiagnosticError::InvalidCatalog(format!(
                "unsupported catalog version {}; expected {CATALOG_VERSION}",
                self.version
            )));
        }
        if self.diagnostics.is_empty() {
            return Err(DiagnosticError::InvalidCatalog(
                "catalog must contain at least one diagnostic".to_string(),
            ));
        }

        let mut ids = std::collections::BTreeSet::new();
        for descriptor in &self.diagnostics {
            validate_descriptor(descriptor)?;
            if !ids.insert(descriptor.id.clone()) {
                return Err(DiagnosticError::InvalidCatalog(format!(
                    "duplicate diagnostic id `{}`",
                    descriptor.id
                )));
            }
        }
        Ok(())
    }
}

fn validate_descriptor(descriptor: &DiagnosticDescriptor) -> Result<(), DiagnosticError> {
    if descriptor.id.trim().is_empty()
        || descriptor.name.trim().is_empty()
        || descriptor.description.trim().is_empty()
        || descriptor.primary_input.trim().is_empty()
        || descriptor.implementation.trim().is_empty()
    {
        return Err(DiagnosticError::InvalidCatalog(
            "diagnostic identifiers, descriptions, inputs and implementations must not be empty"
                .to_string(),
        ));
    }
    if descriptor.timeout_ms == 0 {
        return Err(DiagnosticError::InvalidCatalog(format!(
            "diagnostic `{}` must have a positive timeout",
            descriptor.id
        )));
    }

    let mut option_names = std::collections::BTreeSet::new();
    for option in &descriptor.options {
        if option.name.trim().is_empty() || option.description.trim().is_empty() {
            return Err(DiagnosticError::InvalidCatalog(format!(
                "diagnostic `{}` has an empty option name or description",
                descriptor.id
            )));
        }
        if !option_names.insert(option.name.clone()) {
            return Err(DiagnosticError::InvalidCatalog(format!(
                "diagnostic `{}` has duplicate option `{}`",
                descriptor.id, option.name
            )));
        }
    }

    if descriptor
        .capabilities
        .iter()
        .any(|capability| !capability.allowed_in_core())
    {
        return Err(DiagnosticError::ForbiddenCapability(descriptor.id.clone()));
    }
    Ok(())
}

/// Result status reported by a diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticStatus {
    Ok,
    Warning,
    Error,
}

/// Structured output from one diagnostic run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticResult {
    /// Stable diagnostic identifier.
    pub diagnostic_id: String,
    /// Overall result status.
    pub status: DiagnosticStatus,
    /// Short human-readable summary.
    pub summary: String,
    /// Capture timestamp in Unix milliseconds.
    pub observed_at_ms: i64,
    /// Measured execution duration.
    pub duration_ms: u64,
    /// Structured diagnostic data.
    pub details: Value,
}

/// Errors raised by catalog validation or diagnostic execution.
#[derive(Debug, thiserror::Error)]
pub enum DiagnosticError {
    /// The catalog JSON was malformed.
    #[error("invalid diagnostic catalog JSON: {0}")]
    CatalogJson(#[from] serde_json::Error),
    /// The catalog violated a schema or safety invariant.
    #[error("invalid diagnostic catalog: {0}")]
    InvalidCatalog(String),
    /// A catalog entry asks for a capability unavailable to the offline core.
    #[error("diagnostic `{0}` requires a capability unavailable to the offline core")]
    ForbiddenCapability(String),
    /// The caller requested an unknown module.
    #[error("unknown diagnostic `{0}`")]
    UnknownDiagnostic(String),
    /// A catalog entry has no registered Rust implementation.
    #[error("diagnostic `{0}` has no registered implementation")]
    NotImplemented(String),
    /// A Rust implementation does not match the catalog implementation key.
    #[error(
        "diagnostic implementation key mismatch for `{diagnostic_id}`: expected `{expected}`, got `{actual}`"
    )]
    ImplementationMismatch {
        diagnostic_id: String,
        expected: String,
        actual: String,
    },
    /// Options must be represented as a JSON object.
    #[error("diagnostic options must be a JSON object")]
    OptionsMustBeObject,
    /// The caller supplied an option not present in the descriptor.
    #[error("diagnostic `{diagnostic_id}` does not support option `{option}`")]
    UnknownOption {
        diagnostic_id: String,
        option: String,
    },
    /// A required option was omitted.
    #[error("diagnostic `{diagnostic_id}` requires option `{option}`")]
    MissingOption {
        diagnostic_id: String,
        option: String,
    },
    /// An option had the wrong JSON type.
    #[error(
        "diagnostic `{diagnostic_id}` option `{option}` has the wrong type; expected {expected:?}"
    )]
    InvalidOptionType {
        diagnostic_id: String,
        option: String,
        expected: DiagnosticValueType,
    },
    /// A module implementation failed while collecting evidence.
    #[error("diagnostic execution failed: {0}")]
    Execution(String),
}

/// Explicit implementation contract for a catalog entry.
pub trait DiagnosticModule: Send + Sync {
    /// Catalog descriptor for this implementation.
    fn descriptor(&self) -> &DiagnosticDescriptor;

    /// Stable implementation key matched against the catalog.
    fn implementation_key(&self) -> &'static str;

    /// Executes a read-only diagnostic with validated options.
    fn run(&self, options: &Value) -> Result<DiagnosticResult, DiagnosticError>;
}

/// Registry that binds catalog metadata to explicitly registered Rust modules.
pub struct DiagnosticRegistry {
    descriptors: BTreeMap<String, DiagnosticDescriptor>,
    modules: BTreeMap<String, Box<dyn DiagnosticModule>>,
}

impl DiagnosticRegistry {
    /// Creates an empty registry from a validated catalog.
    pub fn from_catalog(catalog: DiagnosticCatalog) -> Result<Self, DiagnosticError> {
        catalog.validate()?;
        Ok(Self {
            descriptors: catalog
                .diagnostics
                .into_iter()
                .map(|descriptor| (descriptor.id.clone(), descriptor))
                .collect(),
            modules: BTreeMap::new(),
        })
    }

    /// Creates the built-in registry and binds all shipped implementations.
    pub fn builtin() -> Result<Self, DiagnosticError> {
        let mut registry = Self::from_catalog(DiagnosticCatalog::builtin()?)?;
        let descriptor = registry
            .descriptor("system.health")
            .cloned()
            .ok_or_else(|| DiagnosticError::UnknownDiagnostic("system.health".to_string()))?;
        registry.register(Box::new(SystemHealthDiagnostic::new(descriptor)))?;
        Ok(registry)
    }

    /// Registers one explicit Rust implementation for a catalog entry.
    pub fn register(&mut self, module: Box<dyn DiagnosticModule>) -> Result<(), DiagnosticError> {
        let descriptor = module.descriptor();
        let id = descriptor.id.clone();
        let implementation_key = module.implementation_key();
        let catalog_descriptor = self
            .descriptors
            .get(&id)
            .ok_or_else(|| DiagnosticError::UnknownDiagnostic(id.clone()))?;
        if descriptor != catalog_descriptor {
            return Err(DiagnosticError::InvalidCatalog(format!(
                "implementation descriptor for `{}` does not match the catalog",
                id
            )));
        }
        if implementation_key != descriptor.implementation {
            return Err(DiagnosticError::ImplementationMismatch {
                diagnostic_id: id,
                expected: descriptor.implementation.clone(),
                actual: implementation_key.to_string(),
            });
        }
        if self.modules.insert(id.clone(), module).is_some() {
            return Err(DiagnosticError::InvalidCatalog(format!(
                "duplicate implementation for `{id}`"
            )));
        }
        Ok(())
    }

    /// Returns catalog descriptors in stable id order.
    pub fn descriptors(&self) -> Vec<&DiagnosticDescriptor> {
        self.descriptors.values().collect()
    }

    /// Returns one descriptor.
    pub fn descriptor(&self, id: &str) -> Option<&DiagnosticDescriptor> {
        self.descriptors.get(id)
    }

    /// Executes a registered diagnostic after validating its options.
    pub fn run(&self, id: &str, options: &Value) -> Result<DiagnosticResult, DiagnosticError> {
        let descriptor = self
            .descriptors
            .get(id)
            .ok_or_else(|| DiagnosticError::UnknownDiagnostic(id.to_string()))?;
        validate_options(descriptor, options)?;
        let module = self
            .modules
            .get(id)
            .ok_or_else(|| DiagnosticError::NotImplemented(id.to_string()))?;
        module.run(options)
    }
}

fn validate_options(
    descriptor: &DiagnosticDescriptor,
    options: &Value,
) -> Result<(), DiagnosticError> {
    let object = options
        .as_object()
        .ok_or(DiagnosticError::OptionsMustBeObject)?;

    for key in object.keys() {
        let option = descriptor
            .options
            .iter()
            .find(|option| option.name == *key)
            .ok_or_else(|| DiagnosticError::UnknownOption {
                diagnostic_id: descriptor.id.clone(),
                option: key.clone(),
            })?;
        if !option.value_type.matches(&object[key]) {
            return Err(DiagnosticError::InvalidOptionType {
                diagnostic_id: descriptor.id.clone(),
                option: key.clone(),
                expected: option.value_type,
            });
        }
    }
    for option in &descriptor.options {
        if option.required && !object.contains_key(&option.name) {
            return Err(DiagnosticError::MissingOption {
                diagnostic_id: descriptor.id.clone(),
                option: option.name.clone(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct TestModule {
        descriptor: DiagnosticDescriptor,
    }

    impl DiagnosticModule for TestModule {
        fn descriptor(&self) -> &DiagnosticDescriptor {
            &self.descriptor
        }

        fn implementation_key(&self) -> &'static str {
            "test"
        }

        fn run(&self, _options: &Value) -> Result<DiagnosticResult, DiagnosticError> {
            Ok(DiagnosticResult {
                diagnostic_id: self.descriptor.id.clone(),
                status: DiagnosticStatus::Ok,
                summary: "test result".to_string(),
                observed_at_ms: 1,
                duration_ms: 0,
                details: json!({"ok": true}),
            })
        }
    }

    fn test_descriptor() -> DiagnosticDescriptor {
        DiagnosticDescriptor {
            id: "test.module".to_string(),
            name: "Test module".to_string(),
            category: DiagnosticCategory::System,
            description: "test".to_string(),
            primary_input: "machine".to_string(),
            options: vec![DiagnosticOption {
                name: "count".to_string(),
                description: "count".to_string(),
                value_type: DiagnosticValueType::Integer,
                required: true,
            }],
            capabilities: vec![DiagnosticCapability::ReadOnly],
            timeout_ms: 1000,
            implementation: "test".to_string(),
        }
    }

    #[test]
    fn builtin_catalog_contains_system_health() {
        let registry = DiagnosticRegistry::builtin().expect("catalog");
        let descriptor = registry.descriptor("system.health").expect("descriptor");
        assert_eq!(descriptor.category, DiagnosticCategory::System);
        assert_eq!(
            descriptor.capabilities,
            vec![DiagnosticCapability::ReadOnly]
        );
    }

    #[test]
    fn registry_binds_catalog_entry_to_explicit_implementation() {
        let descriptor = test_descriptor();
        let catalog = DiagnosticCatalog {
            version: CATALOG_VERSION,
            diagnostics: vec![descriptor.clone()],
        };
        let mut registry = DiagnosticRegistry::from_catalog(catalog).expect("registry");
        registry
            .register(Box::new(TestModule { descriptor }))
            .expect("register");

        let result = registry.run("test.module", &json!({"count": 2}));
        assert_eq!(result.expect("run").details, json!({"ok": true}));
    }

    #[test]
    fn options_are_typed_and_unknown_options_are_rejected() {
        let descriptor = test_descriptor();
        let catalog = DiagnosticCatalog {
            version: CATALOG_VERSION,
            diagnostics: vec![descriptor.clone()],
        };
        let mut registry = DiagnosticRegistry::from_catalog(catalog).expect("registry");
        registry
            .register(Box::new(TestModule { descriptor }))
            .expect("register");

        assert!(matches!(
            registry.run("test.module", &json!({})),
            Err(DiagnosticError::MissingOption { .. })
        ));
        assert!(matches!(
            registry.run("test.module", &json!({"count": "2"})),
            Err(DiagnosticError::InvalidOptionType { .. })
        ));
        assert!(matches!(
            registry.run("test.module", &json!({"count": 2, "extra": true})),
            Err(DiagnosticError::UnknownOption { .. })
        ));
    }

    #[test]
    fn catalog_rejects_duplicate_ids_and_network_capability() {
        let mut descriptor = test_descriptor();
        let duplicate = descriptor.clone();
        let catalog = DiagnosticCatalog {
            version: CATALOG_VERSION,
            diagnostics: vec![descriptor.clone(), duplicate],
        };
        assert!(matches!(
            catalog.validate(),
            Err(DiagnosticError::InvalidCatalog(_))
        ));

        descriptor.capabilities = vec![DiagnosticCapability::Network];
        let catalog = DiagnosticCatalog {
            version: CATALOG_VERSION,
            diagnostics: vec![descriptor],
        };
        assert!(matches!(
            catalog.validate(),
            Err(DiagnosticError::ForbiddenCapability(_))
        ));
    }
}
