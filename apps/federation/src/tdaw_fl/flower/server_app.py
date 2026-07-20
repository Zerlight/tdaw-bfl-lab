"""Flower ServerApp for manifest-backed, research-visible experiments."""

from __future__ import annotations

import json
import time
import traceback
from dataclasses import asdict
from typing import Any

from flwr.app import ArrayRecord, Context
from flwr.serverapp import Grid, ServerApp

from ..attacks import select_malicious_clients
from ..data import load_mnist_bundle
from ..events import EventWriter, environment_snapshot, hash_json, write_json
from ..experiment import resolve_device, resolve_experiment_config, set_global_determinism
from ..model import build_model, model_vector
from ..seeding import derived_seed
from ..visible import VisibleAggregationSession
from .protocol import canonical_flower_run_id
from .run_recorder import FlowerRunRecorder
from .run_registry import load_run_registration
from .secaggplus_server import run_secaggplus
from .strategy import build_visible_update_strategy

app = ServerApp()


@app.main()
def main(grid: Grid, context: Context) -> None:
    """Dispatch one registered Flower experiment by its observability mode."""
    registration = load_run_registration(context.run_config)
    if registration.config.execution.mode == "flower-secaggplus":
        run_secaggplus(grid, context, registration)
        return
    config = registration.config
    run_id = registration.project_run_id
    flower_run_id = canonical_flower_run_id(context.run_id)
    run_dir = registration.artifact_path
    writer = EventWriter(run_id, run_dir, emit_stdout=config.execution.emit_stdout_events)
    summary_path = run_dir / "summary.json"
    started = time.perf_counter()

    try:
        set_global_determinism(derived_seed(config.run.seed, "global-runtime"))
        device = resolve_device(config.execution.device)
        resolved_config, resolved_tdaw = resolve_experiment_config(config)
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

        observed_node_ids = sorted(int(node_id) for node_id in grid.get_node_ids())
        identity_resolver = registration.resolver_for_nodes(observed_node_ids)
        resolved_identities = [
            identity_resolver.resolve(node_id) for node_id in identity_resolver.observed_node_ids
        ]
        write_json(
            run_dir / "flower-node-manifest.json",
            {
                "schema_version": "1.0.0",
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

        malicious_clients = select_malicious_clients(
            client_ids,
            config.attack.fraction,
            derived_seed(config.run.seed, "malicious-selection"),
        )
        write_json(
            run_dir / "malicious-clients.json",
            {
                "attack": asdict(config.attack),
                "client_ids": sorted(malicious_clients),
            },
        )

        environment = environment_snapshot()
        environment["flower"] = {
            "flower_run_id": flower_run_id,
            "identity_mode": registration.identity_mode,
            "node_config_enforced": registration.enforce_node_config,
            "deployment": registration.deployment,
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
                "device": str(device),
                "model": config.model.kind,
                "model_parameter_count": parameter_count,
                "aggregation_method": config.aggregation.method,
                "aggregation_variant": config.aggregation.tdaw_variant,
                "low_weight_threshold": config.aggregation.low_weight_threshold,
                "malicious_client_ids": sorted(malicious_clients),
                "partition_manifest_hash": bundle.manifest["manifest_sha256"],
                "data_loading_ms": data_loading_ms,
                "runtime": environment,
                "flower_run_id": flower_run_id,
                "flower_identity_mode": registration.identity_mode,
            },
        )

        aggregation_session = VisibleAggregationSession(
            run_id=run_id,
            aggregation=config.aggregation,
            resolved_tdaw=resolved_tdaw,
            allow_python_fallback=config.execution.allow_python_fallback,
        )
        recorder = FlowerRunRecorder(
            config=config,
            bundle=bundle,
            device=device,
            writer=writer,
            malicious_clients=malicious_clients,
            model_vector_bytes=int(initial_vector.nbytes),
        )
        strategy = build_visible_update_strategy(
            identity_resolver=identity_resolver,
            aggregation_session=aggregation_session,
            experiment_config=config,
            enforce_node_config=registration.enforce_node_config,
            validation_loss_deltas_fn=recorder.validation_loss_deltas,
            round_configured_callback=recorder.round_configured,
            round_result_callback=recorder.round_aggregated,
        )
        strategy.start(
            grid=grid,
            initial_arrays=ArrayRecord([initial_vector]),
            num_rounds=config.training.rounds,
            evaluate_fn=recorder.evaluate_global,
        )

        round_summaries = recorder.round_summaries
        if len(round_summaries) != config.training.rounds:
            raise RuntimeError(
                "Flower run completed without the configured number of evaluated rounds: "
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
            "aggregation_method": config.aggregation.method,
            "aggregation_variant": config.aggregation.tdaw_variant,
            "low_weight_threshold": config.aggregation.low_weight_threshold,
            "attack": asdict(config.attack),
            "malicious_client_ids": sorted(malicious_clients),
            "final_accuracy": final_round["test_accuracy"],
            "best_accuracy": recorder.best_accuracy,
            "final_loss": final_round["test_loss"],
            "duration_ms": total_duration_ms,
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


def build_server_app() -> object:
    """Return the module-level app for callers that prefer a factory boundary."""
    return app
