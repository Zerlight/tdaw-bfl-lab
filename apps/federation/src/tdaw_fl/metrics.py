"""Detector and aggregate diagnostics computed from simulator ground truth."""

from __future__ import annotations

import math
from typing import Any

import numpy as np

MetricValue = bool | float | int | str | None


def decision_metrics(
    decisions: list[dict[str, Any]], malicious_clients: set[str], low_weight_threshold: float = 0.01
) -> dict[str, MetricValue]:
    """Evaluate per-client decisions against simulator-only malicious labels."""
    evaluated: list[tuple[str, bool, bool, dict[str, Any]]] = []
    for decision in decisions:
        client_id = str(decision["client_id"])
        accepted = bool(decision["accepted"])
        weight_is_defined = bool(decision["weight_is_defined"])
        evaluated.append((client_id, accepted, weight_is_defined, decision))

    malicious_support = sum(client_id in malicious_clients for client_id, _, _, _ in evaluated)
    honest_support = len(evaluated) - malicious_support
    accepted_count = sum(accepted for _, accepted, _, _ in evaluated)
    honest_rejections = sum(
        not accepted
        for client_id, accepted, _, _ in evaluated
        if client_id not in malicious_clients
    )
    honest_rejection_rate = honest_rejections / honest_support if honest_support > 0 else None

    base: dict[str, MetricValue] = {
        "available": True,
        "reason": None,
        "low_weight_threshold": low_weight_threshold,
        "malicious_support": malicious_support,
        "honest_support": honest_support,
        "honest_rejection_rate": honest_rejection_rate,
        "accepted_count": accepted_count,
    }
    if any(not weight_is_defined for _, _, weight_is_defined, _ in evaluated):
        return {
            **base,
            "available": False,
            "reason": "one_or_more_client_weights_are_undefined",
            "tpr": None,
            "fpr": None,
            "precision": None,
            "f1": None,
            "malicious_weight_mass": None,
            "weight_entropy": None,
        }

    true_positive = false_positive = true_negative = false_negative = 0
    malicious_weight_mass = 0.0
    weights: list[float] = []
    for client_id, accepted, _, decision in evaluated:
        weight = float(decision["normalized_weight"])
        predicted_malicious = (not accepted) or weight <= low_weight_threshold
        is_malicious = client_id in malicious_clients
        if is_malicious:
            malicious_weight_mass += weight
            if predicted_malicious:
                true_positive += 1
            else:
                false_negative += 1
        elif predicted_malicious:
            false_positive += 1
        else:
            true_negative += 1
        if weight > 0:
            weights.append(weight)

    tpr = true_positive / malicious_support if malicious_support > 0 else None
    fpr = false_positive / honest_support if honest_support > 0 else None
    predicted_positive = true_positive + false_positive
    precision = true_positive / predicted_positive if predicted_positive > 0 else None
    if precision is None or tpr is None:
        f1 = None
    elif precision + tpr == 0:
        f1 = 0.0
    else:
        f1 = 2 * precision * tpr / (precision + tpr)
    entropy = -sum(weight * math.log(weight) for weight in weights)
    return {
        **base,
        "tpr": tpr,
        "fpr": fpr,
        "precision": precision,
        "f1": f1,
        "malicious_weight_mass": malicious_weight_mass,
        "weight_entropy": entropy,
    }


def l2_distance(left: np.ndarray, right: np.ndarray) -> float:
    if left.shape != right.shape:
        raise ValueError("distance vectors must have equal shapes")
    return float(np.linalg.norm(left - right))
