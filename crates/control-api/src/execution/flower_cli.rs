//! Flower CLI adapter for an already-running SuperLink.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use tokio::process::Command;
use tokio::time::timeout;

use super::{
    FlowerBoundaryError, FlowerBoundaryFuture, FlowerNode, FlowerRunBoundary, FlowerRunId,
    FlowerRunOutcome, FlowerRunStatus, FlowerSubmitRequest, bounded_lossy,
    configure_sanitized_environment, duration_ms,
};

const READINESS_COMMAND_TIMEOUT: Duration = Duration::from_secs(5);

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

    async fn list_nodes_cli(&self) -> Result<Vec<FlowerNode>, FlowerBoundaryError> {
        let arguments = vec![
            OsString::from("supernode"),
            OsString::from("list"),
            self.program.superlink.clone(),
            OsString::from("--format"),
            OsString::from("json"),
        ];
        let output = self
            .run_command_with_timeout("supernode list", &arguments, self.readiness_timeout())
            .await?;
        parse_flower_nodes(&output)
    }

    fn readiness_timeout(&self) -> Duration {
        self.command_timeout.min(READINESS_COMMAND_TIMEOUT)
    }

    async fn run_command(
        &self,
        operation: &'static str,
        arguments: &[OsString],
    ) -> Result<Vec<u8>, FlowerBoundaryError> {
        self.run_command_with_timeout(operation, arguments, self.command_timeout)
            .await
    }

    async fn run_command_with_timeout(
        &self,
        operation: &'static str,
        arguments: &[OsString],
        command_timeout: Duration,
    ) -> Result<Vec<u8>, FlowerBoundaryError> {
        let mut command = Command::new(&self.program.executable);
        command
            .args(arguments)
            .stdin(Stdio::null())
            .kill_on_drop(true);
        configure_sanitized_environment(&mut command, Some(&self.program.flwr_home))
            .map_err(FlowerBoundaryError::Environment)?;
        let output = timeout(command_timeout, command.output())
            .await
            .map_err(|_| {
                FlowerBoundaryError::CommandTimedOut(operation, duration_ms(command_timeout))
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

    fn list_nodes(&self) -> FlowerBoundaryFuture<'_, Vec<FlowerNode>> {
        Box::pin(self.list_nodes_cli())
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

#[derive(Debug, Deserialize)]
struct FlowerCliNodeListResponse {
    success: bool,
    nodes: Vec<FlowerCliNode>,
}

#[derive(Debug, Deserialize)]
struct FlowerCliNode {
    #[serde(rename = "node-id")]
    node_id: String,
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

fn parse_flower_nodes(output: &[u8]) -> Result<Vec<FlowerNode>, FlowerBoundaryError> {
    let response: FlowerCliNodeListResponse = serde_json::from_slice(output)
        .map_err(|source| FlowerBoundaryError::InvalidCliResponse("supernode list", source))?;
    if !response.success {
        return Err(FlowerBoundaryError::Rejected("supernode list"));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut nodes = Vec::with_capacity(response.nodes.len());
    for node in response.nodes {
        let node_id = node
            .node_id
            .parse::<u64>()
            .map_err(|_| FlowerBoundaryError::MalformedNodeId)?;
        if node_id.to_string() != node.node_id {
            return Err(FlowerBoundaryError::MalformedNodeId);
        }
        if !seen.insert(node_id) {
            return Err(FlowerBoundaryError::DuplicateNodeId(node_id));
        }
        nodes.push(FlowerNode::new(node_id, node.status == "online"));
    }
    Ok(nodes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cli_with_timeout(command_timeout: Duration) -> FlowerCliClient {
        FlowerCliClient::new(
            FlowerCliProgram::new("flwr", ".", "local", ".flwr").expect("valid test program"),
            command_timeout,
        )
    }

    #[test]
    fn readiness_timeout_is_short_without_lengthening_command_deadlines() {
        assert_eq!(
            cli_with_timeout(Duration::from_secs(120)).readiness_timeout(),
            Duration::from_secs(5)
        );
        assert_eq!(
            cli_with_timeout(Duration::from_secs(2)).readiness_timeout(),
            Duration::from_secs(2)
        );
    }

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

    #[test]
    fn parses_bounded_supernode_readiness_fields() {
        let output = br#"{
            "success": true,
            "nodes": [
                {"node-id":"9001","status":"online","owner-name":"none"},
                {"node-id":"9002","status":"offline","owner-name":"none"}
            ]
        }"#;

        assert_eq!(
            parse_flower_nodes(output).expect("valid node listing"),
            vec![FlowerNode::new(9001, true), FlowerNode::new(9002, false)]
        );
        let duplicate = br#"{
            "success": true,
            "nodes": [
                {"node-id":"9","status":"online"},
                {"node-id":"9","status":"online"}
            ]
        }"#;
        assert!(matches!(
            parse_flower_nodes(duplicate),
            Err(FlowerBoundaryError::DuplicateNodeId(9))
        ));
    }
}
