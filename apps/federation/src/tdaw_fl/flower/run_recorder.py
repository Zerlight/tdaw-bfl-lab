"""Server-side events, evaluation, and summaries for Flower-visible runs."""

from __future__ import annotations

import math
import time
from dataclasses import dataclass
from typing import Any

import numpy as np
import torch
from flwr.app import ArrayRecord, MetricRecord

from ..attacks import attack_is_active
from ..config import ExperimentConfig
from ..data import DatasetBundle
from ..events import EventWriter
from ..experiment import (
    algorithm_timing_ms,
    model_checksum,
    round_summary,
    weighted_honest_mean,
)
from ..metrics import decision_metrics, l2_distance
from ..model import EvalMetrics, build_model, evaluate, evaluate_vector, load_model_vector
from .identity import ManifestClientIdentity
from .protocol import (
    NODE_ATTACK_INJECTION_MS_KEY,
    NODE_SERIALIZATION_MS_KEY,
    NODE_STARTUP_MS_KEY,
    NODE_TOTAL_MS_KEY,
    NODE_TRAINING_MS_KEY,
    single_vector,
)
from .strategy import VisibleStrategyRoundResult

_NODE_TIMING_ARITHMETIC_RELATIVE_TOLERANCE = 1e-9


@dataclass
class _PendingRound:
    started_at: float
    identities: tuple[ManifestClientIdentity, ...]
    validation: EvalMetrics | None = None
    server_validation_ms: float = 0.0
    strategy_result: VisibleStrategyRoundResult | None = None


class FlowerRunRecorder:
    """Emit the local experiment contract from one Flower ServerApp run."""

    def __init__(
        self,
        *,
        config: ExperimentConfig,
        bundle: DatasetBundle,
        device: torch.device,
        writer: EventWriter,
        malicious_clients: set[str],
        model_vector_bytes: int,
    ) -> None:
        self._config = config
        self._bundle = bundle
        self._device = device
        self._writer = writer
        self._malicious_clients = malicious_clients
        self._model_vector_bytes = model_vector_bytes
        self._pending: dict[int, _PendingRound] = {}
        self._round_summaries: list[dict[str, Any]] = []
        self._best_accuracy = 0.0

    @property
    def round_summaries(self) -> list[dict[str, Any]]:
        """Return completed round summaries without exposing mutable recorder state."""
        return [dict(summary) for summary in self._round_summaries]

    @property
    def best_accuracy(self) -> float:
        """Return the best completed test accuracy."""
        return self._best_accuracy

    def round_configured(
        self,
        server_round: int,
        base_vector: np.ndarray,
        identities: tuple[ManifestClientIdentity, ...],
    ) -> None:
        """Record deterministic selection before Flower dispatches training messages."""
        if server_round in self._pending:
            raise RuntimeError(f"round {server_round} was configured more than once")
        self._pending[server_round] = _PendingRound(
            started_at=time.perf_counter(),
            identities=identities,
        )
        self._writer.emit(
            "round_started",
            server_round,
            {
                "selected_client_ids": [identity.client_id for identity in identities],
                "global_model_checksum": model_checksum(base_vector),
                "learning_rate": self._config.training.learning_rate,
                "local_epochs": self._config.training.local_epochs,
            },
        )

    def validation_loss_deltas(
        self,
        server_round: int,
        base_vector: np.ndarray,
        updates: np.ndarray,
    ) -> list[float | None]:
        """Compute trusted server validation evidence for submitted deltas."""
        pending = self._require_pending(server_round)
        if not self._config.aggregation.server_validation:
            return [None] * len(updates)

        model = build_model(self._config.model.hidden_dim).to(self._device)
        load_model_vector(model, base_vector, self._device)
        started = time.perf_counter()
        base_validation = evaluate(
            model,
            self._bundle.validation,
            device=self._device,
            batch_size=self._config.training.batch_size,
        )
        deltas: list[float | None] = []
        for update in updates:
            candidate = evaluate_vector(
                model,
                base_vector + update,
                self._bundle.validation,
                device=self._device,
                batch_size=self._config.training.batch_size,
            )
            deltas.append(candidate.loss - base_validation.loss)
        pending.validation = base_validation
        pending.server_validation_ms = (time.perf_counter() - started) * 1000.0
        return deltas

    def round_aggregated(self, result: VisibleStrategyRoundResult) -> None:
        """Retain one aggregation result until Strategy.start requests evaluation."""
        pending = self._require_pending(result.server_round)
        if pending.strategy_result is not None:
            raise RuntimeError(f"round {result.server_round} was aggregated more than once")
        if pending.identities != result.identities:
            raise RuntimeError("configured and aggregated Flower identities differ")
        pending.strategy_result = result

    def evaluate_global(self, server_round: int, arrays: ArrayRecord) -> MetricRecord | None:
        """Evaluate and finalize one round after Flower applies the aggregate."""
        if server_round == 0:
            return None
        pending = self._require_pending(server_round)
        result = pending.strategy_result
        if result is None:
            raise RuntimeError(f"round {server_round} was not aggregated before evaluation")

        global_vector = single_vector(arrays, label="aggregated global model")
        if not np.array_equal(global_vector, result.updated_global):
            raise RuntimeError("Flower strategy result differs from the evaluated global model")
        model = build_model(self._config.model.hidden_dim).to(self._device)
        load_model_vector(model, global_vector, self._device)
        evaluation_started = time.perf_counter()
        evaluation = evaluate(
            model,
            self._bundle.test,
            device=self._device,
            batch_size=self._config.training.batch_size,
        )
        test_evaluation_ms = (time.perf_counter() - evaluation_started) * 1000.0
        self._best_accuracy = max(self._best_accuracy, evaluation.accuracy)

        identities = list(result.identities)
        client_ids = [identity.client_id for identity in identities]
        client_metrics = list(result.client_metrics)
        decisions = result.aggregation.decisions
        if len(decisions) != len(identities) or len(client_metrics) != len(identities):
            raise RuntimeError("Flower aggregation result lengths are inconsistent")
        sample_counts = [int(decision["sample_count"]) for decision in decisions]
        active_malicious_clients = (
            set(client_ids) & self._malicious_clients
            if attack_is_active(self._config.attack, server_round)
            else set()
        )

        node_timing_phases = [_client_reported_node_timing(metrics) for metrics in client_metrics]
        client_total_walls_ms = [phases["total"] for phases in node_timing_phases]
        for identity, metrics, decision, phases in zip(
            identities,
            client_metrics,
            decisions,
            node_timing_phases,
            strict=True,
        ):
            client_id = identity.client_id
            self._writer.emit(
                "client_decision",
                server_round,
                {
                    "client_id": client_id,
                    "sample_count": int(decision["sample_count"]),
                    "is_malicious_ground_truth": client_id in active_malicious_clients,
                    "is_configured_malicious_client": client_id in self._malicious_clients,
                    "attack_type_ground_truth": (
                        self._config.attack.kind
                        if client_id in active_malicious_clients
                        else "none"
                    ),
                    "accepted": bool(decision["accepted"]),
                    "reason_codes": list(decision["reason_codes"]),
                    "fingerprint": result.aggregation.fingerprints.get(client_id),
                    "component_scores": decision["component_scores"],
                    "anomaly_score": float(decision["anomaly_score"]),
                    "anomaly_innovation": float(decision["anomaly_innovation"]),
                    "trust": float(decision["trust"]),
                    "weight": float(decision["normalized_weight"]),
                    "weight_is_defined": bool(decision["weight_is_defined"]),
                    "node_timing": {
                        "source": "client_reported",
                        "phases_ms": phases,
                    },
                    "training": {
                        "local_loss": _finite_metric(metrics, "train-loss"),
                        "examples_processed": _positive_integer_metric(
                            metrics, "examples-processed"
                        ),
                        "local_train_ms": _nonnegative_metric(metrics, "local-train-ms"),
                        "model_training_wall_ms": _nonnegative_metric(
                            metrics, "model-training-wall-ms"
                        ),
                        "submitted_update_l2_norm": _nonnegative_metric(
                            metrics, "submitted-update-l2-norm"
                        ),
                    },
                },
            )

        detector = decision_metrics(
            decisions,
            active_malicious_clients,
            self._config.aggregation.low_weight_threshold,
        )
        oracle = weighted_honest_mean(
            client_ids,
            result.updates,
            sample_counts,
            active_malicious_clients,
        )
        oracle_distance = (
            None if oracle is None else l2_distance(result.aggregation.aggregate, oracle)
        )
        approximate_communication_bytes = int(2 * len(client_ids) * self._model_vector_bytes)
        flower_client_total_max = max(client_total_walls_ms)
        transport_and_scheduling_residual_ms = max(
            0.0,
            result.round_wall_ms
            - flower_client_total_max
            - pending.server_validation_ms
            - result.aggregation_wall_ms,
        )
        timing_ms = {
            "model_training": sum(
                _nonnegative_metric(metrics, "model-training-wall-ms") for metrics in client_metrics
            ),
            "attack_injection": sum(
                _nonnegative_metric(metrics, "attack-injection-ms") for metrics in client_metrics
            ),
            "server_validation": pending.server_validation_ms,
            "aggregation_wall": result.aggregation_wall_ms,
            "test_evaluation": test_evaluation_ms,
            "flower_round_through_aggregation": result.round_wall_ms,
            "flower_client_total_max": flower_client_total_max,
            "flower_transport_and_scheduling_residual": transport_and_scheduling_residual_ms,
            **algorithm_timing_ms(
                self._config.aggregation.method,
                result.aggregation.timings,
            ),
        }
        timing_ms["round_wall"] = (time.perf_counter() - pending.started_at) * 1000.0

        self._writer.emit(
            "round_aggregated",
            server_round,
            {
                "aggregation_method": self._config.aggregation.method,
                "aggregation_variant": result.aggregation.aggregation_variant,
                "aggregation_backend": result.aggregation.aggregation_backend,
                "accepted_count": sum(bool(item["accepted"]) for item in decisions),
                "rejected_count": sum(not bool(item["accepted"]) for item in decisions),
                "used_fallback": result.aggregation.used_fallback,
                "detector": detector,
                "diagnostics": result.aggregation.diagnostics,
                "oracle_honest_mean_distance": oracle_distance,
                "timing_ms": timing_ms,
                "approximate_communication_bytes": approximate_communication_bytes,
            },
        )
        self._writer.emit(
            "evaluation",
            server_round,
            {
                "split": "test",
                "loss": evaluation.loss,
                "accuracy": evaluation.accuracy,
                "examples": evaluation.examples,
                "duration_ms": evaluation.duration_ms,
            },
        )
        if pending.validation is not None:
            self._writer.emit(
                "evaluation",
                server_round,
                {
                    "split": "validation_before_round",
                    "loss": pending.validation.loss,
                    "accuracy": pending.validation.accuracy,
                    "examples": pending.validation.examples,
                    "duration_ms": pending.validation.duration_ms,
                },
            )

        self._round_summaries.append(
            round_summary(
                round_number=server_round,
                test_loss=evaluation.loss,
                test_accuracy=evaluation.accuracy,
                validation_loss=(None if pending.validation is None else pending.validation.loss),
                diagnostics=result.aggregation.diagnostics,
                detector=detector,
                timing_ms=timing_ms,
                oracle_distance=oracle_distance,
                approximate_communication_bytes=approximate_communication_bytes,
                aggregation_variant=result.aggregation.aggregation_variant,
                aggregation_backend=result.aggregation.aggregation_backend,
            )
        )
        del self._pending[server_round]
        return MetricRecord(
            {
                "loss": evaluation.loss,
                "accuracy": evaluation.accuracy,
                "num-examples": evaluation.examples,
            }
        )

    def _require_pending(self, server_round: int) -> _PendingRound:
        try:
            return self._pending[server_round]
        except KeyError as error:
            raise RuntimeError(f"round {server_round} has no recorder state") from error


def _finite_metric(metrics: MetricRecord, key: str) -> float:
    value = metrics.get(key)
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise ValueError(f"client metric {key!r} must be numeric")
    normalized = float(value)
    if not math.isfinite(normalized):
        raise ValueError(f"client metric {key!r} must be finite")
    return normalized


def _nonnegative_metric(metrics: MetricRecord, key: str) -> float:
    value = _finite_metric(metrics, key)
    if value < 0:
        raise ValueError(f"client metric {key!r} must be non-negative")
    return value


def _positive_integer_metric(metrics: MetricRecord, key: str) -> int:
    value = metrics.get(key)
    if isinstance(value, bool) or not isinstance(value, int) or value <= 0:
        raise ValueError(f"client metric {key!r} must be a positive integer")
    return value


def _client_reported_node_timing(metrics: MetricRecord) -> dict[str, float]:
    phases = {
        "startup": _nonnegative_metric(metrics, NODE_STARTUP_MS_KEY),
        "training": _nonnegative_metric(metrics, NODE_TRAINING_MS_KEY),
        "attack_injection": _nonnegative_metric(metrics, NODE_ATTACK_INJECTION_MS_KEY),
        "serialization": _nonnegative_metric(metrics, NODE_SERIALIZATION_MS_KEY),
        "total": _nonnegative_metric(metrics, NODE_TOTAL_MS_KEY),
    }
    leaf_sum = sum(
        phases[name] for name in ("startup", "training", "attack_injection", "serialization")
    )
    if not math.isfinite(leaf_sum):
        raise ValueError("client-reported node timing leaf sum must be finite")
    tolerance = (
        max(abs(leaf_sum), abs(phases["total"]), 1.0) * _NODE_TIMING_ARITHMETIC_RELATIVE_TOLERANCE
    )
    if phases["total"] + tolerance < leaf_sum:
        raise ValueError(
            "client-reported node timing total must contain the four leaf phases; "
            f"leaf sum is {leaf_sum}, total is {phases['total']}"
        )
    return phases
