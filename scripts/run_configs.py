#!/usr/bin/env python3
"""Run committed experiment configs sequentially and write a run-index JSON file."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from datetime import UTC, datetime
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("configs", nargs="+", type=Path)
    parser.add_argument("--keep-going", action="store_true")
    parser.add_argument("--output", type=Path, default=Path(".data/run-index.json"))
    args = parser.parse_args()

    records = []
    for config in args.configs:
        started = datetime.now(UTC).isoformat()
        process = subprocess.run(
            [sys.executable, "-m", "tdaw_fl.local_sim", "--config", str(config)],
            text=True,
            capture_output=True,
            check=False,
        )
        record = {
            "config": str(config),
            "started_at_utc": started,
            "returncode": process.returncode,
            "stdout_tail": process.stdout.splitlines()[-20:],
            "stderr_tail": process.stderr.splitlines()[-20:],
        }
        records.append(record)
        if process.returncode != 0 and not args.keep_going:
            break

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(records, indent=2) + "\n", encoding="utf-8")
    if any(record["returncode"] != 0 for record in records):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
