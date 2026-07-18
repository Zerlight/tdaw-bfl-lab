from __future__ import annotations

import json
import uuid
from pathlib import Path

import numpy as np
import pytest
import torch
from torch.utils.data import TensorDataset

from tdaw_fl.config import ExperimentConfig
from tdaw_fl.data import DatasetBundle
from tdaw_fl.experiment import (
    resolve_experiment_config,
    sample_clients,
    weighted_honest_mean,
)
from tdaw_fl.local_sim import _raise_if_control_stop_requested, _run_experiment
from tdaw_fl.model import build_model, model_vector
from tdaw_fl.visible import _tdaw_state_inputs


def test_subset_client_selection_is_deterministic_per_round() -> None:
    client_ids = [f"client-{index:02d}" for index in range(10)]

    first = sample_clients(client_ids, count=4, seed=123, round_number=2)
    repeated = sample_clients(client_ids, count=4, seed=123, round_number=2)
    next_round = sample_clients(client_ids, count=4, seed=123, round_number=3)

    assert first == repeated
    assert len(first) == len(set(first)) == 4
    assert first != next_round


def test_controlled_runner_honors_artifact_scoped_stop_request(tmp_path: Path) -> None:
    _raise_if_control_stop_requested(tmp_path, controlled_run=True)
    (tmp_path / ".control-stop-request").write_text("stop\n", encoding="utf-8")

    with pytest.raises(InterruptedError, match="control API requested"):
        _raise_if_control_stop_requested(tmp_path, controlled_run=True)

    _raise_if_control_stop_requested(tmp_path, controlled_run=False)


def test_controlled_local_fedavg_run_writes_only_to_assigned_directory(
    tmp_path: Path, monkeypatch
) -> None:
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

    run_id = str(uuid.uuid4())
    assigned_run_dir = tmp_path / run_id
    assigned_run_dir.mkdir()
    run_dir = _run_experiment(
        config,
        run_id=run_id,
        artifact_path=assigned_run_dir,
    )
    summary = json.loads((run_dir / "summary.json").read_text(encoding="utf-8"))
    resolved = json.loads((run_dir / "resolved-config.json").read_text(encoding="utf-8"))
    events = [json.loads(line) for line in (run_dir / "events.jsonl").read_text().splitlines()]

    assert summary["status"] == "completed"
    assert run_dir == assigned_run_dir.resolve()
    assert summary["run_id"] == run_id
    assert resolved["run"]["output_dir"] == str(run_dir)
    assert len(summary["rounds"]) == 2
    assert (run_dir / "resolved-config.json").is_file()
    assert summary["aggregation_variant"] is None
    assert summary["rounds"][0]["aggregation_backend"] == "numpy"
    assert summary["rounds"][0]["detector"]["tpr"] is None
    assert summary["rounds"][0]["detector"]["honest_rejection_rate"] == 0.0
    assert summary["rounds"][0]["detector"]["low_weight_threshold"] == 0.01
    assert np.isclose(summary["rounds"][0]["oracle_honest_mean_distance"], 0.0)
    expected_model_bytes = model_vector(build_model(8)).nbytes
    assert summary["rounds"][0]["approximate_communication_bytes"] == (2 * 2 * expected_model_bytes)
    assert {
        "model_training",
        "server_validation",
        "python_array_conversion",
        "baseline_aggregation",
        "baseline_total_wall",
        "aggregation_wall",
        "round_wall",
    } <= summary["rounds"][0]["timing_ms"].keys()
    assert events[0]["event_type"] == "run_started"
    assert events[-1]["event_type"] == "run_completed"
    assert {event["schema_version"] for event in events} == {"2.0.0"}
    assert sum(event["event_type"] == "client_decision" for event in events) == 4
    assert not any(
        "aggregate" in event["payload"]
        for event in events
        if event["event_type"] == "client_decision"
    )


def test_tdaw_variants_receive_only_their_required_client_state() -> None:
    fingerprints = {"client-00": {"log_l2_norm": 1.0}}
    histories = {"client-00": {"trust": 0.5}}

    assert _tdaw_state_inputs("fingerprint_only", fingerprints, histories) == ({}, {})
    assert _tdaw_state_inputs("temporal_ema", fingerprints, histories) == ({}, histories)
    assert _tdaw_state_inputs("full", fingerprints, histories) == (fingerprints, histories)


def test_resolved_experiment_config_expands_authoritative_rust_defaults() -> None:
    config = ExperimentConfig.from_mapping(
        {
            "aggregation": {
                "method": "tdaw",
                "tdaw_variant": "full",
                "tdaw": {"temporal": {"rho": 0.6}},
            }
        }
    )

    resolved, resolved_tdaw = resolve_experiment_config(config)

    assert config.aggregation.tdaw == {"temporal": {"rho": 0.6}}
    assert resolved_tdaw["temporal"]["rho"] == 0.6
    assert resolved_tdaw["scoring"]["temporal_weight"] == 0.75
    assert resolved_tdaw["weighting"]["fallback_keep_best"] is True
    assert resolved["aggregation"]["tdaw"] == resolved_tdaw


def test_oracle_is_sample_weighted_over_currently_honest_submissions() -> None:
    updates = np.asarray([[1.0, 0.0], [3.0, 4.0], [100.0, 100.0]], dtype=np.float64)

    oracle = weighted_honest_mean(
        ["honest-a", "honest-b", "attacker"],
        updates,
        [1, 3, 20],
        {"attacker"},
    )

    assert oracle is not None
    np.testing.assert_allclose(oracle, np.asarray([2.5, 3.0]))
    assert (
        weighted_honest_mean(
            ["attacker"],
            updates[2:],
            [20],
            {"attacker"},
        )
        is None
    )
