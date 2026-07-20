"""Typed experiment configuration loading and validation."""

from __future__ import annotations

import json
import math
import tomllib
from dataclasses import asdict, dataclass, field, fields
from pathlib import Path
from typing import Any, Self

FLOWER_NODE_CAPACITY = 10
MAX_LOGICAL_CLIENTS = 500


@dataclass(frozen=True)
class RunConfig:
    name: str = "tdaw-run"
    seed: int = 20260717
    output_dir: str = ".data/runs"


@dataclass(frozen=True)
class ModelConfig:
    kind: str = "mlp_mnist"
    hidden_dim: int = 128


@dataclass(frozen=True)
class DataConfig:
    root: str = ".data/mnist"
    num_clients: int = 10
    partition: str = "iid"
    dirichlet_alpha: float = 1.0
    validation_size: int = 500
    train_subset_size: int | None = None
    test_subset_size: int | None = None
    min_client_samples: int = 32


@dataclass(frozen=True)
class TrainingConfig:
    rounds: int = 20
    client_fraction: float = 1.0
    local_epochs: int = 1
    batch_size: int = 32
    learning_rate: float = 0.05


@dataclass(frozen=True)
class AggregationConfig:
    method: str = "tdaw"
    trim_fraction: float = 0.2
    server_validation: bool = True
    tdaw_variant: str | None = None
    low_weight_threshold: float = 0.01
    tdaw: dict[str, Any] = field(default_factory=dict)


@dataclass(frozen=True)
class AttackConfig:
    kind: str = "none"
    fraction: float = 0.0
    scale: float = 5.0
    gaussian_std: float = 1.0
    label_shift: int = 1
    start_round: int = 1
    period: int = 1
    active_rounds: int = 1


@dataclass(frozen=True)
class ExecutionConfig:
    mode: str = "local-research"
    device: str = "cpu"
    allow_python_fallback: bool = False
    emit_stdout_events: bool = True


@dataclass(frozen=True)
class SecAggPlusConfig:
    num_shares: int = 3
    reconstruction_threshold: int = 2
    max_weight: float = 9000.0
    clipping_range: float = 8.0
    quantization_range: int = 2**22
    modulus_range: int = 2**32
    timeout_seconds: float = 120.0


@dataclass(frozen=True)
class ExperimentConfig:
    run: RunConfig = field(default_factory=RunConfig)
    model: ModelConfig = field(default_factory=ModelConfig)
    data: DataConfig = field(default_factory=DataConfig)
    training: TrainingConfig = field(default_factory=TrainingConfig)
    aggregation: AggregationConfig = field(default_factory=AggregationConfig)
    attack: AttackConfig = field(default_factory=AttackConfig)
    execution: ExecutionConfig = field(default_factory=ExecutionConfig)
    secaggplus: SecAggPlusConfig | None = None

    @classmethod
    def from_file(cls, path: str | Path) -> Self:
        config_path = Path(path)
        if not config_path.exists():
            raise FileNotFoundError(f"experiment config not found: {config_path}")
        if config_path.suffix.lower() == ".toml":
            with config_path.open("rb") as handle:
                raw = tomllib.load(handle)
        elif config_path.suffix.lower() == ".json":
            raw = json.loads(config_path.read_text(encoding="utf-8"))
        else:
            raise ValueError("experiment config must be .toml or .json")
        return cls.from_mapping(raw)

    @classmethod
    def from_mapping(cls, raw: dict[str, Any]) -> Self:
        if not isinstance(raw, dict):
            raise ValueError("experiment config must be an object")
        _reject_unknown_keys(
            raw,
            {
                "run",
                "model",
                "data",
                "training",
                "aggregation",
                "attack",
                "execution",
                "secaggplus",
            },
            "experiment config",
        )

        run_raw = _section_mapping(raw, "run", RunConfig)
        model_raw = _section_mapping(raw, "model", ModelConfig)
        data_raw = _section_mapping(raw, "data", DataConfig)
        training_raw = _section_mapping(raw, "training", TrainingConfig)
        aggregation_raw = _section_mapping(raw, "aggregation", AggregationConfig)
        attack_raw = _section_mapping(raw, "attack", AttackConfig)
        execution_raw = _section_mapping(raw, "execution", ExecutionConfig)
        secaggplus_raw = _optional_section_mapping(raw, "secaggplus", SecAggPlusConfig)

        aggregation_raw = dict(aggregation_raw)
        if (
            aggregation_raw.get("method", "tdaw") == "tdaw"
            and aggregation_raw.get("tdaw_variant") is None
        ):
            aggregation_raw["tdaw_variant"] = "full"

        config = cls(
            run=RunConfig(**run_raw),
            model=ModelConfig(**model_raw),
            data=DataConfig(**data_raw),
            training=TrainingConfig(**training_raw),
            aggregation=AggregationConfig(**aggregation_raw),
            attack=AttackConfig(**attack_raw),
            execution=ExecutionConfig(**execution_raw),
            secaggplus=(None if secaggplus_raw is None else SecAggPlusConfig(**secaggplus_raw)),
        )
        config.validate()
        return config

    def validate(self) -> None:
        _require_nonempty_string(self.run.name, "run.name")
        _require_integer(self.run.seed, "run.seed")
        if self.run.seed < 0:
            raise ValueError("run.seed must be non-negative")
        _require_nonempty_string(self.run.output_dir, "run.output_dir")

        if not isinstance(self.model.kind, str) or self.model.kind != "mlp_mnist":
            raise ValueError("only model.kind='mlp_mnist' is supported in the MVP")
        _require_integer(self.model.hidden_dim, "model.hidden_dim")
        if self.model.hidden_dim <= 0:
            raise ValueError("model.hidden_dim must be positive")

        _require_nonempty_string(self.data.root, "data.root")
        _require_integer(self.data.num_clients, "data.num_clients")
        if not 2 <= self.data.num_clients <= MAX_LOGICAL_CLIENTS:
            raise ValueError(f"data.num_clients must be between 2 and {MAX_LOGICAL_CLIENTS}")
        if not isinstance(self.data.partition, str) or self.data.partition not in {
            "iid",
            "dirichlet",
        }:
            raise ValueError("data.partition must be 'iid' or 'dirichlet'")
        _require_finite_number(self.data.dirichlet_alpha, "data.dirichlet_alpha")
        if self.data.dirichlet_alpha <= 0:
            raise ValueError("data.dirichlet_alpha must be positive")
        _require_integer(self.data.validation_size, "data.validation_size")
        if self.data.validation_size <= 0:
            raise ValueError("data.validation_size must be positive")
        for field_name, value in (
            ("train_subset_size", self.data.train_subset_size),
            ("test_subset_size", self.data.test_subset_size),
        ):
            if value is not None:
                _require_integer(value, f"data.{field_name}")
                if value <= 0:
                    raise ValueError(f"data.{field_name} must be positive when provided")
        _require_integer(self.data.min_client_samples, "data.min_client_samples")
        if self.data.min_client_samples <= 0:
            raise ValueError("data.min_client_samples must be positive")

        _require_integer(self.training.rounds, "training.rounds")
        if self.training.rounds <= 0:
            raise ValueError("training.rounds must be positive")
        _require_finite_number(self.training.client_fraction, "training.client_fraction")
        if not 0 < self.training.client_fraction <= 1:
            raise ValueError("training.client_fraction must be in (0, 1]")
        _require_integer(self.training.local_epochs, "training.local_epochs")
        if self.training.local_epochs <= 0:
            raise ValueError("training.local_epochs must be positive")
        _require_integer(self.training.batch_size, "training.batch_size")
        if self.training.batch_size <= 0:
            raise ValueError("training.batch_size must be positive")
        _require_finite_number(self.training.learning_rate, "training.learning_rate")
        if self.training.learning_rate <= 0:
            raise ValueError("training.learning_rate must be positive")

        if not isinstance(self.aggregation.method, str) or self.aggregation.method not in {
            "fedavg",
            "coordinate_median",
            "trimmed_mean",
            "tdaw",
        }:
            raise ValueError("unsupported aggregation.method")
        _require_finite_number(self.aggregation.trim_fraction, "aggregation.trim_fraction")
        if not 0 <= self.aggregation.trim_fraction < 0.5:
            raise ValueError("aggregation.trim_fraction must be in [0, 0.5)")
        _require_boolean(self.aggregation.server_validation, "aggregation.server_validation")
        _require_finite_number(
            self.aggregation.low_weight_threshold,
            "aggregation.low_weight_threshold",
        )
        if not 0 <= self.aggregation.low_weight_threshold <= 1:
            raise ValueError("aggregation.low_weight_threshold must be in [0, 1]")
        if not isinstance(self.aggregation.tdaw, dict):
            raise ValueError("aggregation.tdaw must be an object")
        variant = self.aggregation.tdaw_variant
        if self.aggregation.method == "tdaw":
            if not isinstance(variant, str) or variant not in {
                "full",
                "fingerprint_only",
                "temporal_ema",
            }:
                raise ValueError(
                    "aggregation.tdaw_variant must be 'full', 'fingerprint_only', or "
                    "'temporal_ema' when aggregation.method='tdaw'"
                )
            if variant == "fingerprint_only":
                self._validate_history_ablation(variant, expected_rho=0.0)
            elif variant == "temporal_ema":
                self._validate_history_ablation(variant, expected_rho=None)
        elif variant is not None:
            raise ValueError("aggregation.tdaw_variant is only valid for aggregation.method='tdaw'")

        if not isinstance(self.attack.kind, str) or self.attack.kind not in {
            "none",
            "sign_flip",
            "scaling",
            "gaussian",
            "label_flip",
        }:
            raise ValueError("unsupported attack.kind")
        _require_finite_number(self.attack.fraction, "attack.fraction")
        if not 0 <= self.attack.fraction < 1:
            raise ValueError("attack.fraction must be in [0, 1)")
        _require_finite_number(self.attack.scale, "attack.scale")
        if self.attack.scale <= 0:
            raise ValueError("attack.scale must be positive")
        _require_finite_number(self.attack.gaussian_std, "attack.gaussian_std")
        if self.attack.gaussian_std <= 0:
            raise ValueError("attack.gaussian_std must be positive")
        _require_integer(self.attack.label_shift, "attack.label_shift")
        _require_integer(self.attack.start_round, "attack.start_round")
        if self.attack.start_round < 1:
            raise ValueError("attack.start_round is 1-indexed and must be positive")
        _require_integer(self.attack.period, "attack.period")
        _require_integer(self.attack.active_rounds, "attack.active_rounds")
        if self.attack.period <= 0 or not 0 <= self.attack.active_rounds <= self.attack.period:
            raise ValueError("attack active_rounds must be in [0, period]")

        if not isinstance(self.execution.mode, str) or self.execution.mode not in {
            "local-research",
            "flower-visible",
            "flower-secaggplus",
        }:
            raise ValueError("unsupported execution.mode")
        if (
            self.execution.mode in {"flower-visible", "flower-secaggplus"}
            and self.data.num_clients > FLOWER_NODE_CAPACITY
        ):
            raise ValueError(f"Flower modes support at most {FLOWER_NODE_CAPACITY} logical clients")
        _require_nonempty_string(self.execution.device, "execution.device")
        _require_boolean(
            self.execution.allow_python_fallback,
            "execution.allow_python_fallback",
        )
        _require_boolean(self.execution.emit_stdout_events, "execution.emit_stdout_events")

        if self.execution.mode == "flower-secaggplus":
            if self.aggregation.method != "fedavg":
                raise ValueError("flower-secaggplus requires aggregation.method='fedavg'")
            if self.aggregation.tdaw_variant is not None:
                raise ValueError("flower-secaggplus requires aggregation.tdaw_variant=null")
            if self.aggregation.server_validation:
                raise ValueError("flower-secaggplus requires aggregation.server_validation=false")
            if self.secaggplus is None:
                raise ValueError("flower-secaggplus requires a top-level secaggplus section")
            self._validate_secaggplus(self.secaggplus)
        elif self.secaggplus is not None:
            raise ValueError(
                "secaggplus configuration is only valid for execution.mode='flower-secaggplus'"
            )

    def _validate_secaggplus(self, config: SecAggPlusConfig) -> None:
        if self.clients_per_round < 3:
            raise ValueError("flower-secaggplus requires at least 3 clients per round")
        _require_integer(config.num_shares, "secaggplus.num_shares")
        if config.num_shares < 3:
            raise ValueError("secaggplus.num_shares must be at least 3")
        if config.num_shares > self.clients_per_round:
            raise ValueError("secaggplus.num_shares cannot exceed the configured clients per round")
        if config.num_shares < self.clients_per_round and config.num_shares & 1 == 0:
            raise ValueError(
                "secaggplus.num_shares must be odd when below the configured clients per round"
            )
        _require_integer(
            config.reconstruction_threshold,
            "secaggplus.reconstruction_threshold",
        )
        if config.reconstruction_threshold < 2:
            raise ValueError("secaggplus.reconstruction_threshold must be at least 2")
        if config.reconstruction_threshold >= config.num_shares:
            raise ValueError(
                "secaggplus.reconstruction_threshold must be less than secaggplus.num_shares"
            )

        for field_name, value in (
            ("max_weight", config.max_weight),
            ("clipping_range", config.clipping_range),
            ("timeout_seconds", config.timeout_seconds),
        ):
            _require_finite_number(value, f"secaggplus.{field_name}")
            if value <= 0:
                raise ValueError(f"secaggplus.{field_name} must be positive")

        _require_integer(config.quantization_range, "secaggplus.quantization_range")
        if config.quantization_range <= 0:
            raise ValueError("secaggplus.quantization_range must be positive")
        _require_integer(config.modulus_range, "secaggplus.modulus_range")
        if config.modulus_range <= config.quantization_range:
            raise ValueError("secaggplus.modulus_range must exceed secaggplus.quantization_range")
        if config.modulus_range > 2**32 or config.modulus_range.bit_count() != 1:
            raise ValueError("secaggplus.modulus_range must be a power of two no larger than 2**32")
        if self.clients_per_round * config.quantization_range >= config.modulus_range:
            raise ValueError(
                "clients_per_round times secaggplus.quantization_range must be less than "
                "secaggplus.modulus_range"
            )

    def _validate_history_ablation(self, variant: str, *, expected_rho: float | None) -> None:
        tdaw = self.aggregation.tdaw
        zero_fields = (
            ("scoring", "temporal_weight"),
            ("temporal", "worsening_penalty"),
            ("temporal", "recovery_bonus"),
        )
        for section, key in zero_fields:
            value = _required_tdaw_number(tdaw, section, key, variant)
            if value != 0.0:
                raise ValueError(
                    f"aggregation.tdaw.{section}.{key} must be 0 for "
                    f"aggregation.tdaw_variant='{variant}'"
                )

        min_rounds = _required_tdaw_integer(
            tdaw,
            "scoring",
            "min_rounds_before_soft_reject",
            variant,
        )
        if min_rounds != 0:
            raise ValueError(
                "aggregation.tdaw.scoring.min_rounds_before_soft_reject must be 0 for "
                f"aggregation.tdaw_variant='{variant}'"
            )

        rho = _required_tdaw_number(tdaw, "temporal", "rho", variant)
        if expected_rho is not None:
            if rho != expected_rho:
                raise ValueError(
                    "aggregation.tdaw.temporal.rho must be 0 for "
                    "aggregation.tdaw_variant='fingerprint_only'"
                )
        elif not 0 < rho <= 1:
            raise ValueError(
                "aggregation.tdaw.temporal.rho must be in (0, 1] for "
                "aggregation.tdaw_variant='temporal_ema'"
            )

    @property
    def clients_per_round(self) -> int:
        requested = math.ceil(self.training.client_fraction * self.data.num_clients)
        return max(2, min(self.data.num_clients, requested))

    def to_dict(self) -> dict[str, Any]:
        value = asdict(self)
        if self.secaggplus is None:
            del value["secaggplus"]
        else:
            value["aggregation"].pop("low_weight_threshold")
            value["aggregation"].pop("tdaw")
        return value


def _section_mapping(raw: dict[str, Any], section: str, config_type: type[Any]) -> dict[str, Any]:
    value = raw.get(section, {})
    if not isinstance(value, dict):
        raise ValueError(f"{section} must be an object")
    _reject_unknown_keys(value, {item.name for item in fields(config_type)}, section)
    return value


def _optional_section_mapping(
    raw: dict[str, Any], section: str, config_type: type[Any]
) -> dict[str, Any] | None:
    if section not in raw:
        return None
    return _section_mapping(raw, section, config_type)


def _reject_unknown_keys(raw: dict[str, Any], allowed: set[str], path: str) -> None:
    unknown = set(raw) - allowed
    if unknown:
        rendered = ", ".join(sorted(repr(key) for key in unknown))
        raise ValueError(f"{path} contains unknown key(s): {rendered}")


def _require_nonempty_string(value: object, path: str) -> None:
    if not isinstance(value, str) or not value.strip():
        raise ValueError(f"{path} must be a non-empty string")


def _require_integer(value: object, path: str) -> None:
    if isinstance(value, bool) or not isinstance(value, int):
        raise ValueError(f"{path} must be an integer")


def _require_finite_number(value: object, path: str) -> None:
    if isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(value):
        raise ValueError(f"{path} must be a finite number")


def _require_boolean(value: object, path: str) -> None:
    if not isinstance(value, bool):
        raise ValueError(f"{path} must be a boolean")


def _required_tdaw_number(tdaw: dict[str, Any], section: str, key: str, variant: str) -> float:
    path = f"aggregation.tdaw.{section}.{key}"
    section_value = tdaw.get(section)
    if not isinstance(section_value, dict) or key not in section_value:
        raise ValueError(f"{path} is required for aggregation.tdaw_variant='{variant}'")
    value = section_value[key]
    if isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(value):
        raise ValueError(f"{path} must be a finite number")
    return float(value)


def _required_tdaw_integer(tdaw: dict[str, Any], section: str, key: str, variant: str) -> int:
    path = f"aggregation.tdaw.{section}.{key}"
    section_value = tdaw.get(section)
    if not isinstance(section_value, dict) or key not in section_value:
        raise ValueError(f"{path} is required for aggregation.tdaw_variant='{variant}'")
    value = section_value[key]
    if isinstance(value, bool) or not isinstance(value, int):
        raise ValueError(f"{path} must be an integer")
    return int(value)
