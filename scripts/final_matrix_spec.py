"""Frozen temporal-ablation manifest loading and case materialization."""

from __future__ import annotations

import json
import re
from dataclasses import dataclass, replace
from pathlib import Path
from typing import Any

from tdaw_fl.config import ExperimentConfig

from scripts.final_matrix_provenance import FINGERPRINT_ALGORITHM

REPO_ROOT = Path(__file__).resolve().parents[1]
DEFAULT_MANIFEST = REPO_ROOT / "configs" / "final-temporal-matrix.json"
EXPECTED_TEMPORAL_PARAMETERS = {
    "fingerprint_only": (0.0, 0.0, 0.0),
    "temporal_ema": (0.8, 0.0, 0.0),
    "full": (0.8, 0.25, 0.05),
}


@dataclass(frozen=True)
class MatrixCondition:
    condition_id: str
    label: str
    config_path: Path
    aggregation_method: str
    aggregation_variant: str | None
    template: ExperimentConfig


@dataclass(frozen=True)
class MatrixSpec:
    manifest_path: Path
    matrix_id: str
    research_question: str
    event_schema: Path
    seeds: tuple[int, ...]
    conditions: tuple[MatrixCondition, ...]
    primary_metrics: tuple[str, ...]
    frozen_scope: dict[str, Any]
    experiment_source_paths: tuple[str, ...]


@dataclass(frozen=True)
class MatrixCase:
    case_id: str
    condition_id: str
    condition_label: str
    aggregation_method: str
    aggregation_variant: str | None
    seed: int
    config: ExperimentConfig


def _read_json_object(path: Path) -> dict[str, Any]:
    value = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(value, dict):
        raise ValueError(f"{path} must contain a JSON object")
    return value


def _resolve_repo_path(value: Any, field: str) -> Path:
    if not isinstance(value, str) or not value:
        raise ValueError(f"{field} must be a non-empty path string")
    path = Path(value)
    return path.resolve() if path.is_absolute() else (REPO_ROOT / path).resolve()


def _required_string(value: Any, field: str) -> str:
    if not isinstance(value, str) or not value:
        raise ValueError(f"{field} must be a non-empty string")
    return value


def _require_config_subset(
    expected: dict[str, Any], actual: dict[str, Any], path: str
) -> None:
    for key, expected_value in expected.items():
        if key not in actual:
            raise ValueError(f"{path}.{key} is missing from a condition template")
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


def _validate_frozen_scope(
    raw: Any, conditions: list[MatrixCondition]
) -> dict[str, Any]:
    if not isinstance(raw, dict) or set(raw) != {"config", "derived"}:
        raise ValueError("frozen_scope must contain exactly config and derived objects")
    config_scope = raw["config"]
    derived_scope = raw["derived"]
    if not isinstance(config_scope, dict) or not config_scope:
        raise ValueError("frozen_scope.config must be a non-empty object")
    if not isinstance(derived_scope, dict) or set(derived_scope) != {
        "clients_per_round"
    }:
        raise ValueError("frozen_scope.derived must contain exactly clients_per_round")
    clients_per_round = derived_scope["clients_per_round"]
    if (
        isinstance(clients_per_round, bool)
        or not isinstance(clients_per_round, int)
        or clients_per_round <= 0
    ):
        raise ValueError(
            "frozen_scope.derived.clients_per_round must be a positive integer"
        )
    for condition in conditions:
        _require_config_subset(
            config_scope,
            condition.template.to_dict(),
            f"{condition.condition_id}.frozen_scope.config",
        )
        if condition.template.clients_per_round != clients_per_round:
            raise ValueError(
                f"{condition.condition_id}.frozen_scope.derived.clients_per_round "
                f"drifted: expected {clients_per_round}, got "
                f"{condition.template.clients_per_round}"
            )
    return raw


def _validate_experiment_source(
    raw: Any,
    manifest_path: Path,
    event_schema: Path,
    conditions: list[MatrixCondition],
) -> tuple[str, ...]:
    if not isinstance(raw, dict) or set(raw) != {"fingerprint_algorithm", "paths"}:
        raise ValueError(
            "experiment_source must contain exactly fingerprint_algorithm and paths"
        )
    if raw["fingerprint_algorithm"] != FINGERPRINT_ALGORITHM:
        raise ValueError(
            f"experiment_source.fingerprint_algorithm must be {FINGERPRINT_ALGORITHM!r}"
        )
    paths = raw["paths"]
    if not isinstance(paths, list) or not paths:
        raise ValueError("experiment_source.paths must be a non-empty list")
    if any(not isinstance(path, str) or not path for path in paths):
        raise ValueError("experiment_source.paths entries must be non-empty strings")
    if paths != sorted(paths) or len(paths) != len(set(paths)):
        raise ValueError("experiment_source.paths must be sorted and unique")
    for path in paths:
        candidate = Path(path)
        if (
            candidate.is_absolute()
            or ".." in candidate.parts
            or candidate.as_posix() != path
        ):
            raise ValueError(
                "experiment_source.paths entries must be normalized repository-relative paths"
            )
        if not (REPO_ROOT / candidate).exists():
            raise FileNotFoundError(f"experiment source path not found: {path}")
    required_files = [
        manifest_path,
        event_schema,
        *(condition.config_path for condition in conditions),
    ]
    try:
        required_paths = {
            required.relative_to(REPO_ROOT).as_posix() for required in required_files
        }
    except ValueError as error:
        raise ValueError(
            "the final manifest, event schema, and condition configs must be inside the repository"
        ) from error
    missing_required = sorted(required_paths - set(paths))
    if missing_required:
        raise ValueError(
            "experiment_source.paths omits required matrix inputs: "
            + ", ".join(missing_required)
        )
    return tuple(paths)


def _validate_condition_template(condition: MatrixCondition) -> None:
    config = condition.template
    method = condition.aggregation_method
    variant = condition.aggregation_variant
    if config.execution.mode != "local-research":
        raise ValueError(f"{condition.condition_id} must use local-research mode")
    if (
        config.aggregation.method != method
        or config.aggregation.tdaw_variant != variant
    ):
        raise ValueError(
            f"{condition.condition_id} must use aggregation method {method!r} "
            f"and variant {variant!r}"
        )
    if config.attack.kind != "sign_flip" or not (
        config.attack.start_round > 1
        and 0 < config.attack.active_rounds < config.attack.period
    ):
        raise ValueError(
            f"{condition.condition_id} must use a sign-flip schedule with warm-up and recovery"
        )
    if config.training.client_fraction != 1.0:
        raise ValueError(f"{condition.condition_id} must select every logical client")

    if method == "fedavg":
        return

    scoring = config.aggregation.tdaw.get("scoring")
    temporal = config.aggregation.tdaw.get("temporal")
    if not isinstance(scoring, dict) or not isinstance(temporal, dict):
        raise ValueError(
            f"{condition.condition_id} must define scoring and temporal sections"
        )
    if scoring.get("temporal_weight") != 0.0:
        raise ValueError(
            f"{condition.condition_id} must disable temporal fingerprint scoring"
        )
    if scoring.get("min_rounds_before_soft_reject") != 0:
        raise ValueError(
            f"{condition.condition_id} must use the matched zero-round warm-up"
        )
    expected = EXPECTED_TEMPORAL_PARAMETERS[variant]
    actual = (
        temporal.get("rho"),
        temporal.get("worsening_penalty"),
        temporal.get("recovery_bonus"),
    )
    if actual != expected:
        raise ValueError(
            f"{condition.condition_id} temporal parameters are {actual}, expected {expected}"
        )


def _paired_tdaw_mapping(config: ExperimentConfig) -> dict[str, Any]:
    value = config.to_dict()
    for key in ("name", "seed", "output_dir"):
        value["run"].pop(key)
    value["aggregation"].pop("tdaw_variant")
    temporal = value["aggregation"]["tdaw"]["temporal"]
    for key in ("rho", "worsening_penalty", "recovery_bonus"):
        temporal.pop(key)
    return value


def _paired_workload_mapping(config: ExperimentConfig) -> dict[str, Any]:
    value = config.to_dict()
    for key in ("name", "seed", "output_dir"):
        value["run"].pop(key)
    for key in ("method", "tdaw_variant", "tdaw"):
        value["aggregation"].pop(key, None)
    return value


def load_matrix_spec(manifest_path: Path = DEFAULT_MANIFEST) -> MatrixSpec:
    path = manifest_path.resolve()
    raw = _read_json_object(path)
    if raw.get("schema_version") != "1.0.0":
        raise ValueError("final matrix schema_version must be '1.0.0'")
    matrix_id = _required_string(raw.get("matrix_id"), "matrix_id")
    if re.fullmatch(r"[a-z0-9-]+", matrix_id) is None:
        raise ValueError(
            "matrix_id must contain only lowercase letters, digits, and hyphens"
        )
    event_schema = _resolve_repo_path(raw.get("event_schema"), "event_schema")
    if not event_schema.is_file():
        raise FileNotFoundError(f"event schema not found: {event_schema}")

    seeds = raw.get("seeds")
    if (
        not isinstance(seeds, list)
        or len(seeds) != 3
        or any(
            isinstance(seed, bool) or not isinstance(seed, int) or seed < 0
            for seed in seeds
        )
        or len(set(seeds)) != 3
    ):
        raise ValueError(
            "the frozen final matrix must contain exactly three unique seeds"
        )

    condition_values = raw.get("conditions")
    if not isinstance(condition_values, list) or len(condition_values) != 4:
        raise ValueError("the frozen final matrix must contain exactly four conditions")
    conditions = []
    for index, item in enumerate(condition_values):
        if not isinstance(item, dict):
            raise ValueError(f"conditions[{index}] must be an object")
        condition_id = _required_string(item.get("id"), f"conditions[{index}].id")
        if re.fullmatch(r"[a-z0-9-]+", condition_id) is None:
            raise ValueError(f"conditions[{index}].id has unsupported characters")
        method = _required_string(
            item.get("aggregation_method"), f"conditions[{index}].aggregation_method"
        )
        variant = item.get("aggregation_variant")
        if method == "fedavg":
            if variant is not None:
                raise ValueError(
                    "the FedAvg condition must use a null aggregation variant"
                )
        elif method == "tdaw":
            if (
                not isinstance(variant, str)
                or variant not in EXPECTED_TEMPORAL_PARAMETERS
            ):
                raise ValueError(f"unsupported temporal ablation variant: {variant}")
        else:
            raise ValueError(f"unsupported final-matrix aggregation method: {method}")
        config_path = _resolve_repo_path(
            item.get("config"), f"conditions[{index}].config"
        )
        condition = MatrixCondition(
            condition_id=condition_id,
            label=_required_string(item.get("label"), f"conditions[{index}].label"),
            config_path=config_path,
            aggregation_method=method,
            aggregation_variant=variant,
            template=ExperimentConfig.from_file(config_path),
        )
        _validate_condition_template(condition)
        conditions.append(condition)

    if len({condition.condition_id for condition in conditions}) != 4:
        raise ValueError("condition IDs must be unique")
    fedavg_conditions = [
        condition
        for condition in conditions
        if condition.aggregation_method == "fedavg"
    ]
    tdaw_conditions = [
        condition for condition in conditions if condition.aggregation_method == "tdaw"
    ]
    if len(fedavg_conditions) != 1 or {
        condition.aggregation_variant for condition in tdaw_conditions
    } != set(EXPECTED_TEMPORAL_PARAMETERS):
        raise ValueError(
            "conditions must contain FedAvg plus fingerprint-only, temporal-EMA, and full"
        )
    workload_reference = _paired_workload_mapping(conditions[0].template)
    for condition in conditions[1:]:
        if _paired_workload_mapping(condition.template) != workload_reference:
            raise ValueError(
                f"{condition.condition_id} differs outside the declared aggregation factors"
            )
    tdaw_reference = _paired_tdaw_mapping(tdaw_conditions[0].template)
    for condition in tdaw_conditions[1:]:
        if _paired_tdaw_mapping(condition.template) != tdaw_reference:
            raise ValueError(
                f"{condition.condition_id} differs outside the declared temporal factors"
            )

    frozen_scope = _validate_frozen_scope(raw.get("frozen_scope"), conditions)
    experiment_source_paths = _validate_experiment_source(
        raw.get("experiment_source"), path, event_schema, conditions
    )

    metrics = raw.get("primary_metrics")
    if (
        not isinstance(metrics, list)
        or not metrics
        or not all(isinstance(metric, str) and metric for metric in metrics)
    ):
        raise ValueError("primary_metrics must be a non-empty string list")
    return MatrixSpec(
        manifest_path=path,
        matrix_id=matrix_id,
        research_question=_required_string(
            raw.get("research_question"), "research_question"
        ),
        event_schema=event_schema,
        seeds=tuple(seeds),
        conditions=tuple(conditions),
        primary_metrics=tuple(metrics),
        frozen_scope=frozen_scope,
        experiment_source_paths=experiment_source_paths,
    )


def build_matrix_cases(spec: MatrixSpec, matrix_dir: Path) -> list[MatrixCase]:
    output_dir = str((matrix_dir / "runs").resolve())
    cases = []
    for seed in spec.seeds:
        for condition in spec.conditions:
            case_id = f"{condition.condition_id}-seed-{seed}"
            config = replace(
                condition.template,
                run=replace(
                    condition.template.run,
                    name=f"{spec.matrix_id}-{case_id}",
                    seed=seed,
                    output_dir=output_dir,
                ),
            )
            config.validate()
            cases.append(
                MatrixCase(
                    case_id=case_id,
                    condition_id=condition.condition_id,
                    condition_label=condition.label,
                    aggregation_method=condition.aggregation_method,
                    aggregation_variant=condition.aggregation_variant,
                    seed=seed,
                    config=config,
                )
            )
    return cases


def materialize_configs(cases: list[MatrixCase], matrix_dir: Path) -> dict[str, Path]:
    config_dir = matrix_dir / "configs"
    config_dir.mkdir(parents=True, exist_ok=True)
    paths = {}
    for case in cases:
        path = config_dir / f"{case.case_id}.json"
        content = json.dumps(case.config.to_dict(), indent=2, sort_keys=True) + "\n"
        if path.exists() and path.read_text(encoding="utf-8") != content:
            raise ValueError(f"materialized config changed since checkpoint: {path}")
        if not path.exists():
            path.write_text(content, encoding="utf-8")
        paths[case.case_id] = path
    return paths
