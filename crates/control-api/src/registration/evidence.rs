//! Typed validation for sanitized Flower deployment captures.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{FlowerIsolationMode, REGISTRATION_SCHEMA_VERSION, RegistrationError};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DeploymentEvidence {
    schema_version: String,
    flower_version: String,
    isolation_mode: FlowerIsolationMode,
    compose_project: String,
    topology: EvidenceTopology,
    transport_map: EvidenceTransportMap,
    resolved_policy_sha256: String,
    image_provenance: ImageProvenance,
    measurements_ms: DeploymentMeasurements,
    authentication: AuthenticationEvidence,
    node_count: usize,
    service_count: usize,
    services: Vec<ServiceEvidence>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct EvidenceTopology {
    manifest: String,
    sha256: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct EvidenceTransportMap {
    file_name: String,
    sha256: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ImageProvenance {
    revision_label: String,
    dirty_label: String,
    binding: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DeploymentMeasurements {
    image_build: f64,
    service_startup: f64,
    readiness: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AuthenticationEvidence {
    fleet_tls: bool,
    supernode_public_key_auth: bool,
    appio_scope: String,
    appio_tls: bool,
    superexec_hmac_auth: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ServiceEvidence {
    service: String,
    role: String,
    image_reference: String,
    image_id: String,
    platform: String,
    cpu_limit: ResourceLimitEvidence,
    memory_limit: ResourceLimitEvidence,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ResourceLimitEvidence {
    value: Option<String>,
    policy: String,
}

pub(super) struct ExpectedDeployment<'a> {
    pub(super) num_clients: usize,
    pub(super) flower_version: &'a str,
    pub(super) isolation_mode: FlowerIsolationMode,
    pub(super) topology_manifest: &'a str,
    pub(super) transport_map_name: &'a str,
    pub(super) transport_map_sha256: &'a str,
}

pub(super) fn validate_deployment_evidence(
    evidence: &DeploymentEvidence,
    expected: &ExpectedDeployment<'_>,
) -> Result<(), RegistrationError> {
    let invalid = |message: &str| RegistrationError::InvalidDeploymentEvidence(message.to_owned());
    if evidence.schema_version != REGISTRATION_SCHEMA_VERSION {
        return Err(invalid("unsupported schema_version"));
    }
    if evidence.flower_version != expected.flower_version {
        return Err(invalid("Flower version does not match control settings"));
    }
    if evidence.isolation_mode != expected.isolation_mode {
        return Err(invalid("isolation mode does not match control settings"));
    }
    if evidence.topology.manifest != expected.topology_manifest {
        return Err(invalid("topology manifest does not match isolation mode"));
    }
    if evidence.transport_map.file_name != expected.transport_map_name
        || evidence.transport_map.sha256 != expected.transport_map_sha256
    {
        return Err(invalid(
            "transport map name or SHA-256 does not match selected map",
        ));
    }
    if !is_sha256(&evidence.topology.sha256)
        || !is_sha256(&evidence.transport_map.sha256)
        || !is_sha256(&evidence.resolved_policy_sha256)
    {
        return Err(invalid(
            "manifest and policy hashes must be lowercase SHA-256 values",
        ));
    }
    if evidence.node_count != expected.num_clients
        || evidence.service_count != evidence.services.len()
    {
        return Err(invalid(
            "node or service count does not match captured evidence",
        ));
    }
    let expected_service_count = match expected.isolation_mode {
        FlowerIsolationMode::Subprocess => expected.num_clients + 1,
        FlowerIsolationMode::Process => (2 * expected.num_clients) + 2,
    };
    if evidence.service_count != expected_service_count {
        return Err(invalid(
            "service count does not match the selected isolation profile",
        ));
    }

    let expected_authentication = match expected.isolation_mode {
        FlowerIsolationMode::Subprocess => ("colocated_subprocess", false),
        FlowerIsolationMode::Process => ("external_process", true),
    };
    if !evidence.authentication.fleet_tls
        || !evidence.authentication.supernode_public_key_auth
        || evidence.authentication.appio_scope != expected_authentication.0
        || evidence.authentication.appio_tls != expected_authentication.1
        || evidence.authentication.superexec_hmac_auth != expected_authentication.1
    {
        return Err(invalid(
            "authenticated transport policy does not match isolation mode",
        ));
    }
    if !is_git_commit(&evidence.image_provenance.revision_label)
        || !matches!(
            evidence.image_provenance.dirty_label.as_str(),
            "true" | "false"
        )
        || evidence.image_provenance.binding != "running_image_id_and_oci_labels"
    {
        return Err(invalid("image provenance labels are invalid"));
    }
    if [
        evidence.measurements_ms.image_build,
        evidence.measurements_ms.service_startup,
        evidence.measurements_ms.readiness,
    ]
    .into_iter()
    .any(|value| !value.is_finite() || value < 0.0)
    {
        return Err(invalid(
            "deployment measurements must be finite and nonnegative",
        ));
    }
    if evidence.compose_project.is_empty()
        || evidence
            .compose_project
            .bytes()
            .any(|byte| !(byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')))
    {
        return Err(invalid("Compose project name is invalid"));
    }

    let mut service_names = BTreeSet::new();
    let mut superlinks = 0;
    let mut supernodes = 0;
    let mut server_superexecs = 0;
    let mut client_superexecs = 0;
    for service in &evidence.services {
        if service.service.is_empty()
            || !service_names.insert(service.service.as_str())
            || service.image_reference.is_empty()
            || !service.image_id.starts_with("sha256:")
            || !is_sha256(&service.image_id["sha256:".len()..])
            || !service.platform.contains('/')
            || service
                .platform
                .bytes()
                .any(|byte| byte.is_ascii_whitespace())
            || !valid_resource_limit(&service.cpu_limit)
            || !valid_resource_limit(&service.memory_limit)
        {
            return Err(invalid("service image or resource evidence is invalid"));
        }
        match service.role.as_str() {
            "superlink" => superlinks += 1,
            "supernode" => supernodes += 1,
            "server_superexec" => server_superexecs += 1,
            "client_superexec" => client_superexecs += 1,
            _ => return Err(invalid("service role is invalid")),
        }
    }
    let expected_roles = match expected.isolation_mode {
        FlowerIsolationMode::Subprocess => (1, expected.num_clients, 0, 0),
        FlowerIsolationMode::Process => (1, expected.num_clients, 1, expected.num_clients),
    };
    if (superlinks, supernodes, server_superexecs, client_superexecs) != expected_roles {
        return Err(invalid(
            "service roles do not match the selected isolation profile",
        ));
    }
    Ok(())
}

fn valid_resource_limit(limit: &ResourceLimitEvidence) -> bool {
    match (limit.value.as_deref(), limit.policy.as_str()) {
        (None, "unbounded_host_default") => true,
        (Some(value), "compose_service_limit") => {
            value
                .parse::<f64>()
                .is_ok_and(|number| number.is_finite() && number >= 0.0)
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || byte == b'.')
        }
        _ => false,
    }
}

pub(super) fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn is_git_commit(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
