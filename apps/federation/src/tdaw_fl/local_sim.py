"""Single-process, research-visible MNIST experiment runner.

The runner deliberately keeps client updates visible to the centralized server so
that server-side fingerprinting, validation, temporal trust, and per-client
weighting can be studied before introducing Flower or secure aggregation.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import random
import re
import time
import traceback
import uuid
from collections.abc import Sized
from dataclasses import asdict
from datetime import UTC, datetime
from pathlib import Path
from typing import Any, cast

import numpy as np
import torch

from .attacks import (
    LabelFlipDataset,
    apply_update_attack,
    attack_is_active,
    select_malicious_clients,
)
from .config import ExperimentConfig
from .data import load_mnist_bundle
from .events import EventWriter, environment_snapshot, hash_json, write_json
from .metrics import decision_metrics, l2_distance
from .model import (
    build_model,
    evaluate,
    evaluate_vector,
    load_model_vector,
    model_vector,
    train_local,
)
from .rust_backend import (
    AggregationOutput,
    aggregate_baseline,
    aggregate_tdaw,
    resolve_tdaw_config,
)


def _parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Run a deterministic, research-visible MNIST collaboration experiment."
    )
    parser.add_argument("--config", required=True, help="Path to a TOML or JSON experiment config")
    return parser.parse_args(argv)


def _derived_seed(base_seed: int, *parts: object) -> int:
    material = ":".join([str(base_seed), *(str(part) for part in parts)]).encode()
    return int.from_bytes(hashlib.sha256(material).digest()[:8], "little") % (2**32)


def _set_global_determinism(seed: int) -> None:
    random.seed(seed)
    np.random.seed(seed)
    torch.manual_seed(seed)
    # The default MLP/CPU path uses deterministic operations. Warn-only avoids
    # turning a future backend mismatch into a silent, irreproducible result.
    torch.use_deterministic_algorithms(True, warn_only=True)


def _resolve_device(requested: str) -> torch.device:
    normalized = requested.strip().lower()
    if normalized == "auto":
        return torch.device("cuda" if torch.cuda.is_available() else "cpu")
    if normalized.startswith("cuda") and not torch.cuda.is_available():
        raise RuntimeError("CUDA was requested but torch.cuda.is_available() is false")
    return torch.device(normalized)


def _safe_slug(value: str) -> str:
    slug = re.sub(r"[^a-zA-Z0-9._-]+", "-", value.strip()).strip("-.")
    return slug or "tdaw-run"


def _new_run_dir(config: ExperimentConfig, run_id: str) -> Path:
    timestamp = datetime.now(UTC).strftime("%Y%m%dT%H%M%SZ")
    return Path(config.run.output_dir) / f"{_safe_slug(config.run.name)}-{timestamp}-{run_id[:8]}"


def _model_checksum(vector: np.ndarray) -> str:
    normalized = np.ascontiguousarray(vector, dtype=np.float64)
    return hashlib.sha256(normalized.tobytes()).hexdigest()


def _sample_clients(client_ids: list[str], count: int, seed: int, round_number: int) -> list[str]:
    rng = np.random.default_rng(_derived_seed(seed, "client-selection", round_number))
    selected = rng.choice(np.asarray(client_ids), size=count, replace=False).tolist()
    return sorted(str(client_id) for client_id in selected)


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


def _algorithm_timing_ms(method: str, timings: dict[str, Any]) -> dict[str, float]:
    if method != "tdaw":
        return {
            "python_array_conversion": float(timings["python_array_conversion_us"]) / 1000.0,
            "baseline_aggregation": float(timings["aggregation_us"]) / 1000.0,
            "baseline_total_wall": float(timings["total_wall_us"]) / 1000.0,
        }
    return {
        "python_array_conversion": float(timings["python_array_conversion_us"]) / 1000.0,
        "python_input_json_serialization": float(timings["input_json_serialization_us"]) / 1000.0,
        "python_output_json_deserialization": float(timings["output_json_deserialization_us"])
        / 1000.0,
        "bridge_call_wall": float(timings["bridge_call_us"]) / 1000.0,
        "bridge_total_wall": float(timings["total_bridge_wall_us"]) / 1000.0,
        "rust_input_copy": float(timings["input_copy_us"]) / 1000.0,
        "rust_input_json_deserialization": float(timings["input_json_deserialization_us"]) / 1000.0,
        "rust_fingerprinting": float(timings["fingerprint_us"]) / 1000.0,
        "rust_scoring_weighting": float(timings["scoring_us"]) / 1000.0,
        "rust_aggregation": float(timings["aggregation_us"]) / 1000.0,
        "rust_output_array_conversion": float(timings["output_array_conversion_us"]) / 1000.0,
        "rust_output_json_serialization": float(timings["output_json_serialization_us"]) / 1000.0,
    }


def _weighted_honest_mean(
    client_ids: list[str], updates: np.ndarray, sample_counts: list[int], malicious: set[str]
) -> np.ndarray | None:
    honest_indices = [
        index for index, client_id in enumerate(client_ids) if client_id not in malicious
    ]
    if not honest_indices:
        return None
    honest_updates = updates[honest_indices]
    honest_counts = np.asarray([sample_counts[index] for index in honest_indices], dtype=np.float64)
    honest_counts /= honest_counts.sum()
    return np.ascontiguousarray(honest_counts @ honest_updates, dtype=np.float64)


def _round_summary(
    *,
    round_number: int,
    test_loss: float,
    test_accuracy: float,
    validation_loss: float | None,
    diagnostics: dict[str, Any],
    detector: dict[str, Any],
    timing_ms: dict[str, float],
    oracle_distance: float | None,
    approximate_communication_bytes: int,
    aggregation_variant: str | None,
    aggregation_backend: str,
) -> dict[str, Any]:
    return {
        "round": round_number,
        "test_loss": test_loss,
        "test_accuracy": test_accuracy,
        "validation_loss": validation_loss,
        "accepted_client_count": diagnostics.get("accepted_client_count"),
        "aggregate_l2_norm": diagnostics.get("aggregate_l2_norm"),
        "clipping_radius": diagnostics.get("clipping_radius"),
        "oracle_honest_mean_distance": oracle_distance,
        "approximate_communication_bytes": approximate_communication_bytes,
        "aggregation_variant": aggregation_variant,
        "aggregation_backend": aggregation_backend,
        "detector": detector,
        "timing_ms": timing_ms,
    }


def _resolve_experiment_config(
    config: ExperimentConfig,
) -> tuple[dict[str, Any], dict[str, Any]]:
    resolved = config.to_dict()
    resolved_tdaw = dict(config.aggregation.tdaw)
    if config.aggregation.method == "tdaw":
        resolved_tdaw = resolve_tdaw_config(config.aggregation.tdaw)
        cast(dict[str, Any], resolved["aggregation"])["tdaw"] = resolved_tdaw
    return resolved, resolved_tdaw


def _run_experiment(config: ExperimentConfig) -> Path:
    if config.execution.mode != "local-research":
        raise ValueError(
            "tdaw-local supports execution.mode='local-research'; Flower modes use staged adapters"
        )

    _set_global_determinism(config.run.seed)
    device = _resolve_device(config.execution.device)
    run_id = str(uuid.uuid4())
    run_dir = _new_run_dir(config, run_id)
    writer = EventWriter(run_id, run_dir, emit_stdout=config.execution.emit_stdout_events)
    started = time.perf_counter()
    summary_path = run_dir / "summary.json"

    try:
        resolved_config, resolved_tdaw = _resolve_experiment_config(config)
        write_json(run_dir / "resolved-config.json", resolved_config)
        write_json(run_dir / "environment.json", environment_snapshot())

        data_started = time.perf_counter()
        bundle = load_mnist_bundle(config.data, config.run.seed)
        data_loading_ms = (time.perf_counter() - data_started) * 1000.0
        write_json(run_dir / "partition-manifest.json", bundle.manifest)

        client_ids = sorted(bundle.clients)
        malicious_clients = select_malicious_clients(
            client_ids,
            config.attack.fraction,
            _derived_seed(config.run.seed, "malicious-selection"),
        )
        write_json(
            run_dir / "malicious-clients.json",
            {
                "attack": asdict(config.attack),
                "client_ids": sorted(malicious_clients),
            },
        )

        global_model = build_model(config.model.hidden_dim).to(device)
        parameter_count = int(model_vector(global_model).size)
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
                "runtime": environment_snapshot(),
            },
        )

        previous_fingerprints: dict[str, dict[str, Any]] = {}
        histories: dict[str, dict[str, Any]] = {}
        reference_update: np.ndarray | None = None
        round_summaries: list[dict[str, Any]] = []
        best_accuracy = 0.0

        for round_number in range(1, config.training.rounds + 1):
            round_started = time.perf_counter()
            selected_ids = _sample_clients(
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
                    "global_model_checksum": _model_checksum(base_vector),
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

                local_seed = _derived_seed(config.run.seed, "local-train", round_number, client_id)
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
                        _derived_seed(config.run.seed, "attack", round_number, client_id)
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
            aggregation_output: AggregationOutput | None = None
            if config.aggregation.method == "tdaw":
                aggregation_variant = config.aggregation.tdaw_variant
                if aggregation_variant is None:
                    raise RuntimeError("validated TDAW config is missing aggregation.tdaw_variant")
                round_fingerprints, round_histories = _tdaw_state_inputs(
                    aggregation_variant,
                    previous_fingerprints,
                    histories,
                )
                aggregation_output = aggregate_tdaw(
                    client_ids=selected_ids,
                    updates=update_matrix,
                    sample_counts=sample_counts,
                    reference=reference_update,
                    previous_fingerprints=round_fingerprints,
                    histories=round_histories,
                    validation_loss_deltas=validation_loss_deltas,
                    config=resolved_tdaw,
                )
                aggregate_delta = aggregation_output.aggregate
                decisions = aggregation_output.decisions
                fingerprints = aggregation_output.fingerprints
                histories = (
                    {}
                    if aggregation_variant == "fingerprint_only"
                    else aggregation_output.next_histories
                )
                if aggregation_variant == "full":
                    previous_fingerprints.update(fingerprints)
                diagnostics = aggregation_output.diagnostics
                algorithm_timings = aggregation_output.timings
                aggregation_backend = "rust_tdaw"
                used_fallback = any(
                    "fallback_keep_best" in decision.get("reason_codes", [])
                    for decision in decisions
                )
            else:
                aggregation_variant = None
                aggregate_delta, raw_decisions, baseline_timings = aggregate_baseline(
                    config.aggregation.method,
                    update_matrix,
                    sample_counts,
                    config.aggregation.trim_fraction,
                    config.execution.allow_python_fallback,
                )
                decisions = _baseline_decisions(
                    raw_decisions,
                    selected_ids,
                    config.aggregation.method,
                )
                fingerprints = {}
                diagnostics = {
                    "accepted_client_count": len(selected_ids),
                    "aggregate_l2_norm": float(np.linalg.norm(aggregate_delta)),
                    "clipping_radius": None,
                    "clipped_client_ids": [],
                    "baseline": config.aggregation.method,
                    "explicit_client_weights": config.aggregation.method == "fedavg",
                }
                algorithm_timings = baseline_timings
                aggregation_backend = str(baseline_timings["backend"])
                used_fallback = False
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
            oracle = _weighted_honest_mean(
                selected_ids,
                update_matrix,
                sample_counts,
                active_malicious_clients,
            )
            oracle_distance = None if oracle is None else l2_distance(aggregate_delta, oracle)

            # Approximate one broadcast plus one submitted float32 model delta per
            # selected client. JSON/event traffic is intentionally excluded.
            approximate_communication_bytes = int(
                2 * len(selected_ids) * parameter_count * np.dtype(np.float32).itemsize
            )
            timing_ms = {
                "model_training": model_training_ms,
                "attack_injection": attack_ms,
                "server_validation": server_validation_ms,
                "aggregation_wall": aggregation_wall_ms,
                "test_evaluation": test_evaluation_ms,
                **_algorithm_timing_ms(config.aggregation.method, algorithm_timings),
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
                _round_summary(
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
            reference_update = np.ascontiguousarray(aggregate_delta, dtype=np.float64)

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
    run_dir = _run_experiment(config)
    print(json.dumps({"status": "completed", "run_dir": str(run_dir)}, sort_keys=True))


if __name__ == "__main__":
    main()
