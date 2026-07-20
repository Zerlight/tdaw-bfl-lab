"""Aggregate-only Flower SecAgg+ workflow and FedAvg adapter."""

from __future__ import annotations

import time
from collections.abc import Callable, Iterable
from dataclasses import dataclass

import numpy as np
from flwr.app import ArrayRecord, ConfigRecord, Context, Message, MetricRecord, RecordDict
from flwr.common import FitIns, FitRes, Parameters, Scalar, parameters_to_ndarrays
from flwr.server import Grid
from flwr.server.client_manager import ClientManager
from flwr.server.client_proxy import ClientProxy
from flwr.server.compat.legacy_context import LegacyContext
from flwr.server.strategy import FedAvg
from flwr.server.workflow import SecAggPlusWorkflow
from flwr.server.workflow.constant import MAIN_CONFIGS_RECORD
from flwr.server.workflow.constant import Key as WorkflowKey
from flwr.server.workflow.secure_aggregation.secaggplus_workflow import WorkflowState
from flwr.supercore.run import Run

from ..config import ExperimentConfig, SecAggPlusConfig
from ..experiment import sample_clients
from .identity import RunIdentityResolver
from .protocol import (
    CLIENT_CONFIG_JSON_KEY,
    NUM_PARTITIONS_KEY,
    SERVER_ROUND_KEY,
    encode_client_config,
)


@dataclass(frozen=True)
class SecAggPlusAggregateResult:
    """The one aggregate exposed by the official workflow for a completed round."""

    server_round: int
    updated_global: np.ndarray


@dataclass(frozen=True)
class SecAggPlusProtocolResult:
    """Aggregate protocol observations from one four-stage SecAgg+ workflow."""

    server_round: int
    num_shares: int
    threshold: int
    sampled_client_count: int
    contributing_client_count: int
    setup_ms: float
    share_keys_ms: float
    collect_masked_vectors_ms: float
    unmask_ms: float
    protocol_ms: float
    payload_bytes_sent: int
    payload_bytes_received: int


RoundConfiguredCallback = Callable[[int, np.ndarray, int, float], None]
ProtocolCompletedCallback = Callable[[SecAggPlusProtocolResult], None]


def flower_record_payload_bytes(message: Message) -> int:
    """Count record payload bytes using Flower's official message-size convention."""
    if not message.has_content():
        return 0
    return sum(_record_payload_bytes(record) for record in message.content.values())


def _record_payload_bytes(record: ArrayRecord | ConfigRecord | MetricRecord) -> int:
    """Apply ``count_bytes`` while preserving its semantics for empty config lists.

    Flower's ``ConfigRecord.count_bytes`` indexes the first list element and raises
    for a valid empty list. Such a value contributes zero value bytes and still
    contributes the byte length of its key, exactly as the same implementation does
    for non-empty values.
    """
    if isinstance(record, ConfigRecord):
        total = 0
        for key, value in record.items():
            if isinstance(value, list) and not value:
                total += len(key)
                continue
            total += ConfigRecord({key: value}).count_bytes()
        return total
    return record.count_bytes()


class PayloadCountingGrid(Grid):
    """Delegate Grid operations while totaling application-record payload bytes."""

    def __init__(self, delegate: Grid) -> None:
        self._delegate = delegate
        self.bytes_sent = 0
        self.bytes_received = 0

    def set_run(self, run: Run) -> None:
        self._delegate.set_run(run)

    @property
    def run(self) -> Run:
        return self._delegate.run

    def create_message(
        self,
        content: RecordDict,
        message_type: str,
        dst_node_id: int,
        group_id: str,
        ttl: float | None = None,
    ) -> Message:
        return self._delegate.create_message(
            content=content,
            message_type=message_type,
            dst_node_id=dst_node_id,
            group_id=group_id,
            ttl=ttl,
        )

    def get_node_ids(self) -> Iterable[int]:
        return self._delegate.get_node_ids()

    def push_messages(self, messages: Iterable[Message]) -> Iterable[str]:
        return self._delegate.push_messages(messages)

    def pull_messages(self, message_ids: Iterable[str]) -> Iterable[Message]:
        return self._delegate.pull_messages(message_ids)

    def send_and_receive(
        self,
        messages: Iterable[Message],
        *,
        timeout: float | None = None,
    ) -> Iterable[Message]:
        requests = list(messages)
        self.bytes_sent += sum(flower_record_payload_bytes(message) for message in requests)
        replies = list(self._delegate.send_and_receive(requests, timeout=timeout))
        self.bytes_received += sum(flower_record_payload_bytes(message) for message in replies)
        return replies


class AggregateOnlyFedAvg(FedAvg):
    """FedAvg boundary that retains only the aggregate produced by SecAgg+."""

    def __init__(
        self,
        *,
        config: ExperimentConfig,
        initial_parameters: Parameters,
        evaluate_fn: Callable[
            [int, list[np.ndarray], dict[str, Scalar]],
            tuple[float, dict[str, Scalar]] | None,
        ],
        identity_resolver: RunIdentityResolver,
        round_configured_callback: RoundConfiguredCallback,
    ) -> None:
        if config.execution.mode != "flower-secaggplus":
            raise ValueError("AggregateOnlyFedAvg requires flower-secaggplus mode")
        self._config = config
        self._client_config = encode_client_config(config)
        self._identity_resolver = identity_resolver
        self._round_configured_callback = round_configured_callback
        self._configured_round: int | None = None
        self._round_results: dict[int, SecAggPlusAggregateResult] = {}
        super().__init__(
            fraction_fit=config.training.client_fraction,
            fraction_evaluate=0.0,
            min_fit_clients=config.clients_per_round,
            min_available_clients=config.data.num_clients,
            evaluate_fn=evaluate_fn,
            on_fit_config_fn=self._fit_config,
            initial_parameters=initial_parameters,
        )

    def configure_fit(
        self,
        server_round: int,
        parameters: Parameters,
        client_manager: ClientManager,
    ) -> list[tuple[ClientProxy, FitIns]]:
        """Configure one aggregate-only round without retaining selected identities."""
        round_started_at = time.perf_counter()
        if self._configured_round is not None:
            raise RuntimeError(f"round {self._configured_round} is still awaiting aggregation")

        available = list(client_manager.all().values())
        expected_node_ids = frozenset(self._identity_resolver.observed_node_ids)
        available_by_node = {client.node_id: client for client in available}
        if len(available_by_node) != len(available):
            raise RuntimeError("Flower client manager returned duplicate observed node IDs")
        identities = self._identity_resolver.resolve_round(
            node_id for node_id in available_by_node if node_id in expected_node_ids
        )
        actual_node_ids = frozenset(identity.observed_node_id for identity in identities)
        if actual_node_ids != expected_node_ids:
            missing = sorted(expected_node_ids - actual_node_ids)
            raise RuntimeError(
                "active Flower clients are missing from the SecAgg+ run manifest prefix: "
                f"missing={missing}"
            )

        clients_by_node = {
            identity.observed_node_id: available_by_node[identity.observed_node_id]
            for identity in identities
        }
        ordered_identities = sorted(identities, key=lambda identity: identity.client_id)
        selected_client_ids = set(
            sample_clients(
                [identity.client_id for identity in ordered_identities],
                self._config.clients_per_round,
                self._config.run.seed,
                server_round,
            )
        )
        selected_node_ids = [
            identity.observed_node_id
            for identity in ordered_identities
            if identity.client_id in selected_client_ids
        ]
        fit_ins = FitIns(parameters, self._fit_config(server_round))
        configured = [(clients_by_node[node_id], fit_ins) for node_id in selected_node_ids]
        global_vector = _single_finite_vector(parameters, "SecAgg+ global model")
        self._configured_round = server_round
        self._round_configured_callback(
            server_round,
            global_vector.copy(),
            len(configured),
            round_started_at,
        )
        return configured

    def aggregate_fit(
        self,
        server_round: int,
        results: list[tuple[ClientProxy, FitRes]],
        failures: list[tuple[ClientProxy, FitRes] | BaseException],
    ) -> tuple[Parameters | None, dict[str, Scalar]]:
        """Accept Flower's reconstructed aggregate and discard individual metadata."""
        if self._configured_round != server_round:
            raise RuntimeError(f"round {server_round} was not configured before aggregation")
        aggregated_parameters, _ = super().aggregate_fit(server_round, results, failures)
        if aggregated_parameters is None:
            raise RuntimeError(f"SecAgg+ round {server_round} produced no aggregate")
        updated_global = _single_finite_vector(
            aggregated_parameters,
            "SecAgg+ reconstructed aggregate",
        )
        self._round_results[server_round] = SecAggPlusAggregateResult(
            server_round=server_round,
            updated_global=updated_global.copy(),
        )
        self._configured_round = None
        return aggregated_parameters, {}

    def take_round_result(self, server_round: int) -> SecAggPlusAggregateResult:
        """Move one completed aggregate out of the strategy."""
        try:
            return self._round_results.pop(server_round)
        except KeyError as error:
            raise RuntimeError(
                f"SecAgg+ round {server_round} completed without an aggregate result"
            ) from error

    def _fit_config(self, server_round: int) -> dict[str, Scalar]:
        return {
            CLIENT_CONFIG_JSON_KEY: self._client_config,
            SERVER_ROUND_KEY: server_round,
            NUM_PARTITIONS_KEY: self._config.data.num_clients,
        }


class MeasuredSecAggPlusWorkflow(SecAggPlusWorkflow):
    """Official SecAgg+ workflow with aggregate stage walls and payload totals."""

    def __init__(
        self,
        config: SecAggPlusConfig,
        *,
        completed_callback: ProtocolCompletedCallback,
    ) -> None:
        super().__init__(
            num_shares=config.num_shares,
            reconstruction_threshold=config.reconstruction_threshold,
            max_weight=config.max_weight,
            clipping_range=config.clipping_range,
            quantization_range=config.quantization_range,
            modulus_range=config.modulus_range,
            timeout=config.timeout_seconds,
        )
        self._completed_callback = completed_callback
        self._stage_ms: dict[str, float] = {}
        self._stage_success: dict[str, bool] = {}
        self._num_shares = 0
        self._threshold = 0
        self._sampled_client_count = 0
        self._contributing_client_count = 0

    def __call__(self, grid: Grid, context: Context) -> None:
        """Run all official stages and fail if the workflow halts without an aggregate."""
        self._stage_ms = {}
        self._stage_success = {}
        self._num_shares = 0
        self._threshold = 0
        self._sampled_client_count = 0
        self._contributing_client_count = 0
        measured_grid = PayloadCountingGrid(grid)
        started = time.perf_counter()
        super().__call__(measured_grid, context)
        protocol_ms = (time.perf_counter() - started) * 1000.0

        expected_stages = (
            "setup",
            "share_keys",
            "collect_masked_vectors",
            "unmask",
        )
        incomplete = [
            stage for stage in expected_stages if not self._stage_success.get(stage, False)
        ]
        if incomplete:
            raise RuntimeError(
                "Flower SecAgg+ halted before producing an aggregate; incomplete stages: "
                + ", ".join(incomplete)
            )
        if not isinstance(context, LegacyContext):
            raise TypeError("SecAgg+ workflow requires Flower LegacyContext")
        round_value = context.state.config_records[MAIN_CONFIGS_RECORD][WorkflowKey.CURRENT_ROUND]
        if isinstance(round_value, bool) or not isinstance(round_value, int):
            raise RuntimeError("Flower SecAgg+ workflow did not expose a numeric round")
        self._completed_callback(
            SecAggPlusProtocolResult(
                server_round=round_value,
                num_shares=self._num_shares,
                threshold=self._threshold,
                sampled_client_count=self._sampled_client_count,
                contributing_client_count=self._contributing_client_count,
                setup_ms=self._stage_ms["setup"],
                share_keys_ms=self._stage_ms["share_keys"],
                collect_masked_vectors_ms=self._stage_ms["collect_masked_vectors"],
                unmask_ms=self._stage_ms["unmask"],
                protocol_ms=protocol_ms,
                payload_bytes_sent=measured_grid.bytes_sent,
                payload_bytes_received=measured_grid.bytes_received,
            )
        )

    def setup_stage(
        self,
        grid: Grid,
        context: LegacyContext,
        state: WorkflowState,
    ) -> bool:
        started = time.perf_counter()
        result = super().setup_stage(grid, context, state)
        self._stage_ms["setup"] = (time.perf_counter() - started) * 1000.0
        self._stage_success["setup"] = result
        self._num_shares = state.num_shares
        self._threshold = state.threshold
        self._sampled_client_count = len(state.sampled_node_ids)
        return result

    def share_keys_stage(
        self,
        grid: Grid,
        context: LegacyContext,
        state: WorkflowState,
    ) -> bool:
        started = time.perf_counter()
        result = super().share_keys_stage(grid, context, state)
        self._stage_ms["share_keys"] = (time.perf_counter() - started) * 1000.0
        self._stage_success["share_keys"] = result
        return result

    def collect_masked_vectors_stage(
        self,
        grid: Grid,
        context: LegacyContext,
        state: WorkflowState,
    ) -> bool:
        started = time.perf_counter()
        result = super().collect_masked_vectors_stage(grid, context, state)
        self._stage_ms["collect_masked_vectors"] = (time.perf_counter() - started) * 1000.0
        self._stage_success["collect_masked_vectors"] = result
        self._contributing_client_count = len(state.active_node_ids)
        return result

    def unmask_stage(
        self,
        grid: Grid,
        context: LegacyContext,
        state: WorkflowState,
    ) -> bool:
        started = time.perf_counter()
        result = super().unmask_stage(grid, context, state)
        self._stage_ms["unmask"] = (time.perf_counter() - started) * 1000.0
        self._stage_success["unmask"] = result
        return result


def build_secaggplus_profile(
    *,
    config: ExperimentConfig,
    initial_parameters: Parameters,
    evaluate_fn: Callable[
        [int, list[np.ndarray], dict[str, Scalar]],
        tuple[float, dict[str, Scalar]] | None,
    ],
    identity_resolver: RunIdentityResolver,
    round_configured_callback: RoundConfiguredCallback,
    protocol_completed_callback: ProtocolCompletedCallback,
) -> tuple[AggregateOnlyFedAvg, MeasuredSecAggPlusWorkflow]:
    """Build the official aggregate-only strategy/workflow pair."""
    if config.secaggplus is None:
        raise ValueError("flower-secaggplus requires protocol configuration")
    strategy = AggregateOnlyFedAvg(
        config=config,
        initial_parameters=initial_parameters,
        evaluate_fn=evaluate_fn,
        identity_resolver=identity_resolver,
        round_configured_callback=round_configured_callback,
    )
    workflow = MeasuredSecAggPlusWorkflow(
        config.secaggplus,
        completed_callback=protocol_completed_callback,
    )
    return strategy, workflow


def _single_finite_vector(parameters: Parameters, label: str) -> np.ndarray:
    arrays = parameters_to_ndarrays(parameters)
    if len(arrays) != 1:
        raise ValueError(f"{label} must contain exactly one array")
    vector = np.ascontiguousarray(arrays[0], dtype=np.float64)
    if vector.ndim != 1 or vector.size == 0 or not np.isfinite(vector).all():
        raise ValueError(f"{label} must be one finite non-empty vector")
    return vector
