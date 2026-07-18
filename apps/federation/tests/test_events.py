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


def test_controlled_event_writer_refuses_to_overwrite_existing_events(tmp_path: Path) -> None:
    run_dir = tmp_path / "run"
    run_dir.mkdir()
    (run_dir / "events.jsonl").write_text("existing\n", encoding="utf-8")

    with pytest.raises(FileExistsError):
        EventWriter("run-id", run_dir, emit_stdout=False, allow_existing_dir=True)

    assert (run_dir / "events.jsonl").read_text(encoding="utf-8") == "existing\n"


def test_environment_snapshot_records_repository_git_state() -> None:
    snapshot = environment_snapshot()

    assert re.fullmatch(r"[0-9a-f]{40}", snapshot["git_commit"])
    assert isinstance(snapshot["git_dirty"], bool)


def test_environment_snapshot_accepts_strict_container_build_provenance(monkeypatch) -> None:
    monkeypatch.setenv("TDAW_GIT_COMMIT", "a" * 40)
    monkeypatch.setenv("TDAW_GIT_DIRTY", "false")

    snapshot = environment_snapshot()

    assert snapshot["git_commit"] == "a" * 40
    assert snapshot["git_dirty"] is False


def test_environment_snapshot_rejects_invalid_container_build_provenance(monkeypatch) -> None:
    monkeypatch.setenv("TDAW_GIT_COMMIT", "not-a-commit")
    monkeypatch.setenv("TDAW_GIT_DIRTY", "false")

    with pytest.raises(RuntimeError, match="TDAW_GIT_COMMIT"):
        environment_snapshot()
