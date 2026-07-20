from __future__ import annotations

import json
from collections.abc import Iterable
from pathlib import Path

import pytest
import torch
from flwr.app import Context, Message, MetricRecord, RecordDict
from torch.utils.data import TensorDataset

from tdaw_fl.artifacts import verify_run_artifacts
from tdaw_fl.data import DatasetBundle
from tdaw_fl.events import hash_json
from tdaw_fl.flower.client_app import train
from tdaw_fl.flower.protocol import NUM_PARTITIONS_KEY, PARTITION_ID_KEY
from tdaw_fl.flower.run_recorder import _client_reported_node_timing
from tdaw_fl.flower.run_registry import PROJECT_RUN_ID_KEY, RUN_REGISTRY_ENV
from tdaw_fl.flower.server_app import main
from tdaw_fl.model import build_model, model_vector

RUN_ID = "4d526f86-3cf7-48d2-b28f-b063aa749c10"
FLOWER_RUN_ID = (1 << 53) + 1


class InProcessFlowerGrid:
    """Small Message-runtime harness for ServerApp/ClientApp integration."""

    def __init__(self, node_ids: Iterable[int]) -> None:
        self._node_ids = tuple(node_ids)

    def get_node_ids(self) -> Iterable[int]:
        return self._node_ids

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

    def send_and_receive(
        self,
        messages: Iterable[Message],
        timeout: float | None = None,
    ) -> list[Message]:
        del timeout
        replies: list[Message] = []
        sorted_nodes = sorted(self._node_ids)
        for request in messages:
            partition_id = sorted_nodes.index(request.metadata.dst_node_id)
            client_context = Context(
                run_id=91,
                node_id=request.metadata.dst_node_id,
                node_config={
                    PARTITION_ID_KEY: partition_id,
                    NUM_PARTITIONS_KEY: len(sorted_nodes),
                },
                state=RecordDict(),
                run_config={},
            )
            replies.append(train(request, client_context))
        return replies


def test_rejects_client_timing_whose_total_does_not_contain_leaf_phases() -> None:
    metrics = MetricRecord(
        {
            "node-startup-ms": 1.0,
            "node-training-ms": 5.0,
            "node-attack-injection-ms": 0.25,
            "node-serialization-ms": 0.5,
            "node-total-ms": 6.5,
        }
    )

    with pytest.raises(ValueError, match="total must contain the four leaf phases"):
        _client_reported_node_timing(metrics)


def test_small_flower_message_simulation_completes_with_shared_client_runtime(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    generator = torch.Generator().manual_seed(29)
    images = torch.rand((12, 1, 28, 28), generator=generator)
    labels = torch.arange(12) % 10
    manifest_without_hash = {
        "schema_version": "1.0.0",
        "dataset": "synthetic",
        "clients": {
            "client-00": {"sample_count": 4},
            "client-01": {"sample_count": 4},
        },
    }
    bundle = DatasetBundle(
        clients={
            "client-00": TensorDataset(images[:4], labels[:4]),
            "client-01": TensorDataset(images[4:8], labels[4:8]),
        },
        validation=TensorDataset(images[8:10], labels[8:10]),
        test=TensorDataset(images[10:], labels[10:]),
        manifest={
            **manifest_without_hash,
            "manifest_sha256": hash_json(manifest_without_hash),
        },
    )
    monkeypatch.setattr("tdaw_fl.flower.server_app.load_mnist_bundle", lambda *_args: bundle)
    monkeypatch.setattr("tdaw_fl.flower.client_app._load_bundle", lambda *_args: bundle)

    registry = tmp_path / "registry"
    artifacts = tmp_path / "artifacts"
    registry.mkdir()
    artifacts.mkdir()
    registration = {
        "schema_version": "1.0.0",
        "project_run_id": RUN_ID,
        "artifact_path": str(artifacts / RUN_ID),
        "experiment_config": {
            "run": {"name": "flower-in-process", "seed": 29},
            "model": {"hidden_dim": 4},
            "data": {
                "num_clients": 2,
                "validation_size": 2,
                "min_client_samples": 1,
            },
            "training": {
                "rounds": 1,
                "client_fraction": 1.0,
                "local_epochs": 1,
                "batch_size": 2,
                "learning_rate": 0.01,
            },
            "aggregation": {"method": "fedavg", "server_validation": False},
            "attack": {"kind": "none", "fraction": 0.0},
            "execution": {
                "mode": "flower-visible",
                "device": "cpu",
                "emit_stdout_events": False,
            },
        },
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

    main(InProcessFlowerGrid([502, 301]), context)  # type: ignore[arg-type]

    run_dir = artifacts / RUN_ID
    summary = json.loads((run_dir / "summary.json").read_text(encoding="utf-8"))
    environment = json.loads((run_dir / "environment.json").read_text(encoding="utf-8"))
    events = [
        json.loads(line)
        for line in (run_dir / "events.jsonl").read_text(encoding="utf-8").splitlines()
    ]
    node_manifest = json.loads((run_dir / "flower-node-manifest.json").read_text(encoding="utf-8"))

    assert summary["status"] == "completed"
    assert summary["mode"] == "flower-visible"
    assert summary["flower"]["run_id"] == str(FLOWER_RUN_ID)
    assert environment["flower"]["flower_run_id"] == str(FLOWER_RUN_ID)
    assert len(summary["rounds"]) == 1
    expected_model_bytes = model_vector(build_model(4)).nbytes
    assert summary["rounds"][0]["approximate_communication_bytes"] == (2 * 2 * expected_model_bytes)
    assert events[0]["event_type"] == "run_started"
    assert events[0]["payload"]["flower_run_id"] == str(FLOWER_RUN_ID)
    assert events[-1]["event_type"] == "run_completed"
    assert sum(event["event_type"] == "client_decision" for event in events) == 2
    decisions = [event for event in events if event["event_type"] == "client_decision"]
    client_totals = []
    for decision in decisions:
        node_timing = decision["payload"]["node_timing"]
        assert node_timing["source"] == "client_reported"
        assert set(node_timing["phases_ms"]) == {
            "startup",
            "training",
            "attack_injection",
            "serialization",
            "total",
        }
        assert all(value >= 0.0 for value in node_timing["phases_ms"].values())
        assert node_timing["phases_ms"]["total"] + 1e-6 >= sum(
            node_timing["phases_ms"][name]
            for name in ("startup", "training", "attack_injection", "serialization")
        )
        client_totals.append(node_timing["phases_ms"]["total"])
    aggregate = next(event for event in events if event["event_type"] == "round_aggregated")
    timing_ms = aggregate["payload"]["timing_ms"]
    assert timing_ms["flower_client_total_max"] == pytest.approx(max(client_totals))
    assert timing_ms["flower_transport_and_scheduling_residual"] == pytest.approx(
        max(
            0.0,
            timing_ms["flower_round_through_aggregation"]
            - timing_ms["flower_client_total_max"]
            - timing_ms["server_validation"]
            - timing_ms["aggregation_wall"],
        )
    )
    assert [node["observed_node_id"] for node in node_manifest["nodes"]] == ["301", "502"]
    verify_run_artifacts(run_dir, Path("schemas/event.schema.json"))
