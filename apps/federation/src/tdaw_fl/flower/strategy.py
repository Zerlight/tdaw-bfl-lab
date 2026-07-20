"""Flower strategy for manifest-bound visible model updates."""

from __future__ import annotations

import math
import time
from collections.abc import Callable, Iterable
from dataclasses import dataclass
from typing import Any

import numpy as np
from flwr.app import ArrayRecord, ConfigRecord, Message, MessageType, MetricRecord, RecordDict
from flwr.serverapp import Grid
from flwr.serverapp.strategy import FedAvg

from ..config import ExperimentConfig
from ..experiment import sample_clients
from ..visible import VisibleAggregationResult, VisibleAggregationSession
from .identity import ManifestClientIdentity, RunIdentityResolver
from .protocol import (
    ARRAYS_KEY,
    CLIENT_CONFIG_JSON_KEY,
    CONFIG_KEY,
    ENFORCE_NODE_CONFIG_KEY,
    METRICS_KEY,
    NUM_EXAMPLES_KEY,
    NUM_PARTITIONS_KEY,
    PARTITION_ID_KEY,
    SERVER_ROUND_KEY,
    encode_client_config,
    single_vector,
)

ValidationLossDeltasFn = Callable[[int, np.ndarray, np.ndarray], list[float | None]]


class VisibleUpdateProtocolError(ValueError):
    """Raised when a Flower training reply violates the visible-update contract."""


@dataclass(frozen=True)
class VisibleStrategyRoundResult:
    """Trusted transport inputs and aggregation output for one completed round."""

    server_round: int
    base_vector: np.ndarray
    identities: tuple[ManifestClientIdentity, ...]
    updates: np.ndarray
    client_metrics: tuple[MetricRecord, ...]
    aggregation: VisibleAggregationResult
    updated_global: np.ndarray
    aggregation_wall_ms: float
    round_wall_ms: float


RoundResultCallback = Callable[[VisibleStrategyRoundResult], None]
RoundConfiguredCallback = Callable[[int, np.ndarray, tuple[ManifestClientIdentity, ...]], None]


class VisibleUpdateStrategy(FedAvg):
    """Resolve Flower replies through a run manifest and aggregate their deltas."""

    def __init__(
        self,
        *,
        identity_resolver: RunIdentityResolver,
        aggregation_session: VisibleAggregationSession,
        experiment_config: ExperimentConfig,
        enforce_node_config: bool,
        validation_loss_deltas_fn: ValidationLossDeltasFn | None = None,
        round_configured_callback: RoundConfiguredCallback | None = None,
        round_result_callback: RoundResultCallback | None = None,
    ) -> None:
        if experiment_config.execution.mode != "flower-visible":
            raise ValueError("VisibleUpdateStrategy requires execution.mode='flower-visible'")
        if not isinstance(enforce_node_config, bool):
            raise TypeError("enforce_node_config must be a boolean")
        if experiment_config.aggregation.server_validation and validation_loss_deltas_fn is None:
            raise ValueError(
                "server validation is enabled but validation_loss_deltas_fn was not provided"
            )

        super().__init__(
            fraction_train=1.0,
            fraction_evaluate=0.0,
            min_train_nodes=experiment_config.clients_per_round,
            min_available_nodes=experiment_config.data.num_clients,
            arrayrecord_key=ARRAYS_KEY,
            configrecord_key=CONFIG_KEY,
        )
        self._identity_resolver = identity_resolver
        self._aggregation_session = aggregation_session
        self._experiment_config = experiment_config
        self._client_config_json = encode_client_config(experiment_config)
        self._enforce_node_config = enforce_node_config
        self._validation_loss_deltas_fn = validation_loss_deltas_fn
        self._round_configured_callback = round_configured_callback
        self._round_result_callback = round_result_callback
        self._configured_round: int | None = None
        self._configured_node_ids: frozenset[int] = frozenset()
        self._base_vector: np.ndarray | None = None
        self._round_started_at: float | None = None
        self._last_round_result: VisibleStrategyRoundResult | None = None

        identities = [
            identity_resolver.resolve(node_id) for node_id in identity_resolver.observed_node_ids
        ]
        expected_client_ids = {
            f"client-{partition_id:02d}"
            for partition_id in range(experiment_config.data.num_clients)
        }
        actual_client_ids = {identity.client_id for identity in identities}
        if actual_client_ids != expected_client_ids:
            missing = sorted(expected_client_ids - actual_client_ids)
            extra = sorted(actual_client_ids - expected_client_ids)
            raise ValueError(
                "identity manifest does not match experiment partitions: "
                f"missing={missing}, extra={extra}"
            )

    @property
    def last_round_result(self) -> VisibleStrategyRoundResult | None:
        """Return the most recent completed round without retaining full history."""
        return self._last_round_result

    def configure_train(
        self,
        server_round: int,
        arrays: ArrayRecord,
        config: ConfigRecord,
        grid: Grid,
    ) -> Iterable[Message]:
        """Send the global model and authoritative partition assignment."""
        round_started_at = time.perf_counter()
        if self._configured_round is not None:
            raise RuntimeError(f"round {self._configured_round} is still awaiting aggregation")
        del config
        base_vector = single_vector(arrays, label="global model")
        selected = self._selected_identities(server_round)

        registered_node_ids = frozenset(self._identity_resolver.observed_node_ids)
        reported_node_ids = list(grid.get_node_ids())
        if len(reported_node_ids) != len(set(reported_node_ids)):
            raise RuntimeError("Flower Grid returned duplicate observed node IDs")
        available = {
            identity.client_id: identity
            for identity in self._identity_resolver.resolve_round(
                node_id for node_id in reported_node_ids if node_id in registered_node_ids
            )
        }
        unavailable = [
            identity.client_id for identity in selected if identity.client_id not in available
        ]
        if unavailable:
            raise RuntimeError(
                "selected manifest-backed Flower nodes are unavailable: " + ", ".join(unavailable)
            )

        configured_identities = tuple(available[identity.client_id] for identity in selected)
        self._configured_round = server_round
        self._configured_node_ids = frozenset(
            identity.observed_node_id for identity in configured_identities
        )
        self._base_vector = base_vector
        self._round_started_at = round_started_at
        if self._round_configured_callback is not None:
            self._round_configured_callback(
                server_round,
                base_vector.copy(),
                configured_identities,
            )
        messages: list[Message] = []
        for identity in configured_identities:
            train_config = ConfigRecord(
                {
                    CLIENT_CONFIG_JSON_KEY: self._client_config_json,
                    SERVER_ROUND_KEY: server_round,
                    PARTITION_ID_KEY: identity.partition_id,
                    NUM_PARTITIONS_KEY: self._experiment_config.data.num_clients,
                    ENFORCE_NODE_CONFIG_KEY: self._enforce_node_config,
                }
            )
            content = RecordDict({ARRAYS_KEY: arrays, CONFIG_KEY: train_config})
            messages.append(
                grid.create_message(
                    content=content,
                    message_type=MessageType.TRAIN,
                    dst_node_id=identity.observed_node_id,
                    group_id=str(server_round),
                )
            )
        return messages

    def aggregate_train(
        self, server_round: int, replies: Iterable[Message]
    ) -> tuple[ArrayRecord | None, MetricRecord | None]:
        """Validate visible replies, delegate aggregation, and apply the delta."""
        if (
            self._configured_round != server_round
            or self._base_vector is None
            or self._round_started_at is None
        ):
            raise RuntimeError(f"round {server_round} was not configured before aggregation")

        reply_list = list(replies)
        if not reply_list:
            raise VisibleUpdateProtocolError(f"round {server_round} returned no training replies")
        identities = self._identity_resolver.resolve_round(
            reply.metadata.src_node_id for reply in reply_list
        )
        unexpected = sorted(
            identity.client_id
            for identity in identities
            if identity.observed_node_id not in self._configured_node_ids
        )
        if unexpected:
            raise VisibleUpdateProtocolError(
                "received training replies from unselected manifest clients: "
                + ", ".join(unexpected)
            )
        ordered: list[tuple[ManifestClientIdentity, np.ndarray, int, MetricRecord]] = []
        for identity, reply in zip(identities, reply_list, strict=True):
            ordered.append(self._decode_reply(server_round, identity, reply))
        replied_node_ids = {identity.observed_node_id for identity in identities}
        missing = sorted(
            self._identity_resolver.resolve(node_id).client_id
            for node_id in self._configured_node_ids - replied_node_ids
        )
        if missing:
            raise VisibleUpdateProtocolError(
                "missing training replies from selected manifest clients: " + ", ".join(missing)
            )
        ordered.sort(key=lambda item: item[0].client_id)

        base_vector = self._base_vector
        updates = np.ascontiguousarray(
            np.stack([update for _, update, _, _ in ordered]), dtype=np.float64
        )
        if updates.shape[1] != base_vector.size:
            raise VisibleUpdateProtocolError(
                "model delta dimension does not match the configured global model: "
                f"expected {base_vector.size}, got {updates.shape[1]}"
            )

        validation_loss_deltas = self._validation_loss_deltas(server_round, base_vector, updates)
        aggregation_started_at = time.perf_counter()
        result = self._aggregation_session.aggregate(
            client_ids=[identity.client_id for identity, _, _, _ in ordered],
            updates=updates,
            sample_counts=[sample_count for _, _, sample_count, _ in ordered],
            validation_loss_deltas=validation_loss_deltas,
        )
        aggregation_wall_ms = (time.perf_counter() - aggregation_started_at) * 1000.0
        round_wall_ms = (time.perf_counter() - self._round_started_at) * 1000.0
        updated_global = np.ascontiguousarray(base_vector + result.aggregate, dtype=np.float64)
        round_result = VisibleStrategyRoundResult(
            server_round=server_round,
            base_vector=base_vector.copy(),
            identities=tuple(identity for identity, _, _, _ in ordered),
            updates=updates.copy(),
            client_metrics=tuple(metrics for _, _, _, metrics in ordered),
            aggregation=result,
            updated_global=updated_global.copy(),
            aggregation_wall_ms=aggregation_wall_ms,
            round_wall_ms=round_wall_ms,
        )
        self._last_round_result = round_result
        if self._round_result_callback is not None:
            self._round_result_callback(round_result)

        self._configured_round = None
        self._configured_node_ids = frozenset()
        self._base_vector = None
        self._round_started_at = None
        metrics = MetricRecord(
            {
                "num-replies": len(ordered),
                "accepted-count": sum(bool(item["accepted"]) for item in result.decisions),
                "rejected-count": sum(not bool(item["accepted"]) for item in result.decisions),
                "aggregate-l2-norm": float(np.linalg.norm(result.aggregate)),
            }
        )
        return ArrayRecord([updated_global]), metrics

    def _selected_identities(self, server_round: int) -> list[ManifestClientIdentity]:
        identities = sorted(
            (
                self._identity_resolver.resolve(node_id)
                for node_id in self._identity_resolver.observed_node_ids
            ),
            key=lambda identity: identity.client_id,
        )
        selected_client_ids = set(
            sample_clients(
                [identity.client_id for identity in identities],
                self._experiment_config.clients_per_round,
                self._experiment_config.run.seed,
                server_round,
            )
        )
        return [identity for identity in identities if identity.client_id in selected_client_ids]

    def _decode_reply(
        self, server_round: int, identity: ManifestClientIdentity, reply: Message
    ) -> tuple[ManifestClientIdentity, np.ndarray, int, MetricRecord]:
        if reply.metadata.group_id != str(server_round):
            raise VisibleUpdateProtocolError(
                f"training reply from {identity.client_id} belongs to group "
                f"{reply.metadata.group_id!r}, expected {server_round!r}"
            )
        if reply.has_error():
            error = reply.error
            reason = "" if error.reason is None else f": {error.reason}"
            raise VisibleUpdateProtocolError(
                f"training error from {identity.client_id} (code {error.code}){reason}"
            )
        if not reply.has_content():
            raise VisibleUpdateProtocolError(
                f"training reply from {identity.client_id} has no content"
            )

        arrays = reply.content.get(ARRAYS_KEY)
        metrics = reply.content.get(METRICS_KEY)
        if not isinstance(arrays, ArrayRecord):
            raise VisibleUpdateProtocolError(
                f"training reply from {identity.client_id} is missing ArrayRecord {ARRAYS_KEY!r}"
            )
        if not isinstance(metrics, MetricRecord):
            raise VisibleUpdateProtocolError(
                f"training reply from {identity.client_id} is missing MetricRecord {METRICS_KEY!r}"
            )
        try:
            update = single_vector(arrays, label=f"model delta from {identity.client_id}")
        except ValueError as error:
            raise VisibleUpdateProtocolError(str(error)) from error

        sample_count: Any = metrics.get(NUM_EXAMPLES_KEY)
        if isinstance(sample_count, bool) or not isinstance(sample_count, int) or sample_count <= 0:
            raise VisibleUpdateProtocolError(
                f"{NUM_EXAMPLES_KEY} from {identity.client_id} must be a positive integer"
            )
        return identity, update, sample_count, metrics

    def _validation_loss_deltas(
        self, server_round: int, base_vector: np.ndarray, updates: np.ndarray
    ) -> list[float | None]:
        if self._validation_loss_deltas_fn is None:
            return [None] * len(updates)
        values = self._validation_loss_deltas_fn(server_round, base_vector.copy(), updates.copy())
        if len(values) != len(updates):
            raise ValueError(
                "validation_loss_deltas_fn returned the wrong number of values: "
                f"expected {len(updates)}, got {len(values)}"
            )
        for value in values:
            if value is not None and (
                isinstance(value, bool)
                or not isinstance(value, (int, float))
                or not math.isfinite(value)
            ):
                raise ValueError(
                    "validation_loss_deltas_fn must return only finite numbers or None"
                )
        return [None if value is None else float(value) for value in values]


def build_visible_update_strategy(
    *,
    identity_resolver: RunIdentityResolver,
    aggregation_session: VisibleAggregationSession,
    experiment_config: ExperimentConfig,
    enforce_node_config: bool,
    validation_loss_deltas_fn: ValidationLossDeltasFn | None = None,
    round_configured_callback: RoundConfiguredCallback | None = None,
    round_result_callback: RoundResultCallback | None = None,
) -> VisibleUpdateStrategy:
    """Build the run-scoped visible-update strategy."""
    return VisibleUpdateStrategy(
        identity_resolver=identity_resolver,
        aggregation_session=aggregation_session,
        experiment_config=experiment_config,
        enforce_node_config=enforce_node_config,
        validation_loss_deltas_fn=validation_loss_deltas_fn,
        round_configured_callback=round_configured_callback,
        round_result_callback=round_result_callback,
    )
