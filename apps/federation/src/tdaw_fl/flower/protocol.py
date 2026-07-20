"""Flower record names and conversions for the visible-update adapter."""

from __future__ import annotations

import json
from dataclasses import asdict
from typing import Any

import numpy as np
from flwr.app import ArrayRecord, ConfigRecord

from ..config import ExperimentConfig

ARRAYS_KEY = "arrays"
CONFIG_KEY = "config"
METRICS_KEY = "metrics"

CLIENT_CONFIG_JSON_KEY = "client-config-json"
ENFORCE_NODE_CONFIG_KEY = "enforce-node-config"
NUM_PARTITIONS_KEY = "num-partitions"
PARTITION_ID_KEY = "partition-id"
SERVER_ROUND_KEY = "server-round"

NUM_EXAMPLES_KEY = "num-examples"
NODE_STARTUP_MS_KEY = "node-startup-ms"
NODE_TRAINING_MS_KEY = "node-training-ms"
NODE_ATTACK_INJECTION_MS_KEY = "node-attack-injection-ms"
NODE_SERIALIZATION_MS_KEY = "node-serialization-ms"
NODE_TOTAL_MS_KEY = "node-total-ms"


def canonical_flower_run_id(run_id: int) -> str:
    """Encode a Flower run ID without losing precision in JSON consumers."""
    return str(run_id)


def encode_client_config(config: ExperimentConfig) -> bytes:
    """Serialize only configuration required by a training node."""
    client_config = {
        "run": {"name": config.run.name, "seed": config.run.seed},
        "model": asdict(config.model),
        "data": asdict(config.data),
        "training": asdict(config.training),
        "attack": asdict(config.attack),
        "execution": {
            "mode": config.execution.mode,
            "device": config.execution.device,
            "emit_stdout_events": False,
        },
    }
    if config.execution.mode == "flower-secaggplus":
        if config.secaggplus is None:
            raise ValueError("flower-secaggplus client config requires protocol parameters")
        client_config["aggregation"] = {
            "method": "fedavg",
            "server_validation": False,
        }
        client_config["secaggplus"] = asdict(config.secaggplus)
    return json.dumps(client_config, sort_keys=True, separators=(",", ":")).encode()


def decode_client_config(record: ConfigRecord) -> ExperimentConfig:
    """Decode and validate the client-safe experiment configuration."""
    encoded = record.get(CLIENT_CONFIG_JSON_KEY)
    if not isinstance(encoded, bytes):
        raise ValueError(f"{CLIENT_CONFIG_JSON_KEY} must be bytes")
    try:
        value = json.loads(encoded.decode())
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        raise ValueError(f"{CLIENT_CONFIG_JSON_KEY} must contain valid UTF-8 JSON") from error
    if not isinstance(value, dict):
        raise ValueError(f"{CLIENT_CONFIG_JSON_KEY} must decode to an object")
    config = ExperimentConfig.from_mapping(value)
    if config.execution.mode not in {"flower-visible", "flower-secaggplus"}:
        raise ValueError("Flower ClientApp requires a Flower execution mode")
    return config


def single_vector(record: ArrayRecord, *, label: str) -> np.ndarray:
    """Read one finite, one-dimensional float64 vector from an ArrayRecord."""
    arrays = record.to_numpy_ndarrays()
    if len(arrays) != 1:
        raise ValueError(f"{label} must contain exactly one array")
    vector = np.ascontiguousarray(arrays[0], dtype=np.float64)
    if vector.ndim != 1 or vector.size == 0:
        raise ValueError(f"{label} must contain one non-empty one-dimensional vector")
    if not np.isfinite(vector).all():
        raise ValueError(f"{label} must contain only finite values")
    return vector


def require_config_integer(record: ConfigRecord, key: str, *, minimum: int) -> int:
    """Read a non-boolean integer ConfigRecord value with a lower bound."""
    value: Any = record.get(key)
    if isinstance(value, bool) or not isinstance(value, int) or value < minimum:
        raise ValueError(f"{key} must be an integer greater than or equal to {minimum}")
    return int(value)
