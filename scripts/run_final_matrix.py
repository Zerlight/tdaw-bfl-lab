#!/usr/bin/env python3
"""Run the frozen three-seed temporal ablation and checkpoint every outcome."""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

from tdaw_fl.artifacts import verify_run_artifacts

from scripts.final_matrix_provenance import (
    CHECKPOINT_SCHEMA_VERSION,
    SourceProvenance,
    SourceProvenanceError,
    capture_source_provenance,
    parse_checkpoint_source_provenance,
    require_source_unchanged,
    verify_checkpoint_source_tree,
)
from scripts.final_matrix_spec import (
    DEFAULT_MANIFEST,
    MatrixCase,
    MatrixSpec,
    REPO_ROOT,
    build_matrix_cases,
    load_matrix_spec,
    materialize_configs,
)

CHECKPOINT_FIELDS = (
    "case_id",
    "condition_id",
    "condition_label",
    "aggregation_method",
    "aggregation_variant",
    "seed",
    "status",
    "returncode",
    "config_path",
    "run_dir",
    "run_id",
    "error_type",
    "error_message",
    "stdout_log",
    "stderr_log",
)


def _read_json_object(path: Path) -> dict[str, Any]:
    value = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(value, dict):
        raise ValueError(f"{path} must contain a JSON object")
    return value


def _parse_run_result(stdout: str) -> tuple[str, Path]:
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


def _validated_run_dir(case: MatrixCase, reported: Path) -> Path:
    run_dir = reported.resolve()
    if (
        run_dir.parent != Path(case.config.run.output_dir).resolve()
        or not run_dir.is_dir()
    ):
        raise ValueError(
            f"reported run directory is outside the case output root: {run_dir}"
        )
    return run_dir


def _write_logs(
    case: MatrixCase,
    matrix_dir: Path,
    run_dir: Path | None,
    stdout: str,
    stderr: str,
) -> tuple[Path, Path]:
    log_dir = run_dir if run_dir is not None else matrix_dir / "logs"
    log_dir.mkdir(parents=True, exist_ok=True)
    prefix = "" if run_dir is not None else f"{case.case_id}."
    stdout_path = log_dir / f"{prefix}stdout.log"
    stderr_path = log_dir / f"{prefix}stderr.log"
    stdout_path.write_text(stdout, encoding="utf-8")
    stderr_path.write_text(stderr, encoding="utf-8")
    return stdout_path, stderr_path


def run_case(
    case: MatrixCase,
    config_path: Path,
    spec: MatrixSpec,
    matrix_dir: Path,
) -> dict[str, Any]:
    process = subprocess.run(
        [
            sys.executable,
            "-m",
            "tdaw_fl.local_sim",
            "--config",
            str(config_path),
            "--event-schema",
            str(spec.event_schema),
        ],
        text=True,
        capture_output=True,
        check=False,
    )
    run_dir: Path | None = None
    run_status: str | None = None
    error: Exception | None = None
    try:
        run_status, reported = _parse_run_result(process.stdout)
        run_dir = _validated_run_dir(case, reported)
    except (OSError, ValueError) as result_error:
        error = result_error
    stdout_path, stderr_path = _write_logs(
        case, matrix_dir, run_dir, process.stdout, process.stderr
    )

    if process.returncode == 0 and error is None:
        try:
            if run_status != "completed" or run_dir is None:
                raise ValueError("successful child did not report completed status")
            verify_run_artifacts(run_dir, spec.event_schema)
        except (OSError, ValueError) as verification_error:
            error = verification_error
    elif error is None:
        error = RuntimeError(f"local runner exited with status {process.returncode}")

    record = {
        "case_id": case.case_id,
        "condition_id": case.condition_id,
        "condition_label": case.condition_label,
        "aggregation_method": case.aggregation_method,
        "aggregation_variant": case.aggregation_variant,
        "seed": case.seed,
        "returncode": process.returncode,
        "config_path": str(config_path),
        "run_dir": None if run_dir is None else str(run_dir),
        "stdout_log": str(stdout_path),
        "stderr_log": str(stderr_path),
    }
    if error is not None or process.returncode != 0:
        return {
            **record,
            "status": "failed",
            "run_id": None,
            "error_type": type(error).__name__ if error is not None else "RuntimeError",
            "error_message": str(error),
        }
    summary = _read_json_object(run_dir / "summary.json")
    return {
        **record,
        "status": "completed",
        "run_id": summary.get("run_id"),
        "error_type": None,
        "error_message": None,
    }


def _matrix_status(records: list[dict[str, Any]], expected_count: int) -> str:
    if len(records) > expected_count:
        raise ValueError("checkpoint contains more records than the matrix")
    statuses = {record.get("status") for record in records}
    if not statuses <= {"completed", "failed"}:
        raise ValueError("checkpoint contains an unsupported run status")
    if len(records) < expected_count:
        return "running"
    return "failed" if "failed" in statuses else "completed"


def write_checkpoint(
    spec: MatrixSpec,
    matrix_dir: Path,
    records: list[dict[str, Any]],
    source_provenance: SourceProvenance,
) -> Path:
    expected_count = len(spec.seeds) * len(spec.conditions)
    case_ids = [record.get("case_id") for record in records]
    if len(case_ids) != len(set(case_ids)):
        raise ValueError("checkpoint case IDs must be unique")
    normalized = [
        {field: record.get(field) for field in CHECKPOINT_FIELDS} for record in records
    ]
    payload = {
        "schema_version": CHECKPOINT_SCHEMA_VERSION,
        "matrix_id": spec.matrix_id,
        "status": _matrix_status(normalized, expected_count),
        "manifest": str(spec.manifest_path),
        "source_provenance": source_provenance.to_dict(),
        "expected_run_count": expected_count,
        "runs": normalized,
    }
    checkpoint_path = matrix_dir / "checkpoint.json"
    temporary_path: Path | None = None
    try:
        with tempfile.NamedTemporaryFile(
            "w",
            encoding="utf-8",
            dir=matrix_dir,
            prefix=".checkpoint.",
            suffix=".tmp",
            delete=False,
        ) as handle:
            temporary_path = Path(handle.name)
            json.dump(payload, handle, allow_nan=False, indent=2, sort_keys=True)
            handle.write("\n")
            handle.flush()
            os.fsync(handle.fileno())
        temporary_path.replace(checkpoint_path)
    finally:
        if temporary_path is not None:
            temporary_path.unlink(missing_ok=True)
    return checkpoint_path


def default_matrix_dir(now: datetime | None = None) -> Path:
    instant = datetime.now(UTC) if now is None else now.astimezone(UTC)
    timestamp = instant.strftime("%Y%m%dT%H%M%SZ")
    return Path(".data/final-matrices") / f"final-temporal-{timestamp}"


def _load_resume_records(
    spec: MatrixSpec, matrix_dir: Path
) -> tuple[list[dict[str, Any]], SourceProvenance]:
    checkpoint = _read_json_object(matrix_dir / "checkpoint.json")
    if (
        checkpoint.get("schema_version") != CHECKPOINT_SCHEMA_VERSION
        or checkpoint.get("matrix_id") != spec.matrix_id
    ):
        raise ValueError("checkpoint does not belong to the selected matrix")
    records = checkpoint.get("runs")
    if not isinstance(records, list) or not all(
        isinstance(record, dict) for record in records
    ):
        raise ValueError("checkpoint runs must be a list of objects")
    provenance = parse_checkpoint_source_provenance(
        checkpoint.get("source_provenance"), spec.experiment_source_paths
    )
    verify_checkpoint_source_tree(provenance, REPO_ROOT)
    return records, provenance


def _parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", type=Path, default=DEFAULT_MANIFEST)
    parser.add_argument("--matrix-dir", type=Path, default=None)
    parser.add_argument(
        "--resume",
        action="store_true",
        help="Continue missing cases; recorded failures remain visible",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> None:
    args = _parse_args(argv)
    spec = load_matrix_spec(args.manifest)
    source_provenance = capture_source_provenance(
        REPO_ROOT, spec.experiment_source_paths
    )
    matrix_dir = (
        default_matrix_dir() if args.matrix_dir is None else args.matrix_dir.resolve()
    )
    if args.resume:
        if args.matrix_dir is None:
            raise ValueError("--resume requires --matrix-dir")
        records, checkpoint_provenance = _load_resume_records(spec, matrix_dir)
        if (
            checkpoint_provenance.git_commit != source_provenance.git_commit
            or checkpoint_provenance.tree_sha256 != source_provenance.tree_sha256
        ):
            raise SourceProvenanceError(
                "cannot resume: current experiment source differs from checkpoint provenance"
            )
        source_provenance = checkpoint_provenance
    else:
        try:
            matrix_dir.mkdir(parents=True, exist_ok=False)
        except FileExistsError as error:
            raise FileExistsError(
                f"matrix directory already exists: {matrix_dir}"
            ) from error
        records = []

    cases = build_matrix_cases(spec, matrix_dir)
    config_paths = materialize_configs(cases, matrix_dir)
    checkpoint_path = write_checkpoint(spec, matrix_dir, records, source_provenance)
    recorded_ids = {str(record["case_id"]) for record in records}
    for case in cases:
        if case.case_id in recorded_ids:
            continue
        require_source_unchanged(
            source_provenance, REPO_ROOT, stage=f"before {case.case_id}"
        )
        print(json.dumps({"case_id": case.case_id, "status": "started"}), flush=True)
        record = run_case(case, config_paths[case.case_id], spec, matrix_dir)
        try:
            require_source_unchanged(
                source_provenance, REPO_ROOT, stage=f"after {case.case_id}"
            )
        except SourceProvenanceError as error:
            record = {
                **record,
                "status": "failed",
                "run_id": None,
                "error_type": type(error).__name__,
                "error_message": str(error),
            }
            records.append(record)
            write_checkpoint(spec, matrix_dir, records, source_provenance)
            raise
        records.append(record)
        checkpoint_path = write_checkpoint(spec, matrix_dir, records, source_provenance)
        print(
            json.dumps({"case_id": case.case_id, "status": record["status"]}),
            flush=True,
        )

    status = _matrix_status(records, len(cases))
    print(
        json.dumps(
            {"status": status, "checkpoint_json": str(checkpoint_path)}, sort_keys=True
        )
    )
    if status != "completed":
        raise SystemExit(1)


if __name__ == "__main__":
    main()
