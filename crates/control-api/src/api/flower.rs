//! Flower submission, compensation, cancellation, and reconciliation.

use serde_json::Value;
use tracing::error;
use uuid::Uuid;

use crate::execution::{FlowerRunId, FlowerRunOutcome, FlowerRunStatus, FlowerSubmitRequest};
use crate::store::{
    CancellationReason, ExecutionMode, ExperimentRecord, ExperimentStatus, StoreError,
    TerminalOutcome,
};

use super::{ApiError, ControlPlane, ControlPlaneError, UntrackedFlowerTerminal};

const FLOWER_RUN_CONFIG_SUFFIX: &str = "run-config.toml";

enum UntrackedFlowerAttempt {
    Resolved,
    Retain(Option<UntrackedFlowerTerminal>),
}

impl ControlPlane {
    pub(super) async fn start_flower(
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
        match self
            .try_cancel_untracked_flower(queued.id, flower_run_id, None, persistence_error)
            .await
        {
            UntrackedFlowerAttempt::Resolved => {}
            UntrackedFlowerAttempt::Retain(terminal) => {
                self.untracked_flower_runs
                    .lock()
                    .await
                    .insert((queued.id, flower_run_id), terminal);
                error!(
                    experiment_id = %queued.id,
                    flower_run_id = flower_run_id.get(),
                    "retained untracked Flower run for periodic persistence or cancellation retry"
                );
            }
        }
    }

    async fn try_cancel_untracked_flower(
        &self,
        experiment_id: Uuid,
        flower_run_id: FlowerRunId,
        known_terminal: Option<UntrackedFlowerTerminal>,
        persistence_error: &impl std::fmt::Display,
    ) -> UntrackedFlowerAttempt {
        let terminal = match known_terminal {
            Some(terminal) => terminal,
            None => match self.flower.cancel(flower_run_id).await {
                Ok(()) => UntrackedFlowerTerminal::Cancelled,
                Err(cancel_error) => match self.flower.status(flower_run_id).await {
                    Ok(FlowerRunStatus::Finished(FlowerRunOutcome::Stopped)) => {
                        UntrackedFlowerTerminal::Cancelled
                    }
                    Ok(FlowerRunStatus::Finished(FlowerRunOutcome::Completed)) => {
                        UntrackedFlowerTerminal::Completed
                    }
                    Ok(FlowerRunStatus::Finished(FlowerRunOutcome::Failed)) => {
                        UntrackedFlowerTerminal::Failed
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
                        return UntrackedFlowerAttempt::Retain(None);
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
                        return UntrackedFlowerAttempt::Retain(None);
                    }
                },
            },
        };

        let latest = match self.store.get(experiment_id).await {
            Ok(latest) => latest,
            Err(source) => {
                error!(
                    %experiment_id,
                    flower_run_id = flower_run_id.get(),
                    %source,
                    "failed to reload lifecycle after terminal Flower confirmation"
                );
                return UntrackedFlowerAttempt::Retain(Some(terminal));
            }
        };
        if matches!(
            latest.status,
            ExperimentStatus::Completed | ExperimentStatus::Failed | ExperimentStatus::Stopped
        ) {
            return UntrackedFlowerAttempt::Resolved;
        }
        if latest.flower_run_id == Some(flower_run_id.get()) {
            let outcome = tracked_untracked_flower_outcome(terminal, latest.cancellation_reason);
            return match self
                .store
                .mark_terminal(latest.id, latest.lifecycle_revision, outcome, None)
                .await
            {
                Ok(_) => UntrackedFlowerAttempt::Resolved,
                Err(source) => {
                    error!(
                        %experiment_id,
                        flower_run_id = flower_run_id.get(),
                        %source,
                        "failed to persist the terminal outcome for an ambiguously committed Flower start"
                    );
                    UntrackedFlowerAttempt::Retain(Some(terminal))
                }
            };
        }
        if latest.status != ExperimentStatus::Queued
            || latest.execution_mode == ExecutionMode::LocalResearch
        {
            error!(
                %experiment_id,
                flower_run_id = flower_run_id.get(),
                status = ?latest.status,
                "terminal Flower run has no compatible durable lifecycle owner"
            );
            return UntrackedFlowerAttempt::Retain(Some(terminal));
        }

        match self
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
                match self
                    .store
                    .mark_terminal(tracked.id, tracked.lifecycle_revision, outcome, None)
                    .await
                {
                    Ok(_) => UntrackedFlowerAttempt::Resolved,
                    Err(source) => {
                        error!(
                            %experiment_id,
                            flower_run_id = flower_run_id.get(),
                            %source,
                            "durably tracked Flower terminal outcome remains pending"
                        );
                        UntrackedFlowerAttempt::Retain(Some(terminal))
                    }
                }
            }
            Err(track_error) => {
                error!(
                    %experiment_id,
                    flower_run_id = flower_run_id.get(),
                    %track_error,
                    "terminal Flower run ID could not be attached to its lifecycle"
                );
                // Preserve ownership across transient failures; only a durable identity
                // collision makes an ID-less terminal record the safe fallback.
                if !matches!(track_error, StoreError::ExecutionIdentityInUse) {
                    return UntrackedFlowerAttempt::Retain(Some(terminal));
                }
                let outcome = unattached_flower_outcome(terminal, latest.cancellation_reason);
                match self
                    .store
                    .mark_terminal(latest.id, latest.lifecycle_revision, outcome, None)
                    .await
                {
                    Ok(_) => UntrackedFlowerAttempt::Resolved,
                    Err(source) => {
                        error!(
                            %experiment_id,
                            flower_run_id = flower_run_id.get(),
                            %source,
                            "failed to persist the terminal untracked Flower outcome; retrying"
                        );
                        UntrackedFlowerAttempt::Retain(Some(terminal))
                    }
                }
            }
        }
    }

    pub(super) async fn reconcile_flower_runs(&self) -> Result<(), ControlPlaneError> {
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

    pub(super) async fn reconcile_untracked_flower_runs(&self) {
        let pending: Vec<_> = self
            .untracked_flower_runs
            .lock()
            .await
            .iter()
            .map(|(key, terminal)| (*key, *terminal))
            .collect();
        for ((experiment_id, flower_run_id), known_terminal) in pending {
            let _operation = self.operation_guard(experiment_id).await;
            match self
                .reconcile_untracked_flower_run(experiment_id, flower_run_id, known_terminal)
                .await
            {
                UntrackedFlowerAttempt::Resolved => {
                    self.untracked_flower_runs
                        .lock()
                        .await
                        .remove(&(experiment_id, flower_run_id));
                }
                UntrackedFlowerAttempt::Retain(terminal) => {
                    self.untracked_flower_runs
                        .lock()
                        .await
                        .insert((experiment_id, flower_run_id), terminal);
                }
            }
        }
    }

    async fn reconcile_untracked_flower_run(
        &self,
        experiment_id: Uuid,
        flower_run_id: FlowerRunId,
        known_terminal: Option<UntrackedFlowerTerminal>,
    ) -> UntrackedFlowerAttempt {
        if known_terminal.is_some() {
            return self
                .try_cancel_untracked_flower(
                    experiment_id,
                    flower_run_id,
                    known_terminal,
                    &"periodic Flower recovery is persisting a confirmed terminal outcome",
                )
                .await;
        }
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
                return UntrackedFlowerAttempt::Resolved;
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
                        return UntrackedFlowerAttempt::Resolved;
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
                            return UntrackedFlowerAttempt::Resolved;
                        }
                    }
                }
            }
        }

        self.try_cancel_untracked_flower(
            experiment_id,
            flower_run_id,
            None,
            &"periodic Flower recovery could not persist the returned run ID",
        )
        .await
    }

    pub(super) async fn reconcile_flower_record(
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
                    diagnostic: None,
                };
                self.store
                    .mark_terminal(record.id, record.lifecycle_revision, outcome, None)
                    .await?;
                Ok(())
            }
        }
    }

    pub(super) async fn reconcile_flower_cancellation(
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
                diagnostic: None,
            },
        };
        Ok(self
            .store
            .mark_terminal(record.id, record.lifecycle_revision, outcome, None)
            .await?)
    }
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
            diagnostic: None,
        },
        (UntrackedFlowerTerminal::Completed, _) => TerminalOutcome::Completed,
        (UntrackedFlowerTerminal::Failed, _) => TerminalOutcome::Failed {
            code: "flower_run_failed".to_owned(),
            message: "Flower reported a failed run before its identity was durably attached"
                .to_owned(),
            diagnostic: None,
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
            diagnostic: None,
        },
        (UntrackedFlowerTerminal::Completed, _) => TerminalOutcome::Failed {
            code: "flower_run_completed_untracked".to_owned(),
            message: "Flower completed before its run ID could be attached to the control lifecycle"
                .to_owned(),
            diagnostic: None,
        },
        (UntrackedFlowerTerminal::Failed, _) => TerminalOutcome::Failed {
            code: "flower_run_failed".to_owned(),
            message: "Flower reported a failed run before its identity was durably attached"
                .to_owned(),
            diagnostic: None,
        },
    }
}
