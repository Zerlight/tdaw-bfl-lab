from __future__ import annotations

import importlib.util
import json
from pathlib import Path
from typing import Any, cast

import pytest

LIBRARY_PATH = Path(__file__).parents[3] / "scripts/flower_deployment_evidence.py"
SPEC = importlib.util.spec_from_file_location("flower_deployment_evidence", LIBRARY_PATH)
assert SPEC is not None and SPEC.loader is not None
EVIDENCE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(EVIDENCE)

DeploymentEvidenceError = EVIDENCE.DeploymentEvidenceError
build_deployment_evidence = EVIDENCE.build_deployment_evidence


def _manifests(isolation: str) -> tuple[dict[str, object], dict[str, object]]:
    topology: dict[str, object] = {
        "schema_version": "1.0.0",
        "mode": "flower-visible",
        "flower_version": "1.32.1",
        "isolation": isolation,
        "num_partitions": 1,
        "nodes": [
            {
                "logical_client_id": "client-00",
                "partition_id": 0,
                "compose_service": "supernode-00",
            }
        ],
    }
    if isolation == "process":
        topology["server_superexec_service"] = "superexec-serverapp"
        nodes = cast(list[dict[str, object]], topology["nodes"])
        nodes[0]["superexec_service"] = "superexec-clientapp-00"
    suffix = ".process" if isolation == "process" else ""
    transport_map = {
        "schema_version": "1.0.0",
        "topology_manifest": f"deploy/flower/topology{suffix}.json",
        "flower_version": "1.32.1",
        "nodes": [
            {
                "client_id": "client-00",
                "partition_id": 0,
                "compose_service": "supernode-00",
                "observed_node_id": "9001",
                "auth_public_key_sha256": "a" * 64,
            }
        ],
    }
    return topology, transport_map


def _compose(isolation: str) -> dict[str, object]:
    environment = {
        "TDAW_GIT_COMMIT": "a" * 40,
        "TDAW_GIT_DIRTY": "true",
    }
    superlink_flags = [
        f"--isolation={isolation}",
        "--ssl-ca-certfile=/run/secrets/ca",
        "--ssl-certfile=/run/secrets/cert",
        "--ssl-keyfile=/run/secrets/key",
        "--enable-supernode-auth",
    ]
    supernode_flags = [
        f"--isolation={isolation}",
        "--root-certificates=/run/secrets/ca",
        "--auth-supernode-private-key=/run/secrets/node-key",
    ]
    services: dict[str, object] = {
        "superlink": {
            "image": "tdaw/flower-superlink:1.32.1",
            "command": superlink_flags,
            "environment": environment,
        },
        "supernode-00": {
            "image": "tdaw/flower-supernode:1.32.1",
            "command": supernode_flags,
            "environment": environment,
            "cpus": "0.5",
            "mem_limit": "536870912",
        },
    }
    if isolation == "process":
        appio_flags = [
            "--appio-ssl-ca-certfile=/run/secrets/ca",
            "--appio-ssl-certfile=/run/secrets/cert",
            "--appio-ssl-keyfile=/run/secrets/key",
            "--superexec-auth-secret-file=/run/secrets/hmac",
        ]
        superlink_flags.extend(appio_flags)
        supernode_flags.extend(appio_flags)
        superexec_flags = [
            "--root-certificates=/run/secrets/ca",
            "--superexec-auth-secret-file=/run/secrets/hmac",
        ]
        services["superexec-serverapp"] = {
            "image": "tdaw/flower-superexec-server:1.32.1",
            "command": superexec_flags,
            "environment": environment,
        }
        services["superexec-clientapp-00"] = {
            "image": "tdaw/flower-superexec-client:1.32.1",
            "command": superexec_flags,
            "environment": environment,
        }
    return {
        "name": "tdaw-flower-visible",
        "services": services,
        "secrets": {"key": {"file": "/Users/example/private.key"}},
    }


def _images(compose: dict[str, object]) -> list[dict[str, object]]:
    services = compose["services"]
    assert isinstance(services, dict)
    images: list[dict[str, object]] = []
    for index, (service_name, service) in enumerate(services.items()):
        assert isinstance(service, dict)
        repository, tag = service["image"].rsplit(":", 1)
        images.append(
            {
                "ID": f"sha256:{index + 1:064x}",
                "ContainerName": f"tdaw-flower-visible-{service_name}-1",
                "Repository": repository,
                "Tag": tag,
                "Platform": "linux/arm64",
                "Created": "not part of sanitized evidence",
            }
        )
    return images


def _inspections(images: list[dict[str, object]]) -> list[dict[str, object]]:
    return [
        {
            "Id": image["ID"],
            "Config": {
                "Labels": {
                    "org.opencontainers.image.revision": "a" * 40,
                    "org.tdaw.git-dirty": "true",
                    "unrelated": "/Users/example/not-recorded",
                }
            },
        }
        for image in images
    ]


@pytest.mark.parametrize(("isolation", "service_count"), [("subprocess", 2), ("process", 4)])
def test_build_evidence_is_deterministic_and_contains_no_compose_secrets(
    isolation: str, service_count: int
) -> None:
    topology, transport_map = _manifests(isolation)
    compose = _compose(isolation)
    topology_bytes = json.dumps(topology, sort_keys=True).encode()
    map_bytes = json.dumps(transport_map, sort_keys=True).encode()
    images = _images(compose)

    evidence = build_deployment_evidence(
        compose,
        images,
        _inspections(images),
        topology,
        transport_map,
        isolation_mode=isolation,
        measurements_ms={"image_build": 1200.0, "service_startup": 800.0, "readiness": 25.0},
        topology_bytes=topology_bytes,
        transport_map_bytes=map_bytes,
        transport_map_file_name="captured-map.json",
    )

    assert evidence["service_count"] == service_count
    assert evidence["node_count"] == 1
    assert evidence["transport_map"]["file_name"] == "captured-map.json"
    assert evidence["measurements_ms"] == {
        "image_build": 1200.0,
        "readiness": 25.0,
        "service_startup": 800.0,
    }
    assert evidence["image_provenance"] == {
        "revision_label": "a" * 40,
        "dirty_label": "true",
        "binding": "running_image_id_and_oci_labels",
    }
    assert evidence["authentication"] == {
        "fleet_tls": True,
        "supernode_public_key_auth": True,
        "appio_scope": "external_process" if isolation == "process" else "colocated_subprocess",
        "appio_tls": isolation == "process",
        "superexec_hmac_auth": isolation == "process",
    }
    services = {item["service"]: item for item in evidence["services"]}
    assert services["superlink"]["cpu_limit"] == {
        "value": None,
        "policy": "unbounded_host_default",
    }
    assert services["supernode-00"]["cpu_limit"] == {
        "value": "0.5",
        "policy": "compose_service_limit",
    }
    assert services["supernode-00"]["memory_limit"] == {
        "value": "536870912",
        "policy": "compose_service_limit",
    }
    encoded = json.dumps(evidence, sort_keys=True)
    assert "/Users/example" not in encoded
    assert "private.key" not in encoded
    assert "Created" not in encoded
    assert "command" not in encoded
    reversed_images = list(reversed(images))
    assert (
        build_deployment_evidence(
            compose,
            reversed_images,
            _inspections(reversed_images),
            topology,
            transport_map,
            isolation_mode=isolation,
            measurements_ms={"image_build": 1200.0, "service_startup": 800.0, "readiness": 25.0},
            topology_bytes=topology_bytes,
            transport_map_bytes=map_bytes,
            transport_map_file_name="captured-map.json",
        )
        == evidence
    )


def test_build_evidence_rejects_missing_authenticated_policy() -> None:
    topology, transport_map = _manifests("subprocess")
    compose = _compose("subprocess")
    services = cast(dict[str, dict[str, Any]], compose["services"])
    cast(list[str], services["superlink"]["command"]).remove("--enable-supernode-auth")
    images = _images(compose)

    with pytest.raises(DeploymentEvidenceError, match="enable-supernode-auth"):
        build_deployment_evidence(
            compose,
            images,
            _inspections(images),
            topology,
            transport_map,
            isolation_mode="subprocess",
            measurements_ms={"image_build": 1.0, "service_startup": 1.0, "readiness": 1.0},
            topology_bytes=b"topology",
            transport_map_bytes=b"map",
        )


def test_build_evidence_rejects_stale_image_inventory() -> None:
    topology, transport_map = _manifests("subprocess")
    compose = _compose("subprocess")
    images = _images(compose)
    inspections = _inspections(images)
    images.pop()

    with pytest.raises(DeploymentEvidenceError, match="inventory is incomplete"):
        build_deployment_evidence(
            compose,
            images,
            inspections,
            topology,
            transport_map,
            isolation_mode="subprocess",
            measurements_ms={"image_build": 1.0, "service_startup": 1.0, "readiness": 1.0},
            topology_bytes=b"topology",
            transport_map_bytes=b"map",
        )


def test_build_evidence_rejects_nonfinite_measurement() -> None:
    topology, transport_map = _manifests("subprocess")
    compose = _compose("subprocess")
    images = _images(compose)

    with pytest.raises(DeploymentEvidenceError, match="finite and nonnegative"):
        build_deployment_evidence(
            compose,
            images,
            _inspections(images),
            topology,
            transport_map,
            isolation_mode="subprocess",
            measurements_ms={"image_build": float("nan"), "service_startup": 1.0, "readiness": 1.0},
            topology_bytes=b"topology",
            transport_map_bytes=b"map",
        )
