"""Validation for completed experiment run artifacts."""

from __future__ import annotations

import json
import re
from pathlib import Path
from typing import Any, cast

from jsonschema import Draft202012Validator, FormatChecker
from jsonschema.exceptions import SchemaError

from .events import hash_json

REQUIRED_SUCCESS_ARTIFACTS = (
    "resolved-config.json",
    "environment.json",
    "partition-manifest.json",
    "malicious-clients.json",
    "events.jsonl",
    "summary.json",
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

    malicious_record = _read_json_object(resolved_run_dir / "malicious-clients.json")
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
        events.append((line_number, cast(dict[str, Any], value)))
    return events


def _read_client_ids(value: Any, label: str) -> list[str]:
    if not isinstance(value, list) or any(not isinstance(item, str) for item in value):
        raise ArtifactVerificationError(f"{label} must be an array of strings")
    client_ids = cast(list[str], value)
    if len(set(client_ids)) != len(client_ids):
        raise ArtifactVerificationError(f"{label} must not contain duplicates")
    return sorted(client_ids)


def _require_match(label: str, artifact_value: Any, event_value: Any) -> None:
    if artifact_value != event_value:
        raise ArtifactVerificationError(
            f"{label} mismatch: artifact has {artifact_value!r}, run_started has {event_value!r}"
        )
