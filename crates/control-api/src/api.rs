//! Durable experiment lifecycle orchestration and API assembly.

mod error;
mod flower;
mod local;
mod readiness;
mod routes;
mod updates;

use std::collections::HashMap;
use std::fs;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio::sync::{Mutex, OwnedMutexGuard, Semaphore};
use tokio::task::JoinHandle;
use tracing::{error, warn};
use uuid::Uuid;

use crate::artifacts::{ArtifactErrorKind, RunArtifacts, bounded_diagnostic};
use crate::config::{ConfigError, ConfigValidator};
use crate::execution::{
    FlowerRunBoundary, FlowerRunId, LocalProcessSupervisor, LocalRunnerProgram, OrphanProcessError,
    TerminationOutcome,
};
use crate::registration::FlowerRegistrationWriter;
use crate::store::{
    ExecutionMode, ExperimentRecord, ExperimentStatus, PostgresStore, StoreError, TerminalOutcome,
};

use self::error::ApiError;
use self::local::LocalRunOwner;
pub use self::routes::build_router;

#[derive(Clone, Copy, Debug)]
enum UntrackedFlowerTerminal {
    Cancelled,
    Completed,
    Failed,
}

type UntrackedFlowerRuns = HashMap<(Uuid, FlowerRunId), Option<UntrackedFlowerTerminal>>;

/// Trusted runtime settings for one control API instance.
#[derive(Clone, Debug)]
pub struct ControlPlaneSettings {
    /// Filesystem root containing per-run artifact directories.
    pub data_root: PathBuf,
    /// Trusted local runner executable and fixed arguments.
    pub local_runner: LocalRunnerProgram,
    /// Host directory for private Flower CLI override files.
    pub flower_control_directory: PathBuf,
    /// Maximum wait after requesting local-process termination.
    pub stop_timeout: Duration,
    /// Interval used to poll supervised local processes and Flower runs.
    pub reconciliation_interval: Duration,
    /// Interval used to observe lifecycle and committed artifact changes for SSE.
    pub update_poll_interval: Duration,
    /// Maximum number of concurrent experiment update streams.
    pub max_update_streams: usize,
}

/// Cloneable application state and lifecycle service.
#[derive(Clone)]
pub struct ControlPlane {
    store: PostgresStore,
    validator: ConfigValidator,
    data_root: PathBuf,
    runs_root: PathBuf,
    local_runner: LocalRunnerProgram,
    local_supervisor: LocalProcessSupervisor,
    local_runs: Arc<Mutex<HashMap<Uuid, LocalRunOwner>>>,
    terminal_retries: Arc<Mutex<HashMap<Uuid, TerminalOutcome>>>,
    untracked_flower_runs: Arc<Mutex<UntrackedFlowerRuns>>,
    operation_locks: Arc<Mutex<HashMap<Uuid, Arc<Mutex<()>>>>>,
    flower: Arc<dyn FlowerRunBoundary>,
    flower_registration: FlowerRegistrationWriter,
    flower_control_directory: PathBuf,
    stop_timeout: Duration,
    reconciliation_interval: Duration,
    update_poll_interval: Duration,
    update_stream_slots: Arc<Semaphore>,
}

impl ControlPlane {
    /// Creates filesystem roots and assembles an injectable control plane.
    pub fn new(
        store: PostgresStore,
        settings: ControlPlaneSettings,
        flower: Arc<dyn FlowerRunBoundary>,
        flower_registration: FlowerRegistrationWriter,
    ) -> Result<Self, ControlPlaneError> {
        fs::create_dir_all(&settings.data_root).map_err(|source| {
            ControlPlaneError::Filesystem("create data root", settings.data_root.clone(), source)
        })?;
        let data_root = canonicalize_directory(&settings.data_root, "data root")?;
        let runs_root = data_root.join("runs");
        fs::create_dir_all(&runs_root).map_err(|source| {
            ControlPlaneError::Filesystem("create runs root", runs_root.clone(), source)
        })?;
        let runs_root = canonicalize_directory(&runs_root, "runs root")?;
        fs::create_dir_all(&settings.flower_control_directory).map_err(|source| {
            ControlPlaneError::Filesystem(
                "create Flower control directory",
                settings.flower_control_directory.clone(),
                source,
            )
        })?;
        let flower_control_directory = canonicalize_directory(
            &settings.flower_control_directory,
            "Flower control directory",
        )?;
        if settings.stop_timeout.is_zero()
            || settings.reconciliation_interval.is_zero()
            || settings.update_poll_interval.is_zero()
            || settings.max_update_streams == 0
        {
            return Err(ControlPlaneError::InvalidSettings(
                "timeouts, polling intervals, and stream capacity must be positive",
            ));
        }

        Ok(Self {
            store,
            validator: ConfigValidator::new()?,
            data_root,
            runs_root,
            local_runner: settings.local_runner,
            local_supervisor: LocalProcessSupervisor,
            local_runs: Arc::new(Mutex::new(HashMap::new())),
            terminal_retries: Arc::new(Mutex::new(HashMap::new())),
            untracked_flower_runs: Arc::new(Mutex::new(HashMap::new())),
            operation_locks: Arc::new(Mutex::new(HashMap::new())),
            flower,
            flower_registration,
            flower_control_directory,
            stop_timeout: settings.stop_timeout,
            reconciliation_interval: settings.reconciliation_interval,
            update_poll_interval: settings.update_poll_interval,
            update_stream_slots: Arc::new(Semaphore::new(settings.max_update_streams)),
        })
    }

    /// Applies migrations and verifies that PostgreSQL is reachable.
    pub async fn initialize_store(&self) -> Result<(), ControlPlaneError> {
        self.store.migrate().await?;
        self.store.ping().await?;
        Ok(())
    }

    /// Reconciles non-terminal records before the API begins accepting requests.
    pub async fn reconcile_startup(&self) -> Result<(), ControlPlaneError> {
        for record in self.store.list_reconciliation_candidates().await? {
            match record.execution_mode {
                ExecutionMode::LocalResearch => {
                    self.reconcile_local_record(record).await?;
                }
                ExecutionMode::FlowerVisible | ExecutionMode::FlowerSecaggplus => {
                    if record.status == ExperimentStatus::Queued {
                        self.mark_failed(
                            &record,
                            "flower_submission_interrupted",
                            "the control API restarted before Flower returned a run ID",
                        )
                        .await?;
                    } else {
                        let experiment_id = record.id;
                        let Err(source) = self.reconcile_flower_record(record).await else {
                            continue;
                        };
                        match source {
                            ControlPlaneError::Flower(source) => {
                                error!(
                                    %experiment_id,
                                    %source,
                                    "Flower startup reconciliation remains pending"
                                );
                            }
                            source => return Err(source),
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Starts a periodic Flower reconciliation task.
    #[must_use]
    pub fn spawn_reconciler(&self) -> JoinHandle<()> {
        let control = self.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(control.reconciliation_interval);
            interval.tick().await;
            loop {
                interval.tick().await;
                control.reconcile_terminal_retries().await;
                if let Err(error) = control.reconcile_flower_runs().await {
                    error!(%error, "Flower lifecycle reconciliation failed");
                }
            }
        })
    }

    /// Drains retained terminal ownership before shutdown.
    ///
    /// Naturally running local processes remain subject to restart recovery;
    /// observed exits and pending local termination intents must be persisted.
    pub async fn drain_pending_lifecycle_work(&self) {
        loop {
            self.reconcile_terminal_retries().await;
            self.reconcile_untracked_flower_runs().await;
            let operations = self.operation_barrier().await;
            let local_pending = self
                .local_runs
                .lock()
                .await
                .values()
                .any(LocalRunOwner::requires_shutdown_drain);
            let pending = local_pending
                || !self.terminal_retries.lock().await.is_empty()
                || !self.untracked_flower_runs.lock().await.is_empty();
            drop(operations);
            if !pending {
                return;
            }
            tokio::time::sleep(self.reconciliation_interval).await;
        }
    }

    /// Returns the durable store for integration setup and diagnostics.
    pub fn store(&self) -> &PostgresStore {
        &self.store
    }

    async fn operation_guard(&self, id: Uuid) -> OwnedMutexGuard<()> {
        let operation_lock = {
            let mut locks = self.operation_locks.lock().await;
            locks
                .entry(id)
                .or_insert_with(|| Arc::new(Mutex::new(())))
                .clone()
        };
        operation_lock.lock_owned().await
    }

    async fn operation_barrier(&self) -> Vec<OwnedMutexGuard<()>> {
        let operation_locks: Vec<_> = self
            .operation_locks
            .lock()
            .await
            .values()
            .cloned()
            .collect();
        let mut guards = Vec::with_capacity(operation_locks.len());
        for operation_lock in operation_locks {
            guards.push(operation_lock.lock_owned().await);
        }
        guards
    }

    async fn start_experiment(&self, id: Uuid) -> Result<ExperimentRecord, ApiError> {
        let _operation = self.operation_guard(id).await;
        let record = self.store.get(id).await.map_err(ApiError::from_store)?;
        if record.status != ExperimentStatus::Draft {
            return Err(ApiError::conflict(
                "experiment_not_startable",
                format!("experiment {id} is {:?}, expected draft", record.status),
            ));
        }
        let validated = self
            .validator
            .validate(&record.config)
            .map_err(ApiError::from_config)?;
        match record.execution_mode {
            ExecutionMode::LocalResearch => {
                if self.local_runner.ensure_available().is_err() {
                    return Err(ApiError::unavailable(
                        "deployment_not_ready",
                        "the local research deployment is not ready for this experiment",
                    )
                    .with_details(json!({
                        "backend_log": "The configured local research runner is unavailable or not executable."
                    })));
                }
            }
            ExecutionMode::FlowerVisible | ExecutionMode::FlowerSecaggplus => {
                let requested_clients = validated.num_clients();
                let preflight = self.flower_preflight().await;
                if !preflight.can_run(requested_clients) {
                    let backend_log = preflight.public_message(requested_clients);
                    return Err(ApiError::unavailable(
                        "deployment_not_ready",
                        "the selected Flower deployment is not ready for this experiment",
                    )
                    .with_details(json!({
                        "backend_log": backend_log,
                        "max_clients": preflight.max_clients(),
                        "requested_clients": requested_clients,
                        "runnable_client_capacity": preflight.runnable_client_capacity(),
                    })));
                }
            }
        }
        let host_artifact_path = self.runs_root.join(id.to_string());
        let launch_artifact_path = match record.execution_mode {
            ExecutionMode::LocalResearch => host_artifact_path.clone(),
            ExecutionMode::FlowerVisible | ExecutionMode::FlowerSecaggplus => {
                self.flower_registration.container_artifact_path(id)
            }
        };
        let launch_config = validated.for_artifact_path(&launch_artifact_path);
        let queued = self
            .store
            .reserve_start(
                id,
                record.lifecycle_revision,
                launch_config.clone(),
                &host_artifact_path,
            )
            .await
            .map_err(ApiError::from_store)?;

        match queued.execution_mode {
            ExecutionMode::LocalResearch => self.start_local(queued, launch_config).await,
            ExecutionMode::FlowerVisible | ExecutionMode::FlowerSecaggplus => {
                self.start_flower(queued, launch_config).await
            }
        }
    }

    async fn stop_experiment(&self, id: Uuid) -> Result<ExperimentRecord, ApiError> {
        let _operation = self.operation_guard(id).await;
        let record = self.store.get(id).await.map_err(ApiError::from_store)?;
        if matches!(
            record.status,
            ExperimentStatus::Completed | ExperimentStatus::Failed | ExperimentStatus::Stopped
        ) {
            return Ok(record);
        }
        if record.status == ExperimentStatus::Draft {
            return Err(ApiError::conflict(
                "experiment_not_running",
                format!("experiment {id} has not been started"),
            ));
        }
        let stopping = if record.stop_requested_at_utc.is_some() {
            record
        } else {
            self.store
                .request_stop(id, record.lifecycle_revision)
                .await
                .map_err(ApiError::from_store)?
        };
        match stopping.execution_mode {
            ExecutionMode::LocalResearch => {
                let owner = self.local_runs.lock().await.remove(&id);
                let observation = match owner {
                    Some(LocalRunOwner::Active {
                        mut handle,
                        exit_intent,
                    }) => match handle.terminate(self.stop_timeout).await {
                        Ok(TerminationOutcome::AlreadyExited(status)) => {
                            exit_intent.observed_before_termination(status)
                        }
                        Ok(TerminationOutcome::Terminated(status)) => {
                            exit_intent.observed_after_termination(status)
                        }
                        Err(source) => {
                            error!(experiment_id = %id, %source, "local runner termination failed");
                            let exit_intent = exit_intent.after_termination_failure();
                            self.local_runs.lock().await.insert(
                                id,
                                LocalRunOwner::Active {
                                    handle,
                                    exit_intent,
                                },
                            );
                            return Err(ApiError::unavailable(
                                "local_termination_failed",
                                "the local experiment runner could not be stopped; retry the request",
                            ));
                        }
                    },
                    Some(LocalRunOwner::Observed(observation)) => observation,
                    None => {
                        let failed = self
                            .store
                            .mark_terminal(
                                id,
                                stopping.lifecycle_revision,
                                TerminalOutcome::Failed {
                                    code: "local_process_unavailable".to_owned(),
                                    message: "the tracked local runner is no longer supervised"
                                        .to_owned(),
                                    diagnostic: None,
                                },
                                None,
                            )
                            .await
                            .map_err(ApiError::from_store)?;
                        error!(experiment_id = %failed.id, "tracked local runner was unavailable");
                        return Err(ApiError::unavailable(
                            "local_process_unavailable",
                            "the tracked local experiment runner is unavailable",
                        ));
                    }
                };
                match self
                    .persist_local_observation(&stopping, &observation)
                    .await
                {
                    Ok(terminal) => Ok(terminal),
                    Err(source) => {
                        self.local_runs
                            .lock()
                            .await
                            .insert(id, LocalRunOwner::Observed(observation));
                        Err(ApiError::from_store(source))
                    }
                }
            }
            ExecutionMode::FlowerVisible | ExecutionMode::FlowerSecaggplus => {
                match self.reconcile_flower_cancellation(stopping).await {
                    Ok(terminal) => Ok(terminal),
                    Err(ControlPlaneError::Store(source)) => Err(ApiError::from_store(source)),
                    Err(source) => {
                        error!(experiment_id = %id, %source, "Flower cancellation failed");
                        Err(ApiError::unavailable(
                            "flower_cancellation_failed",
                            "the existing Flower federation could not cancel the run",
                        ))
                    }
                }
            }
        }
    }

    async fn reconcile_terminal_retries(&self) {
        let pending: Vec<_> = self
            .terminal_retries
            .lock()
            .await
            .iter()
            .map(|(id, outcome)| (*id, outcome.clone()))
            .collect();
        for (id, outcome) in pending {
            let _operation = self.operation_guard(id).await;
            let resolved = match self.store.get(id).await {
                Ok(record)
                    if matches!(
                        record.status,
                        ExperimentStatus::Completed
                            | ExperimentStatus::Failed
                            | ExperimentStatus::Stopped
                    ) =>
                {
                    true
                }
                Ok(record) => match self
                    .store
                    .mark_terminal(record.id, record.lifecycle_revision, outcome, None)
                    .await
                {
                    Ok(_) => true,
                    Err(source) => {
                        error!(
                            experiment_id = %id,
                            %source,
                            "retained terminal lifecycle write remains pending"
                        );
                        false
                    }
                },
                Err(source) => {
                    error!(
                        experiment_id = %id,
                        %source,
                        "failed to reload retained terminal lifecycle write"
                    );
                    false
                }
            };
            if resolved {
                self.terminal_retries.lock().await.remove(&id);
            }
        }
    }

    async fn mark_failed(
        &self,
        record: &ExperimentRecord,
        code: &str,
        message: &str,
    ) -> Result<ExperimentRecord, ControlPlaneError> {
        let diagnostic = self.artifact_failure_diagnostic(record);
        Ok(self
            .store
            .mark_terminal(
                record.id,
                record.lifecycle_revision,
                TerminalOutcome::Failed {
                    code: code.to_owned(),
                    message: message.to_owned(),
                    diagnostic,
                },
                None,
            )
            .await?)
    }

    async fn fail_start(
        &self,
        record: &ExperimentRecord,
        code: &'static str,
        public_message: &'static str,
        source: impl std::fmt::Display,
    ) -> ApiError {
        let source = source.to_string();
        error!(experiment_id = %record.id, %source, "experiment start failed");
        self.fail_start_with_diagnostic(
            record,
            code,
            public_message,
            bounded_diagnostic(&source),
            false,
        )
        .await
    }

    async fn fail_start_message(
        &self,
        record: &ExperimentRecord,
        code: &'static str,
        public_message: &'static str,
    ) -> ApiError {
        let diagnostic = self.artifact_failure_diagnostic(record);
        self.fail_start_with_diagnostic(record, code, public_message, diagnostic, false)
            .await
    }

    async fn fail_start_with_diagnostic(
        &self,
        record: &ExperimentRecord,
        code: &'static str,
        public_message: &'static str,
        diagnostic: Option<String>,
        unavailable: bool,
    ) -> ApiError {
        let outcome = TerminalOutcome::Failed {
            code: code.to_owned(),
            message: public_message.to_owned(),
            diagnostic: diagnostic.clone(),
        };
        if let Err(source) = self
            .store
            .mark_terminal(record.id, record.lifecycle_revision, outcome.clone(), None)
            .await
        {
            error!(experiment_id = %record.id, %source, "failed to persist start failure");
            self.terminal_retries
                .lock()
                .await
                .insert(record.id, outcome);
        }
        let error = if unavailable {
            ApiError::unavailable(code, public_message)
        } else {
            ApiError::internal(code, public_message)
        };
        match diagnostic {
            Some(backend_log) => error.with_details(json!({"backend_log": backend_log})),
            None => error,
        }
    }

    async fn fail_start_unavailable(
        &self,
        record: &ExperimentRecord,
        code: &'static str,
        public_message: &'static str,
        source: impl std::fmt::Display,
    ) -> ApiError {
        let source = source.to_string();
        error!(experiment_id = %record.id, %source, "experiment start boundary unavailable");
        self.fail_start_with_diagnostic(
            record,
            code,
            public_message,
            bounded_diagnostic(&source),
            true,
        )
        .await
    }

    fn artifact_failure_diagnostic(&self, record: &ExperimentRecord) -> Option<String> {
        let run_dir = record.artifact_path.as_deref()?;
        let artifacts = match RunArtifacts::open(&self.data_root, run_dir) {
            Ok(artifacts) => artifacts,
            Err(error) if error.kind() == ArtifactErrorKind::NotFound => return None,
            Err(error) => {
                warn!(experiment_id = %record.id, %error, "unable to open run artifacts for failure diagnostics");
                return None;
            }
        };
        match artifacts.failure_diagnostic() {
            Ok(diagnostic) => diagnostic,
            Err(error) if error.kind() == ArtifactErrorKind::NotFound => None,
            Err(error) => {
                warn!(experiment_id = %record.id, %error, "unable to extract bounded failure diagnostics");
                None
            }
        }
    }
}

/// Startup and background lifecycle failures outside an individual HTTP request.
#[derive(Debug, thiserror::Error)]
pub enum ControlPlaneError {
    /// Trusted control-plane settings are invalid.
    #[error("invalid control-plane settings: {0}")]
    InvalidSettings(&'static str),
    /// A trusted filesystem operation failed.
    #[error("failed to {0} {1}: {2}")]
    Filesystem(&'static str, PathBuf, #[source] std::io::Error),
    /// A persisted lifecycle record violates mode/status invariants.
    #[error("corrupt lifecycle record: {0}")]
    CorruptLifecycle(&'static str),
    /// Shared configuration schema setup or validation failed.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// PostgreSQL operation or migration failed.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Flower control boundary reconciliation failed.
    #[error(transparent)]
    Flower(#[from] crate::execution::FlowerBoundaryError),
    /// A stale local process could not be reconciled without risking another process.
    #[error(transparent)]
    Orphan(#[from] OrphanProcessError),
}

fn canonicalize_directory(
    path: &FsPath,
    label: &'static str,
) -> Result<PathBuf, ControlPlaneError> {
    let resolved = fs::canonicalize(path)
        .map_err(|source| ControlPlaneError::Filesystem("resolve", path.to_owned(), source))?;
    if !resolved.is_dir() {
        return Err(ControlPlaneError::InvalidSettings(label));
    }
    Ok(resolved)
}
