"""Artifact validation and metric extraction for the frozen final matrix."""

from __future__ import annotations

import json
import math
import statistics
from pathlib import Path
from typing import Any, Iterable

from tdaw_fl.attacks import attack_is_active
from tdaw_fl.artifacts import verify_run_artifacts
from tdaw_fl.config import AttackConfig

from scripts.final_matrix_spec import MatrixCase

RUN_METRICS = (
    "final_accuracy",
    "best_accuracy",
    "mean_test_accuracy",
    "mean_active_malicious_weight_mass",
    "mean_fpr",
    "mean_oracle_honest_mean_distance",
    "mean_active_attacker_trust",
    "mean_inactive_attacker_trust",
    "mean_aggregation_wall_ms",
    "mean_model_training_ms",
    "mean_server_validation_ms",
    "mean_round_wall_ms",
)
METHOD_RUN_METRICS = {
    "fedavg": ("mean_baseline_total_wall_ms",),
    "tdaw": (
        "mean_bridge_total_wall_ms",
        "mean_rust_algorithm_phase_sum_ms",
    ),
}
RUST_ALGORITHM_TIMING_PHASES = (
    "rust_fingerprinting",
    "rust_scoring_weighting",
    "rust_aggregation",
)
ROUND_METRICS = (
    "test_accuracy",
    "malicious_weight_mass",
    "fpr",
    "oracle_honest_mean_distance",
    "attacker_trust",
    "attacker_weight_mass",
    "aggregation_wall_ms",
)


def read_json_object(path: Path) -> dict[str, Any]:
    value = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(value, dict):
        raise ValueError(f"{path} must contain a JSON object")
    return value


def _number(value: Any, field: str) -> float:
    if (
        isinstance(value, bool)
        or not isinstance(value, (int, float))
        or not math.isfinite(value)
    ):
        raise ValueError(f"{field} must be a finite number")
    return float(value)


def _mean(values: Iterable[float], field: str) -> float:
    data = list(values)
    if not data:
        raise ValueError(f"{field} has no observations")
    return statistics.fmean(data)


def _client_ids(value: Any, field: str) -> tuple[str, ...]:
    if not isinstance(value, list) or any(not isinstance(item, str) for item in value):
        raise ValueError(f"{field} must be a list of strings")
    if len(value) != len(set(value)):
        raise ValueError(f"{field} must not contain duplicates")
    return tuple(sorted(value))


def _require_config_subset(
    expected: dict[str, Any], actual: dict[str, Any], path: str
) -> None:
    """Require frozen inputs while allowing resolved authoritative Rust defaults."""
    for key, expected_value in expected.items():
        if key not in actual:
            raise ValueError(f"{path}.{key} is missing from the resolved config")
        actual_value = actual[key]
        if isinstance(expected_value, dict):
            if not isinstance(actual_value, dict):
                raise ValueError(f"{path}.{key} must remain an object")
            _require_config_subset(expected_value, actual_value, f"{path}.{key}")
        elif isinstance(expected_value, bool) != isinstance(actual_value, bool):
            raise ValueError(
                f"{path}.{key} drifted: expected {expected_value!r}, got {actual_value!r}"
            )
        elif actual_value != expected_value:
            raise ValueError(
                f"{path}.{key} drifted: expected {expected_value!r}, got {actual_value!r}"
            )


def _read_events(path: Path) -> list[dict[str, Any]]:
    events = []
    for line_number, line in enumerate(
        path.read_text(encoding="utf-8").splitlines(), 1
    ):
        value = json.loads(line)
        if not isinstance(value, dict):
            raise ValueError(f"{path} line {line_number} must be an object")
        events.append(value)
    return events


def _attacker_rounds(
    events: list[dict[str, Any]],
    expected_rounds: set[int],
    expected_attacker_ids: tuple[str, ...],
    attack: AttackConfig,
) -> dict[int, dict[str, Any]]:
    expected_ids = set(expected_attacker_ids)
    decisions: dict[int, dict[str, dict[str, Any]]] = {}
    for event in events:
        payload = event.get("payload")
        round_number = event.get("round")
        if event.get("event_type") != "client_decision" or not isinstance(
            payload, dict
        ):
            continue
        if isinstance(round_number, bool) or not isinstance(round_number, int):
            raise ValueError("client decision must have an integer round")
        client_id = payload.get("client_id")
        if not isinstance(client_id, str):
            raise ValueError("client decision must have a string client_id")
        configured = payload.get("is_configured_malicious_client")
        if configured is True and client_id not in expected_ids:
            raise ValueError(
                f"round {round_number} marks unexpected attacker {client_id!r}"
            )
        if (
            client_id not in expected_ids
            and payload.get("is_malicious_ground_truth") is True
        ):
            raise ValueError(
                f"round {round_number} marks non-attacker {client_id!r} as active"
            )
        if configured is not True:
            if client_id in expected_ids:
                raise ValueError(
                    f"round {round_number} does not mark expected attacker {client_id!r}"
                )
            continue
        round_decisions = decisions.setdefault(round_number, {})
        if client_id in round_decisions:
            raise ValueError(
                f"round {round_number} repeats attacker decision {client_id!r}"
            )
        round_decisions[client_id] = payload
    if set(decisions) != expected_rounds:
        raise ValueError(
            "events must contain configured-attacker decisions for every round"
        )

    result = {}
    for round_number, by_id in decisions.items():
        if set(by_id) != expected_ids:
            raise ValueError(
                f"round {round_number} attacker IDs do not match malicious-clients.json"
            )
        items = list(by_id.values())
        expected_active = attack_is_active(attack, round_number)
        if any(
            item.get("is_malicious_ground_truth") is not expected_active
            for item in items
        ):
            raise ValueError(
                f"round {round_number} attacker activity disagrees with the frozen schedule"
            )
        if any(item.get("weight_is_defined") is not True for item in items):
            raise ValueError(f"round {round_number} attacker weights must be defined")
        result[round_number] = {
            "attack_active": expected_active,
            "attacker_trust": _mean(
                (_number(item.get("trust"), "attacker trust") for item in items),
                "attacker trust",
            ),
            "attacker_weight_mass": sum(
                _number(item.get("weight"), "attacker weight") for item in items
            ),
        }
    return result


def round_row(
    case: MatrixCase,
    item: dict[str, Any],
    attacker: dict[str, Any],
) -> dict[str, Any]:
    round_number = int(item["round"])
    detector = item.get("detector")
    timing = item.get("timing_ms")
    if not isinstance(detector, dict) or detector.get("available") is not True:
        raise ValueError(f"{case.case_id} round {round_number} detector is unavailable")
    if not isinstance(timing, dict):
        raise ValueError(f"{case.case_id} round {round_number} timing_ms is missing")
    bridge_total_wall_ms = None
    rust_algorithm_phase_sum_ms = None
    baseline_total_wall_ms = None
    if case.aggregation_method == "tdaw":
        bridge_total_wall_ms = _number(
            timing.get("bridge_total_wall"), "bridge total wall"
        )
        rust_algorithm_phase_sum_ms = sum(
            _number(timing.get(phase), phase) for phase in RUST_ALGORITHM_TIMING_PHASES
        )
    elif case.aggregation_method == "fedavg":
        baseline_total_wall_ms = _number(
            timing.get("baseline_total_wall"), "baseline total wall"
        )
    row = {
        "case_id": case.case_id,
        "condition_id": case.condition_id,
        "condition_label": case.condition_label,
        "aggregation_method": case.aggregation_method,
        "aggregation_variant": case.aggregation_variant,
        "seed": case.seed,
        "round": round_number,
        "attack_active": attacker["attack_active"],
        "test_accuracy": _number(item.get("test_accuracy"), "test_accuracy"),
        "malicious_weight_mass": _number(
            detector.get("malicious_weight_mass"), "malicious_weight_mass"
        ),
        "fpr": _number(detector.get("fpr"), "fpr"),
        "oracle_honest_mean_distance": _number(
            item.get("oracle_honest_mean_distance"), "oracle distance"
        ),
        "attacker_trust": attacker["attacker_trust"],
        "attacker_weight_mass": attacker["attacker_weight_mass"],
        "aggregation_wall_ms": _number(
            timing.get("aggregation_wall"), "aggregation wall"
        ),
        "model_training_ms": _number(timing.get("model_training"), "model training"),
        "server_validation_ms": _number(
            timing.get("server_validation"), "server validation"
        ),
        "round_wall_ms": _number(timing.get("round_wall"), "round wall"),
        "bridge_total_wall_ms": bridge_total_wall_ms,
        "rust_algorithm_phase_sum_ms": rust_algorithm_phase_sum_ms,
        "baseline_total_wall_ms": baseline_total_wall_ms,
    }
    if not row["attack_active"] and row["malicious_weight_mass"] != 0.0:
        raise ValueError(
            f"{case.case_id} round {round_number} has inactive malicious mass"
        )
    if row["attack_active"] and not math.isclose(
        row["malicious_weight_mass"],
        row["attacker_weight_mass"],
        rel_tol=1.0e-12,
        abs_tol=1.0e-12,
    ):
        raise ValueError(
            f"{case.case_id} round {round_number} detector malicious weight mass "
            "does not equal the summed attacker decision weights"
        )
    if case.aggregation_method == "fedavg" and not math.isclose(
        row["attacker_trust"], 1.0, rel_tol=0.0, abs_tol=1.0e-12
    ):
        raise ValueError(
            f"{case.case_id} round {round_number} FedAvg trust placeholder is not 1.0"
        )
    return row


def _method_mean(
    rows: list[dict[str, Any]], key: str, field: str, *, applicable: bool
) -> float | None:
    if not applicable:
        return None
    return _mean((float(row[key]) for row in rows), field)


def extract_run_metrics(
    case: MatrixCase, run_dir: Path, event_schema: Path
) -> tuple[dict[str, Any], list[dict[str, Any]], dict[str, Any]]:
    """Verify one run and extract run-level and round-level analysis rows."""
    verify_run_artifacts(run_dir, event_schema)
    summary = read_json_object(run_dir / "summary.json")
    resolved = read_json_object(run_dir / "resolved-config.json")
    environment = read_json_object(run_dir / "environment.json")
    partition = read_json_object(run_dir / "partition-manifest.json")
    _require_config_subset(case.config.to_dict(), resolved, case.case_id)

    run_config = resolved.get("run")
    aggregation = resolved.get("aggregation")
    if not isinstance(run_config, dict) or not isinstance(aggregation, dict):
        raise ValueError("resolved run and aggregation sections must be objects")
    if run_config.get("seed") != case.seed:
        raise ValueError(f"{case.case_id} resolved seed does not match the matrix")
    if aggregation.get("tdaw_variant") != case.aggregation_variant:
        raise ValueError(f"{case.case_id} resolved variant does not match the matrix")
    if (
        summary.get("status") != "completed"
        or summary.get("aggregation_method") != case.aggregation_method
        or summary.get("aggregation_variant") != case.aggregation_variant
    ):
        raise ValueError(f"{case.case_id} summary is not a completed matched condition")

    values = summary.get("rounds")
    if not isinstance(values, list) or not values:
        raise ValueError(f"{case.case_id} summary must contain rounds")
    rounds = []
    for round_number, item in enumerate(values, 1):
        if not isinstance(item, dict) or item.get("round") != round_number:
            raise ValueError(
                f"{case.case_id} rounds must be consecutive and one-indexed"
            )
        rounds.append(item)
    training = resolved.get("training")
    if not isinstance(training, dict) or training.get("rounds") != len(rounds):
        raise ValueError(f"{case.case_id} did not complete every configured round")

    summary_malicious_ids = _client_ids(
        summary.get("malicious_client_ids"), "summary.malicious_client_ids"
    )
    malicious_record = read_json_object(run_dir / "malicious-clients.json")
    artifact_malicious_ids = _client_ids(
        malicious_record.get("client_ids"), "malicious-clients.json client_ids"
    )
    if summary_malicious_ids != artifact_malicious_ids:
        raise ValueError(
            f"{case.case_id} summary and malicious-clients.json attacker IDs differ"
        )
    expected_attacker_count = math.floor(
        case.config.data.num_clients * case.config.attack.fraction
    )
    if len(artifact_malicious_ids) != expected_attacker_count:
        raise ValueError(
            f"{case.case_id} has {len(artifact_malicious_ids)} configured attackers; "
            f"expected {expected_attacker_count}"
        )

    attacker_by_round = _attacker_rounds(
        _read_events(run_dir / "events.jsonl"),
        set(range(1, len(rounds) + 1)),
        artifact_malicious_ids,
        case.config.attack,
    )
    round_rows = [
        round_row(case, item, attacker_by_round[int(item["round"])]) for item in rounds
    ]
    active = [row for row in round_rows if row["attack_active"]]
    inactive = [row for row in round_rows if not row["attack_active"]]
    final_accuracy = _number(summary.get("final_accuracy"), "summary.final_accuracy")
    if final_accuracy != round_rows[-1]["test_accuracy"]:
        raise ValueError(
            f"{case.case_id} final accuracy does not match its final round"
        )

    is_tdaw = case.aggregation_method == "tdaw"
    is_fedavg = case.aggregation_method == "fedavg"
    run_row = {
        "case_id": case.case_id,
        "condition_id": case.condition_id,
        "condition_label": case.condition_label,
        "aggregation_method": case.aggregation_method,
        "aggregation_variant": case.aggregation_variant,
        "seed": case.seed,
        "run_id": summary.get("run_id"),
        "run_dir": run_dir.name,
        "final_accuracy": final_accuracy,
        "best_accuracy": _number(summary.get("best_accuracy"), "summary.best_accuracy"),
        "mean_test_accuracy": _mean(
            (row["test_accuracy"] for row in round_rows), "mean_test_accuracy"
        ),
        "mean_active_malicious_weight_mass": _mean(
            (row["malicious_weight_mass"] for row in active), "active malicious mass"
        ),
        "mean_fpr": _mean((row["fpr"] for row in round_rows), "mean_fpr"),
        "mean_oracle_honest_mean_distance": _mean(
            (row["oracle_honest_mean_distance"] for row in round_rows),
            "oracle distance",
        ),
        "mean_active_attacker_trust": _mean(
            (row["attacker_trust"] for row in active), "active attacker trust"
        ),
        "mean_inactive_attacker_trust": _mean(
            (row["attacker_trust"] for row in inactive), "inactive attacker trust"
        ),
        "mean_aggregation_wall_ms": _mean(
            (row["aggregation_wall_ms"] for row in round_rows), "aggregation wall"
        ),
        "mean_model_training_ms": _mean(
            (row["model_training_ms"] for row in round_rows), "model training"
        ),
        "mean_server_validation_ms": _mean(
            (row["server_validation_ms"] for row in round_rows),
            "server validation",
        ),
        "mean_round_wall_ms": _mean(
            (row["round_wall_ms"] for row in round_rows), "round wall"
        ),
        "mean_bridge_total_wall_ms": _method_mean(
            round_rows,
            "bridge_total_wall_ms",
            "bridge total wall",
            applicable=is_tdaw,
        ),
        "mean_rust_algorithm_phase_sum_ms": _method_mean(
            round_rows,
            "rust_algorithm_phase_sum_ms",
            "Rust algorithm phase sum",
            applicable=is_tdaw,
        ),
        "mean_baseline_total_wall_ms": _method_mean(
            round_rows,
            "baseline_total_wall_ms",
            "baseline total wall",
            applicable=is_fedavg,
        ),
    }
    provenance = {
        "case_id": case.case_id,
        "git_commit": environment.get("git_commit"),
        "git_dirty": environment.get("git_dirty"),
        "partition_manifest_hash": partition.get("manifest_sha256"),
        "malicious_client_ids": artifact_malicious_ids,
    }
    return run_row, round_rows, provenance
