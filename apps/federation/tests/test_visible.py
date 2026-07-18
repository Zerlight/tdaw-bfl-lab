from __future__ import annotations

import numpy as np
import pytest

from tdaw_fl.config import AggregationConfig, ExperimentConfig
from tdaw_fl.rust_backend import resolve_tdaw_config
from tdaw_fl.visible import VisibleAggregationResult, VisibleAggregationSession


def _tdaw_session(run_id: str) -> VisibleAggregationSession:
    config = ExperimentConfig.from_mapping({})
    return VisibleAggregationSession(
        run_id=run_id,
        aggregation=config.aggregation,
        resolved_tdaw=resolve_tdaw_config(config.aggregation.tdaw),
        allow_python_fallback=False,
    )


def _aggregate_honest_round(session: VisibleAggregationSession) -> VisibleAggregationResult:
    return session.aggregate(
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
        validation_loss_deltas=[0.0, 0.0, 0.0],
    )


def _assert_same_scientific_output(
    left: VisibleAggregationResult, right: VisibleAggregationResult
) -> None:
    np.testing.assert_array_equal(left.aggregate, right.aggregate)
    assert left.decisions == right.decisions
    assert left.fingerprints == right.fingerprints
    assert left.diagnostics == right.diagnostics
    assert left.aggregation_variant == right.aggregation_variant
    assert left.aggregation_backend == right.aggregation_backend
    assert left.used_fallback == right.used_fallback


def test_fedavg_round_preserves_local_aggregation_contract() -> None:
    session = VisibleAggregationSession(
        run_id="local-fedavg",
        aggregation=AggregationConfig(method="fedavg"),
        resolved_tdaw={},
        allow_python_fallback=False,
    )

    result = session.aggregate(
        client_ids=["honest-a", "honest-b"],
        updates=np.asarray([[1.0, 2.0], [3.0, 4.0]], dtype=np.float64),
        sample_counts=[1, 3],
        validation_loss_deltas=[None, None],
    )

    np.testing.assert_allclose(result.aggregate, [2.5, 3.5])
    assert [decision["client_id"] for decision in result.decisions] == [
        "honest-a",
        "honest-b",
    ]
    assert [decision["normalized_weight"] for decision in result.decisions] == [0.25, 0.75]
    assert result.fingerprints == {}
    assert result.aggregation_variant is None
    assert result.aggregation_backend == "numpy"
    assert result.used_fallback is False
    assert result.diagnostics["accepted_client_count"] == 2
    assert result.diagnostics["explicit_client_weights"] is True


def test_tdaw_state_is_isolated_and_deterministic_per_run() -> None:
    first_run = _tdaw_session("run-a")
    second_run = _tdaw_session("run-b")

    first_a = _aggregate_honest_round(first_run)
    first_b = _aggregate_honest_round(second_run)
    _assert_same_scientific_output(first_a, first_b)

    second_a = _aggregate_honest_round(first_run)
    second_b = _aggregate_honest_round(second_run)
    _assert_same_scientific_output(second_a, second_b)

    first_trust = {decision["client_id"]: decision["trust"] for decision in first_a.decisions}
    second_trust = {decision["client_id"]: decision["trust"] for decision in second_a.decisions}
    assert any(second_trust[client_id] != first_trust[client_id] for client_id in first_trust)


def test_failed_round_does_not_advance_tdaw_state() -> None:
    session = _tdaw_session("failed-then-valid")
    updates = np.asarray([[1.0, 0.0], [0.9, 0.1], [1.1, -0.1]], dtype=np.float64)

    with pytest.raises(ValueError, match="sample_counts length mismatch"):
        session.aggregate(
            client_ids=["client-00", "client-01", "client-02"],
            updates=updates,
            sample_counts=[10, 10],
            validation_loss_deltas=[0.0, 0.0, 0.0],
        )

    after_failure = session.aggregate(
        client_ids=["client-00", "client-01", "client-02"],
        updates=updates,
        sample_counts=[10, 10, 10],
        validation_loss_deltas=[0.0, 0.0, 0.0],
    )
    fresh = _tdaw_session("fresh")
    fresh_first = fresh.aggregate(
        client_ids=["client-00", "client-01", "client-02"],
        updates=updates,
        sample_counts=[10, 10, 10],
        validation_loss_deltas=[0.0, 0.0, 0.0],
    )

    _assert_same_scientific_output(after_failure, fresh_first)
