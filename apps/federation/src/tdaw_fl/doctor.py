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
        payload_json, aggregate = tdaw_py.decide_and_aggregate(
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
        honest_weight = sum(
            float(item["normalized_weight"])
            for item in decisions
            if item["client_id"].startswith("honest")
        )
        return {
            "ok": bool(np.isfinite(aggregate).all())
            and honest_weight > float(attacker["normalized_weight"]),
            "core_version": tdaw_py.core_version(),
            "aggregate_shape": list(np.asarray(aggregate).shape),
            "attacker_weight": attacker["normalized_weight"],
            "honest_weight_total": honest_weight,
        }
    except Exception as error:  # noqa: BLE001 - diagnostic report must include the root cause
        return {"ok": False, "error": f"{type(error).__name__}: {error}"}


def build_report() -> dict[str, Any]:
    imports: dict[str, Any] = {}
    for module_name in ["flwr", "numpy", "torch", "torchvision"]:
        try:
            importlib.import_module(module_name)
            imports[module_name] = {"ok": True, "version": _package_version(module_name)}
        except Exception as error:  # noqa: BLE001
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
