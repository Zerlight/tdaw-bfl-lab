"""MNIST loading and deterministic client partitioning."""

from __future__ import annotations

import hashlib
import json
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import numpy as np
from torch import Tensor
from torch.utils.data import Dataset, Subset
from torchvision import datasets, transforms

from .config import DataConfig
from .seeding import derived_seed


@dataclass(frozen=True)
class DatasetBundle:
    clients: dict[str, Dataset[tuple[Tensor, int]]]
    validation: Dataset[tuple[Tensor, int]]
    test: Dataset[tuple[Tensor, int]]
    manifest: dict[str, Any]


def load_mnist_bundle(config: DataConfig, seed: int) -> DatasetBundle:
    root = Path(config.root)
    transform = transforms.ToTensor()
    train = datasets.MNIST(root=root, train=True, download=True, transform=transform)
    test = datasets.MNIST(root=root, train=False, download=True, transform=transform)

    split_seed = derived_seed(seed, "mnist-train-validation-split")
    partition_seed = derived_seed(seed, "mnist-client-partition")
    test_subset_seed = derived_seed(seed, "mnist-test-subset")
    rng = np.random.default_rng(split_seed)
    all_train_indices = np.arange(len(train), dtype=np.int64)
    rng.shuffle(all_train_indices)
    if config.train_subset_size is not None:
        required = config.validation_size + config.train_subset_size
        if required > len(all_train_indices):
            raise ValueError("validation_size + train_subset_size exceeds MNIST training size")
        all_train_indices = all_train_indices[:required]
    if config.validation_size >= len(all_train_indices):
        raise ValueError("validation_size leaves no client training examples")

    validation_indices = all_train_indices[: config.validation_size]
    client_pool_indices = all_train_indices[config.validation_size :]
    labels = np.asarray(train.targets, dtype=np.int64)[client_pool_indices]
    partitions = partition_indices(
        client_pool_indices,
        labels,
        num_clients=config.num_clients,
        method=config.partition,
        dirichlet_alpha=config.dirichlet_alpha,
        min_client_samples=config.min_client_samples,
        seed=partition_seed,
    )

    clients: dict[str, Dataset[tuple[Tensor, int]]] = {}
    client_manifest: dict[str, Any] = {}
    train_targets = np.asarray(train.targets, dtype=np.int64)
    for index, indices in enumerate(partitions):
        client_id = f"client-{index:02d}"
        clients[client_id] = Subset(train, [int(value) for value in indices])
        histogram = _label_histogram(train_targets, indices)
        client_manifest[client_id] = {
            "sample_count": len(indices),
            "label_histogram": histogram,
            "indices_sha256": _hash_indices(indices),
        }

    test_indices = np.arange(len(test), dtype=np.int64)
    if config.test_subset_size is not None:
        test_rng = np.random.default_rng(test_subset_seed)
        test_rng.shuffle(test_indices)
        test_indices = test_indices[: config.test_subset_size]

    manifest_without_hash = {
        "schema_version": "1.0.0",
        "dataset": "MNIST",
        "seed": seed,
        "seed_streams": {
            "train_validation_split": split_seed,
            "client_partition": partition_seed,
            "test_subset": test_subset_seed,
        },
        "partition": config.partition,
        "dirichlet_alpha": config.dirichlet_alpha,
        "validation_size": len(validation_indices),
        "validation_indices_sha256": _hash_indices(validation_indices),
        "validation_label_histogram": _label_histogram(train_targets, validation_indices),
        "client_pool_size": len(client_pool_indices),
        "client_pool_indices_sha256": _hash_indices(client_pool_indices),
        "test_size": len(test_indices),
        "test_indices_sha256": _hash_indices(test_indices),
        "clients": client_manifest,
    }
    manifest = dict(manifest_without_hash)
    manifest["manifest_sha256"] = hashlib.sha256(
        json.dumps(manifest_without_hash, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()
    return DatasetBundle(
        clients=clients,
        validation=Subset(train, [int(value) for value in validation_indices]),
        test=Subset(test, [int(value) for value in test_indices]),
        manifest=manifest,
    )


def partition_indices(
    indices: np.ndarray,
    labels: np.ndarray,
    *,
    num_clients: int,
    method: str,
    dirichlet_alpha: float,
    min_client_samples: int,
    seed: int,
) -> list[np.ndarray]:
    if indices.ndim != 1 or labels.ndim != 1 or len(indices) != len(labels):
        raise ValueError("indices and labels must be one-dimensional and equal length")
    if len(indices) < num_clients * min_client_samples:
        raise ValueError("not enough samples to satisfy min_client_samples")
    rng = np.random.default_rng(seed)

    if method == "iid":
        shuffled = indices.copy()
        rng.shuffle(shuffled)
        return [np.asarray(part, dtype=np.int64) for part in np.array_split(shuffled, num_clients)]
    if method != "dirichlet":
        raise ValueError(f"unsupported partition method: {method}")

    client_lists: list[list[int]] = [[] for _ in range(num_clients)]
    for label in sorted(np.unique(labels).tolist()):
        label_indices = indices[labels == label].copy()
        rng.shuffle(label_indices)
        proportions = rng.dirichlet(np.full(num_clients, dirichlet_alpha, dtype=np.float64))
        cut_points = (np.cumsum(proportions)[:-1] * len(label_indices)).astype(int)
        for client_index, part in enumerate(np.split(label_indices, cut_points)):
            client_lists[client_index].extend(int(value) for value in part)

    _repair_small_partitions(client_lists, min_client_samples, rng)
    result = []
    for values in client_lists:
        array = np.asarray(values, dtype=np.int64)
        rng.shuffle(array)
        result.append(array)
    return result


def _repair_small_partitions(
    client_lists: list[list[int]], min_client_samples: int, rng: np.random.Generator
) -> None:
    while True:
        smallest_index = min(range(len(client_lists)), key=lambda index: len(client_lists[index]))
        if len(client_lists[smallest_index]) >= min_client_samples:
            return
        largest_index = max(range(len(client_lists)), key=lambda index: len(client_lists[index]))
        transferable = len(client_lists[largest_index]) - min_client_samples
        if transferable <= 0:
            raise ValueError("unable to repair Dirichlet partitions to minimum size")
        rng.shuffle(client_lists[largest_index])
        client_lists[smallest_index].append(client_lists[largest_index].pop())


def _hash_indices(indices: np.ndarray) -> str:
    normalized = np.ascontiguousarray(indices, dtype=np.int64)
    return hashlib.sha256(normalized.tobytes()).hexdigest()


def _label_histogram(labels: np.ndarray, indices: np.ndarray) -> list[int]:
    return np.bincount(labels[indices], minlength=10).astype(int).tolist()
