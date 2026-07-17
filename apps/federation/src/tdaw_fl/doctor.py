"""Environment and Rust-bridge diagnostics for the workshop repository."""

from __future__ import annotations

import importlib
import importlib.metadata
import json
import platform
import sys
from typing import Any

import numpy as np


def _package_version(name: str) -> str | None:
    try:
        return importlib.metadata.version(name)
    except importlib.metadata.PackageNotFoundError:
        return None


def _bridge_check() -> dict[str, Any]:
    try:
        tdaw_py = importlib.import_module("tdaw_py")
        updates = np.asarray(
            [
                [1.0, 1.0, 1.0],
                [0.9, 1.0, 1.1],
                [-5.0, -5.0, -5.0],
            ],
            dtype=np.float64,
        )
        payload_json, aggregate, _output_json_serialization_us = tdaw_py.decide_and_aggregate(
            ["honest-a", "honest-b", "attacker"],
            updates,
            [100, 100, 100],
            np.asarray([1.0, 1.0, 1.0], dtype=np.float64),
            "{}",
            "{}",
            [-0.05, -0.04, 0.8],
            None,
        )
        payload = json.loads(payload_json)
        decisions = payload["outcome"]["decisions"]
        attacker = next(item for item in decisions if item["client_id"] == "attacker")
        honest_weights = [
            float(item["normalized_weight"])
            for item in decisions
            if item["client_id"].startswith("honest")
        ]
        attacker_weight = float(attacker["normalized_weight"])
        return {
            "ok": bool(np.isfinite(aggregate).all())
            and all(honest_weight > attacker_weight for honest_weight in honest_weights),
            "core_version": tdaw_py.core_version(),
            "aggregate_shape": list(np.asarray(aggregate).shape),
            "attacker_weight": attacker_weight,
            "honest_weight_total": sum(honest_weights),
            "honest_weight_min": min(honest_weights),
        }
    except Exception as error:
        return {"ok": False, "error": f"{type(error).__name__}: {error}"}


def build_report() -> dict[str, Any]:
    imports: dict[str, Any] = {}
    for module_name in ["flwr", "numpy", "ray", "torch", "torchvision"]:
        try:
            importlib.import_module(module_name)
            imports[module_name] = {"ok": True, "version": _package_version(module_name)}
        except Exception as error:
            imports[module_name] = {
                "ok": False,
                "version": _package_version(module_name),
                "error": f"{type(error).__name__}: {error}",
            }

    bridge = _bridge_check()
    return {
        "ok": all(item["ok"] for item in imports.values()) and bool(bridge["ok"]),
        "python": sys.version,
        "platform": platform.platform(),
        "imports": imports,
        "rust_bridge": bridge,
    }


def main() -> None:
    report = build_report()
    print(json.dumps(report, indent=2, sort_keys=True))
    if not report["ok"]:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
