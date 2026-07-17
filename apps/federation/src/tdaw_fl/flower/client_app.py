"""Flower ClientApp placeholder.

P1 implementation rule: reuse `tdaw_fl.model.train_local` and attack injection;
do not create a second training implementation.
"""

from __future__ import annotations


def build_client_app() -> object:
    raise NotImplementedError(
        "Flower ClientApp is staged. Complete the local simulator and then port a current "
        "official Flower PyTorch quickstart as described in TASKS.md."
    )
