from __future__ import annotations

import numpy as np
import torch
from torch.utils.data import TensorDataset

from tdaw_fl.model import build_model, load_model_vector, model_vector, train_local


def test_model_vector_round_trip() -> None:
    model = build_model(16)
    vector = model_vector(model)
    replacement = np.zeros_like(vector)
    load_model_vector(model, replacement, torch.device("cpu"))
    np.testing.assert_allclose(model_vector(model), replacement)


def test_local_training_returns_finite_delta() -> None:
    generator = torch.Generator().manual_seed(1)
    images = torch.rand((32, 1, 28, 28), generator=generator)
    labels = torch.arange(32) % 10
    dataset = TensorDataset(images, labels)
    model = build_model(16)
    delta, metrics = train_local(
        model,
        dataset,
        device=torch.device("cpu"),
        epochs=1,
        batch_size=8,
        learning_rate=0.01,
        seed=3,
    )
    assert delta.shape == model_vector(model).shape
    assert np.isfinite(delta).all()
    assert np.linalg.norm(delta) > 0
    assert metrics.examples == 32
