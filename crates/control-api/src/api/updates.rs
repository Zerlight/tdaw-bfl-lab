//! Typed live experiment projection and bounded SSE invalidation stream.

use std::collections::BTreeSet;
use std::io;
use std::path::Path as FsPath;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use futures_util::stream::{self, Stream};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::OwnedSemaphorePermit;
use tokio::time::{Instant, Interval, MissedTickBehavior};
use tracing::warn;
use uuid::Uuid;

use crate::artifacts::{
    ArtifactError, ArtifactErrorKind, LiveRoundObservation, NodeTiming, RunArtifactRevision,
    RunArtifacts,
};
use crate::store::{ExecutionMode, ExperimentStatus, ExperimentUpdateState, StoreError};

use super::ControlPlane;
use super::error::ApiError;
use super::routes::parse_id;

const LIVE_SCHEMA_VERSION: &str = "1.0.0";
const UPDATE_EVENT_NAME: &str = "experiment-update";
const UPDATE_RETRY: Duration = Duration::from_secs(1);
const UPDATE_KEEP_ALIVE: Duration = Duration::from_secs(15);
const MAX_LAST_EVENT_ID_BYTES: usize = 256;

#[derive(Debug, thiserror::Error)]
enum UpdateReadError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
    #[error("artifact snapshot task failed: {0}")]
    Join(#[from] tokio::task::JoinError),
}

#[derive(Debug, Serialize)]
struct ExperimentLiveResponse {
    schema_version: &'static str,
    experiment_id: Uuid,
    mode: ExecutionMode,
    run_status: ExperimentStatus,
    observed_at_utc: DateTime<Utc>,
    current_round: Option<LiveRoundResponse>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum LiveRoundState {
    WaitingForClients,
    Finalizing,
    Complete,
    Interrupted,
}

#[derive(Debug, Serialize)]
struct LiveRoundResponse {
    round: u32,
    state: LiveRoundState,
    started_at_utc: DateTime<Utc>,
    updated_at_utc: DateTime<Utc>,
    server_observed_elapsed_ms: f64,
    selected_client_count: usize,
    activity: LiveRoundActivity,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum LiveRoundActivity {
    IndividualNodes { nodes: Vec<LiveNodeResponse> },
    AggregateOnly,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum LiveNodeState {
    AwaitingReply,
    Reported,
    Complete,
    Interrupted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum LiveNodeDecision {
    Accepted,
    Rejected,
}

#[derive(Debug, Serialize)]
struct LiveNodeResponse {
    client_id: String,
    state: LiveNodeState,
    decision: Option<LiveNodeDecision>,
    observed_at_utc: DateTime<Utc>,
    node_timing: Option<NodeTiming>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ExperimentChange {
    Lifecycle,
    Events,
    Artifacts,
}

#[derive(Debug, Serialize)]
struct ExperimentUpdateResponse {
    schema_version: &'static str,
    experiment_id: Uuid,
    cursor: String,
    observed_at_utc: DateTime<Utc>,
    lifecycle_revision: i64,
    status: ExperimentStatus,
    changes: Vec<ExperimentChange>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct UpdateSnapshot {
    experiment_id: Uuid,
    lifecycle_revision: i64,
    status: ExperimentStatus,
    artifact_revision: RunArtifactRevision,
    cursor: String,
}

struct UpdateStreamState {
    control: ControlPlane,
    experiment_id: Uuid,
    previous: UpdateSnapshot,
    pending: Option<ExperimentUpdateResponse>,
    interval: Interval,
    _permit: OwnedSemaphorePermit,
}

pub(super) async fn get_experiment_live(
    State(control): State<ControlPlane>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let experiment_id = parse_id(&id)?;
    let state = control
        .store
        .get_update_state(experiment_id)
        .await
        .map_err(ApiError::from_store)?;
    let data_root = control.data_root.clone();
    let artifact_state = state.clone();
    let observation =
        tokio::task::spawn_blocking(move || load_live_observation(&data_root, &artifact_state))
            .await
            .map_err(|error| {
                warn!(%error, "live experiment artifact task failed");
                ApiError::internal(
                    "artifact_unavailable",
                    "run artifacts could not be read safely",
                )
            })?
            .map_err(ApiError::from_artifact)?;
    let observed_at_utc = Utc::now();
    let current_round = observation
        .map(|round| project_live_round(&state, round, observed_at_utc))
        .transpose()
        .map_err(ApiError::from_artifact)?;

    Ok(axum::Json(ExperimentLiveResponse {
        schema_version: LIVE_SCHEMA_VERSION,
        experiment_id,
        mode: state.execution_mode,
        run_status: state.status,
        observed_at_utc,
        current_round,
    }))
}

pub(super) async fn get_experiment_updates(
    State(control): State<ControlPlane>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let experiment_id = parse_id(&id)?;
    let last_event_id = parse_last_event_id(&headers)?;
    let permit = control
        .update_stream_slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| {
            ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "update_stream_capacity_exhausted",
                "too many experiment update streams are active; retry shortly",
            )
        })?;
    let initial = load_update_snapshot(&control, experiment_id)
        .await
        .map_err(map_update_read_error)?;
    let pending = (last_event_id.as_deref() != Some(initial.cursor.as_str()))
        .then(|| update_response(&initial, all_changes()));
    let mut interval = tokio::time::interval_at(
        Instant::now() + control.update_poll_interval,
        control.update_poll_interval,
    );
    interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let state = UpdateStreamState {
        control,
        experiment_id,
        previous: initial,
        pending,
        interval,
        _permit: permit,
    };
    let stream = experiment_update_stream(state);
    let mut response = Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(UPDATE_KEEP_ALIVE)
                .text("keep-alive"),
        )
        .into_response();
    response
        .headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    Ok(response)
}

fn experiment_update_stream(
    state: UpdateStreamState,
) -> impl Stream<Item = Result<Event, io::Error>> + Send + 'static {
    stream::unfold(state, |mut state| async move {
        if let Some(update) = state.pending.take() {
            return Some((encode_update_event(update), state));
        }
        loop {
            state.interval.tick().await;
            let current = match load_update_snapshot(&state.control, state.experiment_id).await {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    warn!(
                        experiment_id = %state.experiment_id,
                        %error,
                        "experiment update stream snapshot failed"
                    );
                    return Some((
                        Err(io::Error::other("experiment update snapshot unavailable")),
                        state,
                    ));
                }
            };
            if current.cursor == state.previous.cursor {
                continue;
            }
            let changes = changes_between(&state.previous, &current);
            state.previous = current.clone();
            return Some((
                encode_update_event(update_response(&current, changes)),
                state,
            ));
        }
    })
}

fn encode_update_event(update: ExperimentUpdateResponse) -> Result<Event, io::Error> {
    let cursor = update.cursor.clone();
    Event::default()
        .event(UPDATE_EVENT_NAME)
        .id(cursor)
        .retry(UPDATE_RETRY)
        .json_data(update)
        .map_err(io::Error::other)
}

async fn load_update_snapshot(
    control: &ControlPlane,
    experiment_id: Uuid,
) -> Result<UpdateSnapshot, UpdateReadError> {
    let state = control.store.get_update_state(experiment_id).await?;
    let data_root = control.data_root.clone();
    let artifact_state = state.clone();
    let artifact_revision =
        tokio::task::spawn_blocking(move || load_artifact_revision(&data_root, &artifact_state))
            .await??;
    let cursor = update_cursor(&state, &artifact_revision);
    Ok(UpdateSnapshot {
        experiment_id,
        lifecycle_revision: state.lifecycle_revision,
        status: state.status,
        artifact_revision,
        cursor,
    })
}

fn open_run_artifacts(
    data_root: &FsPath,
    state: &ExperimentUpdateState,
) -> Result<Option<RunArtifacts>, ArtifactError> {
    let Some(run_dir) = state.artifact_path.as_deref() else {
        return Ok(None);
    };
    let open = if is_active(state.status) {
        RunArtifacts::open_live
    } else {
        RunArtifacts::open
    };
    match open(data_root, run_dir) {
        Ok(artifacts) => Ok(Some(artifacts)),
        Err(error) if error.kind() == ArtifactErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn load_artifact_revision(
    data_root: &FsPath,
    state: &ExperimentUpdateState,
) -> Result<RunArtifactRevision, ArtifactError> {
    match open_run_artifacts(data_root, state)? {
        Some(artifacts) => artifacts.revision(),
        None => Ok(RunArtifactRevision::default()),
    }
}

fn load_live_observation(
    data_root: &FsPath,
    state: &ExperimentUpdateState,
) -> Result<Option<LiveRoundObservation>, ArtifactError> {
    let include_client_evidence = state.execution_mode != ExecutionMode::FlowerSecaggplus;
    match open_run_artifacts(data_root, state)? {
        Some(artifacts) => match artifacts.live_round(include_client_evidence) {
            Ok(round) => Ok(round),
            Err(ArtifactError::NotFound {
                artifact: "events.jsonl",
            }) => Ok(None),
            Err(error) => Err(error),
        },
        None => Ok(None),
    }
}

fn project_live_round(
    experiment: &ExperimentUpdateState,
    observation: LiveRoundObservation,
    observed_at_utc: DateTime<Utc>,
) -> Result<LiveRoundResponse, ArtifactError> {
    let terminal = is_terminal(experiment.status);
    let (state, state_observed_at_utc) = if let Some(timestamp) = observation.test_evaluated_at_utc
    {
        (LiveRoundState::Complete, timestamp)
    } else if terminal {
        (
            LiveRoundState::Interrupted,
            experiment.finished_at_utc.unwrap_or(observed_at_utc),
        )
    } else if observation.aggregated_at_utc.is_some() {
        (LiveRoundState::Finalizing, observed_at_utc)
    } else {
        (LiveRoundState::WaitingForClients, observed_at_utc)
    };
    let updated_at_utc = match state {
        LiveRoundState::Interrupted => observation.updated_at_utc.max(state_observed_at_utc),
        _ => observation.updated_at_utc,
    };
    let elapsed_end = match state {
        LiveRoundState::Complete | LiveRoundState::Interrupted => state_observed_at_utc,
        LiveRoundState::WaitingForClients | LiveRoundState::Finalizing => observed_at_utc,
    };
    let activity = match experiment.execution_mode {
        ExecutionMode::LocalResearch | ExecutionMode::FlowerVisible => {
            LiveRoundActivity::IndividualNodes {
                nodes: project_individual_nodes(&observation, state, state_observed_at_utc)?,
            }
        }
        ExecutionMode::FlowerSecaggplus => LiveRoundActivity::AggregateOnly,
    };

    Ok(LiveRoundResponse {
        round: observation.round,
        state,
        started_at_utc: observation.started_at_utc,
        updated_at_utc,
        server_observed_elapsed_ms: elapsed_milliseconds(observation.started_at_utc, elapsed_end),
        selected_client_count: observation.selected_client_count,
        activity,
    })
}

fn project_individual_nodes(
    observation: &LiveRoundObservation,
    round_state: LiveRoundState,
    state_observed_at_utc: DateTime<Utc>,
) -> Result<Vec<LiveNodeResponse>, ArtifactError> {
    let Some(mut selected_client_ids) = observation.selected_client_ids.clone() else {
        return Err(invalid_live_round(
            "individual-update mode requires selected_client_ids in round_started",
        ));
    };
    let selected: BTreeSet<_> = selected_client_ids.iter().cloned().collect();
    if observation
        .client_observations
        .keys()
        .any(|client_id| !selected.contains(client_id))
    {
        return Err(invalid_live_round(
            "client_decision identifies a client absent from round_started",
        ));
    }
    selected_client_ids.sort();
    Ok(selected_client_ids
        .into_iter()
        .map(|client_id| {
            let reported = observation.client_observations.get(&client_id);
            let (state, observed_at_utc) = match round_state {
                LiveRoundState::Interrupted if reported.is_some() => (
                    LiveNodeState::Reported,
                    reported
                        .expect("reported node state requires an observation")
                        .observed_at_utc,
                ),
                LiveRoundState::Interrupted => (LiveNodeState::Interrupted, state_observed_at_utc),
                LiveRoundState::Complete if reported.is_some() => {
                    (LiveNodeState::Complete, state_observed_at_utc)
                }
                LiveRoundState::Complete => (LiveNodeState::Interrupted, state_observed_at_utc),
                LiveRoundState::WaitingForClients | LiveRoundState::Finalizing
                    if reported.is_some() =>
                {
                    (
                        LiveNodeState::Reported,
                        reported
                            .expect("reported node state requires an observation")
                            .observed_at_utc,
                    )
                }
                LiveRoundState::WaitingForClients | LiveRoundState::Finalizing => {
                    (LiveNodeState::AwaitingReply, observation.started_at_utc)
                }
            };
            LiveNodeResponse {
                client_id,
                state,
                decision: reported.map(|reported| {
                    if reported.decision.accepted {
                        LiveNodeDecision::Accepted
                    } else {
                        LiveNodeDecision::Rejected
                    }
                }),
                observed_at_utc,
                node_timing: reported.and_then(|reported| reported.decision.node_timing.clone()),
            }
        })
        .collect())
}

fn update_cursor(state: &ExperimentUpdateState, revision: &RunArtifactRevision) -> String {
    let mut digest = Sha256::new();
    digest.update(b"tdaw-experiment-update-v1\0");
    digest.update(state.id.as_bytes());
    digest.update(state.lifecycle_revision.to_be_bytes());
    digest.update([status_tag(state.status)]);
    for entry in &revision.entries {
        digest.update(entry.name.as_bytes());
        digest.update([0]);
        digest.update(entry.size_bytes.to_be_bytes());
    }
    format!("v1-{:x}", digest.finalize())
}

fn update_response(
    snapshot: &UpdateSnapshot,
    changes: Vec<ExperimentChange>,
) -> ExperimentUpdateResponse {
    ExperimentUpdateResponse {
        schema_version: LIVE_SCHEMA_VERSION,
        experiment_id: snapshot.experiment_id,
        cursor: snapshot.cursor.clone(),
        observed_at_utc: Utc::now(),
        lifecycle_revision: snapshot.lifecycle_revision,
        status: snapshot.status,
        changes,
    }
}

fn changes_between(previous: &UpdateSnapshot, current: &UpdateSnapshot) -> Vec<ExperimentChange> {
    let mut changes = Vec::new();
    if previous.lifecycle_revision != current.lifecycle_revision
        || previous.status != current.status
    {
        changes.push(ExperimentChange::Lifecycle);
    }
    if event_size(&previous.artifact_revision) != event_size(&current.artifact_revision) {
        changes.push(ExperimentChange::Events);
    }
    if previous.artifact_revision != current.artifact_revision {
        changes.push(ExperimentChange::Artifacts);
    }
    changes
}

fn all_changes() -> Vec<ExperimentChange> {
    vec![
        ExperimentChange::Lifecycle,
        ExperimentChange::Events,
        ExperimentChange::Artifacts,
    ]
}

fn event_size(revision: &RunArtifactRevision) -> Option<u64> {
    revision
        .entries
        .iter()
        .find(|entry| entry.name == "events.jsonl")
        .map(|entry| entry.size_bytes)
}

fn parse_last_event_id(headers: &HeaderMap) -> Result<Option<String>, ApiError> {
    let Some(value) = headers.get("last-event-id") else {
        return Ok(None);
    };
    let value = value.to_str().map_err(|_| {
        ApiError::bad_request(
            "invalid_last_event_id",
            "Last-Event-ID must be visible ASCII",
        )
    })?;
    if value.is_empty() {
        return Ok(None);
    }
    if value.len() > MAX_LAST_EVENT_ID_BYTES || value.trim() != value {
        return Err(ApiError::bad_request(
            "invalid_last_event_id",
            format!(
                "Last-Event-ID must contain 1..={MAX_LAST_EVENT_ID_BYTES} bytes without surrounding whitespace"
            ),
        ));
    }
    Ok(Some(value.to_owned()))
}

fn elapsed_milliseconds(start: DateTime<Utc>, end: DateTime<Utc>) -> f64 {
    end.signed_duration_since(start)
        .num_microseconds()
        .unwrap_or(i64::MAX)
        .max(0) as f64
        / 1_000.0
}

fn invalid_live_round(message: impl Into<String>) -> ArtifactError {
    ArtifactError::InvalidData {
        artifact: "events.jsonl",
        line: None,
        context: "projecting live round state",
        message: message.into(),
    }
}

fn map_update_read_error(error: UpdateReadError) -> ApiError {
    match error {
        UpdateReadError::Store(error) => ApiError::from_store(error),
        UpdateReadError::Artifact(error) => ApiError::from_artifact(error),
        UpdateReadError::Join(error) => {
            warn!(%error, "experiment update artifact task failed");
            ApiError::internal(
                "artifact_unavailable",
                "run artifacts could not be read safely",
            )
        }
    }
}

fn is_active(status: ExperimentStatus) -> bool {
    matches!(status, ExperimentStatus::Queued | ExperimentStatus::Running)
}

fn is_terminal(status: ExperimentStatus) -> bool {
    matches!(
        status,
        ExperimentStatus::Completed | ExperimentStatus::Failed | ExperimentStatus::Stopped
    )
}

const fn status_tag(status: ExperimentStatus) -> u8 {
    match status {
        ExperimentStatus::Draft => 0,
        ExperimentStatus::Queued => 1,
        ExperimentStatus::Running => 2,
        ExperimentStatus::Completed => 3,
        ExperimentStatus::Failed => 4,
        ExperimentStatus::Stopped => 5,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use chrono::TimeZone;
    use serde_json::json;

    use super::*;

    #[test]
    fn stale_cursor_changes_are_coalesced_by_category() {
        let previous = UpdateSnapshot {
            experiment_id: Uuid::nil(),
            lifecycle_revision: 1,
            status: ExperimentStatus::Running,
            artifact_revision: RunArtifactRevision {
                entries: vec![crate::artifacts::RunArtifactRevisionEntry {
                    name: "events.jsonl",
                    size_bytes: 10,
                }],
            },
            cursor: "old".to_owned(),
        };
        let mut current = previous.clone();
        current.lifecycle_revision = 2;
        current.artifact_revision.entries[0].size_bytes = 20;
        current.cursor = "new".to_owned();

        assert_eq!(
            changes_between(&previous, &current),
            vec![
                ExperimentChange::Lifecycle,
                ExperimentChange::Events,
                ExperimentChange::Artifacts,
            ]
        );
    }

    #[test]
    fn cursor_is_opaque_non_empty_and_stable() {
        let state = ExperimentUpdateState {
            id: Uuid::nil(),
            status: ExperimentStatus::Running,
            execution_mode: ExecutionMode::FlowerVisible,
            artifact_path: None,
            lifecycle_revision: 2,
            finished_at_utc: None,
        };
        let revision = RunArtifactRevision::default();
        let first = update_cursor(&state, &revision);
        let second = update_cursor(&state, &revision);

        assert_eq!(first, second);
        assert!(first.starts_with("v1-"));
        assert_eq!(first.len(), 67);
    }

    #[test]
    fn interrupted_round_preserves_reported_nodes_and_interrupts_missing_nodes() {
        let started = Utc
            .with_ymd_and_hms(2026, 7, 20, 1, 0, 0)
            .single()
            .expect("valid start timestamp");
        let reported_at = started + chrono::Duration::seconds(2);
        let finished_at = started + chrono::Duration::seconds(5);
        let decision = serde_json::from_value(json!({
            "client_id": "client-00",
            "sample_count": 50,
            "is_malicious_ground_truth": false,
            "is_configured_malicious_client": false,
            "attack_type_ground_truth": "none",
            "accepted": true,
            "reason_codes": [],
            "component_scores": {
                "norm": 0.0,
                "direction": 0.0,
                "sign": 0.0,
                "temporal": 0.0,
                "validation": 0.0
            },
            "anomaly_score": 0.0,
            "anomaly_innovation": 0.0,
            "trust": 1.0,
            "weight": 0.5,
            "weight_is_defined": true,
            "node_timing": {
                "source": "client_reported",
                "phases_ms": {
                    "startup": 1.0,
                    "training": 5.0,
                    "attack_injection": 0.5,
                    "serialization": 0.5,
                    "total": 7.5
                }
            },
            "fingerprint": null
        }))
        .expect("valid client decision");
        let observation = LiveRoundObservation {
            round: 1,
            started_at_utc: started,
            updated_at_utc: reported_at,
            selected_client_ids: Some(vec!["client-00".to_owned(), "client-01".to_owned()]),
            selected_client_count: 2,
            client_observations: BTreeMap::from([(
                "client-00".to_owned(),
                crate::artifacts::LiveClientObservation {
                    decision,
                    observed_at_utc: reported_at,
                },
            )]),
            aggregated_at_utc: None,
            test_evaluated_at_utc: None,
        };
        let experiment = ExperimentUpdateState {
            id: Uuid::nil(),
            status: ExperimentStatus::Failed,
            execution_mode: ExecutionMode::FlowerVisible,
            artifact_path: None,
            lifecycle_revision: 3,
            finished_at_utc: Some(finished_at),
        };

        let response = project_live_round(&experiment, observation, finished_at)
            .expect("project interrupted round");
        assert_eq!(response.state, LiveRoundState::Interrupted);
        let LiveRoundActivity::IndividualNodes { nodes } = response.activity else {
            panic!("visible mode must return individual nodes");
        };
        assert_eq!(nodes[0].client_id, "client-00");
        assert_eq!(nodes[0].state, LiveNodeState::Reported);
        assert_eq!(nodes[0].decision, Some(LiveNodeDecision::Accepted));
        assert!(nodes[0].node_timing.is_some());
        assert_eq!(nodes[1].client_id, "client-01");
        assert_eq!(nodes[1].state, LiveNodeState::Interrupted);
        assert!(nodes[1].decision.is_none());
        assert!(nodes[1].node_timing.is_none());
    }
}
