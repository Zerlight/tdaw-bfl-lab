"""Git provenance boundary for claim-ready final-matrix runs."""

from __future__ import annotations

import hashlib
import json
import re
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Any

FINGERPRINT_ALGORITHM = "sha256-git-ls-tree-v1"
CHECKPOINT_SCHEMA_VERSION = "2.0.0"


class SourceProvenanceError(RuntimeError):
    """Raised when the frozen experiment source is dirty or changes mid-matrix."""


@dataclass(frozen=True)
class SourceProvenance:
    git_commit: str
    paths: tuple[str, ...]
    tree_sha256: str
    workspace_dirty_at_start: bool

    def to_dict(self) -> dict[str, Any]:
        return {
            "git_commit": self.git_commit,
            "experiment_source": {
                "fingerprint_algorithm": FINGERPRINT_ALGORITHM,
                "paths": list(self.paths),
                "tree_sha256": self.tree_sha256,
                "clean": True,
            },
            "workspace_dirty_at_start": self.workspace_dirty_at_start,
        }


def capture_source_provenance(
    repo_root: Path, paths: tuple[str, ...]
) -> SourceProvenance:
    """Capture HEAD and the committed tree after requiring the scoped source clean."""
    root = repo_root.resolve()
    commit = _git_text(root, "rev-parse", "--verify", "HEAD")
    if re.fullmatch(r"[0-9a-f]{40}", commit) is None:
        raise SourceProvenanceError(
            f"Git returned an unsupported HEAD commit: {commit!r}"
        )
    scoped_status = _git_bytes(
        root,
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--",
        *paths,
    )
    if scoped_status:
        entries = _status_paths(scoped_status)
        raise SourceProvenanceError(
            "experiment-source scope is dirty; commit or revert these scoped paths "
            "before running the final matrix: " + ", ".join(entries)
        )
    tree_sha256 = _tree_fingerprint(root, commit, paths)
    workspace_dirty = bool(
        _git_bytes(
            root,
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
        )
    )
    return SourceProvenance(
        git_commit=commit,
        paths=paths,
        tree_sha256=tree_sha256,
        workspace_dirty_at_start=workspace_dirty,
    )


def require_source_unchanged(
    expected: SourceProvenance,
    repo_root: Path,
    *,
    stage: str,
) -> SourceProvenance:
    """Recheck the narrow source boundary without policing unrelated workspace dirt."""
    current = capture_source_provenance(repo_root, expected.paths)
    if current.git_commit != expected.git_commit:
        raise SourceProvenanceError(
            f"experiment-source provenance changed {stage}: HEAD moved from "
            f"{expected.git_commit} to {current.git_commit}"
        )
    if current.tree_sha256 != expected.tree_sha256:
        raise SourceProvenanceError(
            f"experiment-source provenance changed {stage}: scoped tree fingerprint "
            f"moved from {expected.tree_sha256} to {current.tree_sha256}"
        )
    return current


def parse_checkpoint_source_provenance(
    value: Any, expected_paths: tuple[str, ...]
) -> SourceProvenance:
    """Validate the provenance object persisted in a matrix checkpoint."""
    if not isinstance(value, dict):
        raise ValueError("checkpoint source_provenance must be an object")
    commit = value.get("git_commit")
    if not isinstance(commit, str) or re.fullmatch(r"[0-9a-f]{40}", commit) is None:
        raise ValueError("checkpoint source_provenance.git_commit is invalid")
    source = value.get("experiment_source")
    if not isinstance(source, dict):
        raise ValueError("checkpoint experiment_source must be an object")
    if source.get("fingerprint_algorithm") != FINGERPRINT_ALGORITHM:
        raise ValueError("checkpoint experiment-source fingerprint algorithm drifted")
    if source.get("paths") != list(expected_paths):
        raise ValueError("checkpoint experiment-source path scope drifted")
    tree_sha256 = source.get("tree_sha256")
    if (
        not isinstance(tree_sha256, str)
        or re.fullmatch(r"[0-9a-f]{64}", tree_sha256) is None
    ):
        raise ValueError("checkpoint experiment-source tree_sha256 is invalid")
    if source.get("clean") is not True:
        raise ValueError("checkpoint experiment source was not recorded clean")
    workspace_dirty = value.get("workspace_dirty_at_start")
    if type(workspace_dirty) is not bool:
        raise ValueError("checkpoint workspace_dirty_at_start must be boolean")
    return SourceProvenance(
        git_commit=commit,
        paths=expected_paths,
        tree_sha256=tree_sha256,
        workspace_dirty_at_start=workspace_dirty,
    )


def verify_checkpoint_source_tree(
    provenance: SourceProvenance, repo_root: Path
) -> None:
    """Prove that the checkpoint fingerprint describes its recorded commit."""
    actual = _tree_fingerprint(
        repo_root.resolve(), provenance.git_commit, provenance.paths
    )
    if actual != provenance.tree_sha256:
        raise ValueError(
            "checkpoint experiment-source fingerprint does not match its Git commit"
        )


def _tree_fingerprint(repo_root: Path, commit: str, paths: tuple[str, ...]) -> str:
    tree = _git_bytes(
        repo_root,
        "ls-tree",
        "-r",
        "-z",
        "--full-tree",
        commit,
        "--",
        *paths,
    )
    tracked_paths = _tree_paths(tree)
    missing = [
        path
        for path in paths
        if not any(
            item == path or item.startswith(f"{path}/") for item in tracked_paths
        )
    ]
    if missing:
        raise SourceProvenanceError(
            "experiment-source scope contains paths absent from the recorded commit: "
            + ", ".join(missing)
        )
    scope = json.dumps(list(paths), ensure_ascii=True, separators=(",", ":")).encode()
    return hashlib.sha256(
        FINGERPRINT_ALGORITHM.encode() + b"\0" + scope + b"\0" + tree
    ).hexdigest()


def _tree_paths(tree: bytes) -> tuple[str, ...]:
    paths = []
    for entry in tree.rstrip(b"\0").split(b"\0") if tree else ():
        try:
            _, path = entry.split(b"\t", 1)
            paths.append(path.decode("utf-8"))
        except (UnicodeDecodeError, ValueError) as error:
            raise SourceProvenanceError(
                "Git returned an invalid scoped tree entry"
            ) from error
    return tuple(paths)


def _status_paths(status: bytes) -> tuple[str, ...]:
    paths = []
    for entry in status.rstrip(b"\0").split(b"\0"):
        if not entry:
            continue
        try:
            path = entry[3:] if len(entry) >= 3 and entry[2:3] == b" " else entry
            paths.append(path.decode("utf-8"))
        except UnicodeDecodeError as error:
            raise SourceProvenanceError(
                "Git returned a non-UTF-8 scoped path"
            ) from error
    return tuple(paths)


def _git_text(repo_root: Path, *args: str) -> str:
    return _git_bytes(repo_root, *args).decode("ascii").strip()


def _git_bytes(repo_root: Path, *args: str) -> bytes:
    try:
        result = subprocess.run(
            ["git", "-C", str(repo_root), *args],
            check=True,
            capture_output=True,
            timeout=10,
        )
    except (FileNotFoundError, subprocess.SubprocessError) as error:
        raise SourceProvenanceError(
            f"unable to inspect Git provenance for {repo_root}"
        ) from error
    return result.stdout
