#!/usr/bin/env python3
"""Verify and analyze the completed frozen temporal-ablation matrix."""

from __future__ import annotations

import argparse
import json
import math
import statistics
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any, Iterable

from scripts.final_matrix_metrics import (
    METHOD_RUN_METRICS,
    ROUND_METRICS,
    RUN_METRICS,
    extract_run_metrics,
    read_json_object,
)
from scripts.final_matrix_outputs import write_analysis_outputs
from scripts.final_matrix_provenance import (
    CHECKPOINT_SCHEMA_VERSION,
    capture_source_provenance,
    parse_checkpoint_source_provenance,
    verify_checkpoint_source_tree,
)
from scripts.final_matrix_spec import (
    DEFAULT_MANIFEST,
    MatrixSpec,
    REPO_ROOT,
    build_matrix_cases,
    load_matrix_spec,
)

T_CRITICAL_95_DF2 = 4.302652729911275


@dataclass(frozen=True)
class AcrossSeedStats:
    n: int
    mean: float
    sample_sd: float
    ci95_low: float
    ci95_high: float


def across_seed_stats(values: Iterable[float]) -> AcrossSeedStats:
    """Return sample spread and a two-sided Student-t 95% CI for three seeds."""
    data = [float(value) for value in values]
    if len(data) != 3:
        raise ValueError(
            "the frozen analysis requires exactly three values per estimate"
        )
    if not all(math.isfinite(value) for value in data):
        raise ValueError("across-seed values must be finite")
    mean = statistics.fmean(data)
    sample_sd = statistics.stdev(data)
    margin = T_CRITICAL_95_DF2 * sample_sd / math.sqrt(3)
    return AcrossSeedStats(3, mean, sample_sd, mean - margin, mean + margin)


def _statistics(
    spec: MatrixSpec,
    rows: list[dict[str, Any]],
    metrics: tuple[str, ...],
    *,
    by_round: bool,
) -> list[dict[str, Any]]:
    results = []
    rounds: list[int | None] = (
        sorted({int(row["round"]) for row in rows}) if by_round else [None]
    )
    for condition in spec.conditions:
        for round_number in rounds:
            selected = [
                row
                for row in rows
                if row["condition_id"] == condition.condition_id
                and (round_number is None or row["round"] == round_number)
            ]
            if {row["seed"] for row in selected} != set(spec.seeds):
                suffix = "" if round_number is None else f" round {round_number}"
                raise ValueError(
                    f"{condition.condition_id}{suffix} lacks a frozen seed"
                )
            activity = {row["attack_active"] for row in selected} if by_round else set()
            if by_round and len(activity) != 1:
                raise ValueError(
                    f"round {round_number} attack schedule differs across seeds"
                )
            for metric in metrics:
                result = {
                    "condition_id": condition.condition_id,
                    "condition_label": condition.label,
                    "aggregation_method": condition.aggregation_method,
                    "aggregation_variant": condition.aggregation_variant,
                    "metric": metric,
                    **asdict(across_seed_stats(row[metric] for row in selected)),
                }
                if by_round:
                    result.update(
                        round=round_number,
                        attack_active=next(iter(activity)),
                    )
                results.append(result)
    return results


def _method_statistics(
    spec: MatrixSpec, rows: list[dict[str, Any]]
) -> list[dict[str, Any]]:
    results = []
    for condition in spec.conditions:
        selected = [
            row for row in rows if row["condition_id"] == condition.condition_id
        ]
        if {row["seed"] for row in selected} != set(spec.seeds):
            raise ValueError(f"{condition.condition_id} lacks a frozen seed")
        for metric in METHOD_RUN_METRICS[condition.aggregation_method]:
            values = [row.get(metric) for row in selected]
            if any(value is None for value in values):
                raise ValueError(
                    f"{condition.condition_id} lacks applicable cost metric {metric}"
                )
            results.append(
                {
                    "condition_id": condition.condition_id,
                    "condition_label": condition.label,
                    "aggregation_method": condition.aggregation_method,
                    "aggregation_variant": condition.aggregation_variant,
                    "metric": metric,
                    **asdict(across_seed_stats(float(value) for value in values)),
                }
            )
    return results


def analyze_matrix(
    spec: MatrixSpec, matrix_dir: Path
) -> tuple[
    list[dict[str, Any]],
    list[dict[str, Any]],
    list[dict[str, Any]],
    list[dict[str, Any]],
    dict[str, Any],
]:
    checkpoint = read_json_object(matrix_dir / "checkpoint.json")
    records = checkpoint.get("runs")
    if (
        checkpoint.get("schema_version") != CHECKPOINT_SCHEMA_VERSION
        or checkpoint.get("matrix_id") != spec.matrix_id
        or not isinstance(records, list)
    ):
        raise ValueError("checkpoint does not match the frozen matrix")
    checkpoint_provenance = parse_checkpoint_source_provenance(
        checkpoint.get("source_provenance"), spec.experiment_source_paths
    )
    verify_checkpoint_source_tree(checkpoint_provenance, REPO_ROOT)
    current_provenance = capture_source_provenance(
        REPO_ROOT, spec.experiment_source_paths
    )
    if current_provenance.tree_sha256 != checkpoint_provenance.tree_sha256:
        raise ValueError(
            "current experiment source does not match checkpoint provenance"
        )
    failed = []
    for record in records:
        if not isinstance(record, dict):
            failed.append("<invalid checkpoint record>")
        elif record.get("status") != "completed":
            failed.append(str(record.get("case_id")))
    if checkpoint.get("status") != "completed" or failed:
        raise ValueError(
            "analysis requires the complete matrix; failed or unfinished cases: "
            + ", ".join(failed or ["checkpoint is not terminal"])
        )

    cases = build_matrix_cases(spec, matrix_dir)
    cases_by_id = {case.case_id: case for case in cases}
    records_by_id = {str(record.get("case_id")): record for record in records}
    if set(records_by_id) != set(cases_by_id) or len(records_by_id) != len(records):
        raise ValueError("checkpoint cases do not exactly match the frozen matrix")

    run_rows, round_rows, provenance_rows = [], [], []
    for case in cases:
        record = records_by_id[case.case_id]
        expected_metadata = (
            case.seed,
            case.condition_id,
            case.aggregation_method,
            case.aggregation_variant,
        )
        actual_metadata = (
            record.get("seed"),
            record.get("condition_id"),
            record.get("aggregation_method"),
            record.get("aggregation_variant"),
        )
        if actual_metadata != expected_metadata:
            raise ValueError(f"checkpoint metadata drifted for {case.case_id}")
        run_dir_value = record.get("run_dir")
        if not isinstance(run_dir_value, str):
            raise ValueError(f"{case.case_id} has no run directory")
        run_dir = Path(run_dir_value).resolve()
        if run_dir.parent != Path(case.config.run.output_dir).resolve():
            raise ValueError(f"{case.case_id} run directory is outside the matrix root")
        run_row, case_rounds, provenance = extract_run_metrics(
            case, run_dir, spec.event_schema
        )
        run_rows.append(run_row)
        round_rows.extend(case_rounds)
        provenance_rows.append(provenance)

    commits = {row["git_commit"] for row in provenance_rows}
    if len(commits) != 1 or None in commits:
        raise ValueError("all final runs must record the same Git commit")
    recorded_commit = next(iter(commits))
    if recorded_commit != checkpoint_provenance.git_commit:
        raise ValueError(
            "final-run Git commit does not match checkpoint source provenance"
        )
    dirty_values = {row["git_dirty"] for row in provenance_rows}
    if any(type(value) is not bool for value in dirty_values):
        raise ValueError("all final runs must record a boolean worktree-dirty state")
    git_dirty = True in dirty_values
    for seed in spec.seeds:
        paired = [
            row for row in provenance_rows if cases_by_id[row["case_id"]].seed == seed
        ]
        if len({row["partition_manifest_hash"] for row in paired}) != 1:
            raise ValueError(f"seed {seed} variants do not share a partition manifest")
        if len({row["malicious_client_ids"] for row in paired}) != 1:
            raise ValueError(f"seed {seed} variants do not share malicious-client IDs")

    warning = None
    if git_dirty:
        warning = (
            "At least one run recorded global git_dirty=true because the workspace contained "
            "changes outside the declared experiment-source scope. The runner proved that "
            "the scoped source was clean and unchanged around every case."
        )
    provenance = {
        "git_commit": recorded_commit,
        "git_dirty": git_dirty,
        "experiment_source_clean": True,
        "experiment_source_tree_sha256": checkpoint_provenance.tree_sha256,
        "experiment_source_paths": checkpoint_provenance.paths,
        "workspace_dirty_at_start": checkpoint_provenance.workspace_dirty_at_start,
        "reproducibility_warning": warning,
        "successful_run_count": len(run_rows),
        "failed_run_count": 0,
        "event_schema": str(spec.event_schema),
    }
    condition_rows = _statistics(spec, run_rows, RUN_METRICS, by_round=False)
    condition_rows.extend(_method_statistics(spec, run_rows))
    round_statistics = _statistics(spec, round_rows, ROUND_METRICS, by_round=True)
    return run_rows, round_rows, condition_rows, round_statistics, provenance


def _parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("matrix_dir", type=Path)
    parser.add_argument("--manifest", type=Path, default=DEFAULT_MANIFEST)
    parser.add_argument("--output-dir", type=Path, default=None)
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> None:
    args = _parse_args(argv)
    matrix_dir = args.matrix_dir.resolve()
    output_dir = (
        matrix_dir / "analysis"
        if args.output_dir is None
        else args.output_dir.resolve()
    )
    spec = load_matrix_spec(args.manifest)
    run_rows, _, condition_rows, round_rows, provenance = analyze_matrix(
        spec, matrix_dir
    )
    write_analysis_outputs(
        output_dir, spec, run_rows, condition_rows, round_rows, provenance
    )
    print(
        json.dumps(
            {
                "status": "completed",
                "verified_runs": len(run_rows),
                "output_dir": str(output_dir),
            },
            sort_keys=True,
        )
    )


if __name__ == "__main__":
    main()
