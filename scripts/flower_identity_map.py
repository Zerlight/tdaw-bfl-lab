"""Topology validation and authenticated Flower transport-map materialization."""

from __future__ import annotations

import hashlib
import json
import shlex
from collections.abc import Mapping
from pathlib import Path
from typing import Any

if __package__:
    from . import flower_provisioning as _provisioning
else:
    import flower_provisioning as _script_provisioning

    _provisioning = _script_provisioning

SCHEMA_VERSION = _provisioning.SCHEMA_VERSION
FLOWER_VERSION = _provisioning.FLOWER_VERSION
TOPOLOGY_MANIFEST = _provisioning.TOPOLOGY_MANIFEST
PROCESS_TOPOLOGY_MANIFEST = _provisioning.PROCESS_TOPOLOGY_MANIFEST
NODE_COUNT = _provisioning.NODE_COUNT
NODE_NAMES = _provisioning.NODE_NAMES
ProvisioningError = _provisioning.ProvisioningError

MAX_U64 = 2**64 - 1
DEFAULT_TRANSPORT_MAPS = {
    TOPOLOGY_MANIFEST: ".data/flower/transport-node-map.json",
    PROCESS_TOPOLOGY_MANIFEST: ".data/flower/transport-node-map.process.json",
}
TOPOLOGY_ISOLATIONS = {
    TOPOLOGY_MANIFEST: "subprocess",
    PROCESS_TOPOLOGY_MANIFEST: "process",
}


def build_transport_map(
    topology: Mapping[str, object],
    registrations: Mapping[str, Mapping[str, object]],
    public_keys: Mapping[str, bytes],
    *,
    topology_manifest: str = TOPOLOGY_MANIFEST,
) -> dict[str, object]:
    """Join the checked-in topology with registrations and exact public-key hashes."""
    if topology_manifest not in TOPOLOGY_ISOLATIONS:
        raise ProvisioningError(f"unsupported topology manifest: {topology_manifest}")
    nodes = _validate_topology(topology, topology_manifest=topology_manifest)
    expected_clients = {client_id for client_id, _, _ in nodes}
    if set(registrations) != expected_clients:
        raise ProvisioningError(
            "registration responses must exactly match topology clients: "
            f"expected={sorted(expected_clients)}, actual={sorted(registrations)}"
        )

    expected_services = {service for _, _, service in nodes}
    if set(public_keys) != expected_services:
        raise ProvisioningError(
            "public keys must exactly match topology services: "
            f"expected={sorted(expected_services)}, actual={sorted(public_keys)}"
        )

    mapped_nodes: list[dict[str, object]] = []
    node_ids: list[int] = []
    key_hashes: list[str] = []
    for client_id, partition_id, service in nodes:
        response = registrations[client_id]
        if response.get("success") is not True:
            raise ProvisioningError(
                f"registration response for {client_id} did not report success"
            )
        node_id = response.get("node-id")
        if isinstance(node_id, bool) or not isinstance(node_id, int):
            raise ProvisioningError(
                f"registration response for {client_id} must contain an integer node-id"
            )
        if node_id < 0 or node_id > MAX_U64:
            raise ProvisioningError(
                f"registration response for {client_id} contains a node-id outside u64"
            )

        public_key = public_keys[service]
        if not public_key:
            raise ProvisioningError(f"authentication public key is empty for {service}")
        key_hash = hashlib.sha256(public_key).hexdigest()
        node_ids.append(node_id)
        key_hashes.append(key_hash)
        mapped_nodes.append(
            {
                "client_id": client_id,
                "partition_id": partition_id,
                "compose_service": service,
                "observed_node_id": str(node_id),
                "auth_public_key_sha256": key_hash,
            }
        )

    if len(set(node_ids)) != NODE_COUNT:
        raise ProvisioningError("registration responses contain duplicate node IDs")
    if len(set(key_hashes)) != NODE_COUNT:
        raise ProvisioningError("authentication public keys are not unique")

    return {
        "schema_version": SCHEMA_VERSION,
        "topology_manifest": topology_manifest,
        "flower_version": FLOWER_VERSION,
        "nodes": mapped_nodes,
    }


def materialize_transport_map(
    repo_root: Path,
    *,
    topology_path: Path | None,
    registration_dir: Path | None,
    public_key_dir: Path | None,
    output_path: Path | None,
    force: bool,
) -> dict[str, object]:
    """Materialize the ignored authenticated transport map."""
    repo_root = repo_root.resolve()
    topology_path = topology_path or Path(TOPOLOGY_MANIFEST)
    if not topology_path.is_absolute():
        topology_path = repo_root / topology_path
    topology_path = topology_path.resolve()
    try:
        topology_manifest = topology_path.relative_to(repo_root).as_posix()
    except ValueError as error:
        raise ProvisioningError("topology must be inside the repository") from error
    if topology_manifest not in DEFAULT_TRANSPORT_MAPS:
        raise ProvisioningError(
            f"unsupported topology manifest: {topology_manifest}; "
            f"expected one of {sorted(DEFAULT_TRANSPORT_MAPS)}"
        )
    registration_dir = (
        registration_dir or repo_root / ".data/flower/registrations"
    ).resolve()
    public_key_dir = (public_key_dir or repo_root / "deploy/flower/secrets").resolve()
    output_path = (
        output_path or repo_root / DEFAULT_TRANSPORT_MAPS[topology_manifest]
    ).resolve()
    _provisioning.ensure_outputs_available([output_path], force=force)

    topology = _load_object(topology_path)
    nodes = _validate_topology(topology, topology_manifest=topology_manifest)
    expected_registration_files = {f"{client_id}.json" for client_id, _, _ in nodes}
    if not registration_dir.is_dir():
        raise ProvisioningError(
            f"registration directory does not exist: {registration_dir}"
        )
    actual_registration_files = {path.name for path in registration_dir.glob("*.json")}
    if actual_registration_files != expected_registration_files:
        raise ProvisioningError(
            "registration files must exactly match topology clients: "
            f"expected={sorted(expected_registration_files)}, "
            f"actual={sorted(actual_registration_files)}"
        )

    registrations = {
        client_id: _load_object(registration_dir / f"{client_id}.json")
        for client_id, _, _ in nodes
    }
    public_keys: dict[str, bytes] = {}
    for _, _, service in nodes:
        public_key_path = public_key_dir / f"{service}.pub"
        if not public_key_path.is_file():
            raise ProvisioningError(
                f"authentication public key does not exist: {public_key_path}"
            )
        public_keys[service] = public_key_path.read_bytes()

    transport_map = build_transport_map(
        topology,
        registrations,
        public_keys,
        topology_manifest=topology_manifest,
    )
    _provisioning._write_text_atomic(
        output_path,
        json.dumps(transport_map, indent=2, sort_keys=False) + "\n",
        force=force,
    )
    flwr_home = repo_root / ".data/flower/flwr-home"
    return {
        "schema_version": SCHEMA_VERSION,
        "transport_map_path": str(output_path),
        "transport_map_sha256": _provisioning._file_sha256(output_path),
        "topology_manifest": topology_manifest,
        "flwr_home": str(flwr_home),
        "next_commands": _readiness_commands(
            repo_root,
            flwr_home,
            topology_manifest=topology_manifest,
            transport_map_path=output_path,
        ),
    }


def _validate_topology(
    topology: Mapping[str, object], *, topology_manifest: str
) -> list[tuple[str, int, str]]:
    if topology.get("schema_version") != SCHEMA_VERSION:
        raise ProvisioningError("unsupported topology schema_version")
    if topology.get("flower_version") != FLOWER_VERSION:
        raise ProvisioningError(f"topology must pin Flower {FLOWER_VERSION}")
    if topology.get("mode") != "flower-visible":
        raise ProvisioningError("topology mode must be 'flower-visible'")
    if topology.get("isolation") != TOPOLOGY_ISOLATIONS[topology_manifest]:
        raise ProvisioningError(
            f"topology isolation must be {TOPOLOGY_ISOLATIONS[topology_manifest]!r} "
            f"for {topology_manifest}"
        )
    if topology.get("num_partitions") != NODE_COUNT:
        raise ProvisioningError(f"topology must declare {NODE_COUNT} partitions")
    raw_nodes = topology.get("nodes")
    if not isinstance(raw_nodes, list) or len(raw_nodes) != NODE_COUNT:
        raise ProvisioningError(f"topology must contain {NODE_COUNT} nodes")

    nodes: list[tuple[str, int, str]] = []
    for index, raw_node in enumerate(raw_nodes):
        if not isinstance(raw_node, dict):
            raise ProvisioningError(f"topology.nodes[{index}] must be an object")
        expected = (f"client-{index:02d}", index, f"supernode-{index:02d}")
        actual = (
            raw_node.get("logical_client_id"),
            raw_node.get("partition_id"),
            raw_node.get("compose_service"),
        )
        if actual != expected:
            raise ProvisioningError(
                f"topology.nodes[{index}] must be the canonical client/partition/service tuple"
            )
        nodes.append(expected)
    return nodes


def _load_object(path: Path) -> dict[str, object]:
    try:
        value: Any = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise ProvisioningError(
            f"failed to load JSON object from {path}: {error}"
        ) from error
    if not isinstance(value, dict):
        raise ProvisioningError(f"JSON value must be an object: {path}")
    return value


def _readiness_commands(
    repo_root: Path,
    flwr_home: Path,
    *,
    topology_manifest: str,
    transport_map_path: Path,
) -> list[str]:
    quote = shlex.quote
    data = repo_root / ".data/flower"
    project = repo_root / "apps/federation"
    compose_files = (
        f"-f {quote(str(repo_root / 'deploy/flower/compose.yaml'))} "
        f"-f {quote(str(repo_root / 'deploy/flower/compose.auth.yaml'))}"
    )
    if topology_manifest == PROCESS_TOPOLOGY_MANIFEST:
        compose_files += (
            f" -f {quote(str(repo_root / 'deploy/flower/compose.process.yaml'))}"
        )
    compose_output = data / (
        "compose.process.resolved.json"
        if topology_manifest == PROCESS_TOPOLOGY_MANIFEST
        else "compose.auth.resolved.json"
    )
    return [
        f"cd {quote(str(repo_root))}",
        f"export FLWR_HOME={quote(str(flwr_home))}",
        f"docker compose {compose_files} up --build --detach --wait --wait-timeout 300",
        f"uv run --project {quote(str(project))} --locked flwr supernode list "
        f"tdaw-local --format json > {quote(str(data / 'online-nodes.json'))}",
        f"docker compose {compose_files} config --format json > {quote(str(compose_output))}",
        f"uv run --project {quote(str(project))} --locked python -m "
        "tdaw_fl.flower.deployment_readiness "
        f"--topology {quote(str(repo_root / topology_manifest))} "
        f"--transport-map {quote(str(transport_map_path))} "
        f"--registration-responses {quote(str(data / 'registrations'))} "
        f"--public-keys {quote(str(repo_root / 'deploy/flower/secrets'))} "
        f"--online-nodes {quote(str(data / 'online-nodes.json'))} "
        f"--compose {quote(str(compose_output))}",
    ]
