use std::collections::BTreeMap;
use std::env;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::RwLock;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use tracing::info;
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

#[derive(Clone, Default)]
struct AppState {
    experiments: Arc<RwLock<BTreeMap<Uuid, Experiment>>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ExperimentStatus {
    Draft,
    Queued,
    Running,
    Completed,
    Failed,
    Stopped,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Experiment {
    id: Uuid,
    name: String,
    status: ExperimentStatus,
    config: Value,
    created_at_utc: DateTime<Utc>,
    updated_at_utc: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
struct CreateExperimentRequest {
    name: String,
    config: Value,
}

#[derive(Debug, Serialize)]
struct HealthResponse {
    status: &'static str,
    service: &'static str,
    persistence: &'static str,
}

#[derive(Debug)]
struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: message.into(),
        }
    }

    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({
                "error": {
                    "message": self.message,
                }
            })),
        )
            .into_response()
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("control_api=info,tower_http=info")),
        )
        .init();

    let state = AppState::default();
    let app = Router::new()
        .route("/healthz", get(health))
        .route(
            "/api/v1/experiments",
            get(list_experiments).post(create_experiment),
        )
        .route("/api/v1/experiments/{id}", get(get_experiment))
        .route("/api/v1/experiments/{id}/start", post(start_experiment))
        .route("/api/v1/experiments/{id}/stop", post(stop_experiment))
        .layer(TraceLayer::new_for_http())
        .layer(CorsLayer::permissive())
        .with_state(state);

    let address: SocketAddr = env::var("TDAW_API_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8787".to_owned())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    info!(%address, "TDAW control API listening");
    axum::serve(listener, app).await?;
    Ok(())
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        service: "control-api",
        persistence: "in-memory scaffold; SQLite/SQLx is P1",
    })
}

async fn list_experiments(State(state): State<AppState>) -> Json<Vec<Experiment>> {
    let experiments = state.experiments.read().await;
    Json(experiments.values().cloned().rev().collect())
}

async fn create_experiment(
    State(state): State<AppState>,
    Json(request): Json<CreateExperimentRequest>,
) -> Result<(StatusCode, Json<Experiment>), ApiError> {
    let name = request.name.trim();
    if name.is_empty() {
        return Err(ApiError::bad_request("experiment name must not be empty"));
    }
    if !request.config.is_object() {
        return Err(ApiError::bad_request("config must be a JSON object"));
    }

    let now = Utc::now();
    let experiment = Experiment {
        id: Uuid::new_v4(),
        name: name.to_owned(),
        status: ExperimentStatus::Draft,
        config: request.config,
        created_at_utc: now,
        updated_at_utc: now,
    };
    state
        .experiments
        .write()
        .await
        .insert(experiment.id, experiment.clone());
    Ok((StatusCode::CREATED, Json(experiment)))
}

async fn get_experiment(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Experiment>, ApiError> {
    let experiments = state.experiments.read().await;
    experiments
        .get(&id)
        .cloned()
        .map(Json)
        .ok_or_else(|| ApiError::not_found(format!("experiment {id} not found")))
}

async fn start_experiment(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Experiment>, ApiError> {
    // P1: persist the resolved config, safely spawn the simulator/Flower process,
    // capture logs, and transition Queued -> Running based on process events.
    update_status(&state, id, ExperimentStatus::Queued).await
}

async fn stop_experiment(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Experiment>, ApiError> {
    // P1: terminate the tracked child process with a timeout and record its exit.
    update_status(&state, id, ExperimentStatus::Stopped).await
}

async fn update_status(
    state: &AppState,
    id: Uuid,
    status: ExperimentStatus,
) -> Result<Json<Experiment>, ApiError> {
    let mut experiments = state.experiments.write().await;
    let experiment = experiments
        .get_mut(&id)
        .ok_or_else(|| ApiError::not_found(format!("experiment {id} not found")))?;
    experiment.status = status;
    experiment.updated_at_utc = Utc::now();
    Ok(Json(experiment.clone()))
}
