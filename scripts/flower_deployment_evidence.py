"""Pure validation and sanitization for Flower deployment evidence."""

from __future__ import annotations

import hashlib
import json
import math
import re
from collections.abc import Mapping, Sequence
from pathlib import Path

SCHEMA_VERSION = "1.0.0"
FLOWER_VERSION = "1.32.1"
PROFILE_PATHS = {
    "subprocess": (
        "deploy/flower/topology.json",
        ".data/flower/transport-node-map.json",
        ".data/flower/deployment-evidence.subprocess.json",
    ),
    "process": (
        "deploy/flower/topology.process.json",
        ".data/flower/transport-node-map.process.json",
        ".data/flower/deployment-evidence.process.json",
    ),
}
SHA256_RE = re.compile(r"sha256:[0-9a-f]{64}")
RESOURCE_RE = re.compile(r"[0-9]+(?:\.[0-9]+)?")


class DeploymentEvidenceError(ValueError):
    """Raised when live deployment inputs cannot produce trusted evidence."""


def build_deployment_evidence(
    compose: Mapping[str, object],
    image_inventory: Sequence[Mapping[str, object]],
    image_inspections: Sequence[Mapping[str, object]],
    topology: Mapping[str, object],
    transport_map: Mapping[str, object],
    *,
    isolation_mode: str,
    measurements_ms: Mapping[str, float],
    topology_bytes: bytes,
    transport_map_bytes: bytes,
    transport_map_file_name: str | None = None,
) -> dict[str, object]:
    """Validate and sanitize resolved Compose and image inventory data."""
    if isolation_mode not in PROFILE_PATHS:
        raise DeploymentEvidenceError(f"unsupported isolation mode: {isolation_mode!r}")
    topology_manifest, transport_map_name, _ = PROFILE_PATHS[isolation_mode]
    selected_map_name = transport_map_file_name or Path(transport_map_name).name
    if not selected_map_name or Path(selected_map_name).name != selected_map_name:
        raise DeploymentEvidenceError("transport map file name must be a basename")
    node_services, server_superexec, client_superexecs = _validate_manifests(
        topology,
        transport_map,
        isolation_mode=isolation_mode,
        topology_manifest=topology_manifest,
    )
    services = _object_mapping(compose.get("services"), "compose.services")
    expected_services = {"superlink", *node_services}
    if isolation_mode == "process":
        assert server_superexec is not None
        expected_services.add(server_superexec)
        expected_services.update(client_superexecs)
    if set(services) != expected_services:
        raise DeploymentEvidenceError(
            "resolved Compose services do not match topology: "
            f"expected={sorted(expected_services)}, actual={sorted(services)}"
        )

    project = _nonempty_string(compose.get("name"), "compose.name")
    inventory = _inventory_by_service(image_inventory, project, expected_services)
    revision_label, dirty_label = _validate_image_provenance(
        services, inventory, _image_labels(image_inspections)
    )
    _validate_authentication(
        services,
        node_services=node_services,
        server_superexec=server_superexec,
        client_superexecs=client_superexecs,
        isolation_mode=isolation_mode,
    )

    sanitized_services: list[dict[str, object]] = []
    for service_name in sorted(expected_services):
        service = _object_mapping(
            services[service_name], f"compose.services.{service_name}"
        )
        image_reference = _nonempty_string(
            service.get("image"), f"compose.services.{service_name}.image"
        )
        image = inventory[service_name]
        inventory_reference = f"{image['Repository']}:{image['Tag']}"
        if inventory_reference != image_reference:
            raise DeploymentEvidenceError(
                f"{service_name} running image {inventory_reference!r} does not match "
                f"resolved Compose image {image_reference!r}"
            )
        image_id = _nonempty_string(image.get("ID"), f"images[{service_name}].ID")
        if SHA256_RE.fullmatch(image_id) is None:
            raise DeploymentEvidenceError(
                f"{service_name} image ID must be a full sha256 digest"
            )
        platform = _nonempty_string(
            image.get("Platform"), f"images[{service_name}].Platform"
        )
        if "/" not in platform or any(character.isspace() for character in platform):
            raise DeploymentEvidenceError(f"{service_name} image platform is invalid")
        sanitized_services.append(
            {
                "service": service_name,
                "role": _service_role(
                    service_name,
                    node_services=node_services,
                    server_superexec=server_superexec,
                    client_superexecs=client_superexecs,
                ),
                "image_reference": image_reference,
                "image_id": image_id,
                "platform": platform,
                "cpu_limit": _resource_limit(service, "cpus", "cpus"),
                "memory_limit": _resource_limit(service, "mem_limit", "memory"),
            }
        )

    authentication = {
        "fleet_tls": True,
        "supernode_public_key_auth": True,
        "appio_scope": (
            "external_process"
            if isolation_mode == "process"
            else "colocated_subprocess"
        ),
        "appio_tls": isolation_mode == "process",
        "superexec_hmac_auth": isolation_mode == "process",
    }
    policy = {
        "compose_project": project,
        "flower_version": FLOWER_VERSION,
        "isolation_mode": isolation_mode,
        "topology_manifest": topology_manifest,
        "authentication": authentication,
        "services": [
            {
                key: service[key]
                for key in (
                    "service",
                    "role",
                    "image_reference",
                    "cpu_limit",
                    "memory_limit",
                )
            }
            for service in sanitized_services
        ],
    }
    return {
        "schema_version": SCHEMA_VERSION,
        "flower_version": FLOWER_VERSION,
        "isolation_mode": isolation_mode,
        "compose_project": project,
        "topology": {
            "manifest": topology_manifest,
            "sha256": hashlib.sha256(topology_bytes).hexdigest(),
        },
        "transport_map": {
            "file_name": selected_map_name,
            "sha256": hashlib.sha256(transport_map_bytes).hexdigest(),
        },
        "resolved_policy_sha256": _hash_json(policy),
        "image_provenance": {
            "revision_label": revision_label,
            "dirty_label": dirty_label,
            "binding": "running_image_id_and_oci_labels",
        },
        "measurements_ms": _measurements(measurements_ms),
        "authentication": authentication,
        "node_count": len(node_services),
        "service_count": len(sanitized_services),
        "services": sanitized_services,
    }


def _validate_manifests(
    topology: Mapping[str, object],
    transport_map: Mapping[str, object],
    *,
    isolation_mode: str,
    topology_manifest: str,
) -> tuple[list[str], str | None, list[str]]:
    for label, value in (("topology", topology), ("transport map", transport_map)):
        if value.get("schema_version") != SCHEMA_VERSION:
            raise DeploymentEvidenceError(f"unsupported {label} schema_version")
        if value.get("flower_version") != FLOWER_VERSION:
            raise DeploymentEvidenceError(
                f"{label} Flower version must be {FLOWER_VERSION}"
            )
    if topology.get("isolation") != isolation_mode:
        raise DeploymentEvidenceError(
            "topology isolation does not match capture profile"
        )
    if transport_map.get("topology_manifest") != topology_manifest:
        raise DeploymentEvidenceError(
            "transport map topology_manifest does not match profile"
        )

    nodes = topology.get("nodes")
    map_nodes = transport_map.get("nodes")
    count = topology.get("num_partitions")
    if (
        isinstance(count, bool)
        or not isinstance(count, int)
        or count <= 0
        or not isinstance(nodes, list)
        or len(nodes) != count
        or not isinstance(map_nodes, list)
        or len(map_nodes) != count
    ):
        raise DeploymentEvidenceError(
            "topology and transport map node counts are inconsistent"
        )
    node_services: list[str] = []
    client_superexecs: list[str] = []
    for index, node in enumerate(nodes):
        if not isinstance(node, dict):
            raise DeploymentEvidenceError(f"topology.nodes[{index}] must be an object")
        node_services.append(
            _nonempty_string(
                node.get("compose_service"), f"topology.nodes[{index}].compose_service"
            )
        )
        if isolation_mode == "process":
            client_superexecs.append(
                _nonempty_string(
                    node.get("superexec_service"),
                    f"topology.nodes[{index}].superexec_service",
                )
            )
    if len(set(node_services)) != count or len(set(client_superexecs)) != len(
        client_superexecs
    ):
        raise DeploymentEvidenceError("topology service names must be unique")
    map_services = {
        node.get("compose_service") for node in map_nodes if isinstance(node, dict)
    }
    if map_services != set(node_services):
        raise DeploymentEvidenceError("transport map services do not match topology")
    server_superexec = None
    if isolation_mode == "process":
        server_superexec = _nonempty_string(
            topology.get("server_superexec_service"),
            "topology.server_superexec_service",
        )
    return node_services, server_superexec, client_superexecs


def _validate_authentication(
    services: Mapping[str, object],
    *,
    node_services: Sequence[str],
    server_superexec: str | None,
    client_superexecs: Sequence[str],
    isolation_mode: str,
) -> None:
    superlink = _command(services, "superlink")
    _require_flags(
        superlink,
        "superlink",
        "--ssl-ca-certfile=",
        "--ssl-certfile=",
        "--ssl-keyfile=",
        "--enable-supernode-auth",
        f"--isolation={isolation_mode}",
    )
    for service_name in node_services:
        _require_flags(
            _command(services, service_name),
            service_name,
            "--root-certificates=",
            "--auth-supernode-private-key=",
            f"--isolation={isolation_mode}",
        )
    if isolation_mode == "subprocess":
        return

    assert server_superexec is not None
    _require_flags(
        superlink,
        "superlink",
        "--appio-ssl-ca-certfile=",
        "--appio-ssl-certfile=",
        "--appio-ssl-keyfile=",
        "--superexec-auth-secret-file=",
    )
    for service_name in node_services:
        _require_flags(
            _command(services, service_name),
            service_name,
            "--appio-ssl-ca-certfile=",
            "--appio-ssl-certfile=",
            "--appio-ssl-keyfile=",
            "--superexec-auth-secret-file=",
        )
    for service_name in [server_superexec, *client_superexecs]:
        _require_flags(
            _command(services, service_name),
            service_name,
            "--root-certificates=",
            "--superexec-auth-secret-file=",
        )


def _inventory_by_service(
    inventory: Sequence[Mapping[str, object]], project: str, services: set[str]
) -> dict[str, Mapping[str, object]]:
    result: dict[str, Mapping[str, object]] = {}
    prefix = f"{project}-"
    for image in inventory:
        container = _nonempty_string(image.get("ContainerName"), "images.ContainerName")
        if not container.startswith(prefix) or not container.endswith("-1"):
            raise DeploymentEvidenceError(
                f"unexpected Compose container name: {container!r}"
            )
        service = container[len(prefix) : -2]
        if service not in services or service in result:
            raise DeploymentEvidenceError(
                f"unexpected or duplicate image service: {service!r}"
            )
        result[service] = image
    if set(result) != services:
        raise DeploymentEvidenceError(
            f"running image inventory is incomplete; missing={sorted(services - set(result))}"
        )
    return result


def _image_labels(
    inspections: Sequence[Mapping[str, object]],
) -> dict[str, Mapping[str, object]]:
    labels_by_image: dict[str, Mapping[str, object]] = {}
    for index, inspection in enumerate(inspections):
        image_id = _nonempty_string(inspection.get("Id"), f"inspect[{index}].Id")
        config = _object_mapping(inspection.get("Config"), f"inspect[{index}].Config")
        labels = _object_mapping(
            config.get("Labels"), f"inspect[{index}].Config.Labels"
        )
        if image_id in labels_by_image:
            raise DeploymentEvidenceError(f"duplicate inspected image ID: {image_id}")
        labels_by_image[image_id] = labels
    return labels_by_image


def _validate_image_provenance(
    services: Mapping[str, object],
    inventory: Mapping[str, Mapping[str, object]],
    labels_by_image: Mapping[str, Mapping[str, object]],
) -> tuple[str, str]:
    revisions: set[str] = set()
    dirty_values: set[str] = set()
    for service_name, image in inventory.items():
        image_id = _nonempty_string(image.get("ID"), f"images[{service_name}].ID")
        labels = labels_by_image.get(image_id)
        if labels is None:
            raise DeploymentEvidenceError(
                f"image inspection missing for {service_name}"
            )
        revision = _nonempty_string(
            labels.get("org.opencontainers.image.revision"),
            f"images[{service_name}].revision label",
        )
        dirty = _nonempty_string(
            labels.get("org.tdaw.git-dirty"), f"images[{service_name}].dirty label"
        )
        if re.fullmatch(r"[0-9a-f]{40}", revision) is None or dirty not in {
            "true",
            "false",
        }:
            raise DeploymentEvidenceError(
                f"{service_name} image provenance labels are invalid"
            )
        service = _object_mapping(
            services[service_name], f"compose.services.{service_name}"
        )
        environment = _object_mapping(
            service.get("environment"), f"compose.services.{service_name}.environment"
        )
        if (
            environment.get("TDAW_GIT_COMMIT") != revision
            or environment.get("TDAW_GIT_DIRTY") != dirty
        ):
            raise DeploymentEvidenceError(
                f"{service_name} resolved environment does not match running image labels"
            )
        revisions.add(revision)
        dirty_values.add(dirty)
    if len(revisions) != 1 or len(dirty_values) != 1:
        raise DeploymentEvidenceError(
            "running Flower images do not share one Git provenance"
        )
    return revisions.pop(), dirty_values.pop()


def _measurements(values: Mapping[str, float]) -> dict[str, float]:
    expected = {"image_build", "service_startup", "readiness"}
    if set(values) != expected:
        raise DeploymentEvidenceError(
            f"measurements_ms must contain exactly {sorted(expected)}"
        )
    normalized: dict[str, float] = {}
    for name in sorted(expected):
        value = values[name]
        if isinstance(value, bool) or not isinstance(value, (int, float)):
            raise DeploymentEvidenceError(f"measurements_ms.{name} must be numeric")
        numeric = float(value)
        if not math.isfinite(numeric) or numeric < 0:
            raise DeploymentEvidenceError(
                f"measurements_ms.{name} must be finite and nonnegative"
            )
        normalized[name] = numeric
    return normalized


def _service_role(
    service: str,
    *,
    node_services: Sequence[str],
    server_superexec: str | None,
    client_superexecs: Sequence[str],
) -> str:
    if service == "superlink":
        return "superlink"
    if service in node_services:
        return "supernode"
    if service == server_superexec:
        return "server_superexec"
    if service in client_superexecs:
        return "client_superexec"
    raise DeploymentEvidenceError(f"service has no topology role: {service}")


def _resource_limit(
    service: Mapping[str, object], service_key: str, deploy_key: str
) -> dict[str, object]:
    value = service.get(service_key)
    deploy = service.get("deploy")
    if value is None and isinstance(deploy, dict):
        resources = deploy.get("resources")
        if isinstance(resources, dict):
            limits = resources.get("limits")
            if isinstance(limits, dict):
                value = limits.get(deploy_key)
    if value is None:
        return {"value": None, "policy": "unbounded_host_default"}
    if isinstance(value, bool) or not isinstance(value, (int, float, str)):
        raise DeploymentEvidenceError(f"invalid resolved {service_key} limit")
    normalized = str(value)
    if RESOURCE_RE.fullmatch(normalized) is None:
        raise DeploymentEvidenceError(f"resolved {service_key} limit must be numeric")
    return {"value": normalized, "policy": "compose_service_limit"}


def _command(services: Mapping[str, object], service_name: str) -> list[str]:
    service = _object_mapping(
        services[service_name], f"compose.services.{service_name}"
    )
    command = service.get("command")
    if not isinstance(command, list) or any(
        not isinstance(item, str) for item in command
    ):
        raise DeploymentEvidenceError(f"{service_name} command must be a string array")
    if "--insecure" in command:
        raise DeploymentEvidenceError(f"{service_name} must not use --insecure")
    return command


def _require_flags(command: Sequence[str], service: str, *flags: str) -> None:
    missing = [
        flag
        for flag in flags
        if not any(
            item == flag or (flag.endswith("=") and item.startswith(flag))
            for item in command
        )
    ]
    if missing:
        raise DeploymentEvidenceError(
            f"{service} is missing required policy flags: {missing}"
        )


def _object_mapping(value: object, label: str) -> Mapping[str, object]:
    if not isinstance(value, dict) or any(not isinstance(key, str) for key in value):
        raise DeploymentEvidenceError(f"{label} must be an object")
    return value


def _nonempty_string(value: object, label: str) -> str:
    if not isinstance(value, str) or not value:
        raise DeploymentEvidenceError(f"{label} must be a non-empty string")
    return value


def _hash_json(value: object) -> str:
    encoded = json.dumps(value, sort_keys=True, separators=(",", ":")).encode()
    return hashlib.sha256(encoded).hexdigest()
