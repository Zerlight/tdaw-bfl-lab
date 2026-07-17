"""Stable named seed derivation for independent experiment random streams."""

from __future__ import annotations

import hashlib


def derived_seed(base_seed: int, *parts: object) -> int:
    """Derive a stable NumPy/PyTorch-compatible seed from a run seed and purpose."""
    material = ":".join([str(base_seed), *(str(part) for part in parts)]).encode()
    return int.from_bytes(hashlib.sha256(material).digest()[:8], "little") % (2**32)
