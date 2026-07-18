//! Durable experiment lifecycle orchestration and API assembly.

mod error;
mod routes;

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path as FsPath, PathBuf};
use std::process::ExitStatus;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::task::JoinHandle;
use tracing::error;
use uuid::Uuid;

use crate::config::{ConfigError, ConfigValidator};
use crate::execution::{
    FlowerRunBoundary, FlowerRunId, FlowerRunOutcome, FlowerRunStatus, FlowerSubmitRequest,
    LocalProcessSupervisor, LocalRunHandle, LocalRunRequest, LocalRunnerProgram,
    OrphanProcessError, OrphanProcessOutcome, TerminationOutcome, local_process_start_time,
    terminate_local_orphan,
};
use crate::registration::FlowerRegistrationWriter;
use crate::store::{
    CancellationReason, ExecutionMode, ExperimentRecord, ExperimentStatus, PostgresStore,
    ProcessExit, StoreError, TerminalOutcome,
};

use self::error::ApiError;
pub use self::routes::build_router;

const INPUT_CONFIG_FILE: &str = "input-config.json";
const FLOWER_RUN_CONFIG_SUFFIX: &str = "run-config.toml";

#[derive(Clone, Copy, Debug)]
enum UntrackedFlowerTerminal {
    Cancelled,
    Completed,
    Failed,
}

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
    local_runs: Arc<Mutex<HashMap<Uuid, LocalRunHandle>>>,
    untracked_flower_runs: Arc<Mutex<HashSet<(Uuid, FlowerRunId)>>>,
    operation_locks: Arc<Mutex<HashMap<Uuid, Arc<Mutex<()>>>>>,
    flower: Arc<dyn FlowerRunBoundary>,
    flower_registration: FlowerRegistrationWriter,
    flower_control_directory: PathBuf,
    stop_timeout: Duration,
    reconciliation_interval: Duration,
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
        if settings.stop_timeout.is_zero() || settings.reconciliation_interval.is_zero() {
            return Err(ControlPlaneError::InvalidSettings(
                "timeouts and reconciliation intervals must be positive",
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
            untracked_flower_runs: Arc::new(Mutex::new(HashSet::new())),
            operation_locks: Arc::new(Mutex::new(HashMap::new())),
            flower,
            flower_registration,
            flower_control_directory,
            stop_timeout: settings.stop_timeout,
            reconciliation_interval: settings.reconciliation_interval,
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

    async fn reconcile_local_record(
        &self,
        record: ExperimentRecord,
    ) -> Result<(), ControlPlaneError> {
        let artifact_path =
            record
                .artifact_path
                .as_deref()
                .ok_or(ControlPlaneError::CorruptLifecycle(
                    "active local experiment has no artifact_path",
                ))?;
        let expected_path = self.runs_root.join(record.id.to_string());
        if artifact_path != expected_path {
            return Err(ControlPlaneError::CorruptLifecycle(
                "active local experiment has an unexpected artifact_path",
            ));
        }

        let config_path = artifact_path.join(INPUT_CONFIG_FILE);
        if !artifact_path.is_dir() || !config_path.is_file() {
            if record.status == ExperimentStatus::Running {
                return Err(ControlPlaneError::CorruptLifecycle(
                    "running local experiment is missing its artifact directory or input config",
                ));
            }
            self.mark_failed(
                &record,
                "local_start_interrupted",
                "the control API restarted before the local runner was spawned",
            )
            .await?;
            return Ok(());
        }

        let artifact_path = fs::canonicalize(artifact_path).map_err(|source| {
            ControlPlaneError::Filesystem("resolve local artifact directory", expected_path, source)
        })?;
        if !artifact_path.starts_with(&self.runs_root)
            || !artifact_path.ends_with(record.id.to_string())
        {
            return Err(ControlPlaneError::CorruptLifecycle(
                "active local artifact directory escaped the runs root",
            ));
        }
        let request = LocalRunRequest::new(record.id, &artifact_path, &config_path);
        let outcome = terminate_local_orphan(
            &self.local_runner,
            &request,
            record.local_pid,
            record.local_process_start_time_seconds,
            self.stop_timeout,
        )
        .await?;
        let (code, message) = match outcome {
            OrphanProcessOutcome::NotRunning => (
                "local_supervisor_restarted",
                "the control API restarted after the local runner stopped or before its PID was persisted",
            ),
            OrphanProcessOutcome::IdentityMismatch => (
                "local_process_identity_mismatch",
                "the persisted PID no longer identified the configured local runner; no signal was sent",
            ),
            OrphanProcessOutcome::StoppedCooperatively => (
                "local_orphan_terminated",
                "the control API restarted and the verified orphan honored its artifact-scoped stop request",
            ),
        };
        self.mark_failed(&record, code, message).await?;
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
                if let Err(error) = control.reconcile_flower_runs().await {
                    error!(%error, "Flower lifecycle reconciliation failed");
                }
            }
        })
    }

    /// Keeps graceful shutdown from releasing a returned Flower ID without an owner.
    pub async fn drain_untracked_flower_runs(&self) {
        loop {
            self.reconcile_untracked_flower_runs().await;
            if self.untracked_flower_runs.lock().await.is_empty() {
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

    async fn start_experiment(&self, id: Uuid) -> Result<ExperimentRecord, ApiError> {
        let _operation = self.operation_guard(id).await;
        let record = self.store.get(id).await.map_err(ApiError::from_store)?;
        if record.status != ExperimentStatus::Draft {
            return Err(ApiError::conflict(
                "experiment_not_startable",
                format!("experiment {id} is {:?}, expected draft", record.status),
            ));
        }
        if record.execution_mode == ExecutionMode::FlowerSecaggplus {
            return Err(ApiError::conflict(
                "execution_mode_unavailable",
                "flower-secaggplus is reserved for the separate aggregate-only Phase 7 adapter",
            ));
        }
        let validated = self
            .validator
            .validate(&record.config)
            .map_err(ApiError::from_config)?;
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
            ExecutionMode::FlowerVisible => self.start_flower(queued, launch_config).await,
            ExecutionMode::FlowerSecaggplus => unreachable!("SecAgg+ start is rejected above"),
        }
    }

    async fn start_local(
        &self,
        queued: ExperimentRecord,
        launch_config: Value,
    ) -> Result<ExperimentRecord, ApiError> {
        let artifact_path = queued
            .artifact_path
            .as_deref()
            .expect("reserve_start always persists artifact_path");
        if let Err(source) = fs::create_dir(artifact_path) {
            return Err(self
                .fail_start(
                    &queued,
                    "artifact_directory_unavailable",
                    "unable to reserve the unique local artifact directory",
                    source,
                )
                .await);
        }
        let artifact_path = match fs::canonicalize(artifact_path) {
            Ok(path)
                if path.starts_with(&self.runs_root) && path.ends_with(queued.id.to_string()) =>
            {
                path
            }
            Ok(_) => {
                return Err(self
                    .fail_start_message(
                        &queued,
                        "artifact_directory_unsafe",
                        "the reserved local artifact directory escaped the runs root",
                    )
                    .await);
            }
            Err(source) => {
                return Err(self
                    .fail_start(
                        &queued,
                        "artifact_directory_unavailable",
                        "unable to resolve the local artifact directory",
                        source,
                    )
                    .await);
            }
        };
        let config_path = artifact_path.join(INPUT_CONFIG_FILE);
        if let Err(source) = write_json_create_new(&config_path, &launch_config) {
            return Err(self
                .fail_start(
                    &queued,
                    "config_write_failed",
                    "unable to persist the local runner input config",
                    source,
                )
                .await);
        }
        let request = LocalRunRequest::new(queued.id, &artifact_path, &config_path);
        let mut handle = match self.local_supervisor.spawn(&self.local_runner, &request) {
            Ok(handle) => handle,
            Err(source) => {
                return Err(self
                    .fail_start(
                        &queued,
                        "local_spawn_failed",
                        "unable to start the local experiment runner",
                        source,
                    )
                    .await);
            }
        };
        let Some(process_id) = handle.process_id() else {
            return Err(self
                .fail_start_message(
                    &queued,
                    "local_spawn_failed",
                    "the local experiment runner did not expose a process ID",
                )
                .await);
        };
        let process_start_time =
            match local_process_start_time(&self.local_runner, &request, process_id) {
                Ok(process_start_time) => process_start_time,
                Err(source) => {
                    if let Err(termination_error) = handle.terminate(self.stop_timeout).await {
                        error!(
                            experiment_id = %queued.id,
                            %termination_error,
                            "failed to terminate local runner with unverifiable identity"
                        );
                    }
                    return Err(self
                        .fail_start(
                            &queued,
                            "local_identity_unavailable",
                            "unable to verify the local experiment runner identity",
                            source,
                        )
                        .await);
                }
            };
        let running = match self
            .store
            .mark_local_running(
                queued.id,
                queued.lifecycle_revision,
                process_id,
                process_start_time,
            )
            .await
        {
            Ok(running) => running,
            Err(error) => {
                if let Err(source) = handle.terminate(self.stop_timeout).await {
                    error!(
                        experiment_id = %queued.id,
                        %source,
                        "failed to terminate unpersisted local runner"
                    );
                }
                return Err(ApiError::from_store(error));
            }
        };
        self.local_runs.lock().await.insert(running.id, handle);
        self.spawn_local_monitor(running.id);
        Ok(running)
    }

    async fn start_flower(
        &self,
        queued: ExperimentRecord,
        launch_config: Value,
    ) -> Result<ExperimentRecord, ApiError> {
        if let Err(source) = self
            .flower_registration
            .materialize(queued.id, launch_config)
        {
            return Err(self
                .fail_start(
                    &queued,
                    "flower_registration_failed",
                    "authenticated Flower registration is unavailable or invalid",
                    source,
                )
                .await);
        }
        let run_config_path = self
            .flower_control_directory
            .join(format!("{}.{}", queued.id, FLOWER_RUN_CONFIG_SUFFIX));
        let request = match FlowerSubmitRequest::materialize(queued.id, run_config_path) {
            Ok(request) => request,
            Err(source) => {
                return Err(self
                    .fail_start(
                        &queued,
                        "flower_run_config_failed",
                        "unable to create the private Flower run override",
                        source,
                    )
                    .await);
            }
        };
        let flower_run_id = match self.flower.submit(&request).await {
            Ok(run_id) => run_id,
            Err(source) => {
                return Err(self
                    .fail_start_unavailable(
                        &queued,
                        "flower_submission_failed",
                        "the existing Flower federation rejected or could not accept the run",
                        source,
                    )
                    .await);
            }
        };
        match self
            .store
            .mark_flower_running(queued.id, queued.lifecycle_revision, flower_run_id.get())
            .await
        {
            Ok(running) => Ok(running),
            Err(error) => {
                self.recover_submitted_flower(&queued, flower_run_id, error)
                    .await
            }
        }
    }

    async fn recover_submitted_flower(
        &self,
        queued: &ExperimentRecord,
        flower_run_id: FlowerRunId,
        persistence_error: StoreError,
    ) -> Result<ExperimentRecord, ApiError> {
        error!(
            experiment_id = %queued.id,
            flower_run_id = flower_run_id.get(),
            %persistence_error,
            "Flower accepted a run whose lifecycle transition was not confirmed"
        );

        let latest = match self.store.get(queued.id).await {
            Ok(latest) => latest,
            Err(reload_error) => {
                self.cancel_or_retain_untracked_flower(queued, flower_run_id, &reload_error)
                    .await;
                return Err(ApiError::unavailable(
                    "flower_start_persistence_failed",
                    "Flower accepted the run, but its durable lifecycle identity could not be confirmed",
                ));
            }
        };

        if latest.flower_run_id == Some(flower_run_id.get()) && latest.cancellation_reason.is_none()
        {
            return Ok(latest);
        }

        let compensation = if latest.flower_run_id == Some(flower_run_id.get()) {
            latest
        } else if latest.status == ExperimentStatus::Queued
            && latest.execution_mode != ExecutionMode::LocalResearch
        {
            match self
                .store
                .track_flower_start_compensation(
                    latest.id,
                    latest.lifecycle_revision,
                    flower_run_id.get(),
                )
                .await
            {
                Ok(compensation) => compensation,
                Err(track_error) => match self.store.get(queued.id).await {
                    Ok(reloaded)
                        if reloaded.flower_run_id == Some(flower_run_id.get())
                            && reloaded.cancellation_reason.is_none() =>
                    {
                        return Ok(reloaded);
                    }
                    Ok(reloaded) if reloaded.flower_run_id == Some(flower_run_id.get()) => reloaded,
                    Ok(_) | Err(_) => {
                        self.cancel_or_retain_untracked_flower(queued, flower_run_id, &track_error)
                            .await;
                        return Err(ApiError::unavailable(
                            "flower_start_persistence_failed",
                            "Flower accepted the run, but its durable lifecycle identity could not be confirmed",
                        ));
                    }
                },
            }
        } else {
            self.cancel_or_retain_untracked_flower(queued, flower_run_id, &persistence_error)
                .await;
            return Err(ApiError::unavailable(
                "flower_start_persistence_failed",
                "Flower accepted the run, but its durable lifecycle identity could not be confirmed",
            ));
        };

        if let Err(source) = self
            .reconcile_flower_cancellation(compensation.clone())
            .await
        {
            error!(
                experiment_id = %queued.id,
                flower_run_id = flower_run_id.get(),
                %source,
                "durable Flower start compensation remains pending"
            );
        }
        Err(ApiError::unavailable(
            "flower_start_persistence_failed",
            "Flower accepted the run, but the start could not be durably confirmed and cancellation is being reconciled",
        ))
    }

    async fn cancel_or_retain_untracked_flower(
        &self,
        queued: &ExperimentRecord,
        flower_run_id: FlowerRunId,
        persistence_error: &StoreError,
    ) {
        if self
            .try_cancel_untracked_flower(queued.id, flower_run_id, persistence_error)
            .await
        {
            return;
        }

        self.untracked_flower_runs
            .lock()
            .await
            .insert((queued.id, flower_run_id));
        error!(
            experiment_id = %queued.id,
            flower_run_id = flower_run_id.get(),
            "retained untracked Flower run for periodic persistence or cancellation retry"
        );
    }

    async fn try_cancel_untracked_flower(
        &self,
        experiment_id: Uuid,
        flower_run_id: FlowerRunId,
        persistence_error: &impl std::fmt::Display,
    ) -> bool {
        let terminal = match self.flower.cancel(flower_run_id).await {
            Ok(()) => Some(UntrackedFlowerTerminal::Cancelled),
            Err(cancel_error) => {
                let status = self.flower.status(flower_run_id).await;
                match status {
                    Ok(FlowerRunStatus::Finished(FlowerRunOutcome::Stopped)) => {
                        Some(UntrackedFlowerTerminal::Cancelled)
                    }
                    Ok(FlowerRunStatus::Finished(FlowerRunOutcome::Completed)) => {
                        Some(UntrackedFlowerTerminal::Completed)
                    }
                    Ok(FlowerRunStatus::Finished(FlowerRunOutcome::Failed)) => {
                        Some(UntrackedFlowerTerminal::Failed)
                    }
                    Ok(status) => {
                        error!(
                            %experiment_id,
                            flower_run_id = flower_run_id.get(),
                            %persistence_error,
                            %cancel_error,
                            ?status,
                            "Flower identity could not be persisted and cancellation was not confirmed"
                        );
                        None
                    }
                    Err(status_error) => {
                        error!(
                            %experiment_id,
                            flower_run_id = flower_run_id.get(),
                            %persistence_error,
                            %cancel_error,
                            %status_error,
                            "Flower identity could not be persisted and its status was unavailable"
                        );
                        None
                    }
                }
            }
        };
        let Some(terminal) = terminal else {
            return false;
        };

        match self.store.get(experiment_id).await {
            Ok(latest)
                if latest.status == ExperimentStatus::Queued
                    && latest.execution_mode != ExecutionMode::LocalResearch =>
            {
                let (record, outcome) = match self
                    .store
                    .track_flower_start_compensation(
                        latest.id,
                        latest.lifecycle_revision,
                        flower_run_id.get(),
                    )
                    .await
                {
                    Ok(tracked) => {
                        let outcome =
                            tracked_untracked_flower_outcome(terminal, tracked.cancellation_reason);
                        (tracked, outcome)
                    }
                    Err(track_error) => {
                        error!(
                            %experiment_id,
                            flower_run_id = flower_run_id.get(),
                            %track_error,
                            "terminal Flower run ID could not be attached to its lifecycle"
                        );
                        let outcome =
                            unattached_flower_outcome(terminal, latest.cancellation_reason);
                        (latest, outcome)
                    }
                };
                if let Err(source) = self
                    .store
                    .mark_terminal(record.id, record.lifecycle_revision, outcome, None)
                    .await
                {
                    error!(
                        %experiment_id,
                        flower_run_id = flower_run_id.get(),
                        %source,
                        "failed to persist the terminal untracked Flower outcome"
                    );
                }
            }
            Ok(_) => {}
            Err(source) => {
                error!(
                    %experiment_id,
                    flower_run_id = flower_run_id.get(),
                    %source,
                    "failed to reload lifecycle after terminal Flower confirmation"
                );
            }
        }
        true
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
                let handle = self.local_runs.lock().await.remove(&id);
                let process_exit = match handle {
                    Some(mut handle) => match handle.terminate(self.stop_timeout).await {
                        Ok(
                            TerminationOutcome::AlreadyExited(status)
                            | TerminationOutcome::Terminated(status),
                        ) => Some(process_exit(status)),
                        Err(source) => {
                            error!(experiment_id = %id, %source, "local runner termination failed");
                            self.local_runs.lock().await.insert(id, handle);
                            return Err(ApiError::unavailable(
                                "local_termination_failed",
                                "the local experiment runner could not be stopped; retry the request",
                            ));
                        }
                    },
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
                self.store
                    .mark_terminal(
                        id,
                        stopping.lifecycle_revision,
                        TerminalOutcome::Stopped,
                        process_exit,
                    )
                    .await
                    .map_err(ApiError::from_store)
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

    fn spawn_local_monitor(&self, id: Uuid) {
        let control = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(control.reconciliation_interval).await;
                let _operation = control.operation_guard(id).await;
                let observation = {
                    let mut runs = control.local_runs.lock().await;
                    let Some(handle) = runs.get_mut(&id) else {
                        return;
                    };
                    match handle.try_wait() {
                        Ok(Some(status)) => {
                            runs.remove(&id);
                            Some(Ok(status))
                        }
                        Ok(None) => None,
                        Err(error) => {
                            runs.remove(&id);
                            Some(Err(error))
                        }
                    }
                };
                let Some(observation) = observation else {
                    continue;
                };
                if let Err(error) = control.persist_local_observation(id, observation).await {
                    error!(experiment_id = %id, %error, "failed to persist local runner exit");
                }
                return;
            }
        });
    }

    async fn persist_local_observation(
        &self,
        id: Uuid,
        observation: Result<ExitStatus, crate::execution::LocalExecutionError>,
    ) -> Result<(), ControlPlaneError> {
        let record = self.store.get(id).await?;
        if matches!(
            record.status,
            ExperimentStatus::Completed | ExperimentStatus::Failed | ExperimentStatus::Stopped
        ) {
            return Ok(());
        }
        let (outcome, exit) = match observation {
            Ok(status) if record.stop_requested_at_utc.is_some() => {
                (TerminalOutcome::Stopped, Some(process_exit(status)))
            }
            Ok(status) if status.success() => {
                (TerminalOutcome::Completed, Some(process_exit(status)))
            }
            Ok(status) => (
                TerminalOutcome::Failed {
                    code: "local_runner_failed".to_owned(),
                    message: format!("local runner exited with {status}"),
                },
                Some(process_exit(status)),
            ),
            Err(error) => (
                TerminalOutcome::Failed {
                    code: "local_runner_wait_failed".to_owned(),
                    message: error.to_string(),
                },
                None,
            ),
        };
        self.store
            .mark_terminal(id, record.lifecycle_revision, outcome, exit)
            .await?;
        Ok(())
    }

    async fn reconcile_flower_runs(&self) -> Result<(), ControlPlaneError> {
        self.reconcile_untracked_flower_runs().await;
        for candidate in self.store.list_reconciliation_candidates().await? {
            if candidate.status == ExperimentStatus::Running
                && candidate.execution_mode != ExecutionMode::LocalResearch
            {
                let _operation = self.operation_guard(candidate.id).await;
                let record = match self.store.get(candidate.id).await {
                    Ok(record)
                        if record.status == ExperimentStatus::Running
                            && record.execution_mode != ExecutionMode::LocalResearch =>
                    {
                        record
                    }
                    Ok(_) => continue,
                    Err(source) => {
                        error!(
                            experiment_id = %candidate.id,
                            %source,
                            "failed to reload Flower lifecycle for reconciliation"
                        );
                        continue;
                    }
                };
                if let Err(source) = self.reconcile_flower_record(record).await {
                    error!(
                        experiment_id = %candidate.id,
                        %source,
                        "Flower run reconciliation failed"
                    );
                }
            }
        }
        Ok(())
    }

    async fn reconcile_untracked_flower_runs(&self) {
        let pending: Vec<_> = self
            .untracked_flower_runs
            .lock()
            .await
            .iter()
            .copied()
            .collect();
        for (experiment_id, flower_run_id) in pending {
            let _operation = self.operation_guard(experiment_id).await;
            if self
                .reconcile_untracked_flower_run(experiment_id, flower_run_id)
                .await
            {
                self.untracked_flower_runs
                    .lock()
                    .await
                    .remove(&(experiment_id, flower_run_id));
            }
        }
    }

    async fn reconcile_untracked_flower_run(
        &self,
        experiment_id: Uuid,
        flower_run_id: FlowerRunId,
    ) -> bool {
        let latest = match self.store.get(experiment_id).await {
            Ok(latest) => Some(latest),
            Err(source) => {
                error!(
                    %experiment_id,
                    flower_run_id = flower_run_id.get(),
                    %source,
                    "failed to reload retained Flower submission"
                );
                None
            }
        };

        if let Some(latest) = &latest {
            if latest.flower_run_id == Some(flower_run_id.get()) {
                if latest.status == ExperimentStatus::Running
                    && latest.cancellation_reason.is_some()
                    && let Err(source) = self.reconcile_flower_cancellation(latest.clone()).await
                {
                    error!(
                        %experiment_id,
                        flower_run_id = flower_run_id.get(),
                        %source,
                        "durably tracked Flower cancellation remains pending"
                    );
                }
                return true;
            }

            if latest.status == ExperimentStatus::Queued
                && latest.execution_mode != ExecutionMode::LocalResearch
            {
                match self
                    .store
                    .track_flower_start_compensation(
                        latest.id,
                        latest.lifecycle_revision,
                        flower_run_id.get(),
                    )
                    .await
                {
                    Ok(compensation) => {
                        if let Err(source) = self.reconcile_flower_cancellation(compensation).await
                        {
                            error!(
                                %experiment_id,
                                flower_run_id = flower_run_id.get(),
                                %source,
                                "newly tracked Flower cancellation remains pending"
                            );
                        }
                        return true;
                    }
                    Err(source) => {
                        error!(
                            %experiment_id,
                            flower_run_id = flower_run_id.get(),
                            %source,
                            "failed to persist retained Flower submission"
                        );
                        if let Ok(reloaded) = self.store.get(experiment_id).await
                            && reloaded.flower_run_id == Some(flower_run_id.get())
                        {
                            return true;
                        }
                    }
                }
            }
        }

        self.try_cancel_untracked_flower(
            experiment_id,
            flower_run_id,
            &"periodic Flower recovery could not persist the returned run ID",
        )
        .await
    }

    async fn reconcile_flower_record(
        &self,
        record: ExperimentRecord,
    ) -> Result<(), ControlPlaneError> {
        if record.cancellation_reason.is_some() {
            self.reconcile_flower_cancellation(record).await?;
            return Ok(());
        }
        if record.stop_requested_at_utc.is_some() {
            return Err(ControlPlaneError::CorruptLifecycle(
                "Flower cancellation timestamp has no reason",
            ));
        }
        let run_id = record
            .flower_run_id
            .ok_or(ControlPlaneError::CorruptLifecycle(
                "running Flower experiment has no flower_run_id",
            ))?;
        match self.flower.status(FlowerRunId::new(run_id)).await? {
            FlowerRunStatus::Pending | FlowerRunStatus::Starting | FlowerRunStatus::Running => {
                match self
                    .store
                    .touch_reconciled(record.id, record.lifecycle_revision)
                    .await
                {
                    Ok(_) | Err(StoreError::TransitionConflict { .. }) => Ok(()),
                    Err(error) => Err(error.into()),
                }
            }
            FlowerRunStatus::Finished(FlowerRunOutcome::Completed) => {
                self.store
                    .mark_terminal(
                        record.id,
                        record.lifecycle_revision,
                        TerminalOutcome::Completed,
                        None,
                    )
                    .await?;
                Ok(())
            }
            FlowerRunStatus::Finished(FlowerRunOutcome::Failed) => {
                self.mark_failed(&record, "flower_run_failed", "Flower reported a failed run")
                    .await?;
                Ok(())
            }
            FlowerRunStatus::Finished(FlowerRunOutcome::Stopped) => {
                let outcome = TerminalOutcome::Failed {
                    code: "flower_run_stopped_externally".to_owned(),
                    message: "Flower reported a stop without a control API stop request".to_owned(),
                };
                self.store
                    .mark_terminal(record.id, record.lifecycle_revision, outcome, None)
                    .await?;
                Ok(())
            }
        }
    }

    async fn reconcile_flower_cancellation(
        &self,
        record: ExperimentRecord,
    ) -> Result<ExperimentRecord, ControlPlaneError> {
        let reason = record
            .cancellation_reason
            .ok_or(ControlPlaneError::CorruptLifecycle(
                "Flower cancellation has no durable reason",
            ))?;
        let run_id = record
            .flower_run_id
            .ok_or(ControlPlaneError::CorruptLifecycle(
                "Flower cancellation has no flower_run_id",
            ))?;
        let run_id = FlowerRunId::new(run_id);

        let cancellation_confirmed = match self.flower.cancel(run_id).await {
            Ok(()) => true,
            Err(cancel_error) => match self.flower.status(run_id).await {
                Ok(FlowerRunStatus::Finished(FlowerRunOutcome::Stopped)) => true,
                Ok(FlowerRunStatus::Finished(FlowerRunOutcome::Completed)) => {
                    return Ok(self
                        .store
                        .mark_terminal(
                            record.id,
                            record.lifecycle_revision,
                            TerminalOutcome::Completed,
                            None,
                        )
                        .await?);
                }
                Ok(FlowerRunStatus::Finished(FlowerRunOutcome::Failed)) => {
                    return self
                        .mark_failed(&record, "flower_run_failed", "Flower reported a failed run")
                        .await;
                }
                Ok(status) => {
                    error!(
                        experiment_id = %record.id,
                        %cancel_error,
                        ?status,
                        "Flower cancellation is still pending"
                    );
                    return Err(cancel_error.into());
                }
                Err(status_error) => {
                    error!(
                        experiment_id = %record.id,
                        %cancel_error,
                        %status_error,
                        "Flower cancellation and status confirmation failed"
                    );
                    return Err(cancel_error.into());
                }
            },
        };
        debug_assert!(cancellation_confirmed);

        let outcome = match reason {
            CancellationReason::User => TerminalOutcome::Stopped,
            CancellationReason::StartCompensation => TerminalOutcome::Failed {
                code: "flower_start_compensated".to_owned(),
                message: "Flower accepted the run, but the start lifecycle transition could not be confirmed; cancellation completed"
                    .to_owned(),
            },
        };
        Ok(self
            .store
            .mark_terminal(record.id, record.lifecycle_revision, outcome, None)
            .await?)
    }

    async fn mark_failed(
        &self,
        record: &ExperimentRecord,
        code: &str,
        message: &str,
    ) -> Result<ExperimentRecord, ControlPlaneError> {
        Ok(self
            .store
            .mark_terminal(
                record.id,
                record.lifecycle_revision,
                TerminalOutcome::Failed {
                    code: code.to_owned(),
                    message: message.to_owned(),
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
        error!(experiment_id = %record.id, %source, "experiment start failed");
        self.fail_start_message(record, code, public_message).await
    }

    async fn fail_start_message(
        &self,
        record: &ExperimentRecord,
        code: &'static str,
        public_message: &'static str,
    ) -> ApiError {
        if let Err(source) = self.mark_failed(record, code, public_message).await {
            error!(experiment_id = %record.id, %source, "failed to persist start failure");
        }
        ApiError::internal(code, public_message)
    }

    async fn fail_start_unavailable(
        &self,
        record: &ExperimentRecord,
        code: &'static str,
        public_message: &'static str,
        source: impl std::fmt::Display,
    ) -> ApiError {
        error!(experiment_id = %record.id, %source, "experiment start boundary unavailable");
        if let Err(persist_error) = self.mark_failed(record, code, public_message).await {
            error!(
                experiment_id = %record.id,
                %persist_error,
                "failed to persist start failure"
            );
        }
        ApiError::unavailable(code, public_message)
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

fn write_json_create_new(path: &FsPath, value: &Value) -> Result<(), std::io::Error> {
    let bytes = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    let mut file = OpenOptions::new().create_new(true).write(true).open(path)?;
    file.write_all(&bytes)?;
    file.write_all(b"\n")?;
    file.sync_all()
}

fn process_exit(status: ExitStatus) -> ProcessExit {
    if let Some(code) = status.code() {
        return ProcessExit::code(code);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;

        if let Some(signal) = status.signal() {
            return ProcessExit::signal(signal).unwrap_or_else(|_| ProcessExit::unknown());
        }
    }
    ProcessExit::unknown()
}

fn tracked_untracked_flower_outcome(
    terminal: UntrackedFlowerTerminal,
    reason: Option<CancellationReason>,
) -> TerminalOutcome {
    match (terminal, reason) {
        (UntrackedFlowerTerminal::Cancelled, Some(CancellationReason::User)) => {
            TerminalOutcome::Stopped
        }
        (UntrackedFlowerTerminal::Cancelled, _) => TerminalOutcome::Failed {
            code: "flower_start_compensated".to_owned(),
            message: "Flower accepted the run, but the start lifecycle transition was not confirmed; cancellation completed"
                .to_owned(),
        },
        (UntrackedFlowerTerminal::Completed, _) => TerminalOutcome::Completed,
        (UntrackedFlowerTerminal::Failed, _) => TerminalOutcome::Failed {
            code: "flower_run_failed".to_owned(),
            message: "Flower reported a failed run before its identity was durably attached"
                .to_owned(),
        },
    }
}

fn unattached_flower_outcome(
    terminal: UntrackedFlowerTerminal,
    reason: Option<CancellationReason>,
) -> TerminalOutcome {
    match (terminal, reason) {
        (UntrackedFlowerTerminal::Cancelled, Some(CancellationReason::User)) => {
            TerminalOutcome::Stopped
        }
        (UntrackedFlowerTerminal::Cancelled, _) => TerminalOutcome::Failed {
            code: "flower_start_compensated".to_owned(),
            message: "Flower accepted the run, but its lifecycle identity could not be persisted; cancellation completed"
                .to_owned(),
        },
        (UntrackedFlowerTerminal::Completed, _) => TerminalOutcome::Failed {
            code: "flower_run_completed_untracked".to_owned(),
            message: "Flower completed before its run ID could be attached to the control lifecycle"
                .to_owned(),
        },
        (UntrackedFlowerTerminal::Failed, _) => TerminalOutcome::Failed {
            code: "flower_run_failed".to_owned(),
            message: "Flower reported a failed run before its identity was durably attached"
                .to_owned(),
        },
    }
}
