"""Flower ClientApp for manifest-assigned visible and SecAgg+ training."""

from __future__ import annotations

import time
from collections.abc import Sized
from dataclasses import dataclass
from functools import cache
from typing import cast

import flwr.compat.common.recorddict_compat as compat
import numpy as np
from flwr.app import (
    ArrayRecord,
    ConfigRecord,
    ConfigRecordValues,
    Context,
    Message,
    MessageType,
    MetricRecord,
    RecordDict,
)
from flwr.client.mod import secaggplus_mod
from flwr.clientapp import ClientApp
from flwr.clientapp.typing import ClientAppCallable
from flwr.common import Code, FitRes, Status, ndarrays_to_parameters, parameters_to_ndarrays
from flwr.common.secure_aggregation.secaggplus_constants import RECORD_KEY_CONFIGS

from ..attacks import (
    LabelFlipDataset,
    apply_update_attack,
    attack_is_active,
    select_malicious_clients,
)
from ..config import DataConfig, ExperimentConfig
from ..data import DatasetBundle, load_mnist_bundle
from ..experiment import resolve_device, set_global_determinism
from ..model import build_model, load_model_vector, train_local
from ..seeding import derived_seed
from .protocol import (
    ARRAYS_KEY,
    CONFIG_KEY,
    ENFORCE_NODE_CONFIG_KEY,
    METRICS_KEY,
    NODE_ATTACK_INJECTION_MS_KEY,
    NODE_SERIALIZATION_MS_KEY,
    NODE_STARTUP_MS_KEY,
    NODE_TOTAL_MS_KEY,
    NODE_TRAINING_MS_KEY,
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


def _secaggplus_when_requested(
    msg: Message,
    context: Context,
    call_next: ClientAppCallable,
) -> Message:
    """Apply Flower's official SecAgg+ mod only to protocol-stage messages."""
    if (
        msg.metadata.message_type == MessageType.TRAIN
        and msg.has_content()
        and RECORD_KEY_CONFIGS in msg.content.config_records
    ):
        return secaggplus_mod(msg, context, call_next)
    return call_next(msg, context)


@dataclass(frozen=True)
class _ClientTrainingResult:
    submitted_delta: np.ndarray
    sample_count: int
    train_loss: float
    examples_processed: int
    local_train_ms: float
    model_training_wall_ms: float
    attack_injection_ms: float
    startup_ms: float
    submitted_delta_serialization_ms: float


@app.train(mods=[_secaggplus_when_requested])
def train(msg: Message, context: Context) -> Message:
    """Train through either the visible-update or SecAgg+ FitRes boundary."""
    if RECORD_KEY_CONFIGS in msg.content.config_records:
        return _train_secaggplus(msg, context)
    return _train_visible(msg, context)


def _train_visible(msg: Message, context: Context) -> Message:
    """Train one server-assigned logical partition and return a flat model delta."""
    handler_started_at = time.perf_counter()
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
        node_num_partitions = context.node_config.get(NUM_PARTITIONS_KEY)
        if (
            isinstance(node_num_partitions, bool)
            or not isinstance(node_num_partitions, int)
            or node_num_partitions < num_partitions
        ):
            raise ValueError("experiment partitions exceed this SuperNode deployment capacity")

    base_vector = single_vector(arrays, label="global model")
    result = _train_partition(
        base_vector=base_vector,
        config=config,
        server_round=server_round,
        partition_id=partition_id,
        handler_started_at=handler_started_at,
    )
    serialization_started = time.perf_counter()
    submitted_delta_record = ArrayRecord([result.submitted_delta])
    serialization_ms = (
        result.submitted_delta_serialization_ms
        + (time.perf_counter() - serialization_started) * 1000.0
    )
    total_ms = (time.perf_counter() - handler_started_at) * 1000.0
    metrics = MetricRecord(
        {
            NUM_EXAMPLES_KEY: result.sample_count,
            "train-loss": result.train_loss,
            "examples-processed": result.examples_processed,
            "local-train-ms": result.local_train_ms,
            "model-training-wall-ms": result.model_training_wall_ms,
            "attack-injection-ms": result.attack_injection_ms,
            "submitted-update-l2-norm": float(np.linalg.norm(result.submitted_delta)),
            NODE_STARTUP_MS_KEY: result.startup_ms,
            NODE_TRAINING_MS_KEY: result.model_training_wall_ms,
            NODE_ATTACK_INJECTION_MS_KEY: result.attack_injection_ms,
            NODE_SERIALIZATION_MS_KEY: serialization_ms,
            NODE_TOTAL_MS_KEY: total_ms,
        }
    )
    content = RecordDict(
        {
            ARRAYS_KEY: submitted_delta_record,
            METRICS_KEY: metrics,
        }
    )
    return Message(content=content, reply_to=msg)


def _train_secaggplus(msg: Message, context: Context) -> Message:
    """Return a full local model through Flower's legacy-compatible SecAgg+ record."""
    handler_started_at = time.perf_counter()
    fitins = compat.recorddict_to_fitins(msg.content, keep_input=True)
    config_record = ConfigRecord(
        {key: cast(ConfigRecordValues, value) for key, value in fitins.config.items()}
    )
    config = decode_client_config(config_record)
    if config.execution.mode != "flower-secaggplus":
        raise ValueError("SecAgg+ protocol message requires execution.mode='flower-secaggplus'")
    server_round = require_config_integer(config_record, SERVER_ROUND_KEY, minimum=1)
    num_partitions = require_config_integer(config_record, NUM_PARTITIONS_KEY, minimum=2)
    partition_id = _node_config_integer(context, PARTITION_ID_KEY, minimum=0)
    node_num_partitions = _node_config_integer(context, NUM_PARTITIONS_KEY, minimum=2)
    if (
        num_partitions != config.data.num_clients
        or node_num_partitions < num_partitions
        or partition_id >= num_partitions
    ):
        raise ValueError("SuperNode partition is inconsistent with SecAgg+ experiment config")

    arrays = parameters_to_ndarrays(fitins.parameters)
    if len(arrays) != 1:
        raise ValueError("SecAgg+ global model must contain exactly one parameter vector")
    base_vector = np.ascontiguousarray(arrays[0], dtype=np.float64)
    if base_vector.ndim != 1 or base_vector.size == 0 or not np.isfinite(base_vector).all():
        raise ValueError("SecAgg+ global model must be a finite non-empty vector")

    result = _train_partition(
        base_vector=base_vector,
        config=config,
        server_round=server_round,
        partition_id=partition_id,
        handler_started_at=handler_started_at,
    )
    updated_model = np.ascontiguousarray(base_vector + result.submitted_delta, dtype=np.float64)
    fitres = FitRes(
        status=Status(code=Code.OK, message="ok"),
        parameters=ndarrays_to_parameters([updated_model]),
        num_examples=result.sample_count,
        metrics={},
    )
    return Message(content=compat.fitres_to_recorddict(fitres, keep_input=True), reply_to=msg)


def _train_partition(
    *,
    base_vector: np.ndarray,
    config: ExperimentConfig,
    server_round: int,
    partition_id: int,
    handler_started_at: float,
) -> _ClientTrainingResult:
    client_id = f"client-{partition_id:02d}"
    bundle = _load_bundle(config.data, config.run.seed)
    if client_id not in bundle.clients:
        raise ValueError(f"assigned partition is absent from the data manifest: {client_id}")

    device = resolve_device(config.execution.device)
    model = build_model(config.model.hidden_dim).to(device)
    load_model_vector(model, base_vector, device)

    all_client_ids = [f"client-{index:02d}" for index in range(config.data.num_clients)]
    malicious_clients = select_malicious_clients(
        all_client_ids,
        config.attack.fraction,
        derived_seed(config.run.seed, "malicious-selection"),
    )
    attack_active = client_id in malicious_clients and attack_is_active(config.attack, server_round)
    training_dataset = bundle.clients[client_id]
    if attack_active and config.attack.kind == "label_flip":
        training_dataset = LabelFlipDataset(training_dataset, config.attack.label_shift)

    local_seed = derived_seed(config.run.seed, "local-train", server_round, client_id)
    set_global_determinism(local_seed)
    training_started = time.perf_counter()
    startup_ms = (training_started - handler_started_at) * 1000.0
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
    serialization_started = time.perf_counter()
    normalized_delta = np.ascontiguousarray(submitted_delta, dtype=np.float64)
    submitted_delta_serialization_ms = (time.perf_counter() - serialization_started) * 1000.0
    return _ClientTrainingResult(
        submitted_delta=normalized_delta,
        sample_count=len(cast(Sized, training_dataset)),
        train_loss=train_metrics.loss,
        examples_processed=train_metrics.examples,
        local_train_ms=train_metrics.duration_ms,
        model_training_wall_ms=model_training_wall_ms,
        attack_injection_ms=attack_injection_ms,
        startup_ms=startup_ms,
        submitted_delta_serialization_ms=submitted_delta_serialization_ms,
    )


def _node_config_integer(context: Context, key: str, *, minimum: int) -> int:
    value = context.node_config.get(key)
    if isinstance(value, bool) or not isinstance(value, int) or value < minimum:
        raise ValueError(f"node_config {key} must be an integer >= {minimum}")
    return value


def build_client_app() -> object:
    """Return the module-level app for callers that prefer a factory boundary."""
    return app
