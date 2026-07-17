#!/usr/bin/env python3
"""Run the paired P1 malicious-fraction and data-heterogeneity sweep."""

from __future__ import annotations

import argparse
import csv
import io
import json
import math
import os
import subprocess
import sys
import tempfile
from dataclasses import dataclass, replace
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

from tdaw_fl.config import ExperimentConfig


MALICIOUS_FRACTIONS = (0.0, 0.2, 0.4)
DATA_LEVELS = (
    ("iid", "iid", 1.0),
    ("dirichlet-alpha-1p0", "dirichlet", 1.0),
    ("dirichlet-alpha-0p3", "dirichlet", 0.3),
)
EXPECTED_CASE_COUNT = len(MALICIOUS_FRACTIONS) * len(DATA_LEVELS)
DETECTOR_METRICS = (
    "tpr",
    "fpr",
    "precision",
    "f1",
    "honest_rejection_rate",
    "malicious_weight_mass",
    "malicious_support",
    "honest_support",
    "accepted_count",
    "weight_entropy",
    "low_weight_threshold",
)
NULLABLE_DETECTOR_METRICS = frozenset(
    {
        "tpr",
        "fpr",
        "precision",
        "f1",
        "honest_rejection_rate",
        "malicious_weight_mass",
        "weight_entropy",
    }
)
BASE_COLUMNS = (
    "case_id",
    "status",
    "returncode",
    "config_path",
    "run_dir",
    "run_id",
    "name",
    "seed",
    "partition",
    "partition_manifest_hash",
    "dirichlet_alpha",
    "malicious_fraction",
    "malicious_client_count",
    "malicious_client_ids",
    "attack_kind",
    "aggregation_method",
    "aggregation_variant",
    "round_count",
    "final_accuracy",
    "best_accuracy",
    "final_loss",
    "duration_ms",
    "final_detector_available",
    "final_detector_reason",
    *(f"final_detector_{metric}" for metric in DETECTOR_METRICS),
    *(f"mean_detector_{metric}" for metric in DETECTOR_METRICS),
    "final_oracle_honest_mean_distance",
    "mean_oracle_honest_mean_distance",
    "error_type",
    "error_message",
    "stdout_tail",
    "stderr_tail",
)


@dataclass(frozen=True)
class SweepCase:
    case_id: str
    partition: str
    dirichlet_alpha: float
    malicious_fraction: float
    config: ExperimentConfig


def build_sweep_cases(base: ExperimentConfig, sweep_dir: Path) -> list[SweepCase]:
    """Build the nine resolved cases while preserving every non-factor setting."""
    if base.execution.mode != "local-research":
        raise ValueError("sweep base config must use execution.mode='local-research'")

    cases = []
    run_output_dir = str(sweep_dir / "runs")
    for level_id, partition, alpha in DATA_LEVELS:
        for fraction in MALICIOUS_FRACTIONS:
            percentage = round(fraction * 100)
            case_id = f"{level_id}-malicious-{percentage:02d}"
            config = replace(
                base,
                run=replace(
                    base.run,
                    name=f"{base.run.name}-{case_id}",
                    output_dir=run_output_dir,
                ),
                data=replace(
                    base.data,
                    partition=partition,
                    dirichlet_alpha=alpha,
                ),
                attack=replace(base.attack, fraction=fraction),
            )
            config.validate()
            cases.append(
                SweepCase(
                    case_id=case_id,
                    partition=partition,
                    dirichlet_alpha=alpha,
                    malicious_fraction=fraction,
                    config=config,
                )
            )
    return cases


def write_sweep_configs(cases: list[SweepCase], sweep_dir: Path) -> dict[str, Path]:
    """Persist materialized per-run JSON inputs and return their paths by case ID."""
    config_dir = sweep_dir / "configs"
    config_dir.mkdir(parents=True, exist_ok=True)
    paths = {}
    for case in cases:
        path = config_dir / f"{case.case_id}.json"
        path.write_text(
            json.dumps(case.config.to_dict(), indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
        )
        paths[case.case_id] = path
    return paths


def parse_run_result(stdout: str) -> tuple[str, Path]:
    """Extract the local runner's final machine-readable status and run directory."""
    for line in reversed(stdout.splitlines()):
        try:
            value = json.loads(line)
        except json.JSONDecodeError:
            continue
        if (
            isinstance(value, dict)
            and value.get("status") in {"completed", "failed"}
            and isinstance(value.get("run_dir"), str)
        ):
            return str(value["status"]), Path(value["run_dir"])
    raise ValueError("local runner did not emit a final result with run_dir")


def parse_run_dir(stdout: str) -> Path:
    """Extract a completed local runner's machine-readable run directory."""
    status, run_dir = parse_run_result(stdout)
    if status != "completed":
        raise ValueError(
            f"local runner reported status={status!r}, expected 'completed'"
        )
    return run_dir


def _read_json_object(path: Path) -> dict[str, Any]:
    value = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(value, dict):
        raise ValueError(f"expected a JSON object in {path}")
    return value


def _finite_number(value: Any, field: str, *, nullable: bool = False) -> float | None:
    if value is None and nullable:
        return None
    if (
        isinstance(value, bool)
        or not isinstance(value, (int, float))
        or not math.isfinite(value)
    ):
        suffix = " or null" if nullable else ""
        raise ValueError(f"{field} must be a finite number{suffix}")
    return float(value)


def _mean(values: list[float | None]) -> float | None:
    present = [value for value in values if value is not None]
    return None if not present else sum(present) / len(present)


def _round_objects(summary: dict[str, Any]) -> list[dict[str, Any]]:
    rounds = summary.get("rounds")
    if not isinstance(rounds, list) or not all(
        isinstance(item, dict) for item in rounds
    ):
        raise ValueError("completed run summary must contain a list of round objects")
    if not rounds:
        raise ValueError("completed run summary must contain at least one round")
    return rounds


def summarize_completed_run(
    case: SweepCase,
    config_path: Path,
    run_dir: Path,
    *,
    returncode: int = 0,
) -> dict[str, Any]:
    """Flatten one completed run into a stable comparison record."""
    resolved = _read_json_object(run_dir / "resolved-config.json")
    partition_manifest = _read_json_object(run_dir / "partition-manifest.json")
    summary = _read_json_object(run_dir / "summary.json")
    if summary.get("status") != "completed":
        raise ValueError("completed run summary must have status='completed'")
    rounds = _round_objects(summary)
    detectors: list[dict[str, Any]] = []
    timings_by_round: list[dict[str, Any]] = []
    oracle_distances: list[float | None] = []
    for index, item in enumerate(rounds, start=1):
        detector = item.get("detector")
        if not isinstance(detector, dict):
            raise ValueError(f"round {index} detector must be an object")
        timings = item.get("timing_ms")
        if not isinstance(timings, dict) or not timings:
            raise ValueError(f"round {index} timing_ms must be a non-empty object")
        if "oracle_honest_mean_distance" not in item:
            raise ValueError(f"round {index} must contain oracle_honest_mean_distance")
        detectors.append(detector)
        timings_by_round.append(timings)
        oracle_distances.append(
            _finite_number(
                item["oracle_honest_mean_distance"],
                f"round {index} oracle_honest_mean_distance",
                nullable=True,
            )
        )
    final_detector = detectors[-1]
    final_available = final_detector.get("available")
    if not isinstance(final_available, bool):
        raise ValueError("final round detector.available must be a boolean")
    final_reason = final_detector.get("reason")
    if final_reason is not None and not isinstance(final_reason, str):
        raise ValueError("final round detector.reason must be a string or null")

    data = resolved.get("data", {})
    run = resolved.get("run", {})
    attack = resolved.get("attack", {})
    aggregation = resolved.get("aggregation", {})
    if not all(
        isinstance(section, dict) for section in (data, run, attack, aggregation)
    ):
        raise ValueError("resolved config sections must be objects")

    malicious_client_ids = summary.get("malicious_client_ids", [])
    if not isinstance(malicious_client_ids, list):
        raise ValueError("malicious_client_ids must be a list")
    partition_manifest_hash = partition_manifest.get("manifest_sha256")
    if not isinstance(partition_manifest_hash, str) or not partition_manifest_hash:
        raise ValueError("partition manifest must contain a non-empty manifest_sha256")

    record: dict[str, Any] = {
        "case_id": case.case_id,
        "status": summary.get("status"),
        "returncode": returncode,
        "config_path": str(config_path),
        "run_dir": str(run_dir),
        "run_id": summary.get("run_id"),
        "name": summary.get("name", run.get("name")),
        "seed": run.get("seed"),
        "partition": data.get("partition"),
        "partition_manifest_hash": partition_manifest_hash,
        "dirichlet_alpha": (
            data.get("dirichlet_alpha")
            if data.get("partition") == "dirichlet"
            else None
        ),
        "malicious_fraction": attack.get("fraction"),
        "malicious_client_count": len(malicious_client_ids),
        "malicious_client_ids": json.dumps(
            sorted(str(client_id) for client_id in malicious_client_ids),
            separators=(",", ":"),
        ),
        "attack_kind": attack.get("kind"),
        "aggregation_method": summary.get(
            "aggregation_method", aggregation.get("method")
        ),
        "aggregation_variant": summary.get(
            "aggregation_variant", aggregation.get("tdaw_variant")
        ),
        "round_count": len(rounds),
        "final_accuracy": _finite_number(
            summary.get("final_accuracy"), "summary.final_accuracy"
        ),
        "best_accuracy": _finite_number(
            summary.get("best_accuracy"), "summary.best_accuracy"
        ),
        "final_loss": _finite_number(summary.get("final_loss"), "summary.final_loss"),
        "duration_ms": _finite_number(
            summary.get("duration_ms"), "summary.duration_ms"
        ),
        "final_detector_available": final_available,
        "final_detector_reason": final_reason,
        "final_oracle_honest_mean_distance": oracle_distances[-1],
        "mean_oracle_honest_mean_distance": _mean(oracle_distances),
        "error_type": None,
        "error_message": None,
        "stdout_tail": None,
        "stderr_tail": None,
    }

    for metric in DETECTOR_METRICS:
        nullable = metric in NULLABLE_DETECTOR_METRICS
        values: list[float | None] = []
        for index, detector in enumerate(detectors, start=1):
            if metric not in detector:
                raise ValueError(f"round {index} detector must contain {metric}")
            values.append(
                _finite_number(
                    detector[metric],
                    f"round {index} detector.{metric}",
                    nullable=nullable,
                )
            )
        record[f"final_detector_{metric}"] = values[-1]
        record[f"mean_detector_{metric}"] = _mean(values)

    timing_keys = sorted(timings_by_round[0])
    expected_timing_keys = set(timing_keys)
    for index, timings in enumerate(timings_by_round[1:], start=2):
        if set(timings) != expected_timing_keys:
            raise ValueError(f"round {index} timing_ms keys do not match round 1")
    for key in timing_keys:
        values = [
            _finite_number(
                timings[key],
                f"round {index} timing_ms.{key}",
            )
            for index, timings in enumerate(timings_by_round, start=1)
        ]
        record[f"mean_timing_ms_{key}"] = _mean(values)
    return record


def failed_run_record(
    case: SweepCase,
    config_path: Path,
    *,
    returncode: int,
    error_type: str,
    error_message: str,
    stdout: str,
    stderr: str,
    run_dir: Path | None = None,
) -> dict[str, Any]:
    """Preserve a failed matrix cell without fabricating scientific metrics."""
    return {
        "case_id": case.case_id,
        "status": "failed",
        "returncode": returncode,
        "config_path": str(config_path),
        "run_dir": None if run_dir is None else str(run_dir),
        "run_id": None,
        "name": case.config.run.name,
        "seed": case.config.run.seed,
        "partition": case.partition,
        "partition_manifest_hash": None,
        "dirichlet_alpha": case.dirichlet_alpha
        if case.partition == "dirichlet"
        else None,
        "malicious_fraction": case.malicious_fraction,
        "malicious_client_count": None,
        "malicious_client_ids": None,
        "attack_kind": case.config.attack.kind,
        "aggregation_method": case.config.aggregation.method,
        "aggregation_variant": case.config.aggregation.tdaw_variant,
        "round_count": None,
        "final_accuracy": None,
        "best_accuracy": None,
        "final_loss": None,
        "duration_ms": None,
        "final_detector_available": None,
        "final_detector_reason": None,
        "final_oracle_honest_mean_distance": None,
        "mean_oracle_honest_mean_distance": None,
        "error_type": error_type,
        "error_message": error_message,
        "stdout_tail": "\n".join(stdout.splitlines()[-20:]),
        "stderr_tail": "\n".join(stderr.splitlines()[-20:]),
    }


def write_process_logs(run_dir: Path, stdout: str, stderr: str) -> None:
    """Persist captured child output beside the run's reproducibility artifacts."""
    (run_dir / "stdout.log").write_text(stdout, encoding="utf-8")
    (run_dir / "stderr.log").write_text(stderr, encoding="utf-8")


def _validated_run_dir(case: SweepCase, run_dir: Path) -> Path:
    expected_root = Path(case.config.run.output_dir).resolve()
    candidate = run_dir.resolve()
    if candidate.parent != expected_root:
        raise ValueError(
            f"reported run directory {candidate} is not a direct child of {expected_root}"
        )
    if not candidate.is_dir():
        raise ValueError(f"reported run directory does not exist: {candidate}")
    return candidate


def run_sweep_case(case: SweepCase, config_path: Path) -> dict[str, Any]:
    process = subprocess.run(
        [sys.executable, "-m", "tdaw_fl.local_sim", "--config", str(config_path)],
        text=True,
        capture_output=True,
        check=False,
    )
    reported_status: str | None
    run_dir: Path | None
    result_error: ValueError | None = None
    try:
        reported_status, reported_run_dir = parse_run_result(process.stdout)
        run_dir = _validated_run_dir(case, reported_run_dir)
    except ValueError as error:
        reported_status = None
        run_dir = None
        result_error = error
    if run_dir is not None:
        write_process_logs(run_dir, process.stdout, process.stderr)

    if process.returncode != 0:
        error_message = f"local runner exited with status {process.returncode}"
        if result_error is not None:
            error_message = f"{error_message}; {result_error}"
        return failed_run_record(
            case,
            config_path,
            returncode=process.returncode,
            error_type="child_process_failed",
            error_message=error_message,
            stdout=process.stdout,
            stderr=process.stderr,
            run_dir=run_dir,
        )

    try:
        if result_error is not None:
            raise result_error
        if reported_status != "completed" or run_dir is None:
            raise ValueError("successful child did not report status='completed'")
        return summarize_completed_run(case, config_path, run_dir)
    except (OSError, ValueError, KeyError, TypeError) as error:
        return failed_run_record(
            case,
            config_path,
            returncode=process.returncode,
            error_type=type(error).__name__,
            error_message=str(error),
            stdout=process.stdout,
            stderr=process.stderr,
            run_dir=run_dir,
        )


def write_consolidated_outputs(
    sweep_dir: Path,
    base_config_path: Path,
    records: list[dict[str, Any]],
) -> tuple[Path, Path]:
    """Atomically checkpoint JSON authority and its derived CSV run table."""
    if not sweep_dir.is_dir():
        raise FileNotFoundError(f"sweep directory does not exist: {sweep_dir}")
    extra_columns = sorted(
        {key for record in records for key in record if key not in BASE_COLUMNS}
    )
    columns = [*BASE_COLUMNS, *extra_columns]
    normalized = [
        {column: record.get(column) for column in columns} for record in records
    ]
    status = _sweep_status(normalized)
    payload = {
        "schema_version": "1.0.0",
        "status": status,
        "base_config": str(base_config_path),
        "matrix": {
            "malicious_fractions": list(MALICIOUS_FRACTIONS),
            "data_levels": [
                {
                    "partition": partition,
                    "dirichlet_alpha": alpha if partition == "dirichlet" else None,
                }
                for _, partition, alpha in DATA_LEVELS
            ],
        },
        "runs": normalized,
    }

    json_path = sweep_dir / "summary.json"
    csv_path = sweep_dir / "summary.csv"
    json_text = (
        json.dumps(
            payload,
            allow_nan=False,
            indent=2,
            sort_keys=True,
        )
        + "\n"
    )
    csv_buffer = io.StringIO(newline="")
    writer = csv.DictWriter(csv_buffer, fieldnames=columns)
    writer.writeheader()
    writer.writerows(normalized)
    _replace_checkpoint_files(
        json_path=json_path,
        json_text=json_text,
        csv_path=csv_path,
        csv_text=csv_buffer.getvalue(),
    )
    return json_path, csv_path


def _write_temp_file(path: Path, content: str) -> Path:
    temporary_path: Path | None = None
    try:
        with tempfile.NamedTemporaryFile(
            "w",
            encoding="utf-8",
            newline="",
            dir=path.parent,
            prefix=f".{path.name}.",
            suffix=".tmp",
            delete=False,
        ) as handle:
            temporary_path = Path(handle.name)
            handle.write(content)
            handle.flush()
            os.fsync(handle.fileno())
        return temporary_path
    except Exception:
        if temporary_path is not None:
            temporary_path.unlink(missing_ok=True)
        raise


def _replace_checkpoint_files(
    *,
    json_path: Path,
    json_text: str,
    csv_path: Path,
    csv_text: str,
) -> None:
    """Replace CSV first so JSON always remains the authoritative checkpoint."""
    temporary_paths: list[Path] = []
    try:
        temporary_csv = _write_temp_file(csv_path, csv_text)
        temporary_paths.append(temporary_csv)
        temporary_json = _write_temp_file(json_path, json_text)
        temporary_paths.append(temporary_json)
        temporary_csv.replace(csv_path)
        temporary_json.replace(json_path)
    finally:
        for temporary_path in temporary_paths:
            temporary_path.unlink(missing_ok=True)


def _sweep_status(records: list[dict[str, Any]]) -> str:
    if len(records) > EXPECTED_CASE_COUNT:
        raise ValueError(
            f"sweep has {len(records)} records, expected at most {EXPECTED_CASE_COUNT}"
        )
    statuses = {record.get("status") for record in records}
    if not statuses <= {"completed", "failed"}:
        raise ValueError(
            f"unsupported sweep record statuses: {sorted(map(str, statuses))}"
        )
    if len(records) < EXPECTED_CASE_COUNT:
        return "running"
    return "failed" if "failed" in statuses else "completed"


def _parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "base_config", type=Path, help="Base TOML or JSON experiment config"
    )
    parser.add_argument(
        "--sweep-dir",
        type=Path,
        default=None,
        help="Directory for generated configs, runs, and consolidated summaries",
    )
    return parser.parse_args(argv)


def default_sweep_dir(now: datetime | None = None) -> Path:
    instant = datetime.now(UTC) if now is None else now.astimezone(UTC)
    timestamp = instant.strftime("%Y%m%dT%H%M%SZ")
    return Path(".data/sweeps") / f"p1-coverage-{timestamp}"


def main(argv: list[str] | None = None) -> None:
    args = _parse_args(argv)
    sweep_dir = default_sweep_dir() if args.sweep_dir is None else args.sweep_dir
    base = ExperimentConfig.from_file(args.base_config)
    cases = build_sweep_cases(base, sweep_dir)
    try:
        sweep_dir.mkdir(parents=True, exist_ok=False)
    except FileExistsError as error:
        raise FileExistsError(f"sweep directory already exists: {sweep_dir}") from error
    config_paths = write_sweep_configs(cases, sweep_dir)

    records: list[dict[str, Any]] = []
    json_path, csv_path = write_consolidated_outputs(
        sweep_dir, args.base_config, records
    )
    for case in cases:
        print(json.dumps({"case_id": case.case_id, "status": "started"}), flush=True)
        record = run_sweep_case(case, config_paths[case.case_id])
        records.append(record)
        json_path, csv_path = write_consolidated_outputs(
            sweep_dir, args.base_config, records
        )
        print(
            json.dumps({"case_id": case.case_id, "status": record["status"]}),
            flush=True,
        )

    status = (
        "completed"
        if all(record["status"] == "completed" for record in records)
        else "failed"
    )
    print(
        json.dumps(
            {
                "status": status,
                "summary_json": str(json_path),
                "summary_csv": str(csv_path),
            },
            sort_keys=True,
        )
    )
    if status != "completed":
        raise SystemExit(1)


if __name__ == "__main__":
    main()
