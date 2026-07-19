"""Aggregate-only events and centralized evaluation for Flower SecAgg+ runs."""

from __future__ import annotations

import math
import time
from dataclasses import dataclass
from typing import Any

import numpy as np
import torch
from flwr.common import Scalar

from ..config import ExperimentConfig
from ..data import DatasetBundle
from ..events import EventWriter
from ..experiment import model_checksum
from ..model import build_model, evaluate, load_model_vector
from .secaggplus import SecAggPlusAggregateResult, SecAggPlusProtocolResult


@dataclass
class _PendingRound:
    started_at: float
    base_vector: np.ndarray
    sampled_client_count: int
    aggregate: SecAggPlusAggregateResult | None = None
    protocol: SecAggPlusProtocolResult | None = None


class SecAggPlusRunRecorder:
    """Emit only aggregate-observable metrics from a SecAgg+ experiment."""

    def __init__(
        self,
        *,
        config: ExperimentConfig,
        bundle: DatasetBundle,
        device: torch.device,
        writer: EventWriter,
        model_vector_bytes: int,
    ) -> None:
        if config.execution.mode != "flower-secaggplus":
            raise ValueError("SecAggPlusRunRecorder requires flower-secaggplus mode")
        self._config = config
        self._bundle = bundle
        self._device = device
        self._writer = writer
        self._model_vector_bytes = model_vector_bytes
        self._pending: dict[int, _PendingRound] = {}
        self._round_summaries: list[dict[str, Any]] = []
        self._best_accuracy = 0.0

    @property
    def round_summaries(self) -> list[dict[str, Any]]:
        """Return completed aggregate-only round summaries."""
        return [dict(summary) for summary in self._round_summaries]

    @property
    def best_accuracy(self) -> float:
        """Return the best completed centralized test accuracy."""
        return self._best_accuracy

    def round_configured(
        self,
        server_round: int,
        base_vector: np.ndarray,
        selected_client_count: int,
        round_started_at: float,
    ) -> None:
        """Record aggregate-only round metadata before protocol dispatch."""
        if server_round in self._pending:
            raise RuntimeError(f"round {server_round} was configured more than once")
        self._pending[server_round] = _PendingRound(
            started_at=round_started_at,
            base_vector=base_vector.copy(),
            sampled_client_count=selected_client_count,
        )
        self._writer.emit(
            "round_started",
            server_round,
            {
                "observability": "aggregate_only",
                "selected_client_count": selected_client_count,
                "global_model_checksum": model_checksum(base_vector),
                "learning_rate": self._config.training.learning_rate,
                "local_epochs": self._config.training.local_epochs,
            },
        )

    def protocol_completed(
        self,
        protocol: SecAggPlusProtocolResult,
        aggregate: SecAggPlusAggregateResult,
    ) -> None:
        """Retain the one reconstructed aggregate and aggregate protocol metrics."""
        pending = self._require_pending(protocol.server_round)
        if pending.aggregate is not None or pending.protocol is not None:
            raise RuntimeError(f"round {protocol.server_round} completed more than once")
        if aggregate.server_round != protocol.server_round:
            raise RuntimeError("SecAgg+ protocol and aggregate round numbers differ")
        if protocol.sampled_client_count != pending.sampled_client_count:
            raise RuntimeError("SecAgg+ configured and sampled client counts differ")
        pending.aggregate = aggregate
        pending.protocol = protocol

    def evaluate_global(
        self,
        server_round: int,
        arrays: list[np.ndarray],
        _config: dict[str, Scalar],
    ) -> tuple[float, dict[str, Scalar]] | None:
        """Evaluate and finalize a round after Flower reconstructs the aggregate."""
        if server_round == 0:
            return None
        pending = self._require_pending(server_round)
        aggregate = pending.aggregate
        protocol = pending.protocol
        if aggregate is None or protocol is None:
            raise RuntimeError(f"round {server_round} was not securely aggregated")
        global_vector = _single_finite_vector(arrays, "SecAgg+ evaluated global model")
        if not np.array_equal(global_vector, aggregate.updated_global):
            raise RuntimeError("SecAgg+ reconstructed and evaluated global models differ")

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

        baseline_bytes = int(2 * protocol.sampled_client_count * self._model_vector_bytes)
        if baseline_bytes <= 0:
            raise RuntimeError("SecAgg+ communication baseline must be positive")
        protocol_bytes = protocol.payload_bytes_sent + protocol.payload_bytes_received
        overhead_bytes = protocol_bytes - baseline_bytes
        overhead_ratio = overhead_bytes / baseline_bytes
        if not math.isfinite(overhead_ratio):
            raise RuntimeError("SecAgg+ payload overhead ratio must be finite")

        communication = {
            "measurement": "flower_record_count_bytes",
            "transport_framing_included": False,
            "baseline_model_payload_bytes": baseline_bytes,
            "protocol_payload_bytes_sent": protocol.payload_bytes_sent,
            "protocol_payload_bytes_received": protocol.payload_bytes_received,
            "protocol_payload_bytes_total": protocol_bytes,
            "payload_overhead_bytes": overhead_bytes,
            "payload_overhead_ratio": overhead_ratio,
        }
        secure_aggregation = {
            "protocol": "SecAgg+",
            "workflow": "SecAggPlusWorkflow",
            "num_shares": protocol.num_shares,
            "threshold": protocol.threshold,
            "sampled_client_count": protocol.sampled_client_count,
            "contributing_client_count": protocol.contributing_client_count,
            "dropout_count": (protocol.sampled_client_count - protocol.contributing_client_count),
            "communication": communication,
        }
        timing_ms = {
            "secaggplus_setup": protocol.setup_ms,
            "secaggplus_share_keys": protocol.share_keys_ms,
            "secaggplus_collect_masked_vectors": protocol.collect_masked_vectors_ms,
            "secaggplus_unmask": protocol.unmask_ms,
            "secaggplus_protocol": protocol.protocol_ms,
            "aggregation_wall": protocol.protocol_ms,
            "test_evaluation": test_evaluation_ms,
            "round_wall": (time.perf_counter() - pending.started_at) * 1000.0,
        }
        diagnostics = {"global_model_l2_norm": float(np.linalg.norm(global_vector))}
        aggregate_event = {
            "observability": "aggregate_only",
            "aggregation_method": "fedavg",
            "aggregation_variant": None,
            "aggregation_backend": "flower_secaggplus",
            "diagnostics": diagnostics,
            "timing_ms": timing_ms,
            "approximate_communication_bytes": baseline_bytes,
            "secure_aggregation": secure_aggregation,
        }
        self._writer.emit("round_aggregated", server_round, aggregate_event)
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

        self._round_summaries.append(
            {
                "round": server_round,
                "observability": "aggregate_only",
                "test_loss": evaluation.loss,
                "test_accuracy": evaluation.accuracy,
                "aggregation_variant": None,
                "aggregation_backend": "flower_secaggplus",
                "diagnostics": diagnostics,
                "timing_ms": timing_ms,
                "approximate_communication_bytes": baseline_bytes,
                "secure_aggregation": secure_aggregation,
            }
        )
        del self._pending[server_round]
        return evaluation.loss, {
            "accuracy": evaluation.accuracy,
            "num-examples": evaluation.examples,
        }

    def _require_pending(self, server_round: int) -> _PendingRound:
        try:
            return self._pending[server_round]
        except KeyError as error:
            raise RuntimeError(f"round {server_round} has no recorder state") from error


def _single_finite_vector(arrays: list[np.ndarray], label: str) -> np.ndarray:
    if len(arrays) != 1:
        raise ValueError(f"{label} must contain exactly one array")
    vector = np.ascontiguousarray(arrays[0], dtype=np.float64)
    if vector.ndim != 1 or vector.size == 0 or not np.isfinite(vector).all():
        raise ValueError(f"{label} must be one finite non-empty vector")
    return vector
