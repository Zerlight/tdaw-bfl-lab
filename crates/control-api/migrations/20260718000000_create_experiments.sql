CREATE TABLE experiments (
    id UUID PRIMARY KEY,
    name TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'draft',
    execution_mode TEXT NOT NULL,
    config JSONB NOT NULL,
    resolved_config JSONB,
    artifact_path TEXT,
    local_pid BIGINT,
    local_process_start_time_seconds BIGINT,
    flower_run_id TEXT,
    exit_code INTEGER,
    exit_signal INTEGER,
    failure_code TEXT,
    failure_message TEXT,
    lifecycle_revision BIGINT NOT NULL DEFAULT 0,
    created_at_utc TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_at_utc TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    queued_at_utc TIMESTAMPTZ,
    started_at_utc TIMESTAMPTZ,
    stop_requested_at_utc TIMESTAMPTZ,
    cancellation_reason TEXT,
    process_exited_at_utc TIMESTAMPTZ,
    finished_at_utc TIMESTAMPTZ,
    last_reconciled_at_utc TIMESTAMPTZ,

    CONSTRAINT experiments_name_not_blank CHECK (name = btrim(name) AND name <> ''),
    CONSTRAINT experiments_status_valid CHECK (
        status IN ('draft', 'queued', 'running', 'completed', 'failed', 'stopped')
    ),
    CONSTRAINT experiments_execution_mode_valid CHECK (
        execution_mode IN ('local-research', 'flower-visible', 'flower-secaggplus')
    ),
    CONSTRAINT experiments_config_object CHECK (jsonb_typeof(config) = 'object'),
    CONSTRAINT experiments_resolved_config_object CHECK (
        resolved_config IS NULL OR jsonb_typeof(resolved_config) = 'object'
    ),
    CONSTRAINT experiments_config_mode_matches CHECK (
        (config #>> '{execution,mode}') IS NOT DISTINCT FROM execution_mode
    ),
    CONSTRAINT experiments_resolved_config_mode_matches CHECK (
        resolved_config IS NULL
        OR (resolved_config #>> '{execution,mode}') IS NOT DISTINCT FROM execution_mode
    ),
    CONSTRAINT experiments_artifact_path_unique UNIQUE (artifact_path),
    CONSTRAINT experiments_artifact_path_not_blank CHECK (
        artifact_path IS NULL OR artifact_path <> ''
    ),
    CONSTRAINT experiments_local_pid_valid CHECK (local_pid IS NULL OR local_pid > 0),
    CONSTRAINT experiments_local_process_start_time_valid CHECK (
        local_process_start_time_seconds IS NULL OR local_process_start_time_seconds > 0
    ),
    CONSTRAINT experiments_local_process_identity_complete CHECK (
        (local_pid IS NULL) = (local_process_start_time_seconds IS NULL)
    ),
    CONSTRAINT experiments_flower_run_id_valid CHECK (
        flower_run_id IS NULL
        OR (
            flower_run_id ~ '^(0|[1-9][0-9]{0,19})$'
            AND (
                length(flower_run_id) < 20
                OR flower_run_id <= '18446744073709551615'
            )
        )
    ),
    CONSTRAINT experiments_execution_identity_exclusive CHECK (
        num_nonnulls(local_pid, flower_run_id) <= 1
    ),
    CONSTRAINT experiments_execution_identity_matches_mode CHECK (
        (execution_mode = 'local-research' AND flower_run_id IS NULL)
        OR (execution_mode <> 'local-research' AND local_pid IS NULL)
    ),
    CONSTRAINT experiments_exit_identity_matches_mode CHECK (
        execution_mode = 'local-research'
        OR (exit_code IS NULL AND exit_signal IS NULL AND process_exited_at_utc IS NULL)
    ),
    CONSTRAINT experiments_exit_status_exclusive CHECK (
        num_nonnulls(exit_code, exit_signal) <= 1
    ),
    CONSTRAINT experiments_exit_timestamp_required CHECK (
        (exit_code IS NULL AND exit_signal IS NULL)
        OR process_exited_at_utc IS NOT NULL
    ),
    CONSTRAINT experiments_process_exit_consistent CHECK (
        process_exited_at_utc IS NULL
        OR (local_pid IS NOT NULL AND status IN ('completed', 'failed', 'stopped'))
    ),
    CONSTRAINT experiments_revision_valid CHECK (lifecycle_revision >= 0),
    CONSTRAINT experiments_start_reservation_complete CHECK (
        (status = 'draft'
            AND resolved_config IS NULL
            AND artifact_path IS NULL
            AND queued_at_utc IS NULL)
        OR (status <> 'draft'
            AND resolved_config IS NOT NULL
            AND artifact_path IS NOT NULL
            AND queued_at_utc IS NOT NULL)
    ),
    CONSTRAINT experiments_queued_has_no_execution_identity CHECK (
        status <> 'queued' OR (local_pid IS NULL AND flower_run_id IS NULL)
    ),
    CONSTRAINT experiments_running_has_execution_identity CHECK (
        status <> 'running'
        OR (execution_mode = 'local-research' AND local_pid IS NOT NULL)
        OR (execution_mode <> 'local-research' AND flower_run_id IS NOT NULL)
    ),
    CONSTRAINT experiments_started_timestamp_consistent CHECK (
        (started_at_utc IS NOT NULL) = (num_nonnulls(local_pid, flower_run_id) = 1)
    ),
    CONSTRAINT experiments_finished_timestamp_consistent CHECK (
        (status IN ('completed', 'failed', 'stopped')) = (finished_at_utc IS NOT NULL)
    ),
    CONSTRAINT experiments_stopped_after_request CHECK (
        status <> 'stopped' OR cancellation_reason IS NOT DISTINCT FROM 'user'
    ),
    CONSTRAINT experiments_cancellation_reason_valid CHECK (
        cancellation_reason IS NULL
        OR (
            status <> 'draft'
            AND cancellation_reason IN ('user', 'start-compensation')
        )
    ),
    CONSTRAINT experiments_cancellation_request_complete CHECK (
        (stop_requested_at_utc IS NULL) = (cancellation_reason IS NULL)
    ),
    CONSTRAINT experiments_start_compensation_valid CHECK (
        cancellation_reason IS DISTINCT FROM 'start-compensation'
        OR (
            execution_mode IN ('flower-visible', 'flower-secaggplus')
            AND status IN ('running', 'completed', 'failed')
            AND flower_run_id IS NOT NULL
        )
    ),
    CONSTRAINT experiments_failure_details_consistent CHECK (
        (status = 'failed' AND failure_code IS NOT NULL AND failure_code <> ''
            AND failure_message IS NOT NULL AND failure_message <> '')
        OR (status <> 'failed' AND failure_code IS NULL AND failure_message IS NULL)
    ),
    CONSTRAINT experiments_completed_local_exit_success CHECK (
        status <> 'completed'
        OR execution_mode <> 'local-research'
        OR (exit_code IS NOT NULL AND exit_code = 0)
    )
);

CREATE INDEX experiments_created_at_idx
    ON experiments (created_at_utc DESC, id DESC);

CREATE INDEX experiments_reconciliation_idx
    ON experiments (status, updated_at_utc)
    WHERE status IN ('queued', 'running');

CREATE UNIQUE INDEX experiments_active_local_pid_unique
    ON experiments (local_pid)
    WHERE status IN ('queued', 'running') AND local_pid IS NOT NULL;

CREATE UNIQUE INDEX experiments_active_flower_run_id_unique
    ON experiments (flower_run_id)
    WHERE status IN ('queued', 'running') AND flower_run_id IS NOT NULL;
