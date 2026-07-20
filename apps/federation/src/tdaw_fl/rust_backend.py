"""Thin Python adapter around the Rust extension."""

from __future__ import annotations

import importlib
import json
import time
from dataclasses import dataclass
from typing import Any

import numpy as np


class RustBackendUnavailable(RuntimeError):
    """Raised when a Rust-backed method is requested without the extension."""


@dataclass(frozen=True)
class AggregationOutput:
    aggregate: np.ndarray
    decisions: list[dict[str, Any]]
    fingerprints: dict[str, dict[str, Any]]
    next_fingerprints: dict[str, dict[str, Any]]
    next_histories: dict[str, dict[str, Any]]
    diagnostics: dict[str, Any]
    timings: dict[str, Any]


def _import_extension() -> Any:
    return importlib.import_module("tdaw_py")


def extension_available() -> bool:
    try:
        _import_extension()
    except Exception:
        return False
    return True


def _require_extension() -> Any:
    try:
        return _import_extension()
    except Exception as error:
        raise RustBackendUnavailable(
            "tdaw_py is unavailable; run the maturin develop step from mise run bootstrap"
        ) from error


def resolve_tdaw_config(config: dict[str, Any]) -> dict[str, Any]:
    """Fill a partial TDAW config using the authoritative Rust defaults."""
    tdaw_py = _require_extension()
    resolved = json.loads(
        tdaw_py.resolve_tdaw_config(json.dumps(config, sort_keys=True, allow_nan=False))
    )
    if not isinstance(resolved, dict):
        raise TypeError("tdaw_py.resolve_tdaw_config returned a non-object JSON value")
    _reject_unknown_config_keys(config, resolved, "aggregation.tdaw")
    return resolved


def _reject_unknown_config_keys(
    provided: dict[str, Any], resolved: dict[str, Any], path: str
) -> None:
    for key, value in provided.items():
        if key not in resolved:
            raise ValueError(f"unknown configuration key: {path}.{key}")
        resolved_value = resolved[key]
        if isinstance(value, dict) and isinstance(resolved_value, dict):
            _reject_unknown_config_keys(value, resolved_value, f"{path}.{key}")


def aggregate_tdaw(
    *,
    client_ids: list[str],
    updates: np.ndarray,
    sample_counts: list[int],
    reference: np.ndarray | None,
    previous_fingerprints: dict[str, dict[str, Any]],
    histories: dict[str, dict[str, Any]],
    validation_loss_deltas: list[float | None],
    config: dict[str, Any],
) -> AggregationOutput:
    tdaw_py = _require_extension()

    total_bridge_started = time.perf_counter()
    conversion_started = time.perf_counter()
    updates = np.ascontiguousarray(updates, dtype=np.float64)
    reference_array = (
        None if reference is None else np.ascontiguousarray(reference, dtype=np.float64)
    )
    python_array_conversion_us = (time.perf_counter() - conversion_started) * 1_000_000.0

    serialization_started = time.perf_counter()
    previous_fingerprints_json = json.dumps(previous_fingerprints, sort_keys=True, allow_nan=False)
    histories_json = json.dumps(histories, sort_keys=True, allow_nan=False)
    config_json = json.dumps(config, sort_keys=True, allow_nan=False) if config else None
    input_json_serialization_us = (time.perf_counter() - serialization_started) * 1_000_000.0

    bridge_call_started = time.perf_counter()
    payload_json, aggregate, output_json_serialization_us = tdaw_py.decide_and_aggregate(
        client_ids,
        updates,
        [int(value) for value in sample_counts],
        reference_array,
        previous_fingerprints_json,
        histories_json,
        validation_loss_deltas,
        config_json,
    )
    bridge_call_us = (time.perf_counter() - bridge_call_started) * 1_000_000.0

    deserialization_started = time.perf_counter()
    payload = json.loads(payload_json)
    output_json_deserialization_us = (time.perf_counter() - deserialization_started) * 1_000_000.0

    aggregate_array = np.ascontiguousarray(aggregate, dtype=np.float64)
    decisions = [
        {**dict(decision), "weight_is_defined": True}
        for decision in payload["outcome"]["decisions"]
    ]
    fingerprints = dict(payload["fingerprints"])
    next_histories = dict(payload["outcome"]["next_histories"])
    next_fingerprints = {}
    for client_id, fingerprint in fingerprints.items():
        next_history = next_histories.get(client_id)
        if next_history is not None and int(next_history["rounds_seen"]) > int(
            histories.get(client_id, {}).get("rounds_seen", 0)
        ):
            next_fingerprints[client_id] = fingerprint
    diagnostics = dict(payload["aggregation"])
    total_bridge_wall_us = (time.perf_counter() - total_bridge_started) * 1_000_000.0

    timings = dict(payload.get("timings", {}))
    timings.update(
        {
            "python_array_conversion_us": python_array_conversion_us,
            "input_json_serialization_us": input_json_serialization_us,
            "bridge_call_us": bridge_call_us,
            "output_json_deserialization_us": output_json_deserialization_us,
            "output_json_serialization_us": output_json_serialization_us,
            "total_bridge_wall_us": total_bridge_wall_us,
        }
    )
    return AggregationOutput(
        aggregate=aggregate_array,
        decisions=decisions,
        fingerprints=fingerprints,
        next_fingerprints=next_fingerprints,
        next_histories=next_histories,
        diagnostics=diagnostics,
        timings=timings,
    )


def aggregate_baseline(
    method: str,
    updates: np.ndarray,
    sample_counts: list[int],
    trim_fraction: float,
    allow_python_fallback: bool,
) -> tuple[np.ndarray, list[dict[str, Any]], dict[str, Any]]:
    total_started = time.perf_counter()
    conversion_started = time.perf_counter()
    updates = np.ascontiguousarray(updates, dtype=np.float64)
    _validate_baseline_inputs(updates, sample_counts)
    python_array_conversion_us = (time.perf_counter() - conversion_started) * 1_000_000.0

    if method == "fedavg":
        aggregation_started = time.perf_counter()
        weights = np.asarray(sample_counts, dtype=np.float64)
        weights /= weights.sum()
        aggregate = weights @ updates
        aggregate = np.ascontiguousarray(aggregate, dtype=np.float64)
        aggregation_us = (time.perf_counter() - aggregation_started) * 1_000_000.0
        backend = "numpy"
    elif method in {"coordinate_median", "trimmed_mean"}:
        try:
            tdaw_py = _import_extension()

            aggregation_started = time.perf_counter()
            if method == "coordinate_median":
                aggregate = tdaw_py.coordinate_median(updates)
            else:
                aggregate = tdaw_py.trimmed_mean(updates, trim_fraction)
            aggregate = np.ascontiguousarray(aggregate, dtype=np.float64)
            aggregation_us = (time.perf_counter() - aggregation_started) * 1_000_000.0
            backend = "rust_bridge"
            weights = np.full(len(sample_counts), 1.0 / len(sample_counts))
        except Exception as error:
            if not allow_python_fallback:
                raise RustBackendUnavailable(
                    f"Rust baseline {method} unavailable; rebuild tdaw_py"
                ) from error
            aggregation_started = time.perf_counter()
            if method == "coordinate_median":
                aggregate = np.median(updates, axis=0)
            else:
                trim_count = int(np.floor(len(updates) * trim_fraction))
                sorted_updates = np.sort(updates, axis=0)
                aggregate = sorted_updates[trim_count : len(updates) - trim_count].mean(axis=0)
            aggregate = np.ascontiguousarray(aggregate, dtype=np.float64)
            aggregation_us = (time.perf_counter() - aggregation_started) * 1_000_000.0
            backend = "numpy_fallback"
            weights = np.full(len(sample_counts), 1.0 / len(sample_counts))
    else:
        raise ValueError(f"unsupported baseline: {method}")

    decisions = [
        {
            "client_id": f"__index_{index}",
            "sample_count": int(sample_counts[index]),
            "component_scores": {
                "norm": 0.0,
                "direction": 0.0,
                "sign": 0.0,
                "temporal": 0.0,
                "validation": 0.0,
            },
            "anomaly_score": 0.0,
            "anomaly_innovation": 0.0,
            "trust": 1.0,
            "accepted": True,
            "reason_codes": [],
            "raw_weight": float(weights[index]),
            "normalized_weight": float(weights[index]),
            "weight_is_defined": method == "fedavg",
        }
        for index in range(len(sample_counts))
    ]
    total_wall_us = (time.perf_counter() - total_started) * 1_000_000.0
    return (
        aggregate,
        decisions,
        {
            "backend": backend,
            "python_array_conversion_us": python_array_conversion_us,
            "aggregation_us": aggregation_us,
            "total_wall_us": total_wall_us,
        },
    )


def _validate_baseline_inputs(updates: np.ndarray, sample_counts: list[int]) -> None:
    if updates.ndim != 2 or updates.shape[0] == 0 or updates.shape[1] == 0:
        raise ValueError("updates must be a non-empty two-dimensional matrix")
    if updates.shape[0] != len(sample_counts):
        raise ValueError("sample_counts length must match the number of updates")
    if not np.isfinite(updates).all():
        raise ValueError("updates must contain only finite values")
    if any(
        isinstance(count, bool) or not isinstance(count, int) or count <= 0
        for count in sample_counts
    ):
        raise ValueError("sample_counts must contain only positive integers")
