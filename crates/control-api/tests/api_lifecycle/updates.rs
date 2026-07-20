use std::error::Error;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tokio::time::timeout;
use tower::ServiceExt;
use uuid::Uuid;

use super::*;

#[test]
fn live_and_update_examples_match_openapi() {
    let visible = json!({
        "schema_version": "1.0.0",
        "experiment_id": "b0dbfb68-7b4a-4bd8-96a3-94b4b874e036",
        "mode": "flower-visible",
        "run_status": "running",
        "observed_at_utc": "2026-07-20T01:00:02Z",
        "current_round": {
            "round": 1,
            "state": "waiting_for_clients",
            "started_at_utc": "2026-07-20T01:00:00Z",
            "updated_at_utc": "2026-07-20T01:00:01Z",
            "server_observed_elapsed_ms": 2000.0,
            "selected_client_count": 2,
            "activity": {
                "kind": "individual_nodes",
                "nodes": [
                    {
                        "client_id": "client-00",
                        "state": "reported",
                        "decision": "accepted",
                        "observed_at_utc": "2026-07-20T01:00:01Z",
                        "node_timing": null
                    },
                    {
                        "client_id": "client-01",
                        "state": "awaiting_reply",
                        "decision": null,
                        "observed_at_utc": "2026-07-20T01:00:00Z",
                        "node_timing": null
                    }
                ]
            }
        }
    });
    let aggregate_only = json!({
        "schema_version": "1.0.0",
        "experiment_id": "b0dbfb68-7b4a-4bd8-96a3-94b4b874e036",
        "mode": "flower-secaggplus",
        "run_status": "running",
        "observed_at_utc": "2026-07-20T01:00:02Z",
        "current_round": {
            "round": 1,
            "state": "waiting_for_clients",
            "started_at_utc": "2026-07-20T01:00:00Z",
            "updated_at_utc": "2026-07-20T01:00:00Z",
            "server_observed_elapsed_ms": 2000.0,
            "selected_client_count": 3,
            "activity": {"kind": "aggregate_only"}
        }
    });
    let update = json!({
        "schema_version": "1.0.0",
        "experiment_id": "b0dbfb68-7b4a-4bd8-96a3-94b4b874e036",
        "cursor": format!("v1-{}", "a".repeat(64)),
        "observed_at_utc": "2026-07-20T01:00:02Z",
        "lifecycle_revision": 2,
        "status": "running",
        "changes": ["lifecycle", "events", "artifacts"]
    });

    assert_openapi_schema("ExperimentLive", &visible);
    assert_openapi_schema("ExperimentLive", &aggregate_only);
    assert_openapi_schema("ExperimentUpdate", &update);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn live_snapshot_tracks_reported_and_interrupted_nodes(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool).await?;
    let (id, run_dir) = running_flower_experiment(&harness, "flower-visible", 901).await?;
    write_events(
        &run_dir,
        &[
            round_started(id, 1, &["client-00", "client-01"]),
            client_decision(id, 1, "client-00"),
        ],
    )?;
    let router = harness.router();

    let (status, live) = call(
        &router,
        Method::GET,
        &format!("/api/v1/experiments/{id}/live"),
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{live}");
    assert_eq!(live["current_round"]["state"], "waiting_for_clients");
    assert_eq!(
        live["current_round"]["activity"]["nodes"][0]["state"],
        "reported"
    );
    assert_eq!(
        live["current_round"]["activity"]["nodes"][1]["state"],
        "awaiting_reply"
    );
    assert_openapi_schema("ExperimentLive", &live);

    let running = harness.control.store().get(id).await?;
    harness
        .control
        .store()
        .mark_terminal(
            id,
            running.lifecycle_revision,
            control_api::store::TerminalOutcome::Failed {
                code: "round_interrupted".to_owned(),
                message: "the test interrupted the active round".to_owned(),
                diagnostic: None,
            },
            None,
        )
        .await?;
    let (status, interrupted) = call(
        &router,
        Method::GET,
        &format!("/api/v1/experiments/{id}/live"),
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{interrupted}");
    assert_eq!(interrupted["current_round"]["state"], "interrupted");
    assert_eq!(
        interrupted["current_round"]["activity"]["nodes"][0]["state"],
        "reported"
    );
    assert_eq!(
        interrupted["current_round"]["activity"]["nodes"][1]["state"],
        "interrupted"
    );
    assert_openapi_schema("ExperimentLive", &interrupted);
    Ok(())
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn aggregate_only_live_snapshot_ignores_stale_client_evidence(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool).await?;
    let (id, run_dir) = running_flower_experiment(&harness, "flower-secaggplus", 902).await?;
    write_events(
        &run_dir,
        &[
            aggregate_round_started(id, 1, 3),
            client_decision(id, 1, "client-00"),
        ],
    )?;

    let (status, live) = call(
        &harness.router(),
        Method::GET,
        &format!("/api/v1/experiments/{id}/live"),
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{live}");
    assert_eq!(
        live["current_round"]["activity"],
        json!({"kind": "aggregate_only"})
    );
    let encoded = live.to_string();
    assert!(!encoded.contains("client-00"));
    assert!(!encoded.contains("node_timing"));
    assert_openapi_schema("ExperimentLive", &live);
    Ok(())
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn sse_reconnects_from_opaque_cursor_and_waits_for_committed_events(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool).await?;
    let (id, run_dir) = running_flower_experiment(&harness, "flower-visible", 903).await?;
    std::fs::write(run_dir.join("events.jsonl"), [])?;
    let router = harness.router();

    let response = open_updates(&router, id, None).await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    assert_eq!(response.headers()["x-accel-buffering"], "no");
    let mut body = response.into_body();
    let initial = parse_sse(&read_sse_event(&mut body).await);
    assert_eq!(initial.event, "experiment-update");
    assert_eq!(initial.id, initial.data["cursor"]);
    assert_eq!(
        initial.data["changes"],
        json!(["lifecycle", "events", "artifacts"])
    );
    assert_openapi_schema("ExperimentUpdate", &initial.data);
    drop(body);

    let response = open_updates(&router, id, Some(&initial.id)).await?;
    let mut body = response.into_body();
    let event = round_started(id, 1, &["client-00", "client-01"]);
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(run_dir.join("events.jsonl"))?;
    write!(file, "{}", serde_json::to_string(&event)?)?;
    file.flush()?;
    assert!(
        timeout(Duration::from_millis(100), body.frame())
            .await
            .is_err(),
        "an incomplete JSONL record must not emit an update"
    );

    writeln!(file)?;
    file.flush()?;
    let committed = parse_sse(&read_sse_event(&mut body).await);
    assert_ne!(committed.id, initial.id);
    assert_eq!(committed.id, committed.data["cursor"]);
    assert_eq!(committed.data["changes"], json!(["events", "artifacts"]));
    assert_openapi_schema("ExperimentUpdate", &committed.data);
    Ok(())
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn update_stream_capacity_is_bounded_and_released(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool).await?;
    let (id, _) = running_flower_experiment(&harness, "flower-visible", 904).await?;
    let router = harness.router();
    let mut bodies = Vec::new();
    for _ in 0..4 {
        let response = open_updates(&router, id, None).await?;
        assert_eq!(response.status(), StatusCode::OK);
        bodies.push(response.into_body());
    }

    let exhausted = open_updates(&router, id, None).await?;
    assert_eq!(exhausted.status(), StatusCode::TOO_MANY_REQUESTS);
    let error: Value = serde_json::from_slice(&exhausted.into_body().collect().await?.to_bytes())?;
    assert_eq!(error["error"]["code"], "update_stream_capacity_exhausted");
    assert_openapi_schema("ErrorEnvelope", &error);

    bodies.pop();
    let recovered = open_updates(&router, id, None).await?;
    assert_eq!(recovered.status(), StatusCode::OK);
    Ok(())
}

async fn running_flower_experiment(
    harness: &Harness,
    mode: &str,
    flower_run_id: u64,
) -> Result<(Uuid, PathBuf), Box<dyn Error>> {
    let id = create(&harness.router(), mode).await?;
    let draft = harness.control.store().get(id).await?;
    let run_dir = harness.data_root.join("runs").join(id.to_string());
    std::fs::create_dir_all(&run_dir)?;
    let queued = harness
        .control
        .store()
        .reserve_start(id, draft.lifecycle_revision, config(mode), &run_dir)
        .await?;
    harness
        .control
        .store()
        .mark_flower_running(id, queued.lifecycle_revision, flower_run_id)
        .await?;
    Ok((id, run_dir))
}

fn write_events(run_dir: &Path, events: &[Value]) -> Result<(), Box<dyn Error>> {
    let mut file = std::fs::File::create(run_dir.join("events.jsonl"))?;
    for event in events {
        writeln!(file, "{}", serde_json::to_string(event)?)?;
    }
    Ok(())
}

fn envelope(run_id: Uuid, event_id: Uuid, event_type: &str, round: u32, payload: Value) -> Value {
    json!({
        "schema_version": "2.0.0",
        "event_id": event_id,
        "run_id": run_id,
        "timestamp_utc": "2026-07-20T01:00:00Z",
        "event_type": event_type,
        "round": round,
        "payload": payload
    })
}

fn round_started(run_id: Uuid, round: u32, clients: &[&str]) -> Value {
    envelope(
        run_id,
        Uuid::new_v4(),
        "round_started",
        round,
        json!({
            "selected_client_ids": clients,
            "global_model_checksum": "checksum",
            "learning_rate": 0.01,
            "local_epochs": 1
        }),
    )
}

fn aggregate_round_started(run_id: Uuid, round: u32, count: usize) -> Value {
    envelope(
        run_id,
        Uuid::new_v4(),
        "round_started",
        round,
        json!({
            "observability": "aggregate_only",
            "selected_client_count": count,
            "global_model_checksum": "checksum",
            "learning_rate": 0.01,
            "local_epochs": 1
        }),
    )
}

fn client_decision(run_id: Uuid, round: u32, client_id: &str) -> Value {
    envelope(
        run_id,
        Uuid::new_v4(),
        "client_decision",
        round,
        json!({
            "client_id": client_id,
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
            "fingerprint": null,
            "training": {}
        }),
    )
}

async fn open_updates(
    router: &Router,
    id: Uuid,
    last_event_id: Option<&str>,
) -> Result<axum::response::Response, Box<dyn Error>> {
    let mut request = Request::builder().uri(format!("/api/v1/experiments/{id}/updates"));
    if let Some(last_event_id) = last_event_id {
        request = request.header("last-event-id", last_event_id);
    }
    Ok(router.clone().oneshot(request.body(Body::empty())?).await?)
}

async fn read_sse_event(body: &mut Body) -> String {
    timeout(Duration::from_secs(2), async {
        let mut bytes = Vec::new();
        loop {
            let frame = body
                .frame()
                .await
                .expect("SSE body must remain open")
                .expect("SSE frame must be readable");
            if let Ok(data) = frame.into_data() {
                bytes.extend_from_slice(&data);
                if bytes.windows(2).any(|window| window == b"\n\n") {
                    return String::from_utf8(bytes).expect("SSE data must be UTF-8");
                }
            }
        }
    })
    .await
    .expect("SSE event must arrive before timeout")
}

struct ParsedSse {
    id: String,
    event: String,
    data: Value,
}

fn parse_sse(frame: &str) -> ParsedSse {
    let mut id = None;
    let mut event = None;
    let mut data = None;
    for line in frame.lines() {
        let Some((field, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim_start();
        match field {
            "id" => id = Some(value.to_owned()),
            "event" => event = Some(value.to_owned()),
            "data" => data = Some(serde_json::from_str(value).expect("valid SSE JSON data")),
            _ => {}
        }
    }
    ParsedSse {
        id: id.expect("SSE id"),
        event: event.expect("SSE event name"),
        data: data.expect("SSE data"),
    }
}
