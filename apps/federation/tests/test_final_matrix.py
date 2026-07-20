from __future__ import annotations

import importlib
import json
import math
import subprocess
import sys
import xml.etree.ElementTree as ET
from pathlib import Path
from types import ModuleType
from typing import Any

import pytest

REPO_ROOT = Path(__file__).resolve().parents[3]
MANIFEST = REPO_ROOT / "configs" / "final-temporal-matrix.json"


def _load_script_modules() -> tuple[
    ModuleType, ModuleType, ModuleType, ModuleType, ModuleType, ModuleType
]:
    sys.path.insert(0, str(REPO_ROOT))
    try:
        spec = importlib.import_module("scripts.final_matrix_spec")
        runner = importlib.import_module("scripts.run_final_matrix")
        analyzer = importlib.import_module("scripts.analyze_final_matrix")
        metrics = importlib.import_module("scripts.final_matrix_metrics")
        outputs = importlib.import_module("scripts.final_matrix_outputs")
        provenance = importlib.import_module("scripts.final_matrix_provenance")
    finally:
        sys.path.pop(0)
    return spec, runner, analyzer, metrics, outputs, provenance


(
    final_matrix_spec,
    run_final_matrix,
    analyze_final_matrix,
    final_matrix_metrics,
    final_matrix_outputs,
    final_matrix_provenance,
) = _load_script_modules()


def _checkpoint_record(case: Any, *, status: str = "completed") -> dict[str, Any]:
    return {
        "case_id": case.case_id,
        "condition_id": case.condition_id,
        "condition_label": case.condition_label,
        "aggregation_method": case.aggregation_method,
        "aggregation_variant": case.aggregation_variant,
        "seed": case.seed,
        "status": status,
        "returncode": 0 if status == "completed" else 1,
        "config_path": f"configs/{case.case_id}.json",
        "run_dir": f"runs/{case.case_id}" if status == "completed" else None,
        "run_id": case.case_id if status == "completed" else None,
        "error_type": None if status == "completed" else "RuntimeError",
        "error_message": None if status == "completed" else "synthetic failure",
        "stdout_log": f"logs/{case.case_id}.stdout.log",
        "stderr_log": f"logs/{case.case_id}.stderr.log",
    }


def _source_provenance(spec: Any, *, commit: str = "a" * 40) -> Any:
    return final_matrix_provenance.SourceProvenance(
        git_commit=commit,
        paths=spec.experiment_source_paths,
        tree_sha256="b" * 64,
        workspace_dirty_at_start=True,
    )


def test_frozen_manifest_builds_exact_matched_twelve_run_matrix(tmp_path: Path) -> None:
    spec = final_matrix_spec.load_matrix_spec(MANIFEST)
    cases = final_matrix_spec.build_matrix_cases(spec, tmp_path / "matrix")

    assert spec.seeds == (20260721, 20260722, 20260723)
    assert [condition.aggregation_variant for condition in spec.conditions] == [
        None,
        "fingerprint_only",
        "temporal_ema",
        "full",
    ]
    assert [condition.aggregation_method for condition in spec.conditions] == [
        "fedavg",
        "tdaw",
        "tdaw",
        "tdaw",
    ]
    assert len(cases) == 12
    assert [case.seed for case in cases[:4]] == [20260721] * 4
    assert {case.config.run.output_dir for case in cases} == {
        str((tmp_path / "matrix" / "runs").resolve())
    }
    assert all(case.config.attack.period == 4 for case in cases)
    assert all(case.config.attack.active_rounds == 2 for case in cases)
    assert all(
        case.config.aggregation.tdaw["scoring"]["temporal_weight"] == 0
        for case in cases
        if case.aggregation_method == "tdaw"
    )


def test_manifest_rejects_condition_drift_outside_aggregation_factors(
    tmp_path: Path,
) -> None:
    raw = json.loads(MANIFEST.read_text(encoding="utf-8"))
    source = REPO_ROOT / "configs" / "final-temporal-ema.toml"
    changed = tmp_path / "drifted-ema.toml"
    changed.write_text(
        source.read_text(encoding="utf-8").replace("batch_size = 64", "batch_size = 32"),
        encoding="utf-8",
    )
    ema = next(condition for condition in raw["conditions"] if condition["id"] == "temporal-ema")
    ema["config"] = str(changed)
    manifest = tmp_path / "matrix.json"
    manifest.write_text(json.dumps(raw), encoding="utf-8")

    with pytest.raises(ValueError, match="differs outside the declared aggregation factors"):
        final_matrix_spec.load_matrix_spec(manifest)


def test_manifest_rejects_tdaw_drift_outside_temporal_factors(tmp_path: Path) -> None:
    raw = json.loads(MANIFEST.read_text(encoding="utf-8"))
    source = REPO_ROOT / "configs" / "final-temporal-ema.toml"
    changed = tmp_path / "drifted-ema.toml"
    changed.write_text(
        source.read_text(encoding="utf-8").replace("trust_weight = 2.0", "trust_weight = 2.5"),
        encoding="utf-8",
    )
    ema = next(condition for condition in raw["conditions"] if condition["id"] == "temporal-ema")
    ema["config"] = str(changed)
    manifest = tmp_path / "matrix.json"
    manifest.write_text(json.dumps(raw), encoding="utf-8")

    with pytest.raises(ValueError, match="differs outside the declared temporal factors"):
        final_matrix_spec.load_matrix_spec(manifest)


def test_manifest_rejects_frozen_workload_claim_drift(tmp_path: Path) -> None:
    raw = json.loads(MANIFEST.read_text(encoding="utf-8"))
    raw["frozen_scope"]["config"]["attack"]["fraction"] = 0.4
    manifest = tmp_path / "matrix.json"
    manifest.write_text(json.dumps(raw), encoding="utf-8")

    with pytest.raises(ValueError, match=r"frozen_scope\.config\.attack\.fraction drifted"):
        final_matrix_spec.load_matrix_spec(manifest)


def test_manifest_rejects_missing_experiment_source_path(tmp_path: Path) -> None:
    raw = json.loads(MANIFEST.read_text(encoding="utf-8"))
    raw["experiment_source"]["paths"].append("zz-missing-matrix-source")
    manifest = tmp_path / "matrix.json"
    manifest.write_text(json.dumps(raw), encoding="utf-8")

    with pytest.raises(FileNotFoundError, match="zz-missing-matrix-source"):
        final_matrix_spec.load_matrix_spec(manifest)


def test_experiment_source_scope_allows_unrelated_dirt_and_rejects_scoped_drift(
    tmp_path: Path,
) -> None:
    repo = tmp_path / "repo"
    repo.mkdir()

    def git(*args: str) -> None:
        subprocess.run(
            ["git", "-C", str(repo), *args],
            check=True,
            capture_output=True,
        )

    git("init")
    source = repo / "source.py"
    source.write_text("VALUE = 1\n", encoding="utf-8")
    git("add", "source.py")
    git(
        "-c",
        "user.name=Matrix Test",
        "-c",
        "user.email=matrix@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-m",
        "test source",
    )
    (repo / "unrelated.txt").write_text("outside scope\n", encoding="utf-8")

    provenance = final_matrix_provenance.capture_source_provenance(repo, ("source.py",))

    assert provenance.workspace_dirty_at_start is True
    final_matrix_provenance.verify_checkpoint_source_tree(provenance, repo)

    forged = final_matrix_provenance.SourceProvenance(
        git_commit=provenance.git_commit,
        paths=provenance.paths,
        tree_sha256="c" * 64,
        workspace_dirty_at_start=True,
    )
    with pytest.raises(ValueError, match="does not match its Git commit"):
        final_matrix_provenance.verify_checkpoint_source_tree(forged, repo)

    source.write_text("VALUE = 2\n", encoding="utf-8")
    with pytest.raises(
        final_matrix_provenance.SourceProvenanceError,
        match="experiment-source scope is dirty",
    ):
        final_matrix_provenance.require_source_unchanged(
            provenance, repo, stage="after synthetic case"
        )


def test_checkpoint_preserves_failed_cell_and_becomes_terminal(tmp_path: Path) -> None:
    spec = final_matrix_spec.load_matrix_spec(MANIFEST)
    cases = final_matrix_spec.build_matrix_cases(spec, tmp_path)
    records = [_checkpoint_record(case) for case in cases]
    records[-1] = _checkpoint_record(cases[-1], status="failed")

    json_path = run_final_matrix.write_checkpoint(spec, tmp_path, records, _source_provenance(spec))
    checkpoint = json.loads(json_path.read_text(encoding="utf-8"))

    assert checkpoint["status"] == "failed"
    assert checkpoint["runs"][-1]["error_message"] == "synthetic failure"
    assert not list(tmp_path.glob(".*.tmp"))


def test_three_seed_statistics_use_sample_sd_and_student_t_interval() -> None:
    result = analyze_final_matrix.across_seed_stats([1.0, 2.0, 3.0])
    expected_margin = analyze_final_matrix.T_CRITICAL_95_DF2 / math.sqrt(3)

    assert result.n == 3
    assert result.mean == 2.0
    assert result.sample_sd == 1.0
    assert result.ci95_low == pytest.approx(2.0 - expected_margin)
    assert result.ci95_high == pytest.approx(2.0 + expected_margin)


def test_extract_run_metrics_uses_summaries_and_client_events(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    spec = final_matrix_spec.load_matrix_spec(MANIFEST)
    case = final_matrix_spec.build_matrix_cases(spec, tmp_path)[1]
    run_dir = tmp_path / "synthetic-run"
    run_dir.mkdir()
    resolved = case.config.to_dict()
    rounds = []
    events = []
    for round_number in range(1, 21):
        attack_active = round_number >= 3 and (round_number - 3) % 4 < 2
        rounds.append(
            {
                "round": round_number,
                "test_accuracy": 0.5 + round_number / 100,
                "detector": {
                    "available": True,
                    "malicious_weight_mass": 0.1 if attack_active else 0.0,
                    "fpr": 0.05,
                },
                "oracle_honest_mean_distance": 0.2,
                "timing_ms": {
                    "aggregation_wall": 1.5,
                    "model_training": 12.0,
                    "server_validation": 2.5,
                    "round_wall": 18.0,
                    "bridge_total_wall": 1.2,
                    "rust_fingerprinting": 0.1,
                    "rust_scoring_weighting": 0.2,
                    "rust_aggregation": 0.3,
                },
            }
        )
        for client_id in ("client-00", "client-01"):
            events.append(
                {
                    "event_type": "client_decision",
                    "round": round_number,
                    "payload": {
                        "client_id": client_id,
                        "is_configured_malicious_client": True,
                        "is_malicious_ground_truth": attack_active,
                        "trust": 0.4 if attack_active else 0.6,
                        "weight": 0.05,
                        "weight_is_defined": True,
                    },
                }
            )
    summary = {
        "status": "completed",
        "run_id": "synthetic-run",
        "aggregation_method": case.aggregation_method,
        "aggregation_variant": case.aggregation_variant,
        "final_accuracy": 0.7,
        "best_accuracy": 0.75,
        "malicious_client_ids": ["client-00", "client-01"],
        "rounds": rounds,
    }
    artifacts = {
        "resolved-config.json": resolved,
        "summary.json": summary,
        "environment.json": {"git_commit": "a" * 40, "git_dirty": False},
        "partition-manifest.json": {"manifest_sha256": "manifest"},
        "malicious-clients.json": {
            "client_ids": ["client-00", "client-01"],
        },
    }
    for name, value in artifacts.items():
        (run_dir / name).write_text(json.dumps(value), encoding="utf-8")
    (run_dir / "events.jsonl").write_text(
        "".join(json.dumps(event) + "\n" for event in events),
        encoding="utf-8",
    )
    monkeypatch.setattr(final_matrix_metrics, "verify_run_artifacts", lambda *_: None)

    run_row, round_rows, provenance = final_matrix_metrics.extract_run_metrics(
        case, run_dir, spec.event_schema
    )

    assert run_row["mean_active_malicious_weight_mass"] == pytest.approx(0.1)
    assert run_row["mean_active_attacker_trust"] == pytest.approx(0.4)
    assert run_row["mean_inactive_attacker_trust"] == pytest.approx(0.6)
    assert run_row["mean_model_training_ms"] == pytest.approx(12.0)
    assert run_row["mean_server_validation_ms"] == pytest.approx(2.5)
    assert run_row["mean_round_wall_ms"] == pytest.approx(18.0)
    assert run_row["mean_bridge_total_wall_ms"] == pytest.approx(1.2)
    assert run_row["mean_rust_algorithm_phase_sum_ms"] == pytest.approx(0.6)
    assert run_row["mean_baseline_total_wall_ms"] is None
    assert sum(row["attack_active"] for row in round_rows) == 10
    assert provenance["malicious_client_ids"] == ("client-00", "client-01")

    events[0]["payload"]["client_id"] = "client-09"
    (run_dir / "events.jsonl").write_text(
        "".join(json.dumps(event) + "\n" for event in events),
        encoding="utf-8",
    )
    with pytest.raises(ValueError, match="marks unexpected attacker"):
        final_matrix_metrics.extract_run_metrics(case, run_dir, spec.event_schema)
    events[0]["payload"]["client_id"] = "client-00"
    (run_dir / "events.jsonl").write_text(
        "".join(json.dumps(event) + "\n" for event in events),
        encoding="utf-8",
    )

    summary["rounds"][2]["detector"]["malicious_weight_mass"] = 0.2
    (run_dir / "summary.json").write_text(json.dumps(summary), encoding="utf-8")
    with pytest.raises(ValueError, match="summed attacker decision weights"):
        final_matrix_metrics.extract_run_metrics(case, run_dir, spec.event_schema)
    summary["rounds"][2]["detector"]["malicious_weight_mass"] = 0.1
    (run_dir / "summary.json").write_text(json.dumps(summary), encoding="utf-8")

    resolved["training"]["batch_size"] = 32
    (run_dir / "resolved-config.json").write_text(json.dumps(resolved), encoding="utf-8")
    with pytest.raises(ValueError, match=r"training\.batch_size drifted"):
        final_matrix_metrics.extract_run_metrics(case, run_dir, spec.event_schema)


def test_fedavg_cost_row_uses_baseline_timing_without_tdaw_placeholders(
    tmp_path: Path,
) -> None:
    spec = final_matrix_spec.load_matrix_spec(MANIFEST)
    case = final_matrix_spec.build_matrix_cases(spec, tmp_path)[0]

    row = final_matrix_metrics.round_row(
        case,
        {
            "round": 3,
            "test_accuracy": 0.5,
            "detector": {
                "available": True,
                "malicious_weight_mass": 0.2,
                "fpr": 0.0,
            },
            "oracle_honest_mean_distance": 0.3,
            "timing_ms": {
                "aggregation_wall": 0.8,
                "model_training": 10.0,
                "server_validation": 2.0,
                "round_wall": 15.0,
                "baseline_total_wall": 0.7,
            },
        },
        {
            "attack_active": True,
            "attacker_trust": 1.0,
            "attacker_weight_mass": 0.2,
        },
    )

    assert row["baseline_total_wall_ms"] == pytest.approx(0.7)
    assert row["bridge_total_wall_ms"] is None
    assert row["rust_algorithm_phase_sum_ms"] is None


def test_analysis_warns_but_does_not_reject_consistently_dirty_runs(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    spec = final_matrix_spec.load_matrix_spec(MANIFEST)
    cases = final_matrix_spec.build_matrix_cases(spec, tmp_path)
    records = []
    for case in cases:
        run_dir = tmp_path / "runs" / case.case_id
        run_dir.mkdir(parents=True)
        record = _checkpoint_record(case)
        record["run_dir"] = str(run_dir)
        records.append(record)
    (tmp_path / "checkpoint.json").write_text(
        json.dumps(
            {
                "schema_version": run_final_matrix.CHECKPOINT_SCHEMA_VERSION,
                "matrix_id": spec.matrix_id,
                "status": "completed",
                "source_provenance": _source_provenance(spec).to_dict(),
                "runs": records,
            }
        ),
        encoding="utf-8",
    )

    def fake_extract(case: Any, run_dir: Path, event_schema: Path) -> tuple[Any, Any, Any]:
        del run_dir, event_schema
        run_row = {
            "condition_id": case.condition_id,
            "aggregation_method": case.aggregation_method,
            "seed": case.seed,
            **{metric: float(case.seed) for metric in analyze_final_matrix.RUN_METRICS},
            **{
                metric: float(case.seed)
                for metric in analyze_final_matrix.METHOD_RUN_METRICS[case.aggregation_method]
            },
        }
        round_row = {
            "condition_id": case.condition_id,
            "seed": case.seed,
            "round": 1,
            "attack_active": False,
            **{metric: float(case.seed) for metric in analyze_final_matrix.ROUND_METRICS},
        }
        provenance = {
            "case_id": case.case_id,
            "git_commit": "a" * 40,
            "git_dirty": True,
            "partition_manifest_hash": f"partition-{case.seed}",
            "malicious_client_ids": (f"attacker-{case.seed}",),
        }
        return run_row, [round_row], provenance

    monkeypatch.setattr(analyze_final_matrix, "extract_run_metrics", fake_extract)
    monkeypatch.setattr(analyze_final_matrix, "verify_checkpoint_source_tree", lambda *_: None)
    monkeypatch.setattr(
        analyze_final_matrix,
        "capture_source_provenance",
        lambda *_: _source_provenance(spec),
    )

    _, _, _, _, provenance = analyze_final_matrix.analyze_matrix(spec, tmp_path)

    assert provenance["git_dirty"] is True
    assert provenance["experiment_source_clean"] is True
    assert "outside the declared experiment-source scope" in provenance["reproducibility_warning"]

    def mismatched_commit(case: Any, run_dir: Path, event_schema: Path) -> tuple[Any, Any, Any]:
        run_row, round_rows, source = fake_extract(case, run_dir, event_schema)
        return run_row, round_rows, {**source, "git_commit": "c" * 40}

    monkeypatch.setattr(analyze_final_matrix, "extract_run_metrics", mismatched_commit)
    with pytest.raises(ValueError, match="does not match checkpoint"):
        analyze_final_matrix.analyze_matrix(spec, tmp_path)


def test_analysis_outputs_are_reviewable_csv_markdown_and_svg(tmp_path: Path) -> None:
    spec = final_matrix_spec.load_matrix_spec(MANIFEST)
    condition_rows = []
    for condition in spec.conditions:
        for metric in spec.primary_metrics:
            condition_rows.append(
                {
                    "condition_id": condition.condition_id,
                    "condition_label": condition.label,
                    "aggregation_variant": condition.aggregation_variant,
                    "metric": metric,
                    "n": 3,
                    "mean": 0.5,
                    "sample_sd": 0.1,
                    "ci95_low": 0.25,
                    "ci95_high": 0.75,
                }
            )
        applicable_costs = {
            "mean_model_training_ms",
            "mean_server_validation_ms",
            "mean_round_wall_ms",
            *analyze_final_matrix.METHOD_RUN_METRICS[condition.aggregation_method],
        }
        for metric in applicable_costs:
            condition_rows.append(
                {
                    "condition_id": condition.condition_id,
                    "condition_label": condition.label,
                    "aggregation_variant": condition.aggregation_variant,
                    "metric": metric,
                    "n": 3,
                    "mean": 1.0,
                    "sample_sd": 0.1,
                    "ci95_low": 0.75,
                    "ci95_high": 1.25,
                }
            )
    round_rows = []
    for condition in spec.conditions:
        for round_number in range(1, 21):
            for metric in ("test_accuracy", "attacker_trust"):
                round_rows.append(
                    {
                        "condition_id": condition.condition_id,
                        "condition_label": condition.label,
                        "aggregation_variant": condition.aggregation_variant,
                        "round": round_number,
                        "attack_active": round_number >= 3 and (round_number - 3) % 4 < 2,
                        "metric": metric,
                        "n": 3,
                        "mean": 0.5,
                        "sample_sd": 0.1,
                        "ci95_low": 0.25,
                        "ci95_high": 0.75,
                    }
                )
    provenance = {
        "git_commit": "a" * 40,
        "git_dirty": True,
        "experiment_source_clean": True,
        "experiment_source_tree_sha256": "b" * 64,
        "reproducibility_warning": "unrelated workspace dirt",
        "successful_run_count": 12,
    }

    final_matrix_outputs.write_analysis_outputs(
        tmp_path,
        spec,
        [{"case_id": "run", "final_accuracy": 0.5}],
        condition_rows,
        round_rows,
        provenance,
    )

    assert {path.name for path in tmp_path.iterdir()} == {
        "run-metrics.csv",
        "condition-summary.csv",
        "round-summary.csv",
        "tables.md",
        "final-metrics.svg",
        "round-trajectories.svg",
    }
    assert "Reproducibility warning" in (tmp_path / "tables.md").read_text(encoding="utf-8")
    assert "FedAvg has no trust state" in (tmp_path / "tables.md").read_text(encoding="utf-8")
    assert "## System cost" in (tmp_path / "tables.md").read_text(encoding="utf-8")
    for csv_name in ("run-metrics.csv", "condition-summary.csv", "round-summary.csv"):
        assert b"\r" not in (tmp_path / csv_name).read_bytes()
    ET.parse(tmp_path / "final-metrics.svg")
    ET.parse(tmp_path / "round-trajectories.svg")
