use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use control_api::api::{ControlPlane, ControlPlaneSettings, build_router};
use control_api::execution::{
    FlowerBoundaryFuture, FlowerRunBoundary, FlowerRunId, FlowerRunOutcome, FlowerRunStatus,
    FlowerSubmitRequest, InMemoryFlowerBoundary, LocalRunRequest, LocalRunnerProgram,
};
use control_api::registration::{FlowerRegistrationSettings, FlowerRegistrationWriter};
use control_api::store::{CancellationReason, ExperimentStatus, PostgresStore};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use sysinfo::{Pid, System};
use tempfile::TempDir;
use tokio::time::timeout;
use tower::ServiceExt;
use uuid::Uuid;

const OPENAPI: &str = include_str!("../../../schemas/openapi.yaml");

fn config(mode: &str) -> Value {
    json!({
        "run": {"name": "api integration", "seed": 7, "output_dir": ".data/runs"},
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
            "mode": mode,
            "device": "cpu",
            "allow_python_fallback": false,
            "emit_stdout_events": false
        }
    })
}

struct Harness {
    _temp: TempDir,
    control: ControlPlane,
    flower: Arc<InMemoryFlowerBoundary>,
    flower_boundary: Arc<dyn FlowerRunBoundary>,
    data_root: PathBuf,
    registry: PathBuf,
    runner: LocalRunnerProgram,
    registration: FlowerRegistrationWriter,
    flower_control_directory: PathBuf,
}

impl Harness {
    async fn new(pool: PgPool) -> Result<Self, Box<dyn Error>> {
        Self::new_with_flower(pool, Arc::new(InMemoryFlowerBoundary::new(700))).await
    }

    async fn new_with_flower(
        pool: PgPool,
        flower: Arc<InMemoryFlowerBoundary>,
    ) -> Result<Self, Box<dyn Error>> {
        let flower_boundary: Arc<dyn FlowerRunBoundary> = flower.clone();
        Self::new_with_boundary(pool, flower, flower_boundary).await
    }

    async fn new_with_boundary(
        pool: PgPool,
        flower: Arc<InMemoryFlowerBoundary>,
        flower_boundary: Arc<dyn FlowerRunBoundary>,
    ) -> Result<Self, Box<dyn Error>> {
        let temp = TempDir::new()?;
        let data_root = temp.path().join("data");
        let registry = temp.path().join("registry");
        std::fs::create_dir_all(&registry)?;
        let transport_map = temp.path().join("transport-node-map.json");
        std::fs::write(
            &transport_map,
            serde_json::to_vec(&json!({
                "schema_version": "1.0.0",
                "topology_manifest": "deploy/flower/topology.json",
                "flower_version": "1.32.1",
                "nodes": [
                    {
                        "client_id": "client-00",
                        "partition_id": 0,
                        "compose_service": "supernode-00",
                        "observed_node_id": "9001",
                        "auth_public_key_sha256": "a".repeat(64)
                    },
                    {
                        "client_id": "client-01",
                        "partition_id": 1,
                        "compose_service": "supernode-01",
                        "observed_node_id": "9002",
                        "auth_public_key_sha256": "b".repeat(64)
                    }
                ]
            }))?,
        )?;
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/local_runner_stub.sh");
        let runner = LocalRunnerProgram::new(fixture.into_os_string(), Vec::<OsString>::new())?;
        let registration = FlowerRegistrationWriter::new(FlowerRegistrationSettings {
            registry_directory: registry.clone(),
            transport_map_path: transport_map,
            container_artifact_root: PathBuf::from("/app/artifacts"),
            flower_version: "1.32.1".to_owned(),
        })?;
        let flower_control_directory = temp.path().join("flower-control");
        let control = ControlPlane::new(
            PostgresStore::from_pool(pool),
            ControlPlaneSettings {
                data_root: data_root.clone(),
                local_runner: runner.clone(),
                flower_control_directory: flower_control_directory.clone(),
                stop_timeout: Duration::from_secs(2),
                reconciliation_interval: Duration::from_millis(20),
            },
            flower_boundary.clone(),
            registration.clone(),
        )?;
        control.initialize_store().await?;
        let data_root = std::fs::canonicalize(data_root)?;
        Ok(Self {
            _temp: temp,
            control,
            flower,
            flower_boundary,
            data_root,
            registry,
            runner,
            registration,
            flower_control_directory,
        })
    }

    fn router(&self) -> Router {
        build_router(self.control.clone())
    }

    fn restart_on_same_storage(&self, pool: PgPool) -> Result<ControlPlane, Box<dyn Error>> {
        Ok(ControlPlane::new(
            PostgresStore::from_pool(pool),
            ControlPlaneSettings {
                data_root: self.data_root.clone(),
                local_runner: self.runner.clone(),
                flower_control_directory: self.flower_control_directory.clone(),
                stop_timeout: Duration::from_secs(2),
                reconciliation_interval: Duration::from_millis(20),
            },
            self.flower_boundary.clone(),
            self.registration.clone(),
        )?)
    }
}

#[derive(Clone, Copy)]
enum SubmissionMutation {
    BumpRevision,
    MarkFailed,
}

struct MutatingFlowerBoundary {
    inner: Arc<InMemoryFlowerBoundary>,
    pool: PgPool,
    mutation: SubmissionMutation,
}

impl FlowerRunBoundary for MutatingFlowerBoundary {
    fn submit<'a>(
        &'a self,
        request: &'a FlowerSubmitRequest,
    ) -> FlowerBoundaryFuture<'a, FlowerRunId> {
        Box::pin(async move {
            let run_id = self.inner.submit(request).await?;
            let statement = match self.mutation {
                SubmissionMutation::BumpRevision => {
                    "UPDATE experiments SET lifecycle_revision = lifecycle_revision + 1, \
                     updated_at_utc = clock_timestamp() WHERE id = $1"
                }
                SubmissionMutation::MarkFailed => {
                    "UPDATE experiments SET status = 'failed', \
                     failure_code = 'test_forced_terminal', \
                     failure_message = 'test forced a terminal state after submission', \
                     finished_at_utc = clock_timestamp(), updated_at_utc = clock_timestamp(), \
                     lifecycle_revision = lifecycle_revision + 1 WHERE id = $1"
                }
            };
            sqlx::query(statement)
                .bind(request.project_run_id())
                .execute(&self.pool)
                .await
                .expect("test boundary must force the normal Flower lifecycle CAS to fail");
            Ok(run_id)
        })
    }

    fn cancel<'a>(&'a self, run_id: FlowerRunId) -> FlowerBoundaryFuture<'a, ()> {
        self.inner.cancel(run_id)
    }

    fn status<'a>(&'a self, run_id: FlowerRunId) -> FlowerBoundaryFuture<'a, FlowerRunStatus> {
        self.inner.status(run_id)
    }
}

async fn call(
    router: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> Result<(StatusCode, Value), Box<dyn Error>> {
    let mut request = Request::builder().method(method).uri(uri);
    let payload = match body {
        Some(value) => {
            request = request.header("content-type", "application/json");
            Body::from(serde_json::to_vec(&value)?)
        }
        None => Body::empty(),
    };
    let response = router.clone().oneshot(request.body(payload)?).await?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok((status, serde_json::from_slice(&bytes)?))
}

fn assert_openapi_schema(name: &str, instance: &Value) {
    let document: Value = serde_yml::from_str(OPENAPI).expect("OpenAPI YAML must parse");
    let pointer = format!("/components/schemas/{name}");
    let mut schema = document
        .pointer(&pointer)
        .unwrap_or_else(|| panic!("OpenAPI schema {name} must exist"))
        .clone();
    resolve_openapi_refs(&mut schema, &document);
    let validator =
        jsonschema::validator_for(&schema).expect("OpenAPI response schema must compile");
    if let Err(error) = validator.validate(instance) {
        panic!("response violates OpenAPI schema {name}: {error}; response={instance}");
    }
}

fn resolve_openapi_refs(value: &mut Value, document: &Value) {
    if let Some(reference) = value
        .as_object()
        .and_then(|object| object.get("$ref"))
        .and_then(Value::as_str)
    {
        let pointer = reference
            .strip_prefix('#')
            .unwrap_or_else(|| panic!("only local OpenAPI refs are supported: {reference}"));
        *value = document
            .pointer(pointer)
            .unwrap_or_else(|| panic!("OpenAPI ref must resolve: {reference}"))
            .clone();
        resolve_openapi_refs(value, document);
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                resolve_openapi_refs(item, document);
            }
        }
        Value::Object(object) => {
            for nested in object.values_mut() {
                resolve_openapi_refs(nested, document);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

async fn create(router: &Router, mode: &str) -> Result<Uuid, Box<dyn Error>> {
    let (status, response) = call(
        router,
        Method::POST,
        "/api/v1/experiments",
        Some(json!({"name": format!("{mode} integration"), "config": config(mode)})),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED, "{response}");
    assert_openapi_schema("Experiment", &response);
    Ok(Uuid::parse_str(
        response["id"].as_str().expect("experiment id"),
    )?)
}

fn process_start_time(pid: u32) -> u64 {
    System::new_all()
        .process(Pid::from_u32(pid))
        .expect("spawned test process")
        .start_time()
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn local_lifecycle_uses_one_sanitized_stub_process_and_survives_restart(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool.clone()).await?;
    let router = harness.router();

    let (health_status, health) = call(&router, Method::GET, "/healthz", None).await?;
    assert_eq!(health_status, StatusCode::OK);
    assert_openapi_schema("Health", &health);

    let (route_status, route_error) = call(&router, Method::GET, "/missing", None).await?;
    assert_eq!(route_status, StatusCode::NOT_FOUND);
    assert_openapi_schema("ErrorEnvelope", &route_error);

    let (method_status, method_error) = call(&router, Method::POST, "/healthz", None).await?;
    assert_eq!(method_status, StatusCode::METHOD_NOT_ALLOWED);
    assert_openapi_schema("ErrorEnvelope", &method_error);

    let (unknown_status, unknown_error) = call(
        &router,
        Method::POST,
        "/api/v1/experiments",
        Some(json!({
            "name": "unknown field",
            "config": config("local-research"),
            "unexpected": true
        })),
    )
    .await?;
    assert_eq!(unknown_status, StatusCode::BAD_REQUEST);
    assert_openapi_schema("ErrorEnvelope", &unknown_error);

    let mut unsafe_config = config("local-research");
    unsafe_config["run"]["output_dir"] = json!("../../escape");
    let (invalid_status, invalid) = call(
        &router,
        Method::POST,
        "/api/v1/experiments",
        Some(json!({"name": "$(touch owned)", "config": unsafe_config})),
    )
    .await?;
    assert_eq!(invalid_status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid["error"]["code"], "invalid_experiment");
    assert_openapi_schema("ErrorEnvelope", &invalid);

    let id = create(&router, "local-research").await?;
    let (offset_status, offset_error) = call(
        &router,
        Method::GET,
        &format!("/api/v1/experiments/{id}/clients?round=1&offset=1000001"),
        None,
    )
    .await?;
    assert_eq!(offset_status, StatusCode::BAD_REQUEST);
    assert_openapi_schema("ErrorEnvelope", &offset_error);

    let (start_status, started) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{id}/start"),
        None,
    )
    .await?;
    assert_eq!(start_status, StatusCode::OK, "{started}");
    assert_eq!(started["status"], "running");
    assert_openapi_schema("Experiment", &started);

    let observation_path = harness
        .data_root
        .join("runs")
        .join(id.to_string())
        .join("boundary-observation.json");
    timeout(Duration::from_secs(2), async {
        while !observation_path.is_file() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    let observation: Value = serde_json::from_slice(&std::fs::read(observation_path)?)?;
    assert_eq!(observation["run_id"], id.to_string());
    assert_eq!(observation["database_credentials_present"], false);
    assert_eq!(observation["docker_control_present"], false);

    let (stop_status, stopped) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{id}/stop"),
        None,
    )
    .await?;
    assert_eq!(stop_status, StatusCode::OK, "{stopped}");
    assert_eq!(stopped["status"], "stopped");
    assert_openapi_schema("Experiment", &stopped);

    let restarted = Harness::new_with_flower(pool, harness.flower.clone()).await?;
    restarted.control.reconcile_startup().await?;
    let (get_status, durable) = call(
        &restarted.router(),
        Method::GET,
        &format!("/api/v1/experiments/{id}"),
        None,
    )
    .await?;
    assert_eq!(get_status, StatusCode::OK);
    assert_eq!(durable["status"], "stopped");
    assert_openapi_schema("Experiment", &durable);
    Ok(())
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn startup_reaps_only_a_stub_process_with_the_exact_persisted_boundary(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool.clone()).await?;
    let router = harness.router();
    let exact_id = create(&router, "local-research").await?;
    let exact_draft = harness.control.store().get(exact_id).await?;
    let exact_artifact = harness.data_root.join("runs").join(exact_id.to_string());
    let exact_queued = harness
        .control
        .store()
        .reserve_start(
            exact_id,
            exact_draft.lifecycle_revision,
            config("local-research"),
            &exact_artifact,
        )
        .await?;
    std::fs::create_dir(&exact_artifact)?;
    let exact_config = exact_artifact.join("input-config.json");
    std::fs::write(
        &exact_config,
        serde_json::to_vec(&config("local-research"))?,
    )?;
    let exact_request = LocalRunRequest::new(exact_id, &exact_artifact, &exact_config);
    let exact_spec = harness.runner.command_spec(&exact_request)?;
    let mut exact_command = tokio::process::Command::new(exact_spec.executable());
    exact_command
        .args(exact_spec.arguments())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .env_clear();
    if let Some(path) = std::env::var_os("PATH") {
        exact_command.env("PATH", path);
    }
    let mut exact_child = exact_command.spawn()?;
    let exact_pid = exact_child.id().expect("stub process ID");
    harness
        .control
        .store()
        .mark_local_running(
            exact_id,
            exact_queued.lifecycle_revision,
            exact_pid,
            process_start_time(exact_pid),
        )
        .await?;
    timeout(Duration::from_secs(2), async {
        while !exact_artifact.join("boundary-observation.json").is_file() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    let restarted = harness.restart_on_same_storage(pool.clone())?;
    restarted.reconcile_startup().await?;
    let exact_record = restarted.store().get(exact_id).await?;
    assert_eq!(exact_record.status, ExperimentStatus::Failed);
    assert_eq!(
        exact_record.failure_code.as_deref(),
        Some("local_orphan_terminated")
    );
    timeout(Duration::from_secs(2), exact_child.wait()).await??;

    let queued_id = create(&router, "local-research").await?;
    let queued_draft = harness.control.store().get(queued_id).await?;
    let queued_artifact = harness.data_root.join("runs").join(queued_id.to_string());
    harness
        .control
        .store()
        .reserve_start(
            queued_id,
            queued_draft.lifecycle_revision,
            config("local-research"),
            &queued_artifact,
        )
        .await?;
    std::fs::create_dir(&queued_artifact)?;
    let queued_config = queued_artifact.join("input-config.json");
    std::fs::write(
        &queued_config,
        serde_json::to_vec(&config("local-research"))?,
    )?;
    let queued_request = LocalRunRequest::new(queued_id, &queued_artifact, &queued_config);
    let queued_spec = harness.runner.command_spec(&queued_request)?;
    let mut queued_command = tokio::process::Command::new(queued_spec.executable());
    queued_command
        .args(queued_spec.arguments())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .env_clear();
    if let Some(path) = std::env::var_os("PATH") {
        queued_command.env("PATH", path);
    }
    let mut queued_child = queued_command.spawn()?;
    timeout(Duration::from_secs(2), async {
        while !queued_artifact.join("boundary-observation.json").is_file() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;

    let restarted = harness.restart_on_same_storage(pool.clone())?;
    restarted.reconcile_startup().await?;
    timeout(Duration::from_secs(2), queued_child.wait()).await??;
    let queued_record = restarted.store().get(queued_id).await?;
    assert_eq!(queued_record.status, ExperimentStatus::Failed);
    assert_eq!(
        queued_record.failure_code.as_deref(),
        Some("local_orphan_terminated")
    );

    let mismatch_id = create(&router, "local-research").await?;
    let mismatch_draft = harness.control.store().get(mismatch_id).await?;
    let mismatch_artifact = harness.data_root.join("runs").join(mismatch_id.to_string());
    let mismatch_queued = harness
        .control
        .store()
        .reserve_start(
            mismatch_id,
            mismatch_draft.lifecycle_revision,
            config("local-research"),
            &mismatch_artifact,
        )
        .await?;
    std::fs::create_dir(&mismatch_artifact)?;
    std::fs::write(
        mismatch_artifact.join("input-config.json"),
        serde_json::to_vec(&config("local-research"))?,
    )?;
    let mismatch_request = LocalRunRequest::new(
        mismatch_id,
        &mismatch_artifact,
        mismatch_artifact.join("input-config.json"),
    );
    let mismatch_spec = harness.runner.command_spec(&mismatch_request)?;
    let mut mismatch_command = tokio::process::Command::new(mismatch_spec.executable());
    mismatch_command
        .args(mismatch_spec.arguments())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .env_clear();
    if let Some(path) = std::env::var_os("PATH") {
        mismatch_command.env("PATH", path);
    }
    let mut mismatch_child = mismatch_command.spawn()?;
    let mismatch_pid = mismatch_child.id().expect("stub process ID");
    timeout(Duration::from_secs(2), async {
        while !mismatch_artifact
            .join("boundary-observation.json")
            .is_file()
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    harness
        .control
        .store()
        .mark_local_running(
            mismatch_id,
            mismatch_queued.lifecycle_revision,
            mismatch_pid,
            process_start_time(mismatch_pid) + 1,
        )
        .await?;

    let restarted = harness.restart_on_same_storage(pool)?;
    restarted.reconcile_startup().await?;
    assert!(
        mismatch_child.try_wait()?.is_none(),
        "a matching command with the wrong persisted birth time was stopped"
    );
    let mismatch_record = restarted.store().get(mismatch_id).await?;
    assert_eq!(mismatch_record.status, ExperimentStatus::Failed);
    assert_eq!(
        mismatch_record.failure_code.as_deref(),
        Some("local_process_identity_mismatch")
    );
    mismatch_child.start_kill()?;
    mismatch_child.wait().await?;
    Ok(())
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn flower_lifecycle_uses_stub_boundary_and_reconciles_after_restart(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool.clone()).await?;
    let router = harness.router();
    let stopped_id = create(&router, "flower-visible").await?;
    let (start_status, started) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{stopped_id}/start"),
        None,
    )
    .await?;
    assert_eq!(start_status, StatusCode::OK, "{started}");
    assert_eq!(started["status"], "running");
    assert!(started.get("flower_run_id").is_none());
    assert!(
        !harness
            .data_root
            .join("runs")
            .join(stopped_id.to_string())
            .exists()
    );

    let registration: Value = serde_json::from_slice(&std::fs::read(
        harness.registry.join(format!("{stopped_id}.json")),
    )?)?;
    assert_eq!(
        registration["artifact_path"],
        format!("/app/artifacts/{stopped_id}")
    );
    assert!(
        registration["experiment_config"]
            .to_string()
            .find("postgres")
            .is_none()
    );
    let record = harness.control.store().get(stopped_id).await?;
    assert_eq!(record.flower_run_id, Some(700));
    let running_revision = record.lifecycle_revision;
    let reconciler = harness.control.spawn_reconciler();
    timeout(Duration::from_secs(2), async {
        loop {
            let refreshed = harness
                .control
                .store()
                .get(stopped_id)
                .await
                .expect("reload running Flower experiment");
            if refreshed.last_reconciled_at_utc.is_some() {
                assert_eq!(refreshed.lifecycle_revision, running_revision);
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;

    let (stop_status, stopped) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{stopped_id}/stop"),
        None,
    )
    .await?;
    assert_eq!(stop_status, StatusCode::OK, "{stopped}");
    assert_eq!(stopped["status"], "stopped");
    assert_eq!(harness.flower.snapshot().await.cancellations.len(), 1);
    reconciler.abort();

    let completed_id = create(&router, "flower-visible").await?;
    let (status, response) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{completed_id}/start"),
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{response}");
    let completed_flower_id = harness
        .control
        .store()
        .get(completed_id)
        .await?
        .flower_run_id
        .expect("persisted Flower run ID");
    harness
        .flower
        .set_status(
            control_api::execution::FlowerRunId::new(completed_flower_id),
            FlowerRunStatus::Finished(FlowerRunOutcome::Completed),
        )
        .await?;

    let restarted = Harness::new_with_flower(pool, harness.flower.clone()).await?;
    restarted.control.reconcile_startup().await?;
    assert_eq!(
        restarted.control.store().get(completed_id).await?.status,
        ExperimentStatus::Completed
    );
    Ok(())
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn flower_start_compensation_retries_after_restart(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let flower = Arc::new(InMemoryFlowerBoundary::new(700));
    let flower_boundary = Arc::new(MutatingFlowerBoundary {
        inner: flower.clone(),
        pool: pool.clone(),
        mutation: SubmissionMutation::BumpRevision,
    });
    let harness = Harness::new_with_boundary(pool.clone(), flower, flower_boundary).await?;
    let id = create(&harness.router(), "flower-visible").await?;
    harness.flower.fail_next_cancellation().await;
    let (start_status, start_error) = call(
        &harness.router(),
        Method::POST,
        &format!("/api/v1/experiments/{id}/start"),
        None,
    )
    .await?;
    assert_eq!(
        start_status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{start_error}"
    );
    assert_eq!(
        start_error["error"]["code"],
        "flower_start_persistence_failed"
    );
    assert_openapi_schema("ErrorEnvelope", &start_error);

    let flower_run_id = FlowerRunId::new(700);
    let compensation = harness.control.store().get(id).await?;
    assert_eq!(compensation.status, ExperimentStatus::Running);
    assert_eq!(compensation.flower_run_id, Some(flower_run_id.get()));
    assert_eq!(
        compensation.cancellation_reason,
        Some(CancellationReason::StartCompensation)
    );

    let first_snapshot = harness.flower.snapshot().await;
    assert_eq!(first_snapshot.cancellation_attempts, vec![flower_run_id]);
    assert!(first_snapshot.cancellations.is_empty());
    assert_eq!(
        first_snapshot.statuses,
        vec![(flower_run_id, FlowerRunStatus::Pending)]
    );

    let restarted = harness.restart_on_same_storage(pool)?;
    restarted.reconcile_startup().await?;
    let terminal = restarted.store().get(id).await?;
    assert_eq!(terminal.status, ExperimentStatus::Failed);
    assert_eq!(terminal.flower_run_id, Some(flower_run_id.get()));
    assert_eq!(
        terminal.cancellation_reason,
        Some(CancellationReason::StartCompensation)
    );
    assert_eq!(
        terminal.failure_code.as_deref(),
        Some("flower_start_compensated")
    );
    assert!(terminal.finished_at_utc.is_some());
    assert!(
        restarted
            .store()
            .list_reconciliation_candidates()
            .await?
            .is_empty()
    );

    let final_snapshot = harness.flower.snapshot().await;
    assert_eq!(
        final_snapshot.cancellation_attempts,
        vec![flower_run_id, flower_run_id]
    );
    assert_eq!(final_snapshot.cancellations, vec![flower_run_id]);
    assert_eq!(final_snapshot.submissions.len(), 1);
    assert_eq!(
        final_snapshot.statuses,
        vec![(
            FlowerRunId::new(flower_run_id.get()),
            FlowerRunStatus::Finished(FlowerRunOutcome::Stopped)
        )]
    );
    Ok(())
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn untracked_flower_submission_keeps_a_periodic_cancellation_owner(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let flower = Arc::new(InMemoryFlowerBoundary::new(800));
    let flower_boundary = Arc::new(MutatingFlowerBoundary {
        inner: flower.clone(),
        pool: pool.clone(),
        mutation: SubmissionMutation::MarkFailed,
    });
    let harness = Harness::new_with_boundary(pool, flower, flower_boundary).await?;
    let id = create(&harness.router(), "flower-visible").await?;
    harness.flower.fail_next_cancellation().await;

    let (start_status, start_error) = call(
        &harness.router(),
        Method::POST,
        &format!("/api/v1/experiments/{id}/start"),
        None,
    )
    .await?;
    assert_eq!(
        start_status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{start_error}"
    );
    assert_eq!(
        start_error["error"]["code"],
        "flower_start_persistence_failed"
    );
    assert_eq!(
        harness.flower.snapshot().await.cancellation_attempts,
        vec![FlowerRunId::new(800)]
    );

    let reconciler = harness.control.spawn_reconciler();
    timeout(Duration::from_secs(2), async {
        loop {
            let snapshot = harness.flower.snapshot().await;
            if snapshot.cancellations == vec![FlowerRunId::new(800)] {
                assert_eq!(
                    snapshot.cancellation_attempts,
                    vec![FlowerRunId::new(800), FlowerRunId::new(800)]
                );
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    reconciler.abort();

    let record = harness.control.store().get(id).await?;
    assert_eq!(record.status, ExperimentStatus::Failed);
    assert_eq!(record.failure_code.as_deref(), Some("test_forced_terminal"));
    assert_eq!(record.flower_run_id, None);
    assert_eq!(
        harness.flower.snapshot().await.statuses,
        vec![(
            FlowerRunId::new(800),
            FlowerRunStatus::Finished(FlowerRunOutcome::Stopped)
        )]
    );
    Ok(())
}
