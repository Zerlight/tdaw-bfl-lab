"""Versioned JSONL event writing and reproducibility metadata."""

from __future__ import annotations

import hashlib
import importlib
import importlib.metadata
import json
import os
import platform
import re
import subprocess
import sys
import uuid
from dataclasses import dataclass
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

import numpy as np

_REPO_ROOT = Path(__file__).resolve().parents[4]
_GIT_COMMIT_ENV = "TDAW_GIT_COMMIT"
_GIT_DIRTY_ENV = "TDAW_GIT_DIRTY"


@dataclass
class EventWriter:
    run_id: str
    run_dir: Path
    emit_stdout: bool = True
    allow_existing_dir: bool = False

    def __post_init__(self) -> None:
        self.run_dir.mkdir(parents=True, exist_ok=self.allow_existing_dir)
        self._events_path = self.run_dir / "events.jsonl"
        self._handle = self._events_path.open("x", encoding="utf-8", buffering=1)

    def close(self) -> None:
        self._handle.close()

    def emit(
        self, event_type: str, round_number: int | None, payload: dict[str, Any]
    ) -> dict[str, Any]:
        event = {
            "schema_version": "2.0.0",
            "event_id": str(uuid.uuid4()),
            "run_id": self.run_id,
            "timestamp_utc": datetime.now(UTC).isoformat().replace("+00:00", "Z"),
            "event_type": event_type,
            "round": round_number,
            "payload": to_jsonable(payload),
        }
        line = json.dumps(event, sort_keys=True, separators=(",", ":"), allow_nan=False)
        self._handle.write(line + "\n")
        if self.emit_stdout:
            print(line, flush=True)
        return event


def write_json(path: Path, value: Any) -> None:
    path.write_text(
        json.dumps(to_jsonable(value), indent=2, sort_keys=True, allow_nan=False) + "\n",
        encoding="utf-8",
    )


def hash_json(value: Any) -> str:
    encoded = json.dumps(
        to_jsonable(value), sort_keys=True, separators=(",", ":"), allow_nan=False
    ).encode()
    return hashlib.sha256(encoded).hexdigest()


def environment_snapshot() -> dict[str, Any]:
    packages: dict[str, str | None] = {}
    for name in ["flwr", "numpy", "torch", "torchvision", "tdaw-fl"]:
        try:
            packages[name] = importlib.metadata.version(name)
        except importlib.metadata.PackageNotFoundError:
            packages[name] = None
    try:
        tdaw_py = importlib.import_module("tdaw_py")

        rust_extension = tdaw_py.core_version()
    except Exception as error:
        rust_extension = f"unavailable: {error}"
    return {
        "python": sys.version,
        "platform": platform.platform(),
        "machine": platform.machine(),
        "packages": packages,
        "tdaw_py": rust_extension,
        "git_commit": _git_commit(),
        "git_dirty": _git_dirty(),
    }


def to_jsonable(value: Any) -> Any:
    if isinstance(value, dict):
        return {str(key): to_jsonable(item) for key, item in value.items()}
    if isinstance(value, (list, tuple, set)):
        return [to_jsonable(item) for item in value]
    if isinstance(value, np.ndarray):
        return value.tolist()
    if isinstance(value, np.generic):
        return value.item()
    if isinstance(value, Path):
        return str(value)
    return value


def _git_commit() -> str:
    configured = os.environ.get(_GIT_COMMIT_ENV)
    if configured is not None:
        if re.fullmatch(r"[0-9a-f]{40}", configured) is None:
            raise RuntimeError(f"{_GIT_COMMIT_ENV} must be a 40-character lowercase Git commit")
        return configured
    return _git_output("rev-parse", "HEAD")


def _git_dirty() -> bool:
    configured = os.environ.get(_GIT_DIRTY_ENV)
    if configured is not None:
        if configured not in {"true", "false"}:
            raise RuntimeError(f"{_GIT_DIRTY_ENV} must be 'true' or 'false'")
        return configured == "true"
    return bool(_git_output("status", "--porcelain"))


def _git_output(*args: str) -> str:
    try:
        result = subprocess.run(
            ["git", "-C", str(_REPO_ROOT), *args],
            check=True,
            capture_output=True,
            text=True,
            timeout=2,
        )
    except (FileNotFoundError, subprocess.SubprocessError) as error:
        raise RuntimeError(f"unable to record Git provenance for {_REPO_ROOT}") from error
    output = result.stdout.strip()
    if not output and args == ("rev-parse", "HEAD"):
        raise RuntimeError(f"Git returned an empty commit for {_REPO_ROOT}")
    return output
