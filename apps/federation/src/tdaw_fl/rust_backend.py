"""Thin Python adapter around the Rust extension."""

from __future__ import annotations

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
    next_histories: dict[str, dict[str, Any]]
    diagnostics: dict[str, Any]
    timings: dict[str, Any]


def extension_available() -> bool:
    try:
        import tdaw_py  # type: ignore[import-not-found]  # noqa: F401
    except Exception:  # noqa: BLE001
        return False
    return True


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
    try:
        import tdaw_py  # type: ignore[import-not-found]
    except Exception as error:  # noqa: BLE001
        raise RustBackendUnavailable(
            "tdaw_py is unavailable; run the maturin develop step from mise run bootstrap"
        ) from error

    updates = np.ascontiguousarray(updates, dtype=np.float64)
    reference_array = None if reference is None else np.ascontiguousarray(reference, dtype=np.float64)
    bridge_started = time.perf_counter()
    payload_json, aggregate = tdaw_py.decide_and_aggregate(
        client_ids,
        updates,
        [int(value) for value in sample_counts],
        reference_array,
        json.dumps(previous_fingerprints, sort_keys=True),
        json.dumps(histories, sort_keys=True),
        validation_loss_deltas,
        json.dumps(config, sort_keys=True) if config else None,
    )
    bridge_wall_us = (time.perf_counter() - bridge_started) * 1_000_000.0
    payload = json.loads(payload_json)
    timings = dict(payload.get("timings", {}))
    timings["bridge_wall_us"] = bridge_wall_us
    return AggregationOutput(
        aggregate=np.ascontiguousarray(aggregate, dtype=np.float64),
        decisions=list(payload["outcome"]["decisions"]),
        fingerprints=dict(payload["fingerprints"]),
        next_histories=dict(payload["outcome"]["next_histories"]),
        diagnostics=dict(payload["aggregation"]),
        timings=timings,
    )


def aggregate_baseline(
    method: str,
    updates: np.ndarray,
    sample_counts: list[int],
    trim_fraction: float,
    allow_python_fallback: bool,
) -> tuple[np.ndarray, list[dict[str, Any]], dict[str, Any]]:
    updates = np.ascontiguousarray(updates, dtype=np.float64)
    started = time.perf_counter()
    if method == "fedavg":
        weights = np.asarray(sample_counts, dtype=np.float64)
        weights /= weights.sum()
        aggregate = weights @ updates
    elif method in {"coordinate_median", "trimmed_mean"}:
        try:
            import tdaw_py  # type: ignore[import-not-found]

            if method == "coordinate_median":
                aggregate = tdaw_py.coordinate_median(updates)
            else:
                aggregate = tdaw_py.trimmed_mean(updates, trim_fraction)
            aggregate = np.ascontiguousarray(aggregate, dtype=np.float64)
            weights = np.full(len(sample_counts), 1.0 / len(sample_counts))
        except Exception as error:  # noqa: BLE001
            if not allow_python_fallback:
                raise RustBackendUnavailable(
                    f"Rust baseline {method} unavailable; rebuild tdaw_py"
                ) from error
            if method == "coordinate_median":
                aggregate = np.median(updates, axis=0)
            else:
                trim_count = int(np.floor(len(updates) * trim_fraction))
                sorted_updates = np.sort(updates, axis=0)
                aggregate = sorted_updates[trim_count : len(updates) - trim_count].mean(axis=0)
            weights = np.full(len(sample_counts), 1.0 / len(sample_counts))
    else:
        raise ValueError(f"unsupported baseline: {method}")

    duration_us = (time.perf_counter() - started) * 1_000_000.0
    decisions = [
        {
            "client_id": f"__index_{index}",
            "sample_count": int(sample_counts[index]),
            "component_scores": {},
            "anomaly_score": 0.0,
            "anomaly_innovation": 0.0,
            "trust": 1.0,
            "accepted": True,
            "reason_codes": [],
            "raw_weight": float(weights[index]),
            "normalized_weight": float(weights[index]),
        }
        for index in range(len(sample_counts))
    ]
    return (
        np.ascontiguousarray(aggregate, dtype=np.float64),
        decisions,
        {"aggregation_us": duration_us},
    )
