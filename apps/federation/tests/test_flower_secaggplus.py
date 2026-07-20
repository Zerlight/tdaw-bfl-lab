from __future__ import annotations

import copy
import json
import math
import time
from collections.abc import Iterable
from pathlib import Path

import flwr.compat.common.recorddict_compat as compat
import numpy as np
import pytest
import torch
from flwr.app import ArrayRecord, ConfigRecord, Context, Message, RecordDict
from flwr.common import FitIns, ndarrays_to_parameters, parameters_to_ndarrays
from flwr.serverapp import Grid
from flwr.supercore.run import Run
from torch.utils.data import TensorDataset

from tdaw_fl.artifacts import verify_run_artifacts
from tdaw_fl.config import ExperimentConfig
from tdaw_fl.data import DatasetBundle
from tdaw_fl.events import hash_json
from tdaw_fl.experiment import sample_clients
from tdaw_fl.flower.client_app import _train_secaggplus
from tdaw_fl.flower.client_app import app as client_app
from tdaw_fl.flower.identity import ManifestClientIdentity, RunIdentityResolver
from tdaw_fl.flower.protocol import (
    CLIENT_CONFIG_JSON_KEY,
    NUM_PARTITIONS_KEY,
    PARTITION_ID_KEY,
    SERVER_ROUND_KEY,
    encode_client_config,
)
from tdaw_fl.flower.run_registry import PROJECT_RUN_ID_KEY, RUN_REGISTRY_ENV
from tdaw_fl.flower.secaggplus import AggregateOnlyFedAvg, flower_record_payload_bytes
from tdaw_fl.flower.secaggplus_server import _validate_secaggplus_manifest_weights
from tdaw_fl.flower.server_app import main
from tdaw_fl.model import TrainMetrics, build_model, model_vector

RUN_ID = "76ea8267-2663-413c-890e-d3c206e3b168"
FLOWER_RUN_ID = (1 << 53) + 1
EVENT_SCHEMA = Path(__file__).parents[3] / "schemas" / "event.schema.json"


class InProcessSecAggPlusGrid(Grid):
    """Persistent-client Grid harness for all four SecAgg+ protocol stages."""

    def __init__(self, node_ids: Iterable[int]) -> None:
        self._node_ids = tuple(sorted(node_ids))
        self._run = Run.create_empty(91)
        self._contexts = {
            node_id: Context(
                run_id=91,
                node_id=node_id,
                node_config={
                    PARTITION_ID_KEY: partition_id,
                    NUM_PARTITIONS_KEY: len(self._node_ids),
                },
                state=RecordDict(),
                run_config={},
            )
            for partition_id, node_id in enumerate(self._node_ids)
        }

    def set_run(self, run: Run) -> None:
        self._run = run

    @property
    def run(self) -> Run:
        return self._run

    def create_message(
        self,
        content: RecordDict,
        message_type: str,
        dst_node_id: int,
        group_id: str,
        ttl: float | None = None,
    ) -> Message:
        return Message(
            content=content,
            message_type=message_type,
            dst_node_id=dst_node_id,
            group_id=group_id,
            ttl=ttl,
        )

    def get_node_ids(self) -> Iterable[int]:
        return self._node_ids

    def push_messages(self, messages: Iterable[Message]) -> Iterable[str]:
        raise NotImplementedError("the in-process harness uses send_and_receive")

    def pull_messages(self, message_ids: Iterable[str]) -> Iterable[Message]:
        raise NotImplementedError("the in-process harness uses send_and_receive")

    def send_and_receive(
        self,
        messages: Iterable[Message],
        *,
        timeout: float | None = None,
    ) -> Iterable[Message]:
        del timeout
        return [
            client_app(copy.deepcopy(request), self._contexts[request.metadata.dst_node_id])
            for request in messages
        ]


def _secure_config(
    *,
    hidden_dim: int = 2,
    num_clients: int = 3,
    client_fraction: float = 1.0,
) -> ExperimentConfig:
    return ExperimentConfig.from_mapping(
        {
            "run": {"name": "secaggplus-test", "seed": 29},
            "model": {"hidden_dim": hidden_dim},
            "data": {
                "num_clients": num_clients,
                "validation_size": 2,
                "min_client_samples": 1,
            },
            "training": {
                "rounds": 1,
                "client_fraction": client_fraction,
                "local_epochs": 1,
                "batch_size": 2,
                "learning_rate": 0.01,
            },
            "aggregation": {"method": "fedavg", "server_validation": False},
            "attack": {"kind": "none", "fraction": 0.0},
            "execution": {
                "mode": "flower-secaggplus",
                "device": "cpu",
                "emit_stdout_events": False,
            },
            "secaggplus": {
                "num_shares": 3,
                "reconstruction_threshold": 2,
                "max_weight": 9000.0,
                "clipping_range": 8.0,
                "quantization_range": 4194304,
                "modulus_range": 4294967296,
                "timeout_seconds": 120.0,
            },
        }
    )


def _bundle(num_clients: int = 3) -> DatasetBundle:
    generator = torch.Generator().manual_seed(29)
    sample_count = num_clients * 3 + 2
    images = torch.rand((sample_count, 1, 28, 28), generator=generator)
    labels = torch.arange(sample_count) % 10
    clients = {
        f"client-{partition_id:02d}": TensorDataset(
            images[partition_id * 3 : (partition_id + 1) * 3],
            labels[partition_id * 3 : (partition_id + 1) * 3],
        )
        for partition_id in range(num_clients)
    }
    manifest_without_hash = {
        "schema_version": "1.0.0",
        "dataset": "synthetic",
        "clients": {
            client_id: {"sample_count": len(dataset)} for client_id, dataset in clients.items()
        },
    }
    return DatasetBundle(
        clients=clients,
        validation=TensorDataset(images[-2:-1], labels[-2:-1]),
        test=TensorDataset(images[-1:], labels[-1:]),
        manifest={
            **manifest_without_hash,
            "manifest_sha256": hash_json(manifest_without_hash),
        },
    )


class _LegacyClient:
    def __init__(self, node_id: int) -> None:
        self.node_id = node_id


class _LegacyClientManager:
    def __init__(self, node_ids: Iterable[int]) -> None:
        self._clients = {
            str(index): _LegacyClient(node_id) for index, node_id in enumerate(node_ids)
        }

    def all(self) -> dict[str, _LegacyClient]:
        return self._clients


def test_secaggplus_client_returns_only_full_model_and_sample_count(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    config = _secure_config()
    bundle = _bundle()
    base_vector = model_vector(build_model(config.model.hidden_dim))
    expected_delta = np.linspace(0.0, 0.01, base_vector.size)
    monkeypatch.setattr("tdaw_fl.flower.client_app._load_bundle", lambda *_args: bundle)
    monkeypatch.setattr(
        "tdaw_fl.flower.client_app.train_local",
        lambda *_args, **_kwargs: (
            expected_delta,
            TrainMetrics(loss=0.25, examples=3, duration_ms=1.5),
        ),
    )
    fitins = FitIns(
        parameters=ndarrays_to_parameters([base_vector]),
        config={
            CLIENT_CONFIG_JSON_KEY: encode_client_config(config),
            SERVER_ROUND_KEY: 1,
            NUM_PARTITIONS_KEY: 3,
        },
    )
    request = Message(
        content=compat.fitins_to_recorddict(fitins, keep_input=True),
        dst_node_id=41,
        message_type="train",
    )
    context = Context(
        run_id=1,
        node_id=41,
        node_config={PARTITION_ID_KEY: 0, NUM_PARTITIONS_KEY: 10},
        state=RecordDict(),
        run_config={},
    )

    reply = _train_secaggplus(request, context)
    fitres = compat.recorddict_to_fitres(reply.content, keep_input=True)

    assert fitres.num_examples == 3
    assert fitres.metrics == {}
    np.testing.assert_allclose(
        parameters_to_ndarrays(fitres.parameters)[0],
        base_vector + expected_delta,
    )


def test_record_payload_measurement_matches_flower_message_size_mod() -> None:
    message = Message(
        content=RecordDict(
            {
                "arrays": ArrayRecord([np.arange(4, dtype=np.float64)]),
                "config": ConfigRecord({"key": b"value"}),
            }
        ),
        dst_node_id=1,
        message_type="train",
    )

    assert flower_record_payload_bytes(message) == sum(
        record.count_bytes() for record in message.content.values()
    )


def test_record_payload_measurement_counts_empty_config_list_key() -> None:
    non_empty = ConfigRecord({"active_nids": [503, 301, 407]})
    message = Message(
        content=RecordDict(
            {
                "config": ConfigRecord(
                    {
                        "active_nids": [503, 301, 407],
                        "dead_nids": [],
                    }
                )
            }
        ),
        dst_node_id=1,
        message_type="train",
    )

    assert flower_record_payload_bytes(message) == (non_empty.count_bytes() + len("dead_nids"))


def test_secaggplus_selection_matches_shared_manifest_sampling_across_registration_order() -> None:
    config = _secure_config(num_clients=5, client_fraction=0.6)
    identities = tuple(
        ManifestClientIdentity(node_id, partition_id, f"client-{partition_id:02d}")
        for partition_id, node_id in enumerate((503, 101, 407, 211, 809))
    )
    resolver = RunIdentityResolver(identities)
    parameters = ndarrays_to_parameters([np.arange(4, dtype=np.float64)])
    callback_times: list[float] = []

    def strategy() -> AggregateOnlyFedAvg:
        return AggregateOnlyFedAvg(
            config=config,
            initial_parameters=parameters,
            evaluate_fn=lambda *_args: None,
            identity_resolver=resolver,
            round_configured_callback=(
                lambda _round, _base, _count, started_at: callback_times.append(started_at)
            ),
        )

    expected_client_ids = sample_clients(
        [identity.client_id for identity in identities],
        config.clients_per_round,
        config.run.seed,
        1,
    )
    expected_node_ids = {
        identity.observed_node_id
        for identity in identities
        if identity.client_id in expected_client_ids
    }

    before = time.perf_counter()
    first = strategy().configure_fit(
        1,
        parameters,
        _LegacyClientManager([*(identity.observed_node_id for identity in identities), 901, 902]),  # type: ignore[arg-type]
    )
    second = strategy().configure_fit(
        1,
        parameters,
        _LegacyClientManager(
            [*(identity.observed_node_id for identity in reversed(identities)), 902, 901]
        ),  # type: ignore[arg-type]
    )

    assert {client.node_id for client, _ in first} == expected_node_ids
    assert {client.node_id for client, _ in second} == expected_node_ids
    assert len(callback_times) == 2
    assert all(before <= started_at <= time.perf_counter() for started_at in callback_times)


def test_secaggplus_rejects_manifest_weights_that_quantize_to_zero() -> None:
    raw = _secure_config().to_dict()
    raw["secaggplus"]["max_weight"] = 10**20
    config = ExperimentConfig.from_mapping(raw)

    with pytest.raises(ValueError, match=r"would quantize|quantized_weight=0"):
        _validate_secaggplus_manifest_weights(config, _bundle())


@pytest.mark.parametrize(
    ("num_clients", "client_fraction"),
    [(3, 1.0), (5, 0.6)],
)
def test_secaggplus_server_emits_only_aggregate_observations(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    num_clients: int,
    client_fraction: float,
) -> None:
    bundle = _bundle(num_clients)
    monkeypatch.setattr(
        "tdaw_fl.flower.secaggplus_server.load_mnist_bundle",
        lambda *_args: bundle,
    )
    monkeypatch.setattr("tdaw_fl.flower.client_app._load_bundle", lambda *_args: bundle)

    registry = tmp_path / "registry"
    artifacts = tmp_path / "artifacts"
    registry.mkdir()
    artifacts.mkdir()
    registration = {
        "schema_version": "1.0.0",
        "project_run_id": RUN_ID,
        "artifact_path": str(artifacts / RUN_ID),
        "experiment_config": _secure_config(
            num_clients=num_clients,
            client_fraction=client_fraction,
        ).to_dict(),
        "identity_mode": "simulation-assigned",
        "nodes": None,
        "deployment": {"runtime": "in-process-test"},
    }
    (registry / f"{RUN_ID}.json").write_text(json.dumps(registration), encoding="utf-8")
    monkeypatch.setenv(RUN_REGISTRY_ENV, str(registry))
    context = Context(
        run_id=FLOWER_RUN_ID,
        node_id=0,
        node_config={},
        state=RecordDict(),
        run_config={PROJECT_RUN_ID_KEY: RUN_ID},
    )

    main(InProcessSecAggPlusGrid([503, 301, 407, 211, 809][:num_clients]), context)

    run_dir = artifacts / RUN_ID
    summary = json.loads((run_dir / "summary.json").read_text(encoding="utf-8"))
    environment = json.loads((run_dir / "environment.json").read_text(encoding="utf-8"))
    events = [
        json.loads(line)
        for line in (run_dir / "events.jsonl").read_text(encoding="utf-8").splitlines()
    ]
    event_types = [event["event_type"] for event in events]
    started = next(event for event in events if event["event_type"] == "run_started")
    aggregate = next(event for event in events if event["event_type"] == "round_aggregated")
    payload = aggregate["payload"]

    assert summary["status"] == "completed"
    assert summary["observability"] == "aggregate_only"
    assert summary["flower"]["run_id"] == str(FLOWER_RUN_ID)
    assert environment["flower"]["flower_run_id"] == str(FLOWER_RUN_ID)
    assert "malicious_client_ids" not in summary
    assert not (run_dir / "malicious-clients.json").exists()
    assert (run_dir / "malicious-clients.private.json").is_file()
    assert "client_decision" not in event_types
    assert not any("node_timing" in event["payload"] for event in events)
    assert "node_timing" not in json.dumps(summary)
    assert started["payload"]["observability"] == "aggregate_only"
    assert started["payload"]["flower_run_id"] == str(FLOWER_RUN_ID)
    assert started["payload"]["secure_aggregation"]["protocol"] == "SecAgg+"
    assert payload["observability"] == "aggregate_only"
    assert payload["aggregation_backend"] == "flower_secaggplus"
    for unavailable in (
        "accepted_count",
        "rejected_count",
        "used_fallback",
        "detector",
        "oracle_honest_mean_distance",
    ):
        assert unavailable not in payload

    secure = payload["secure_aggregation"]
    assert secure["sampled_client_count"] == 3
    assert secure["contributing_client_count"] == 3
    assert secure["dropout_count"] == 0
    communication = secure["communication"]
    assert communication["measurement"] == "flower_record_count_bytes"
    assert communication["transport_framing_included"] is False
    assert communication["protocol_payload_bytes_total"] == (
        communication["protocol_payload_bytes_sent"]
        + communication["protocol_payload_bytes_received"]
    )
    assert communication["payload_overhead_bytes"] == (
        communication["protocol_payload_bytes_total"]
        - communication["baseline_model_payload_bytes"]
    )
    assert math.isfinite(communication["payload_overhead_ratio"])
    assert payload["timing_ms"]["aggregation_wall"] == payload["timing_ms"]["secaggplus_protocol"]
    verify_run_artifacts(run_dir, EVENT_SCHEMA)
