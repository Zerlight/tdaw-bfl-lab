from __future__ import annotations

from collections.abc import Iterable

import numpy as np
import pytest
from flwr.app import (
    ArrayRecord,
    ConfigRecord,
    Error,
    Message,
    MetricRecord,
    RecordDict,
)

from tdaw_fl.config import (
    AggregationConfig,
    DataConfig,
    ExecutionConfig,
    ExperimentConfig,
    RunConfig,
    TrainingConfig,
)
from tdaw_fl.experiment import sample_clients
from tdaw_fl.flower.identity import ManifestClientIdentity, RunIdentityResolver
from tdaw_fl.flower.protocol import (
    ARRAYS_KEY,
    CLIENT_CONFIG_JSON_KEY,
    CONFIG_KEY,
    ENFORCE_NODE_CONFIG_KEY,
    METRICS_KEY,
    NUM_EXAMPLES_KEY,
    NUM_PARTITIONS_KEY,
    PARTITION_ID_KEY,
    SERVER_ROUND_KEY,
)
from tdaw_fl.flower.strategy import (
    VisibleStrategyRoundResult,
    VisibleUpdateProtocolError,
    VisibleUpdateStrategy,
)
from tdaw_fl.visible import VisibleAggregationSession


class FakeGrid:
    def __init__(self, node_ids: Iterable[int]) -> None:
        self._node_ids = tuple(node_ids)

    def get_node_ids(self) -> Iterable[int]:
        return self._node_ids

    def create_message(
        self,
        content: RecordDict,
        message_type: str,
        dst_node_id: int,
        group_id: str,
        ttl: float | None = None,
    ) -> Message:
        return Message(
            content=content,
            message_type=message_type,
            dst_node_id=dst_node_id,
            group_id=group_id,
            ttl=ttl,
        )


NODE_IDENTITIES = (
    ManifestClientIdentity(101, 0, "client-00"),
    ManifestClientIdentity(305, 1, "client-01"),
    ManifestClientIdentity(207, 2, "client-02"),
)


def _config(*, client_fraction: float = 1.0) -> ExperimentConfig:
    return ExperimentConfig(
        run=RunConfig(name="flower-test", seed=73),
        data=DataConfig(num_clients=3),
        training=TrainingConfig(client_fraction=client_fraction),
        aggregation=AggregationConfig(
            method="tdaw",
            server_validation=False,
            tdaw_variant="full",
        ),
        execution=ExecutionConfig(mode="flower-visible"),
    )


def _session(config: ExperimentConfig) -> VisibleAggregationSession:
    return VisibleAggregationSession(
        run_id="test-run",
        aggregation=config.aggregation,
        resolved_tdaw={},
        allow_python_fallback=False,
    )


def _strategy(
    config: ExperimentConfig,
    *,
    round_results: list[VisibleStrategyRoundResult] | None = None,
) -> VisibleUpdateStrategy:
    return VisibleUpdateStrategy(
        identity_resolver=RunIdentityResolver(NODE_IDENTITIES),
        aggregation_session=_session(config),
        experiment_config=config,
        enforce_node_config=True,
        round_result_callback=None if round_results is None else round_results.append,
    )


def _configure(
    strategy: VisibleUpdateStrategy,
    base: np.ndarray,
    *,
    server_round: int = 1,
    extra_node_ids: Iterable[int] = (),
) -> list[Message]:
    grid = FakeGrid(
        [
            *(identity.observed_node_id for identity in reversed(NODE_IDENTITIES)),
            *extra_node_ids,
        ]
    )
    return list(
        strategy.configure_train(
            server_round,
            ArrayRecord([base]),
            ConfigRecord(),
            grid,  # type: ignore[arg-type]  # Fake implements the Grid methods used here.
        )
    )


def _reply(request: Message, update: np.ndarray, sample_count: int) -> Message:
    return Message(
        content=RecordDict(
            {
                ARRAYS_KEY: ArrayRecord([update]),
                METRICS_KEY: MetricRecord({NUM_EXAMPLES_KEY: sample_count}),
            }
        ),
        reply_to=request,
    )


def test_real_messages_match_shared_visible_aggregation() -> None:
    config = _config()
    round_results: list[VisibleStrategyRoundResult] = []
    strategy = _strategy(config, round_results=round_results)
    expected_session = _session(config)
    base = np.asarray([0.5, -0.25, 1.0, 0.0], dtype=np.float64)
    updates_by_node = {
        101: np.asarray([1.0, 1.1, 0.9, 1.0], dtype=np.float64),
        305: np.asarray([0.9, 1.0, 1.1, 1.0], dtype=np.float64),
        207: np.asarray([-5.0, -5.0, -5.0, -5.0], dtype=np.float64),
    }
    sample_counts_by_node = {101: 10, 305: 20, 207: 30}

    requests = _configure(strategy, base)
    assert [request.metadata.dst_node_id for request in requests] == [101, 305, 207]
    for request, identity in zip(requests, NODE_IDENTITIES, strict=True):
        train_config = request.content[CONFIG_KEY]
        assert isinstance(train_config, ConfigRecord)
        assert isinstance(train_config[CLIENT_CONFIG_JSON_KEY], bytes)
        assert train_config[SERVER_ROUND_KEY] == 1
        assert train_config[PARTITION_ID_KEY] == identity.partition_id
        assert train_config[NUM_PARTITIONS_KEY] == 3
        assert train_config[ENFORCE_NODE_CONFIG_KEY] is True

    replies = [
        _reply(
            request,
            updates_by_node[request.metadata.dst_node_id],
            sample_counts_by_node[request.metadata.dst_node_id],
        )
        for request in reversed(requests)
    ]
    arrays, metrics = strategy.aggregate_train(1, replies)
    expected = expected_session.aggregate(
        client_ids=[identity.client_id for identity in NODE_IDENTITIES],
        updates=np.stack(
            [updates_by_node[identity.observed_node_id] for identity in NODE_IDENTITIES]
        ),
        sample_counts=[
            sample_counts_by_node[identity.observed_node_id] for identity in NODE_IDENTITIES
        ],
        validation_loss_deltas=[None, None, None],
    )

    assert isinstance(arrays, ArrayRecord)
    np.testing.assert_array_equal(arrays.to_numpy_ndarrays()[0], base + expected.aggregate)
    assert isinstance(metrics, MetricRecord)
    assert metrics["num-replies"] == 3
    assert len(round_results) == 1
    actual_round = round_results[0]
    assert [identity.client_id for identity in actual_round.identities] == [
        "client-00",
        "client-01",
        "client-02",
    ]
    np.testing.assert_array_equal(
        actual_round.updates,
        np.stack([updates_by_node[101], updates_by_node[305], updates_by_node[207]]),
    )
    np.testing.assert_array_equal(actual_round.aggregation.aggregate, expected.aggregate)
    assert actual_round.aggregation.decisions == expected.decisions
    np.testing.assert_array_equal(actual_round.updated_global, base + expected.aggregate)
    assert actual_round.aggregation_wall_ms >= 0.0
    assert actual_round.round_wall_ms >= actual_round.aggregation_wall_ms


def test_subset_selection_matches_local_reference() -> None:
    config = _config(client_fraction=0.5)
    strategy = _strategy(config)
    requests = _configure(strategy, np.zeros(2), server_round=4)
    node_to_client = {identity.observed_node_id: identity.client_id for identity in NODE_IDENTITIES}

    selected_clients = sorted(node_to_client[request.metadata.dst_node_id] for request in requests)
    assert selected_clients == sample_clients(
        [identity.client_id for identity in NODE_IDENTITIES],
        config.clients_per_round,
        config.run.seed,
        4,
    )


def test_inactive_fleet_nodes_are_not_selected_for_the_run() -> None:
    strategy = _strategy(_config())

    requests = _configure(
        strategy,
        np.zeros(2),
        extra_node_ids=(401, 402, 403, 404, 405, 406, 407),
    )

    assert {request.metadata.dst_node_id for request in requests} == {
        identity.observed_node_id for identity in NODE_IDENTITIES
    }


def test_unknown_and_duplicate_reply_identities_are_rejected() -> None:
    config = _config()
    base = np.zeros(2, dtype=np.float64)

    unknown_strategy = _strategy(config)
    _configure(unknown_strategy, base)
    unknown_request = Message(content=RecordDict(), dst_node_id=999, message_type="train")
    unknown_reply = _reply(unknown_request, np.ones(2), 1)
    with pytest.raises(ValueError, match="unknown observed Flower node ID: 999"):
        unknown_strategy.aggregate_train(1, [unknown_reply])

    duplicate_strategy = _strategy(config)
    requests = _configure(duplicate_strategy, base)
    reply = _reply(requests[0], np.ones(2), 1)
    with pytest.raises(ValueError, match="duplicate reply from observed Flower node ID"):
        duplicate_strategy.aggregate_train(1, [reply, reply])


def test_reply_from_known_but_unselected_client_is_rejected() -> None:
    config = _config(client_fraction=0.5)
    strategy = _strategy(config)
    selected_requests = _configure(strategy, np.zeros(2))
    selected_node_ids = {request.metadata.dst_node_id for request in selected_requests}
    unselected_identity = next(
        identity
        for identity in NODE_IDENTITIES
        if identity.observed_node_id not in selected_node_ids
    )
    unsolicited_request = Message(
        content=RecordDict(),
        dst_node_id=unselected_identity.observed_node_id,
        message_type="train",
        group_id="1",
    )

    with pytest.raises(
        VisibleUpdateProtocolError,
        match=f"unselected manifest clients: {unselected_identity.client_id}",
    ):
        strategy.aggregate_train(1, [_reply(unsolicited_request, np.ones(2), 1)])


def test_missing_selected_reply_is_rejected_before_aggregation() -> None:
    strategy = _strategy(_config())
    requests = _configure(strategy, np.zeros(2))
    replies = [_reply(request, np.ones(2), 1) for request in requests[:-1]]

    with pytest.raises(
        VisibleUpdateProtocolError,
        match="missing training replies from selected manifest clients: client-02",
    ):
        strategy.aggregate_train(1, replies)


def test_flower_error_reply_is_rejected_before_aggregation() -> None:
    strategy = _strategy(_config())
    request = _configure(strategy, np.zeros(2))[0]
    reply = Message(error=Error(code=7, reason="worker failed"), reply_to=request)

    with pytest.raises(
        VisibleUpdateProtocolError,
        match=r"training error from client-00 \(code 7\): worker failed",
    ):
        strategy.aggregate_train(1, [reply])


def test_dimension_mismatch_is_rejected_before_shared_aggregation() -> None:
    strategy = _strategy(_config())
    requests = _configure(strategy, np.zeros(2))
    replies = [_reply(request, np.ones(3), 1) for request in requests]

    with pytest.raises(
        VisibleUpdateProtocolError,
        match="model delta dimension does not match the configured global model",
    ):
        strategy.aggregate_train(1, replies)


def test_manifest_must_cover_every_experiment_partition() -> None:
    config = _config()
    resolver = RunIdentityResolver(NODE_IDENTITIES[:2])

    with pytest.raises(
        ValueError,
        match=r"identity manifest does not match experiment partitions: "
        r"missing=\['client-02'\]",
    ):
        VisibleUpdateStrategy(
            identity_resolver=resolver,
            aggregation_session=_session(config),
            experiment_config=config,
            enforce_node_config=True,
        )


def test_enabled_server_validation_requires_trusted_server_callback() -> None:
    config = _config()
    config = ExperimentConfig(
        run=config.run,
        model=config.model,
        data=config.data,
        training=config.training,
        aggregation=AggregationConfig(
            method="tdaw",
            server_validation=True,
            tdaw_variant="full",
        ),
        attack=config.attack,
        execution=config.execution,
    )

    with pytest.raises(
        ValueError,
        match="server validation is enabled but validation_loss_deltas_fn was not provided",
    ):
        _strategy(config)
