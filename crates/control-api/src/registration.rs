//! Server-only Flower run registration materialization.

mod evidence;

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use uuid::Uuid;

#[cfg(test)]
use self::evidence::is_sha256;
use self::evidence::{
    DeploymentEvidence, ExpectedDeployment, sha256_hex, validate_deployment_evidence,
};

const REGISTRATION_SCHEMA_VERSION: &str = "1.0.0";
const FLOWER_FLEET_CAPACITY: usize = 10;
const MAX_TRANSPORT_MAP_BYTES: u64 = 2 * 1024 * 1024;
const MAX_DEPLOYMENT_EVIDENCE_BYTES: u64 = 2 * 1024 * 1024;
const SUBPROCESS_TOPOLOGY_MANIFEST: &str = "deploy/flower/topology.json";
const PROCESS_TOPOLOGY_MANIFEST: &str = "deploy/flower/topology.process.json";

/// Flower app-process isolation selected for one deployment condition.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FlowerIsolationMode {
    /// SuperLink and SuperNodes start colocated SuperExec subprocesses.
    Subprocess,
    /// External SuperExec services run ServerApps and ClientApps.
    Process,
}

impl FlowerIsolationMode {
    fn topology_manifest(self) -> &'static str {
        match self {
            Self::Subprocess => SUBPROCESS_TOPOLOGY_MANIFEST,
            Self::Process => PROCESS_TOPOLOGY_MANIFEST,
        }
    }

    /// Returns the ignored capture filename associated with this isolation profile.
    pub fn deployment_evidence_file_name(self) -> &'static str {
        match self {
            Self::Subprocess => "deployment-evidence.subprocess.json",
            Self::Process => "deployment-evidence.process.json",
        }
    }

    /// Returns the authenticated transport-map filename for this isolation profile.
    pub fn transport_map_file_name(self) -> &'static str {
        match self {
            Self::Subprocess => "transport-node-map.json",
            Self::Process => "transport-node-map.process.json",
        }
    }
}

impl FromStr for FlowerIsolationMode {
    type Err = ParseFlowerIsolationModeError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "subprocess" => Ok(Self::Subprocess),
            "process" => Ok(Self::Process),
            _ => Err(ParseFlowerIsolationModeError(value.to_owned())),
        }
    }
}

/// Error returned for an unsupported Flower isolation mode.
#[derive(Debug, Error)]
#[error("unsupported Flower isolation mode {0:?}; expected 'subprocess' or 'process'")]
pub struct ParseFlowerIsolationModeError(String);

/// Trusted filesystem and container-path settings for Flower registration.
#[derive(Clone, Debug)]
pub struct FlowerRegistrationSettings {
    /// Host directory mounted read-only into the SuperLink run registry.
    pub registry_directory: PathBuf,
    /// Host-side authenticated transport map produced during provisioning.
    pub transport_map_path: PathBuf,
    /// Sanitized capture of the running authenticated Flower deployment.
    pub deployment_evidence_path: PathBuf,
    /// Artifact root as seen inside the SuperLink container.
    pub container_artifact_root: PathBuf,
    /// Flower version expected by the pinned deployment.
    pub flower_version: String,
    /// App-process isolation used by the already-running federation.
    pub isolation_mode: FlowerIsolationMode,
}

/// Materializes run descriptors consumed only by the trusted ServerApp.
#[derive(Clone, Debug)]
pub struct FlowerRegistrationWriter {
    settings: FlowerRegistrationSettings,
}

/// Validated identity capacity of the configured long-lived Flower federation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlowerFleet {
    isolation_mode: FlowerIsolationMode,
    node_ids_by_partition: Vec<u64>,
}

impl FlowerFleet {
    /// Returns the configured app-process isolation profile.
    pub const fn isolation_mode(&self) -> FlowerIsolationMode {
        self.isolation_mode
    }

    /// Returns the number of manifest-backed SuperNodes in the provisioned fleet.
    pub fn provisioned_node_count(&self) -> usize {
        self.node_ids_by_partition.len()
    }

    /// Returns observed Flower node IDs ordered by logical partition.
    pub fn node_ids_by_partition(&self) -> &[u64] {
        &self.node_ids_by_partition
    }
}

impl FlowerRegistrationWriter {
    /// Creates a writer from trusted control-plane settings.
    pub fn new(settings: FlowerRegistrationSettings) -> Result<Self, RegistrationError> {
        if !settings.registry_directory.is_absolute()
            || !settings.transport_map_path.is_absolute()
            || !settings.deployment_evidence_path.is_absolute()
            || !settings.container_artifact_root.is_absolute()
        {
            return Err(RegistrationError::InvalidSettings(
                "registry_directory, transport_map_path, deployment_evidence_path, and container_artifact_root must be absolute",
            ));
        }
        if settings.flower_version.is_empty() {
            return Err(RegistrationError::InvalidSettings(
                "flower_version must not be empty",
            ));
        }
        Ok(Self { settings })
    }

    /// Returns the unique artifact directory as seen by the ServerApp container.
    pub fn container_artifact_path(&self, project_run_id: Uuid) -> PathBuf {
        self.settings
            .container_artifact_root
            .join(project_run_id.to_string())
    }

    /// Returns the trusted isolation profile selected for this API instance.
    pub const fn isolation_mode(&self) -> FlowerIsolationMode {
        self.settings.isolation_mode
    }

    /// Validates the full provisioned fleet without writing a run registration.
    pub fn inspect_fleet(&self) -> Result<FlowerFleet, RegistrationError> {
        Ok(self.prepare_fleet()?.fleet)
    }

    /// Writes one immutable registration and returns its host path.
    pub fn materialize(
        &self,
        project_run_id: Uuid,
        experiment_config: Value,
    ) -> Result<PathBuf, RegistrationError> {
        if contains_forbidden_control_key(&experiment_config) {
            return Err(RegistrationError::InvalidConfig(
                "database credentials and Docker control fields are forbidden",
            ));
        }
        let num_clients = experiment_config
            .pointer("/data/num_clients")
            .and_then(Value::as_u64)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or(RegistrationError::InvalidConfig(
                "data.num_clients must be a positive integer",
            ))?;
        let prepared = self.prepare_fleet()?;
        let fleet_capacity = prepared.fleet.provisioned_node_count();
        if num_clients > fleet_capacity {
            return Err(RegistrationError::InvalidConfig(
                "data.num_clients exceeds the provisioned Flower fleet capacity",
            ));
        }
        let artifact_path = self.container_artifact_path(project_run_id);
        let registration = RunRegistration {
            schema_version: REGISTRATION_SCHEMA_VERSION,
            project_run_id,
            artifact_path,
            experiment_config,
            identity_mode: "manifest",
            nodes: prepared
                .validated_map
                .nodes
                .into_iter()
                .take(num_clients)
                .collect(),
            deployment: DeploymentRecord {
                flower_version: self.settings.flower_version.clone(),
                isolation_mode: self.settings.isolation_mode,
                topology_manifest: prepared.validated_map.topology_manifest,
                transport_map: self
                    .settings
                    .transport_map_path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("transport-node-map.json")
                    .to_owned(),
                node_count: num_clients,
                evidence_sha256: prepared.evidence_sha256,
                evidence: prepared.deployment_evidence,
            },
        };
        let bytes =
            serde_json::to_vec_pretty(&registration).map_err(RegistrationError::Serialize)?;
        let target = self
            .settings
            .registry_directory
            .join(format!("{project_run_id}.json"));
        write_atomic_new(&target, &bytes)?;
        Ok(target)
    }

    fn prepare_fleet(&self) -> Result<PreparedFleet, RegistrationError> {
        let (transport_map, transport_map_sha256) = self.read_transport_map()?;
        let validated_map = validate_transport_map(
            transport_map,
            self.settings.flower_version.as_str(),
            self.settings.isolation_mode.topology_manifest(),
        )?;
        let node_ids_by_partition = validated_map
            .nodes
            .iter()
            .map(|node| {
                node.observed_node_id
                    .parse::<u64>()
                    .expect("validated transport node IDs are canonical u64 values")
            })
            .collect::<Vec<_>>();
        let fleet = FlowerFleet {
            isolation_mode: self.settings.isolation_mode,
            node_ids_by_partition,
        };
        let (deployment_evidence, evidence_sha256) = self.read_deployment_evidence()?;
        let expected_deployment = ExpectedDeployment {
            num_clients: fleet.provisioned_node_count(),
            flower_version: self.settings.flower_version.as_str(),
            isolation_mode: self.settings.isolation_mode,
            topology_manifest: self.settings.isolation_mode.topology_manifest(),
            transport_map_name: self
                .settings
                .transport_map_path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or(RegistrationError::InvalidSettings(
                    "transport_map_path must end in a UTF-8 filename",
                ))?,
            transport_map_sha256: &transport_map_sha256,
        };
        validate_deployment_evidence(&deployment_evidence, &expected_deployment)?;
        Ok(PreparedFleet {
            fleet,
            validated_map,
            deployment_evidence,
            evidence_sha256,
        })
    }

    fn read_transport_map(&self) -> Result<(TransportMap, String), RegistrationError> {
        let metadata = fs::metadata(&self.settings.transport_map_path).map_err(|source| {
            RegistrationError::Filesystem(
                "read transport map metadata",
                self.settings.transport_map_path.clone(),
                source,
            )
        })?;
        if !metadata.is_file() || metadata.len() > MAX_TRANSPORT_MAP_BYTES {
            return Err(RegistrationError::InvalidTransportMap(
                "transport map must be a regular JSON file no larger than 2 MiB".to_owned(),
            ));
        }
        let bytes = fs::read(&self.settings.transport_map_path).map_err(|source| {
            RegistrationError::Filesystem(
                "read transport map",
                self.settings.transport_map_path.clone(),
                source,
            )
        })?;
        let hash = sha256_hex(&bytes);
        let transport_map =
            serde_json::from_slice(&bytes).map_err(RegistrationError::ParseTransportMap)?;
        Ok((transport_map, hash))
    }

    fn read_deployment_evidence(&self) -> Result<(DeploymentEvidence, String), RegistrationError> {
        let metadata = fs::metadata(&self.settings.deployment_evidence_path).map_err(|source| {
            RegistrationError::Filesystem(
                "read deployment evidence metadata",
                self.settings.deployment_evidence_path.clone(),
                source,
            )
        })?;
        if !metadata.is_file() || metadata.len() > MAX_DEPLOYMENT_EVIDENCE_BYTES {
            return Err(RegistrationError::InvalidDeploymentEvidence(
                "deployment evidence must be a regular JSON file no larger than 2 MiB".to_owned(),
            ));
        }
        let bytes = fs::read(&self.settings.deployment_evidence_path).map_err(|source| {
            RegistrationError::Filesystem(
                "read deployment evidence",
                self.settings.deployment_evidence_path.clone(),
                source,
            )
        })?;
        let hash = sha256_hex(&bytes);
        let evidence =
            serde_json::from_slice(&bytes).map_err(RegistrationError::ParseDeploymentEvidence)?;
        Ok((evidence, hash))
    }
}

/// Flower run registration failures surfaced by the control boundary.
#[derive(Debug, Error)]
pub enum RegistrationError {
    /// Trusted settings violate the path/version contract.
    #[error("invalid Flower registration settings: {0}")]
    InvalidSettings(&'static str),
    /// The experiment config does not contain required deployment fields.
    #[error("invalid Flower experiment config: {0}")]
    InvalidConfig(&'static str),
    /// The provisioned map is missing, inconsistent, or still a template.
    #[error("invalid authenticated Flower transport map: {0}")]
    InvalidTransportMap(String),
    /// The deployment capture is missing, inconsistent, or unsafe to record.
    #[error("invalid Flower deployment evidence: {0}")]
    InvalidDeploymentEvidence(String),
    /// A control-plane filesystem operation failed.
    #[error("failed to {0} {1}: {2}")]
    Filesystem(&'static str, PathBuf, #[source] std::io::Error),
    /// The transport map is not valid typed JSON.
    #[error("unable to decode authenticated Flower transport map: {0}")]
    ParseTransportMap(#[source] serde_json::Error),
    /// The deployment evidence is not valid typed JSON.
    #[error("unable to decode Flower deployment evidence: {0}")]
    ParseDeploymentEvidence(#[source] serde_json::Error),
    /// The generated registration could not be serialized.
    #[error("unable to serialize Flower run registration: {0}")]
    Serialize(#[source] serde_json::Error),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TransportMap {
    schema_version: String,
    topology_manifest: String,
    flower_version: String,
    nodes: Vec<TransportNode>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TransportNode {
    client_id: String,
    partition_id: usize,
    compose_service: String,
    observed_node_id: String,
    auth_public_key_sha256: String,
}

#[derive(Debug, Serialize)]
struct RunRegistration {
    schema_version: &'static str,
    project_run_id: Uuid,
    artifact_path: PathBuf,
    experiment_config: Value,
    identity_mode: &'static str,
    nodes: Vec<RegisteredNode>,
    deployment: DeploymentRecord,
}

#[derive(Debug, Serialize)]
struct RegisteredNode {
    observed_node_id: String,
    partition_id: usize,
    client_id: String,
}

#[derive(Debug, Serialize)]
struct DeploymentRecord {
    flower_version: String,
    isolation_mode: FlowerIsolationMode,
    topology_manifest: String,
    transport_map: String,
    node_count: usize,
    evidence_sha256: String,
    evidence: DeploymentEvidence,
}

struct ValidatedTransportMap {
    topology_manifest: String,
    nodes: Vec<RegisteredNode>,
}

struct PreparedFleet {
    fleet: FlowerFleet,
    validated_map: ValidatedTransportMap,
    deployment_evidence: DeploymentEvidence,
    evidence_sha256: String,
}

fn validate_transport_map(
    transport_map: TransportMap,
    expected_flower_version: &str,
    expected_topology_manifest: &str,
) -> Result<ValidatedTransportMap, RegistrationError> {
    if transport_map.schema_version != REGISTRATION_SCHEMA_VERSION {
        return Err(RegistrationError::InvalidTransportMap(format!(
            "unsupported schema_version {:?}",
            transport_map.schema_version
        )));
    }
    if transport_map.flower_version != expected_flower_version {
        return Err(RegistrationError::InvalidTransportMap(format!(
            "expected Flower {expected_flower_version}, found {}",
            transport_map.flower_version
        )));
    }
    if transport_map.topology_manifest != expected_topology_manifest {
        return Err(RegistrationError::InvalidTransportMap(format!(
            "isolation profile requires topology_manifest {expected_topology_manifest:?}, found {:?}",
            transport_map.topology_manifest
        )));
    }
    let num_clients = transport_map.nodes.len();
    if transport_map.topology_manifest.is_empty() || num_clients != FLOWER_FLEET_CAPACITY {
        return Err(RegistrationError::InvalidTransportMap(format!(
            "the provisioned fleet must contain exactly {FLOWER_FLEET_CAPACITY} nodes"
        )));
    }

    let mut partitions = BTreeSet::new();
    let mut observed_ids = BTreeSet::new();
    let mut compose_services = BTreeSet::new();
    let mut registered = Vec::with_capacity(num_clients);
    for node in transport_map.nodes {
        let expected_client_id = format!("client-{:02}", node.partition_id);
        let observed_node_id = node.observed_node_id.parse::<u64>().map_err(|_| {
            RegistrationError::InvalidTransportMap(format!(
                "{} has a non-decimal observed_node_id",
                node.client_id
            ))
        })?;
        let key_hash_is_valid = node.auth_public_key_sha256.len() == 64
            && node
                .auth_public_key_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase());
        if node.partition_id >= num_clients
            || node.client_id != expected_client_id
            || node.compose_service.is_empty()
            || !key_hash_is_valid
            || !partitions.insert(node.partition_id)
            || !observed_ids.insert(observed_node_id)
            || !compose_services.insert(node.compose_service)
        {
            return Err(RegistrationError::InvalidTransportMap(format!(
                "invalid or duplicate identity for {}",
                node.client_id
            )));
        }
        registered.push(RegisteredNode {
            observed_node_id: observed_node_id.to_string(),
            partition_id: node.partition_id,
            client_id: node.client_id,
        });
    }
    if partitions != (0..num_clients).collect() {
        return Err(RegistrationError::InvalidTransportMap(
            "node partitions are not contiguous from zero".to_owned(),
        ));
    }
    registered.sort_by_key(|node| node.partition_id);
    Ok(ValidatedTransportMap {
        topology_manifest: transport_map.topology_manifest,
        nodes: registered,
    })
}

fn contains_forbidden_control_key(value: &Value) -> bool {
    match value {
        Value::Object(values) => values.iter().any(|(key, value)| {
            matches!(
                key.to_ascii_lowercase().as_str(),
                "database_url"
                    | "tdaw_database_url"
                    | "pgpassword"
                    | "postgres_password"
                    | "docker_host"
                    | "docker_config"
                    | "docker_socket"
            ) || contains_forbidden_control_key(value)
        }),
        Value::Array(values) => values.iter().any(contains_forbidden_control_key),
        _ => false,
    }
}

fn write_atomic_new(target: &Path, bytes: &[u8]) -> Result<(), RegistrationError> {
    let temporary = target.with_extension(format!("tmp-{}", Uuid::new_v4()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)?;
        file.write_all(bytes)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        fs::hard_link(&temporary, target)?;
        fs::remove_file(&temporary)?;
        Ok::<(), std::io::Error>(())
    })();
    if let Err(source) = result {
        let _ = fs::remove_file(&temporary);
        return Err(RegistrationError::Filesystem(
            "atomically write run registration",
            target.to_owned(),
            source,
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
