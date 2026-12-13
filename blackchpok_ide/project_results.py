# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-08 validate untrusted projection types and refuse malformed evidence without exceptions.
"""Bounded local file results from actual executor observations.

These records describe file revisions, not task acceptance or permission to
execute them. Paths and hashes stay in the local task/UI boundary; they never
enter the opaque operation journal or the sanitized Studio telemetry stream.
Parsing and merging are pure. Verification performs bounded filesystem reads
and must run outside the Tk event thread.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass, replace
from itertools import islice
from pathlib import Path, PurePosixPath, PureWindowsPath
import re
from typing import Any, Iterable

from . import file_evidence

MAX_FILES = 128
MAX_FILE_BYTES = 4 * 1024 * 1024
MAX_SNAPSHOT_BYTES = 32 * 1024 * 1024
MAX_OBSERVATIONS = 4096
MAX_PATH_CHARS = 1024
FILE_TOOLS = frozenset({"write_file", "edit_file", "append_file", "delete_file"})
STATES = frozenset({"present", "missing", "unavailable"})
STATUSES = frozenset({"current", "stale", "missing", "unavailable"})
ORIGINS = frozenset({"changed", "restored", "deleted", "unconfirmed"})
SOURCE_CHECKS = frozenset({"passed", "failed", "unavailable", "not_checked"})
_DIGEST = re.compile(r"[0-9a-f]{64}")


def _valid_path(value: Any) -> bool:
    if (type(value) is not str or not 1 <= len(value) <= MAX_PATH_CHARS
            or "\\" in value or any(ord(char) < 32 or ord(char) == 127 for char in value)):
        return False
    path = PurePosixPath(value)
    return (not path.is_absolute() and not PureWindowsPath(value).drive
            and path.as_posix() == value and value != "."
            and all(part not in {"", ".", ".."} for part in value.split("/")))


@dataclass(frozen=True)
class FileArtifact:
    path: str
    state: str
    sha256: str = ""
    size: int = 0
    origin: str = "changed"
    source_check: str = "not_checked"
    status: str = "current"
    before_state: str = ""
    before_sha256: str = ""

    def __post_init__(self):
        if (any(type(value) is not str for value in (self.state,self.status,self.origin,self.source_check,self.before_state))
                or not _valid_path(self.path) or self.state not in STATES
                or self.status not in STATUSES or self.origin not in ORIGINS
                or self.source_check not in SOURCE_CHECKS
                or self.before_state not in {"", "present", "missing", "unavailable"}
                or type(self.size) is not int or not 0 <= self.size <= MAX_FILE_BYTES
                or type(self.sha256) is not str or type(self.before_sha256) is not str):
            raise ValueError("Invalid bounded file artifact")
        if self.state == "present":
            if not _DIGEST.fullmatch(self.sha256):
                raise ValueError("Present artifact requires a revision")
        elif self.sha256 or self.size:
            raise ValueError("Absent artifact has no content revision")
        if self.before_sha256 and (self.before_state != "present"
                                   or not _DIGEST.fullmatch(self.before_sha256)):
            raise ValueError("Invalid before revision")
        if (self.state == "unavailable" and self.status != "unavailable"
                or self.origin == "unconfirmed" and self.state != "unavailable"
                or self.origin == "deleted" and self.state != "missing"):
            raise ValueError("Invalid artifact state")

    @property
    def digest(self) -> str:
        return self.sha256


def parse_artifacts(value: Any) -> tuple[FileArtifact, ...]:
    """Decode an exact bounded local projection; reject malformed snapshots."""
    if type(value) not in {list, tuple} or len(value) > MAX_FILES:
        raise ValueError("Invalid file artifact snapshot")
    fields = set(FileArtifact.__dataclass_fields__)
    result = []
    seen = set()
    for item in value:
        if type(item) is FileArtifact:
            artifact = item
        elif type(item) is dict and set(item) == fields:
            try:
                artifact = FileArtifact(**item)
            except (TypeError, ValueError):
                raise ValueError("Invalid file artifact") from None
        else:
            raise ValueError("Invalid file artifact fields")
        if artifact.path in seen:
            raise ValueError("Duplicate file artifact path")
        seen.add(artifact.path)
        result.append(artifact)
    return tuple(result)


def serialize_artifacts(artifacts: Iterable[FileArtifact]) -> list[dict[str, Any]]:
    bounded = tuple(islice(iter(artifacts), MAX_FILES + 1))
    return [asdict(item) for item in parse_artifacts(bounded)]


def merge_artifacts(existing: Iterable[FileArtifact], updates: Iterable[FileArtifact]) -> tuple[FileArtifact, ...]:
    """Keep the latest observed result per exact path, bounded to recent files."""
    rows = {item.path: item for item in parse_artifacts(tuple(islice(iter(existing), MAX_FILES + 1)))}
    for item in parse_artifacts(tuple(islice(iter(updates), MAX_FILES + 1))):
        # Preserve a known before revision on an exact restored revision only.
        previous = rows.pop(item.path, None)
        if (previous is not None and item.origin == "restored"
                and not item.before_sha256 and previous.state == item.state
                and previous.sha256 == item.sha256 and previous.size == item.size
                and previous.before_state == item.before_state):
            item = replace(item, before_sha256=previous.before_sha256)
        rows[item.path] = item
        if len(rows) > MAX_FILES:
            del rows[next(iter(rows))]
    return tuple(rows.values())


def source_check(details: dict) -> str:
    """Classify executor validation, without interpreting its display text."""
    if details.get("operation_replayed") is True:
        value = details.get("operation_recorded_source_check")
        return value if type(value) is str and value in SOURCE_CHECKS else "not_checked"
    validation = details.get("validation")
    if not isinstance(validation, dict):
        return "not_checked"
    if validation.get("ok") is True and validation.get("checked") is True:
        return "passed"
    if validation.get("ok") is False:
        diagnostics = validation.get("diagnostics")
        if (isinstance(diagnostics, list) and diagnostics
                and all(isinstance(item, dict) and isinstance(item.get("code"),str) and item.get("code") in
                        {"PYTHON_SYNTAX", "JSON_SYNTAX", "JAVASCRIPT_SYNTAX"}
                        for item in diagnostics)):
            return "failed"
        return "unavailable"
    return "not_checked"


def unconfirmed_artifact(path: str) -> FileArtifact:
    """Invalidate a known target without asserting that it actually changed."""
    return FileArtifact(path, "unavailable", origin="unconfirmed", status="unavailable",
                        source_check="unavailable")


def artifact_from_details(tool: str, ok: bool, details: Any) -> FileArtifact | None:
    """Project a trusted local file tool result, including actual partial files.

    The caller supplies the effective local tool. External tool metadata must
    never choose this classification. A successful no-op creates no artifact.
    """
    if type(tool) is not str or tool not in FILE_TOOLS or type(details) is not dict:
        return None
    path = details.get("file_path")
    if not _valid_path(path):
        return None
    if details.get("change_verified") is False or details.get("operation_exception") is True:
        return unconfirmed_artifact(path)
    restored = (ok is True and details.get("operation_replayed") is True
                and details.get("operation_postcondition_verified") is True
                and details.get("operation_recorded_ok") is True
                and details.get("operation_recorded_changed") is True)
    changed = (details.get("change_verified") is True and details.get("changed") is True
               and details.get("changed_path") == path)
    if not restored and not changed:
        return None
    state = details.get("after_state")
    before = (details.get("operation_recorded_before_state") if restored
              else details.get("before_state"))
    if type(state) is not str or type(before) is not str or state not in {"present","missing"} or before not in {"present","missing"}:
        return unconfirmed_artifact(path)
    try:
        return FileArtifact(
            path, state, details.get("after_sha256", "") if state == "present" else "",
            details.get("after_size", 0) if state == "present" else 0,
            "restored" if restored else ("deleted" if state == "missing" else "changed"),
            source_check(details), "current", before,
            "" if restored else details.get("before_sha256", ""))
    except (TypeError, ValueError):
        return unconfirmed_artifact(path)


def collect_artifacts(observations: Iterable[Any]) -> tuple[FileArtifact, ...]:
    """Pure latest-file projection from bounded trusted runner observations."""
    artifacts: tuple[FileArtifact, ...] = ()
    for item in islice(iter(observations), MAX_OBSERVATIONS):
        if item is None or getattr(item, "duplicate", False):
            continue
        name = getattr(item, "name", "")
        details = getattr(item, "details", None)
        # The built-in wrapper is the only metadata-selected effective tool.
        # Its actual dispatch has already traversed the same local permission gate.
        if name == "run_tool" and isinstance(details, dict):
            name = details.get("effective_tool", "")
        artifact = artifact_from_details(name, getattr(item, "ok", False), details)
        if artifact is not None:
            artifacts = merge_artifacts(artifacts, (artifact,))
    return artifacts


def verify_artifact(workspace: Path, artifact: FileArtifact, *, max_bytes: int = MAX_FILE_BYTES) -> FileArtifact:
    """Compare the current bounded local snapshot with the observed revision.

    Verification never upgrades an unconfirmed mutation into a known change,
    and never turns a file result into successful task or command evidence.
    """
    verified, _ = _verify_artifact(workspace, artifact, max_bytes=max_bytes)
    return verified


def _verify_artifact(workspace: Path, artifact: FileArtifact, *, max_bytes: int) -> tuple[FileArtifact, int]:
    parse_artifacts((artifact,))
    if type(max_bytes) is not int or not 0<=max_bytes<=MAX_FILE_BYTES:
        raise ValueError("Invalid verification budget")
    if artifact.state=="unavailable":
        return replace(artifact,status="unavailable"),0
    try:
        current = file_evidence.snapshot(workspace, artifact.path, max_bytes=max_bytes)
    except (OSError, ValueError, RuntimeError):
        return replace(artifact, status="unavailable"), max_bytes
    if current.path != artifact.path or current.state == "unavailable":
        status = "unavailable"
    elif current.state == "missing":
        status = "current" if artifact.state == "missing" else "missing"
    elif (artifact.state == "present" and current.digest == artifact.sha256
          and current.size == artifact.size):
        status = "current"
    else:
        status = "stale"
    consumed = (current.size if current.state == "present" else
                max_bytes if current.state == "unavailable" else 0)
    return replace(artifact, status=status), consumed


def verified_snapshot(workspace: Path, artifacts: Iterable[FileArtifact]) -> tuple[FileArtifact, ...]:
    """Fresh checks with per-file and aggregate read budgets; worker thread only."""
    parsed = parse_artifacts(tuple(islice(iter(artifacts), MAX_FILES + 1)))
    remaining = MAX_SNAPSHOT_BYTES
    result = []
    for artifact in parsed:
        if remaining <= 0 and artifact.state != "missing":
            result.append(replace(artifact, status="unavailable"))
            continue
        budget = min(MAX_FILE_BYTES, remaining)
        checked, consumed = _verify_artifact(workspace, artifact, max_bytes=budget)
        result.append(checked)
        # Successful snapshots report actual bytes. A read whose state became
        # unavailable conservatively consumes the whole allotted budget.
        remaining = max(0, remaining - consumed)
    return tuple(result)


def historical_snapshot(artifacts: Iterable[FileArtifact]) -> tuple[FileArtifact, ...]:
    """Loaded records require a new local check before claiming current state."""
    return tuple(replace(item, status="unavailable") for item in
                 parse_artifacts(tuple(islice(iter(artifacts), MAX_FILES + 1))))
