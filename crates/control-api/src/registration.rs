//! Server-only Flower run registration materialization.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use uuid::Uuid;

const REGISTRATION_SCHEMA_VERSION: &str = "1.0.0";
const MAX_TRANSPORT_MAP_BYTES: u64 = 2 * 1024 * 1024;

/// Trusted filesystem and container-path settings for Flower registration.
#[derive(Clone, Debug)]
pub struct FlowerRegistrationSettings {
    /// Host directory mounted read-only into the SuperLink run registry.
    pub registry_directory: PathBuf,
    /// Host-side authenticated transport map produced during provisioning.
    pub transport_map_path: PathBuf,
    /// Artifact root as seen inside the SuperLink container.
    pub container_artifact_root: PathBuf,
    /// Flower version expected by the pinned deployment.
    pub flower_version: String,
}

/// Materializes run descriptors consumed only by the trusted ServerApp.
#[derive(Clone, Debug)]
pub struct FlowerRegistrationWriter {
    settings: FlowerRegistrationSettings,
}

impl FlowerRegistrationWriter {
    /// Creates a writer from trusted control-plane settings.
    pub fn new(settings: FlowerRegistrationSettings) -> Result<Self, RegistrationError> {
        if !settings.registry_directory.is_absolute()
            || !settings.container_artifact_root.is_absolute()
        {
            return Err(RegistrationError::InvalidSettings(
                "registry_directory and container_artifact_root must be absolute",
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
        let transport_map = self.read_transport_map()?;
        let nodes = validate_transport_map(
            transport_map,
            num_clients,
            self.settings.flower_version.as_str(),
        )?;
        let artifact_path = self.container_artifact_path(project_run_id);
        let registration = RunRegistration {
            schema_version: REGISTRATION_SCHEMA_VERSION,
            project_run_id,
            artifact_path,
            experiment_config,
            identity_mode: "manifest",
            nodes,
            deployment: DeploymentRecord {
                flower_version: self.settings.flower_version.clone(),
                isolation_mode: "subprocess",
                transport_map: self
                    .settings
                    .transport_map_path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("transport-node-map.json")
                    .to_owned(),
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

    fn read_transport_map(&self) -> Result<TransportMap, RegistrationError> {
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
        serde_json::from_slice(&bytes).map_err(RegistrationError::ParseTransportMap)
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
    /// A control-plane filesystem operation failed.
    #[error("failed to {0} {1}: {2}")]
    Filesystem(&'static str, PathBuf, #[source] std::io::Error),
    /// The transport map is not valid typed JSON.
    #[error("unable to decode authenticated Flower transport map: {0}")]
    ParseTransportMap(#[source] serde_json::Error),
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
    isolation_mode: &'static str,
    transport_map: String,
}

fn validate_transport_map(
    transport_map: TransportMap,
    num_clients: usize,
    expected_flower_version: &str,
) -> Result<Vec<RegisteredNode>, RegistrationError> {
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
    if transport_map.topology_manifest.is_empty() || transport_map.nodes.len() != num_clients {
        return Err(RegistrationError::InvalidTransportMap(format!(
            "expected {num_clients} provisioned nodes"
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
    Ok(registered)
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
mod tests {
    use std::fs;

    use serde_json::json;
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn materializes_only_server_owned_artifact_path_and_manifest_identities() {
        let temp = TempDir::new().expect("temporary directory");
        let registry = temp.path().join("registry");
        fs::create_dir(&registry).expect("registry directory");
        let map = temp.path().join("transport.json");
        fs::write(
            &map,
            serde_json::to_vec(&json!({
                "schema_version": "1.0.0",
                "topology_manifest": "deploy/flower/topology.json",
                "flower_version": "1.32.1",
                "nodes": [
                    {
                        "client_id": "client-00",
                        "partition_id": 0,
                        "compose_service": "supernode-00",
                        "observed_node_id": "9001",
                        "auth_public_key_sha256": "a".repeat(64)
                    },
                    {
                        "client_id": "client-01",
                        "partition_id": 1,
                        "compose_service": "supernode-01",
                        "observed_node_id": "9002",
                        "auth_public_key_sha256": "b".repeat(64)
                    }
                ]
            }))
            .expect("serialize map"),
        )
        .expect("write map");
        let writer = FlowerRegistrationWriter::new(FlowerRegistrationSettings {
            registry_directory: registry,
            transport_map_path: map,
            container_artifact_root: PathBuf::from("/app/artifacts"),
            flower_version: "1.32.1".to_owned(),
        })
        .expect("registration writer");
        let run_id = Uuid::new_v4();
        let forbidden = writer
            .materialize(
                run_id,
                json!({"data": {"num_clients": 2}, "database_url": "must-not-pass"}),
            )
            .expect_err("credentials must not cross the registration boundary");
        assert!(matches!(forbidden, RegistrationError::InvalidConfig(_)));

        let path = writer
            .materialize(run_id, json!({"data": {"num_clients": 2}}))
            .expect("materialize registration");
        let value: Value = serde_json::from_slice(&fs::read(&path).expect("read registration"))
            .expect("decode registration");

        assert_eq!(value["artifact_path"], format!("/app/artifacts/{run_id}"));
        assert_eq!(value["nodes"][0]["client_id"], "client-00");
        assert!(value["nodes"][0].get("auth_public_key_sha256").is_none());
        assert!(!value.to_string().contains("database_url"));

        let original = fs::read(&path).expect("read immutable registration");
        writer
            .materialize(run_id, json!({"data": {"num_clients": 2}}))
            .expect_err("an existing registration must never be replaced");
        assert_eq!(
            fs::read(path).expect("read registration after rejected replacement"),
            original
        );
    }
}
