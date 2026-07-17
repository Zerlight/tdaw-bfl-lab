from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import pytest

from tdaw_fl.artifacts import ArtifactVerificationError, verify_run_artifacts
from tdaw_fl.events import hash_json

EVENT_SCHEMA = Path(__file__).parents[3] / "schemas" / "event.schema.json"
RUN_ID = "b0dbfb68-7b4a-4bd8-96a3-94b4b874e036"


def _write_json(path: Path, value: Any) -> None:
    path.write_text(json.dumps(value) + "\n", encoding="utf-8")


def _make_run(run_dir: Path) -> None:
    run_dir.mkdir()
    resolved_config = {"run": {"name": "artifact-test", "seed": 7}}
    manifest = {"schema_version": "1.0.0", "dataset": "MNIST", "clients": {}}
    manifest["manifest_sha256"] = hash_json(manifest)
    malicious_client_ids = ["client-01"]

    _write_json(run_dir / "resolved-config.json", resolved_config)
    _write_json(
        run_dir / "environment.json",
        {"python": "test", "git_commit": "a" * 40},
    )
    _write_json(run_dir / "partition-manifest.json", manifest)
    _write_json(run_dir / "malicious-clients.json", {"client_ids": malicious_client_ids})
    _write_json(
        run_dir / "summary.json",
        {"schema_version": "1.0.0", "run_id": RUN_ID, "status": "completed"},
    )

    events = [
        {
            "schema_version": "2.0.0",
            "event_id": "52f962b4-196f-4d7f-b9ce-fccf60c46b43",
            "run_id": RUN_ID,
            "timestamp_utc": "2026-07-18T01:02:03Z",
            "event_type": "run_started",
            "round": None,
            "payload": {
                "configuration_hash": hash_json(resolved_config),
                "seed": 7,
                "mode": "local-research",
                "device": "cpu",
                "model": "mlp_mnist",
                "model_parameter_count": 10,
                "aggregation_method": "fedavg",
                "aggregation_variant": None,
                "low_weight_threshold": 0.01,
                "malicious_client_ids": malicious_client_ids,
                "partition_manifest_hash": manifest["manifest_sha256"],
                "data_loading_ms": 1.0,
                "runtime": {},
            },
        },
        {
            "schema_version": "2.0.0",
            "event_id": "12815c74-5049-4b62-97c2-47cec9d1627a",
            "run_id": RUN_ID,
            "timestamp_utc": "2026-07-18T01:02:04Z",
            "event_type": "run_completed",
            "round": None,
            "payload": {
                "status": "completed",
                "final_accuracy": 0.8,
                "best_accuracy": 0.8,
                "duration_ms": 2.0,
                "summary_path": str(run_dir / "summary.json"),
            },
        },
    ]
    (run_dir / "events.jsonl").write_text(
        "".join(json.dumps(event) + "\n" for event in events), encoding="utf-8"
    )


def _read_json(path: Path) -> dict[str, Any]:
    return json.loads(path.read_text(encoding="utf-8"))


def test_verifies_complete_consistent_run(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    _make_run(run_dir)

    verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_reports_all_missing_success_artifacts(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    run_dir.mkdir()

    with pytest.raises(
        ArtifactVerificationError, match="missing required success artifacts"
    ) as error:
        verify_run_artifacts(run_dir, EVENT_SCHEMA)

    assert "resolved-config.json" in str(error.value)
    assert "summary.json" in str(error.value)


def test_rejects_non_completed_summary(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    _make_run(run_dir)
    summary = _read_json(run_dir / "summary.json")
    summary["status"] = "failed"
    _write_json(run_dir / "summary.json", summary)

    with pytest.raises(ArtifactVerificationError, match="status must be 'completed'"):
        verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_requires_git_provenance(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    _make_run(run_dir)
    _write_json(run_dir / "environment.json", {"python": "test", "git_commit": None})

    with pytest.raises(ArtifactVerificationError, match="git_commit"):
        verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_rejects_run_id_mismatch(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    _make_run(run_dir)
    summary = _read_json(run_dir / "summary.json")
    summary["run_id"] = "53cb776e-85d8-446a-a531-60e601fc91bd"
    _write_json(run_dir / "summary.json", summary)

    with pytest.raises(ArtifactVerificationError, match="run_id mismatch"):
        verify_run_artifacts(run_dir, EVENT_SCHEMA)


@pytest.mark.parametrize(
    ("artifact_name", "mutate", "message"),
    [
        (
            "resolved-config.json",
            lambda value: value.update({"changed": True}),
            "configuration hash mismatch",
        ),
        (
            "partition-manifest.json",
            lambda value: value.update({"dataset": "changed"}),
            "manifest_sha256 mismatch",
        ),
        (
            "malicious-clients.json",
            lambda value: value.update({"client_ids": ["client-02"]}),
            "malicious client IDs mismatch",
        ),
    ],
)
def test_rejects_artifacts_that_disagree_with_run_started(
    tmp_path: Path,
    artifact_name: str,
    mutate,
    message: str,
) -> None:
    run_dir = tmp_path / "run"
    _make_run(run_dir)
    path = run_dir / artifact_name
    value = _read_json(path)
    mutate(value)
    _write_json(path, value)

    with pytest.raises(ArtifactVerificationError, match=message):
        verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_validates_format_on_every_jsonl_event(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    _make_run(run_dir)
    lines = (run_dir / "events.jsonl").read_text(encoding="utf-8").splitlines()
    second_event = json.loads(lines[1])
    second_event["event_id"] = "not-a-uuid"
    lines[1] = json.dumps(second_event)
    (run_dir / "events.jsonl").write_text("\n".join(lines) + "\n", encoding="utf-8")

    with pytest.raises(ArtifactVerificationError, match=r"line 2.*event_id.*uuid"):
        verify_run_artifacts(run_dir, EVENT_SCHEMA)
