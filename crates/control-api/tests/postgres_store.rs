use std::error::Error;
use std::path::Path;

use control_api::store::{
    CancellationReason, ExecutionMode, ExperimentStatus, NewExperiment, PostgresStore, ProcessExit,
    StoreError, TerminalOutcome,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

fn config(mode: ExecutionMode) -> Value {
    json!({
        "execution": {
            "mode": mode.as_str()
        }
    })
}

async fn create_draft(
    store: &PostgresStore,
    mode: ExecutionMode,
) -> Result<control_api::store::ExperimentRecord, StoreError> {
    let id = Uuid::new_v4();
    store
        .create(NewExperiment::new(
            id,
            format!("experiment-{id}"),
            mode,
            config(mode),
        )?)
        .await
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn lifecycle_survives_store_restart_and_rejects_stale_revisions(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let store = PostgresStore::from_pool(pool.clone());
    let draft = create_draft(&store, ExecutionMode::LocalResearch).await?;
    assert_eq!(draft.status, ExperimentStatus::Draft);
    assert_eq!(draft.lifecycle_revision, 0);

    let queued = store
        .reserve_start(
            draft.id,
            draft.lifecycle_revision,
            config(ExecutionMode::LocalResearch),
            Path::new("/tmp/tdaw-test/run-local"),
        )
        .await?;
    assert_eq!(queued.status, ExperimentStatus::Queued);
    assert_eq!(queued.lifecycle_revision, 1);

    let restarted_store = PostgresStore::from_pool(pool.clone());
    let after_restart = restarted_store.get(draft.id).await?;
    assert_eq!(after_restart, queued);

    let running = restarted_store
        .mark_local_running(draft.id, queued.lifecycle_revision, 42_001, 1_700_000_001)
        .await?;
    assert_eq!(running.status, ExperimentStatus::Running);
    assert_eq!(running.local_pid, Some(42_001));
    assert_eq!(
        running.local_process_start_time_seconds,
        Some(1_700_000_001)
    );

    let stale_error = restarted_store
        .mark_terminal(
            draft.id,
            queued.lifecycle_revision,
            TerminalOutcome::Failed {
                code: "stale-supervisor".to_owned(),
                message: "must not overwrite newer state".to_owned(),
                diagnostic: None,
            },
            None,
        )
        .await
        .expect_err("a stale revision must not transition the experiment");
    assert!(matches!(
        stale_error,
        StoreError::TransitionConflict {
            actual_status: ExperimentStatus::Running,
            actual_revision,
            ..
        } if actual_revision == running.lifecycle_revision
    ));

    let stopping = restarted_store
        .request_stop(draft.id, running.lifecycle_revision)
        .await?;
    let stopped = restarted_store
        .mark_terminal(
            draft.id,
            stopping.lifecycle_revision,
            TerminalOutcome::Stopped,
            Some(ProcessExit::signal(15)?),
        )
        .await?;
    assert_eq!(stopped.status, ExperimentStatus::Stopped);
    assert_eq!(stopped.exit_signal, Some(15));
    assert!(stopped.stop_requested_at_utc.is_some());
    assert!(stopped.process_exited_at_utc.is_some());
    assert!(stopped.finished_at_utc.is_some());
    assert_eq!(stopped.cancellation_reason, Some(CancellationReason::User));

    let missing_request_error = sqlx::query(
        "UPDATE experiments SET stop_requested_at_utc = NULL, cancellation_reason = NULL \
         WHERE id = $1",
    )
    .bind(stopped.id)
    .execute(&pool)
    .await
    .expect_err("a stopped row must retain its user cancellation request");
    assert!(matches!(
        missing_request_error,
        sqlx::Error::Database(database)
            if database.constraint() == Some("experiments_stopped_after_request")
    ));
    assert!(
        restarted_store
            .list_reconciliation_candidates()
            .await?
            .is_empty()
    );
    Ok(())
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn artifact_paths_and_active_local_pids_are_unique(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let store = PostgresStore::from_pool(pool.clone());
    let first = create_draft(&store, ExecutionMode::LocalResearch).await?;
    let second = create_draft(&store, ExecutionMode::LocalResearch).await?;
    let shared_path = Path::new("/tmp/tdaw-test/unique-artifacts");

    let traversal_error = store
        .reserve_start(
            second.id,
            second.lifecycle_revision,
            config(ExecutionMode::LocalResearch),
            Path::new("/tmp/tdaw-test/../escape"),
        )
        .await
        .expect_err("artifact paths must be absolute and normalized");
    assert!(matches!(
        traversal_error,
        StoreError::InvalidInput {
            field: "artifact_path",
            ..
        }
    ));

    let first = store
        .reserve_start(
            first.id,
            first.lifecycle_revision,
            config(ExecutionMode::LocalResearch),
            shared_path,
        )
        .await?;
    let path_error = store
        .reserve_start(
            second.id,
            second.lifecycle_revision,
            config(ExecutionMode::LocalResearch),
            shared_path,
        )
        .await
        .expect_err("a run directory must have exactly one owner");
    assert!(matches!(
        path_error,
        StoreError::ArtifactPathInUse(path) if path == shared_path
    ));
    let unchanged_second = store.get(second.id).await?;
    assert_eq!(unchanged_second.status, ExperimentStatus::Draft);
    assert_eq!(unchanged_second.lifecycle_revision, 0);

    let second = store
        .reserve_start(
            second.id,
            unchanged_second.lifecycle_revision,
            config(ExecutionMode::LocalResearch),
            Path::new("/tmp/tdaw-test/other-artifacts"),
        )
        .await?;
    let first = store
        .mark_local_running(first.id, first.lifecycle_revision, 42_002, 1_700_000_002)
        .await?;
    let pid_error = store
        .mark_local_running(second.id, second.lifecycle_revision, 42_002, 1_700_000_003)
        .await
        .expect_err("two active experiments must not share a PID");
    assert!(matches!(pid_error, StoreError::ExecutionIdentityInUse));
    assert_eq!(first.local_pid, Some(42_002));
    assert_eq!(store.get(second.id).await?.status, ExperimentStatus::Queued);
    Ok(())
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires the isolated PostgreSQL integration task"]
async fn flower_run_ids_are_internal_distinct_and_unique_while_active(
    pool: PgPool,
) -> Result<(), Box<dyn Error>> {
    let store = PostgresStore::from_pool(pool.clone());
    let first = create_draft(&store, ExecutionMode::FlowerVisible).await?;
    let second = create_draft(&store, ExecutionMode::FlowerVisible).await?;
    let compensation = create_draft(&store, ExecutionMode::FlowerVisible).await?;
    let user_stopped = create_draft(&store, ExecutionMode::FlowerVisible).await?;

    let first = store
        .reserve_start(
            first.id,
            first.lifecycle_revision,
            config(ExecutionMode::FlowerVisible),
            Path::new("/tmp/tdaw-test/flower-first"),
        )
        .await?;
    let second = store
        .reserve_start(
            second.id,
            second.lifecycle_revision,
            config(ExecutionMode::FlowerVisible),
            Path::new("/tmp/tdaw-test/flower-second"),
        )
        .await?;
    let compensation = store
        .reserve_start(
            compensation.id,
            compensation.lifecycle_revision,
            config(ExecutionMode::FlowerVisible),
            Path::new("/tmp/tdaw-test/flower-compensation"),
        )
        .await?;
    let user_stopped = store
        .reserve_start(
            user_stopped.id,
            user_stopped.lifecycle_revision,
            config(ExecutionMode::FlowerVisible),
            Path::new("/tmp/tdaw-test/flower-user-stop"),
        )
        .await?;

    let first = store
        .mark_flower_running(first.id, first.lifecycle_revision, 91)
        .await?;
    assert_eq!(first.flower_run_id, Some(91));
    assert_eq!(first.local_pid, None);
    assert_ne!(first.id.to_string(), "91");

    let domain_error = sqlx::query("UPDATE experiments SET flower_run_id = $2 WHERE id = $1")
        .bind(first.id)
        .bind("18446744073709551616")
        .execute(&pool)
        .await
        .expect_err("PostgreSQL must enforce the unsigned 64-bit Flower ID domain");
    assert!(matches!(
        domain_error,
        sqlx::Error::Database(database)
            if database.constraint() == Some("experiments_flower_run_id_valid")
    ));

    let id_error = store
        .mark_flower_running(second.id, second.lifecycle_revision, 91)
        .await
        .expect_err("two active experiments must not share a Flower run ID");
    assert!(matches!(id_error, StoreError::ExecutionIdentityInUse));
    assert_eq!(store.get(second.id).await?.status, ExperimentStatus::Queued);

    let compensation = store
        .track_flower_start_compensation(compensation.id, compensation.lifecycle_revision, 92)
        .await?;
    assert_eq!(compensation.status, ExperimentStatus::Running);
    assert_eq!(compensation.flower_run_id, Some(92));
    assert_eq!(
        compensation.cancellation_reason,
        Some(CancellationReason::StartCompensation)
    );
    assert!(compensation.started_at_utc.is_some());
    assert!(compensation.stop_requested_at_utc.is_some());
    assert!(compensation.finished_at_utc.is_none());
    assert_eq!(
        PostgresStore::from_pool(pool.clone())
            .get(compensation.id)
            .await?,
        compensation
    );

    let user_stopped = store
        .request_stop(user_stopped.id, user_stopped.lifecycle_revision)
        .await?;
    assert_eq!(
        user_stopped.cancellation_reason,
        Some(CancellationReason::User)
    );
    let user_stopped = store
        .track_flower_start_compensation(user_stopped.id, user_stopped.lifecycle_revision, 93)
        .await?;
    assert_eq!(
        user_stopped.cancellation_reason,
        Some(CancellationReason::User),
        "submission compensation must preserve a racing user stop"
    );
    Ok(())
}
