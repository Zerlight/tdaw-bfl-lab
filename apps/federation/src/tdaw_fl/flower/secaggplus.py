"""Flower SecAgg+ comparison placeholder.

In this mode the server cannot run the default per-client fingerprinting and
weighting rule because individual updates are hidden. The future implementation
must report this loss of observability explicitly.
"""

from __future__ import annotations


def build_secaggplus_profile() -> object:
    raise NotImplementedError("SecAgg+ aggregate-only comparison is a P2 task")
