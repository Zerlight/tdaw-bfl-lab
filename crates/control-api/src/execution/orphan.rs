//! Safe recovery of local runners whose original supervisor no longer exists.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sysinfo::{
    Pid, Process, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind,
};
use thiserror::Error;
use tokio::time::{Instant, sleep};

use super::{LocalExecutionError, LocalRunRequest, LocalRunnerProgram};

const PROCESS_POLL_INTERVAL: Duration = Duration::from_millis(25);
const MAX_SHEBANG_BYTES: u64 = 4_096;
const ORPHAN_STOP_REQUEST_FILE: &str = ".control-stop-request";

/// Result of checking and, when ownership is proven, terminating a stale runner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OrphanProcessOutcome {
    /// No process owned the expected execution boundary.
    NotRunning,
    /// The persisted PID belonged to a different process, so no signal was sent.
    IdentityMismatch,
    /// The matching runner stopped after its artifact-scoped control request.
    StoppedCooperatively,
}

/// Failures that prevent safe orphan reconciliation.
#[derive(Debug, Error)]
pub enum OrphanProcessError {
    /// The local command boundary could not be reconstructed.
    #[error(transparent)]
    LocalExecution(#[from] LocalExecutionError),
    /// The trusted runner executable could not be inspected.
    #[error("failed to inspect local runner executable {0}: {1}")]
    ExecutableInspection(PathBuf, #[source] std::io::Error),
    /// A script interpreter could not be identified without executing another resolver.
    #[error("local runner script has an unsupported interpreter declaration: {0}")]
    UnsupportedInterpreter(String),
    /// More than one process claimed the same supposedly unique run boundary.
    #[error("{0} processes matched one local runner boundary; no signal was sent")]
    AmbiguousIdentity(usize),
    /// A spawned process disappeared before its durable identity was recorded.
    #[error("local runner PID {0} disappeared before its identity could be persisted")]
    SpawnedProcessMissing(u32),
    /// A spawned PID did not match the configured executable and argument boundary.
    #[error("spawned local runner PID {0} did not match its configured command boundary")]
    SpawnedIdentityMismatch(u32),
    /// The operating system could not provide enough metadata for a safe decision.
    #[error("operating system could not inspect executable and argv for local runner PID {0}")]
    ProcessIdentityUnavailable(u32),
    /// A persisted PID was missing its OS process birth time.
    #[error("persisted local runner PID {0} has no process start-time identity")]
    MissingProcessStartTime(u32),
    /// A PID-less scan could not rule out an unreadable process identity.
    #[error("{0} process identities were unavailable while scanning for a local runner")]
    ProcessScanUnavailable(usize),
    /// The artifact-scoped cooperative stop request could not be persisted.
    #[error("failed to write local runner stop request {0}: {1}")]
    StopRequestFilesystem(PathBuf, #[source] std::io::Error),
    /// A verified process remained alive after the bounded cooperative stop request.
    #[error("verified local runner PID {0} ignored its cooperative stop request")]
    TerminationTimedOut(u32),
}

#[derive(Debug)]
struct ExpectedProcessIdentity {
    process_executable: PathBuf,
    command_shapes: Vec<ExpectedCommand>,
}

#[derive(Debug)]
struct ExpectedCommand {
    values: Vec<OsString>,
    path_positions: Vec<usize>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Inspection {
    Missing,
    Unavailable,
    Mismatch,
    Match,
}

/// Verifies a newly spawned process and returns its OS birth time for durable
/// PID-reuse detection.
pub(crate) fn local_process_start_time(
    program: &LocalRunnerProgram,
    request: &LocalRunRequest,
    pid: u32,
) -> Result<u64, OrphanProcessError> {
    let expected = expected_identity(program, request)?;
    let mut system = System::new();
    let pid_value = Pid::from_u32(pid);
    match inspect_process(&mut system, pid_value, &expected, None) {
        Inspection::Match => Ok(system
            .process(pid_value)
            .expect("matching process was just inspected")
            .start_time()),
        Inspection::Missing => Err(OrphanProcessError::SpawnedProcessMissing(pid)),
        Inspection::Mismatch => Err(OrphanProcessError::SpawnedIdentityMismatch(pid)),
        Inspection::Unavailable => Err(OrphanProcessError::ProcessIdentityUnavailable(pid)),
    }
}

/// Finds the unique stale runner, verifies its executable and full argv, and
/// requests a cooperative stop through its assigned artifact directory. A persisted PID narrows
/// the check; `None` closes the crash
/// window between process spawn and PID persistence by scanning for the exact
/// UUID-scoped command boundary.
pub(crate) async fn terminate_local_orphan(
    program: &LocalRunnerProgram,
    request: &LocalRunRequest,
    persisted_pid: Option<u32>,
    persisted_start_time_seconds: Option<u64>,
    limit: Duration,
) -> Result<OrphanProcessOutcome, OrphanProcessError> {
    let expected = expected_identity(program, request)?;
    let mut system = System::new();
    let (pid, expected_start_time) = match persisted_pid {
        Some(0) => return Ok(OrphanProcessOutcome::IdentityMismatch),
        Some(pid) => (
            Pid::from_u32(pid),
            Some(
                persisted_start_time_seconds
                    .ok_or(OrphanProcessError::MissingProcessStartTime(pid))?,
            ),
        ),
        None => match find_matching_process(&mut system, &expected)? {
            Some(pid) => (pid, None),
            None => return Ok(OrphanProcessOutcome::NotRunning),
        },
    };

    match inspect_process(&mut system, pid, &expected, expected_start_time) {
        Inspection::Missing => return Ok(OrphanProcessOutcome::NotRunning),
        Inspection::Mismatch => return Ok(OrphanProcessOutcome::IdentityMismatch),
        Inspection::Unavailable => {
            return Err(OrphanProcessError::ProcessIdentityUnavailable(pid.as_u32()));
        }
        Inspection::Match => {}
    }

    write_stop_request(request)?;
    if wait_until_not_matching(&mut system, pid, &expected, expected_start_time, limit).await? {
        return Ok(OrphanProcessOutcome::StoppedCooperatively);
    }
    Err(OrphanProcessError::TerminationTimedOut(pid.as_u32()))
}

fn write_stop_request(request: &LocalRunRequest) -> Result<(), OrphanProcessError> {
    let path = request.artifact_directory.join(ORPHAN_STOP_REQUEST_FILE);
    match OpenOptions::new().create_new(true).write(true).open(&path) {
        Ok(mut file) => file
            .write_all(b"stop\n")
            .and_then(|()| file.sync_all())
            .map_err(|source| OrphanProcessError::StopRequestFilesystem(path, source)),
        Err(source) if source.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(source) => Err(OrphanProcessError::StopRequestFilesystem(path, source)),
    }
}

fn expected_identity(
    program: &LocalRunnerProgram,
    request: &LocalRunRequest,
) -> Result<ExpectedProcessIdentity, OrphanProcessError> {
    let spec = program.command_spec(request)?;
    ExpectedProcessIdentity::from_command(Path::new(spec.executable()), spec.arguments())
}

impl ExpectedProcessIdentity {
    fn from_command(
        configured_executable: &Path,
        arguments: &[OsString],
    ) -> Result<Self, OrphanProcessError> {
        let configured_executable = canonicalize_executable(configured_executable)?;
        let shebang = read_shebang(&configured_executable)?;
        let Some((interpreter, interpreter_argument)) = shebang else {
            return Ok(Self {
                process_executable: configured_executable.clone(),
                command_shapes: vec![command_shape(
                    [configured_executable.into_os_string()],
                    arguments,
                    vec![0],
                )],
            });
        };

        if interpreter == Path::new("/usr/bin/env") {
            return Err(OrphanProcessError::UnsupportedInterpreter(
                "/usr/bin/env requires runtime PATH resolution".to_owned(),
            ));
        }
        if !interpreter.is_absolute() {
            return Err(OrphanProcessError::UnsupportedInterpreter(
                interpreter.display().to_string(),
            ));
        }
        let interpreter = canonicalize_executable(&interpreter)?;
        let mut expanded_prefix = vec![interpreter.clone().into_os_string()];
        if let Some(argument) = interpreter_argument {
            expanded_prefix.push(argument);
        }
        let script_position = expanded_prefix.len();
        expanded_prefix.push(configured_executable.clone().into_os_string());

        Ok(Self {
            process_executable: interpreter,
            command_shapes: vec![
                command_shape(
                    [configured_executable.clone().into_os_string()],
                    arguments,
                    vec![0],
                ),
                command_shape(expanded_prefix, arguments, vec![0, script_position]),
            ],
        })
    }

    fn inspect(&self, process: &Process, expected_start_time: Option<u64>) -> Inspection {
        if process.status() == ProcessStatus::Zombie {
            return Inspection::Missing;
        }
        if expected_start_time.is_some_and(|expected| process.start_time() != expected) {
            return Inspection::Mismatch;
        }
        let Some(executable) = process.exe() else {
            return Inspection::Unavailable;
        };
        match paths_resolve_equal(executable, &self.process_executable) {
            Ok(true) => {}
            Ok(false) => return Inspection::Mismatch,
            Err(()) => return Inspection::Unavailable,
        }
        if process.cmd().is_empty() {
            return Inspection::Unavailable;
        }
        let mut unavailable = false;
        for shape in &self.command_shapes {
            match shape.matches(process.cmd()) {
                Ok(true) => return Inspection::Match,
                Ok(false) => {}
                Err(()) => unavailable = true,
            }
        }
        if unavailable {
            Inspection::Unavailable
        } else {
            Inspection::Mismatch
        }
    }
}

impl ExpectedCommand {
    fn matches(&self, actual: &[OsString]) -> Result<bool, ()> {
        if actual.len() != self.values.len() {
            return Ok(false);
        }
        for (index, value) in actual.iter().enumerate() {
            let matches = if self.path_positions.contains(&index) {
                paths_resolve_equal(Path::new(value), Path::new(&self.values[index]))?
            } else {
                value == &self.values[index]
            };
            if !matches {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn command_shape(
    prefix: impl IntoIterator<Item = OsString>,
    arguments: &[OsString],
    path_positions: Vec<usize>,
) -> ExpectedCommand {
    let mut values: Vec<_> = prefix.into_iter().collect();
    values.extend_from_slice(arguments);
    ExpectedCommand {
        values,
        path_positions,
    }
}

fn canonicalize_executable(path: &Path) -> Result<PathBuf, OrphanProcessError> {
    fs::canonicalize(path)
        .map_err(|source| OrphanProcessError::ExecutableInspection(path.to_owned(), source))
}

fn read_shebang(
    executable: &Path,
) -> Result<Option<(PathBuf, Option<OsString>)>, OrphanProcessError> {
    let mut bytes = Vec::new();
    fs::File::open(executable)
        .and_then(|file| file.take(MAX_SHEBANG_BYTES).read_to_end(&mut bytes))
        .map_err(|source| {
            OrphanProcessError::ExecutableInspection(executable.to_owned(), source)
        })?;
    if !bytes.starts_with(b"#!") {
        return Ok(None);
    }
    let line_end = bytes
        .iter()
        .position(|byte| *byte == b'\n')
        .unwrap_or(bytes.len());
    let declaration = std::str::from_utf8(&bytes[2..line_end])
        .map_err(|_| {
            OrphanProcessError::UnsupportedInterpreter("the shebang is not valid UTF-8".to_owned())
        })?
        .trim();
    let interpreter_end = declaration
        .find(char::is_whitespace)
        .unwrap_or(declaration.len());
    let (interpreter, remainder) = declaration.split_at(interpreter_end);
    if interpreter.is_empty() {
        return Err(OrphanProcessError::UnsupportedInterpreter(
            "the shebang has no interpreter".to_owned(),
        ));
    }
    let argument = remainder.trim();
    Ok(Some((
        PathBuf::from(interpreter),
        (!argument.is_empty()).then(|| OsString::from(argument)),
    )))
}

fn find_matching_process(
    system: &mut System,
    expected: &ExpectedProcessIdentity,
) -> Result<Option<Pid>, OrphanProcessError> {
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, process_refresh_kind());
    let mut matches = Vec::new();
    let mut unavailable = 0;
    for (pid, process) in system.processes() {
        match expected.inspect(process, None) {
            Inspection::Match => matches.push(*pid),
            Inspection::Unavailable => unavailable += 1,
            Inspection::Missing | Inspection::Mismatch => {}
        }
    }
    match matches.as_slice() {
        [] if unavailable > 0 => Err(OrphanProcessError::ProcessScanUnavailable(unavailable)),
        [] => Ok(None),
        [pid] => Ok(Some(*pid)),
        many => Err(OrphanProcessError::AmbiguousIdentity(many.len())),
    }
}

fn inspect_process(
    system: &mut System,
    pid: Pid,
    expected: &ExpectedProcessIdentity,
    expected_start_time: Option<u64>,
) -> Inspection {
    let pids = [pid];
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        process_refresh_kind(),
    );
    match system.process(pid) {
        None => Inspection::Missing,
        Some(process) => expected.inspect(process, expected_start_time),
    }
}

async fn wait_until_not_matching(
    system: &mut System,
    pid: Pid,
    expected: &ExpectedProcessIdentity,
    expected_start_time: Option<u64>,
    limit: Duration,
) -> Result<bool, OrphanProcessError> {
    let deadline = Instant::now() + limit;
    loop {
        match inspect_process(system, pid, expected, expected_start_time) {
            Inspection::Missing | Inspection::Mismatch => return Ok(true),
            Inspection::Unavailable => {
                return Err(OrphanProcessError::ProcessIdentityUnavailable(pid.as_u32()));
            }
            Inspection::Match => {}
        }
        let now = Instant::now();
        if now >= deadline {
            return Ok(false);
        }
        sleep(PROCESS_POLL_INTERVAL.min(deadline - now)).await;
    }
}

fn process_refresh_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .with_cmd(UpdateKind::Always)
        .with_exe(UpdateKind::Always)
        .without_tasks()
}

fn paths_resolve_equal(left: &Path, right: &Path) -> Result<bool, ()> {
    fs::canonicalize(left)
        .and_then(|left| fs::canonicalize(right).map(|right| left == right))
        .map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_identity_requires_every_argument() {
        let executable = fs::canonicalize("/bin/sh").expect("/bin/sh");
        let identity = ExpectedProcessIdentity::from_command(
            &executable,
            &[OsString::from("--run-id"), OsString::from("expected")],
        )
        .expect("identity");
        let shape = &identity.command_shapes[0];
        assert_eq!(
            shape.matches(&[
                executable.into_os_string(),
                OsString::from("--run-id"),
                OsString::from("expected"),
            ]),
            Ok(true)
        );
        assert_eq!(
            shape.matches(&[
                OsString::from("/bin/sh"),
                OsString::from("--run-id"),
                OsString::from("different"),
            ]),
            Ok(false)
        );
    }
}
