use super::*;

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn local_start_compensation_retries_terminal_persistence(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool.clone()).await?;
    let router = harness.router();
    let id = create(&router, "local-research").await?;
    install_lifecycle_failure_trigger(&pool, id, true).await?;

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
    assert_eq!(start_error["error"]["code"], "persistence_unavailable");
    wait_for_lifecycle_failures(&pool, 2).await?;
    assert_eq!(
        harness.control.store().get(id).await?.status,
        ExperimentStatus::Queued
    );
    allow_lifecycle_writes(&pool, id).await?;

    timeout(Duration::from_secs(2), async {
        loop {
            let record = harness
                .control
                .store()
                .get(id)
                .await
                .expect("reload compensated local start");
            if record.status == ExperimentStatus::Failed {
                assert_eq!(
                    record.failure_code.as_deref(),
                    Some("local_start_compensated")
                );
                assert_eq!(record.local_pid, None);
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
async fn pre_spawn_start_failure_retries_its_terminal_write(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool.clone()).await?;
    let router = harness.router();
    let id = create(&router, "local-research").await?;
    std::fs::create_dir_all(harness.data_root.join("runs").join(id.to_string()))?;
    install_lifecycle_failure_trigger(&pool, id, false).await?;
    let reconciler = harness.control.spawn_reconciler();

    let (start_status, start_error) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{id}/start"),
        None,
    )
    .await?;
    assert_eq!(
        start_status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "{start_error}"
    );
    assert_eq!(
        start_error["error"]["code"],
        "artifact_directory_unavailable"
    );
    assert!(
        start_error["error"]["details"]["backend_log"]
            .as_str()
            .is_some_and(|diagnostic| !diagnostic.is_empty())
    );
    assert_openapi_schema("ErrorEnvelope", &start_error);
    wait_for_lifecycle_failures(&pool, 2).await?;
    allow_lifecycle_writes(&pool, id).await?;

    timeout(Duration::from_secs(2), async {
        loop {
            let record = harness
                .control
                .store()
                .get(id)
                .await
                .expect("reload retained start failure");
            if record.status == ExperimentStatus::Failed {
                assert_eq!(
                    record.failure_code.as_deref(),
                    Some("artifact_directory_unavailable")
                );
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    reconciler.abort();
    let (get_status, failed) = call(
        &router,
        Method::GET,
        &format!("/api/v1/experiments/{id}"),
        None,
    )
    .await?;
    assert_eq!(get_status, StatusCode::OK, "{failed}");
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["failure"]["code"], "artifact_directory_unavailable");
    assert!(
        failed["failure"]["diagnostic"]
            .as_str()
            .is_some_and(|diagnostic| !diagnostic.is_empty())
    );
    assert_openapi_schema("Experiment", &failed);
    Ok(())
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn cancelled_ambiguous_flower_commit_keeps_compensation_outcome(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    sqlx::query("ALTER TABLE experiments DROP CONSTRAINT experiments_cancellation_reason_valid")
        .execute(&pool)
        .await?;
    sqlx::query(
        "ALTER TABLE experiments DROP CONSTRAINT experiments_cancellation_request_complete",
    )
    .execute(&pool)
    .await?;
    let flower = Arc::new(InMemoryFlowerBoundary::new(900));
    let flower_boundary = Arc::new(MutatingFlowerBoundary {
        inner: flower.clone(),
        pool: pool.clone(),
        mutation: SubmissionMutation::CommitRunningAndCorruptReload,
    });
    let harness = Harness::new_with_boundary(pool.clone(), flower, flower_boundary).await?;
    let id = create(&harness.router(), "flower-visible").await?;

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
        harness.flower.snapshot().await.cancellations,
        vec![FlowerRunId::new(900)]
    );

    sqlx::query("UPDATE experiments SET cancellation_reason = NULL WHERE id = $1")
        .bind(id)
        .execute(&pool)
        .await?;
    let reconciler = harness.control.spawn_reconciler();
    timeout(Duration::from_secs(2), async {
        loop {
            let record = harness
                .control
                .store()
                .get(id)
                .await
                .expect("reload ambiguous Flower start after repair");
            if record.status == ExperimentStatus::Failed {
                assert_eq!(
                    record.failure_code.as_deref(),
                    Some("flower_start_compensated")
                );
                assert_eq!(record.flower_run_id, Some(900));
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    reconciler.abort();
    let snapshot = harness.flower.snapshot().await;
    assert_eq!(snapshot.cancellations, vec![FlowerRunId::new(900)]);
    assert_eq!(snapshot.cancellation_attempts, vec![FlowerRunId::new(900)]);
    Ok(())
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn active_event_tail_is_withheld_but_terminal_tail_is_strict(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let harness = Harness::new(pool).await?;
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
    let artifact_path = harness
        .control
        .store()
        .get(id)
        .await?
        .artifact_path
        .expect("running artifact path");
    std::fs::write(artifact_path.join("events.jsonl"), b"{\"schema_version\":")?;

    let (active_status, active_metrics) = call(
        &router,
        Method::GET,
        &format!("/api/v1/experiments/{id}/metrics"),
        None,
    )
    .await?;
    assert_eq!(active_status, StatusCode::OK, "{active_metrics}");
    assert_eq!(active_metrics, json!([]));

    let (stop_status, stopped) = call(
        &router,
        Method::POST,
        &format!("/api/v1/experiments/{id}/stop"),
        None,
    )
    .await?;
    assert_eq!(stop_status, StatusCode::OK, "{stopped}");
    let (terminal_status, terminal_error) = call(
        &router,
        Method::GET,
        &format!("/api/v1/experiments/{id}/metrics"),
        None,
    )
    .await?;
    assert_eq!(
        terminal_status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{terminal_error}"
    );
    assert_eq!(terminal_error["error"]["code"], "artifact_invalid");
    Ok(())
}
