from __future__ import annotations

import hashlib
import importlib
import json
import sys
from pathlib import Path
from types import ModuleType

import pytest

REPO_ROOT = Path(__file__).resolve().parents[3]


def _load_script_modules() -> tuple[ModuleType, ModuleType]:
    sys.path.insert(0, str(REPO_ROOT))
    try:
        identity_map = importlib.import_module("scripts.flower_identity_map")
        provisioning = importlib.import_module("scripts.flower_provisioning")
    finally:
        sys.path.pop(0)
    return identity_map, provisioning


IDENTITY_MAP, PROVISIONING = _load_script_modules()
NODE_NAMES = PROVISIONING.NODE_NAMES
NODE_COUNT = PROVISIONING.NODE_COUNT
PROCESS_TOPOLOGY_MANIFEST = IDENTITY_MAP.PROCESS_TOPOLOGY_MANIFEST
SUPEREXEC_SECRET_NAMES = PROVISIONING.SUPEREXEC_SECRET_NAMES
ProvisioningError = PROVISIONING.ProvisioningError
build_transport_map = IDENTITY_MAP.build_transport_map
credential_filenames = PROVISIONING.credential_filenames
ensure_outputs_available = PROVISIONING.ensure_outputs_available
ensure_identity_rotation_safe = PROVISIONING.ensure_identity_rotation_safe
materialize_transport_map = IDENTITY_MAP.materialize_transport_map
render_flower_config = PROVISIONING.render_flower_config


def _topology() -> dict[str, object]:
    return {
        "schema_version": "1.0.0",
        "mode": "flower-visible",
        "flower_version": "1.32.1",
        "isolation": "subprocess",
        "num_partitions": NODE_COUNT,
        "nodes": [
            {
                "logical_client_id": f"client-{index:02d}",
                "partition_id": index,
                "compose_service": f"supernode-{index:02d}",
            }
            for index in range(NODE_COUNT)
        ],
    }


def _registrations() -> dict[str, dict[str, object]]:
    return {
        f"client-{index:02d}": {"success": True, "node-id": 10_001 + index}
        for index in range(NODE_COUNT)
    }


def _public_keys() -> dict[str, bytes]:
    return {f"supernode-{index:02d}": f"public-key-{index}".encode() for index in range(NODE_COUNT)}


def test_build_transport_map_uses_decimal_ids_and_exact_public_key_bytes() -> None:
    public_keys = _public_keys()

    result = build_transport_map(_topology(), _registrations(), public_keys)

    assert result["topology_manifest"] == "deploy/flower/topology.json"
    assert result["nodes"] == [
        {
            "client_id": f"client-{index:02d}",
            "partition_id": index,
            "compose_service": f"supernode-{index:02d}",
            "observed_node_id": str(10_001 + index),
            "auth_public_key_sha256": hashlib.sha256(
                public_keys[f"supernode-{index:02d}"]
            ).hexdigest(),
        }
        for index in range(NODE_COUNT)
    ]


def test_build_transport_map_records_process_topology_manifest() -> None:
    topology = _topology()
    topology["isolation"] = "process"
    topology["server_superexec_service"] = "superexec-serverapp"

    result = build_transport_map(
        topology,
        _registrations(),
        _public_keys(),
        topology_manifest=PROCESS_TOPOLOGY_MANIFEST,
    )

    assert result["topology_manifest"] == "deploy/flower/topology.process.json"


def test_build_transport_map_rejects_manifest_isolation_mismatch() -> None:
    with pytest.raises(ProvisioningError, match="isolation must be 'process'"):
        build_transport_map(
            _topology(),
            _registrations(),
            _public_keys(),
            topology_manifest=PROCESS_TOPOLOGY_MANIFEST,
        )


@pytest.mark.parametrize(
    ("manifest", "isolation", "output_name"),
    [
        ("deploy/flower/topology.json", "subprocess", "transport-node-map.json"),
        (
            "deploy/flower/topology.process.json",
            "process",
            "transport-node-map.process.json",
        ),
    ],
)
def test_materialize_map_derives_profile_specific_output(
    tmp_path: Path, manifest: str, isolation: str, output_name: str
) -> None:
    topology = _topology()
    topology["isolation"] = isolation
    topology_path = tmp_path / manifest
    topology_path.parent.mkdir(parents=True)
    topology_path.write_text(json.dumps(topology), encoding="utf-8")
    registrations = tmp_path / "registrations"
    public_keys = tmp_path / "keys"
    registrations.mkdir()
    public_keys.mkdir()
    for client_id, response in _registrations().items():
        (registrations / f"{client_id}.json").write_text(json.dumps(response), encoding="utf-8")
    for service, public_key in _public_keys().items():
        (public_keys / f"{service}.pub").write_bytes(public_key)

    result = materialize_transport_map(
        tmp_path,
        topology_path=Path(manifest),
        registration_dir=registrations,
        public_key_dir=public_keys,
        output_path=None,
        force=False,
    )

    output = tmp_path / ".data/flower" / output_name
    assert result["transport_map_path"] == str(output)
    assert json.loads(output.read_text(encoding="utf-8"))["topology_manifest"] == manifest
    commands = "\n".join(result["next_commands"])
    assert ("compose.process.yaml" in commands) is (isolation == "process")


@pytest.mark.parametrize(
    ("mutation", "message"),
    [
        ("failed", "did not report success"),
        ("boolean-id", "integer node-id"),
        ("duplicate-id", "duplicate node IDs"),
        ("duplicate-key", "public keys are not unique"),
    ],
)
def test_build_transport_map_rejects_invalid_identity_material(mutation: str, message: str) -> None:
    registrations = _registrations()
    public_keys = _public_keys()
    if mutation == "failed":
        registrations["client-00"]["success"] = False
    elif mutation == "boolean-id":
        registrations["client-00"]["node-id"] = True
    elif mutation == "duplicate-id":
        registrations["client-01"]["node-id"] = registrations["client-00"]["node-id"]
    else:
        public_keys["supernode-01"] = public_keys["supernode-00"]

    with pytest.raises(ProvisioningError, match=message):
        build_transport_map(_topology(), registrations, public_keys)


def test_existing_output_requires_explicit_force(tmp_path: Path) -> None:
    existing = tmp_path / "server.key"
    existing.write_text("keep", encoding="utf-8")

    with pytest.raises(ProvisioningError, match="--force"):
        ensure_outputs_available([existing], force=False)

    ensure_outputs_available([existing], force=True)
    assert existing.read_text(encoding="utf-8") == "keep"


def test_credential_rotation_requires_coordinated_identity_reset(tmp_path: Path) -> None:
    with pytest.raises(ProvisioningError, match="SuperNode identities"):
        ensure_identity_rotation_safe(tmp_path, force=True, identity_state_reset=False)

    registrations = tmp_path / ".data/flower/registrations"
    registrations.mkdir(parents=True)
    (registrations / "client-00.json").write_text("{}", encoding="utf-8")
    with pytest.raises(ProvisioningError, match=r"client-00\.json"):
        ensure_identity_rotation_safe(tmp_path, force=True, identity_state_reset=True)

    (registrations / "client-00.json").unlink()
    ensure_identity_rotation_safe(tmp_path, force=True, identity_state_reset=True)


def test_identity_reset_confirmation_is_rejected_without_force(tmp_path: Path) -> None:
    with pytest.raises(ProvisioningError, match="only together with --force"):
        ensure_identity_rotation_safe(tmp_path, force=False, identity_state_reset=True)


def test_local_config_uses_isolated_tls_connection(tmp_path: Path) -> None:
    ca_certificate = tmp_path / "ca.crt"

    config = render_flower_config(ca_certificate)

    assert 'default = "tdaw-local"' in config
    assert 'address = "127.0.0.1:9093"' in config
    assert f'root-certificates = "{ca_certificate}"' in config
    assert "insecure" not in config


def test_credential_inventory_covers_process_profile_boundaries() -> None:
    filenames = set(credential_filenames())

    assert len(NODE_NAMES) == 10
    assert len(SUPEREXEC_SECRET_NAMES) == 11
    assert set(SUPEREXEC_SECRET_NAMES) <= filenames
    for node in NODE_NAMES:
        assert {
            node,
            f"{node}.pub",
            f"{node}-appio.pem",
            f"{node}-appio.key",
        } <= filenames
