//! Process and Flower execution boundaries for experiment lifecycle management.
//!
//! Local research runs use one directly spawned child process. Flower runs use
//! the Flower CLI control boundary to submit to or cancel work on an existing
//! SuperLink; this module never starts containers or invokes Docker.

mod orphan;

pub use self::orphan::{OrphanProcessError, OrphanProcessOutcome};
pub(crate) use self::orphan::{local_process_start_time, terminate_local_orphan};

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::future::Future;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use thiserror::Error;
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tokio::time::timeout;
use uuid::Uuid;

const STDOUT_LOG: &str = "stdout.log";
const STDERR_LOG: &str = "stderr.log";

/// A trusted local-runner executable and its fixed leading arguments.
///
/// The program is control-plane configuration, never experiment input. At
/// launch, [`LocalRunRequest`] contributes the only run-specific arguments.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalRunnerProgram {
    executable: OsString,
    leading_arguments: Vec<OsString>,
    working_directory: Option<PathBuf>,
}

impl LocalRunnerProgram {
    /// Creates a program from an executable and explicit, trusted arguments.
    pub fn new<I, S>(
        executable: impl Into<OsString>,
        leading_arguments: I,
    ) -> Result<Self, LocalExecutionError>
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        let executable = executable.into();
        if executable.is_empty() {
            return Err(LocalExecutionError::EmptyExecutable);
        }
        let executable_path = PathBuf::from(&executable);
        if !executable_path.is_absolute() {
            return Err(LocalExecutionError::RelativeExecutable(executable_path));
        }
        let executable = fs::canonicalize(&executable_path)
            .map_err(|source| {
                LocalExecutionError::Filesystem(
                    "resolve local runner executable",
                    executable_path.clone(),
                    source,
                )
            })?
            .into_os_string();
        Ok(Self {
            executable,
            leading_arguments: leading_arguments.into_iter().map(Into::into).collect(),
            working_directory: None,
        })
    }

    /// Sets the trusted working directory used by the runner process.
    #[must_use]
    pub fn with_working_directory(mut self, path: impl Into<PathBuf>) -> Self {
        self.working_directory = Some(path.into());
        self
    }

    /// Builds the exact shell-free command specification for one run.
    pub fn command_spec(
        &self,
        request: &LocalRunRequest,
    ) -> Result<LocalCommandSpec, LocalExecutionError> {
        let (artifact_directory, config_path) = validate_local_paths(request)?;
        let mut arguments = self.leading_arguments.clone();
        arguments.extend([
            OsString::from("--run-id"),
            OsString::from(request.project_run_id.to_string()),
            OsString::from("--artifact-path"),
            artifact_directory.clone().into_os_string(),
            OsString::from("--config"),
            config_path.into_os_string(),
        ]);
        Ok(LocalCommandSpec {
            executable: self.executable.clone(),
            arguments,
            working_directory: self.working_directory.clone(),
            artifact_directory,
        })
    }
}

/// Run-specific values allowed to cross the local runner boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalRunRequest {
    project_run_id: Uuid,
    artifact_directory: PathBuf,
    config_path: PathBuf,
}

impl LocalRunRequest {
    /// Creates a request; paths are canonicalized and validated before spawn.
    pub fn new(
        project_run_id: Uuid,
        artifact_directory: impl Into<PathBuf>,
        config_path: impl Into<PathBuf>,
    ) -> Self {
        Self {
            project_run_id,
            artifact_directory: artifact_directory.into(),
            config_path: config_path.into(),
        }
    }
}

/// The exact executable and argument array for one local run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalCommandSpec {
    executable: OsString,
    arguments: Vec<OsString>,
    working_directory: Option<PathBuf>,
    artifact_directory: PathBuf,
}

impl LocalCommandSpec {
    /// Returns the trusted executable path.
    pub fn executable(&self) -> &OsStr {
        &self.executable
    }

    /// Returns the explicit argument array; no shell parsing is performed.
    pub fn arguments(&self) -> &[OsString] {
        &self.arguments
    }
}

/// Spawns and supervises one local-research child per request.
#[derive(Clone, Copy, Debug, Default)]
pub struct LocalProcessSupervisor;

impl LocalProcessSupervisor {
    /// Spawns one child with cleared environment, explicit arguments, and file logs.
    pub fn spawn(
        &self,
        program: &LocalRunnerProgram,
        request: &LocalRunRequest,
    ) -> Result<LocalRunHandle, LocalExecutionError> {
        let spec = program.command_spec(request)?;
        let stdout_path = spec.artifact_directory.join(STDOUT_LOG);
        let stderr_path = spec.artifact_directory.join(STDERR_LOG);
        let stdout = open_new_log(&stdout_path)?;
        let stderr = open_new_log(&stderr_path)?;

        let mut command = Command::new(&spec.executable);
        command
            .args(&spec.arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr))
            .kill_on_drop(true);
        if let Some(working_directory) = &spec.working_directory {
            command.current_dir(working_directory);
        }
        configure_sanitized_environment(&mut command, None)?;

        let child = command
            .spawn()
            .map_err(|source| LocalExecutionError::Spawn(spec.executable, source))?;
        Ok(LocalRunHandle {
            child,
            artifact_directory: spec.artifact_directory,
        })
    }
}

/// A live local runner process owned by the control API.
#[derive(Debug)]
pub struct LocalRunHandle {
    child: Child,
    artifact_directory: PathBuf,
}

impl LocalRunHandle {
    /// Returns the OS process ID while it remains available.
    pub fn process_id(&self) -> Option<u32> {
        self.child.id()
    }

    /// Returns the canonical artifact directory assigned to this child.
    pub fn artifact_directory(&self) -> &Path {
        &self.artifact_directory
    }

    /// Checks for process completion without waiting.
    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>, LocalExecutionError> {
        self.child
            .try_wait()
            .map_err(LocalExecutionError::ProcessWait)
    }

    /// Waits until the runner exits.
    pub async fn wait(&mut self) -> Result<ExitStatus, LocalExecutionError> {
        self.child
            .wait()
            .await
            .map_err(LocalExecutionError::ProcessWait)
    }

    /// Requests platform process termination and waits no longer than `limit`.
    pub async fn terminate(
        &mut self,
        limit: Duration,
    ) -> Result<TerminationOutcome, LocalExecutionError> {
        if let Some(status) = self.try_wait()? {
            return Ok(TerminationOutcome::AlreadyExited(status));
        }
        self.child
            .start_kill()
            .map_err(LocalExecutionError::ProcessTerminate)?;
        match timeout(limit, self.child.wait()).await {
            Ok(result) => result
                .map(TerminationOutcome::Terminated)
                .map_err(LocalExecutionError::ProcessWait),
            Err(_) => Err(LocalExecutionError::TerminationTimedOut(
                self.process_id(),
                duration_ms(limit),
            )),
        }
    }
}

/// Result of a bounded local-process termination request.
#[derive(Debug)]
pub enum TerminationOutcome {
    /// The process had already exited before termination was requested.
    AlreadyExited(ExitStatus),
    /// The supervisor requested termination and observed the resulting exit.
    Terminated(ExitStatus),
}

/// Failures while validating, spawning, or supervising a local runner.
#[derive(Debug, Error)]
pub enum LocalExecutionError {
    /// The configured executable was empty.
    #[error("local runner executable must not be empty")]
    EmptyExecutable,
    /// The runner executable was not an absolute path.
    #[error("local runner executable must be an absolute path: {0}")]
    RelativeExecutable(PathBuf),
    /// A required inherited environment value was unavailable.
    #[error("required runner environment variable {0} is not set")]
    MissingEnvironment(&'static str),
    /// The artifact path was not absolute.
    #[error("artifact directory must be absolute: {0}")]
    RelativeArtifactDirectory(PathBuf),
    /// The artifact directory name did not match the project UUID.
    #[error("artifact directory must end with project run ID {0}: {1}")]
    ArtifactRunIdMismatch(Uuid, PathBuf),
    /// The config path resolved outside its assigned artifact directory.
    #[error("runner config must be a file inside {0}: {1}")]
    ConfigOutsideArtifactDirectory(PathBuf, PathBuf),
    /// A filesystem operation failed.
    #[error("failed to {0} {1}: {2}")]
    Filesystem(&'static str, PathBuf, #[source] std::io::Error),
    /// The operating system could not spawn the configured executable.
    #[error("failed to spawn local runner {0:?}: {1}")]
    Spawn(OsString, #[source] std::io::Error),
    /// Polling or waiting for the child failed.
    #[error("failed to wait for local runner: {0}")]
    ProcessWait(#[source] std::io::Error),
    /// Requesting child termination failed.
    #[error("failed to terminate local runner: {0}")]
    ProcessTerminate(#[source] std::io::Error),
    /// The child did not report exit before the deadline.
    #[error("local runner {0:?} did not exit within {1} ms")]
    TerminationTimedOut(Option<u32>, u128),
}

/// Flower's run identifier, kept distinct from the project UUID.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FlowerRunId(u64);

impl FlowerRunId {
    /// Creates a Flower run identifier from its unsigned integer value.
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the integer value used by Flower's control API.
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for FlowerRunId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// Lifecycle status reported by Flower for a submitted run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlowerRunStatus {
    /// Flower accepted the run but has not begun app startup.
    Pending,
    /// Flower is starting the run-scoped application processes.
    Starting,
    /// The Flower application is running.
    Running,
    /// Flower finished the run with a terminal outcome.
    Finished(FlowerRunOutcome),
}

/// Terminal sub-status reported for a finished Flower run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlowerRunOutcome {
    /// The run completed successfully.
    Completed,
    /// The run failed.
    Failed,
    /// The run was stopped through the control boundary.
    Stopped,
}

/// A validated Flower submission containing only the project-ID override file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlowerSubmitRequest {
    project_run_id: Uuid,
    run_config_path: PathBuf,
}

impl FlowerSubmitRequest {
    /// Atomically reserves and writes the exact one-key Flower override file.
    pub fn materialize(
        project_run_id: Uuid,
        run_config_path: impl Into<PathBuf>,
    ) -> Result<Self, FlowerBoundaryError> {
        let request = Self {
            project_run_id,
            run_config_path: run_config_path.into(),
        };
        request.validate_path()?;
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&request.run_config_path)
            .map_err(|source| {
                FlowerBoundaryError::Filesystem(
                    "create Flower run config",
                    request.run_config_path.clone(),
                    source,
                )
            })?;
        file.write_all(request.expected_contents().as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|source| {
                FlowerBoundaryError::Filesystem(
                    "write Flower run config",
                    request.run_config_path.clone(),
                    source,
                )
            })?;
        Ok(request)
    }

    /// Loads an existing one-key override file after verifying its exact content.
    pub fn from_existing(
        project_run_id: Uuid,
        run_config_path: impl Into<PathBuf>,
    ) -> Result<Self, FlowerBoundaryError> {
        let request = Self {
            project_run_id,
            run_config_path: run_config_path.into(),
        };
        request.validate()?;
        Ok(request)
    }

    /// Returns the project UUID sent to the Flower ServerApp.
    pub fn project_run_id(&self) -> Uuid {
        self.project_run_id
    }

    /// Returns the exact TOML override path passed to `flwr run`.
    pub fn run_config_path(&self) -> &Path {
        &self.run_config_path
    }

    fn validate(&self) -> Result<(), FlowerBoundaryError> {
        self.validate_path()?;
        let mut contents = String::new();
        fs::File::open(&self.run_config_path)
            .and_then(|mut file| file.read_to_string(&mut contents))
            .map_err(|source| {
                FlowerBoundaryError::Filesystem(
                    "read Flower run config",
                    self.run_config_path.clone(),
                    source,
                )
            })?;
        if contents != self.expected_contents() {
            return Err(FlowerBoundaryError::InvalidRunConfig(
                self.run_config_path.clone(),
            ));
        }
        Ok(())
    }

    fn validate_path(&self) -> Result<(), FlowerBoundaryError> {
        if !self.run_config_path.is_absolute() {
            return Err(FlowerBoundaryError::RelativePath(
                self.run_config_path.clone(),
            ));
        }
        Ok(())
    }

    fn expected_contents(&self) -> String {
        format!("project-run-id = \"{}\"\n", self.project_run_id)
    }
}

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

/// Boxed future returned by the object-safe Flower boundary.
pub type FlowerBoundaryFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, FlowerBoundaryError>> + Send + 'a>>;

/// Object-safe asynchronous boundary for Flower run submission and cancellation.
pub trait FlowerRunBoundary: Send + Sync {
    /// Submits one registered run to an existing SuperLink.
    fn submit<'a>(
        &'a self,
        request: &'a FlowerSubmitRequest,
    ) -> FlowerBoundaryFuture<'a, FlowerRunId>;

    /// Cancels one Flower run without stopping shared federation infrastructure.
    fn cancel<'a>(&'a self, run_id: FlowerRunId) -> FlowerBoundaryFuture<'a, ()>;

    /// Returns the current status without changing federation state.
    fn status<'a>(&'a self, run_id: FlowerRunId) -> FlowerBoundaryFuture<'a, FlowerRunStatus>;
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

/// Deterministic, process-free Flower boundary for lifecycle tests.
#[derive(Clone, Debug)]
pub struct InMemoryFlowerBoundary {
    state: Arc<Mutex<InMemoryFlowerState>>,
}

#[derive(Debug)]
struct InMemoryFlowerState {
    next_run_id: u64,
    submissions: BTreeMap<FlowerRunId, FlowerSubmitRequest>,
    cancellation_attempts: Vec<FlowerRunId>,
    cancellations: BTreeSet<FlowerRunId>,
    statuses: BTreeMap<FlowerRunId, FlowerRunStatus>,
    fail_next_cancellation: bool,
}

impl InMemoryFlowerBoundary {
    /// Creates a stub whose first submission receives `first_run_id`.
    pub fn new(first_run_id: u64) -> Self {
        Self {
            state: Arc::new(Mutex::new(InMemoryFlowerState {
                next_run_id: first_run_id,
                submissions: BTreeMap::new(),
                cancellation_attempts: Vec::new(),
                cancellations: BTreeSet::new(),
                statuses: BTreeMap::new(),
                fail_next_cancellation: false,
            })),
        }
    }

    /// Returns an immutable snapshot of recorded calls.
    pub async fn snapshot(&self) -> InMemoryFlowerSnapshot {
        let state = self.state.lock().await;
        InMemoryFlowerSnapshot {
            submissions: state
                .submissions
                .iter()
                .map(|(run_id, request)| (*run_id, request.clone()))
                .collect(),
            cancellation_attempts: state.cancellation_attempts.clone(),
            cancellations: state.cancellations.iter().copied().collect(),
            statuses: state
                .statuses
                .iter()
                .map(|(id, status)| (*id, *status))
                .collect(),
        }
    }

    /// Advances a known run to a caller-selected status for reconciliation tests.
    pub async fn set_status(
        &self,
        run_id: FlowerRunId,
        status: FlowerRunStatus,
    ) -> Result<(), FlowerBoundaryError> {
        let mut state = self.state.lock().await;
        let current = state
            .statuses
            .get_mut(&run_id)
            .ok_or(FlowerBoundaryError::UnknownStubRun(run_id))?;
        *current = status;
        Ok(())
    }

    /// Makes the next cancellation fail without changing the stub run status.
    pub async fn fail_next_cancellation(&self) {
        self.state.lock().await.fail_next_cancellation = true;
    }
}

impl Default for InMemoryFlowerBoundary {
    fn default() -> Self {
        Self::new(1)
    }
}

impl FlowerRunBoundary for InMemoryFlowerBoundary {
    fn submit<'a>(
        &'a self,
        request: &'a FlowerSubmitRequest,
    ) -> FlowerBoundaryFuture<'a, FlowerRunId> {
        Box::pin(async move {
            request.validate()?;
            let mut state = self.state.lock().await;
            let run_id = FlowerRunId::new(state.next_run_id);
            state.next_run_id = state
                .next_run_id
                .checked_add(1)
                .ok_or(FlowerBoundaryError::RunIdExhausted)?;
            state.submissions.insert(run_id, request.clone());
            state.statuses.insert(run_id, FlowerRunStatus::Pending);
            Ok(run_id)
        })
    }

    fn cancel<'a>(&'a self, run_id: FlowerRunId) -> FlowerBoundaryFuture<'a, ()> {
        Box::pin(async move {
            let mut state = self.state.lock().await;
            state.cancellation_attempts.push(run_id);
            if state.fail_next_cancellation {
                state.fail_next_cancellation = false;
                return Err(FlowerBoundaryError::InjectedCancellationFailure(run_id));
            }
            if !state.submissions.contains_key(&run_id) {
                return Err(FlowerBoundaryError::UnknownStubRun(run_id));
            }
            if !state.cancellations.insert(run_id) {
                return Err(FlowerBoundaryError::AlreadyCancelled(run_id));
            }
            state
                .statuses
                .insert(run_id, FlowerRunStatus::Finished(FlowerRunOutcome::Stopped));
            Ok(())
        })
    }

    fn status<'a>(&'a self, run_id: FlowerRunId) -> FlowerBoundaryFuture<'a, FlowerRunStatus> {
        Box::pin(async move {
            self.state
                .lock()
                .await
                .statuses
                .get(&run_id)
                .copied()
                .ok_or(FlowerBoundaryError::UnknownStubRun(run_id))
        })
    }
}

/// Recorded calls from [`InMemoryFlowerBoundary`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InMemoryFlowerSnapshot {
    /// Submitted Flower IDs and their project requests, ordered by Flower ID.
    pub submissions: Vec<(FlowerRunId, FlowerSubmitRequest)>,
    /// Cancellation attempts in call order, including injected failures.
    pub cancellation_attempts: Vec<FlowerRunId>,
    /// Cancelled Flower IDs in ascending order.
    pub cancellations: Vec<FlowerRunId>,
    /// Current statuses ordered by Flower run ID.
    pub statuses: Vec<(FlowerRunId, FlowerRunStatus)>,
}

/// Failures at the Flower submission/cancellation boundary.
#[derive(Debug, Error)]
pub enum FlowerBoundaryError {
    /// The configured `flwr` executable was empty.
    #[error("Flower CLI executable must not be empty")]
    EmptyExecutable,
    /// The configured SuperLink connection name was empty.
    #[error("Flower SuperLink connection name must not be empty")]
    EmptySuperlink,
    /// A control-plane path was not absolute.
    #[error("Flower control path must be absolute: {0}")]
    RelativePath(PathBuf),
    /// The override file had content other than the project run ID.
    #[error("Flower run config must contain only project-run-id: {0}")]
    InvalidRunConfig(PathBuf),
    /// A filesystem operation failed.
    #[error("failed to {0} {1}: {2}")]
    Filesystem(&'static str, PathBuf, #[source] std::io::Error),
    /// Building the sanitized child environment failed.
    #[error("invalid Flower CLI environment: {0}")]
    Environment(#[source] LocalExecutionError),
    /// Starting a Flower control command failed.
    #[error("failed to start Flower {0} command: {1}")]
    CommandSpawn(&'static str, #[source] std::io::Error),
    /// A Flower control command exceeded its deadline.
    #[error("Flower {0} command exceeded {1} ms")]
    CommandTimedOut(&'static str, u128),
    /// A Flower command returned a non-zero exit status.
    #[error("Flower {0} command failed with code {1:?}: {2}")]
    CommandFailed(&'static str, Option<i32>, String),
    /// Flower returned malformed JSON.
    #[error("Flower {0} returned invalid JSON: {1}")]
    InvalidCliResponse(&'static str, #[source] serde_json::Error),
    /// Flower reported an unsuccessful operation.
    #[error("Flower rejected the {0} request")]
    Rejected(&'static str),
    /// Successful submission output omitted its run ID.
    #[error("Flower submission response omitted run-id")]
    MissingRunId,
    /// Flower returned a run ID outside the unsigned integer contract.
    #[error("Flower submission response contained a malformed run-id")]
    MalformedRunId,
    /// The deterministic stub exhausted its ID range.
    #[error("in-memory Flower run ID space exhausted")]
    RunIdExhausted,
    /// The deterministic stub was asked to cancel an unknown run.
    #[error("in-memory Flower run {0} does not exist")]
    UnknownStubRun(FlowerRunId),
    /// The deterministic stub was asked to cancel the same run twice.
    #[error("in-memory Flower run {0} was already cancelled")]
    AlreadyCancelled(FlowerRunId),
    /// The deterministic stub injected a transient cancellation failure.
    #[error("in-memory Flower run {0} cancellation failed by request")]
    InjectedCancellationFailure(FlowerRunId),
    /// Flower status output did not describe exactly the requested run.
    #[error("Flower status response did not contain exactly run {0}")]
    StatusRunMismatch(FlowerRunId),
    /// Flower returned a status outside its pinned lifecycle vocabulary.
    #[error("Flower returned unknown run status {0:?}")]
    UnknownStatus(String),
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

fn validate_local_paths(
    request: &LocalRunRequest,
) -> Result<(PathBuf, PathBuf), LocalExecutionError> {
    if !request.artifact_directory.is_absolute() {
        return Err(LocalExecutionError::RelativeArtifactDirectory(
            request.artifact_directory.clone(),
        ));
    }
    let artifact_directory =
        canonicalize(&request.artifact_directory, "resolve artifact directory")?;
    let expected_directory_name = request.project_run_id.to_string();
    if artifact_directory.file_name() != Some(OsStr::new(&expected_directory_name)) {
        return Err(LocalExecutionError::ArtifactRunIdMismatch(
            request.project_run_id,
            artifact_directory,
        ));
    }
    let config_path = canonicalize(&request.config_path, "resolve runner config")?;
    if !artifact_directory.is_dir()
        || !config_path.is_file()
        || !config_path.starts_with(&artifact_directory)
    {
        return Err(LocalExecutionError::ConfigOutsideArtifactDirectory(
            artifact_directory,
            config_path,
        ));
    }
    Ok((artifact_directory, config_path))
}

fn canonicalize(path: &Path, operation: &'static str) -> Result<PathBuf, LocalExecutionError> {
    fs::canonicalize(path)
        .map_err(|source| LocalExecutionError::Filesystem(operation, path.to_path_buf(), source))
}

fn open_new_log(path: &Path) -> Result<fs::File, LocalExecutionError> {
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|source| {
            LocalExecutionError::Filesystem("create process log", path.to_path_buf(), source)
        })
}

fn configure_sanitized_environment(
    command: &mut Command,
    flwr_home: Option<&Path>,
) -> Result<(), LocalExecutionError> {
    command.env_clear();
    let mut has_path = false;
    for (key, value) in env::vars_os() {
        if inherited_environment_allowed(&key) {
            has_path |= key == OsStr::new("PATH");
            command.env(key, value);
        }
    }
    if !has_path {
        return Err(LocalExecutionError::MissingEnvironment("PATH"));
    }
    if let Some(path) = flwr_home {
        command.env("FLWR_HOME", path);
    }
    Ok(())
}

fn inherited_environment_allowed(key: &OsStr) -> bool {
    let Some(key) = key.to_str() else {
        return false;
    };
    matches!(
        key,
        "PATH" | "TMPDIR" | "LANG" | "TDAW_GIT_COMMIT" | "TDAW_GIT_DIRTY"
    ) || key.starts_with("LC_")
}

fn duration_ms(duration: Duration) -> u128 {
    duration.as_millis()
}

fn bounded_lossy(bytes: &[u8]) -> String {
    const LIMIT: usize = 4_096;
    let bytes = bytes.get(..bytes.len().min(LIMIT)).unwrap_or(bytes);
    String::from_utf8_lossy(bytes).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn inherited_environment_is_an_explicit_allowlist() {
        assert!(inherited_environment_allowed(OsStr::new("PATH")));
        assert!(inherited_environment_allowed(OsStr::new("LC_ALL")));
        assert!(!inherited_environment_allowed(OsStr::new("DATABASE_URL")));
        assert!(!inherited_environment_allowed(OsStr::new("PGPASSWORD")));
        assert!(!inherited_environment_allowed(OsStr::new("DOCKER_HOST")));
        assert!(!inherited_environment_allowed(OsStr::new("DOCKER_CONFIG")));
        assert!(!inherited_environment_allowed(OsStr::new("HOME")));
    }

    #[tokio::test]
    async fn in_memory_flower_boundary_is_deterministic() {
        let temp = TempDir::new().expect("temporary directory");
        let first_id = Uuid::new_v4();
        let second_id = Uuid::new_v4();
        let first = FlowerSubmitRequest::materialize(
            first_id,
            temp.path().join(format!("{first_id}.run-config.toml")),
        )
        .expect("first run config");
        let second = FlowerSubmitRequest::materialize(
            second_id,
            temp.path().join(format!("{second_id}.run-config.toml")),
        )
        .expect("second run config");
        let boundary = InMemoryFlowerBoundary::new(40);

        let first_flower = boundary.submit(&first).await.expect("first submission");
        let second_flower = boundary.submit(&second).await.expect("second submission");
        boundary
            .cancel(first_flower)
            .await
            .expect("first cancellation");

        assert_eq!(first_flower, FlowerRunId::new(40));
        assert_eq!(second_flower, FlowerRunId::new(41));
        let snapshot = boundary.snapshot().await;
        assert_eq!(snapshot.submissions.len(), 2);
        assert_eq!(snapshot.cancellations, vec![FlowerRunId::new(40)]);
        assert_eq!(
            boundary.status(first_flower).await.expect("stopped status"),
            FlowerRunStatus::Finished(FlowerRunOutcome::Stopped)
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
}
