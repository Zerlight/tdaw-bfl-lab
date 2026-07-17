"""Small MNIST model and deterministic local training helpers."""

from __future__ import annotations

import copy
import time
from dataclasses import dataclass
from typing import cast

import numpy as np
import torch
from torch import Tensor, nn
from torch.nn.utils import parameters_to_vector, vector_to_parameters
from torch.utils.data import DataLoader, Dataset


class MnistMLP(nn.Module):
    """Default workshop model: 784 -> hidden -> 10."""

    def __init__(self, hidden_dim: int = 128) -> None:
        super().__init__()
        self.network = nn.Sequential(
            nn.Flatten(),
            nn.Linear(28 * 28, hidden_dim),
            nn.ReLU(),
            nn.Linear(hidden_dim, 10),
        )

    def forward(self, inputs: Tensor) -> Tensor:
        return cast(Tensor, self.network(inputs))


@dataclass(frozen=True)
class TrainMetrics:
    loss: float
    examples: int
    duration_ms: float


@dataclass(frozen=True)
class EvalMetrics:
    loss: float
    accuracy: float
    examples: int
    duration_ms: float


def build_model(hidden_dim: int) -> MnistMLP:
    return MnistMLP(hidden_dim=hidden_dim)


def clone_model(model: nn.Module) -> nn.Module:
    return copy.deepcopy(model)


def model_vector(model: nn.Module) -> np.ndarray:
    tensor = parameters_to_vector(model.parameters()).detach().cpu().to(dtype=torch.float64)
    return np.ascontiguousarray(tensor.numpy())


def load_model_vector(model: nn.Module, vector: np.ndarray, device: torch.device) -> None:
    expected = sum(parameter.numel() for parameter in model.parameters())
    if vector.ndim != 1 or vector.size != expected:
        raise ValueError(
            f"model vector dimension mismatch: expected {expected}, got {vector.shape}"
        )
    tensor = torch.from_numpy(np.ascontiguousarray(vector)).to(device=device, dtype=torch.float32)
    vector_to_parameters(tensor, model.parameters())


def train_local(
    base_model: nn.Module,
    dataset: Dataset[tuple[Tensor, int]],
    *,
    device: torch.device,
    epochs: int,
    batch_size: int,
    learning_rate: float,
    seed: int,
) -> tuple[np.ndarray, TrainMetrics]:
    model = clone_model(base_model).to(device)
    model.train()
    initial = model_vector(model)
    generator = torch.Generator().manual_seed(seed)
    loader = DataLoader(
        dataset,
        batch_size=batch_size,
        shuffle=True,
        generator=generator,
        num_workers=0,
    )
    optimizer = torch.optim.SGD(model.parameters(), lr=learning_rate)
    criterion = nn.CrossEntropyLoss()
    total_loss = 0.0
    total_examples = 0
    started = time.perf_counter()
    for _ in range(epochs):
        for inputs, targets in loader:
            inputs = inputs.to(device)
            targets = targets.to(device)
            optimizer.zero_grad(set_to_none=True)
            logits = model(inputs)
            loss = criterion(logits, targets)
            loss.backward()
            optimizer.step()
            batch_examples = int(targets.numel())
            total_loss += float(loss.detach().cpu()) * batch_examples
            total_examples += batch_examples
    duration_ms = (time.perf_counter() - started) * 1000.0
    updated = model_vector(model)
    delta = np.ascontiguousarray(updated - initial, dtype=np.float64)
    average_loss = total_loss / max(total_examples, 1)
    return delta, TrainMetrics(average_loss, total_examples, duration_ms)


def evaluate(
    model: nn.Module,
    dataset: Dataset[tuple[Tensor, int]],
    *,
    device: torch.device,
    batch_size: int,
) -> EvalMetrics:
    evaluated = clone_model(model).to(device)
    evaluated.eval()
    loader = DataLoader(dataset, batch_size=batch_size, shuffle=False, num_workers=0)
    criterion = nn.CrossEntropyLoss(reduction="sum")
    total_loss = 0.0
    total_correct = 0
    total_examples = 0
    started = time.perf_counter()
    with torch.inference_mode():
        for inputs, targets in loader:
            inputs = inputs.to(device)
            targets = targets.to(device)
            logits = evaluated(inputs)
            total_loss += float(criterion(logits, targets).detach().cpu())
            total_correct += int((logits.argmax(dim=1) == targets).sum().detach().cpu())
            total_examples += int(targets.numel())
    duration_ms = (time.perf_counter() - started) * 1000.0
    return EvalMetrics(
        loss=total_loss / max(total_examples, 1),
        accuracy=total_correct / max(total_examples, 1),
        examples=total_examples,
        duration_ms=duration_ms,
    )


def evaluate_vector(
    base_model: nn.Module,
    vector: np.ndarray,
    dataset: Dataset[tuple[Tensor, int]],
    *,
    device: torch.device,
    batch_size: int,
) -> EvalMetrics:
    candidate = clone_model(base_model).to(device)
    load_model_vector(candidate, vector, device)
    return evaluate(candidate, dataset, device=device, batch_size=batch_size)
