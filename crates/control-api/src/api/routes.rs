//! Axum routing, transport DTOs, and artifact query handlers.

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tower_http::trace::TraceLayer;
use tracing::warn;
use uuid::Uuid;

use crate::artifacts::{ArtifactError, RunArtifacts};
use crate::config::validate_experiment_name;
use crate::store::{ExperimentRecord, ExperimentStatus, NewExperiment};

use super::ControlPlane;
use super::error::ApiError;

const MAX_QUERY_LIMIT: usize = 500;
const MAX_QUERY_OFFSET: usize = 1_000_000;

/// Builds the versioned API router without connecting any frontend.
pub fn build_router(control: ControlPlane) -> Router {
    Router::new()
        .route("/healthz", get(health))
        .route(
            "/api/v1/experiments",
            get(list_experiments).post(create_experiment),
        )
        .route("/api/v1/experiments/{id}", get(get_experiment))
        .route("/api/v1/experiments/{id}/start", post(start_experiment))
        .route("/api/v1/experiments/{id}/stop", post(stop_experiment))
        .route("/api/v1/experiments/{id}/metrics", get(get_metrics))
        .route("/api/v1/experiments/{id}/clients", get(get_clients))
        .route("/api/v1/experiments/{id}/samples", get(get_samples))
        .route("/api/v1/experiments/{id}/artifacts", get(get_artifacts))
        .fallback(route_not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(DefaultBodyLimit::max(512 * 1024))
        .layer(TraceLayer::new_for_http())
        .with_state(control)
}

#[derive(Debug, Serialize)]
struct HealthResponse {
    status: &'static str,
    service: &'static str,
    persistence: &'static str,
}

async fn health(State(control): State<ControlPlane>) -> impl IntoResponse {
    match control.store.ping().await {
        Ok(()) => (
            StatusCode::OK,
            Json(HealthResponse {
                status: "ok",
                service: "control-api",
                persistence: "postgresql",
            }),
        ),
        Err(error) => {
            warn!(%error, "PostgreSQL health check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(HealthResponse {
                    status: "unavailable",
                    service: "control-api",
                    persistence: "postgresql",
                }),
            )
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateExperimentRequest {
    name: String,
    config: Value,
}

async fn route_not_found() -> ApiError {
    ApiError::not_found("route_not_found", "the requested API route does not exist")
}

async fn method_not_allowed() -> ApiError {
    ApiError::new(
        StatusCode::METHOD_NOT_ALLOWED,
        "method_not_allowed",
        "the requested HTTP method is not allowed for this route",
    )
}

#[derive(Debug, Serialize)]
struct ExperimentResponse {
    id: Uuid,
    name: String,
    status: ExperimentStatus,
    config: Value,
    created_at_utc: DateTime<Utc>,
    updated_at_utc: DateTime<Utc>,
}

impl From<ExperimentRecord> for ExperimentResponse {
    fn from(record: ExperimentRecord) -> Self {
        Self {
            id: record.id,
            name: record.name,
            status: record.status,
            config: record.config,
            created_at_utc: record.created_at_utc,
            updated_at_utc: record.updated_at_utc,
        }
    }
}

async fn list_experiments(
    State(control): State<ControlPlane>,
) -> Result<Json<Vec<ExperimentResponse>>, ApiError> {
    let records = control.store.list().await.map_err(ApiError::from_store)?;
    Ok(Json(records.into_iter().map(Into::into).collect()))
}

async fn create_experiment(
    State(control): State<ControlPlane>,
    payload: Result<Json<CreateExperimentRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<ExperimentResponse>), ApiError> {
    let Json(request) = payload.map_err(ApiError::invalid_json)?;
    let name = validate_experiment_name(&request.name).map_err(ApiError::single_violation)?;
    let validated = control
        .validator
        .validate(&request.config)
        .map_err(ApiError::from_config)?;
    let experiment = NewExperiment::new(
        Uuid::new_v4(),
        name,
        validated.execution_mode(),
        validated.into_value(),
    )
    .map_err(ApiError::from_store)?;
    let record = control
        .store
        .create(experiment)
        .await
        .map_err(ApiError::from_store)?;
    Ok((StatusCode::CREATED, Json(record.into())))
}

async fn get_experiment(
    State(control): State<ControlPlane>,
    Path(id): Path<String>,
) -> Result<Json<ExperimentResponse>, ApiError> {
    let id = parse_id(&id)?;
    let record = control.store.get(id).await.map_err(ApiError::from_store)?;
    Ok(Json(record.into()))
}

async fn start_experiment(
    State(control): State<ControlPlane>,
    Path(id): Path<String>,
) -> Result<Json<ExperimentResponse>, ApiError> {
    Ok(Json(control.start_experiment(parse_id(&id)?).await?.into()))
}

async fn stop_experiment(
    State(control): State<ControlPlane>,
    Path(id): Path<String>,
) -> Result<Json<ExperimentResponse>, ApiError> {
    Ok(Json(control.stop_experiment(parse_id(&id)?).await?.into()))
}

#[derive(Debug, Deserialize)]
struct MetricsQuery {
    #[serde(default)]
    after_round: u32,
    #[serde(default = "default_limit")]
    limit: usize,
}

#[derive(Debug, Deserialize)]
struct ClientsQuery {
    round: u32,
    #[serde(default)]
    offset: usize,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    100
}

async fn get_metrics(
    State(control): State<ControlPlane>,
    Path(id): Path<String>,
    query: Result<Query<MetricsQuery>, QueryRejection>,
) -> Result<Json<Vec<crate::artifacts::RoundMetric>>, ApiError> {
    let id = parse_id(&id)?;
    let Query(query) = query.map_err(ApiError::invalid_query)?;
    let limit = validate_limit(query.limit)?;
    let Some(artifacts) = open_run_artifacts(&control, id).await? else {
        return Ok(Json(Vec::new()));
    };
    let mut metrics = match artifacts.metrics(query.after_round) {
        Ok(metrics) => metrics,
        Err(ArtifactError::NotFound {
            artifact: "events.jsonl",
        }) => Vec::new(),
        Err(error) => return Err(ApiError::from_artifact(error)),
    };
    metrics.truncate(limit);
    Ok(Json(metrics))
}

async fn get_clients(
    State(control): State<ControlPlane>,
    Path(id): Path<String>,
    query: Result<Query<ClientsQuery>, QueryRejection>,
) -> Result<Json<Vec<crate::artifacts::ClientDecision>>, ApiError> {
    let id = parse_id(&id)?;
    let Query(query) = query.map_err(ApiError::invalid_query)?;
    let limit = validate_limit(query.limit)?;
    let offset = validate_offset(query.offset)?;
    if query.round == 0 {
        return Err(ApiError::bad_request(
            "invalid_query",
            "round must be at least 1",
        ));
    }
    let Some(artifacts) = open_run_artifacts(&control, id).await? else {
        return Ok(Json(Vec::new()));
    };
    let clients = match artifacts.clients(query.round) {
        Ok(clients) => clients,
        Err(ArtifactError::NotFound {
            artifact: "events.jsonl",
        }) => Vec::new(),
        Err(error) => return Err(ApiError::from_artifact(error)),
    };
    Ok(Json(clients.into_iter().skip(offset).take(limit).collect()))
}

async fn get_samples(
    State(control): State<ControlPlane>,
    Path(id): Path<String>,
) -> Result<Json<crate::artifacts::SampleCatalog>, ApiError> {
    let id = parse_id(&id)?;
    let artifacts = open_run_artifacts(&control, id).await?.ok_or_else(|| {
        ApiError::not_found("artifact_not_found", "samples.json is not available")
    })?;
    artifacts
        .samples()
        .map(Json)
        .map_err(ApiError::from_artifact)
}

async fn get_artifacts(
    State(control): State<ControlPlane>,
    Path(id): Path<String>,
) -> Result<Json<Vec<crate::artifacts::ArtifactMetadata>>, ApiError> {
    let id = parse_id(&id)?;
    let Some(artifacts) = open_run_artifacts(&control, id).await? else {
        return Ok(Json(Vec::new()));
    };
    artifacts
        .artifacts()
        .map(Json)
        .map_err(ApiError::from_artifact)
}

async fn open_run_artifacts(
    control: &ControlPlane,
    id: Uuid,
) -> Result<Option<RunArtifacts>, ApiError> {
    let record = control.store.get(id).await.map_err(ApiError::from_store)?;
    let Some(run_dir) = record.artifact_path else {
        return Ok(None);
    };
    let open = if matches!(
        record.status,
        ExperimentStatus::Queued | ExperimentStatus::Running
    ) {
        RunArtifacts::open_live
    } else {
        RunArtifacts::open
    };
    match open(&control.data_root, &run_dir) {
        Ok(artifacts) => Ok(Some(artifacts)),
        Err(ArtifactError::NotFound { .. }) => Ok(None),
        Err(error) => Err(ApiError::from_artifact(error)),
    }
}

fn parse_id(value: &str) -> Result<Uuid, ApiError> {
    let id = Uuid::parse_str(value).map_err(|_| {
        ApiError::bad_request("invalid_experiment_id", "id must be a canonical UUID")
    })?;
    if id.to_string() != value {
        return Err(ApiError::bad_request(
            "invalid_experiment_id",
            "id must be a canonical lowercase UUID",
        ));
    }
    Ok(id)
}

fn validate_limit(limit: usize) -> Result<usize, ApiError> {
    if (1..=MAX_QUERY_LIMIT).contains(&limit) {
        Ok(limit)
    } else {
        Err(ApiError::bad_request(
            "invalid_query",
            format!("limit must be between 1 and {MAX_QUERY_LIMIT}"),
        ))
    }
}

fn validate_offset(offset: usize) -> Result<usize, ApiError> {
    if offset <= MAX_QUERY_OFFSET {
        Ok(offset)
    } else {
        Err(ApiError::bad_request(
            "invalid_query",
            format!("offset must be at most {MAX_QUERY_OFFSET}"),
        ))
    }
}
