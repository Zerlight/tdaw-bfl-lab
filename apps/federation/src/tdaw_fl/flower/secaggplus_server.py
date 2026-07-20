"""ServerApp execution for the aggregate-only Flower SecAgg+ comparison."""

from __future__ import annotations

import json
import time
import traceback
from collections.abc import Sized
from dataclasses import asdict
from typing import Any, cast

from flwr.app import Context
from flwr.common import ndarrays_to_parameters
from flwr.server import Grid, LegacyContext, ServerConfig
from flwr.server.workflow import DefaultWorkflow

from ..attacks import select_malicious_clients
from ..config import ExperimentConfig
from ..data import DatasetBundle, load_mnist_bundle
from ..events import EventWriter, environment_snapshot, hash_json, write_json
from ..experiment import resolve_device, set_global_determinism
from ..model import build_model, model_vector
from ..seeding import derived_seed
from .protocol import canonical_flower_run_id
from .run_registry import FlowerRunRegistration
from .secaggplus import (
    AggregateOnlyFedAvg,
    SecAggPlusProtocolResult,
    build_secaggplus_profile,
)
from .secaggplus_recorder import SecAggPlusRunRecorder


def run_secaggplus(
    grid: Grid,
    context: Context,
    registration: FlowerRunRegistration,
) -> None:
    """Run one registered aggregate-only comparison on the long-lived federation."""
    config = registration.config
    if config.execution.mode != "flower-secaggplus" or config.secaggplus is None:
        raise ValueError("SecAgg+ server path requires flower-secaggplus configuration")
    run_id = registration.project_run_id
    flower_run_id = canonical_flower_run_id(context.run_id)
    run_dir = registration.artifact_path
    writer = EventWriter(run_id, run_dir, emit_stdout=config.execution.emit_stdout_events)
    summary_path = run_dir / "summary.json"
    started = time.perf_counter()

    try:
        set_global_determinism(derived_seed(config.run.seed, "global-runtime"))
        device = resolve_device(config.execution.device)
        resolved_config = config.to_dict()
        write_json(run_dir / "resolved-config.json", resolved_config)

        data_started = time.perf_counter()
        bundle = load_mnist_bundle(config.data, config.run.seed)
        data_loading_ms = (time.perf_counter() - data_started) * 1000.0
        write_json(run_dir / "partition-manifest.json", bundle.manifest)
        client_ids = sorted(bundle.clients)
        expected_client_ids = [
            f"client-{partition_id:02d}" for partition_id in range(config.data.num_clients)
        ]
        if client_ids != expected_client_ids:
            raise RuntimeError(
                "dataset partitions do not match the registered Flower topology: "
                f"expected={expected_client_ids}, actual={client_ids}"
            )
        _validate_secaggplus_manifest_weights(config, bundle)
        malicious_clients = select_malicious_clients(
            client_ids,
            config.attack.fraction,
            derived_seed(config.run.seed, "malicious-selection"),
        )
        write_json(
            run_dir / "malicious-clients.private.json",
            {
                "attack": asdict(config.attack),
                "client_ids": sorted(malicious_clients),
            },
        )
        observed_node_ids = sorted(int(node_id) for node_id in grid.get_node_ids())
        identity_resolver = registration.resolver_for_nodes(observed_node_ids)
        resolved_identities = [
            identity_resolver.resolve(node_id) for node_id in identity_resolver.observed_node_ids
        ]
        write_json(
            run_dir / "flower-node-manifest.json",
            {
                "schema_version": "1.0.0",
                "observability": "aggregate_only",
                "identity_mode": registration.identity_mode,
                "node_config_enforced": registration.enforce_node_config,
                "nodes": [
                    {
                        "observed_node_id": str(identity.observed_node_id),
                        "partition_id": identity.partition_id,
                        "client_id": identity.client_id,
                    }
                    for identity in resolved_identities
                ],
                "deployment": registration.deployment,
            },
        )

        secure_config = _secure_aggregation_config(config)
        environment = environment_snapshot()
        environment["flower"] = {
            "flower_run_id": flower_run_id,
            "identity_mode": registration.identity_mode,
            "node_config_enforced": registration.enforce_node_config,
            "deployment": registration.deployment,
            "observability": "aggregate_only",
            "secure_aggregation": secure_config,
        }
        write_json(run_dir / "environment.json", environment)

        global_model = build_model(config.model.hidden_dim).to(device)
        initial_vector = model_vector(global_model)
        parameter_count = int(initial_vector.size)
        writer.emit(
            "run_started",
            None,
            {
                "configuration_hash": hash_json(resolved_config),
                "seed": config.run.seed,
                "mode": config.execution.mode,
                "observability": "aggregate_only",
                "device": str(device),
                "model": config.model.kind,
                "model_parameter_count": parameter_count,
                "aggregation_method": "fedavg",
                "aggregation_variant": None,
                "partition_manifest_hash": bundle.manifest["manifest_sha256"],
                "data_loading_ms": data_loading_ms,
                "runtime": environment,
                "flower_run_id": flower_run_id,
                "flower_identity_mode": registration.identity_mode,
                "secure_aggregation": secure_config,
            },
        )

        recorder = SecAggPlusRunRecorder(
            config=config,
            bundle=bundle,
            device=device,
            writer=writer,
            model_vector_bytes=int(initial_vector.nbytes),
        )
        strategy_slot: list[AggregateOnlyFedAvg] = []

        def protocol_completed(protocol: SecAggPlusProtocolResult) -> None:
            if not strategy_slot:
                raise RuntimeError("SecAgg+ strategy was not initialized")
            strategy = strategy_slot[0]
            recorder.protocol_completed(
                protocol,
                strategy.take_round_result(protocol.server_round),
            )

        strategy, fit_workflow = build_secaggplus_profile(
            config=config,
            initial_parameters=ndarrays_to_parameters([initial_vector]),
            evaluate_fn=recorder.evaluate_global,
            identity_resolver=identity_resolver,
            round_configured_callback=recorder.round_configured,
            protocol_completed_callback=protocol_completed,
        )
        strategy_slot.append(strategy)
        legacy_context = LegacyContext(
            context=context,
            config=ServerConfig(num_rounds=config.training.rounds),
            strategy=strategy,
        )
        DefaultWorkflow(fit_workflow=fit_workflow)(grid, legacy_context)

        round_summaries = recorder.round_summaries
        if len(round_summaries) != config.training.rounds:
            raise RuntimeError(
                "SecAgg+ run completed without the configured number of evaluated rounds: "
                f"expected={config.training.rounds}, actual={len(round_summaries)}"
            )
        total_duration_ms = (time.perf_counter() - started) * 1000.0
        final_round = round_summaries[-1]
        summary: dict[str, Any] = {
            "schema_version": "1.0.0",
            "run_id": run_id,
            "status": "completed",
            "name": config.run.name,
            "mode": config.execution.mode,
            "observability": "aggregate_only",
            "aggregation_method": "fedavg",
            "aggregation_variant": None,
            "attack": asdict(config.attack),
            "final_accuracy": final_round["test_accuracy"],
            "best_accuracy": recorder.best_accuracy,
            "final_loss": final_round["test_loss"],
            "duration_ms": total_duration_ms,
            "secure_aggregation": secure_config,
            "rounds": round_summaries,
            "flower": {
                "run_id": flower_run_id,
                "identity_mode": registration.identity_mode,
            },
        }
        write_json(summary_path, summary)
        writer.emit(
            "run_completed",
            None,
            {
                "status": "completed",
                "final_accuracy": final_round["test_accuracy"],
                "best_accuracy": recorder.best_accuracy,
                "duration_ms": total_duration_ms,
                "summary_path": str(summary_path),
            },
        )
    except Exception as error:
        total_duration_ms = (time.perf_counter() - started) * 1000.0
        write_json(
            summary_path,
            {
                "schema_version": "1.0.0",
                "run_id": run_id,
                "status": "failed",
                "name": config.run.name,
                "mode": config.execution.mode,
                "observability": "aggregate_only",
                "duration_ms": total_duration_ms,
                "error_type": type(error).__name__,
                "error_message": str(error),
                "traceback": traceback.format_exc(),
                "flower_run_id": flower_run_id,
            },
        )
        writer.emit(
            "run_failed",
            None,
            {
                "status": "failed",
                "duration_ms": total_duration_ms,
                "error_code": type(error).__name__,
                "error_message": str(error),
                "summary_path": str(summary_path),
            },
        )
        print(json.dumps({"status": "failed", "run_dir": str(run_dir)}, sort_keys=True))
        raise
    finally:
        writer.close()


def _secure_aggregation_config(config: ExperimentConfig) -> dict[str, Any]:
    secaggplus = config.secaggplus
    if secaggplus is None:
        raise ValueError("flower-secaggplus requires protocol configuration")
    return {
        "protocol": "SecAgg+",
        "workflow": "SecAggPlusWorkflow",
        "num_shares": secaggplus.num_shares,
        "reconstruction_threshold": secaggplus.reconstruction_threshold,
        "max_weight": secaggplus.max_weight,
        "clipping_range": secaggplus.clipping_range,
        "quantization_range": secaggplus.quantization_range,
        "modulus_range": secaggplus.modulus_range,
        "timeout_seconds": secaggplus.timeout_seconds,
    }


def _validate_secaggplus_manifest_weights(
    config: ExperimentConfig,
    bundle: DatasetBundle,
) -> None:
    secaggplus = config.secaggplus
    if secaggplus is None:
        raise ValueError("flower-secaggplus requires protocol configuration")
    sample_counts = [len(cast(Sized, partition)) for partition in bundle.clients.values()]
    largest_partition = max(sample_counts)
    if secaggplus.max_weight < largest_partition:
        raise ValueError(
            "secaggplus.max_weight must be at least the largest manifest partition: "
            f"configured={secaggplus.max_weight}, largest={largest_partition}"
        )
    smallest_partition = min(sample_counts)
    quantized_weight = round(
        smallest_partition / secaggplus.max_weight * secaggplus.quantization_range
    )
    if quantized_weight < 1:
        raise ValueError(
            "secaggplus.max_weight is too large for the smallest manifest partition and "
            "quantization_range: "
            f"configured={secaggplus.max_weight}, smallest={smallest_partition}, "
            f"quantized_weight={quantized_weight}"
        )
