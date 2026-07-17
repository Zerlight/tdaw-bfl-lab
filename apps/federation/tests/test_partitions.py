from __future__ import annotations

import numpy as np

from tdaw_fl.data import partition_indices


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
    _assert_partition_integrity(parts, indices)
    assert min(len(part) for part in parts) >= 60
