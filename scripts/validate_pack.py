#!/usr/bin/env python3
"""Fast, dependency-free structural validation for the startup pack."""

from __future__ import annotations

import compileall
import json
import sys
import tomllib
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
IGNORED_DIR_NAMES = {
    ".data",
    ".git",
    ".mypy_cache",
    ".next",
    ".pytest_cache",
    ".ruff_cache",
    ".venv",
    "node_modules",
    "target",
}


def _is_ignored(path: Path) -> bool:
    return any(part in IGNORED_DIR_NAMES for part in path.parts)


def _check_required_files(errors: list[str]) -> None:
    required = [
        "README.md",
        "CODEX_START_HERE.md",
        "AGENTS.md",
        "TASKS.md",
        "DECISIONS.md",
        "LICENSE",
        "LICENSE-NOTICE.md",
        "mise.toml",
        "Cargo.lock",
        "Cargo.toml",
        "apps/federation/.gitignore",
        "apps/federation/LICENSE",
        "apps/federation/uv.lock",
        "apps/web/.prettierignore",
        "pnpm-lock.yaml",
        "configs/flower-secaggplus-smoke.toml",
        "configs/smoke.toml",
        "deploy/flower/compose.process.yaml",
        "deploy/flower/deployment-evidence.example.json",
        "deploy/flower/superexec-client.Dockerfile",
        "deploy/flower/superexec-server.Dockerfile",
        "deploy/flower/topology.process.json",
        "deploy/flower/transport-node-map.process.example.json",
        "schemas/experiment.schema.json",
        "schemas/event.schema.json",
        "schemas/openapi.yaml",
        "crates/tdaw-core/src/lib.rs",
        "crates/tdaw-py/src/lib.rs",
        "crates/control-api/src/main.rs",
        "apps/federation/src/tdaw_fl/local_sim.py",
        "apps/web/package.json",
        "apps/web/app/page.tsx",
    ]
    for relative in required:
        if not (ROOT / relative).is_file():
            errors.append(f"missing required file: {relative}")

    root_license = ROOT / "LICENSE"
    app_license = ROOT / "apps" / "federation" / "LICENSE"
    if root_license.is_file() and app_license.is_file():
        if root_license.read_bytes() != app_license.read_bytes():
            errors.append("apps/federation/LICENSE must match the repository LICENSE")


def _parse_structured_files(errors: list[str]) -> dict[str, Any]:
    counts = {"json": 0, "toml": 0}
    for path in sorted(ROOT.rglob("*.json")):
        if _is_ignored(path):
            continue
        try:
            json.loads(path.read_text(encoding="utf-8"))
            counts["json"] += 1
        except Exception as error:  # noqa: BLE001 - aggregate every JSON parse failure
            errors.append(f"invalid JSON {path.relative_to(ROOT)}: {error}")
    for path in sorted(ROOT.rglob("*.toml")):
        if _is_ignored(path):
            continue
        try:
            with path.open("rb") as handle:
                tomllib.load(handle)
            counts["toml"] += 1
        except Exception as error:  # noqa: BLE001 - aggregate every TOML parse failure
            errors.append(f"invalid TOML {path.relative_to(ROOT)}: {error}")
    return counts


def _validate_python(errors: list[str]) -> None:
    federation_root = ROOT / "apps" / "federation"
    ok = compileall.compile_dir(
        str(federation_root / "src"),
        quiet=1,
        force=True,
    ) and compileall.compile_dir(
        str(federation_root / "tests"),
        quiet=1,
        force=True,
    )
    if not ok:
        errors.append("Python bytecode compilation failed")

    sys.path.insert(0, str(federation_root / "src"))
    try:
        from tdaw_fl.config import ExperimentConfig

        for config_path in sorted((ROOT / "configs").glob("*.toml")):
            ExperimentConfig.from_file(config_path)
    except Exception as error:  # noqa: BLE001 - report typed config validation failures
        errors.append(f"typed experiment config validation failed: {error}")
    finally:
        sys.path.pop(0)


def _validate_frontend_policy(errors: list[str]) -> None:
    package_path = ROOT / "apps" / "web" / "package.json"
    if not package_path.exists():
        return
    package = json.loads(package_path.read_text(encoding="utf-8"))
    all_dependencies = {
        **package.get("dependencies", {}),
        **package.get("devDependencies", {}),
    }
    tanstack = sorted(
        name for name in all_dependencies if name.startswith("@tanstack/")
    )
    if tanstack != ["@tanstack/react-table"]:
        errors.append(
            "frontend dependency policy violation: only @tanstack/react-table is permitted; "
            f"found {tanstack}"
        )
    required = {"next", "react", "swr", "echarts", "echarts-for-react", "zod"}
    missing = sorted(required - all_dependencies.keys())
    if missing:
        errors.append(f"frontend is missing required dependencies: {missing}")

    for path in sorted((ROOT / "apps" / "web").rglob("*.ts*")):
        if _is_ignored(path):
            continue
        text = path.read_text(encoding="utf-8")
        for token in [
            "@tanstack/react-query",
            "@tanstack/router",
            "@tanstack/react-form",
        ]:
            if token in text:
                errors.append(
                    f"forbidden TanStack import {token} in {path.relative_to(ROOT)}"
                )


def _validate_contract_language(errors: list[str]) -> None:
    readme = (ROOT / "README.md").read_text(encoding="utf-8")
    brief = (ROOT / "CODEX_START_HERE.md").read_text(encoding="utf-8")
    for required_phrase in ["not privacy-preserving", "model deltas", "SecAgg+"]:
        if required_phrase not in readme + brief:
            errors.append(f"missing architecture disclaimer/term: {required_phrase}")


def main() -> None:
    errors: list[str] = []
    _check_required_files(errors)
    counts = _parse_structured_files(errors)
    _validate_python(errors)
    _validate_frontend_policy(errors)
    _validate_contract_language(errors)

    report = {
        "ok": not errors,
        "root": str(ROOT),
        "parsed": counts,
        "errors": errors,
    }
    print(json.dumps(report, indent=2, sort_keys=True))
    if errors:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
