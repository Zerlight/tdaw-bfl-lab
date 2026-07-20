use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::ExitStatus;

use serde_json::Value;
use tracing::error;
use uuid::Uuid;

use crate::execution::{
    LocalRunHandle, LocalRunRequest, OrphanProcessOutcome, TerminationOutcome,
    local_process_start_time, terminate_local_orphan,
};
use crate::store::{ExperimentRecord, ExperimentStatus, ProcessExit, StoreError, TerminalOutcome};

use super::{ApiError, ControlPlane, ControlPlaneError};

const INPUT_CONFIG_FILE: &str = "input-config.json";

#[derive(Debug)]
pub(super) enum LocalRunOwner {
    Active {
        handle: LocalRunHandle,
        exit_intent: LocalExitIntent,
    },
    Observed(LocalTerminalObservation),
}

impl LocalRunOwner {
    pub(super) fn requires_shutdown_drain(&self) -> bool {
        match self {
            Self::Observed(_) => true,
            Self::Active { exit_intent, .. } => exit_intent.requires_shutdown_drain(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum LocalExitIntent {
    Natural,
    StopRequested,
    StartCompensation {
        code: &'static str,
        message: &'static str,
    },
}

impl LocalExitIntent {
    fn requires_shutdown_drain(self) -> bool {
        !matches!(self, Self::Natural)
    }

    pub(super) fn after_termination_failure(self) -> Self {
        match self {
            Self::StartCompensation { .. } => self,
            Self::Natural | Self::StopRequested => Self::StopRequested,
        }
    }

    pub(super) fn observed_before_termination(
        self,
        status: ExitStatus,
    ) -> LocalTerminalObservation {
        match self {
            Self::Natural => LocalTerminalObservation::natural(status),
            Self::StopRequested => LocalTerminalObservation::stopped(status),
            Self::StartCompensation { code, message } => {
                LocalTerminalObservation::failed(status, code, message)
            }
        }
    }

    pub(super) fn observed_after_termination(self, status: ExitStatus) -> LocalTerminalObservation {
        match self {
            Self::Natural | Self::StopRequested => LocalTerminalObservation::stopped(status),
            Self::StartCompensation { code, message } => {
                LocalTerminalObservation::failed(status, code, message)
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct LocalTerminalObservation {
    pub(super) outcome: TerminalOutcome,
    pub(super) process_exit: Option<ProcessExit>,
}

impl LocalTerminalObservation {
    fn natural(status: ExitStatus) -> Self {
        Self {
            outcome: natural_local_outcome(&status),
            process_exit: Some(process_exit(status)),
        }
    }

    fn stopped(status: ExitStatus) -> Self {
        Self {
            outcome: TerminalOutcome::Stopped,
            process_exit: Some(process_exit(status)),
        }
    }

    fn failed(status: ExitStatus, code: &'static str, message: &'static str) -> Self {
        Self {
            outcome: TerminalOutcome::Failed {
                code: code.to_owned(),
                message: message.to_owned(),
                diagnostic: None,
            },
            process_exit: Some(process_exit(status)),
        }
    }

    fn wait_failed(error: crate::execution::LocalExecutionError) -> Self {
        Self {
            outcome: TerminalOutcome::Failed {
                code: "local_runner_wait_failed".to_owned(),
                message: error.to_string(),
                diagnostic: None,
            },
            process_exit: None,
        }
    }
}

impl ControlPlane {
    pub(super) async fn reconcile_local_record(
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

    pub(super) async fn start_local(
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
        let handle = match self.local_supervisor.spawn(&self.local_runner, &request) {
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
            self.retain_local_start_compensation(
                queued.id,
                handle,
                "local_spawn_failed",
                "the local experiment runner did not expose a process ID",
            )
            .await;
            return Err(ApiError::internal(
                "local_spawn_failed",
                "the local experiment runner did not expose a process ID",
            ));
        };
        let process_start_time =
            match local_process_start_time(&self.local_runner, &request, process_id) {
                Ok(process_start_time) => process_start_time,
                Err(source) => {
                    error!(
                        experiment_id = %queued.id,
                        %source,
                        "unable to verify the local experiment runner identity"
                    );
                    self.retain_local_start_compensation(
                        queued.id,
                        handle,
                        "local_identity_unavailable",
                        "unable to verify the local experiment runner identity",
                    )
                    .await;
                    return Err(ApiError::internal(
                        "local_identity_unavailable",
                        "unable to verify the local experiment runner identity",
                    ));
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
                self.retain_local_start_compensation(
                    queued.id,
                    handle,
                    "local_start_compensated",
                    "the local runner was stopped because its running lifecycle transition could not be confirmed",
                )
                .await;
                return Err(ApiError::from_store(error));
            }
        };
        self.local_runs.lock().await.insert(
            running.id,
            LocalRunOwner::Active {
                handle,
                exit_intent: LocalExitIntent::Natural,
            },
        );
        self.spawn_local_monitor(running.id);
        Ok(running)
    }

    async fn retain_local_start_compensation(
        &self,
        id: Uuid,
        mut handle: LocalRunHandle,
        code: &'static str,
        message: &'static str,
    ) {
        let exit_intent = LocalExitIntent::StartCompensation { code, message };
        let owner = match handle.terminate(self.stop_timeout).await {
            Ok(TerminationOutcome::AlreadyExited(status))
            | Ok(TerminationOutcome::Terminated(status)) => {
                LocalRunOwner::Observed(exit_intent.observed_after_termination(status))
            }
            Err(source) => {
                error!(
                    experiment_id = %id,
                    %source,
                    "unconfirmed local runner termination remains supervised"
                );
                LocalRunOwner::Active {
                    handle,
                    exit_intent,
                }
            }
        };
        self.local_runs.lock().await.insert(id, owner);
        self.spawn_local_monitor(id);
    }

    fn spawn_local_monitor(&self, id: Uuid) {
        let control = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(control.reconciliation_interval).await;
                let _operation = control.operation_guard(id).await;
                let record = match control.store.get(id).await {
                    Ok(record) => record,
                    Err(error) => {
                        error!(
                            experiment_id = %id,
                            %error,
                            "failed to reload local lifecycle before observing the runner; retrying"
                        );
                        continue;
                    }
                };
                let Some(owner) = control.local_runs.lock().await.remove(&id) else {
                    return;
                };
                let observation = match owner {
                    LocalRunOwner::Observed(observation) => observation,
                    LocalRunOwner::Active {
                        mut handle,
                        exit_intent: LocalExitIntent::Natural,
                    } => match handle.try_wait() {
                        Ok(Some(status)) if record.stop_requested_at_utc.is_some() => {
                            LocalTerminalObservation::stopped(status)
                        }
                        Ok(Some(status)) => LocalTerminalObservation::natural(status),
                        Ok(None) => {
                            control.local_runs.lock().await.insert(
                                id,
                                LocalRunOwner::Active {
                                    handle,
                                    exit_intent: LocalExitIntent::Natural,
                                },
                            );
                            continue;
                        }
                        Err(error) => LocalTerminalObservation::wait_failed(error),
                    },
                    LocalRunOwner::Active {
                        mut handle,
                        exit_intent,
                    } => match handle.terminate(control.stop_timeout).await {
                        Ok(TerminationOutcome::AlreadyExited(status))
                        | Ok(TerminationOutcome::Terminated(status)) => {
                            exit_intent.observed_after_termination(status)
                        }
                        Err(error) => {
                            error!(
                                experiment_id = %id,
                                %error,
                                "local termination intent remains pending; retrying"
                            );
                            control.local_runs.lock().await.insert(
                                id,
                                LocalRunOwner::Active {
                                    handle,
                                    exit_intent,
                                },
                            );
                            continue;
                        }
                    },
                };
                match control
                    .persist_local_observation(&record, &observation)
                    .await
                {
                    Ok(_) => {
                        control.local_runs.lock().await.remove(&id);
                        return;
                    }
                    Err(error) => {
                        control
                            .local_runs
                            .lock()
                            .await
                            .insert(id, LocalRunOwner::Observed(observation));
                        error!(experiment_id = %id, %error, "failed to persist local runner exit; retrying");
                    }
                }
            }
        });
    }

    pub(super) async fn persist_local_observation(
        &self,
        record: &ExperimentRecord,
        observation: &LocalTerminalObservation,
    ) -> Result<ExperimentRecord, StoreError> {
        if matches!(
            record.status,
            ExperimentStatus::Completed | ExperimentStatus::Failed | ExperimentStatus::Stopped
        ) {
            return Ok(record.clone());
        }
        let outcome = match observation.outcome.clone() {
            TerminalOutcome::Failed {
                code,
                message,
                diagnostic: None,
            } => TerminalOutcome::Failed {
                code,
                message,
                diagnostic: self.artifact_failure_diagnostic(record),
            },
            outcome => outcome,
        };
        self.store
            .mark_terminal(
                record.id,
                record.lifecycle_revision,
                outcome,
                record.local_pid.and(observation.process_exit),
            )
            .await
    }
}

fn write_json_create_new(path: &Path, value: &Value) -> Result<(), std::io::Error> {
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

fn natural_local_outcome(status: &ExitStatus) -> TerminalOutcome {
    if status.success() {
        TerminalOutcome::Completed
    } else {
        TerminalOutcome::Failed {
            code: "local_runner_failed".to_owned(),
            message: format!("local runner exited with {status}"),
            diagnostic: None,
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use super::*;

    fn successful_exit() -> ExitStatus {
        ExitStatus::from_raw(0)
    }

    #[test]
    fn natural_exit_before_termination_completes() {
        let observation = LocalExitIntent::Natural.observed_before_termination(successful_exit());

        assert_eq!(observation.outcome, TerminalOutcome::Completed);
        assert_eq!(observation.process_exit, Some(ProcessExit::code(0)));
    }

    #[test]
    fn stop_requested_exit_before_termination_stops() {
        let observation =
            LocalExitIntent::StopRequested.observed_before_termination(successful_exit());

        assert_eq!(observation.outcome, TerminalOutcome::Stopped);
    }

    #[test]
    fn natural_exit_after_termination_stops() {
        let observation = LocalExitIntent::Natural.observed_after_termination(successful_exit());

        assert_eq!(observation.outcome, TerminalOutcome::Stopped);
    }

    #[test]
    fn termination_failure_preserves_exit_intent() {
        assert!(matches!(
            LocalExitIntent::Natural.after_termination_failure(),
            LocalExitIntent::StopRequested
        ));
        assert!(matches!(
            LocalExitIntent::StopRequested.after_termination_failure(),
            LocalExitIntent::StopRequested
        ));

        let exit_intent = LocalExitIntent::StartCompensation {
            code: "identity_failed",
            message: "identity could not be verified",
        }
        .after_termination_failure();
        let observation = exit_intent.observed_after_termination(successful_exit());

        assert_eq!(
            observation.outcome,
            TerminalOutcome::Failed {
                code: "identity_failed".to_owned(),
                message: "identity could not be verified".to_owned(),
                diagnostic: None,
            }
        );
    }

    #[test]
    fn shutdown_drain_keeps_pending_local_terminal_work() {
        assert!(!LocalExitIntent::Natural.requires_shutdown_drain());
        assert!(LocalExitIntent::StopRequested.requires_shutdown_drain());
        assert!(
            LocalExitIntent::StartCompensation {
                code: "identity_failed",
                message: "identity could not be verified",
            }
            .requires_shutdown_drain()
        );
        assert!(
            LocalRunOwner::Observed(LocalTerminalObservation::natural(successful_exit()))
                .requires_shutdown_drain()
        );
    }
}
