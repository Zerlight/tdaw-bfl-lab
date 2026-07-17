"""Typed experiment configuration loading and validation."""

from __future__ import annotations

import json
import math
import tomllib
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Any, Self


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
class ExperimentConfig:
    run: RunConfig = field(default_factory=RunConfig)
    model: ModelConfig = field(default_factory=ModelConfig)
    data: DataConfig = field(default_factory=DataConfig)
    training: TrainingConfig = field(default_factory=TrainingConfig)
    aggregation: AggregationConfig = field(default_factory=AggregationConfig)
    attack: AttackConfig = field(default_factory=AttackConfig)
    execution: ExecutionConfig = field(default_factory=ExecutionConfig)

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
        config = cls(
            run=RunConfig(**raw.get("run", {})),
            model=ModelConfig(**raw.get("model", {})),
            data=DataConfig(**raw.get("data", {})),
            training=TrainingConfig(**raw.get("training", {})),
            aggregation=AggregationConfig(**raw.get("aggregation", {})),
            attack=AttackConfig(**raw.get("attack", {})),
            execution=ExecutionConfig(**raw.get("execution", {})),
        )
        config.validate()
        return config

    def validate(self) -> None:
        if not self.run.name.strip():
            raise ValueError("run.name must not be empty")
        if self.model.kind != "mlp_mnist":
            raise ValueError("only model.kind='mlp_mnist' is supported in the MVP")
        if self.model.hidden_dim <= 0:
            raise ValueError("model.hidden_dim must be positive")
        if self.data.num_clients < 2:
            raise ValueError("data.num_clients must be at least 2")
        if self.data.partition not in {"iid", "dirichlet"}:
            raise ValueError("data.partition must be 'iid' or 'dirichlet'")
        if self.data.partition == "dirichlet" and self.data.dirichlet_alpha <= 0:
            raise ValueError("data.dirichlet_alpha must be positive")
        if self.data.validation_size <= 0:
            raise ValueError("data.validation_size must be positive")
        if self.data.min_client_samples <= 0:
            raise ValueError("data.min_client_samples must be positive")
        if self.training.rounds <= 0 or self.training.local_epochs <= 0:
            raise ValueError("training.rounds and local_epochs must be positive")
        if self.training.batch_size <= 0 or self.training.learning_rate <= 0:
            raise ValueError("training.batch_size and learning_rate must be positive")
        if not 0 < self.training.client_fraction <= 1:
            raise ValueError("training.client_fraction must be in (0, 1]")
        if self.aggregation.method not in {
            "fedavg",
            "coordinate_median",
            "trimmed_mean",
            "tdaw",
        }:
            raise ValueError("unsupported aggregation.method")
        if not 0 <= self.aggregation.trim_fraction < 0.5:
            raise ValueError("aggregation.trim_fraction must be in [0, 0.5)")
        if self.attack.kind not in {
            "none",
            "sign_flip",
            "scaling",
            "gaussian",
            "label_flip",
        }:
            raise ValueError("unsupported attack.kind")
        if not 0 <= self.attack.fraction < 1:
            raise ValueError("attack.fraction must be in [0, 1)")
        if self.attack.start_round < 1:
            raise ValueError("attack.start_round is 1-indexed and must be positive")
        if self.attack.period <= 0 or not 0 <= self.attack.active_rounds <= self.attack.period:
            raise ValueError("attack active_rounds must be in [0, period]")
        if self.execution.mode not in {
            "local-research",
            "flower-visible",
            "flower-secaggplus",
        }:
            raise ValueError("unsupported execution.mode")

    @property
    def clients_per_round(self) -> int:
        requested = math.ceil(self.training.client_fraction * self.data.num_clients)
        return max(2, min(self.data.num_clients, requested))

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)
