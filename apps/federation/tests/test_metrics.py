from __future__ import annotations

from tdaw_fl.metrics import decision_metrics


def test_decision_metrics_use_ground_truth_only_for_evaluation() -> None:
    decisions = [
        {"client_id": "honest", "accepted": True, "normalized_weight": 0.9},
        {"client_id": "attacker", "accepted": False, "normalized_weight": 0.0},
    ]
    metrics = decision_metrics(decisions, {"attacker"})
    assert metrics["tpr"] == 1.0
    assert metrics["fpr"] == 0.0
    assert metrics["malicious_weight_mass"] == 0.0
