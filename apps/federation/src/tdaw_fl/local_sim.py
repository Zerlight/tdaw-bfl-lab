"""Single-process, research-visible MNIST experiment runner.

The runner deliberately keeps client updates visible to the centralized server so
that server-side fingerprinting, validation, temporal trust, and per-client
weighting can be studied before introducing Flower or secure aggregation.
"""

from __future__ import annotations

import argparse
import json
import re
import time
import traceback
import uuid
from collections.abc import Sized
from dataclasses import asdict, replace
from datetime import UTC, datetime
from pathlib import Path
from typing import Any, cast

import numpy as np

from .artifacts import verify_run_artifacts
from .attacks import (
    LabelFlipDataset,
    apply_update_attack,
    attack_is_active,
    select_malicious_clients,
)
from .config import ExperimentConfig
from .data import load_mnist_bundle
from .events import EventWriter, environment_snapshot, hash_json, write_json
from .experiment import (
    algorithm_timing_ms,
    model_checksum,
    resolve_device,
    resolve_experiment_config,
    round_summary,
    sample_clients,
    set_global_determinism,
    weighted_honest_mean,
)
from .metrics import decision_metrics, l2_distance
from .model import (
    build_model,
    evaluate,
    evaluate_vector,
    load_model_vector,
    model_vector,
    train_local,
)
from .seeding import derived_seed
from .visible import VisibleAggregationSession

_CONTROL_STOP_REQUEST = ".control-stop-request"


def _parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Run a deterministic, research-visible MNIST collaboration experiment."
    )
    parser.add_argument("--config", required=True, help="Path to a TOML or JSON experiment config")
    parser.add_argument(
        "--event-schema",
        help="Validate completed run artifacts against this event schema",
    )
    parser.add_argument(
        "--run-id",
        help="Canonical project run UUID assigned by the control API",
    )
    parser.add_argument(
        "--artifact-path",
        help="Existing absolute per-run artifact directory assigned by the control API",
    )
    return parser.parse_args(argv)


def _safe_slug(value: str) -> str:
    slug = re.sub(r"[^a-zA-Z0-9._-]+", "-", value.strip()).strip("-.")
    return slug or "tdaw-run"


def _new_run_dir(config: ExperimentConfig, run_id: str) -> Path:
    timestamp = datetime.now(UTC).strftime("%Y%m%dT%H%M%SZ")
    return Path(config.run.output_dir) / f"{_safe_slug(config.run.name)}-{timestamp}-{run_id[:8]}"


def _raise_if_control_stop_requested(run_dir: Path, controlled_run: bool) -> None:
    if controlled_run and (run_dir / _CONTROL_STOP_REQUEST).is_file():
        raise InterruptedError("the control API requested this recovered runner to stop")


def _run_experiment(
    config: ExperimentConfig,
    *,
    run_id: str | None = None,
    artifact_path: str | Path | None = None,
) -> Path:
    if config.execution.mode != "local-research":
        raise ValueError(
            "tdaw-local supports execution.mode='local-research'; Flower modes use staged adapters"
        )

    set_global_determinism(derived_seed(config.run.seed, "global-runtime"))
    device = resolve_device(config.execution.device)
    controlled_run = run_id is not None or artifact_path is not None
    if controlled_run:
        if run_id is None or artifact_path is None:
            raise ValueError("--run-id and --artifact-path must be provided together")
        parsed_run_id = uuid.UUID(run_id)
        if str(parsed_run_id) != run_id:
            raise ValueError("--run-id must be a canonical lowercase UUID")
        run_dir = Path(artifact_path)
        if not run_dir.is_absolute():
            raise ValueError("--artifact-path must be absolute")
        run_dir = run_dir.resolve(strict=True)
        if not run_dir.is_dir() or run_dir.name != run_id:
            raise ValueError("--artifact-path must be an existing directory named by --run-id")
        reserved_outputs = {
            "environment.json",
            "events.jsonl",
            "malicious-clients.json",
            "partition-manifest.json",
            "resolved-config.json",
            "summary.json",
        }
        conflicts = sorted(name for name in reserved_outputs if (run_dir / name).exists())
        if conflicts:
            raise FileExistsError(
                f"controlled artifact directory already contains runner outputs: {conflicts}"
            )
        config = replace(config, run=replace(config.run, output_dir=str(run_dir)))
    else:
        run_id = str(uuid.uuid4())
        run_dir = _new_run_dir(config, run_id)

    writer = EventWriter(
        run_id,
        run_dir,
        emit_stdout=config.execution.emit_stdout_events,
        allow_existing_dir=controlled_run,
    )
    started = time.perf_counter()
    summary_path = run_dir / "summary.json"

    try:
        _raise_if_control_stop_requested(run_dir, controlled_run)
        resolved_config, resolved_tdaw = resolve_experiment_config(config)
        write_json(run_dir / "resolved-config.json", resolved_config)
        environment = environment_snapshot()
        write_json(run_dir / "environment.json", environment)

        data_started = time.perf_counter()
        bundle = load_mnist_bundle(config.data, config.run.seed)
        data_loading_ms = (time.perf_counter() - data_started) * 1000.0
        write_json(run_dir / "partition-manifest.json", bundle.manifest)

        client_ids = sorted(bundle.clients)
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

        global_model = build_model(config.model.hidden_dim).to(device)
        initial_vector = model_vector(global_model)
        parameter_count = int(initial_vector.size)
        model_vector_bytes = int(initial_vector.nbytes)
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
            },
        )

        aggregation_session = VisibleAggregationSession(
            run_id=run_id,
            aggregation=config.aggregation,
            resolved_tdaw=resolved_tdaw,
            allow_python_fallback=config.execution.allow_python_fallback,
        )
        round_summaries: list[dict[str, Any]] = []
        best_accuracy = 0.0

        for round_number in range(1, config.training.rounds + 1):
            _raise_if_control_stop_requested(run_dir, controlled_run)
            round_started = time.perf_counter()
            selected_ids = sample_clients(
                client_ids,
                config.clients_per_round,
                config.run.seed,
                round_number,
            )
            base_vector = model_vector(global_model)
            writer.emit(
                "round_started",
                round_number,
                {
                    "selected_client_ids": selected_ids,
                    "global_model_checksum": model_checksum(base_vector),
                    "learning_rate": config.training.learning_rate,
                    "local_epochs": config.training.local_epochs,
                },
            )

            base_validation = None
            server_validation_ms = 0.0
            if config.aggregation.server_validation:
                validation_started = time.perf_counter()
                base_validation = evaluate(
                    global_model,
                    bundle.validation,
                    device=device,
                    batch_size=config.training.batch_size,
                )
                server_validation_ms += (time.perf_counter() - validation_started) * 1000.0

            updates: list[np.ndarray] = []
            sample_counts: list[int] = []
            model_training_ms = 0.0
            attack_ms = 0.0
            validation_loss_deltas: list[float | None] = []
            per_client_training: dict[str, dict[str, Any]] = {}
            active_malicious_clients: set[str] = set()

            attack_active_this_round = attack_is_active(config.attack, round_number)
            for client_id in selected_ids:
                _raise_if_control_stop_requested(run_dir, controlled_run)
                client_dataset = bundle.clients[client_id]
                client_is_active_malicious = (
                    client_id in malicious_clients and attack_active_this_round
                )
                if client_is_active_malicious:
                    active_malicious_clients.add(client_id)

                training_dataset = client_dataset
                if client_is_active_malicious and config.attack.kind == "label_flip":
                    training_dataset = LabelFlipDataset(
                        client_dataset,
                        config.attack.label_shift,
                    )

                local_seed = derived_seed(config.run.seed, "local-train", round_number, client_id)
                client_training_started = time.perf_counter()
                honest_delta, train_metrics = train_local(
                    global_model,
                    training_dataset,
                    device=device,
                    epochs=config.training.local_epochs,
                    batch_size=config.training.batch_size,
                    learning_rate=config.training.learning_rate,
                    seed=local_seed,
                )
                client_training_ms = (time.perf_counter() - client_training_started) * 1000.0
                model_training_ms += client_training_ms

                attack_started = time.perf_counter()
                submitted_delta = honest_delta
                if client_is_active_malicious and config.attack.kind != "label_flip":
                    attack_rng = np.random.default_rng(
                        derived_seed(config.run.seed, "attack", round_number, client_id)
                    )
                    submitted_delta = apply_update_attack(honest_delta, config.attack, attack_rng)
                attack_ms += (time.perf_counter() - attack_started) * 1000.0

                validation_delta = None
                if base_validation is not None:
                    candidate_validation_started = time.perf_counter()
                    candidate_validation = evaluate_vector(
                        global_model,
                        base_vector + submitted_delta,
                        bundle.validation,
                        device=device,
                        batch_size=config.training.batch_size,
                    )
                    server_validation_ms += (
                        time.perf_counter() - candidate_validation_started
                    ) * 1000.0
                    validation_delta = candidate_validation.loss - base_validation.loss

                updates.append(np.ascontiguousarray(submitted_delta, dtype=np.float64))
                sample_counts.append(len(cast(Sized, training_dataset)))
                validation_loss_deltas.append(validation_delta)
                per_client_training[client_id] = {
                    "local_loss": train_metrics.loss,
                    "examples_processed": train_metrics.examples,
                    "local_train_ms": train_metrics.duration_ms,
                    "model_training_wall_ms": client_training_ms,
                    "submitted_update_l2_norm": float(np.linalg.norm(submitted_delta)),
                }

            update_matrix = np.ascontiguousarray(np.stack(updates), dtype=np.float64)
            aggregation_started = time.perf_counter()
            aggregation_output = aggregation_session.aggregate(
                client_ids=selected_ids,
                updates=update_matrix,
                sample_counts=sample_counts,
                validation_loss_deltas=validation_loss_deltas,
            )
            aggregate_delta = aggregation_output.aggregate
            decisions = aggregation_output.decisions
            fingerprints = aggregation_output.fingerprints
            diagnostics = aggregation_output.diagnostics
            algorithm_timings = aggregation_output.timings
            aggregation_variant = aggregation_output.aggregation_variant
            aggregation_backend = aggregation_output.aggregation_backend
            used_fallback = aggregation_output.used_fallback
            aggregation_wall_ms = (time.perf_counter() - aggregation_started) * 1000.0

            load_model_vector(global_model, base_vector + aggregate_delta, device)
            test_evaluation_started = time.perf_counter()
            evaluation = evaluate(
                global_model,
                bundle.test,
                device=device,
                batch_size=config.training.batch_size,
            )
            test_evaluation_ms = (time.perf_counter() - test_evaluation_started) * 1000.0
            best_accuracy = max(best_accuracy, evaluation.accuracy)

            for decision in decisions:
                client_id = str(decision["client_id"])
                writer.emit(
                    "client_decision",
                    round_number,
                    {
                        "client_id": client_id,
                        "sample_count": int(decision["sample_count"]),
                        "is_malicious_ground_truth": client_id in active_malicious_clients,
                        "is_configured_malicious_client": client_id in malicious_clients,
                        "attack_type_ground_truth": (
                            config.attack.kind if client_id in active_malicious_clients else "none"
                        ),
                        "accepted": bool(decision["accepted"]),
                        "reason_codes": list(decision["reason_codes"]),
                        "fingerprint": fingerprints.get(client_id),
                        "component_scores": decision["component_scores"],
                        "anomaly_score": float(decision["anomaly_score"]),
                        "anomaly_innovation": float(decision["anomaly_innovation"]),
                        "trust": float(decision["trust"]),
                        "weight": float(decision["normalized_weight"]),
                        "weight_is_defined": bool(decision["weight_is_defined"]),
                        "training": per_client_training[client_id],
                    },
                )

            detector = decision_metrics(
                decisions,
                active_malicious_clients,
                config.aggregation.low_weight_threshold,
            )
            oracle = weighted_honest_mean(
                selected_ids,
                update_matrix,
                sample_counts,
                active_malicious_clients,
            )
            oracle_distance = None if oracle is None else l2_distance(aggregate_delta, oracle)

            # Approximate one broadcast plus one submitted model delta per selected
            # client using the shared float64 wire representation. Record/event
            # framing is intentionally excluded.
            approximate_communication_bytes = int(2 * len(selected_ids) * model_vector_bytes)
            timing_ms = {
                "model_training": model_training_ms,
                "attack_injection": attack_ms,
                "server_validation": server_validation_ms,
                "aggregation_wall": aggregation_wall_ms,
                "test_evaluation": test_evaluation_ms,
                **algorithm_timing_ms(config.aggregation.method, algorithm_timings),
            }
            timing_ms["round_wall"] = (time.perf_counter() - round_started) * 1000.0

            writer.emit(
                "round_aggregated",
                round_number,
                {
                    "aggregation_method": config.aggregation.method,
                    "aggregation_variant": aggregation_variant,
                    "aggregation_backend": aggregation_backend,
                    "accepted_count": sum(bool(item["accepted"]) for item in decisions),
                    "rejected_count": sum(not bool(item["accepted"]) for item in decisions),
                    "used_fallback": used_fallback,
                    "detector": detector,
                    "diagnostics": diagnostics,
                    "oracle_honest_mean_distance": oracle_distance,
                    "timing_ms": timing_ms,
                    "approximate_communication_bytes": approximate_communication_bytes,
                },
            )
            writer.emit(
                "evaluation",
                round_number,
                {
                    "split": "test",
                    "loss": evaluation.loss,
                    "accuracy": evaluation.accuracy,
                    "examples": evaluation.examples,
                    "duration_ms": evaluation.duration_ms,
                },
            )
            if base_validation is not None:
                writer.emit(
                    "evaluation",
                    round_number,
                    {
                        "split": "validation_before_round",
                        "loss": base_validation.loss,
                        "accuracy": base_validation.accuracy,
                        "examples": base_validation.examples,
                        "duration_ms": base_validation.duration_ms,
                    },
                )

            round_summaries.append(
                round_summary(
                    round_number=round_number,
                    test_loss=evaluation.loss,
                    test_accuracy=evaluation.accuracy,
                    validation_loss=None if base_validation is None else base_validation.loss,
                    diagnostics=diagnostics,
                    detector=detector,
                    timing_ms=timing_ms,
                    oracle_distance=oracle_distance,
                    approximate_communication_bytes=approximate_communication_bytes,
                    aggregation_variant=aggregation_variant,
                    aggregation_backend=aggregation_backend,
                )
            )
        total_duration_ms = (time.perf_counter() - started) * 1000.0
        final_round = round_summaries[-1]
        summary = {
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
            "best_accuracy": best_accuracy,
            "final_loss": final_round["test_loss"],
            "duration_ms": total_duration_ms,
            "rounds": round_summaries,
        }
        write_json(summary_path, summary)
        writer.emit(
            "run_completed",
            None,
            {
                "status": "completed",
                "final_accuracy": final_round["test_accuracy"],
                "best_accuracy": best_accuracy,
                "duration_ms": total_duration_ms,
                "summary_path": str(summary_path),
            },
        )
        return run_dir
    except Exception as error:
        total_duration_ms = (time.perf_counter() - started) * 1000.0
        failed_summary = {
            "schema_version": "1.0.0",
            "run_id": run_id,
            "status": "failed",
            "name": config.run.name,
            "duration_ms": total_duration_ms,
            "error_type": type(error).__name__,
            "error_message": str(error),
            "traceback": traceback.format_exc(),
        }
        write_json(summary_path, failed_summary)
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


def main(argv: list[str] | None = None) -> None:
    args = _parse_args(argv)
    config = ExperimentConfig.from_file(args.config)
    run_dir = _run_experiment(
        config,
        run_id=args.run_id,
        artifact_path=args.artifact_path,
    )
    if args.event_schema is not None:
        verify_run_artifacts(run_dir, args.event_schema)
    print(json.dumps({"status": "completed", "run_dir": str(run_dir)}, sort_keys=True))


if __name__ == "__main__":
    main()
