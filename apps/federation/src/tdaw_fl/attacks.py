"""Deterministic attack injection for workshop experiments."""

from __future__ import annotations

from collections.abc import Sequence, Sized
from typing import Any, cast

import numpy as np
from torch.utils.data import Dataset

from .config import AttackConfig


def select_malicious_clients(client_ids: Sequence[str], fraction: float, seed: int) -> set[str]:
    count = int(np.floor(len(client_ids) * fraction))
    if count == 0:
        return set()
    rng = np.random.default_rng(seed)
    selected = rng.permutation(np.asarray(client_ids))[:count]
    return {str(client_id) for client_id in selected.tolist()}


def attack_is_active(config: AttackConfig, round_number: int) -> bool:
    if config.kind == "none" or round_number < config.start_round:
        return False
    offset = round_number - config.start_round
    return offset % config.period < config.active_rounds


def apply_update_attack(
    update: np.ndarray,
    config: AttackConfig,
    rng: np.random.Generator,
) -> np.ndarray:
    update = np.ascontiguousarray(update, dtype=np.float64)
    match config.kind:
        case "none" | "label_flip":
            return update.copy()
        case "sign_flip":
            if not np.isfinite(config.scale) or config.scale <= 0:
                raise ValueError("sign-flip scale must be finite and positive")
            return np.ascontiguousarray(-config.scale * update)
        case "scaling":
            if not np.isfinite(config.scale) or config.scale <= 0:
                raise ValueError("scaling attack scale must be finite and positive")
            return np.ascontiguousarray(config.scale * update)
        case "gaussian":
            scale = config.gaussian_std
            if not np.isfinite(scale) or scale <= 0:
                raise ValueError("gaussian_std must be finite and positive")
            return np.ascontiguousarray(rng.normal(0.0, scale, size=update.shape))
        case _:
            raise ValueError(f"unsupported update attack: {config.kind}")


class LabelFlipDataset(Dataset[tuple[Any, int]]):
    """Dataset view that shifts labels modulo 10 without changing images."""

    def __init__(self, source: Dataset[tuple[Any, int]], shift: int) -> None:
        self.source = source
        self.shift = shift % 10

    def __len__(self) -> int:
        return len(cast(Sized, self.source))

    def __getitem__(self, index: int) -> tuple[Any, int]:
        image, target = self.source[index]
        return image, (int(target) + self.shift) % 10
