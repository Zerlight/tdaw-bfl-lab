"""Validation for completed experiment run artifacts."""

from __future__ import annotations

import json
import math
import re
from dataclasses import asdict
from pathlib import Path
from typing import Any, cast

from jsonschema import Draft202012Validator, FormatChecker
from jsonschema.exceptions import SchemaError

from .attacks import select_malicious_clients
from .config import ExperimentConfig
from .events import hash_json
from .seeding import derived_seed

REQUIRED_SUCCESS_ARTIFACTS = (
    "resolved-config.json",
    "environment.json",
    "partition-manifest.json",
    "events.jsonl",
    "summary.json",
)
MALICIOUS_CLIENTS_ARTIFACT = "malicious-clients.json"
PRIVATE_MALICIOUS_CLIENTS_ARTIFACT = "malicious-clients.private.json"
SECAGGPLUS_MODE = "flower-secaggplus"
_NODE_TIMING_ARITHMETIC_RELATIVE_TOLERANCE = 1e-9
_NODE_TIMING_LEAF_PHASES = (
    "startup",
    "training",
    "attack_injection",
    "serialization",
)


class ArtifactVerificationError(ValueError):
    """Raised when a completed run's artifacts are missing or inconsistent."""


def verify_run_artifacts(run_dir: str | Path, event_schema: str | Path) -> None:
    """Verify the reproducibility record for one successful run."""
    resolved_run_dir = Path(run_dir)
    missing = [
        name for name in REQUIRED_SUCCESS_ARTIFACTS if not (resolved_run_dir / name).is_file()
    ]
    if missing:
        raise ArtifactVerificationError(
            f"{resolved_run_dir}: missing required success artifacts: {', '.join(missing)}"
        )

    summary = _read_json_object(resolved_run_dir / "summary.json")
    if summary.get("status") != "completed":
        raise ArtifactVerificationError(
            f"summary.json status must be 'completed', got {summary.get('status')!r}"
        )
    summary_run_id = summary.get("run_id")
    if not isinstance(summary_run_id, str) or not summary_run_id:
        raise ArtifactVerificationError("summary.json run_id must be a non-empty string")

    environment = _read_json_object(resolved_run_dir / "environment.json")
    git_commit = environment.get("git_commit")
    if not isinstance(git_commit, str) or re.fullmatch(r"[0-9a-f]{40}", git_commit) is None:
        raise ArtifactVerificationError(
            "environment.json git_commit must be a 40-character lowercase Git commit"
        )

    schema_path = Path(event_schema)
    schema = _read_json_object(schema_path)
    try:
        Draft202012Validator.check_schema(schema)
    except SchemaError as error:
        raise ArtifactVerificationError(
            f"{schema_path}: invalid Draft 2020-12 event schema: {error.message}"
        ) from error
    validator = Draft202012Validator(schema, format_checker=FormatChecker())
    events = _read_and_validate_events(resolved_run_dir / "events.jsonl", validator)

    run_started = [item for item in events if item[1]["event_type"] == "run_started"]
    if len(run_started) != 1:
        raise ArtifactVerificationError(
            f"events.jsonl must contain exactly one run_started event, found {len(run_started)}"
        )
    _, started_event = run_started[0]
    run_completed = [item for item in events if item[1]["event_type"] == "run_completed"]
    if len(run_completed) != 1:
        raise ArtifactVerificationError(
            f"events.jsonl must contain exactly one run_completed event, found {len(run_completed)}"
        )

    for line_number, event in events:
        if event["run_id"] != summary_run_id:
            raise ArtifactVerificationError(
                "run_id mismatch: "
                f"summary.json has {summary_run_id!r}, but events.jsonl line {line_number} "
                f"has {event['run_id']!r}"
            )

    payload = cast(dict[str, Any], started_event["payload"])
    resolved_config = _read_json_object(resolved_run_dir / "resolved-config.json")
    _require_match(
        "configuration hash",
        hash_json(resolved_config),
        payload.get("configuration_hash"),
    )

    partition_manifest = _read_json_object(resolved_run_dir / "partition-manifest.json")
    recorded_manifest_hash = partition_manifest.get("manifest_sha256")
    manifest_without_hash = dict(partition_manifest)
    manifest_without_hash.pop("manifest_sha256", None)
    computed_manifest_hash = hash_json(manifest_without_hash)
    if computed_manifest_hash != recorded_manifest_hash:
        raise ArtifactVerificationError(
            "partition-manifest.json manifest_sha256 mismatch: "
            f"computed {computed_manifest_hash!r}, recorded {recorded_manifest_hash!r}"
        )
    _require_match(
        "partition manifest hash",
        computed_manifest_hash,
        payload.get("partition_manifest_hash"),
    )

    malicious_path = resolved_run_dir / MALICIOUS_CLIENTS_ARTIFACT
    private_malicious_path = resolved_run_dir / PRIVATE_MALICIOUS_CLIENTS_ARTIFACT
    if payload.get("mode") == SECAGGPLUS_MODE:
        if malicious_path.exists():
            raise ArtifactVerificationError(
                "aggregate-only SecAgg+ runs must not contain malicious-clients.json"
            )
        if not private_malicious_path.is_file():
            raise ArtifactVerificationError(
                f"{resolved_run_dir}: missing required success artifacts: "
                f"{PRIVATE_MALICIOUS_CLIENTS_ARTIFACT}"
            )
        _verify_private_malicious_clients(
            private_malicious_path,
            resolved_config,
            partition_manifest,
        )
        _verify_secaggplus_public_evidence(events, payload, summary)
    else:
        if not malicious_path.is_file():
            raise ArtifactVerificationError(
                f"{resolved_run_dir}: missing required success artifacts: "
                f"{MALICIOUS_CLIENTS_ARTIFACT}"
            )
        malicious_record = _read_json_object(malicious_path)
        artifact_client_ids = _read_client_ids(
            malicious_record.get("client_ids"), "malicious-clients.json client_ids"
        )
        event_client_ids = _read_client_ids(
            payload.get("malicious_client_ids"), "run_started malicious_client_ids"
        )
        _require_match("malicious client IDs", artifact_client_ids, event_client_ids)


def _read_json_object(path: Path) -> dict[str, Any]:
    try:
        text = path.read_text(encoding="utf-8")
    except (OSError, UnicodeError) as error:
        raise ArtifactVerificationError(f"unable to read {path}: {error}") from error
    try:
        value = json.loads(text)
    except json.JSONDecodeError as error:
        raise ArtifactVerificationError(
            f"{path}: invalid JSON at line {error.lineno}, column {error.colno}: {error.msg}"
        ) from error
    if not isinstance(value, dict):
        raise ArtifactVerificationError(f"{path}: expected a JSON object")
    return cast(dict[str, Any], value)


def _read_and_validate_events(
    path: Path, validator: Draft202012Validator
) -> list[tuple[int, dict[str, Any]]]:
    try:
        lines = path.read_text(encoding="utf-8").splitlines()
    except (OSError, UnicodeError) as error:
        raise ArtifactVerificationError(f"unable to read {path}: {error}") from error
    if not lines:
        raise ArtifactVerificationError("events.jsonl must contain at least one event")

    events: list[tuple[int, dict[str, Any]]] = []
    for line_number, line in enumerate(lines, start=1):
        if not line.strip():
            raise ArtifactVerificationError(f"events.jsonl line {line_number} is empty")
        try:
            value = json.loads(line)
        except json.JSONDecodeError as error:
            raise ArtifactVerificationError(
                f"events.jsonl line {line_number}: invalid JSON at column "
                f"{error.colno}: {error.msg}"
            ) from error

        validation_error = next(validator.iter_errors(value), None)
        if validation_error is not None:
            raise ArtifactVerificationError(
                f"events.jsonl line {line_number}: schema validation failed at "
                f"{validation_error.json_path}: {validation_error.message}"
            )
        event = cast(dict[str, Any], value)
        _verify_node_timing_arithmetic(line_number, event)
        events.append((line_number, event))
    return events


def _verify_node_timing_arithmetic(line_number: int, event: dict[str, Any]) -> None:
    if event["event_type"] != "client_decision":
        return

    payload = cast(dict[str, Any], event["payload"])
    node_timing = payload.get("node_timing")
    if node_timing is None:
        return

    phases = cast(dict[str, float], cast(dict[str, Any], node_timing)["phases_ms"])
    leaf_sum = sum(phases[name] for name in _NODE_TIMING_LEAF_PHASES)
    total = phases["total"]
    if not math.isfinite(leaf_sum) or not math.isfinite(total):
        raise ArtifactVerificationError(
            f"events.jsonl line {line_number}: node_timing.phases_ms values must be finite"
        )

    tolerance = max(abs(leaf_sum), abs(total), 1.0) * _NODE_TIMING_ARITHMETIC_RELATIVE_TOLERANCE
    if total + tolerance < leaf_sum:
        raise ArtifactVerificationError(
            f"events.jsonl line {line_number}: node_timing.phases_ms.total must contain the "
            f"four leaf phases; leaf sum is {leaf_sum}, total is {total}"
        )


def _read_client_ids(value: Any, label: str) -> list[str]:
    if not isinstance(value, list) or any(not isinstance(item, str) for item in value):
        raise ArtifactVerificationError(f"{label} must be an array of strings")
    client_ids = cast(list[str], value)
    if len(set(client_ids)) != len(client_ids):
        raise ArtifactVerificationError(f"{label} must not contain duplicates")
    return sorted(client_ids)


_SECAGGPLUS_FORBIDDEN_PUBLIC_FIELDS = frozenset(
    {
        "accepted_count",
        "anomaly_innovation",
        "anomaly_score",
        "client_decisions",
        "client_id",
        "component_scores",
        "detector",
        "fingerprint",
        "is_configured_malicious_client",
        "is_malicious_ground_truth",
        "low_weight_threshold",
        "malicious_client_ids",
        "oracle_honest_mean_distance",
        "reason_codes",
        "rejected_count",
        "selected_client_ids",
        "trust",
        "used_fallback",
        "weight",
        "weight_is_defined",
    }
)


def _verify_secaggplus_public_evidence(
    events: list[tuple[int, dict[str, Any]]],
    run_started: dict[str, Any],
    summary: dict[str, Any],
) -> None:
    if run_started.get("observability") != "aggregate_only":
        raise ArtifactVerificationError(
            "run_started observability must be 'aggregate_only' for Flower SecAgg+"
        )
    if summary.get("mode") != SECAGGPLUS_MODE or summary.get("observability") != "aggregate_only":
        raise ArtifactVerificationError(
            "summary.json must declare flower-secaggplus aggregate-only observability"
        )

    _reject_secure_only_fields(run_started, "run_started")
    _reject_secure_only_fields(summary, "summary.json")
    for line_number, event in events:
        event_type = event["event_type"]
        if event_type == "client_decision":
            raise ArtifactVerificationError(
                f"events.jsonl line {line_number}: client_decision is unavailable under "
                "aggregate-only SecAgg+"
            )
        event_payload = cast(dict[str, Any], event["payload"])
        _reject_secure_only_fields(
            event_payload,
            f"events.jsonl line {line_number} {event_type} payload",
        )
        if event_type in {"round_started", "round_aggregated"} and (
            event_payload.get("observability") != "aggregate_only"
        ):
            raise ArtifactVerificationError(
                f"events.jsonl line {line_number}: {event_type} must declare "
                "aggregate-only observability"
            )
        if event_type == "round_aggregated" and (
            event_payload.get("aggregation_backend") != "flower_secaggplus"
        ):
            raise ArtifactVerificationError(
                f"events.jsonl line {line_number}: SecAgg+ round aggregate must use "
                "flower_secaggplus backend"
            )


def _reject_secure_only_fields(value: dict[str, Any], label: str) -> None:
    forbidden = sorted(_find_forbidden_public_fields(value))
    if forbidden:
        raise ArtifactVerificationError(
            f"{label} exposes fields unavailable under aggregate-only SecAgg+: "
            f"{', '.join(forbidden)}"
        )


def _find_forbidden_public_fields(value: Any) -> set[str]:
    if isinstance(value, dict):
        fields = set(value).intersection(_SECAGGPLUS_FORBIDDEN_PUBLIC_FIELDS)
        for nested in value.values():
            fields.update(_find_forbidden_public_fields(nested))
        return fields
    if isinstance(value, list):
        list_fields: set[str] = set()
        for nested in value:
            list_fields.update(_find_forbidden_public_fields(nested))
        return list_fields
    return set()


def _verify_private_malicious_clients(
    path: Path,
    resolved_config: dict[str, Any],
    partition_manifest: dict[str, Any],
) -> None:
    try:
        config = ExperimentConfig.from_mapping(resolved_config)
    except (TypeError, ValueError) as error:
        raise ArtifactVerificationError(
            f"resolved-config.json is not a valid experiment configuration: {error}"
        ) from error
    clients = partition_manifest.get("clients")
    if not isinstance(clients, dict) or any(not isinstance(key, str) for key in clients):
        raise ArtifactVerificationError(
            "partition-manifest.json clients must be an object keyed by client ID"
        )
    expected_client_ids = sorted(
        select_malicious_clients(
            sorted(clients),
            config.attack.fraction,
            derived_seed(config.run.seed, "malicious-selection"),
        )
    )
    record = _read_json_object(path)
    recorded_client_ids = _read_client_ids(
        record.get("client_ids"),
        "malicious-clients.private.json client_ids",
    )
    if recorded_client_ids != expected_client_ids:
        raise ArtifactVerificationError(
            "malicious-clients.private.json client_ids do not match the deterministic "
            "server-side assignment"
        )
    if record.get("attack") != asdict(config.attack):
        raise ArtifactVerificationError(
            "malicious-clients.private.json attack does not match resolved-config.json"
        )


def _require_match(label: str, artifact_value: Any, event_value: Any) -> None:
    if artifact_value != event_value:
        raise ArtifactVerificationError(
            f"{label} mismatch: artifact has {artifact_value!r}, run_started has {event_value!r}"
        )
