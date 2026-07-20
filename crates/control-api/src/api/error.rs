use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::artifacts::{ArtifactError, ArtifactErrorKind};
use crate::config::{ConfigError, ConfigViolation};
use crate::store::StoreError;

#[derive(Debug)]
pub(super) struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
    details: Option<Value>,
}

impl ApiError {
    pub(super) fn bad_request(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }

    pub(super) fn not_found(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, code, message)
    }

    pub(super) fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, code, message)
    }

    pub(super) fn internal(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, code, message)
    }

    pub(super) fn unavailable(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, code, message)
    }

    pub(super) fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            details: None,
        }
    }

    pub(super) fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    pub(super) fn invalid_json(error: JsonRejection) -> Self {
        Self::bad_request("invalid_json", error.body_text())
    }

    pub(super) fn invalid_query(error: QueryRejection) -> Self {
        Self::bad_request("invalid_query", error.body_text())
    }

    pub(super) fn single_violation(violation: ConfigViolation) -> Self {
        Self::bad_request("invalid_experiment", "experiment request validation failed")
            .with_details(json!({"violations": [violation]}))
    }

    pub(super) fn from_config(error: ConfigError) -> Self {
        match error {
            ConfigError::InvalidConfig(violations) => Self::bad_request(
                "invalid_experiment_config",
                "experiment config validation failed",
            )
            .with_details(json!({"violations": violations})),
            ConfigError::InvalidSchema(_) => Self::internal(
                "config_schema_unavailable",
                "the experiment configuration contract is unavailable",
            ),
        }
    }

    pub(super) fn from_store(error: StoreError) -> Self {
        match error {
            StoreError::NotFound(id) => Self::not_found(
                "experiment_not_found",
                format!("experiment {id} was not found"),
            ),
            StoreError::InvalidInput { field, message } => {
                Self::bad_request("invalid_experiment", format!("invalid {field}: {message}"))
            }
            StoreError::DuplicateExperiment(_) => Self::conflict(
                "lifecycle_conflict",
                "an experiment with that identifier already exists",
            ),
            StoreError::ArtifactPathInUse(_) => Self::conflict(
                "lifecycle_conflict",
                "the assigned artifact directory is already reserved",
            ),
            StoreError::ExecutionIdentityInUse => Self::conflict(
                "lifecycle_conflict",
                "the execution identity is already assigned to another active experiment",
            ),
            StoreError::TransitionConflict { .. } => Self::conflict(
                "lifecycle_conflict",
                "the experiment lifecycle changed; refresh the record and retry",
            ),
            StoreError::Database(_) | StoreError::Migration(_) => Self::unavailable(
                "persistence_unavailable",
                "PostgreSQL persistence is unavailable",
            ),
            StoreError::CorruptRecord { .. } => Self::internal(
                "persistence_corrupt",
                "persisted experiment metadata is invalid",
            ),
        }
    }

    pub(super) fn from_artifact(error: ArtifactError) -> Self {
        match error.kind() {
            ArtifactErrorKind::NotFound => Self::not_found("artifact_not_found", error.to_string()),
            ArtifactErrorKind::InvalidData => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "artifact_invalid",
                error.to_string(),
            ),
            ArtifactErrorKind::UnsafePath | ArtifactErrorKind::Io => Self::internal(
                "artifact_unavailable",
                "run artifacts could not be read safely",
            ),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut error = json!({
            "code": self.code,
            "message": self.message,
        });
        if let Some(details) = self.details {
            error["details"] = details;
        }
        (self.status, Json(json!({"error": error}))).into_response()
    }
}
