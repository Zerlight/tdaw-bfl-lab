"""Flower ClientApp for manifest-assigned visible model updates."""

from __future__ import annotations

import time
from collections.abc import Sized
from functools import cache
from typing import cast

import numpy as np
from flwr.app import ArrayRecord, ConfigRecord, Context, Message, MetricRecord, RecordDict
from flwr.clientapp import ClientApp

from ..attacks import (
    LabelFlipDataset,
    apply_update_attack,
    attack_is_active,
    select_malicious_clients,
)
from ..config import DataConfig
from ..data import DatasetBundle, load_mnist_bundle
from ..experiment import resolve_device, set_global_determinism
from ..model import build_model, load_model_vector, train_local
from ..seeding import derived_seed
from .protocol import (
    ARRAYS_KEY,
    CONFIG_KEY,
    ENFORCE_NODE_CONFIG_KEY,
    METRICS_KEY,
    NUM_EXAMPLES_KEY,
    NUM_PARTITIONS_KEY,
    PARTITION_ID_KEY,
    SERVER_ROUND_KEY,
    decode_client_config,
    require_config_integer,
    single_vector,
)

app = ClientApp()


@cache
def _load_bundle(config: DataConfig, seed: int) -> DatasetBundle:
    return load_mnist_bundle(config, seed)


@app.train()
def train(msg: Message, context: Context) -> Message:
    """Train one server-assigned logical partition and return a flat model delta."""
    arrays = msg.content.get(ARRAYS_KEY)
    config_record = msg.content.get(CONFIG_KEY)
    if not isinstance(arrays, ArrayRecord):
        raise ValueError(f"{ARRAYS_KEY} must be an ArrayRecord")
    if not isinstance(config_record, ConfigRecord):
        raise ValueError(f"{CONFIG_KEY} must be a ConfigRecord")

    config = decode_client_config(config_record)
    server_round = require_config_integer(config_record, SERVER_ROUND_KEY, minimum=1)
    partition_id = require_config_integer(config_record, PARTITION_ID_KEY, minimum=0)
    num_partitions = require_config_integer(config_record, NUM_PARTITIONS_KEY, minimum=2)
    if num_partitions != config.data.num_clients or partition_id >= num_partitions:
        raise ValueError("server-assigned partition is inconsistent with experiment data config")

    enforce_node_config = config_record.get(ENFORCE_NODE_CONFIG_KEY)
    if not isinstance(enforce_node_config, bool):
        raise ValueError(f"{ENFORCE_NODE_CONFIG_KEY} must be a boolean")
    if enforce_node_config:
        if context.node_config.get(PARTITION_ID_KEY) != partition_id:
            raise ValueError("server assignment does not match this SuperNode partition-id")
        if context.node_config.get(NUM_PARTITIONS_KEY) != num_partitions:
            raise ValueError("server assignment does not match this SuperNode num-partitions")

    client_id = f"client-{partition_id:02d}"
    bundle = _load_bundle(config.data, config.run.seed)
    if client_id not in bundle.clients:
        raise ValueError(f"assigned partition is absent from the data manifest: {client_id}")

    base_vector = single_vector(arrays, label="global model")
    device = resolve_device(config.execution.device)
    model = build_model(config.model.hidden_dim).to(device)
    load_model_vector(model, base_vector, device)

    all_client_ids = [f"client-{index:02d}" for index in range(num_partitions)]
    malicious_clients = select_malicious_clients(
        all_client_ids,
        config.attack.fraction,
        derived_seed(config.run.seed, "malicious-selection"),
    )
    attack_active = client_id in malicious_clients and attack_is_active(
        config.attack, server_round
    )
    training_dataset = bundle.clients[client_id]
    if attack_active and config.attack.kind == "label_flip":
        training_dataset = LabelFlipDataset(training_dataset, config.attack.label_shift)

    local_seed = derived_seed(config.run.seed, "local-train", server_round, client_id)
    set_global_determinism(local_seed)
    training_started = time.perf_counter()
    honest_delta, train_metrics = train_local(
        model,
        training_dataset,
        device=device,
        epochs=config.training.local_epochs,
        batch_size=config.training.batch_size,
        learning_rate=config.training.learning_rate,
        seed=local_seed,
    )
    model_training_wall_ms = (time.perf_counter() - training_started) * 1000.0

    attack_started = time.perf_counter()
    submitted_delta = honest_delta
    if attack_active and config.attack.kind != "label_flip":
        attack_rng = np.random.default_rng(
            derived_seed(config.run.seed, "attack", server_round, client_id)
        )
        submitted_delta = apply_update_attack(honest_delta, config.attack, attack_rng)
    attack_injection_ms = (time.perf_counter() - attack_started) * 1000.0

    metrics = MetricRecord(
        {
            NUM_EXAMPLES_KEY: len(cast(Sized, training_dataset)),
            "train-loss": train_metrics.loss,
            "examples-processed": train_metrics.examples,
            "local-train-ms": train_metrics.duration_ms,
            "model-training-wall-ms": model_training_wall_ms,
            "attack-injection-ms": attack_injection_ms,
            "submitted-update-l2-norm": float(np.linalg.norm(submitted_delta)),
        }
    )
    content = RecordDict(
        {
            ARRAYS_KEY: ArrayRecord([np.ascontiguousarray(submitted_delta, dtype=np.float64)]),
            METRICS_KEY: metrics,
        }
    )
    return Message(content=content, reply_to=msg)


def build_client_app() -> object:
    """Return the module-level app for callers that prefer a factory boundary."""
    return app
