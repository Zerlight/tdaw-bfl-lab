from __future__ import annotations

import copy
import hashlib
import json
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import pytest

from tdaw_fl.flower.deployment_readiness import (
    DeploymentReadinessError,
    validate_deployment_readiness,
)


@dataclass
class ReadinessInputs:
    topology_path: Path
    transport_map_path: Path
    registration_response_dir: Path
    public_key_dir: Path
    online_nodes_path: Path
    compose_path: Path
    topology: dict[str, Any]
    transport_map: dict[str, Any]
    online_nodes: dict[str, Any]
    compose: dict[str, Any]

    def validate(self) -> None:
        validate_deployment_readiness(
            self.topology_path,
            self.transport_map_path,
            self.registration_response_dir,
            self.public_key_dir,
            self.online_nodes_path,
            self.compose_path,
        )


@pytest.fixture
def readiness_inputs(tmp_path: Path) -> ReadinessInputs:
    topology_path = tmp_path / "topology.json"
    transport_map_path = tmp_path / "transport-map.json"
    registration_response_dir = tmp_path / "registrations"
    public_key_dir = tmp_path / "keys"
    online_nodes_path = tmp_path / "online-nodes.json"
    compose_path = tmp_path / "compose.json"
    registration_response_dir.mkdir()
    public_key_dir.mkdir()

    topology_nodes = [
        {
            "logical_client_id": f"client-{index:02d}",
            "partition_id": index,
            "compose_service": f"supernode-{index:02d}",
        }
        for index in range(5)
    ]
    topology = {
        "schema_version": "1.0.0",
        "mode": "flower-visible",
        "flower_version": "1.32.1",
        "isolation": "subprocess",
        "num_partitions": 5,
        "nodes": topology_nodes,
    }

    mapped_nodes = []
    for index in range(5):
        service = f"supernode-{index:02d}"
        public_key = f"public-key-{index}".encode()
        (public_key_dir / f"{service}.pub").write_bytes(public_key)
        node_id = str(10_001 + index)
        mapped_nodes.append(
            {
                "client_id": f"client-{index:02d}",
                "partition_id": index,
                "compose_service": service,
                "observed_node_id": node_id,
                "auth_public_key_sha256": hashlib.sha256(public_key).hexdigest(),
            }
        )
        _write_json(
            registration_response_dir / f"client-{index:02d}.json",
            {"success": True, "node-id": int(node_id)},
        )

    transport_map = {
        "schema_version": "1.0.0",
        "topology_manifest": "deploy/flower/topology.json",
        "flower_version": "1.32.1",
        "nodes": mapped_nodes,
    }
    online_nodes = {
        "success": True,
        "nodes": [
            {"node-id": node["observed_node_id"], "status": "online"} for node in mapped_nodes
        ],
    }
    compose = _valid_compose()

    _write_json(topology_path, topology)
    _write_json(transport_map_path, transport_map)
    _write_json(online_nodes_path, online_nodes)
    _write_json(compose_path, compose)
    return ReadinessInputs(
        topology_path=topology_path,
        transport_map_path=transport_map_path,
        registration_response_dir=registration_response_dir,
        public_key_dir=public_key_dir,
        online_nodes_path=online_nodes_path,
        compose_path=compose_path,
        topology=topology,
        transport_map=transport_map,
        online_nodes=online_nodes,
        compose=compose,
    )


def test_accepts_ready_authenticated_federation(readiness_inputs: ReadinessInputs) -> None:
    readiness_inputs.validate()


def test_rejects_topology_drift(readiness_inputs: ReadinessInputs) -> None:
    readiness_inputs.topology["nodes"][2]["compose_service"] = "supernode-04"
    _write_json(readiness_inputs.topology_path, readiness_inputs.topology)

    with pytest.raises(DeploymentReadinessError, match="canonical"):
        readiness_inputs.validate()


def test_rejects_transport_map_manifest_drift(readiness_inputs: ReadinessInputs) -> None:
    readiness_inputs.transport_map["topology_manifest"] = "other/topology.json"
    _write_json(readiness_inputs.transport_map_path, readiness_inputs.transport_map)

    with pytest.raises(DeploymentReadinessError, match="must reference"):
        readiness_inputs.validate()


@pytest.mark.parametrize(
    ("field", "message"),
    [
        ("observed_node_id", "node IDs must be unique"),
        ("auth_public_key_sha256", "public-key hashes must be unique"),
    ],
)
def test_rejects_duplicate_transport_identity_fields(
    readiness_inputs: ReadinessInputs, field: str, message: str
) -> None:
    nodes = readiness_inputs.transport_map["nodes"]
    nodes[1][field] = nodes[0][field]
    _write_json(readiness_inputs.transport_map_path, readiness_inputs.transport_map)

    with pytest.raises(DeploymentReadinessError, match=message):
        readiness_inputs.validate()


@pytest.mark.parametrize("node_id", ["01", str(2**64)])
def test_rejects_non_u64_transport_node_ids(
    readiness_inputs: ReadinessInputs, node_id: str
) -> None:
    readiness_inputs.transport_map["nodes"][0]["observed_node_id"] = node_id
    _write_json(readiness_inputs.transport_map_path, readiness_inputs.transport_map)

    with pytest.raises(DeploymentReadinessError, match=r"decimal|string|u64"):
        readiness_inputs.validate()


@pytest.mark.parametrize(
    ("drift", "message"),
    [
        ("key", "public-key hash mismatch"),
        ("registration-id", "node-id mismatch"),
        ("registration-failed", "did not report success"),
    ],
)
def test_rejects_key_or_registration_drift(
    readiness_inputs: ReadinessInputs, drift: str, message: str
) -> None:
    if drift == "key":
        (readiness_inputs.public_key_dir / "supernode-00.pub").write_bytes(b"wrong-key")
    else:
        response = {"success": drift != "registration-failed", "node-id": 10_999}
        _write_json(readiness_inputs.registration_response_dir / "client-00.json", response)

    with pytest.raises(DeploymentReadinessError, match=message):
        readiness_inputs.validate()


@pytest.mark.parametrize(
    ("drift", "message"),
    [
        ("extra", "node set mismatch"),
        ("offline", "not online"),
        ("failed", "did not report success"),
    ],
)
def test_rejects_extra_offline_or_failed_node_listing(
    readiness_inputs: ReadinessInputs, drift: str, message: str
) -> None:
    if drift == "extra":
        readiness_inputs.online_nodes["nodes"].append({"node-id": "99999", "status": "online"})
    elif drift == "offline":
        readiness_inputs.online_nodes["nodes"][0]["status"] = "offline"
    else:
        readiness_inputs.online_nodes["success"] = False
    _write_json(readiness_inputs.online_nodes_path, readiness_inputs.online_nodes)

    with pytest.raises(DeploymentReadinessError, match=message):
        readiness_inputs.validate()


@pytest.mark.parametrize(
    ("drift", "message"),
    [
        ("process", "command"),
        ("insecure", "command"),
        ("private-key", "command"),
        ("postgres", "PostgreSQL"),
        ("database-url", "PostgreSQL"),
        ("artifact-mount", "mount only"),
        ("docker-socket", "Docker Engine socket"),
        ("superlink-docker-socket", "Docker Engine socket"),
        ("missing-registry", "bind-mount"),
    ],
)
def test_rejects_resolved_compose_drift(
    readiness_inputs: ReadinessInputs, drift: str, message: str
) -> None:
    compose = copy.deepcopy(readiness_inputs.compose)
    supernode = compose["services"]["supernode-00"]
    if drift == "process":
        supernode["command"][2] = "--isolation=process"
    elif drift == "insecure":
        supernode["command"].append("--insecure")
    elif drift == "private-key":
        supernode["command"][-1] = "--auth-supernode-private-key=/run/secrets/supernode-01-key"
    elif drift == "postgres":
        supernode["environment"]["POSTGRES_PASSWORD"] = "secret"
    elif drift == "database-url":
        supernode["environment"]["DATABASE_URL"] = "postgresql://db/tdaw"
    elif drift == "artifact-mount":
        supernode["volumes"].append(
            {"type": "bind", "source": "/host/runs", "target": "/app/artifacts"}
        )
    elif drift == "docker-socket":
        supernode["volumes"][0]["source"] = "/var/run/docker.sock"
    elif drift == "superlink-docker-socket":
        compose["services"]["superlink"]["volumes"].append(
            {
                "type": "bind",
                "source": "/var/run/docker.sock",
                "target": "/var/run/docker.sock",
            }
        )
    else:
        compose["services"]["superlink"]["volumes"] = [
            volume
            for volume in compose["services"]["superlink"]["volumes"]
            if volume["target"] != "/app/run-registry"
        ]
    _write_json(readiness_inputs.compose_path, compose)

    with pytest.raises(DeploymentReadinessError, match=message):
        readiness_inputs.validate()


def _valid_compose() -> dict[str, Any]:
    services: dict[str, Any] = {
        "superlink": {
            "command": [
                "--isolation=subprocess",
                "--database=/app/state/state.db",
                "--disable-runtime-dependency-installation",
                "--health-server-address=0.0.0.0:8080",
                "--ssl-ca-certfile=/run/secrets/flower-ca",
                "--ssl-certfile=/run/secrets/flower-server-cert",
                "--ssl-keyfile=/run/secrets/flower-server-key",
                "--enable-supernode-auth",
            ],
            "environment": {
                "TDAW_FLOWER_RUN_REGISTRY": "/app/run-registry",
                "TDAW_GIT_COMMIT": "0" * 40,
                "TDAW_GIT_DIRTY": "false",
            },
            "secrets": [
                {"source": "flower-ca", "target": "/run/secrets/flower-ca"},
                {
                    "source": "flower-server-cert",
                    "target": "/run/secrets/flower-server-cert",
                },
                {
                    "source": "flower-server-key",
                    "target": "/run/secrets/flower-server-key",
                },
            ],
            "volumes": [
                {"type": "volume", "source": "superlink-state", "target": "/app/state"},
                {"type": "bind", "source": "/host/runs", "target": "/app/artifacts"},
                {
                    "type": "bind",
                    "source": "/host/run-registry",
                    "target": "/app/run-registry",
                    "read_only": True,
                },
                {
                    "type": "bind",
                    "source": "/host/mnist",
                    "target": "/app/.data/mnist",
                    "read_only": True,
                },
            ],
        }
    }
    for index in range(5):
        service = f"supernode-{index:02d}"
        services[service] = {
            "command": [
                "--superlink=superlink:9092",
                f"--node-config=partition-id={index} num-partitions=5",
                "--isolation=subprocess",
                "--health-server-address=0.0.0.0:8080",
                "--root-certificates=/run/secrets/flower-ca",
                f"--auth-supernode-private-key=/run/secrets/{service}-key",
            ],
            "environment": {
                "TDAW_GIT_COMMIT": "0" * 40,
                "TDAW_GIT_DIRTY": "false",
            },
            "secrets": [
                {"source": "flower-ca", "target": "/run/secrets/flower-ca"},
                {"source": f"{service}-key", "target": f"/run/secrets/{service}-key"},
            ],
            "volumes": [
                {
                    "type": "bind",
                    "source": "/host/mnist",
                    "target": "/app/.data/mnist",
                    "read_only": True,
                }
            ],
        }
    return {"services": services}


def _write_json(path: Path, value: object) -> None:
    path.write_text(json.dumps(value), encoding="utf-8")
