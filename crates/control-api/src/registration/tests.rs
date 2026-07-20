use std::fs;

use serde_json::json;
use tempfile::TempDir;

use super::*;

fn write_evidence(
    path: &Path,
    map: &Path,
    isolation_mode: FlowerIsolationMode,
    num_clients: usize,
) {
    let mut services = vec![json!({
        "service": "superlink",
        "role": "superlink",
        "image_reference": "tdaw/flower-superlink:1.32.1",
        "image_id": format!("sha256:{:064x}", 1),
        "platform": "linux/amd64",
        "cpu_limit": {"value": null, "policy": "unbounded_host_default"},
        "memory_limit": {"value": null, "policy": "unbounded_host_default"}
    })];
    for partition_id in 0..num_clients {
        services.push(json!({
            "service": format!("supernode-{partition_id:02}"),
            "role": "supernode",
            "image_reference": "tdaw/flower-supernode:1.32.1",
            "image_id": format!("sha256:{:064x}", partition_id + 2),
            "platform": "linux/amd64",
            "cpu_limit": {"value": null, "policy": "unbounded_host_default"},
            "memory_limit": {"value": null, "policy": "unbounded_host_default"}
        }));
    }
    if isolation_mode == FlowerIsolationMode::Process {
        services.push(json!({
            "service": "superexec-serverapp",
            "role": "server_superexec",
            "image_reference": "tdaw/flower-superexec-server:1.32.1",
            "image_id": format!("sha256:{:064x}", num_clients + 2),
            "platform": "linux/amd64",
            "cpu_limit": {"value": null, "policy": "unbounded_host_default"},
            "memory_limit": {"value": null, "policy": "unbounded_host_default"}
        }));
        for partition_id in 0..num_clients {
            services.push(json!({
                "service": format!("superexec-clientapp-{partition_id:02}"),
                "role": "client_superexec",
                "image_reference": "tdaw/flower-superexec-client:1.32.1",
                "image_id": format!("sha256:{:064x}", num_clients + partition_id + 3),
                "platform": "linux/amd64",
                "cpu_limit": {"value": null, "policy": "unbounded_host_default"},
                "memory_limit": {"value": null, "policy": "unbounded_host_default"}
            }));
        }
    }
    let topology_manifest = isolation_mode.topology_manifest();
    let (appio_scope, appio_enabled) = match isolation_mode {
        FlowerIsolationMode::Subprocess => ("colocated_subprocess", false),
        FlowerIsolationMode::Process => ("external_process", true),
    };
    let evidence = json!({
        "schema_version": "1.0.0",
        "flower_version": "1.32.1",
        "isolation_mode": isolation_mode,
        "compose_project": "tdaw-flower-test",
        "topology": {"manifest": topology_manifest, "sha256": "a".repeat(64)},
        "transport_map": {
            "file_name": map
                .file_name()
                .and_then(|name| name.to_str())
                .expect("UTF-8 map filename"),
            "sha256": sha256_hex(&fs::read(map).expect("read map for hash"))
        },
        "resolved_policy_sha256": "b".repeat(64),
        "image_provenance": {
            "revision_label": "c".repeat(40),
            "dirty_label": "false",
            "binding": "running_image_id_and_oci_labels"
        },
        "measurements_ms": {
            "image_build": 100.0,
            "service_startup": 20.0,
            "readiness": 5.0
        },
        "authentication": {
            "fleet_tls": true,
            "supernode_public_key_auth": true,
            "appio_scope": appio_scope,
            "appio_tls": appio_enabled,
            "superexec_hmac_auth": appio_enabled
        },
        "node_count": num_clients,
        "service_count": services.len(),
        "services": services
    });
    fs::write(
        path,
        serde_json::to_vec_pretty(&evidence).expect("serialize evidence"),
    )
    .expect("write evidence");
}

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
            "topology_manifest": "deploy/flower/topology.process.json",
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
    let evidence = temp.path().join("deployment-evidence.json");
    write_evidence(&evidence, &map, FlowerIsolationMode::Process, 2);
    let writer = FlowerRegistrationWriter::new(FlowerRegistrationSettings {
        registry_directory: registry,
        transport_map_path: map,
        deployment_evidence_path: evidence,
        container_artifact_root: PathBuf::from("/app/artifacts"),
        flower_version: "1.32.1".to_owned(),
        isolation_mode: FlowerIsolationMode::Process,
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
    assert_eq!(value["deployment"]["isolation_mode"], "process");
    assert_eq!(value["deployment"]["node_count"], 2);
    assert_eq!(value["deployment"]["evidence"]["service_count"], 6);
    assert_eq!(
        value["deployment"]["evidence"]["measurements_ms"]["image_build"],
        100.0
    );
    assert!(is_sha256(
        value["deployment"]["evidence_sha256"]
            .as_str()
            .expect("evidence hash")
    ));
    assert_eq!(
        value["deployment"]["topology_manifest"],
        "deploy/flower/topology.process.json"
    );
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

#[test]
fn rejects_an_isolation_mode_and_topology_manifest_mismatch() {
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
            "nodes": [{
                "client_id": "client-00",
                "partition_id": 0,
                "compose_service": "supernode-00",
                "observed_node_id": "9001",
                "auth_public_key_sha256": "a".repeat(64)
            }]
        }))
        .expect("serialize map"),
    )
    .expect("write map");
    let evidence = temp.path().join("deployment-evidence.json");
    write_evidence(&evidence, &map, FlowerIsolationMode::Process, 1);
    let writer = FlowerRegistrationWriter::new(FlowerRegistrationSettings {
        registry_directory: registry,
        transport_map_path: map,
        deployment_evidence_path: evidence,
        container_artifact_root: PathBuf::from("/app/artifacts"),
        flower_version: "1.32.1".to_owned(),
        isolation_mode: FlowerIsolationMode::Process,
    })
    .expect("registration writer");

    let error = writer
        .materialize(Uuid::new_v4(), json!({"data": {"num_clients": 1}}))
        .expect_err("a process profile must use the process topology manifest");
    assert!(
        error
            .to_string()
            .contains("deploy/flower/topology.process.json")
    );
}

#[test]
fn rejects_deployment_evidence_for_a_different_transport_map() {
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
            "nodes": [{
                "client_id": "client-00",
                "partition_id": 0,
                "compose_service": "supernode-00",
                "observed_node_id": "9001",
                "auth_public_key_sha256": "a".repeat(64)
            }]
        }))
        .expect("serialize map"),
    )
    .expect("write map");
    let evidence = temp.path().join("deployment-evidence.json");
    write_evidence(&evidence, &map, FlowerIsolationMode::Subprocess, 1);
    fs::write(
        &map,
        [fs::read(&map).expect("map"), b"\n".to_vec()].concat(),
    )
    .expect("reformat map after capture");
    let writer = FlowerRegistrationWriter::new(FlowerRegistrationSettings {
        registry_directory: registry,
        transport_map_path: map,
        deployment_evidence_path: evidence,
        container_artifact_root: PathBuf::from("/app/artifacts"),
        flower_version: "1.32.1".to_owned(),
        isolation_mode: FlowerIsolationMode::Subprocess,
    })
    .expect("registration writer");

    let error = writer
        .materialize(Uuid::new_v4(), json!({"data": {"num_clients": 1}}))
        .expect_err("the evidence must bind the exact selected map bytes");
    assert!(error.to_string().contains("SHA-256"));
}

#[test]
fn parses_only_supported_isolation_modes() {
    assert_eq!(
        "subprocess"
            .parse::<FlowerIsolationMode>()
            .expect("subprocess mode"),
        FlowerIsolationMode::Subprocess
    );
    assert_eq!(
        "process"
            .parse::<FlowerIsolationMode>()
            .expect("process mode"),
        FlowerIsolationMode::Process
    );
    assert_eq!(
        FlowerIsolationMode::Process.transport_map_file_name(),
        "transport-node-map.process.json"
    );
    assert_eq!(
        FlowerIsolationMode::Process.deployment_evidence_file_name(),
        "deployment-evidence.process.json"
    );
    assert!("container".parse::<FlowerIsolationMode>().is_err());
}
