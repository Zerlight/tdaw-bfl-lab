from __future__ import annotations

import csv
import importlib.util
import json
import sys
from dataclasses import replace
from datetime import UTC, datetime
from pathlib import Path
from types import ModuleType
from typing import Any

import pytest

from tdaw_fl.config import ExperimentConfig

REPO_ROOT = Path(__file__).resolve().parents[3]


def _load_run_configs() -> ModuleType:
    path = REPO_ROOT / "scripts" / "run_configs.py"
    spec = importlib.util.spec_from_file_location("tdaw_run_configs", path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"unable to load {path}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


run_configs = _load_run_configs()


def _base_config() -> ExperimentConfig:
    return ExperimentConfig.from_mapping(
        {
            "run": {"name": "paired", "seed": 17, "output_dir": ".data/runs"},
            "data": {"partition": "iid", "dirichlet_alpha": 1.0},
            "attack": {"kind": "sign_flip", "fraction": 0.2},
            "execution": {"mode": "local-research", "emit_stdout_events": False},
        }
    )


def _write_json(path: Path, value: dict[str, Any]) -> None:
    path.write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def _fabricate_run(
    case: Any,
    run_dir: Path,
    run_id: str,
    *,
    aggregation_variant: str | None,
) -> None:
    run_dir.mkdir()
    _write_json(run_dir / "resolved-config.json", case.config.to_dict())
    _write_json(
        run_dir / "partition-manifest.json",
        {"manifest_sha256": f"manifest-{case.partition}-{case.dirichlet_alpha}"},
    )
    summary = {
        "schema_version": "1.0.0",
        "run_id": run_id,
        "status": "completed",
        "name": case.config.run.name,
        "aggregation_method": case.config.aggregation.method,
        "malicious_client_ids": ["client-01"] if case.malicious_fraction else [],
        "final_accuracy": 0.8,
        "best_accuracy": 0.9,
        "final_loss": 0.4,
        "duration_ms": 25.0,
        "rounds": [
            {
                "round": 1,
                "detector": {
                    "available": True,
                    "tpr": 0.5,
                    "fpr": 0.1,
                    "malicious_weight_mass": 0.2,
                },
                "oracle_honest_mean_distance": 2.0,
                "timing_ms": {
                    "round_wall": 10.0,
                    "rust_scoring_weighting": 2.0,
                },
            },
            {
                "round": 2,
                "detector": {
                    "available": True,
                    "tpr": 1.0,
                    "fpr": 0.0,
                    "malicious_weight_mass": 0.1,
                },
                "oracle_honest_mean_distance": 1.0,
                "timing_ms": {
                    "round_wall": 14.0,
                    "rust_scoring_weighting": 4.0,
                },
            },
        ],
    }
    if aggregation_variant is not None:
        summary["aggregation_variant"] = aggregation_variant
    _write_json(run_dir / "summary.json", summary)


def test_build_sweep_cases_has_exact_paired_matrix(tmp_path: Path) -> None:
    base = _base_config()
    cases = run_configs.build_sweep_cases(base, tmp_path / "sweep")

    assert [case.case_id for case in cases] == [
        "iid-malicious-00",
        "iid-malicious-20",
        "iid-malicious-40",
        "dirichlet-alpha-1p0-malicious-00",
        "dirichlet-alpha-1p0-malicious-20",
        "dirichlet-alpha-1p0-malicious-40",
        "dirichlet-alpha-0p3-malicious-00",
        "dirichlet-alpha-0p3-malicious-20",
        "dirichlet-alpha-0p3-malicious-40",
    ]
    assert [(case.partition, case.dirichlet_alpha, case.malicious_fraction) for case in cases] == [
        ("iid", 1.0, 0.0),
        ("iid", 1.0, 0.2),
        ("iid", 1.0, 0.4),
        ("dirichlet", 1.0, 0.0),
        ("dirichlet", 1.0, 0.2),
        ("dirichlet", 1.0, 0.4),
        ("dirichlet", 0.3, 0.0),
        ("dirichlet", 0.3, 0.2),
        ("dirichlet", 0.3, 0.4),
    ]

    for case in cases:
        assert case.config.model == base.model
        assert case.config.training == base.training
        assert case.config.aggregation == base.aggregation
        assert case.config.execution == base.execution
        assert (
            replace(
                case.config.run,
                name=base.run.name,
                output_dir=base.run.output_dir,
            )
            == base.run
        )
        assert (
            replace(
                case.config.data,
                partition=base.data.partition,
                dirichlet_alpha=base.data.dirichlet_alpha,
            )
            == base.data
        )
        assert replace(case.config.attack, fraction=base.attack.fraction) == base.attack

    paths = run_configs.write_sweep_configs(cases, tmp_path / "sweep")
    assert set(paths) == {case.case_id for case in cases}
    for case in cases:
        assert ExperimentConfig.from_file(paths[case.case_id]) == case.config


def test_consolidated_json_and_csv_have_matching_rows(tmp_path: Path) -> None:
    sweep_dir = tmp_path / "sweep"
    cases = run_configs.build_sweep_cases(_base_config(), sweep_dir)
    config_paths = run_configs.write_sweep_configs(cases, sweep_dir)

    first_run_dir = tmp_path / "run-1"
    second_run_dir = tmp_path / "run-2"
    _fabricate_run(cases[0], first_run_dir, "run-1", aggregation_variant="fingerprint_only")
    _fabricate_run(cases[1], second_run_dir, "run-2", aggregation_variant=None)
    records = [
        run_configs.summarize_completed_run(
            cases[0], config_paths[cases[0].case_id], first_run_dir
        ),
        run_configs.summarize_completed_run(
            cases[1], config_paths[cases[1].case_id], second_run_dir
        ),
        run_configs.failed_run_record(
            cases[2],
            config_paths[cases[2].case_id],
            returncode=1,
            error_type="child_process_failed",
            error_message="synthetic failure",
            stdout="partial output",
            stderr="synthetic stderr",
        ),
    ]

    json_path, csv_path = run_configs.write_consolidated_outputs(
        sweep_dir, Path("configs/smoke.toml"), records
    )
    payload = json.loads(json_path.read_text(encoding="utf-8"))
    with csv_path.open(encoding="utf-8", newline="") as handle:
        csv_rows = list(csv.DictReader(handle))

    assert payload["schema_version"] == "1.0.0"
    assert payload["status"] == "running"
    assert len(payload["runs"]) == len(csv_rows) == 3
    assert payload["runs"][0]["mean_detector_tpr"] == 0.75
    assert payload["runs"][0]["aggregation_variant"] == "fingerprint_only"
    assert payload["runs"][1]["aggregation_variant"] == "full"
    assert payload["runs"][0]["mean_oracle_honest_mean_distance"] == 1.5
    assert payload["runs"][0]["mean_timing_ms_round_wall"] == 12.0
    assert payload["runs"][0]["mean_timing_ms_rust_scoring_weighting"] == 3.0
    assert payload["runs"][0]["partition_manifest_hash"] == "manifest-iid-1.0"
    assert payload["runs"][2]["error_message"] == "synthetic failure"

    for json_row, csv_row in zip(payload["runs"], csv_rows, strict=True):
        assert set(json_row) == set(csv_row)
        for key, value in json_row.items():
            assert csv_row[key] == ("" if value is None else str(value))


def test_parse_run_dir_uses_final_machine_readable_result() -> None:
    stdout = "\n".join(
        [
            json.dumps({"event_type": "run_completed", "payload": {}}),
            json.dumps({"run_dir": ".data/runs/example", "status": "completed"}),
        ]
    )
    assert run_configs.parse_run_dir(stdout) == Path(".data/runs/example")


def test_parse_run_result_preserves_failed_run_directory() -> None:
    stdout = json.dumps({"run_dir": ".data/runs/failed-example", "status": "failed"})

    assert run_configs.parse_run_result(stdout) == (
        "failed",
        Path(".data/runs/failed-example"),
    )
    with pytest.raises(ValueError, match="status='failed'"):
        run_configs.parse_run_dir(stdout)


def test_partial_consolidated_output_reports_running(tmp_path: Path) -> None:
    sweep_dir = tmp_path / "sweep"
    cases = run_configs.build_sweep_cases(_base_config(), sweep_dir)
    config_paths = run_configs.write_sweep_configs(cases, sweep_dir)
    run_dir = tmp_path / "run-1"
    _fabricate_run(cases[0], run_dir, "run-1", aggregation_variant="full")
    record = run_configs.summarize_completed_run(cases[0], config_paths[cases[0].case_id], run_dir)

    json_path, _ = run_configs.write_consolidated_outputs(
        sweep_dir, Path("configs/smoke.toml"), [record]
    )

    payload = json.loads(json_path.read_text(encoding="utf-8"))
    assert payload["status"] == "running"
    assert [run["case_id"] for run in payload["runs"]] == [cases[0].case_id]


def test_sweep_status_becomes_terminal_only_after_all_cases() -> None:
    completed = [{"status": "completed"} for _ in range(run_configs.EXPECTED_CASE_COUNT)]
    failed = [*completed[:-1], {"status": "failed"}]

    assert run_configs._sweep_status(failed[:-1]) == "running"
    assert run_configs._sweep_status(failed) == "failed"
    assert run_configs._sweep_status(completed) == "completed"


def test_process_logs_are_persisted_with_run_artifacts(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    run_dir.mkdir()

    run_configs.write_process_logs(run_dir, "stdout contents\n", "stderr contents\n")

    assert (run_dir / "stdout.log").read_text(encoding="utf-8") == "stdout contents\n"
    assert (run_dir / "stderr.log").read_text(encoding="utf-8") == "stderr contents\n"


def test_main_refuses_existing_explicit_sweep_directory(tmp_path: Path) -> None:
    sweep_dir = tmp_path / "existing-sweep"
    sweep_dir.mkdir()

    with pytest.raises(FileExistsError, match="sweep directory already exists"):
        run_configs.main(["configs/smoke.toml", "--sweep-dir", str(sweep_dir)])


def test_default_sweep_dir_uses_utc_timestamp() -> None:
    instant = datetime(2026, 7, 17, 12, 34, 56, tzinfo=UTC)
    assert run_configs.default_sweep_dir(instant) == Path(
        ".data/sweeps/p1-coverage-20260717T123456Z"
    )
    assert run_configs._parse_args(["configs/smoke.toml"]).sweep_dir is None
