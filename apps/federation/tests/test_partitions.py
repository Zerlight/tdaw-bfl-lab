from __future__ import annotations

import numpy as np
import torch
from torch import Tensor
from torch.utils.data import Subset

from tdaw_fl.config import DataConfig
from tdaw_fl.data import load_mnist_bundle, partition_indices


def _assert_partition_integrity(parts: list[np.ndarray], expected: np.ndarray) -> None:
    concatenated = np.concatenate(parts)
    assert len(concatenated) == len(expected)
    assert len(np.unique(concatenated)) == len(expected)
    np.testing.assert_array_equal(np.sort(concatenated), np.sort(expected))


def test_iid_partition_is_reproducible_and_complete() -> None:
    indices = np.arange(1000, dtype=np.int64)
    labels = indices % 10
    first = partition_indices(
        indices,
        labels,
        num_clients=10,
        method="iid",
        dirichlet_alpha=1.0,
        min_client_samples=50,
        seed=9,
    )
    second = partition_indices(
        indices,
        labels,
        num_clients=10,
        method="iid",
        dirichlet_alpha=1.0,
        min_client_samples=50,
        seed=9,
    )
    _assert_partition_integrity(first, indices)
    for left, right in zip(first, second, strict=True):
        np.testing.assert_array_equal(left, right)


def test_dirichlet_partition_respects_minimum_size() -> None:
    indices = np.arange(2000, dtype=np.int64)
    labels = indices % 10
    parts = partition_indices(
        indices,
        labels,
        num_clients=10,
        method="dirichlet",
        dirichlet_alpha=0.3,
        min_client_samples=60,
        seed=11,
    )
    repeated = partition_indices(
        indices,
        labels,
        num_clients=10,
        method="dirichlet",
        dirichlet_alpha=0.3,
        min_client_samples=60,
        seed=11,
    )
    _assert_partition_integrity(parts, indices)
    assert min(len(part) for part in parts) >= 60
    for left, right in zip(parts, repeated, strict=True):
        np.testing.assert_array_equal(left, right)


class _FakeMnist:
    def __init__(self, *, train: bool, **_kwargs: object) -> None:
        self.targets = torch.arange(80 if train else 20) % 10

    def __len__(self) -> int:
        return int(self.targets.numel())

    def __getitem__(self, index: int) -> tuple[Tensor, int]:
        return torch.zeros((1, 28, 28)), int(self.targets[index])


def test_mnist_manifest_records_deterministic_calibration_class_balance(monkeypatch) -> None:
    monkeypatch.setattr("tdaw_fl.data.datasets.MNIST", _FakeMnist)
    config = DataConfig(
        root="unused",
        num_clients=2,
        validation_size=10,
        train_subset_size=40,
        test_subset_size=10,
        min_client_samples=10,
    )

    first = load_mnist_bundle(config, seed=123)
    second = load_mnist_bundle(config, seed=123)
    validation = first.validation
    assert isinstance(validation, Subset)
    validation_indices = np.asarray(validation.indices, dtype=np.int64)
    expected = np.bincount(
        np.asarray(validation.dataset.targets)[validation_indices],
        minlength=10,
    ).tolist()

    assert first.manifest == second.manifest
    assert first.manifest["validation_label_histogram"] == expected
    assert sum(first.manifest["validation_label_histogram"]) == config.validation_size
    assert set(first.manifest["seed_streams"]) == {
        "train_validation_split",
        "client_partition",
        "test_subset",
    }
