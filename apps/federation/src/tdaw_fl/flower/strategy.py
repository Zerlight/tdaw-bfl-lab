"""Design boundary for the future Flower visible-update strategy.

The strategy must receive individual client updates, derive stable client IDs,
call the Rust bridge, and publish the same `client_decision` and
`round_aggregated` fields as local mode. It must never claim compatibility with
secure aggregation while inspecting those updates.
"""

from __future__ import annotations


def build_visible_update_strategy() -> object:
    raise NotImplementedError("Visible-update Flower strategy is a P1 task")
