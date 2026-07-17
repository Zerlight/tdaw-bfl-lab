"""Detector and aggregate diagnostics computed from simulator ground truth."""

from __future__ import annotations

import math
from typing import Any

import numpy as np


def decision_metrics(
    decisions: list[dict[str, Any]], malicious_clients: set[str], low_weight_threshold: float = 0.01
) -> dict[str, float]:
    true_positive = false_positive = true_negative = false_negative = 0
    malicious_weight_mass = 0.0
    accepted_count = 0
    weights = []
    for decision in decisions:
        client_id = str(decision["client_id"])
        weight = float(decision.get("normalized_weight", decision.get("weight", 0.0)))
        accepted = bool(decision.get("accepted", weight > 0.0))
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
        accepted_count += int(accepted)
        if weight > 0:
            weights.append(weight)

    tpr = true_positive / max(true_positive + false_negative, 1)
    fpr = false_positive / max(false_positive + true_negative, 1)
    precision = true_positive / max(true_positive + false_positive, 1)
    recall = tpr
    f1 = 2 * precision * recall / max(precision + recall, 1.0e-12)
    entropy = -sum(weight * math.log(weight) for weight in weights)
    return {
        "tpr": tpr,
        "fpr": fpr,
        "precision": precision,
        "f1": f1,
        "malicious_weight_mass": malicious_weight_mass,
        "accepted_count": float(accepted_count),
        "weight_entropy": entropy,
    }


def l2_distance(left: np.ndarray, right: np.ndarray) -> float:
    if left.shape != right.shape:
        raise ValueError("distance vectors must have equal shapes")
    return float(np.linalg.norm(left - right))
