//! Shared-schema validation and API-specific experiment input hardening.

use std::path::{Component, Path};

use jsonschema::Validator;
use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

use crate::store::ExecutionMode;

const EXPERIMENT_SCHEMA: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../schemas/experiment.schema.json"
));

/// One machine-readable experiment configuration violation.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ConfigViolation {
    /// JSON Pointer locating the rejected value, or `/` for the document root.
    pub path: String,
    /// Human-readable contract violation.
    pub message: String,
}

/// Experiment configuration validation failure.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// The checked-in schema cannot be parsed or compiled.
    #[error("invalid embedded experiment schema: {0}")]
    InvalidSchema(String),
    /// The submitted configuration violates the shared or control-plane contract.
    #[error("experiment config validation failed")]
    InvalidConfig(Vec<ConfigViolation>),
}

/// A configuration validated against the shared schema and API-specific path rules.
#[derive(Clone, Debug)]
pub struct ValidatedConfig {
    value: Value,
    execution_mode: ExecutionMode,
}

impl ValidatedConfig {
    /// Returns the validated shared-contract value.
    pub fn value(&self) -> &Value {
        &self.value
    }

    /// Consumes this wrapper and returns the validated shared-contract value.
    pub fn into_value(self) -> Value {
        self.value
    }

    /// Returns the validated runtime boundary.
    pub const fn execution_mode(&self) -> ExecutionMode {
        self.execution_mode
    }

    /// Returns the validated logical client count.
    pub fn num_clients(&self) -> usize {
        self.value
            .pointer("/data/num_clients")
            .and_then(Value::as_u64)
            .and_then(|value| usize::try_from(value).ok())
            .expect("the shared schema requires data.num_clients to fit usize")
    }

    /// Builds the runner input config with a control-plane-owned artifact directory.
    pub fn for_artifact_path(&self, artifact_path: &Path) -> Value {
        let mut value = self.value.clone();
        value["run"]["output_dir"] = Value::String(artifact_path.to_string_lossy().into_owned());
        value
    }
}

/// Reusable validator compiled from `schemas/experiment.schema.json`.
#[derive(Clone, Debug)]
pub struct ConfigValidator {
    validator: Validator,
}

impl ConfigValidator {
    /// Compiles the checked-in experiment schema.
    pub fn new() -> Result<Self, ConfigError> {
        let schema: Value = serde_json::from_str(EXPERIMENT_SCHEMA)
            .map_err(|error| ConfigError::InvalidSchema(error.to_string()))?;
        let validator = jsonschema::validator_for(&schema)
            .map_err(|error| ConfigError::InvalidSchema(error.to_string()))?;
        Ok(Self { validator })
    }

    /// Validates a submitted experiment configuration without mutating it.
    pub fn validate(&self, config: &Value) -> Result<ValidatedConfig, ConfigError> {
        let mut violations = self
            .validator
            .iter_errors(config)
            .map(|error| ConfigViolation {
                path: pointer_or_root(error.instance_path().as_str()),
                message: error.to_string(),
            })
            .collect::<Vec<_>>();

        validate_safe_name(config.pointer("/run/name"), "/run/name", &mut violations);
        validate_relative_path(
            config.pointer("/run/output_dir"),
            "/run/output_dir",
            &mut violations,
        );
        validate_relative_path(config.pointer("/data/root"), "/data/root", &mut violations);
        validate_secaggplus_semantics(config, &mut violations);

        violations
            .sort_by(|left, right| (&left.path, &left.message).cmp(&(&right.path, &right.message)));
        violations.dedup();
        if !violations.is_empty() {
            return Err(ConfigError::InvalidConfig(violations));
        }

        let execution_mode = match config.pointer("/execution/mode").and_then(Value::as_str) {
            Some("local-research") => ExecutionMode::LocalResearch,
            Some("flower-visible") => ExecutionMode::FlowerVisible,
            Some("flower-secaggplus") => ExecutionMode::FlowerSecaggplus,
            _ => unreachable!("the shared schema requires a supported execution.mode"),
        };
        Ok(ValidatedConfig {
            value: config.clone(),
            execution_mode,
        })
    }
}

/// Validates the public experiment display name.
pub fn validate_experiment_name(name: &str) -> Result<String, ConfigViolation> {
    if name == name.trim() && is_safe_name(name) {
        Ok(name.to_owned())
    } else {
        Err(ConfigViolation {
            path: "/name".to_owned(),
            message: "must contain 1-120 letters, digits, spaces, dots, underscores, or hyphens"
                .to_owned(),
        })
    }
}

fn pointer_or_root(pointer: &str) -> String {
    if pointer.is_empty() {
        "/".to_owned()
    } else {
        pointer.to_owned()
    }
}

fn validate_safe_name(value: Option<&Value>, path: &str, violations: &mut Vec<ConfigViolation>) {
    let Some(value) = value.and_then(Value::as_str) else {
        return;
    };
    if !is_safe_name(value) {
        violations.push(ConfigViolation {
            path: path.to_owned(),
            message: "must contain 1-120 letters, digits, spaces, dots, underscores, or hyphens"
                .to_owned(),
        });
    }
}

fn is_safe_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 120
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, ' ' | '.' | '_' | '-')
        })
}

fn validate_relative_path(
    value: Option<&Value>,
    path: &str,
    violations: &mut Vec<ConfigViolation>,
) {
    let Some(value) = value.and_then(Value::as_str) else {
        return;
    };
    let candidate = Path::new(value);
    if candidate.is_absolute()
        || candidate.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        violations.push(ConfigViolation {
            path: path.to_owned(),
            message: "must be a relative path without parent traversal".to_owned(),
        });
    }
}

fn validate_secaggplus_semantics(config: &Value, violations: &mut Vec<ConfigViolation>) {
    if config.pointer("/execution/mode").and_then(Value::as_str) != Some("flower-secaggplus") {
        return;
    }

    let Some(num_clients) = config.pointer("/data/num_clients").and_then(Value::as_u64) else {
        return;
    };
    let Some(client_fraction) = config
        .pointer("/training/client_fraction")
        .and_then(Value::as_f64)
    else {
        return;
    };
    let selected_clients = ((client_fraction * num_clients as f64).ceil() as u64)
        .max(2)
        .min(num_clients);
    if selected_clients < 3 {
        violations.push(ConfigViolation {
            path: "/training/client_fraction".to_owned(),
            message: "must select at least three clients for flower-secaggplus".to_owned(),
        });
    }

    let Some(num_shares) = config
        .pointer("/secaggplus/num_shares")
        .and_then(Value::as_u64)
    else {
        return;
    };
    if num_shares > selected_clients {
        violations.push(ConfigViolation {
            path: "/secaggplus/num_shares".to_owned(),
            message: format!("must not exceed the {selected_clients} clients selected per round"),
        });
    } else if num_shares < selected_clients && num_shares.is_multiple_of(2) {
        violations.push(ConfigViolation {
            path: "/secaggplus/num_shares".to_owned(),
            message: "must be odd when it is smaller than the selected-client count".to_owned(),
        });
    }

    if let Some(threshold) = config
        .pointer("/secaggplus/reconstruction_threshold")
        .and_then(Value::as_u64)
        && threshold >= num_shares
    {
        violations.push(ConfigViolation {
            path: "/secaggplus/reconstruction_threshold".to_owned(),
            message: "must be smaller than secaggplus.num_shares".to_owned(),
        });
    }

    let quantization_range = config
        .pointer("/secaggplus/quantization_range")
        .and_then(Value::as_u64);
    let modulus_range = config
        .pointer("/secaggplus/modulus_range")
        .and_then(Value::as_u64);
    if let (Some(quantization_range), Some(modulus_range)) = (quantization_range, modulus_range) {
        if quantization_range == 0 {
            return;
        }
        if modulus_range <= quantization_range || !modulus_range.is_power_of_two() {
            violations.push(ConfigViolation {
                path: "/secaggplus/modulus_range".to_owned(),
                message: "must be a power of two greater than secaggplus.quantization_range"
                    .to_owned(),
            });
        } else if selected_clients
            .checked_mul(quantization_range)
            .is_none_or(|capacity| capacity >= modulus_range)
        {
            violations.push(ConfigViolation {
                path: "/secaggplus/quantization_range".to_owned(),
                message: format!(
                    "the {selected_clients} selected clients would exhaust the configured modulus capacity"
                ),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{ConfigError, ConfigValidator, validate_experiment_name};

    fn valid_config() -> Value {
        json!({
            "run": {"name": "control smoke", "seed": 7, "output_dir": ".data/runs"},
            "model": {"kind": "mlp_mnist", "hidden_dim": 8},
            "data": {
                "root": ".data/mnist",
                "num_clients": 2,
                "partition": "iid",
                "dirichlet_alpha": 1.0,
                "validation_size": 4,
                "min_client_samples": 1
            },
            "training": {
                "rounds": 1,
                "client_fraction": 1.0,
                "local_epochs": 1,
                "batch_size": 4,
                "learning_rate": 0.01
            },
            "aggregation": {
                "method": "fedavg",
                "trim_fraction": 0.2,
                "server_validation": false
            },
            "attack": {
                "kind": "none",
                "fraction": 0.0,
                "scale": 5.0,
                "gaussian_std": 1.0,
                "label_shift": 1,
                "start_round": 1,
                "period": 1,
                "active_rounds": 1
            },
            "execution": {
                "mode": "local-research",
                "device": "cpu",
                "allow_python_fallback": false,
                "emit_stdout_events": false
            }
        })
    }

    fn valid_secaggplus_config() -> Value {
        let mut config = valid_config();
        config["data"]["num_clients"] = json!(3);
        config["execution"]["mode"] = json!("flower-secaggplus");
        config["aggregation"]["method"] = json!("fedavg");
        config["aggregation"]["server_validation"] = json!(false);
        config["aggregation"]["tdaw_variant"] = Value::Null;
        config["secaggplus"] = json!({
            "num_shares": 3,
            "reconstruction_threshold": 2,
            "max_weight": 9000.0,
            "clipping_range": 8.0,
            "quantization_range": 4194304,
            "modulus_range": 4294967296_u64,
            "timeout_seconds": 120.0
        });
        config
    }

    #[test]
    fn accepts_shared_contract_config() {
        let validator = ConfigValidator::new().expect("embedded schema should compile");
        let validated = validator
            .validate(&valid_config())
            .expect("fixture should satisfy shared schema");

        assert_eq!(validated.execution_mode().as_str(), "local-research");
    }

    #[test]
    fn shared_contract_bounds_logical_clients() {
        let validator = ConfigValidator::new().expect("embedded schema should compile");
        let mut too_many_clients = valid_config();
        too_many_clients["data"]["num_clients"] = json!(501);
        assert!(validator.validate(&too_many_clients).is_err());
    }

    #[test]
    fn secaggplus_requires_aggregate_only_fedavg_configuration() {
        let validator = ConfigValidator::new().expect("embedded schema should compile");
        let mut config = valid_secaggplus_config();

        let validated = validator
            .validate(&config)
            .expect("aggregate-only fixture should satisfy shared schema");
        assert_eq!(validated.execution_mode().as_str(), "flower-secaggplus");

        config["data"]["num_clients"] = json!(2);
        assert!(validator.validate(&config).is_err());
        config["data"]["num_clients"] = json!(3);
        config["aggregation"]["method"] = json!("tdaw");
        assert!(validator.validate(&config).is_err());
    }

    #[test]
    fn secaggplus_rejects_settings_that_flower_would_change_or_fail_late() {
        let validator = ConfigValidator::new().expect("embedded schema should compile");
        let invalid_cases = [
            (
                "/training/client_fraction",
                json!(0.5),
                "/training/client_fraction",
            ),
            (
                "/secaggplus/num_shares",
                json!(100),
                "/secaggplus/num_shares",
            ),
            (
                "/secaggplus/reconstruction_threshold",
                json!(3),
                "/secaggplus/reconstruction_threshold",
            ),
            (
                "/secaggplus/modulus_range",
                json!(1000),
                "/secaggplus/modulus_range",
            ),
            ("/secaggplus/num_shares", json!(1), "/secaggplus/num_shares"),
        ];
        for (pointer, value, expected_path) in invalid_cases {
            let mut config = valid_secaggplus_config();
            *config
                .pointer_mut(pointer)
                .expect("test pointer must exist") = value;
            let ConfigError::InvalidConfig(violations) = validator
                .validate(&config)
                .expect_err("invalid SecAgg+ settings must be rejected")
            else {
                panic!("expected config violations for {pointer}");
            };
            assert!(
                violations
                    .iter()
                    .any(|violation| violation.path == expected_path),
                "missing {expected_path} violation for {pointer}: {violations:?}"
            );
        }

        let mut even_shares = valid_secaggplus_config();
        even_shares["data"]["num_clients"] = json!(5);
        even_shares["secaggplus"]["num_shares"] = json!(4);
        assert!(validator.validate(&even_shares).is_err());

        let mut overflow = valid_secaggplus_config();
        overflow["data"]["num_clients"] = json!(5);
        overflow["secaggplus"]["num_shares"] = json!(5);
        overflow["secaggplus"]["quantization_range"] = json!(858993460_u64);
        assert!(validator.validate(&overflow).is_err());

        let mut exact_capacity = valid_secaggplus_config();
        exact_capacity["data"]["num_clients"] = json!(4);
        exact_capacity["secaggplus"]["quantization_range"] = json!(1073741824_u64);
        let ConfigError::InvalidConfig(violations) = validator
            .validate(&exact_capacity)
            .expect_err("exact modulus capacity must be rejected")
        else {
            panic!("expected exact-capacity violation")
        };
        assert!(
            violations
                .iter()
                .any(|violation| violation.path == "/secaggplus/quantization_range")
        );
    }

    #[test]
    fn rejects_path_traversal_and_shell_like_names() {
        let validator = ConfigValidator::new().expect("embedded schema should compile");
        let mut config = valid_config();
        config["run"]["name"] = json!("$(touch owned)");
        config["run"]["output_dir"] = json!("../../other-run");

        let ConfigError::InvalidConfig(violations) = validator
            .validate(&config)
            .expect_err("unsafe control fields should be rejected")
        else {
            panic!("expected config violations")
        };
        assert!(
            violations
                .iter()
                .any(|violation| violation.path == "/run/name")
        );
        assert!(
            violations
                .iter()
                .any(|violation| violation.path == "/run/output_dir")
        );
        assert!(validate_experiment_name("phase; rm -rf").is_err());
        assert!(validate_experiment_name("阶段五").is_err());
        assert!(validate_experiment_name(&format!(" {} ", "a".repeat(119))).is_err());
    }
}
