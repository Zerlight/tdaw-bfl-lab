from __future__ import annotations

import tomllib
from pathlib import Path
from typing import Any

import pytest

from tdaw_fl.config import ExperimentConfig

REPO_ROOT = Path(__file__).resolve().parents[3]


def _load_config(name: str) -> ExperimentConfig:
    return ExperimentConfig.from_file(REPO_ROOT / "configs" / name)


def test_smoke_config_loads() -> None:
    config = _load_config("smoke.toml")
    assert config.execution.mode == "local-research"
    assert config.aggregation.method == "tdaw"
    assert config.aggregation.tdaw_variant == "full"
    assert config.aggregation.low_weight_threshold == pytest.approx(0.01)
    assert config.clients_per_round == 5
    assert (
        config.aggregation.tdaw["temporal"]["worsening_penalty"]
        > config.aggregation.tdaw["temporal"]["recovery_bonus"]
    )


def test_flower_mode_is_valid_at_contract_level() -> None:
    config = ExperimentConfig.from_mapping({"execution": {"mode": "flower-visible"}})
    assert config.execution.mode == "flower-visible"
    assert config.aggregation.tdaw_variant == "full"


def test_invalid_attack_fraction_is_rejected() -> None:
    with pytest.raises(ValueError, match=r"attack\.fraction"):
        ExperimentConfig.from_mapping({"attack": {"fraction": 1.0}})


def test_all_committed_configs_label_tdaw_variants_explicitly() -> None:
    for path in sorted((REPO_ROOT / "configs").glob("*.toml")):
        with path.open("rb") as handle:
            raw = tomllib.load(handle)
        aggregation = raw["aggregation"]
        if aggregation["method"] == "tdaw":
            assert aggregation.get("tdaw_variant") in {
                "full",
                "fingerprint_only",
                "temporal_ema",
            }, path.name
        else:
            assert "tdaw_variant" not in aggregation, path.name


def test_signflip_temporal_ablation_configs_are_paired() -> None:
    fingerprint_only = _load_config("tdaw-fingerprint-only-signflip.toml")
    temporal_ema = _load_config("tdaw-ema-signflip.toml")
    full = _load_config("tdaw-full-signflip.toml")

    assert fingerprint_only.aggregation.tdaw_variant == "fingerprint_only"
    assert temporal_ema.aggregation.tdaw_variant == "temporal_ema"
    assert full.aggregation.tdaw_variant == "full"
    assert _comparison_shape(fingerprint_only) == _comparison_shape(temporal_ema)
    assert _comparison_shape(temporal_ema) == _comparison_shape(full)

    for config in (fingerprint_only, temporal_ema, full):
        scoring = config.aggregation.tdaw["scoring"]
        assert scoring["temporal_weight"] == 0.0
        assert scoring["min_rounds_before_soft_reject"] == 0

    assert fingerprint_only.aggregation.tdaw["temporal"] == {
        "rho": 0.0,
        "worsening_penalty": 0.0,
        "recovery_bonus": 0.0,
        "initial_trust": 0.70,
    }
    assert temporal_ema.aggregation.tdaw["temporal"] == {
        "rho": 0.80,
        "worsening_penalty": 0.0,
        "recovery_bonus": 0.0,
        "initial_trust": 0.70,
    }
    assert full.aggregation.tdaw["temporal"] == {
        "rho": 0.80,
        "worsening_penalty": 0.25,
        "recovery_bonus": 0.05,
        "initial_trust": 0.70,
    }


def test_tdaw_variant_is_rejected_for_baseline() -> None:
    with pytest.raises(ValueError, match="tdaw_variant is only valid"):
        ExperimentConfig.from_mapping({"aggregation": {"method": "fedavg", "tdaw_variant": "full"}})


def test_unknown_tdaw_variant_is_rejected() -> None:
    with pytest.raises(ValueError, match=r"aggregation\.tdaw_variant"):
        ExperimentConfig.from_mapping(
            {"aggregation": {"method": "tdaw", "tdaw_variant": "unknown"}}
        )


@pytest.mark.parametrize("threshold", [-0.01, 1.01])
def test_low_weight_threshold_must_be_a_probability(threshold: float) -> None:
    with pytest.raises(ValueError, match="low_weight_threshold"):
        ExperimentConfig.from_mapping(
            {"aggregation": {"method": "tdaw", "low_weight_threshold": threshold}}
        )


@pytest.mark.parametrize(
    ("section", "key", "invalid_value"),
    [
        ("scoring", "temporal_weight", 0.1),
        ("scoring", "min_rounds_before_soft_reject", 1),
        ("temporal", "rho", 0.5),
        ("temporal", "worsening_penalty", 0.1),
        ("temporal", "recovery_bonus", 0.1),
    ],
)
def test_fingerprint_only_rejects_history_dependent_knobs(
    section: str, key: str, invalid_value: float | int
) -> None:
    raw = _load_config("tdaw-fingerprint-only-signflip.toml").to_dict()
    raw["aggregation"]["tdaw"][section][key] = invalid_value

    with pytest.raises(ValueError, match=key):
        ExperimentConfig.from_mapping(raw)


@pytest.mark.parametrize("rho", [0.0, -0.1, 1.1])
def test_temporal_ema_requires_positive_bounded_memory(rho: float) -> None:
    raw = _load_config("tdaw-ema-signflip.toml").to_dict()
    raw["aggregation"]["tdaw"]["temporal"]["rho"] = rho

    with pytest.raises(ValueError, match=r"rho must be in \(0, 1\]"):
        ExperimentConfig.from_mapping(raw)


def test_history_ablation_requires_explicit_rust_knobs() -> None:
    with pytest.raises(ValueError, match=r"scoring\.temporal_weight is required"):
        ExperimentConfig.from_mapping(
            {
                "aggregation": {
                    "method": "tdaw",
                    "tdaw_variant": "fingerprint_only",
                }
            }
        )


def _comparison_shape(config: ExperimentConfig) -> dict[str, Any]:
    resolved = config.to_dict()
    resolved["run"]["name"] = "<variant>"
    aggregation = resolved["aggregation"]
    aggregation["tdaw_variant"] = "<variant>"
    temporal = aggregation["tdaw"]["temporal"]
    temporal["rho"] = "<variant>"
    temporal["worsening_penalty"] = "<variant>"
    temporal["recovery_bonus"] = "<variant>"
    return resolved
