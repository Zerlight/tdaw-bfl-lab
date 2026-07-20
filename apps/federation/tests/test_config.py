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


@pytest.mark.parametrize("mode", ["flower-visible", "flower-secaggplus"])
def test_flower_client_count_is_bounded_by_deployment_capacity(mode: str) -> None:
    with pytest.raises(ValueError, match="at most 10 logical clients"):
        ExperimentConfig.from_mapping(
            {
                "data": {"num_clients": 11},
                "execution": {"mode": mode},
            }
        )

    local = ExperimentConfig.from_mapping(
        {
            "data": {"num_clients": 11},
            "execution": {"mode": "local-research"},
        }
    )
    assert local.data.num_clients == 11


def test_logical_client_count_is_bounded_for_live_observability() -> None:
    with pytest.raises(ValueError, match="between 2 and 500"):
        ExperimentConfig.from_mapping({"data": {"num_clients": 501}})


def test_secaggplus_profile_is_strictly_aggregate_only() -> None:
    config = _load_config("flower-secaggplus-smoke.toml")

    assert config.execution.mode == "flower-secaggplus"
    assert config.aggregation.method == "fedavg"
    assert config.aggregation.tdaw_variant is None
    assert config.aggregation.server_validation is False
    assert config.secaggplus is not None
    assert config.secaggplus.num_shares == 3
    assert config.secaggplus.reconstruction_threshold == 2
    resolved = config.to_dict()
    assert resolved["secaggplus"]["max_weight"] == 9000.0
    assert "low_weight_threshold" not in resolved["aggregation"]
    assert "tdaw" not in resolved["aggregation"]
    assert resolved["aggregation"]["trim_fraction"] == pytest.approx(0.2)


def test_non_secaggplus_resolved_config_omits_protocol_section() -> None:
    assert "secaggplus" not in _load_config("flower-visible-smoke.toml").to_dict()


@pytest.mark.parametrize(
    ("override", "message"),
    [
        ({"aggregation": {"method": "tdaw"}}, "aggregation.method='fedavg'"),
        (
            {"aggregation": {"method": "fedavg", "server_validation": True}},
            "server_validation=false",
        ),
        ({"secaggplus": None}, "top-level secaggplus section"),
    ],
)
def test_secaggplus_mode_rejects_visible_update_policy(
    override: dict[str, Any], message: str
) -> None:
    raw = _load_config("flower-secaggplus-smoke.toml").to_dict()
    for section, value in override.items():
        if value is None:
            raw.pop(section)
        else:
            raw[section].update(value)

    with pytest.raises(ValueError, match=message):
        ExperimentConfig.from_mapping(raw)


def test_secaggplus_max_weight_and_share_threshold_are_validated() -> None:
    raw = _load_config("flower-secaggplus-smoke.toml").to_dict()
    raw["secaggplus"]["num_shares"] = 2
    with pytest.raises(ValueError, match="num_shares must be at least 3"):
        ExperimentConfig.from_mapping(raw)

    raw = _load_config("flower-secaggplus-smoke.toml").to_dict()
    raw["secaggplus"]["reconstruction_threshold"] = 3
    with pytest.raises(ValueError, match="must be less than"):
        ExperimentConfig.from_mapping(raw)


def test_secaggplus_requires_three_sampled_clients() -> None:
    raw = _load_config("flower-secaggplus-smoke.toml").to_dict()
    raw["data"]["num_clients"] = 2

    with pytest.raises(ValueError, match="at least 3 clients per round"):
        ExperimentConfig.from_mapping(raw)


@pytest.mark.parametrize("field", ["num_shares", "reconstruction_threshold"])
def test_secaggplus_rejects_fractional_share_counts(field: str) -> None:
    raw = _load_config("flower-secaggplus-smoke.toml").to_dict()
    raw["secaggplus"][field] = 0.6

    with pytest.raises(ValueError, match=f"secaggplus.{field} must be an integer"):
        ExperimentConfig.from_mapping(raw)


def test_secaggplus_rejects_more_shares_than_sampled_clients() -> None:
    raw = _load_config("flower-secaggplus-smoke.toml").to_dict()
    raw["secaggplus"]["num_shares"] = 6

    with pytest.raises(ValueError, match="cannot exceed"):
        ExperimentConfig.from_mapping(raw)


def test_secaggplus_rejects_even_share_count_below_sampled_clients() -> None:
    raw = _load_config("flower-secaggplus-smoke.toml").to_dict()
    raw["secaggplus"]["num_shares"] = 4

    with pytest.raises(ValueError, match="must be odd"):
        ExperimentConfig.from_mapping(raw)


def test_secaggplus_rejects_quantization_overflow_risk() -> None:
    raw = _load_config("flower-secaggplus-smoke.toml").to_dict()
    raw["secaggplus"]["quantization_range"] = raw["secaggplus"]["modulus_range"] // 3

    with pytest.raises(ValueError, match="clients_per_round times"):
        ExperimentConfig.from_mapping(raw)


def test_secaggplus_rejects_exact_quantization_capacity() -> None:
    raw = _load_config("flower-secaggplus-smoke.toml").to_dict()
    raw["data"]["num_clients"] = 4
    raw["secaggplus"]["quantization_range"] = raw["secaggplus"]["modulus_range"] // 4

    with pytest.raises(ValueError, match="must be less than"):
        ExperimentConfig.from_mapping(raw)


def test_invalid_attack_fraction_is_rejected() -> None:
    with pytest.raises(ValueError, match=r"attack\.fraction"):
        ExperimentConfig.from_mapping({"attack": {"fraction": 1.0}})


@pytest.mark.parametrize(("field", "value"), [("scale", 0.0), ("gaussian_std", -1.0)])
def test_attack_scales_must_be_positive(field: str, value: float) -> None:
    with pytest.raises(ValueError, match=field):
        ExperimentConfig.from_mapping({"attack": {field: value}})


@pytest.mark.parametrize(
    "raw",
    [
        {"unexpected": True},
        {"run": {"unexpected": True}},
        {"model": {"unexpected": True}},
        {"data": {"unexpected": True}},
        {"training": {"unexpected": True}},
        {"aggregation": {"unexpected": True}},
        {"attack": {"unexpected": True}},
        {"execution": {"unexpected": True}},
        {"secaggplus": {"unexpected": True}},
    ],
)
def test_unknown_python_config_keys_are_rejected(raw: dict[str, Any]) -> None:
    with pytest.raises(ValueError, match="unexpected"):
        ExperimentConfig.from_mapping(raw)


def test_rust_tdaw_config_keys_remain_opaque() -> None:
    config = ExperimentConfig.from_mapping(
        {"aggregation": {"tdaw": {"future_rust_section": {"future_rust_key": 1}}}}
    )

    assert config.aggregation.tdaw == {"future_rust_section": {"future_rust_key": 1}}


def test_config_sections_must_be_objects() -> None:
    with pytest.raises(ValueError, match="training must be an object"):
        ExperimentConfig.from_mapping({"training": 1})


@pytest.mark.parametrize("seed", [-1, True, 1.5])
def test_seed_must_be_a_nonnegative_integer(seed: Any) -> None:
    with pytest.raises(ValueError, match=r"run\.seed"):
        ExperimentConfig.from_mapping({"run": {"seed": seed}})


@pytest.mark.parametrize(
    ("raw", "field"),
    [
        ({"run": {"output_dir": ""}}, r"run\.output_dir"),
        ({"data": {"root": "   "}}, r"data\.root"),
        ({"execution": {"device": ""}}, r"execution\.device"),
    ],
)
def test_paths_and_device_must_not_be_empty(raw: dict[str, Any], field: str) -> None:
    with pytest.raises(ValueError, match=field):
        ExperimentConfig.from_mapping(raw)


@pytest.mark.parametrize("field", ["train_subset_size", "test_subset_size"])
@pytest.mark.parametrize("value", [0, -1, True, 1.5])
def test_optional_subset_sizes_must_be_positive_integers(field: str, value: Any) -> None:
    with pytest.raises(ValueError, match=field):
        ExperimentConfig.from_mapping({"data": {field: value}})


@pytest.mark.parametrize(
    ("section", "field"),
    [
        ("data", "dirichlet_alpha"),
        ("training", "client_fraction"),
        ("training", "learning_rate"),
        ("aggregation", "trim_fraction"),
        ("aggregation", "low_weight_threshold"),
        ("attack", "fraction"),
        ("attack", "scale"),
        ("attack", "gaussian_std"),
    ],
)
@pytest.mark.parametrize("value", [float("nan"), float("inf"), float("-inf")])
def test_numeric_fields_must_be_finite(section: str, field: str, value: float) -> None:
    with pytest.raises(ValueError, match=field):
        ExperimentConfig.from_mapping({section: {field: value}})


@pytest.mark.parametrize(
    ("section", "field"),
    [
        ("run", "seed"),
        ("model", "hidden_dim"),
        ("data", "num_clients"),
        ("data", "validation_size"),
        ("data", "min_client_samples"),
        ("training", "rounds"),
        ("training", "local_epochs"),
        ("training", "batch_size"),
        ("attack", "label_shift"),
        ("attack", "start_round"),
        ("attack", "period"),
        ("attack", "active_rounds"),
    ],
)
def test_boolean_is_not_an_integer_config_value(section: str, field: str) -> None:
    with pytest.raises(ValueError, match=field):
        ExperimentConfig.from_mapping({section: {field: True}})


@pytest.mark.parametrize(
    ("section", "field"),
    [
        ("data", "dirichlet_alpha"),
        ("training", "client_fraction"),
        ("training", "learning_rate"),
        ("aggregation", "trim_fraction"),
        ("aggregation", "low_weight_threshold"),
        ("attack", "fraction"),
        ("attack", "scale"),
        ("attack", "gaussian_std"),
    ],
)
def test_boolean_is_not_a_numeric_config_value(section: str, field: str) -> None:
    with pytest.raises(ValueError, match=field):
        ExperimentConfig.from_mapping({section: {field: True}})


@pytest.mark.parametrize(
    ("section", "field"),
    [
        ("aggregation", "server_validation"),
        ("execution", "allow_python_fallback"),
        ("execution", "emit_stdout_events"),
    ],
)
def test_boolean_fields_require_actual_booleans(section: str, field: str) -> None:
    with pytest.raises(ValueError, match=field):
        ExperimentConfig.from_mapping({section: {field: 1}})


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
