"""Capture a sanitized, run-bindable Flower deployment evidence document."""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import Any

from scripts.flower_deployment_evidence import (
    PROFILE_PATHS,
    DeploymentEvidenceError,
    build_deployment_evidence,
)

REPO_ROOT = Path(__file__).resolve().parents[1]
COMPOSE_FILES = (
    "deploy/flower/compose.yaml",
    "deploy/flower/compose.auth.yaml",
)
PROCESS_COMPOSE_FILE = "deploy/flower/compose.process.yaml"


def capture_deployment(
    repo_root: Path,
    *,
    isolation_mode: str,
    topology_path: Path | None = None,
    transport_map_path: Path | None = None,
    output_path: Path | None = None,
    build_ms: float,
    startup_ms: float,
    readiness_ms: float,
) -> Path:
    """Capture the running Compose project and atomically publish sanitized evidence."""
    if isolation_mode not in PROFILE_PATHS:
        raise DeploymentEvidenceError(f"unsupported isolation mode: {isolation_mode!r}")
    topology_default, map_default, output_default = PROFILE_PATHS[isolation_mode]
    topology_file = _resolve(repo_root, topology_path or Path(topology_default))
    map_file = _resolve(repo_root, transport_map_path or Path(map_default))
    output_file = _resolve(repo_root, output_path or Path(output_default))
    topology_bytes, topology = _load_json_object(topology_file)
    map_bytes, transport_map = _load_json_object(map_file)

    compose_files = [*COMPOSE_FILES]
    if isolation_mode == "process":
        compose_files.append(PROCESS_COMPOSE_FILE)
    compose_args = [
        item for path in compose_files for item in ("-f", str(repo_root / path))
    ]
    environment = dict(os.environ)
    environment.setdefault(
        "TDAW_GIT_COMMIT", _run_text(["git", "rev-parse", "HEAD"], repo_root)
    )
    if "TDAW_GIT_DIRTY" not in environment:
        environment["TDAW_GIT_DIRTY"] = (
            "true"
            if _run_text(["git", "status", "--porcelain"], repo_root)
            else "false"
        )
    compose = _run_json(
        ["docker", "compose", *compose_args, "config", "--format", "json"],
        repo_root,
        environment,
    )
    image_inventory = _run_json(
        ["docker", "compose", *compose_args, "images", "--format", "json"],
        repo_root,
        environment,
    )
    if not isinstance(compose, dict):
        raise DeploymentEvidenceError(
            "docker compose config must return one JSON object"
        )
    if not isinstance(image_inventory, list) or any(
        not isinstance(item, dict) for item in image_inventory
    ):
        raise DeploymentEvidenceError(
            "docker compose images must return a JSON object array"
        )
    image_ids = sorted(
        {
            _nonempty_string(item.get("ID"), "images.ID")
            for item in image_inventory
            if isinstance(item, dict)
        }
    )
    if not image_ids:
        raise DeploymentEvidenceError(
            "docker compose images returned no running images"
        )
    image_inspections = _run_json(
        ["docker", "image", "inspect", *image_ids], repo_root, environment
    )
    if not isinstance(image_inspections, list) or any(
        not isinstance(item, dict) for item in image_inspections
    ):
        raise DeploymentEvidenceError(
            "docker image inspect must return a JSON object array"
        )

    evidence = build_deployment_evidence(
        compose,
        image_inventory,
        image_inspections,
        topology,
        transport_map,
        isolation_mode=isolation_mode,
        measurements_ms={
            "image_build": build_ms,
            "service_startup": startup_ms,
            "readiness": readiness_ms,
        },
        topology_bytes=topology_bytes,
        transport_map_bytes=map_bytes,
        transport_map_file_name=map_file.name,
    )
    _write_json_atomic(output_file, evidence)
    return output_file


def _load_json_object(path: Path) -> tuple[bytes, dict[str, object]]:
    try:
        data = path.read_bytes()
        value: Any = json.loads(data)
    except (OSError, json.JSONDecodeError) as error:
        raise DeploymentEvidenceError(
            f"failed to load JSON object from {path}: {error}"
        ) from error
    if not isinstance(value, dict):
        raise DeploymentEvidenceError(f"JSON value must be an object: {path}")
    return data, value


def _run_json(command: Sequence[str], cwd: Path, environment: Mapping[str, str]) -> Any:
    output = _run(command, cwd, environment)
    try:
        return json.loads(output)
    except json.JSONDecodeError as error:
        raise DeploymentEvidenceError(
            f"command returned invalid JSON ({' '.join(command)}): {error}"
        ) from error


def _run_text(command: Sequence[str], cwd: Path) -> str:
    return _run(command, cwd, os.environ).strip()


def _run(command: Sequence[str], cwd: Path, environment: Mapping[str, str]) -> str:
    result = subprocess.run(
        command,
        cwd=cwd,
        env=environment,
        check=False,
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        detail = (
            result.stderr.strip() or result.stdout.strip() or "no diagnostic output"
        )
        raise DeploymentEvidenceError(f"command failed ({' '.join(command)}): {detail}")
    return result.stdout


def _nonempty_string(value: object, label: str) -> str:
    if not isinstance(value, str) or not value:
        raise DeploymentEvidenceError(f"{label} must be a non-empty string")
    return value


def _resolve(repo_root: Path, path: Path) -> Path:
    return path if path.is_absolute() else repo_root / path


def _write_json_atomic(path: Path, value: object) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    descriptor, temporary_name = tempfile.mkstemp(
        prefix=f".{path.name}.", dir=path.parent
    )
    temporary = Path(temporary_name)
    try:
        with os.fdopen(descriptor, "w", encoding="utf-8") as file:
            json.dump(value, file, indent=2, sort_keys=True)
            file.write("\n")
            file.flush()
            os.fsync(file.fileno())
        os.replace(temporary, path)
    finally:
        temporary.unlink(missing_ok=True)


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo-root", type=Path, default=REPO_ROOT)
    parser.add_argument(
        "--isolation", choices=sorted(PROFILE_PATHS), default="subprocess"
    )
    parser.add_argument("--topology", type=Path)
    parser.add_argument("--transport-map", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--build-ms", type=float, required=True)
    parser.add_argument("--startup-ms", type=float, required=True)
    parser.add_argument("--readiness-ms", type=float, required=True)
    return parser


def main() -> int:
    """Run the capture CLI."""
    args = _parser().parse_args()
    try:
        output = capture_deployment(
            args.repo_root.resolve(),
            isolation_mode=args.isolation,
            topology_path=args.topology,
            transport_map_path=args.transport_map,
            output_path=args.output,
            build_ms=args.build_ms,
            startup_ms=args.startup_ms,
            readiness_ms=args.readiness_ms,
        )
    except DeploymentEvidenceError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    print(json.dumps({"deployment_evidence_path": str(output)}, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
