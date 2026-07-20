"""Validate an authenticated Flower deployment before run submission."""

from __future__ import annotations

import argparse
import hashlib
import json
import re
from collections.abc import Sequence
from pathlib import Path
from typing import cast

from .deployment_compose_policy import (
    NUM_PARTITIONS,
    SERVER_SUPEREXEC_SERVICE,
    DeploymentReadinessError,
    validate_compose,
)

SCHEMA_VERSION = "1.0.0"
FLOWER_VERSION = "1.32.1"
TOPOLOGY_MANIFESTS = {
    "subprocess": "deploy/flower/topology.json",
    "process": "deploy/flower/topology.process.json",
}
MAX_U64 = 2**64 - 1


def validate_deployment_readiness(
    topology_path: Path,
    transport_map_path: Path,
    registration_response_dir: Path,
    public_key_dir: Path,
    online_nodes_path: Path,
    compose_path: Path,
) -> None:
    """Validate the manifest, provisioned identities, live nodes, and Compose policy."""
    topology = _load_object(topology_path)
    isolation, topology_nodes = _validate_topology(topology)

    transport_map = _load_object(transport_map_path)
    mapped_nodes = _validate_transport_map(
        transport_map, topology_nodes, TOPOLOGY_MANIFESTS[isolation]
    )

    _validate_public_keys(mapped_nodes, public_key_dir)
    _validate_registration_responses(mapped_nodes, registration_response_dir)
    _validate_online_nodes(mapped_nodes, _load_object(online_nodes_path))
    validate_compose(_load_object(compose_path), isolation)


def _validate_topology(value: dict[str, object]) -> tuple[str, set[tuple[str, int, str]]]:
    if value.get("schema_version") != SCHEMA_VERSION:
        raise DeploymentReadinessError("unsupported topology schema_version")
    if value.get("flower_version") != FLOWER_VERSION:
        raise DeploymentReadinessError("topology must pin Flower 1.32.1")
    if value.get("mode") != "flower-visible":
        raise DeploymentReadinessError("topology mode must be 'flower-visible'")
    isolation = value.get("isolation")
    if not isinstance(isolation, str) or isolation not in TOPOLOGY_MANIFESTS:
        raise DeploymentReadinessError("topology isolation must be 'subprocess' or 'process'")
    if value.get("num_partitions") != NUM_PARTITIONS:
        raise DeploymentReadinessError(f"topology must declare {NUM_PARTITIONS} partitions")

    nodes = _object_list(value.get("nodes"), "topology.nodes")
    actual = {_topology_tuple(node, f"topology.nodes[{index}]") for index, node in enumerate(nodes)}
    expected = {
        (f"client-{index:02d}", index, f"supernode-{index:02d}") for index in range(NUM_PARTITIONS)
    }
    if len(nodes) != NUM_PARTITIONS or actual != expected:
        raise DeploymentReadinessError(
            "topology nodes must be the canonical client/partition/Compose-service tuples"
        )

    if isolation == "subprocess":
        if "server_superexec_service" in value or any(
            "superexec_service" in node for node in nodes
        ):
            raise DeploymentReadinessError(
                "subprocess topology must not declare external SuperExec services"
            )
    else:
        if value.get("server_superexec_service") != SERVER_SUPEREXEC_SERVICE:
            raise DeploymentReadinessError(
                f"process topology server SuperExec must be {SERVER_SUPEREXEC_SERVICE!r}"
            )
        actual_superexecs = {
            _string(
                node.get("logical_client_id"),
                f"topology.nodes[{index}].logical_client_id",
            ): _string(
                node.get("superexec_service"),
                f"topology.nodes[{index}].superexec_service",
            )
            for index, node in enumerate(nodes)
        }
        expected_superexecs = {
            f"client-{index:02d}": f"superexec-clientapp-{index:02d}"
            for index in range(NUM_PARTITIONS)
        }
        if actual_superexecs != expected_superexecs:
            raise DeploymentReadinessError(
                "process topology must pair each client with its canonical SuperExec service"
            )
    return isolation, actual


def _validate_transport_map(
    value: dict[str, object],
    topology_nodes: set[tuple[str, int, str]],
    topology_manifest: str,
) -> list[dict[str, object]]:
    if value.get("schema_version") != SCHEMA_VERSION:
        raise DeploymentReadinessError("unsupported transport-map schema_version")
    if value.get("topology_manifest") != topology_manifest:
        raise DeploymentReadinessError(f"transport map must reference {topology_manifest!r}")
    if value.get("flower_version") != FLOWER_VERSION:
        raise DeploymentReadinessError("transport map must pin Flower 1.32.1")

    nodes = _object_list(value.get("nodes"), "transport_map.nodes")
    mapped_topology = {
        _transport_tuple(node, f"transport_map.nodes[{index}]") for index, node in enumerate(nodes)
    }
    if len(nodes) != NUM_PARTITIONS or mapped_topology != topology_nodes:
        raise DeploymentReadinessError(
            "transport map does not exactly join the checked-in topology"
        )

    node_ids = [
        _decimal_u64(node.get("observed_node_id"), f"transport_map.nodes[{index}].observed_node_id")
        for index, node in enumerate(nodes)
    ]
    if len(set(node_ids)) != NUM_PARTITIONS:
        raise DeploymentReadinessError("transport node IDs must be unique")

    key_hashes = [
        _sha256(
            node.get("auth_public_key_sha256"),
            f"transport_map.nodes[{index}].auth_public_key_sha256",
        )
        for index, node in enumerate(nodes)
    ]
    if len(set(key_hashes)) != NUM_PARTITIONS:
        raise DeploymentReadinessError("authentication public-key hashes must be unique")
    return nodes


def _validate_public_keys(nodes: list[dict[str, object]], public_key_dir: Path) -> None:
    if not public_key_dir.is_dir():
        raise DeploymentReadinessError(f"public-key directory does not exist: {public_key_dir}")
    for index, node in enumerate(nodes):
        service = _string(
            node.get("compose_service"), f"transport_map.nodes[{index}].compose_service"
        )
        expected_hash = _sha256(
            node.get("auth_public_key_sha256"),
            f"transport_map.nodes[{index}].auth_public_key_sha256",
        )
        public_key_path = public_key_dir / f"{service}.pub"
        if not public_key_path.is_file():
            raise DeploymentReadinessError(
                f"authentication public key does not exist: {public_key_path}"
            )
        actual_hash = hashlib.sha256(public_key_path.read_bytes()).hexdigest()
        if actual_hash != expected_hash:
            raise DeploymentReadinessError(f"authentication public-key hash mismatch for {service}")


def _validate_registration_responses(
    nodes: list[dict[str, object]], registration_response_dir: Path
) -> None:
    if not registration_response_dir.is_dir():
        raise DeploymentReadinessError(
            f"registration-response directory does not exist: {registration_response_dir}"
        )
    expected_files = {
        f"{_string(node.get('client_id'), 'transport-map client_id')}.json" for node in nodes
    }
    actual_files = {path.name for path in registration_response_dir.glob("*.json")}
    if actual_files != expected_files:
        raise DeploymentReadinessError(
            "registration-response files do not exactly match the topology clients"
        )

    for index, node in enumerate(nodes):
        client_id = _string(node.get("client_id"), f"transport_map.nodes[{index}].client_id")
        expected_node_id = _decimal_u64(
            node.get("observed_node_id"),
            f"transport_map.nodes[{index}].observed_node_id",
        )
        response = _load_object(registration_response_dir / f"{client_id}.json")
        if response.get("success") is not True:
            raise DeploymentReadinessError(
                f"registration response for {client_id} did not report success"
            )
        response_node_id = response.get("node-id")
        if isinstance(response_node_id, bool) or not isinstance(response_node_id, int):
            raise DeploymentReadinessError(
                f"registration response for {client_id} must contain a numeric node-id"
            )
        if response_node_id < 0 or response_node_id > MAX_U64:
            raise DeploymentReadinessError(
                f"registration response for {client_id} contains a node-id outside u64"
            )
        if str(response_node_id) != expected_node_id:
            raise DeploymentReadinessError(
                f"registration response node-id mismatch for {client_id}"
            )


def _validate_online_nodes(
    mapped_nodes: list[dict[str, object]], listing: dict[str, object]
) -> None:
    if listing.get("success") is not True:
        raise DeploymentReadinessError("Flower node listing did not report success")
    nodes = _object_list(listing.get("nodes"), "online_nodes.nodes")
    expected = {
        _decimal_u64(node.get("observed_node_id"), "transport-map observed_node_id")
        for node in mapped_nodes
    }
    reported: list[str] = []
    offline: list[str] = []
    for index, node in enumerate(nodes):
        node_id = _decimal_u64(node.get("node-id"), f"online_nodes.nodes[{index}].node-id")
        reported.append(node_id)
        if node.get("status") != "online":
            offline.append(node_id)

    if len(reported) != len(set(reported)) or set(reported) != expected:
        raise DeploymentReadinessError(
            f"online node set mismatch: expected={sorted(expected)}, reported={sorted(reported)}"
        )
    if offline:
        raise DeploymentReadinessError(f"expected Flower nodes are not online: {sorted(offline)}")


def _topology_tuple(node: dict[str, object], label: str) -> tuple[str, int, str]:
    return (
        _string(node.get("logical_client_id"), f"{label}.logical_client_id"),
        _integer(node.get("partition_id"), f"{label}.partition_id"),
        _string(node.get("compose_service"), f"{label}.compose_service"),
    )


def _transport_tuple(node: dict[str, object], label: str) -> tuple[str, int, str]:
    return (
        _string(node.get("client_id"), f"{label}.client_id"),
        _integer(node.get("partition_id"), f"{label}.partition_id"),
        _string(node.get("compose_service"), f"{label}.compose_service"),
    )


def _load_object(path: Path) -> dict[str, object]:
    try:
        value: object = json.loads(path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as error:
        raise DeploymentReadinessError(f"invalid JSON in {path}: {error.msg}") from error
    return _object(value, str(path))


def _object(value: object, label: str) -> dict[str, object]:
    if not isinstance(value, dict) or not all(isinstance(key, str) for key in value):
        raise DeploymentReadinessError(f"{label} must be a JSON object")
    return cast(dict[str, object], value)


def _object_list(value: object, label: str) -> list[dict[str, object]]:
    if not isinstance(value, list):
        raise DeploymentReadinessError(f"{label} must be a JSON array")
    return [_object(entry, f"{label}[{index}]") for index, entry in enumerate(value)]


def _string(value: object, label: str) -> str:
    if not isinstance(value, str) or not value:
        raise DeploymentReadinessError(f"{label} must be a non-empty string")
    return value


def _integer(value: object, label: str) -> int:
    if isinstance(value, bool) or not isinstance(value, int):
        raise DeploymentReadinessError(f"{label} must be an integer")
    return value


def _decimal_u64(value: object, label: str) -> str:
    if not isinstance(value, str) or re.fullmatch(r"(?:0|[1-9][0-9]*)", value) is None:
        raise DeploymentReadinessError(f"{label} must be a canonical decimal string")
    if int(value) > MAX_U64:
        raise DeploymentReadinessError(f"{label} is outside u64")
    return value


def _sha256(value: object, label: str) -> str:
    if not isinstance(value, str) or re.fullmatch(r"[0-9a-f]{64}", value) is None:
        raise DeploymentReadinessError(f"{label} must be a lowercase SHA-256 digest")
    return value


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Validate an authenticated Flower federation before submission."
    )
    parser.add_argument("--topology", type=Path, required=True)
    parser.add_argument("--transport-map", type=Path, required=True)
    parser.add_argument("--registration-responses", type=Path, required=True)
    parser.add_argument("--public-keys", type=Path, required=True)
    parser.add_argument("--online-nodes", type=Path, required=True)
    parser.add_argument("--compose", type=Path, required=True)
    return parser


def main(argv: Sequence[str] | None = None) -> int:
    """Run the deployment-readiness validator from the command line."""
    args = _parser().parse_args(argv)
    validate_deployment_readiness(
        topology_path=args.topology,
        transport_map_path=args.transport_map,
        registration_response_dir=args.registration_responses,
        public_key_dir=args.public_keys,
        online_nodes_path=args.online_nodes,
        compose_path=args.compose,
    )
    print(f"{NUM_PARTITIONS} authenticated manifest nodes are online and Compose policy is valid")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
