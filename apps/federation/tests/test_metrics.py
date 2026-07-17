from __future__ import annotations

import math
from typing import Any

import pytest

from tdaw_fl.metrics import decision_metrics


def _decision(
    client_id: str, *, accepted: bool, weight: float, weight_is_defined: bool = True
) -> dict[str, Any]:
    return {
        "client_id": client_id,
        "accepted": accepted,
        "normalized_weight": weight,
        "weight_is_defined": weight_is_defined,
    }


@pytest.mark.parametrize(
    ("attacker_weight", "attacker_accepted", "expected_tpr"),
    [
        (0.01, True, 1.0),
        (0.010_001, True, 0.0),
        (0.5, False, 1.0),
    ],
)
def test_decision_metrics_apply_the_declared_low_weight_threshold(
    attacker_weight: float, attacker_accepted: bool, expected_tpr: float
) -> None:
    decisions = [
        _decision("attacker", accepted=attacker_accepted, weight=attacker_weight),
        _decision("honest", accepted=True, weight=1.0 - attacker_weight),
    ]

    metrics = decision_metrics(decisions, {"attacker"}, low_weight_threshold=0.01)

    assert metrics["available"] is True
    assert metrics["low_weight_threshold"] == 0.01
    assert metrics["malicious_support"] == 1
    assert metrics["honest_support"] == 1
    assert metrics["tpr"] == expected_tpr
    assert metrics["fpr"] == 0.0


def test_decision_metrics_report_detection_rejection_weight_and_entropy() -> None:
    decisions = [
        _decision("malicious-rejected", accepted=False, weight=0.0),
        _decision("malicious-low-weight", accepted=True, weight=0.005),
        _decision("honest-accepted", accepted=True, weight=0.995),
        _decision("honest-rejected", accepted=False, weight=0.0),
    ]

    metrics = decision_metrics(
        decisions,
        {"malicious-rejected", "malicious-low-weight"},
        low_weight_threshold=0.01,
    )

    assert metrics["available"] is True
    assert metrics["reason"] is None
    assert metrics["tpr"] == 1.0
    assert metrics["fpr"] == 0.5
    assert metrics["precision"] == pytest.approx(2.0 / 3.0)
    assert metrics["f1"] == pytest.approx(0.8)
    assert metrics["honest_rejection_rate"] == 0.5
    assert metrics["malicious_weight_mass"] == 0.005
    assert metrics["accepted_count"] == 2
    assert metrics["weight_entropy"] == pytest.approx(
        -(0.005 * math.log(0.005) + 0.995 * math.log(0.995))
    )


def test_decision_metrics_make_weight_dependent_metrics_unavailable() -> None:
    decisions = [
        {
            "client_id": "honest",
            "accepted": False,
            "weight_is_defined": False,
        },
        {
            "client_id": "attacker",
            "accepted": True,
            "weight_is_defined": False,
        },
    ]

    metrics = decision_metrics(decisions, {"attacker"})

    assert metrics["available"] is False
    assert metrics["reason"] == "one_or_more_client_weights_are_undefined"
    assert metrics["malicious_support"] == 1
    assert metrics["honest_support"] == 1
    assert metrics["accepted_count"] == 1
    assert metrics["honest_rejection_rate"] == 1.0
    for name in [
        "tpr",
        "fpr",
        "precision",
        "f1",
        "malicious_weight_mass",
        "weight_entropy",
    ]:
        assert metrics[name] is None


@pytest.mark.parametrize(
    ("decisions", "malicious_clients", "expected"),
    [
        (
            [_decision("honest", accepted=True, weight=1.0)],
            set(),
            {
                "malicious_support": 0,
                "honest_support": 1,
                "tpr": None,
                "fpr": 0.0,
                "precision": None,
                "f1": None,
                "honest_rejection_rate": 0.0,
                "malicious_weight_mass": 0.0,
            },
        ),
        (
            [_decision("attacker", accepted=False, weight=0.0)],
            {"attacker"},
            {
                "malicious_support": 1,
                "honest_support": 0,
                "tpr": 1.0,
                "fpr": None,
                "precision": 1.0,
                "f1": 1.0,
                "honest_rejection_rate": None,
                "malicious_weight_mass": 0.0,
            },
        ),
    ],
)
def test_decision_metrics_report_zero_support_as_undefined(
    decisions: list[dict[str, Any]],
    malicious_clients: set[str],
    expected: dict[str, float | int | None],
) -> None:
    metrics = decision_metrics(decisions, malicious_clients)

    for name, value in expected.items():
        assert metrics[name] == value


@pytest.mark.parametrize("missing_field", ["accepted", "normalized_weight", "weight_is_defined"])
def test_available_decision_metrics_require_contract_fields(missing_field: str) -> None:
    decision = _decision("honest", accepted=True, weight=1.0)
    del decision[missing_field]

    with pytest.raises(KeyError, match=missing_field):
        decision_metrics([decision], set())
