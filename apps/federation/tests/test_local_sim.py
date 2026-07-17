from __future__ import annotations

import json
from pathlib import Path

import torch
from torch.utils.data import TensorDataset

from tdaw_fl.config import ExperimentConfig
from tdaw_fl.data import DatasetBundle
from tdaw_fl.local_sim import _run_experiment


def test_local_fedavg_run_writes_events_and_summary(tmp_path: Path, monkeypatch) -> None:
    generator = torch.Generator().manual_seed(17)
    images = torch.rand((24, 1, 28, 28), generator=generator)
    labels = torch.arange(24) % 10
    clients = {
        "client-00": TensorDataset(images[:8], labels[:8]),
        "client-01": TensorDataset(images[8:16], labels[8:16]),
    }
    bundle = DatasetBundle(
        clients=clients,
        validation=TensorDataset(images[16:20], labels[16:20]),
        test=TensorDataset(images[20:], labels[20:]),
        manifest={"manifest_sha256": "synthetic-manifest", "clients": {}},
    )
    monkeypatch.setattr("tdaw_fl.local_sim.load_mnist_bundle", lambda _config, _seed: bundle)

    config = ExperimentConfig.from_mapping(
        {
            "run": {"name": "synthetic", "seed": 9, "output_dir": str(tmp_path)},
            "model": {"kind": "mlp_mnist", "hidden_dim": 8},
            "data": {
                "num_clients": 2,
                "validation_size": 4,
                "min_client_samples": 1,
            },
            "training": {
                "rounds": 2,
                "client_fraction": 1.0,
                "local_epochs": 1,
                "batch_size": 4,
                "learning_rate": 0.01,
            },
            "aggregation": {"method": "fedavg", "server_validation": False},
            "attack": {"kind": "none", "fraction": 0.0},
            "execution": {
                "mode": "local-research",
                "device": "cpu",
                "emit_stdout_events": False,
            },
        }
    )

    run_dir = _run_experiment(config)
    summary = json.loads((run_dir / "summary.json").read_text(encoding="utf-8"))
    events = [json.loads(line) for line in (run_dir / "events.jsonl").read_text().splitlines()]

    assert summary["status"] == "completed"
    assert len(summary["rounds"]) == 2
    assert events[0]["event_type"] == "run_started"
    assert events[-1]["event_type"] == "run_completed"
    assert sum(event["event_type"] == "client_decision" for event in events) == 4
    assert not any(
        "aggregate" in event["payload"]
        for event in events
        if event["event_type"] == "client_decision"
    )
