//! Durable PostgreSQL storage for experiment lifecycle metadata.

use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::migrate::Migrator;
use sqlx::postgres::PgPoolOptions;
use sqlx::{FromRow, PgPool};
use thiserror::Error;
use uuid::Uuid;

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Maximum persisted and API-exposed failure diagnostic length.
pub const MAX_FAILURE_DIAGNOSTIC_CHARS: usize = 4_096;

/// A persisted experiment lifecycle status.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExperimentStatus {
    /// The experiment exists but has not reserved runtime resources.
    Draft,
    /// Its configuration and artifact path are reserved, but execution is not running yet.
    Queued,
    /// A local process or Flower run is active.
    Running,
    /// Execution finished successfully.
    Completed,
    /// Execution failed or could not be reconciled.
    Failed,
    /// Execution was stopped by request.
    Stopped,
}

impl ExperimentStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }

    fn parse(value: &str, id: Uuid) -> Result<Self, StoreError> {
        match value {
            "draft" => Ok(Self::Draft),
            "queued" => Ok(Self::Queued),
            "running" => Ok(Self::Running),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            "stopped" => Ok(Self::Stopped),
            value => Err(StoreError::CorruptRecord {
                id,
                field: "status",
                value: value.to_owned(),
            }),
        }
    }
}

/// Why the control plane is trying to cancel an active execution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CancellationReason {
    /// A caller explicitly requested that the experiment stop.
    User,
    /// Flower accepted a run whose normal lifecycle transition could not be confirmed.
    StartCompensation,
}

impl CancellationReason {
    fn parse(value: &str, id: Uuid) -> Result<Self, StoreError> {
        match value {
            "user" => Ok(Self::User),
            "start-compensation" => Ok(Self::StartCompensation),
            value => Err(StoreError::CorruptRecord {
                id,
                field: "cancellation_reason",
                value: value.to_owned(),
            }),
        }
    }
}

/// The runtime boundary used by an experiment.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum ExecutionMode {
    /// The deterministic single-process research runner.
    #[serde(rename = "local-research")]
    LocalResearch,
    /// A visible-update run submitted to an existing Flower federation.
    #[serde(rename = "flower-visible")]
    FlowerVisible,
    /// An aggregate-only SecAgg+ run submitted to an existing Flower federation.
    #[serde(rename = "flower-secaggplus")]
    FlowerSecaggplus,
}

impl ExecutionMode {
    /// Returns the shared-contract spelling of this execution mode.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LocalResearch => "local-research",
            Self::FlowerVisible => "flower-visible",
            Self::FlowerSecaggplus => "flower-secaggplus",
        }
    }

    fn parse(value: &str, id: Uuid) -> Result<Self, StoreError> {
        match value {
            "local-research" => Ok(Self::LocalResearch),
            "flower-visible" => Ok(Self::FlowerVisible),
            "flower-secaggplus" => Ok(Self::FlowerSecaggplus),
            value => Err(StoreError::CorruptRecord {
                id,
                field: "execution_mode",
                value: value.to_owned(),
            }),
        }
    }
}

/// Validated input for creating a draft experiment.
#[derive(Clone, Debug)]
pub struct NewExperiment {
    id: Uuid,
    name: String,
    execution_mode: ExecutionMode,
    config: Value,
}

impl NewExperiment {
    /// Builds a draft experiment after checking store-level invariants.
    pub fn new(
        id: Uuid,
        name: impl Into<String>,
        execution_mode: ExecutionMode,
        config: Value,
    ) -> Result<Self, StoreError> {
        let name = name.into();
        if name.is_empty() || name.trim() != name {
            return Err(StoreError::InvalidInput {
                field: "name",
                message: "must be non-empty and have no surrounding whitespace".to_owned(),
            });
        }
        require_object(&config, "config")?;
        if config.pointer("/execution/mode").and_then(Value::as_str)
            != Some(execution_mode.as_str())
        {
            return Err(StoreError::InvalidInput {
                field: "config.execution.mode",
                message: format!("must equal {}", execution_mode.as_str()),
            });
        }
        Ok(Self {
            id,
            name,
            execution_mode,
            config,
        })
    }
}

/// Exit information observed from a supervised local process.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessExit {
    exit_code: Option<i32>,
    exit_signal: Option<i32>,
}

impl ProcessExit {
    /// Records a normal process exit code.
    pub const fn code(exit_code: i32) -> Self {
        Self {
            exit_code: Some(exit_code),
            exit_signal: None,
        }
    }

    /// Records a Unix process termination signal.
    pub fn signal(exit_signal: i32) -> Result<Self, StoreError> {
        if exit_signal <= 0 {
            return Err(StoreError::InvalidInput {
                field: "exit_signal",
                message: "must be positive".to_owned(),
            });
        }
        Ok(Self {
            exit_code: None,
            exit_signal: Some(exit_signal),
        })
    }

    /// Records that process exit was observed without a portable code or signal.
    pub const fn unknown() -> Self {
        Self {
            exit_code: None,
            exit_signal: None,
        }
    }
}

/// The terminal lifecycle result to persist.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TerminalOutcome {
    /// Execution completed successfully.
    Completed,
    /// Execution failed with an actionable stable code and human-readable detail.
    Failed {
        /// A stable machine-readable failure category.
        code: String,
        /// A human-readable failure explanation.
        message: String,
        /// A bounded diagnostic excerpt extracted from trusted run artifacts or a boundary error.
        diagnostic: Option<String>,
    },
    /// Execution stopped after an explicit stop request.
    Stopped,
}

/// Complete control-plane metadata for one experiment.
#[derive(Clone, Debug, PartialEq)]
pub struct ExperimentRecord {
    /// Project-scoped UUID used by artifacts, events, and the public API.
    pub id: Uuid,
    /// Human-readable experiment name.
    pub name: String,
    /// Current durable lifecycle status.
    pub status: ExperimentStatus,
    /// Runtime boundary selected by the experiment config.
    pub execution_mode: ExecutionMode,
    /// Submitted experiment configuration.
    pub config: Value,
    /// Fully resolved configuration reserved at start time.
    pub resolved_config: Option<Value>,
    /// Unique filesystem directory owned by this run's artifact writer.
    pub artifact_path: Option<PathBuf>,
    /// Persisted operating-system process ID for a local runner.
    pub local_pid: Option<u32>,
    /// OS-reported process birth time in Unix epoch seconds for PID reuse detection.
    pub local_process_start_time_seconds: Option<u64>,
    /// Flower's internal run ID, distinct from [`Self::id`].
    pub flower_run_id: Option<u64>,
    /// Normal local-process exit code, when observed.
    pub exit_code: Option<i32>,
    /// Unix local-process exit signal, when observed.
    pub exit_signal: Option<i32>,
    /// Stable failure category for failed experiments.
    pub failure_code: Option<String>,
    /// Human-readable detail for failed experiments.
    pub failure_message: Option<String>,
    /// Bounded diagnostic excerpt for failed experiments.
    pub failure_diagnostic: Option<String>,
    /// Compare-and-set revision for lifecycle mutations.
    pub lifecycle_revision: i64,
    /// Row creation time in UTC.
    pub created_at_utc: DateTime<Utc>,
    /// Last metadata mutation time in UTC.
    pub updated_at_utc: DateTime<Utc>,
    /// Time the start reservation was committed.
    pub queued_at_utc: Option<DateTime<Utc>>,
    /// Time the execution identity was persisted.
    pub started_at_utc: Option<DateTime<Utc>>,
    /// Time a user stop or start-compensation cancellation was persisted.
    pub stop_requested_at_utc: Option<DateTime<Utc>>,
    /// Durable reason for cancelling an active execution.
    pub cancellation_reason: Option<CancellationReason>,
    /// Time a local process exit was observed.
    pub process_exited_at_utc: Option<DateTime<Utc>>,
    /// Time a terminal lifecycle result was persisted.
    pub finished_at_utc: Option<DateTime<Utc>>,
    /// Last time startup or periodic reconciliation inspected this execution.
    pub last_reconciled_at_utc: Option<DateTime<Utc>>,
}

/// Minimal durable state needed by live experiment projections and update streams.
#[derive(Clone, Debug, PartialEq)]
pub struct ExperimentUpdateState {
    /// Project-scoped experiment UUID.
    pub id: Uuid,
    /// Current durable lifecycle status.
    pub status: ExperimentStatus,
    /// Runtime boundary selected by the experiment config.
    pub execution_mode: ExecutionMode,
    /// Unique run directory, once start has been reserved.
    pub artifact_path: Option<PathBuf>,
    /// Monotonic compare-and-set revision for meaningful lifecycle mutations.
    pub lifecycle_revision: i64,
    /// Time a terminal lifecycle result was persisted.
    pub finished_at_utc: Option<DateTime<Utc>>,
}

/// Typed persistence and lifecycle consistency failures.
#[derive(Debug, Error)]
pub enum StoreError {
    /// Input violated a store-level invariant.
    #[error("invalid {field}: {message}")]
    InvalidInput {
        /// The rejected input field.
        field: &'static str,
        /// The invariant that was violated.
        message: String,
    },
    /// The requested experiment does not exist.
    #[error("experiment {0} not found")]
    NotFound(Uuid),
    /// The requested UUID is already present.
    #[error("experiment {0} already exists")]
    DuplicateExperiment(Uuid),
    /// Another experiment already owns the requested artifact path.
    #[error("artifact path is already reserved: {0}")]
    ArtifactPathInUse(PathBuf),
    /// Another active experiment already owns the external execution identity.
    #[error("execution identity is already active")]
    ExecutionIdentityInUse,
    /// A compare-and-set lifecycle mutation observed stale state.
    #[error(
        "experiment {id} expected {expected_statuses} at revision {expected_revision}, \
         found {actual_status:?} at revision {actual_revision}"
    )]
    TransitionConflict {
        /// Experiment whose lifecycle changed concurrently or was ineligible.
        id: Uuid,
        /// Human-readable set of statuses accepted by the mutation.
        expected_statuses: &'static str,
        /// Revision observed by the caller.
        expected_revision: i64,
        /// Status found after the conditional update did not match.
        actual_status: ExperimentStatus,
        /// Revision found after the conditional update did not match.
        actual_revision: i64,
    },
    /// Persisted data did not decode into the domain model.
    #[error("experiment {id} has invalid persisted {field}: {value}")]
    CorruptRecord {
        /// Experiment containing invalid metadata.
        id: Uuid,
        /// Invalid database field.
        field: &'static str,
        /// Rejected persisted value.
        value: String,
    },
    /// A database operation failed.
    #[error("PostgreSQL operation failed: {0}")]
    Database(#[from] sqlx::Error),
    /// A schema migration failed.
    #[error("PostgreSQL migration failed: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
}

/// PostgreSQL-backed experiment metadata store.
#[derive(Clone, Debug)]
pub struct PostgresStore {
    pool: PgPool,
}

impl PostgresStore {
    /// Connects a bounded SQLx pool to PostgreSQL.
    pub async fn connect(database_url: &str, max_connections: u32) -> Result<Self, StoreError> {
        if max_connections == 0 {
            return Err(StoreError::InvalidInput {
                field: "max_connections",
                message: "must be positive".to_owned(),
            });
        }
        let pool = PgPoolOptions::new()
            .max_connections(max_connections)
            .connect(database_url)
            .await?;
        Ok(Self { pool })
    }

    /// Wraps an existing PostgreSQL pool, primarily for isolated tests.
    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Applies all embedded control API migrations.
    pub async fn migrate(&self) -> Result<(), StoreError> {
        MIGRATOR.run(&self.pool).await?;
        Ok(())
    }

    /// Checks that the database accepts a query.
    pub async fn ping(&self) -> Result<(), StoreError> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }

    /// Persists a new draft experiment.
    pub async fn create(&self, experiment: NewExperiment) -> Result<ExperimentRecord, StoreError> {
        let row = sqlx::query_as::<_, ExperimentRow>(
            "INSERT INTO experiments (id, name, execution_mode, config) \
             VALUES ($1, $2, $3, $4) RETURNING *",
        )
        .bind(experiment.id)
        .bind(experiment.name)
        .bind(experiment.execution_mode.as_str())
        .bind(experiment.config)
        .fetch_one(&self.pool)
        .await
        .map_err(|error| map_write_error(error, experiment.id, None))?;
        row.try_into()
    }

    /// Returns every experiment ordered newest first.
    pub async fn list(&self) -> Result<Vec<ExperimentRecord>, StoreError> {
        let rows = sqlx::query_as::<_, ExperimentRow>(
            "SELECT * FROM experiments ORDER BY created_at_utc DESC, id DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    /// Returns one experiment by project UUID.
    pub async fn get(&self, id: Uuid) -> Result<ExperimentRecord, StoreError> {
        let row = sqlx::query_as::<_, ExperimentRow>("SELECT * FROM experiments WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(StoreError::NotFound(id))?;
        row.try_into()
    }

    /// Returns the small lifecycle projection used by high-frequency live readers.
    pub async fn get_update_state(&self, id: Uuid) -> Result<ExperimentUpdateState, StoreError> {
        let row = sqlx::query_as::<_, ExperimentUpdateRow>(
            "SELECT id, status, execution_mode, artifact_path, lifecycle_revision, \
             finished_at_utc FROM experiments WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(StoreError::NotFound(id))?;
        row.try_into()
    }

    /// Atomically reserves a resolved config and unique artifact path for a draft.
    pub async fn reserve_start(
        &self,
        id: Uuid,
        expected_revision: i64,
        resolved_config: Value,
        artifact_path: &Path,
    ) -> Result<ExperimentRecord, StoreError> {
        require_object(&resolved_config, "resolved_config")?;
        let artifact_path = validate_artifact_path(artifact_path)?;
        let row = sqlx::query_as::<_, ExperimentRow>(
            "UPDATE experiments SET status = 'queued', resolved_config = $3, \
             artifact_path = $4, queued_at_utc = clock_timestamp(), \
             updated_at_utc = clock_timestamp(), lifecycle_revision = lifecycle_revision + 1 \
             WHERE id = $1 AND status = 'draft' AND lifecycle_revision = $2 RETURNING *",
        )
        .bind(id)
        .bind(expected_revision)
        .bind(resolved_config)
        .bind(artifact_path)
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| map_write_error(error, id, Some(Path::new(artifact_path))))?;
        self.finish_transition(row, id, "draft", expected_revision)
            .await
    }

    /// Persists a spawned local runner PID and transitions `queued` to `running`.
    pub async fn mark_local_running(
        &self,
        id: Uuid,
        expected_revision: i64,
        local_pid: u32,
        local_process_start_time_seconds: u64,
    ) -> Result<ExperimentRecord, StoreError> {
        if local_pid == 0 {
            return Err(StoreError::InvalidInput {
                field: "local_pid",
                message: "must be positive".to_owned(),
            });
        }
        let local_process_start_time_seconds = i64::try_from(local_process_start_time_seconds)
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| StoreError::InvalidInput {
                field: "local_process_start_time_seconds",
                message: "must fit a positive signed 64-bit integer".to_owned(),
            })?;
        let row = sqlx::query_as::<_, ExperimentRow>(
            "UPDATE experiments SET status = 'running', local_pid = $3, \
             local_process_start_time_seconds = $4, \
             started_at_utc = clock_timestamp(), updated_at_utc = clock_timestamp(), \
             lifecycle_revision = lifecycle_revision + 1 \
             WHERE id = $1 AND status = 'queued' AND execution_mode = 'local-research' \
             AND stop_requested_at_utc IS NULL AND lifecycle_revision = $2 RETURNING *",
        )
        .bind(id)
        .bind(expected_revision)
        .bind(i64::from(local_pid))
        .bind(local_process_start_time_seconds)
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| map_write_error(error, id, None))?;
        self.finish_transition(
            row,
            id,
            "queued local-research without a stop request",
            expected_revision,
        )
        .await
    }

    /// Persists the internal Flower run ID and transitions `queued` to `running`.
    pub async fn mark_flower_running(
        &self,
        id: Uuid,
        expected_revision: i64,
        flower_run_id: u64,
    ) -> Result<ExperimentRecord, StoreError> {
        let row = sqlx::query_as::<_, ExperimentRow>(
            "UPDATE experiments SET status = 'running', flower_run_id = $3, \
             started_at_utc = clock_timestamp(), updated_at_utc = clock_timestamp(), \
             lifecycle_revision = lifecycle_revision + 1 \
             WHERE id = $1 AND status = 'queued' AND execution_mode <> 'local-research' \
             AND stop_requested_at_utc IS NULL AND lifecycle_revision = $2 RETURNING *",
        )
        .bind(id)
        .bind(expected_revision)
        .bind(flower_run_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| map_write_error(error, id, None))?;
        self.finish_transition(
            row,
            id,
            "queued Flower mode without a stop request",
            expected_revision,
        )
        .await
    }

    /// Durably retains an accepted Flower ID while cancellation compensates a failed start.
    ///
    /// A user stop that raced with submission remains a user cancellation; otherwise this
    /// transition creates an internal start-compensation cancellation request.
    pub async fn track_flower_start_compensation(
        &self,
        id: Uuid,
        expected_revision: i64,
        flower_run_id: u64,
    ) -> Result<ExperimentRecord, StoreError> {
        let row = sqlx::query_as::<_, ExperimentRow>(
            "UPDATE experiments SET status = 'running', flower_run_id = $3, \
             started_at_utc = clock_timestamp(), \
             stop_requested_at_utc = COALESCE(stop_requested_at_utc, clock_timestamp()), \
             cancellation_reason = COALESCE(cancellation_reason, 'start-compensation'), \
             updated_at_utc = clock_timestamp(), lifecycle_revision = lifecycle_revision + 1 \
             WHERE id = $1 AND status = 'queued' AND execution_mode <> 'local-research' \
             AND flower_run_id IS NULL AND lifecycle_revision = $2 RETURNING *",
        )
        .bind(id)
        .bind(expected_revision)
        .bind(flower_run_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| map_write_error(error, id, None))?;
        self.finish_transition(
            row,
            id,
            "queued Flower mode without an execution identity",
            expected_revision,
        )
        .await
    }

    /// Records a stop request without claiming that cancellation has completed.
    pub async fn request_stop(
        &self,
        id: Uuid,
        expected_revision: i64,
    ) -> Result<ExperimentRecord, StoreError> {
        let row = sqlx::query_as::<_, ExperimentRow>(
            "UPDATE experiments SET stop_requested_at_utc = clock_timestamp(), \
             cancellation_reason = 'user', \
             updated_at_utc = clock_timestamp(), lifecycle_revision = lifecycle_revision + 1 \
             WHERE id = $1 AND status IN ('queued', 'running') \
             AND stop_requested_at_utc IS NULL AND lifecycle_revision = $2 RETURNING *",
        )
        .bind(id)
        .bind(expected_revision)
        .fetch_optional(&self.pool)
        .await?;
        self.finish_transition(
            row,
            id,
            "queued or running without a prior stop request",
            expected_revision,
        )
        .await
    }

    /// Persists a terminal outcome using a lifecycle compare-and-set update.
    pub async fn mark_terminal(
        &self,
        id: Uuid,
        expected_revision: i64,
        outcome: TerminalOutcome,
        process_exit: Option<ProcessExit>,
    ) -> Result<ExperimentRecord, StoreError> {
        let TerminalFields {
            status,
            failure_code,
            failure_message,
            failure_diagnostic,
        } = terminal_fields(outcome)?;
        let (exit_code, exit_signal, exit_observed) = match process_exit {
            Some(exit) => (exit.exit_code, exit.exit_signal, true),
            None => (None, None, false),
        };
        let row = sqlx::query_as::<_, ExperimentRow>(
            "UPDATE experiments SET status = $3, exit_code = $4, exit_signal = $5, \
             failure_code = $6, failure_message = $7, failure_diagnostic = $8, \
             process_exited_at_utc = CASE WHEN $9 THEN clock_timestamp() ELSE NULL END, \
             finished_at_utc = clock_timestamp(), updated_at_utc = clock_timestamp(), \
             lifecycle_revision = lifecycle_revision + 1 \
             WHERE id = $1 AND lifecycle_revision = $2 \
             AND (($3 = 'completed' AND status = 'running') \
               OR ($3 IN ('failed', 'stopped') AND status IN ('queued', 'running'))) \
             AND ($3 <> 'stopped' OR stop_requested_at_utc IS NOT NULL) \
             RETURNING *",
        )
        .bind(id)
        .bind(expected_revision)
        .bind(status.as_str())
        .bind(exit_code)
        .bind(exit_signal)
        .bind(failure_code)
        .bind(failure_message)
        .bind(failure_diagnostic)
        .bind(exit_observed)
        .fetch_optional(&self.pool)
        .await?;
        let expected = match status {
            ExperimentStatus::Completed => "running",
            ExperimentStatus::Failed => "queued or running",
            ExperimentStatus::Stopped => "queued or running after a stop request",
            _ => unreachable!("terminal_fields only returns terminal statuses"),
        };
        self.finish_transition(row, id, expected, expected_revision)
            .await
    }

    /// Records a successful reconciliation pass without creating a lifecycle transition.
    pub async fn touch_reconciled(
        &self,
        id: Uuid,
        expected_revision: i64,
    ) -> Result<ExperimentRecord, StoreError> {
        let row = sqlx::query_as::<_, ExperimentRow>(
            "UPDATE experiments SET last_reconciled_at_utc = clock_timestamp(), \
             updated_at_utc = clock_timestamp() \
             WHERE id = $1 AND status IN ('queued', 'running') \
             AND lifecycle_revision = $2 RETURNING *",
        )
        .bind(id)
        .bind(expected_revision)
        .fetch_optional(&self.pool)
        .await?;
        self.finish_transition(row, id, "queued or running", expected_revision)
            .await
    }

    /// Lists non-terminal experiments that require startup reconciliation.
    pub async fn list_reconciliation_candidates(
        &self,
    ) -> Result<Vec<ExperimentRecord>, StoreError> {
        let rows = sqlx::query_as::<_, ExperimentRow>(
            "SELECT * FROM experiments WHERE status IN ('queued', 'running') \
             ORDER BY queued_at_utc ASC, id ASC",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    async fn finish_transition(
        &self,
        row: Option<ExperimentRow>,
        id: Uuid,
        expected_statuses: &'static str,
        expected_revision: i64,
    ) -> Result<ExperimentRecord, StoreError> {
        match row {
            Some(row) => row.try_into(),
            None => match self.get(id).await {
                Ok(actual) => Err(StoreError::TransitionConflict {
                    id,
                    expected_statuses,
                    expected_revision,
                    actual_status: actual.status,
                    actual_revision: actual.lifecycle_revision,
                }),
                Err(error) => Err(error),
            },
        }
    }
}

#[derive(Debug, FromRow)]
struct ExperimentRow {
    id: Uuid,
    name: String,
    status: String,
    execution_mode: String,
    config: Value,
    resolved_config: Option<Value>,
    artifact_path: Option<String>,
    local_pid: Option<i64>,
    local_process_start_time_seconds: Option<i64>,
    flower_run_id: Option<String>,
    exit_code: Option<i32>,
    exit_signal: Option<i32>,
    failure_code: Option<String>,
    failure_message: Option<String>,
    failure_diagnostic: Option<String>,
    lifecycle_revision: i64,
    created_at_utc: DateTime<Utc>,
    updated_at_utc: DateTime<Utc>,
    queued_at_utc: Option<DateTime<Utc>>,
    started_at_utc: Option<DateTime<Utc>>,
    stop_requested_at_utc: Option<DateTime<Utc>>,
    cancellation_reason: Option<String>,
    process_exited_at_utc: Option<DateTime<Utc>>,
    finished_at_utc: Option<DateTime<Utc>>,
    last_reconciled_at_utc: Option<DateTime<Utc>>,
}

#[derive(Debug, FromRow)]
struct ExperimentUpdateRow {
    id: Uuid,
    status: String,
    execution_mode: String,
    artifact_path: Option<String>,
    lifecycle_revision: i64,
    finished_at_utc: Option<DateTime<Utc>>,
}

impl TryFrom<ExperimentUpdateRow> for ExperimentUpdateState {
    type Error = StoreError;

    fn try_from(row: ExperimentUpdateRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id,
            status: ExperimentStatus::parse(&row.status, row.id)?,
            execution_mode: ExecutionMode::parse(&row.execution_mode, row.id)?,
            artifact_path: row.artifact_path.map(PathBuf::from),
            lifecycle_revision: row.lifecycle_revision,
            finished_at_utc: row.finished_at_utc,
        })
    }
}

impl TryFrom<ExperimentRow> for ExperimentRecord {
    type Error = StoreError;

    fn try_from(row: ExperimentRow) -> Result<Self, Self::Error> {
        let local_pid = row.local_pid.map(u32::try_from).transpose().map_err(|_| {
            StoreError::CorruptRecord {
                id: row.id,
                field: "local_pid",
                value: row.local_pid.unwrap_or_default().to_string(),
            }
        })?;
        let local_process_start_time_seconds = row
            .local_process_start_time_seconds
            .map(u64::try_from)
            .transpose()
            .map_err(|_| StoreError::CorruptRecord {
                id: row.id,
                field: "local_process_start_time_seconds",
                value: row
                    .local_process_start_time_seconds
                    .unwrap_or_default()
                    .to_string(),
            })?;
        Ok(Self {
            id: row.id,
            name: row.name,
            status: ExperimentStatus::parse(&row.status, row.id)?,
            execution_mode: ExecutionMode::parse(&row.execution_mode, row.id)?,
            config: row.config,
            resolved_config: row.resolved_config,
            artifact_path: row.artifact_path.map(PathBuf::from),
            local_pid,
            local_process_start_time_seconds,
            flower_run_id: row
                .flower_run_id
                .map(|value| {
                    value.parse::<u64>().map_err(|_| StoreError::CorruptRecord {
                        id: row.id,
                        field: "flower_run_id",
                        value,
                    })
                })
                .transpose()?,
            exit_code: row.exit_code,
            exit_signal: row.exit_signal,
            failure_code: row.failure_code,
            failure_message: row.failure_message,
            failure_diagnostic: row.failure_diagnostic,
            lifecycle_revision: row.lifecycle_revision,
            created_at_utc: row.created_at_utc,
            updated_at_utc: row.updated_at_utc,
            queued_at_utc: row.queued_at_utc,
            started_at_utc: row.started_at_utc,
            stop_requested_at_utc: row.stop_requested_at_utc,
            cancellation_reason: row
                .cancellation_reason
                .map(|value| CancellationReason::parse(&value, row.id))
                .transpose()?,
            process_exited_at_utc: row.process_exited_at_utc,
            finished_at_utc: row.finished_at_utc,
            last_reconciled_at_utc: row.last_reconciled_at_utc,
        })
    }
}

fn require_object(value: &Value, field: &'static str) -> Result<(), StoreError> {
    if value.is_object() {
        Ok(())
    } else {
        Err(StoreError::InvalidInput {
            field,
            message: "must be a JSON object".to_owned(),
        })
    }
}

fn validate_artifact_path(path: &Path) -> Result<&str, StoreError> {
    if !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, Component::CurDir | Component::ParentDir))
    {
        return Err(StoreError::InvalidInput {
            field: "artifact_path",
            message: "must be an absolute normalized path".to_owned(),
        });
    }
    path.to_str().ok_or_else(|| StoreError::InvalidInput {
        field: "artifact_path",
        message: "must be valid UTF-8".to_owned(),
    })
}

struct TerminalFields {
    status: ExperimentStatus,
    failure_code: Option<String>,
    failure_message: Option<String>,
    failure_diagnostic: Option<String>,
}

fn terminal_fields(outcome: TerminalOutcome) -> Result<TerminalFields, StoreError> {
    match outcome {
        TerminalOutcome::Completed => Ok(TerminalFields {
            status: ExperimentStatus::Completed,
            failure_code: None,
            failure_message: None,
            failure_diagnostic: None,
        }),
        TerminalOutcome::Stopped => Ok(TerminalFields {
            status: ExperimentStatus::Stopped,
            failure_code: None,
            failure_message: None,
            failure_diagnostic: None,
        }),
        TerminalOutcome::Failed {
            code,
            message,
            diagnostic,
        } if !code.is_empty()
            && !message.is_empty()
            && diagnostic.as_ref().is_none_or(|value| {
                !value.is_empty() && value.chars().count() <= MAX_FAILURE_DIAGNOSTIC_CHARS
            }) =>
        {
            Ok(TerminalFields {
                status: ExperimentStatus::Failed,
                failure_code: Some(code),
                failure_message: Some(message),
                failure_diagnostic: diagnostic,
            })
        }
        TerminalOutcome::Failed { .. } => Err(StoreError::InvalidInput {
            field: "failure",
            message: format!(
                "code/message must be non-empty and diagnostic must contain 1..={MAX_FAILURE_DIAGNOSTIC_CHARS} characters"
            ),
        }),
    }
}

fn map_write_error(error: sqlx::Error, id: Uuid, artifact_path: Option<&Path>) -> StoreError {
    let constraint = match &error {
        sqlx::Error::Database(database) => database.constraint().map(str::to_owned),
        _ => None,
    };
    match (constraint.as_deref(), artifact_path) {
        (Some("experiments_pkey"), _) => StoreError::DuplicateExperiment(id),
        (Some("experiments_artifact_path_unique"), Some(path)) => {
            StoreError::ArtifactPathInUse(path.to_owned())
        }
        (
            Some("experiments_active_local_pid_unique" | "experiments_active_flower_run_id_unique"),
            _,
        ) => StoreError::ExecutionIdentityInUse,
        _ => StoreError::Database(error),
    }
}
