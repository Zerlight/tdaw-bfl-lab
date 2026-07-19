//! Flower CLI adapter for an already-running SuperLink.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use tokio::process::Command;
use tokio::time::timeout;

use super::{
    FlowerBoundaryError, FlowerBoundaryFuture, FlowerRunBoundary, FlowerRunId, FlowerRunOutcome,
    FlowerRunStatus, FlowerSubmitRequest, bounded_lossy, configure_sanitized_environment,
    duration_ms,
};

/// Trusted Flower CLI connection settings for an already-running SuperLink.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlowerCliProgram {
    executable: OsString,
    app_directory: PathBuf,
    superlink: OsString,
    flwr_home: PathBuf,
}

impl FlowerCliProgram {
    /// Creates CLI settings; the named connection is read from `flwr_home/config.toml`.
    pub fn new(
        executable: impl Into<OsString>,
        app_directory: impl Into<PathBuf>,
        superlink: impl Into<OsString>,
        flwr_home: impl Into<PathBuf>,
    ) -> Result<Self, FlowerBoundaryError> {
        let executable = executable.into();
        if executable.is_empty() {
            return Err(FlowerBoundaryError::EmptyExecutable);
        }
        let superlink = superlink.into();
        if superlink.is_empty() {
            return Err(FlowerBoundaryError::EmptySuperlink);
        }
        Ok(Self {
            executable,
            app_directory: app_directory.into(),
            superlink,
            flwr_home: flwr_home.into(),
        })
    }
}

/// A Flower boundary implemented by the installed `flwr` CLI.
#[derive(Clone, Debug)]
pub struct FlowerCliClient {
    program: FlowerCliProgram,
    command_timeout: Duration,
}

impl FlowerCliClient {
    /// Creates a CLI boundary with a deadline for each control command.
    pub fn new(program: FlowerCliProgram, command_timeout: Duration) -> Self {
        Self {
            program,
            command_timeout,
        }
    }

    async fn submit_cli(
        &self,
        request: &FlowerSubmitRequest,
    ) -> Result<FlowerRunId, FlowerBoundaryError> {
        request.validate()?;
        let arguments = vec![
            OsString::from("run"),
            self.program.app_directory.clone().into_os_string(),
            self.program.superlink.clone(),
            OsString::from("--run-config"),
            request.run_config_path.clone().into_os_string(),
            OsString::from("--format"),
            OsString::from("json"),
        ];
        let output = self.run_command("submit", &arguments).await?;
        let response: FlowerCliResponse = serde_json::from_slice(&output)
            .map_err(|source| FlowerBoundaryError::InvalidCliResponse("submit", source))?;
        if !response.success {
            return Err(FlowerBoundaryError::Rejected("submit"));
        }
        let run_id = response
            .run_id
            .ok_or(FlowerBoundaryError::MissingRunId)?
            .parse::<u64>()
            .map_err(|_| FlowerBoundaryError::MalformedRunId)?;
        Ok(FlowerRunId::new(run_id))
    }

    async fn cancel_cli(&self, run_id: FlowerRunId) -> Result<(), FlowerBoundaryError> {
        let arguments = vec![
            OsString::from("stop"),
            OsString::from(run_id.to_string()),
            self.program.superlink.clone(),
            OsString::from("--format"),
            OsString::from("json"),
        ];
        let output = self.run_command("cancel", &arguments).await?;
        let response: FlowerCliResponse = serde_json::from_slice(&output)
            .map_err(|source| FlowerBoundaryError::InvalidCliResponse("cancel", source))?;
        let expected_run_id = run_id.to_string();
        if !response.success || response.run_id.as_deref() != Some(expected_run_id.as_str()) {
            return Err(FlowerBoundaryError::Rejected("cancel"));
        }
        Ok(())
    }

    async fn status_cli(
        &self,
        run_id: FlowerRunId,
    ) -> Result<FlowerRunStatus, FlowerBoundaryError> {
        let arguments = vec![
            OsString::from("list"),
            self.program.superlink.clone(),
            OsString::from("--run-id"),
            OsString::from(run_id.to_string()),
            OsString::from("--format"),
            OsString::from("json"),
        ];
        let output = self.run_command("status", &arguments).await?;
        parse_flower_status(&output, run_id)
    }

    async fn run_command(
        &self,
        operation: &'static str,
        arguments: &[OsString],
    ) -> Result<Vec<u8>, FlowerBoundaryError> {
        let mut command = Command::new(&self.program.executable);
        command
            .args(arguments)
            .stdin(Stdio::null())
            .kill_on_drop(true);
        configure_sanitized_environment(&mut command, Some(&self.program.flwr_home))
            .map_err(FlowerBoundaryError::Environment)?;
        let output = timeout(self.command_timeout, command.output())
            .await
            .map_err(|_| {
                FlowerBoundaryError::CommandTimedOut(operation, duration_ms(self.command_timeout))
            })?
            .map_err(|source| FlowerBoundaryError::CommandSpawn(operation, source))?;
        if !output.status.success() {
            return Err(FlowerBoundaryError::CommandFailed(
                operation,
                output.status.code(),
                bounded_lossy(&output.stderr),
            ));
        }
        Ok(output.stdout)
    }
}

impl FlowerRunBoundary for FlowerCliClient {
    fn submit<'a>(
        &'a self,
        request: &'a FlowerSubmitRequest,
    ) -> FlowerBoundaryFuture<'a, FlowerRunId> {
        Box::pin(self.submit_cli(request))
    }

    fn cancel<'a>(&'a self, run_id: FlowerRunId) -> FlowerBoundaryFuture<'a, ()> {
        Box::pin(self.cancel_cli(run_id))
    }

    fn status<'a>(&'a self, run_id: FlowerRunId) -> FlowerBoundaryFuture<'a, FlowerRunStatus> {
        Box::pin(self.status_cli(run_id))
    }
}

#[derive(Debug, Deserialize)]
struct FlowerCliResponse {
    success: bool,
    #[serde(rename = "run-id")]
    run_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FlowerCliListResponse {
    success: bool,
    runs: Vec<FlowerCliRun>,
}

#[derive(Debug, Deserialize)]
struct FlowerCliRun {
    #[serde(rename = "run-id")]
    run_id: String,
    status: String,
}

fn parse_flower_status(
    output: &[u8],
    expected_run_id: FlowerRunId,
) -> Result<FlowerRunStatus, FlowerBoundaryError> {
    let response: FlowerCliListResponse = serde_json::from_slice(output)
        .map_err(|source| FlowerBoundaryError::InvalidCliResponse("status", source))?;
    if !response.success
        || response.runs.len() != 1
        || response.runs[0].run_id != expected_run_id.to_string()
    {
        return Err(FlowerBoundaryError::StatusRunMismatch(expected_run_id));
    }
    match response.runs[0].status.as_str() {
        "pending" => Ok(FlowerRunStatus::Pending),
        "starting" => Ok(FlowerRunStatus::Starting),
        "running" => Ok(FlowerRunStatus::Running),
        "finished:completed" => Ok(FlowerRunStatus::Finished(FlowerRunOutcome::Completed)),
        "finished:failed" => Ok(FlowerRunStatus::Finished(FlowerRunOutcome::Failed)),
        "finished:stopped" => Ok(FlowerRunStatus::Finished(FlowerRunOutcome::Stopped)),
        status => Err(FlowerBoundaryError::UnknownStatus(status.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_exact_flower_1_32_status_vocabulary() {
        let run_id = FlowerRunId::new(73);
        let cases = [
            ("pending", FlowerRunStatus::Pending),
            ("starting", FlowerRunStatus::Starting),
            ("running", FlowerRunStatus::Running),
            (
                "finished:completed",
                FlowerRunStatus::Finished(FlowerRunOutcome::Completed),
            ),
            (
                "finished:failed",
                FlowerRunStatus::Finished(FlowerRunOutcome::Failed),
            ),
            (
                "finished:stopped",
                FlowerRunStatus::Finished(FlowerRunOutcome::Stopped),
            ),
        ];
        for (raw_status, expected) in cases {
            let output = format!(
                r#"{{"success":true,"runs":[{{"run-id":"73","status":"{raw_status}","status-details":"N/A"}}]}}"#
            );
            assert_eq!(
                parse_flower_status(output.as_bytes(), run_id).expect("known status"),
                expected
            );
        }

        let unknown = br#"{"success":true,"runs":[{"run-id":"73","status":"queued"}]}"#;
        assert!(matches!(
            parse_flower_status(unknown, run_id),
            Err(FlowerBoundaryError::UnknownStatus(status)) if status == "queued"
        ));
    }
}
