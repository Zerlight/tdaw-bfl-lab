from __future__ import annotations

from pathlib import Path

import pytest

from tdaw_fl.config import ExperimentConfig

REPO_ROOT = Path(__file__).resolve().parents[3]


def test_smoke_config_loads() -> None:
    config = ExperimentConfig.from_file(REPO_ROOT / "configs" / "smoke.toml")
    assert config.execution.mode == "local-research"
    assert config.aggregation.method == "tdaw"
    assert config.clients_per_round == 5
    assert (
        config.aggregation.tdaw["temporal"]["worsening_penalty"]
        > config.aggregation.tdaw["temporal"]["recovery_bonus"]
    )


def test_flower_mode_is_valid_at_contract_level() -> None:
    config = ExperimentConfig.from_mapping({"execution": {"mode": "flower-visible"}})
    assert config.execution.mode == "flower-visible"


def test_invalid_attack_fraction_is_rejected() -> None:
    with pytest.raises(ValueError, match=r"attack\.fraction"):
        ExperimentConfig.from_mapping({"attack": {"fraction": 1.0}})
