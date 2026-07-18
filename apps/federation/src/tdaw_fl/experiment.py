"""Shared experiment-runtime helpers for local and Flower-visible execution."""

from __future__ import annotations

import hashlib
import random
from typing import Any, cast

import numpy as np
import torch

from .config import ExperimentConfig
from .rust_backend import resolve_tdaw_config
from .seeding import derived_seed


def set_global_determinism(seed: int) -> None:
    """Seed supported runtimes and require deterministic PyTorch algorithms."""
    random.seed(seed)
    np.random.seed(seed)
    torch.manual_seed(seed)
    torch.use_deterministic_algorithms(True)


def resolve_device(requested: str) -> torch.device:
    """Resolve an execution device and reject unavailable explicit CUDA requests."""
    normalized = requested.strip().lower()
    if normalized == "auto":
        return torch.device("cuda" if torch.cuda.is_available() else "cpu")
    if normalized.startswith("cuda") and not torch.cuda.is_available():
        raise RuntimeError("CUDA was requested but torch.cuda.is_available() is false")
    return torch.device(normalized)


def model_checksum(vector: np.ndarray) -> str:
    """Return a stable checksum for a model vector's float64 representation."""
    normalized = np.ascontiguousarray(vector, dtype=np.float64)
    return hashlib.sha256(normalized.tobytes()).hexdigest()


def sample_clients(client_ids: list[str], count: int, seed: int, round_number: int) -> list[str]:
    """Select a deterministic, sorted client subset for one round."""
    rng = np.random.default_rng(derived_seed(seed, "client-selection", round_number))
    selected = rng.choice(np.asarray(client_ids), size=count, replace=False).tolist()
    return sorted(str(client_id) for client_id in selected)


def algorithm_timing_ms(method: str, timings: dict[str, Any]) -> dict[str, float]:
    """Normalize aggregation backend timings from microseconds to milliseconds."""
    if method != "tdaw":
        return {
            "python_array_conversion": float(timings["python_array_conversion_us"]) / 1000.0,
            "baseline_aggregation": float(timings["aggregation_us"]) / 1000.0,
            "baseline_total_wall": float(timings["total_wall_us"]) / 1000.0,
        }
    return {
        "python_array_conversion": float(timings["python_array_conversion_us"]) / 1000.0,
        "python_input_json_serialization": float(timings["input_json_serialization_us"]) / 1000.0,
        "python_output_json_deserialization": float(timings["output_json_deserialization_us"])
        / 1000.0,
        "bridge_call_wall": float(timings["bridge_call_us"]) / 1000.0,
        "bridge_total_wall": float(timings["total_bridge_wall_us"]) / 1000.0,
        "rust_input_copy": float(timings["input_copy_us"]) / 1000.0,
        "rust_input_json_deserialization": float(timings["input_json_deserialization_us"]) / 1000.0,
        "rust_fingerprinting": float(timings["fingerprint_us"]) / 1000.0,
        "rust_scoring_weighting": float(timings["scoring_us"]) / 1000.0,
        "rust_aggregation": float(timings["aggregation_us"]) / 1000.0,
        "rust_output_array_conversion": float(timings["output_array_conversion_us"]) / 1000.0,
        "rust_output_json_serialization": float(timings["output_json_serialization_us"]) / 1000.0,
    }


def weighted_honest_mean(
    client_ids: list[str], updates: np.ndarray, sample_counts: list[int], malicious: set[str]
) -> np.ndarray | None:
    """Compute the sample-weighted oracle mean over honest submissions."""
    honest_indices = [
        index for index, client_id in enumerate(client_ids) if client_id not in malicious
    ]
    if not honest_indices:
        return None
    honest_updates = updates[honest_indices]
    honest_counts = np.asarray([sample_counts[index] for index in honest_indices], dtype=np.float64)
    honest_counts /= honest_counts.sum()
    return np.ascontiguousarray(honest_counts @ honest_updates, dtype=np.float64)


def round_summary(
    *,
    round_number: int,
    test_loss: float,
    test_accuracy: float,
    validation_loss: float | None,
    diagnostics: dict[str, Any],
    detector: dict[str, Any],
    timing_ms: dict[str, float],
    oracle_distance: float | None,
    approximate_communication_bytes: int,
    aggregation_variant: str | None,
    aggregation_backend: str,
) -> dict[str, Any]:
    """Build the stable per-round summary shared by experiment runtimes."""
    return {
        "round": round_number,
        "test_loss": test_loss,
        "test_accuracy": test_accuracy,
        "validation_loss": validation_loss,
        "accepted_client_count": diagnostics.get("accepted_client_count"),
        "aggregate_l2_norm": diagnostics.get("aggregate_l2_norm"),
        "clipping_radius": diagnostics.get("clipping_radius"),
        "oracle_honest_mean_distance": oracle_distance,
        "approximate_communication_bytes": approximate_communication_bytes,
        "aggregation_variant": aggregation_variant,
        "aggregation_backend": aggregation_backend,
        "detector": detector,
        "timing_ms": timing_ms,
    }


def resolve_experiment_config(
    config: ExperimentConfig,
) -> tuple[dict[str, Any], dict[str, Any]]:
    """Resolve authoritative Rust defaults into the persisted experiment config."""
    resolved = config.to_dict()
    resolved_tdaw = dict(config.aggregation.tdaw)
    if config.aggregation.method == "tdaw":
        resolved_tdaw = resolve_tdaw_config(config.aggregation.tdaw)
        cast(dict[str, Any], resolved["aggregation"])["tdaw"] = resolved_tdaw
    return resolved, resolved_tdaw
