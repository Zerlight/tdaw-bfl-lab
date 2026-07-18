"""Framework-neutral visible-update aggregation for one experiment run."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any

import numpy as np

from .config import AggregationConfig
from .rust_backend import aggregate_baseline, aggregate_tdaw


@dataclass(frozen=True)
class VisibleAggregationResult:
    """One round's aggregate and derived diagnostics."""

    aggregate: np.ndarray
    decisions: list[dict[str, Any]]
    fingerprints: dict[str, dict[str, Any]]
    diagnostics: dict[str, Any]
    timings: dict[str, Any]
    aggregation_variant: str | None
    aggregation_backend: str
    used_fallback: bool


class VisibleAggregationSession:
    """Own visible-update aggregation state for exactly one project run."""

    def __init__(
        self,
        *,
        run_id: str,
        aggregation: AggregationConfig,
        resolved_tdaw: dict[str, Any],
        allow_python_fallback: bool,
    ) -> None:
        if not run_id:
            raise ValueError("run_id must not be empty")
        self.run_id = run_id
        self._aggregation = aggregation
        self._resolved_tdaw = resolved_tdaw
        self._allow_python_fallback = allow_python_fallback
        self._previous_fingerprints: dict[str, dict[str, Any]] = {}
        self._histories: dict[str, dict[str, Any]] = {}
        self._reference_update: np.ndarray | None = None

    def aggregate(
        self,
        *,
        client_ids: list[str],
        updates: np.ndarray,
        sample_counts: list[int],
        validation_loss_deltas: list[float | None],
    ) -> VisibleAggregationResult:
        """Aggregate one round and advance this run's state on success."""
        method = self._aggregation.method
        if method == "tdaw":
            return self._aggregate_tdaw(
                client_ids=client_ids,
                updates=updates,
                sample_counts=sample_counts,
                validation_loss_deltas=validation_loss_deltas,
            )
        return self._aggregate_baseline(
            client_ids=client_ids,
            updates=updates,
            sample_counts=sample_counts,
        )

    def _aggregate_tdaw(
        self,
        *,
        client_ids: list[str],
        updates: np.ndarray,
        sample_counts: list[int],
        validation_loss_deltas: list[float | None],
    ) -> VisibleAggregationResult:
        variant = self._aggregation.tdaw_variant
        if variant is None:
            raise RuntimeError("validated TDAW config is missing aggregation.tdaw_variant")
        round_fingerprints, round_histories = _tdaw_state_inputs(
            variant,
            self._previous_fingerprints,
            self._histories,
        )
        output = aggregate_tdaw(
            client_ids=client_ids,
            updates=updates,
            sample_counts=sample_counts,
            reference=self._reference_update,
            previous_fingerprints=round_fingerprints,
            histories=round_histories,
            validation_loss_deltas=validation_loss_deltas,
            config=self._resolved_tdaw,
        )

        self._histories = {} if variant == "fingerprint_only" else output.next_histories
        if variant == "full":
            self._previous_fingerprints.update(output.next_fingerprints)
        self._reference_update = np.ascontiguousarray(output.aggregate, dtype=np.float64)

        return VisibleAggregationResult(
            aggregate=output.aggregate,
            decisions=output.decisions,
            fingerprints=output.fingerprints,
            diagnostics=output.diagnostics,
            timings=output.timings,
            aggregation_variant=variant,
            aggregation_backend="rust_tdaw",
            used_fallback=any(
                "fallback_keep_best" in decision.get("reason_codes", [])
                for decision in output.decisions
            ),
        )

    def _aggregate_baseline(
        self,
        *,
        client_ids: list[str],
        updates: np.ndarray,
        sample_counts: list[int],
    ) -> VisibleAggregationResult:
        method = self._aggregation.method
        aggregate, raw_decisions, timings = aggregate_baseline(
            method,
            updates,
            sample_counts,
            self._aggregation.trim_fraction,
            self._allow_python_fallback,
        )
        decisions = _baseline_decisions(raw_decisions, client_ids, method)
        self._reference_update = np.ascontiguousarray(aggregate, dtype=np.float64)
        return VisibleAggregationResult(
            aggregate=aggregate,
            decisions=decisions,
            fingerprints={},
            diagnostics={
                "accepted_client_count": len(client_ids),
                "aggregate_l2_norm": float(np.linalg.norm(aggregate)),
                "clipping_radius": None,
                "clipped_client_ids": [],
                "baseline": method,
                "explicit_client_weights": method == "fedavg",
            },
            timings=timings,
            aggregation_variant=None,
            aggregation_backend=str(timings["backend"]),
            used_fallback=False,
        )


def _baseline_decisions(
    raw_decisions: list[dict[str, Any]], client_ids: list[str], method: str
) -> list[dict[str, Any]]:
    decisions: list[dict[str, Any]] = []
    for index, decision in enumerate(raw_decisions):
        remapped = dict(decision)
        remapped["client_id"] = client_ids[index]
        if method in {"coordinate_median", "trimmed_mean"}:
            remapped["reason_codes"] = ["baseline_has_no_explicit_client_contribution"]
            remapped["raw_weight"] = 0.0
            remapped["normalized_weight"] = 0.0
            remapped["weight_is_defined"] = False
        else:
            remapped["weight_is_defined"] = True
        decisions.append(remapped)
    return decisions


def _tdaw_state_inputs(
    variant: str,
    previous_fingerprints: dict[str, dict[str, Any]],
    histories: dict[str, dict[str, Any]],
) -> tuple[dict[str, dict[str, Any]], dict[str, dict[str, Any]]]:
    if variant == "fingerprint_only":
        return {}, {}
    if variant == "temporal_ema":
        return {}, histories
    return previous_fingerprints, histories
