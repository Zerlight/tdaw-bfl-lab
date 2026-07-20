from __future__ import annotations

from typing import Any

import numpy as np
import pytest

import tdaw_fl.rust_backend as rust_backend
from tdaw_fl.metrics import decision_metrics
from tdaw_fl.rust_backend import (
    AggregationOutput,
    aggregate_baseline,
    aggregate_tdaw,
    resolve_tdaw_config,
)


def _tdaw_call(
    *,
    histories: dict[str, dict[str, Any]] | None = None,
    validation_loss_deltas: list[float | None] | None = None,
) -> AggregationOutput:
    return aggregate_tdaw(
        client_ids=["client-00", "client-01", "client-02"],
        updates=np.asarray(
            [
                [1.0, 0.0, 0.1],
                [0.9, 0.1, 0.1],
                [1.1, -0.1, 0.1],
            ],
            dtype=np.float64,
        ),
        sample_counts=[10, 10, 10],
        reference=np.asarray([1.0, 0.0, 0.1], dtype=np.float64),
        previous_fingerprints={},
        histories={} if histories is None else histories,
        validation_loss_deltas=(
            [0.0, 0.0, 0.0] if validation_loss_deltas is None else validation_loss_deltas
        ),
        config={
            "temporal": {
                "rho": 0.8,
                "worsening_penalty": 0.0,
                "recovery_bonus": 0.0,
            },
            "weighting": {"max_weight": 0.5},
        },
    )


def test_real_tdaw_bridge_accepts_disabled_innovation_and_reports_timings() -> None:
    output = _tdaw_call()

    assert output.aggregate.shape == (3,)
    assert len(output.decisions) == 3
    assert all(decision["weight_is_defined"] is True for decision in output.decisions)
    required_timings = {
        "input_copy_us",
        "input_json_deserialization_us",
        "fingerprint_us",
        "scoring_us",
        "aggregation_us",
        "output_array_conversion_us",
        "python_array_conversion_us",
        "input_json_serialization_us",
        "bridge_call_us",
        "output_json_deserialization_us",
        "output_json_serialization_us",
        "total_bridge_wall_us",
    }
    assert required_timings <= output.timings.keys()
    assert all(float(output.timings[name]) >= 0.0 for name in required_timings)
    assert output.timings["total_bridge_wall_us"] >= output.timings["bridge_call_us"]


def test_rust_resolves_partial_tdaw_config_before_persistence() -> None:
    resolved = resolve_tdaw_config({"temporal": {"rho": 0.6}})

    assert resolved["temporal"]["rho"] == 0.6
    assert resolved["temporal"]["initial_trust"] == 0.7
    assert resolved["scoring"]["temporal_weight"] == 0.75
    assert resolved["weighting"]["fallback_keep_best"] is True
    assert resolved["aggregate"]["clip_factor"] == 2.0


def test_rust_config_resolution_rejects_unknown_keys() -> None:
    with pytest.raises(
        ValueError,
        match=r"unknown configuration key: aggregation\.tdaw\.scoring\.norm_weigth",
    ):
        resolve_tdaw_config({"scoring": {"norm_weigth": 1.0}})


def test_simulator_ground_truth_cannot_change_bridge_outputs() -> None:
    first = _tdaw_call()
    second = _tdaw_call()

    np.testing.assert_array_equal(first.aggregate, second.aggregate)
    assert first.decisions == second.decisions
    assert first.next_histories == second.next_histories

    all_honest = decision_metrics(first.decisions, set())
    one_malicious = decision_metrics(second.decisions, {"client-00"})
    assert all_honest != one_malicious
    assert all_honest["malicious_support"] == 0
    assert one_malicious["malicious_support"] == 1


def test_sign_flip_receives_less_weight_through_the_rust_bridge() -> None:
    client_ids = ["honest-a", "honest-b", "attacker"]
    history = {
        "trust": 0.7,
        "last_anomaly": 0.0,
        "anomaly_ema": 0.0,
        "rounds_seen": 2,
    }
    output = aggregate_tdaw(
        client_ids=client_ids,
        updates=np.asarray(
            [
                [1.0, 1.1, 0.9, 1.0],
                [0.9, 1.0, 1.1, 1.0],
                [-5.0, -5.0, -5.0, -5.0],
            ],
            dtype=np.float64,
        ),
        sample_counts=[10, 10, 10],
        reference=np.ones(4, dtype=np.float64),
        previous_fingerprints={},
        histories={client_id: dict(history) for client_id in client_ids},
        validation_loss_deltas=[-0.1, -0.1, 1.0],
        config={},
    )

    weights = {
        str(decision["client_id"]): float(decision["normalized_weight"])
        for decision in output.decisions
    }
    assert weights["attacker"] < weights["honest-a"]
    assert weights["attacker"] < weights["honest-b"]


@pytest.mark.parametrize("has_prior_history", [False, True])
def test_hard_rejected_fingerprint_is_not_returned_as_next_state(
    has_prior_history: bool,
) -> None:
    prior = {
        "trust": 0.6,
        "last_anomaly": 0.2,
        "anomaly_ema": 0.1,
        "rounds_seen": 2,
    }
    output = aggregate_tdaw(
        client_ids=["honest", "non-finite"],
        updates=np.asarray([[1.0, 1.0], [float("nan"), 1.0]], dtype=np.float64),
        sample_counts=[10, 10],
        reference=np.ones(2, dtype=np.float64),
        previous_fingerprints={},
        histories={"non-finite": prior} if has_prior_history else {},
        validation_loss_deltas=[0.0, None],
        config={},
    )

    assert "non-finite" in output.fingerprints
    assert "non-finite" not in output.next_fingerprints
    if has_prior_history:
        assert output.next_histories["non-finite"] == prior
    else:
        assert "non-finite" not in output.next_histories


def test_zero_innovation_ema_retains_history_across_rounds() -> None:
    first_round = _tdaw_call()
    second_round_deltas: list[float | None] = [0.05, 0.0, -0.02]
    with_history = _tdaw_call(
        histories=first_round.next_histories,
        validation_loss_deltas=second_round_deltas,
    )
    fresh_history = _tdaw_call(validation_loss_deltas=second_round_deltas)

    assert all(decision["accepted"] for decision in with_history.decisions)
    trust_with_history = {
        decision["client_id"]: decision["trust"] for decision in with_history.decisions
    }
    trust_fresh = {decision["client_id"]: decision["trust"] for decision in fresh_history.decisions}
    assert any(trust_with_history[client_id] != trust_fresh[client_id] for client_id in trust_fresh)
    assert any(
        with_history.next_histories[client_id]["anomaly_ema"]
        != fresh_history.next_histories[client_id]["anomaly_ema"]
        for client_id in fresh_history.next_histories
    )
    assert all(history["rounds_seen"] == 2 for history in with_history.next_histories.values())


def test_fedavg_reports_numpy_backend() -> None:
    updates = np.asarray([[1.0, 2.0], [3.0, 4.0]], dtype=np.float64)

    aggregate, decisions, timings = aggregate_baseline("fedavg", updates, [1, 3], 0.2, False)

    np.testing.assert_allclose(aggregate, [2.5, 3.5])
    assert all(decision["weight_is_defined"] is True for decision in decisions)
    assert all(
        decision["component_scores"]
        == {
            "norm": 0.0,
            "direction": 0.0,
            "sign": 0.0,
            "temporal": 0.0,
            "validation": 0.0,
        }
        for decision in decisions
    )
    assert timings["backend"] == "numpy"
    assert timings["python_array_conversion_us"] >= 0.0
    assert timings["aggregation_us"] >= 0.0
    assert timings["total_wall_us"] >= timings["aggregation_us"]


def test_fedavg_rejects_non_finite_updates_before_aggregation() -> None:
    updates = np.asarray([[1.0, 2.0], [float("nan"), 4.0]], dtype=np.float64)

    with pytest.raises(ValueError, match="updates must contain only finite values"):
        aggregate_baseline("fedavg", updates, [1, 1], 0.2, False)


def test_coordinate_median_reports_rust_bridge_backend() -> None:
    updates = np.asarray([[1.0, 10.0], [3.0, 0.0], [2.0, 5.0]], dtype=np.float64)

    aggregate, decisions, timings = aggregate_baseline(
        "coordinate_median", updates, [1, 1, 1], 0.2, False
    )

    np.testing.assert_allclose(aggregate, [2.0, 5.0])
    assert all(decision["weight_is_defined"] is False for decision in decisions)
    assert all(
        set(decision["component_scores"]) == {"norm", "direction", "sign", "temporal", "validation"}
        for decision in decisions
    )
    assert timings["backend"] == "rust_bridge"


def test_coordinate_median_reports_numpy_fallback_backend(monkeypatch) -> None:
    def unavailable_extension() -> Any:
        raise ImportError("synthetic missing extension")

    monkeypatch.setattr(rust_backend, "_import_extension", unavailable_extension)
    updates = np.asarray([[1.0, 10.0], [3.0, 0.0], [2.0, 5.0]], dtype=np.float64)

    aggregate, _, timings = aggregate_baseline("coordinate_median", updates, [1, 1, 1], 0.2, True)

    np.testing.assert_allclose(aggregate, [2.0, 5.0])
    assert timings["backend"] == "numpy_fallback"
