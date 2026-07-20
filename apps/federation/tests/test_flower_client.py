from __future__ import annotations

import json

import numpy as np
import pytest
import torch
from flwr.app import ArrayRecord, ConfigRecord, Context, Message, RecordDict
from torch.utils.data import TensorDataset

from tdaw_fl.config import ExperimentConfig
from tdaw_fl.data import DatasetBundle
from tdaw_fl.flower.client_app import train
from tdaw_fl.flower.protocol import (
    ARRAYS_KEY,
    CLIENT_CONFIG_JSON_KEY,
    CONFIG_KEY,
    ENFORCE_NODE_CONFIG_KEY,
    METRICS_KEY,
    NUM_PARTITIONS_KEY,
    PARTITION_ID_KEY,
    SERVER_ROUND_KEY,
    encode_client_config,
)
from tdaw_fl.model import TrainMetrics, build_model, model_vector


def _config() -> ExperimentConfig:
    return ExperimentConfig.from_mapping(
        {
            "run": {"name": "flower-client-test", "seed": 7},
            "model": {"hidden_dim": 2},
            "data": {
                "num_clients": 2,
                "validation_size": 2,
                "min_client_samples": 1,
            },
            "training": {
                "rounds": 1,
                "local_epochs": 1,
                "batch_size": 2,
                "learning_rate": 0.01,
            },
            "attack": {"kind": "none", "fraction": 0.0},
            "execution": {"mode": "flower-visible", "device": "cpu"},
        }
    )


def _request(config: ExperimentConfig, *, enforce_node_config: bool = True) -> Message:
    record = ConfigRecord(
        {
            CLIENT_CONFIG_JSON_KEY: encode_client_config(config),
            SERVER_ROUND_KEY: 1,
            PARTITION_ID_KEY: 0,
            NUM_PARTITIONS_KEY: 2,
            ENFORCE_NODE_CONFIG_KEY: enforce_node_config,
        }
    )
    return Message(
        content=RecordDict(
            {
                ARRAYS_KEY: ArrayRecord([model_vector(build_model(config.model.hidden_dim))]),
                CONFIG_KEY: record,
            }
        ),
        dst_node_id=41,
        message_type="train",
    )


def _context(*, partition_id: int, num_partitions: int = 2) -> Context:
    return Context(
        run_id=1,
        node_id=41,
        node_config={PARTITION_ID_KEY: partition_id, NUM_PARTITIONS_KEY: num_partitions},
        state=RecordDict(),
        run_config={},
    )


def test_client_uses_shared_training_and_returns_only_delta_and_numeric_metrics(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    config = _config()
    images = torch.zeros((4, 1, 28, 28))
    labels = torch.arange(4) % 10
    dataset = TensorDataset(images, labels)
    bundle = DatasetBundle(
        clients={"client-00": dataset, "client-01": dataset},
        validation=dataset,
        test=dataset,
        manifest={"clients": {}},
    )
    expected_delta = np.linspace(0.0, 1.0, model_vector(build_model(2)).size)
    monkeypatch.setattr("tdaw_fl.flower.client_app._load_bundle", lambda *_args: bundle)
    monkeypatch.setattr(
        "tdaw_fl.flower.client_app.train_local",
        lambda *_args, **_kwargs: (
            expected_delta,
            TrainMetrics(loss=0.25, examples=4, duration_ms=1.5),
        ),
    )

    reply = train(_request(config), _context(partition_id=0, num_partitions=10))

    assert reply.metadata.src_node_id == 41
    np.testing.assert_array_equal(reply.content[ARRAYS_KEY].to_numpy_ndarrays()[0], expected_delta)
    metrics = reply.content[METRICS_KEY]
    assert metrics["num-examples"] == 4
    assert metrics["train-loss"] == 0.25
    phase_metrics = {
        "startup": metrics["node-startup-ms"],
        "training": metrics["node-training-ms"],
        "attack_injection": metrics["node-attack-injection-ms"],
        "serialization": metrics["node-serialization-ms"],
        "total": metrics["node-total-ms"],
    }
    assert all(isinstance(value, float) and value >= 0.0 for value in phase_metrics.values())
    assert phase_metrics["training"] == metrics["model-training-wall-ms"]
    assert phase_metrics["attack_injection"] == metrics["attack-injection-ms"]
    assert phase_metrics["total"] + 1e-6 >= sum(
        phase_metrics[name] for name in ("startup", "training", "attack_injection", "serialization")
    )
    assert PARTITION_ID_KEY not in metrics
    assert "client-id" not in metrics


def test_client_safe_config_omits_server_aggregation_policy() -> None:
    encoded = encode_client_config(_config())

    value = json.loads(encoded)
    assert "aggregation" not in value
    assert value["execution"] == {
        "device": "cpu",
        "emit_stdout_events": False,
        "mode": "flower-visible",
    }


def test_client_rejects_server_assignment_that_mismatches_supernode_config() -> None:
    with pytest.raises(ValueError, match="does not match this SuperNode partition-id"):
        train(_request(_config()), _context(partition_id=1))


def test_client_rejects_an_experiment_larger_than_the_node_capacity() -> None:
    with pytest.raises(ValueError, match="exceed this SuperNode deployment capacity"):
        train(_request(_config()), _context(partition_id=0, num_partitions=1))
