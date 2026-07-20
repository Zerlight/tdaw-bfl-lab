from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import pytest

from tdaw_fl.artifacts import ArtifactVerificationError, verify_run_artifacts
from tdaw_fl.attacks import select_malicious_clients
from tdaw_fl.config import ExperimentConfig
from tdaw_fl.events import hash_json
from tdaw_fl.seeding import derived_seed

EVENT_SCHEMA = Path(__file__).parents[3] / "schemas" / "event.schema.json"
RUN_ID = "b0dbfb68-7b4a-4bd8-96a3-94b4b874e036"
FLOWER_RUN_ID = "9007199254740993"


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


def _make_secaggplus_run(run_dir: Path) -> None:
    _make_run(run_dir)
    resolved_config = ExperimentConfig.from_mapping(
        {
            "run": {"name": "artifact-secaggplus-test", "seed": 7},
            "data": {"num_clients": 3},
            "training": {"client_fraction": 1.0},
            "aggregation": {
                "method": "fedavg",
                "tdaw_variant": None,
                "server_validation": False,
            },
            "attack": {"kind": "sign_flip", "fraction": 0.34},
            "execution": {"mode": "flower-secaggplus"},
            "secaggplus": {
                "num_shares": 3,
                "reconstruction_threshold": 2,
                "max_weight": 9000.0,
                "clipping_range": 8.0,
                "quantization_range": 4194304,
                "modulus_range": 4294967296,
                "timeout_seconds": 120.0,
            },
        }
    ).to_dict()
    _write_json(run_dir / "resolved-config.json", resolved_config)
    (run_dir / "malicious-clients.json").unlink()
    manifest_without_hash = {
        "schema_version": "1.0.0",
        "dataset": "MNIST",
        "clients": {
            "client-00": {"sample_count": 2},
            "client-01": {"sample_count": 2},
            "client-02": {"sample_count": 2},
        },
    }
    manifest = {
        **manifest_without_hash,
        "manifest_sha256": hash_json(manifest_without_hash),
    }
    _write_json(run_dir / "partition-manifest.json", manifest)
    client_ids = sorted(manifest["clients"])
    malicious_client_ids = sorted(
        select_malicious_clients(
            client_ids,
            resolved_config["attack"]["fraction"],
            derived_seed(resolved_config["run"]["seed"], "malicious-selection"),
        )
    )
    _write_json(
        run_dir / "malicious-clients.private.json",
        {
            "attack": resolved_config["attack"],
            "client_ids": malicious_client_ids,
        },
    )

    summary = _read_json(run_dir / "summary.json")
    summary.update({"mode": "flower-secaggplus", "observability": "aggregate_only"})
    _write_json(run_dir / "summary.json", summary)

    lines = (run_dir / "events.jsonl").read_text(encoding="utf-8").splitlines()
    started = json.loads(lines[0])
    payload = started["payload"]
    payload["configuration_hash"] = hash_json(resolved_config)
    payload["partition_manifest_hash"] = manifest["manifest_sha256"]
    payload["mode"] = "flower-secaggplus"
    payload["flower_run_id"] = FLOWER_RUN_ID
    payload["observability"] = "aggregate_only"
    payload["aggregation_variant"] = None
    payload.pop("low_weight_threshold")
    payload.pop("malicious_client_ids")
    payload["secure_aggregation"] = {
        "protocol": "SecAgg+",
        "workflow": "SecAggPlusWorkflow",
        **resolved_config["secaggplus"],
    }
    lines[0] = json.dumps(started)
    (run_dir / "events.jsonl").write_text("\n".join(lines) + "\n", encoding="utf-8")


def _read_json(path: Path) -> dict[str, Any]:
    return json.loads(path.read_text(encoding="utf-8"))


def _baseline_client_decision() -> dict[str, Any]:
    return {
        "schema_version": "2.0.0",
        "event_id": "113962b4-196f-4d7f-b9ce-fccf60c46b43",
        "run_id": RUN_ID,
        "timestamp_utc": "2026-07-18T01:02:03Z",
        "event_type": "client_decision",
        "round": 1,
        "payload": {
            "client_id": "client-00",
            "sample_count": 2,
            "is_malicious_ground_truth": False,
            "is_configured_malicious_client": False,
            "attack_type_ground_truth": "none",
            "accepted": True,
            "reason_codes": [],
            "fingerprint": None,
            "component_scores": {
                "norm": 0.0,
                "direction": 0.0,
                "sign": 0.0,
                "temporal": 0.0,
                "validation": 0.0,
            },
            "anomaly_score": 0.0,
            "anomaly_innovation": 0.0,
            "trust": 1.0,
            "weight": 1.0,
            "weight_is_defined": True,
            "training": {},
        },
    }


def test_verifies_complete_consistent_run(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    _make_run(run_dir)

    verify_run_artifacts(run_dir, EVENT_SCHEMA)


@pytest.mark.parametrize("mode", ["flower-visible", "flower-secaggplus"])
@pytest.mark.parametrize("invalid_id", ["missing", "numeric", "noncanonical"])
def test_rejects_invalid_flower_run_id(tmp_path: Path, mode: str, invalid_id: str) -> None:
    run_dir = tmp_path / "run"
    if mode == "flower-secaggplus":
        _make_secaggplus_run(run_dir)
    else:
        _make_run(run_dir)

    lines = (run_dir / "events.jsonl").read_text(encoding="utf-8").splitlines()
    started = json.loads(lines[0])
    started["payload"]["mode"] = mode
    if invalid_id == "missing":
        started["payload"].pop("flower_run_id", None)
    elif invalid_id == "numeric":
        started["payload"]["flower_run_id"] = int(FLOWER_RUN_ID)
    else:
        started["payload"]["flower_run_id"] = f"0{FLOWER_RUN_ID}"
    lines[0] = json.dumps(started)
    (run_dir / "events.jsonl").write_text("\n".join(lines) + "\n", encoding="utf-8")

    with pytest.raises(ArtifactVerificationError, match="flower_run_id"):
        verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_verifies_baseline_client_decision_with_zero_components(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    _make_run(run_dir)
    events = (run_dir / "events.jsonl").read_text(encoding="utf-8").splitlines()
    events.insert(1, json.dumps(_baseline_client_decision()))
    (run_dir / "events.jsonl").write_text("\n".join(events) + "\n", encoding="utf-8")

    verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_rejects_client_node_timing_total_below_leaf_sum(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    _make_run(run_dir)
    decision = _baseline_client_decision()
    decision["payload"]["node_timing"] = {
        "source": "client_reported",
        "phases_ms": {
            "startup": 1.0,
            "training": 5.0,
            "attack_injection": 0.5,
            "serialization": 0.5,
            "total": 6.5,
        },
    }
    events = (run_dir / "events.jsonl").read_text(encoding="utf-8").splitlines()
    events.insert(1, json.dumps(decision))
    (run_dir / "events.jsonl").write_text("\n".join(events) + "\n", encoding="utf-8")

    with pytest.raises(
        ArtifactVerificationError,
        match=r"line 2.*node_timing\.phases_ms\.total must contain the four leaf phases",
    ):
        verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_accepts_client_node_timing_roundoff_within_tolerance(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    _make_run(run_dir)
    decision = _baseline_client_decision()
    decision["payload"]["node_timing"] = {
        "source": "client_reported",
        "phases_ms": {
            "startup": 1.0,
            "training": 5.0,
            "attack_injection": 0.5,
            "serialization": 0.5,
            "total": 7.0 - 7.0e-10,
        },
    }
    events = (run_dir / "events.jsonl").read_text(encoding="utf-8").splitlines()
    events.insert(1, json.dumps(decision))
    (run_dir / "events.jsonl").write_text("\n".join(events) + "\n", encoding="utf-8")

    verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_rejects_nonfinite_client_node_timing(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    _make_run(run_dir)
    decision = _baseline_client_decision()
    decision["payload"]["node_timing"] = {
        "source": "client_reported",
        "phases_ms": {
            "startup": 1.0,
            "training": float("inf"),
            "attack_injection": 0.5,
            "serialization": 0.5,
            "total": float("inf"),
        },
    }
    events = (run_dir / "events.jsonl").read_text(encoding="utf-8").splitlines()
    events.insert(1, json.dumps(decision))
    (run_dir / "events.jsonl").write_text("\n".join(events) + "\n", encoding="utf-8")

    with pytest.raises(
        ArtifactVerificationError,
        match=r"line 2.*node_timing\.phases_ms values must be finite",
    ):
        verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_rejects_baseline_client_decision_missing_component(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    _make_run(run_dir)
    decision = _baseline_client_decision()
    del decision["payload"]["component_scores"]["norm"]
    events = (run_dir / "events.jsonl").read_text(encoding="utf-8").splitlines()
    events.insert(1, json.dumps(decision))
    (run_dir / "events.jsonl").write_text("\n".join(events) + "\n", encoding="utf-8")

    with pytest.raises(
        ArtifactVerificationError,
        match=r"component_scores.*norm.*required",
    ):
        verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_verifies_secaggplus_run_with_private_malicious_client_artifact(
    tmp_path: Path,
) -> None:
    run_dir = tmp_path / "run"
    _make_secaggplus_run(run_dir)

    verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_rejects_malicious_client_artifact_for_secaggplus_run(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    _make_secaggplus_run(run_dir)
    _write_json(run_dir / "malicious-clients.json", {"client_ids": []})

    with pytest.raises(
        ArtifactVerificationError,
        match=r"must not contain malicious-clients\.json",
    ):
        verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_requires_private_malicious_client_artifact_for_secaggplus_run(
    tmp_path: Path,
) -> None:
    run_dir = tmp_path / "run"
    _make_secaggplus_run(run_dir)
    (run_dir / "malicious-clients.private.json").unlink()

    with pytest.raises(
        ArtifactVerificationError,
        match=r"malicious-clients\.private\.json",
    ):
        verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_rejects_incorrect_private_malicious_client_assignment(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    _make_secaggplus_run(run_dir)
    private = _read_json(run_dir / "malicious-clients.private.json")
    private["client_ids"] = []
    _write_json(run_dir / "malicious-clients.private.json", private)

    with pytest.raises(
        ArtifactVerificationError,
        match="deterministic server-side assignment",
    ):
        verify_run_artifacts(run_dir, EVENT_SCHEMA)


@pytest.mark.parametrize(
    ("field", "value"),
    [
        ("malicious_client_ids", []),
        ("low_weight_threshold", 0.01),
        ("detector", {"threshold": 0.5}),
        ("oracle_honest_mean_distance", 0.2),
        ("client_decisions", []),
    ],
)
def test_rejects_unavailable_summary_fields_for_secaggplus_run(
    tmp_path: Path,
    field: str,
    value: Any,
) -> None:
    run_dir = tmp_path / "run"
    _make_secaggplus_run(run_dir)
    summary = _read_json(run_dir / "summary.json")
    summary[field] = value
    _write_json(run_dir / "summary.json", summary)

    with pytest.raises(
        ArtifactVerificationError,
        match=r"fields unavailable under aggregate-only SecAgg\+",
    ):
        verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_rejects_nested_client_level_summary_fields_for_secaggplus_run(
    tmp_path: Path,
) -> None:
    run_dir = tmp_path / "run"
    _make_secaggplus_run(run_dir)
    summary = _read_json(run_dir / "summary.json")
    summary["rounds"] = [{"round": 1, "detector": {"accepted_count": 3}}]
    _write_json(run_dir / "summary.json", summary)

    with pytest.raises(
        ArtifactVerificationError,
        match=r"detector.*accepted_count|accepted_count.*detector",
    ):
        verify_run_artifacts(run_dir, EVENT_SCHEMA)


def test_rejects_valid_client_decision_event_for_secaggplus_run(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    _make_secaggplus_run(run_dir)
    lines = (run_dir / "events.jsonl").read_text(encoding="utf-8").splitlines()
    client_decision = {
        "schema_version": "2.0.0",
        "event_id": "1bed4891-b8ca-4247-a109-eef6e4833a36",
        "run_id": RUN_ID,
        "timestamp_utc": "2026-07-18T01:02:03Z",
        "event_type": "client_decision",
        "round": 1,
        "payload": {
            "client_id": "client-00",
            "sample_count": 2,
            "is_malicious_ground_truth": False,
            "is_configured_malicious_client": False,
            "attack_type_ground_truth": "none",
            "accepted": True,
            "reason_codes": [],
            "fingerprint": None,
            "component_scores": {
                "norm": 0.0,
                "direction": 0.0,
                "sign": 0.0,
                "temporal": 0.0,
                "validation": 0.0,
            },
            "anomaly_score": 0.0,
            "anomaly_innovation": 0.0,
            "trust": 1.0,
            "weight": 1.0,
            "weight_is_defined": True,
            "training": {},
        },
    }
    lines.insert(1, json.dumps(client_decision))
    (run_dir / "events.jsonl").write_text("\n".join(lines) + "\n", encoding="utf-8")

    with pytest.raises(ArtifactVerificationError, match="client_decision is unavailable"):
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
