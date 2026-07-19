"""Server-only registration boundary for Flower experiment runs."""

from __future__ import annotations

import json
import os
import uuid
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from ..config import ExperimentConfig
from .identity import ManifestClientIdentity, RunIdentityResolver

RUN_REGISTRY_ENV = "TDAW_FLOWER_RUN_REGISTRY"
PROJECT_RUN_ID_KEY = "project-run-id"


@dataclass(frozen=True)
class FlowerRunRegistration:
    """One control-plane registration consumed only by the ServerApp."""

    project_run_id: str
    config: ExperimentConfig
    artifact_path: Path
    identity_mode: str
    identities: tuple[ManifestClientIdentity, ...]
    deployment: dict[str, Any]

    @property
    def enforce_node_config(self) -> bool:
        """Whether ClientApps must match their provisioned SuperNode partition."""
        return self.identity_mode == "manifest"

    def resolver_for_nodes(self, observed_node_ids: list[int]) -> RunIdentityResolver:
        """Build the immutable run resolver and reject topology mismatches."""
        if len(observed_node_ids) != len(set(observed_node_ids)):
            raise ValueError("Flower Grid returned duplicate observed node IDs")
        expected_count = self.config.data.num_clients
        if len(observed_node_ids) != expected_count:
            raise ValueError(
                f"Flower run requires {expected_count} online nodes, got {len(observed_node_ids)}"
            )

        if self.identity_mode == "simulation-assigned":
            identities = tuple(
                ManifestClientIdentity(
                    observed_node_id=node_id,
                    partition_id=partition_id,
                    client_id=f"client-{partition_id:02d}",
                )
                for partition_id, node_id in enumerate(sorted(observed_node_ids))
            )
            return RunIdentityResolver(identities)

        expected_node_ids = {identity.observed_node_id for identity in self.identities}
        actual_node_ids = set(observed_node_ids)
        if actual_node_ids != expected_node_ids:
            missing = sorted(expected_node_ids - actual_node_ids)
            unknown = sorted(actual_node_ids - expected_node_ids)
            raise ValueError(
                f"online Flower nodes do not match the run manifest; missing={missing}, "
                f"unknown={unknown}"
            )
        return RunIdentityResolver(self.identities)


def load_run_registration(run_config: dict[str, bool | float | int | str]) -> FlowerRunRegistration:
    """Load one run descriptor from the server-only registry mount."""
    project_run_id = run_config.get(PROJECT_RUN_ID_KEY)
    if not isinstance(project_run_id, str):
        raise ValueError(f"{PROJECT_RUN_ID_KEY} must be a UUID string")
    try:
        parsed_run_id = uuid.UUID(project_run_id)
    except ValueError as error:
        raise ValueError(f"{PROJECT_RUN_ID_KEY} must be a UUID string") from error
    if str(parsed_run_id) != project_run_id:
        raise ValueError(f"{PROJECT_RUN_ID_KEY} must use canonical lowercase UUID form")

    registry_root = _required_directory(RUN_REGISTRY_ENV)
    registration_path = registry_root / f"{project_run_id}.json"
    if not registration_path.is_file():
        raise FileNotFoundError(f"Flower run registration not found: {registration_path}")
    value = json.loads(registration_path.read_text(encoding="utf-8"))
    if not isinstance(value, dict):
        raise ValueError("Flower run registration must be a JSON object")
    unknown = set(value) - {
        "schema_version",
        "project_run_id",
        "artifact_path",
        "experiment_config",
        "identity_mode",
        "nodes",
        "deployment",
    }
    if unknown:
        raise ValueError(f"Flower run registration contains unknown keys: {sorted(unknown)}")
    if value.get("schema_version") != "1.0.0":
        raise ValueError("unsupported Flower run registration schema_version")
    if value.get("project_run_id") != project_run_id:
        raise ValueError("Flower run registration project_run_id mismatch")

    artifact_path = _parse_artifact_path(value.get("artifact_path"), project_run_id)

    raw_config = value.get("experiment_config")
    if not isinstance(raw_config, dict):
        raise ValueError("Flower run registration experiment_config must be an object")
    config = ExperimentConfig.from_mapping(raw_config)
    if config.execution.mode not in {"flower-visible", "flower-secaggplus"}:
        raise ValueError("Flower ServerApp requires a Flower execution mode")

    identity_mode = value.get("identity_mode")
    if identity_mode not in {"manifest", "simulation-assigned"}:
        raise ValueError("identity_mode must be 'manifest' or 'simulation-assigned'")
    identities = _parse_identities(value.get("nodes"), config, identity_mode)
    deployment = value.get("deployment", {})
    if not isinstance(deployment, dict):
        raise ValueError("Flower run registration deployment must be an object")

    return FlowerRunRegistration(
        project_run_id=project_run_id,
        config=config,
        artifact_path=artifact_path,
        identity_mode=identity_mode,
        identities=identities,
        deployment=dict(deployment),
    )


def _required_directory(environment_key: str) -> Path:
    raw_path = os.environ.get(environment_key)
    if not raw_path:
        raise RuntimeError(f"{environment_key} must name a server-only directory")
    path = Path(raw_path).resolve()
    if not path.is_dir():
        raise RuntimeError(f"{environment_key} is not a directory: {path}")
    return path


def _parse_artifact_path(raw_path: Any, project_run_id: str) -> Path:
    if not isinstance(raw_path, str) or not raw_path:
        raise ValueError("Flower run registration artifact_path must be an absolute path")
    artifact_path = Path(raw_path)
    if not artifact_path.is_absolute():
        raise ValueError("Flower run registration artifact_path must be an absolute path")
    artifact_path = artifact_path.resolve()
    if artifact_path.name != project_run_id:
        raise ValueError("Flower run registration artifact_path must end with project_run_id")
    if not artifact_path.parent.is_dir():
        raise ValueError(
            f"Flower run registration artifact_path parent is not a directory: "
            f"{artifact_path.parent}"
        )
    if artifact_path.exists():
        raise FileExistsError(f"unique Flower artifact path already exists: {artifact_path}")
    return artifact_path


def _parse_identities(
    raw_nodes: Any,
    config: ExperimentConfig,
    identity_mode: str,
) -> tuple[ManifestClientIdentity, ...]:
    if identity_mode == "simulation-assigned":
        if raw_nodes not in (None, []):
            raise ValueError("simulation-assigned registration must not declare node identities")
        return ()
    if not isinstance(raw_nodes, list):
        raise ValueError("manifest registration nodes must be an array")

    identities: list[ManifestClientIdentity] = []
    for index, node in enumerate(raw_nodes):
        if not isinstance(node, dict) or set(node) != {
            "observed_node_id",
            "partition_id",
            "client_id",
        }:
            raise ValueError(f"nodes[{index}] must contain only identity mapping fields")
        observed_node_id = node["observed_node_id"]
        if not isinstance(observed_node_id, str) or not observed_node_id.isdecimal():
            raise ValueError(f"nodes[{index}].observed_node_id must be a decimal string")
        identities.append(
            ManifestClientIdentity(
                observed_node_id=int(observed_node_id),
                partition_id=node["partition_id"],
                client_id=node["client_id"],
            )
        )

    resolver = RunIdentityResolver(identities)
    expected_partitions = set(range(config.data.num_clients))
    actual_partitions = {
        resolver.resolve(node_id).partition_id for node_id in resolver.observed_node_ids
    }
    if actual_partitions != expected_partitions:
        raise ValueError(
            "manifest node partitions do not match experiment partitions; "
            f"expected={sorted(expected_partitions)}, actual={sorted(actual_partitions)}"
        )
    return tuple(identities)
