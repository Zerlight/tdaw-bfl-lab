use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::http::{Method, StatusCode};
use control_api::api::{ControlPlane, ControlPlaneSettings, build_router};
use control_api::execution::{
    FlowerBoundaryFuture, FlowerRunBoundary, FlowerRunId, FlowerRunOutcome, FlowerRunStatus,
    FlowerSubmitRequest, InMemoryFlowerBoundary, LocalRunRequest, LocalRunnerProgram,
};
use control_api::registration::{
    FlowerIsolationMode, FlowerRegistrationSettings, FlowerRegistrationWriter,
};
use control_api::store::{CancellationReason, ExperimentStatus, PostgresStore};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use sysinfo::{Pid, ProcessStatus, System};
use tempfile::TempDir;
use tokio::time::timeout;

#[path = "api_lifecycle/regressions.rs"]
mod regressions;
#[path = "api_lifecycle/support.rs"]
mod support;
#[path = "api_lifecycle/updates.rs"]
mod updates;

use self::support::*;

const TEST_FLEET_CAPACITY: usize = 10;

#[test]
fn node_and_flower_round_timing_examples_match_openapi() {
    let client = json!({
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
            "validation": 0.0,
        },
        "anomaly_score": 0.0,
        "anomaly_innovation": 0.0,
        "trust": 1.0,
        "weight": 1.0,
        "weight_is_defined": true,
        "fingerprint": null,
        "node_timing": {
            "source": "client_reported",
            "phases_ms": {
                "startup": 1.0,
                "training": 5.0,
                "attack_injection": 0.5,
                "serialization": 0.5,
                "total": 7.5,
            },
        },
    });
    assert_openapi_schema("ClientDecision", &client);

    let mut historical_client = client;
    historical_client
        .as_object_mut()
        .expect("client fixture must be an object")
        .remove("node_timing");
    assert_openapi_schema("ClientDecision", &historical_client);

    assert_openapi_schema(
        "RoundMetric",
        &json!({
            "round": 1,
            "test_accuracy": 0.8,
            "test_loss": 0.5,
            "aggregation_method": "fedavg",
            "aggregation_variant": null,
            "aggregation_backend": "numpy",
            "detector": {
                "available": true,
                "reason": null,
                "low_weight_threshold": 0.01,
                "malicious_support": 0,
                "honest_support": 2,
                "honest_rejection_rate": 0.0,
                "accepted_count": 2,
                "tpr": null,
                "fpr": 0.0,
                "precision": null,
                "f1": null,
                "malicious_weight_mass": 0.0,
                "weight_entropy": 0.69,
            },
            "oracle_honest_mean_distance": 0.0,
            "timing_ms": {
                "aggregation_wall": 3.0,
                "test_evaluation": 4.0,
                "round_wall": 20.0,
                "flower_round_through_aggregation": 19.0,
                "flower_client_total_max": 12.0,
                "flower_transport_and_scheduling_residual": 4.0,
            },
            "approximate_communication_bytes": 1000,
        }),
    );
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

    async fn new_with_reconciliation_interval(
        pool: PgPool,
        reconciliation_interval: Duration,
    ) -> Result<Self, Box<dyn Error>> {
        let flower = Arc::new(InMemoryFlowerBoundary::new(700));
        let flower_boundary: Arc<dyn FlowerRunBoundary> = flower.clone();
        Self::new_with_boundary_and_interval(pool, flower, flower_boundary, reconciliation_interval)
            .await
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
        Self::new_with_boundary_and_interval(
            pool,
            flower,
            flower_boundary,
            Duration::from_millis(20),
        )
        .await
    }

    async fn new_with_boundary_and_interval(
        pool: PgPool,
        flower: Arc<InMemoryFlowerBoundary>,
        flower_boundary: Arc<dyn FlowerRunBoundary>,
        reconciliation_interval: Duration,
    ) -> Result<Self, Box<dyn Error>> {
        Self::new_with_boundary_and_timing(
            pool,
            flower,
            flower_boundary,
            Duration::from_secs(2),
            reconciliation_interval,
        )
        .await
    }

    async fn new_with_boundary_and_timing(
        pool: PgPool,
        flower: Arc<InMemoryFlowerBoundary>,
        flower_boundary: Arc<dyn FlowerRunBoundary>,
        stop_timeout: Duration,
        reconciliation_interval: Duration,
    ) -> Result<Self, Box<dyn Error>> {
        let temp = TempDir::new()?;
        let data_root = temp.path().join("data");
        let registry = temp.path().join("registry");
        std::fs::create_dir_all(&registry)?;
        let transport_map = temp.path().join("transport-node-map.json");
        let transport_nodes = (0..TEST_FLEET_CAPACITY)
            .map(|partition_id| {
                json!({
                    "client_id": format!("client-{partition_id:02}"),
                    "partition_id": partition_id,
                    "compose_service": format!("supernode-{partition_id:02}"),
                    "observed_node_id": (9001 + partition_id).to_string(),
                    "auth_public_key_sha256": format!("{partition_id:064x}")
                })
            })
            .collect::<Vec<_>>();
        let transport_map_bytes = serde_json::to_vec(&json!({
            "schema_version": "1.0.0",
            "topology_manifest": "deploy/flower/topology.json",
            "flower_version": "1.32.1",
            "nodes": transport_nodes
        }))?;
        std::fs::write(&transport_map, &transport_map_bytes)?;
        let deployment_evidence = temp.path().join("deployment-evidence.subprocess.json");
        let service = |name: &str, role: &str, image: &str, image_id: usize| {
            json!({
                "service": name,
                "role": role,
                "image_reference": image,
                "image_id": format!("sha256:{image_id:064x}"),
                "platform": "linux/amd64",
                "cpu_limit": {"value": null, "policy": "unbounded_host_default"},
                "memory_limit": {"value": null, "policy": "unbounded_host_default"}
            })
        };
        let mut services = vec![service(
            "superlink",
            "superlink",
            "tdaw/flower-superlink:1.32.1",
            1,
        )];
        for partition_id in 0..TEST_FLEET_CAPACITY {
            services.push(service(
                &format!("supernode-{partition_id:02}"),
                "supernode",
                "tdaw/flower-supernode:1.32.1",
                partition_id + 2,
            ));
        }
        std::fs::write(
            &deployment_evidence,
            serde_json::to_vec_pretty(&json!({
                "schema_version": "1.0.0",
                "flower_version": "1.32.1",
                "isolation_mode": "subprocess",
                "compose_project": "tdaw-flower-integration",
                "topology": {
                    "manifest": "deploy/flower/topology.json",
                    "sha256": "d".repeat(64)
                },
                "transport_map": {
                    "file_name": "transport-node-map.json",
                    "sha256": format!("{:x}", Sha256::digest(&transport_map_bytes))
                },
                "resolved_policy_sha256": "e".repeat(64),
                "image_provenance": {
                    "revision_label": "f".repeat(40),
                    "dirty_label": "false",
                    "binding": "running_image_id_and_oci_labels"
                },
                "measurements_ms": {
                    "image_build": 0.0,
                    "service_startup": 0.0,
                    "readiness": 0.0
                },
                "authentication": {
                    "fleet_tls": true,
                    "supernode_public_key_auth": true,
                    "appio_scope": "colocated_subprocess",
                    "appio_tls": false,
                    "superexec_hmac_auth": false
                },
                "node_count": TEST_FLEET_CAPACITY,
                "service_count": services.len(),
                "services": services
            }))?,
        )?;
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/local_runner_stub.sh");
        let runner = LocalRunnerProgram::new(fixture.into_os_string(), Vec::<OsString>::new())?;
        let registration = FlowerRegistrationWriter::new(FlowerRegistrationSettings {
            registry_directory: registry.clone(),
            transport_map_path: transport_map,
            deployment_evidence_path: deployment_evidence,
            container_artifact_root: PathBuf::from("/app/artifacts"),
            flower_version: "1.32.1".to_owned(),
            isolation_mode: FlowerIsolationMode::Subprocess,
        })?;
        let flower_control_directory = temp.path().join("flower-control");
        let control = ControlPlane::new(
            PostgresStore::from_pool(pool),
            ControlPlaneSettings {
                data_root: data_root.clone(),
                local_runner: runner.clone(),
                flower_control_directory: flower_control_directory.clone(),
                stop_timeout,
                reconciliation_interval,
                update_poll_interval: Duration::from_millis(20),
                max_update_streams: 4,
            },
            flower_boundary.clone(),
            registration.clone(),
        )?;
        flower
            .set_nodes(
                (0..TEST_FLEET_CAPACITY)
                    .map(|partition_id| {
                        control_api::execution::FlowerNode::new(9001 + partition_id as u64, true)
                    })
                    .collect(),
            )
            .await;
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
                update_poll_interval: Duration::from_millis(20),
                max_update_streams: 4,
            },
            self.flower_boundary.clone(),
            self.registration.clone(),
        )?)
    }
}

#[derive(Clone, Copy)]
enum SubmissionMutation {
    BumpRevision,
    CommitRunningAndCorruptReload,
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
            match self.mutation {
                SubmissionMutation::BumpRevision => {
                    sqlx::query(
                        "UPDATE experiments SET lifecycle_revision = lifecycle_revision + 1, \
                         updated_at_utc = clock_timestamp() WHERE id = $1",
                    )
                    .bind(request.project_run_id())
                    .execute(&self.pool)
                    .await
                    .expect("test boundary must invalidate the normal Flower lifecycle CAS");
                }
                SubmissionMutation::CommitRunningAndCorruptReload => {
                    sqlx::query(
                        "UPDATE experiments SET status = 'running', flower_run_id = $2, \
                         started_at_utc = clock_timestamp(), cancellation_reason = 'test-corrupt', \
                         updated_at_utc = clock_timestamp(), \
                         lifecycle_revision = lifecycle_revision + 1 \
                         WHERE id = $1 AND status = 'queued'",
                    )
                    .bind(request.project_run_id())
                    .bind(run_id.to_string())
                    .execute(&self.pool)
                    .await
                    .expect("test boundary must create an ambiguously committed Flower start");
                }
            }
            Ok(run_id)
        })
    }

    fn cancel<'a>(&'a self, run_id: FlowerRunId) -> FlowerBoundaryFuture<'a, ()> {
        self.inner.cancel(run_id)
    }

    fn status<'a>(&'a self, run_id: FlowerRunId) -> FlowerBoundaryFuture<'a, FlowerRunStatus> {
        self.inner.status(run_id)
    }

    fn list_nodes(&self) -> FlowerBoundaryFuture<'_, Vec<control_api::execution::FlowerNode>> {
        self.inner.list_nodes()
    }
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn deployment_readiness_reports_capacity_and_gates_before_reservation(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool).await?;
    let router = harness.router();

    let (ready_status, ready) =
        call(&router, Method::GET, "/api/v1/deployment-readiness", None).await?;
    assert_eq!(ready_status, StatusCode::OK, "{ready}");
    assert_eq!(ready["status"], "ready");
    assert_eq!(ready["flower"]["provisioned_node_count"], 10);
    assert_eq!(ready["flower"]["online_node_count"], 10);
    assert_eq!(ready["flower"]["runnable_client_capacity"], 10);
    assert_openapi_schema("DeploymentReadiness", &ready);

    harness
        .flower
        .set_nodes(
            (0..TEST_FLEET_CAPACITY)
                .map(|partition_id| {
                    control_api::execution::FlowerNode::new(
                        9001 + partition_id as u64,
                        partition_id < 2,
                    )
                })
                .collect(),
        )
        .await;
    let (degraded_status, degraded) =
        call(&router, Method::GET, "/api/v1/deployment-readiness", None).await?;
    assert_eq!(degraded_status, StatusCode::OK, "{degraded}");
    assert_eq!(degraded["status"], "degraded");
    assert_eq!(degraded["flower"]["online_node_count"], 2);
    assert_eq!(degraded["flower"]["runnable_client_capacity"], 2);
    assert_eq!(
        degraded["flower"]["issues"][0]["code"],
        "flower_nodes_unavailable"
    );
    assert_openapi_schema("DeploymentReadiness", &degraded);

    let id = create(&router, "flower-visible").await?;
    let (start_status, start_error) = call(
        &router,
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
    assert_eq!(start_error["error"]["code"], "deployment_not_ready");
    assert_eq!(start_error["error"]["details"]["requested_clients"], 3);
    assert_eq!(
        start_error["error"]["details"]["runnable_client_capacity"],
        2
    );
    assert!(
        start_error["error"]["details"]["backend_log"]
            .as_str()
            .is_some_and(|message| !message.is_empty())
    );
    assert_openapi_schema("ErrorEnvelope", &start_error);

    let draft = harness.control.store().get(id).await?;
    assert_eq!(draft.status, ExperimentStatus::Draft);
    assert_eq!(draft.lifecycle_revision, 0);
    assert!(draft.artifact_path.is_none());
    assert!(harness.flower.snapshot().await.submissions.is_empty());
    Ok(())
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
async fn stop_preserves_a_local_process_that_already_completed(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new_with_reconciliation_interval(pool, Duration::from_secs(5)).await?;
    let router = harness.router();
    let id = create(&router, "local-research").await?;
    let (start_status, started) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{id}/start"),
        None,
    )
    .await?;
    assert_eq!(start_status, StatusCode::OK, "{started}");

    let record = harness.control.store().get(id).await?;
    let pid = record.local_pid.expect("running local process ID");
    let artifact_path = record.artifact_path.expect("reserved artifact path");
    std::fs::write(artifact_path.join(".control-stop-request"), b"stop\n")?;
    timeout(Duration::from_secs(2), async {
        loop {
            let system = System::new_all();
            match system.process(Pid::from_u32(pid)) {
                None => break,
                Some(process)
                    if matches!(
                        process.status(),
                        ProcessStatus::Zombie | ProcessStatus::Dead
                    ) =>
                {
                    break;
                }
                Some(_) => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        }
    })
    .await?;

    let (stop_status, terminal) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{id}/stop"),
        None,
    )
    .await?;
    assert_eq!(stop_status, StatusCode::OK, "{terminal}");
    assert_eq!(terminal["status"], "completed");
    let record = harness.control.store().get(id).await?;
    assert_eq!(record.status, ExperimentStatus::Completed);
    assert_eq!(record.exit_code, Some(0));
    Ok(())
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn local_monitor_retries_terminal_persistence_after_postgres_recovers(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool.clone()).await?;
    let router = harness.router();
    let id = create(&router, "local-research").await?;
    let (start_status, started) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{id}/start"),
        None,
    )
    .await?;
    assert_eq!(start_status, StatusCode::OK, "{started}");
    let record = harness.control.store().get(id).await?;
    let artifact_path = record.artifact_path.expect("reserved artifact path");

    install_lifecycle_failure_trigger(&pool, id, false).await?;
    std::fs::write(artifact_path.join(".control-stop-request"), b"stop\n")?;
    wait_for_lifecycle_failure(&pool).await?;
    allow_lifecycle_writes(&pool, id).await?;

    timeout(Duration::from_secs(2), async {
        loop {
            let record = harness
                .control
                .store()
                .get(id)
                .await
                .expect("reload local lifecycle after PostgreSQL recovery");
            if record.status == ExperimentStatus::Completed {
                assert_eq!(record.exit_code, Some(0));
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    Ok(())
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn local_stop_retries_terminal_persistence_after_postgres_recovers(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool.clone()).await?;
    let router = harness.router();
    let id = create(&router, "local-research").await?;
    let (start_status, started) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{id}/start"),
        None,
    )
    .await?;
    assert_eq!(start_status, StatusCode::OK, "{started}");

    install_lifecycle_failure_trigger(&pool, id, false).await?;
    let (stop_status, stop_error) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{id}/stop"),
        None,
    )
    .await?;
    assert_eq!(stop_status, StatusCode::SERVICE_UNAVAILABLE, "{stop_error}");
    assert_eq!(stop_error["error"]["code"], "persistence_unavailable");
    wait_for_lifecycle_failure(&pool).await?;

    let draining_control = harness.control.clone();
    let mut drain = tokio::spawn(async move {
        draining_control.drain_pending_lifecycle_work().await;
    });
    assert!(
        timeout(Duration::from_millis(100), &mut drain)
            .await
            .is_err(),
        "graceful drain returned while a local terminal observation was unpersisted"
    );
    allow_lifecycle_writes(&pool, id).await?;

    timeout(Duration::from_secs(2), async {
        loop {
            let record = harness
                .control
                .store()
                .get(id)
                .await
                .expect("reload stopped local lifecycle after PostgreSQL recovery");
            if record.status == ExperimentStatus::Stopped {
                assert!(record.exit_signal.is_some());
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    timeout(Duration::from_secs(2), drain).await??;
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
async fn flower_secaggplus_uses_the_existing_federation_boundary(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool).await?;
    let router = harness.router();
    let id = create(&router, "flower-secaggplus").await?;

    let (start_status, started) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{id}/start"),
        None,
    )
    .await?;
    assert_eq!(start_status, StatusCode::OK, "{started}");
    assert_eq!(started["status"], "running");

    let registration: Value =
        serde_json::from_slice(&std::fs::read(harness.registry.join(format!("{id}.json")))?)?;
    assert_eq!(
        registration["experiment_config"]["execution"]["mode"],
        "flower-secaggplus"
    );
    assert_eq!(harness.flower.snapshot().await.submissions.len(), 1);

    let (stop_status, stopped) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{id}/stop"),
        None,
    )
    .await?;
    assert_eq!(stop_status, StatusCode::OK, "{stopped}");
    assert_eq!(stopped["status"], "stopped");
    Ok(())
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn flower_failure_projects_bounded_backend_diagnostics(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool).await?;
    let router = harness.router();
    let id = create(&router, "flower-visible").await?;
    let (start_status, started) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{id}/start"),
        None,
    )
    .await?;
    assert_eq!(start_status, StatusCode::OK, "{started}");

    let running = harness.control.store().get(id).await?;
    let run_dir = running.artifact_path.as_ref().expect("artifact path");
    std::fs::create_dir_all(run_dir)?;
    std::fs::write(
        run_dir.join("summary.json"),
        serde_json::to_vec(&json!({
            "error_type": "RuntimeError",
            "error_message": "client training failed",
            "traceback": "safe traceback excerpt"
        }))?,
    )?;
    let flower_run_id = FlowerRunId::new(running.flower_run_id.expect("Flower run ID"));
    harness
        .flower
        .set_status(
            flower_run_id,
            FlowerRunStatus::Finished(FlowerRunOutcome::Failed),
        )
        .await?;

    harness.control.reconcile_startup().await?;
    let (get_status, failed) = call(
        &router,
        Method::GET,
        &format!("/api/v1/experiments/{id}"),
        None,
    )
    .await?;
    assert_eq!(get_status, StatusCode::OK, "{failed}");
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["failure"]["code"], "flower_run_failed");
    assert_eq!(
        failed["failure"]["diagnostic"],
        "RuntimeError\nclient training failed\nsafe traceback excerpt"
    );
    assert_openapi_schema("Experiment", &failed);

    let (list_status, experiments) =
        call(&router, Method::GET, "/api/v1/experiments", None).await?;
    assert_eq!(list_status, StatusCode::OK, "{experiments}");
    let listed = experiments
        .as_array()
        .and_then(|records| records.iter().find(|record| record["id"] == id.to_string()))
        .expect("failed experiment in list response");
    assert_eq!(listed["failure"]["diagnostic"], Value::Null);
    assert_openapi_schema("ExperimentSummary", listed);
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
        mutation: SubmissionMutation::BumpRevision,
    });
    let harness = Harness::new_with_boundary(pool.clone(), flower, flower_boundary).await?;
    let id = create(&harness.router(), "flower-visible").await?;
    install_lifecycle_failure_trigger(&pool, id, true).await?;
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
    wait_for_lifecycle_failures(&pool, 4).await?;
    assert_eq!(
        harness.flower.snapshot().await.cancellations,
        vec![FlowerRunId::new(800)]
    );
    allow_lifecycle_writes(&pool, id).await?;

    timeout(Duration::from_secs(2), async {
        loop {
            let record = harness
                .control
                .store()
                .get(id)
                .await
                .expect("reload compensated Flower lifecycle");
            if record.status == ExperimentStatus::Failed {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    reconciler.abort();

    let record = harness.control.store().get(id).await?;
    assert_eq!(record.status, ExperimentStatus::Failed);
    assert_eq!(
        record.failure_code.as_deref(),
        Some("flower_start_compensated")
    );
    assert_eq!(record.flower_run_id, Some(800));
    let snapshot = harness.flower.snapshot().await;
    assert_eq!(
        snapshot.statuses,
        vec![(
            FlowerRunId::new(800),
            FlowerRunStatus::Finished(FlowerRunOutcome::Stopped)
        )]
    );
    assert_eq!(
        snapshot.cancellation_attempts,
        vec![FlowerRunId::new(800), FlowerRunId::new(800)]
    );
    Ok(())
}
