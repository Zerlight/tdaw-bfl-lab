from __future__ import annotations

import numpy as np
import pytest

from tdaw_fl.attacks import apply_update_attack, attack_is_active, select_malicious_clients
from tdaw_fl.config import AttackConfig


def test_malicious_selection_is_deterministic() -> None:
    client_ids = [f"client-{index}" for index in range(10)]
    zero_percent = select_malicious_clients(client_ids, 0.0, 42)
    twenty_percent = select_malicious_clients(client_ids, 0.2, 42)
    forty_percent = select_malicious_clients(client_ids, 0.4, 42)

    assert zero_percent == set()
    assert twenty_percent == select_malicious_clients(client_ids, 0.2, 42)
    assert forty_percent == select_malicious_clients(client_ids, 0.4, 42)
    assert len(twenty_percent) == 2
    assert len(forty_percent) == 4
    assert twenty_percent < forty_percent


def test_sign_flip_attack() -> None:
    update = np.asarray([1.0, -2.0], dtype=np.float64)
    attacked = apply_update_attack(
        update,
        AttackConfig(kind="sign_flip", scale=3.0),
        np.random.default_rng(7),
    )
    np.testing.assert_allclose(attacked, np.asarray([-3.0, 6.0]))


def test_update_attacks_reject_invalid_scales() -> None:
    update = np.asarray([1.0, -2.0], dtype=np.float64)

    with pytest.raises(ValueError, match="sign-flip scale must be finite and positive"):
        apply_update_attack(
            update,
            AttackConfig(kind="sign_flip", scale=float("inf")),
            np.random.default_rng(7),
        )
    with pytest.raises(ValueError, match="gaussian_std must be finite and positive"):
        apply_update_attack(
            update,
            AttackConfig(kind="gaussian", gaussian_std=0.0),
            np.random.default_rng(7),
        )


def test_on_off_schedule() -> None:
    config = AttackConfig(kind="sign_flip", start_round=3, period=4, active_rounds=2)
    active = [attack_is_active(config, round_number) for round_number in range(1, 10)]
    assert active == [False, False, True, True, False, False, True, True, False]
