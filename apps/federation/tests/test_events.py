from __future__ import annotations

import re
from pathlib import Path

import pytest

from tdaw_fl.events import EventWriter, environment_snapshot


def test_event_writer_rejects_non_standard_non_finite_json(tmp_path: Path) -> None:
    writer = EventWriter("run-id", tmp_path / "run", emit_stdout=False)
    try:
        with pytest.raises(ValueError, match="Out of range float values"):
            writer.emit("evaluation", 1, {"loss": float("nan")})
    finally:
        writer.close()

    assert (tmp_path / "run" / "events.jsonl").read_text(encoding="utf-8") == ""


def test_environment_snapshot_records_repository_git_state() -> None:
    snapshot = environment_snapshot()

    assert re.fullmatch(r"[0-9a-f]{40}", snapshot["git_commit"])
    assert isinstance(snapshot["git_dirty"], bool)
