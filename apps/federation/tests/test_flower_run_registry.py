from __future__ import annotations

import json
from pathlib import Path

import pytest

from tdaw_fl.flower.run_registry import (
    PROJECT_RUN_ID_KEY,
    RUN_REGISTRY_ENV,
    load_run_registration,
)

RUN_ID = "0d0cf0a0-e0d1-4f8b-98cf-573d288d97df"


def _experiment_config() -> dict[str, object]:
    return {
        "run": {"name": "flower-registry", "seed": 5},
        "data": {
            "num_clients": 2,
            "validation_size": 2,
            "min_client_samples": 1,
        },
        "training": {"rounds": 1, "client_fraction": 1.0},
        "aggregation": {"method": "fedavg", "server_validation": False},
        "execution": {"mode": "flower-visible", "device": "cpu"},
    }


def _write_registration(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    *,
    identity_mode: str,
    nodes: list[dict[str, object]] | None,
) -> None:
    registry = tmp_path / "registry"
    artifacts = tmp_path / "artifacts"
    registry.mkdir()
    artifacts.mkdir()
    value = {
        "schema_version": "1.0.0",
        "project_run_id": RUN_ID,
        "artifact_path": str(artifacts / RUN_ID),
        "experiment_config": _experiment_config(),
        "identity_mode": identity_mode,
        "nodes": nodes,
        "deployment": {"isolation_mode": "subprocess"},
    }
    (registry / f"{RUN_ID}.json").write_text(json.dumps(value), encoding="utf-8")
    monkeypatch.setenv(RUN_REGISTRY_ENV, str(registry))


def test_manifest_registration_binds_transport_nodes_to_all_partitions(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    _write_registration(
        tmp_path,
        monkeypatch,
        identity_mode="manifest",
        nodes=[
            {"observed_node_id": "9002", "partition_id": 1, "client_id": "client-01"},
            {"observed_node_id": "9001", "partition_id": 0, "client_id": "client-00"},
        ],
    )

    registration = load_run_registration({PROJECT_RUN_ID_KEY: RUN_ID})
    resolver = registration.resolver_for_nodes([9001, 9002, 9003])

    assert registration.artifact_path == tmp_path / "artifacts" / RUN_ID
    assert registration.enforce_node_config is True
    assert resolver.resolve(9001).client_id == "client-00"
    assert resolver.resolve(9002).partition_id == 1


def test_simulation_assignment_is_server_owned_and_deterministic(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    _write_registration(
        tmp_path,
        monkeypatch,
        identity_mode="simulation-assigned",
        nodes=None,
    )

    registration = load_run_registration({PROJECT_RUN_ID_KEY: RUN_ID})
    resolver = registration.resolver_for_nodes([300, 100])

    assert registration.enforce_node_config is False
    assert resolver.resolve(100).client_id == "client-00"
    assert resolver.resolve(300).client_id == "client-01"


def test_manifest_registration_ignores_inactive_nodes_but_requires_the_active_prefix(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    _write_registration(
        tmp_path,
        monkeypatch,
        identity_mode="manifest",
        nodes=[
            {"observed_node_id": "9001", "partition_id": 0, "client_id": "client-00"},
            {"observed_node_id": "9002", "partition_id": 1, "client_id": "client-01"},
        ],
    )
    registration = load_run_registration({PROJECT_RUN_ID_KEY: RUN_ID})

    with pytest.raises(ValueError, match=r"missing=\[9002\]"):
        registration.resolver_for_nodes([9001, 9999])


def test_artifact_path_is_not_accepted_from_shared_flower_run_config(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    _write_registration(
        tmp_path,
        monkeypatch,
        identity_mode="simulation-assigned",
        nodes=None,
    )

    registration = load_run_registration(
        {PROJECT_RUN_ID_KEY: RUN_ID, "artifact-path": "/client-visible/path"}
    )

    assert registration.artifact_path == tmp_path / "artifacts" / RUN_ID
