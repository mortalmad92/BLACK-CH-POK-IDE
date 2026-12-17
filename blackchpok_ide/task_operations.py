# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-02 SEC-01 use verified native reader for Windows operation records without changing canonical receipt checks.
"""Private local operation receipts for one queued task.

The caller establishes permissions before begin(), executes only owned permits,
and supplies observed results to finish(). No tool arguments, prompts, output or
workspace paths are persisted. Independent random local binding material is not
a wallet credential. This is cooperative local crash recovery, not a sandbox,
rollback protection, external exactly-once execution or project acceptance.
"""
from __future__ import annotations

from contextlib import contextmanager
from dataclasses import dataclass, field
import hashlib
import hmac
import json
import os
from pathlib import Path
import re
import secrets
import stat
import threading
from typing import Any, TYPE_CHECKING
from uuid import uuid4

from . import file_evidence
from .operation_journal import OperationJournal
from .tool_protocol import Code
from .wallet_process_lock import wallet_process_lock

if TYPE_CHECKING:
    from .agent_tools import ToolResult


FILE_TOOLS = frozenset({"write_file", "edit_file", "append_file", "delete_file"})
COMMAND_TOOLS = frozenset({"run_command", "terminal_run"})
MAX_FILE_BYTES = 4 * 1024 * 1024
MAX_ARGUMENT_BYTES = 4 * 1024 * 1024
_OPAQUE = re.compile(r"[0-9a-f]{32}")
_DIGEST = re.compile(r"[0-9a-f]{64}")
_DIRECTORY = "task-operations-v1"


class OperationBlocked(RuntimeError):
    """Stable localization key; never expose storage errors or private data."""

    def __init__(self, reason: str):
        self.reason = reason
        self.reason_key = reason
        super().__init__(reason)


def _opaque(value: str) -> str:
    if type(value) is not str or not _OPAQUE.fullmatch(value):
        raise OperationBlocked("scope_mismatch")
    return value


@dataclass(frozen=True)
class OperationContext:
    scope: str
    task_id: str
    chat_id: str
    workspace: Path
    dispatch_id: str
    create: bool = False
    recovering: bool = False
    profile: Path | None = None
    unattended: bool = False

    def __post_init__(self):
        _opaque(self.scope)
        _opaque(self.dispatch_id)
        if (type(self.task_id) is not str or not 1 <= len(self.task_id) <= 256
                or type(self.chat_id) is not str or len(self.chat_id) > 256
                or type(self.create) is not bool or type(self.recovering) is not bool
                or type(self.unattended) is not bool):
            raise OperationBlocked("scope_mismatch")


@dataclass(frozen=True)
class OperationPermit:
    replayed: bool
    details: dict[str, Any] = field(default_factory=dict)
    _owner: Any = field(default=None, repr=False, compare=False)
    _operation: str = field(default="", repr=False)
    _binding: str = field(default="", repr=False)
    _token: str = field(default="", repr=False)
    _base: str = field(default="", repr=False)
    _name: str = field(default="", repr=False)
    _before: file_evidence.FileState | None = field(default=None, repr=False)


def _private(path: Path, *, directory: bool = False) -> tuple[int, int]:
    info = path.lstat()
    valid = stat.S_ISDIR(info.st_mode) if directory else stat.S_ISREG(info.st_mode)
    if (not valid or (not directory and info.st_nlink != 1)
            or getattr(info, "st_file_attributes", 0)
            & getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0)):
        raise OSError("Invalid operation storage type")
    if os.name == "posix" and (info.st_uid != os.getuid() or info.st_mode & 0o077):
        raise OSError("Private operation storage required")
    if not info.st_ino:
        raise OSError("Operation storage identity unavailable")
    return info.st_dev, info.st_ino


def _json(value) -> bytes:
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"),
                      allow_nan=False).encode("utf-8")


def _sync_directory(directory: Path) -> None:
    if os.name == "posix":
        fd = os.open(directory, os.O_RDONLY | getattr(os, "O_DIRECTORY", 0))
        try:
            os.fsync(fd)
        finally:
            os.close(fd)


def _write_new(path: Path, value) -> None:
    raw = _json(value)
    if len(raw) > 4096:
        raise ValueError("Operation record exceeds budget")
    flags = (os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_NOFOLLOW", 0)
             | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOINHERIT", 0))
    fd = os.open(path, flags, 0o600)
    with os.fdopen(fd, "wb") as stream:
        stream.write(raw)
        stream.flush()
        os.fsync(stream.fileno())
    _private(path)
    _sync_directory(path.parent)


def _read_record(path: Path):
    identity=_private(path)
    if os.name=="nt":
        from .skill_security import read_bounded_bytes
        raw=read_bounded_bytes(path,path.parent,limit=4096)
        if not raw or _private(path)!=identity:
            raise OSError("Operation record unavailable")
        data=json.loads(raw)
        if _json(data)!=raw:
            raise ValueError("Noncanonical operation record")
        return data
    flags= (os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0)
             | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOINHERIT", 0)
             | getattr(os,"O_NONBLOCK",0))
    fd = os.open(path, flags)
    with os.fdopen(fd, "rb") as stream:
        info = os.fstat(stream.fileno())
        def revision(value):
            return (value.st_dev,value.st_ino,value.st_size,value.st_mtime_ns,value.st_ctime_ns)
        if (info.st_dev,info.st_ino)!=identity or not stat.S_ISREG(info.st_mode) or not 0<info.st_size<=4096:
            raise OSError("Operation record replaced")
        raw=stream.read(4097)
        after=os.fstat(stream.fileno())
    if (len(raw)!=after.st_size or revision(info)!=revision(after)
            or _private(path)!=identity or revision(path.lstat())!=revision(after)):
        raise OSError("Operation record unavailable")
    data = json.loads(raw)
    if _json(data) != raw:
        raise ValueError("Noncanonical operation record")
    return data


class TaskOperationSession:
    """A task-bound local receipt session; permissions remain the caller's duty.

    Private profile permissions/Windows ACLs and its ancestors are host trust
    assumptions. An OS-managed guard serializes all cooperating session methods.
    Existing storage is never recreated during recovery, including missing
    evidence. Native locks are held per method, not while a tool is executing.
    """

    def __init__(self, context: OperationContext):
        if type(context) is not OperationContext:
            raise OperationBlocked("scope_mismatch")
        self.context = context
        self._lock = threading.RLock()
        self._closed = False
        self._owned: dict[str, OperationPermit] = {}
        self._file_generation = 0
        self._generic_executed: dict[str, int] = {}
        try:
            self.workspace = Path(context.workspace).resolve(strict=True)
            if not self.workspace.is_dir():
                raise OperationBlocked("scope_mismatch")
            info=self.workspace.stat()
            self._workspace_identity=(info.st_dev,info.st_ino)
            if context.profile is None:
                from .config import app_data_dir
                profile = app_data_dir()
            else:
                profile = Path(context.profile)
            profile = profile.resolve()
            self.directory = profile / _DIRECTORY / context.scope
            if self.directory.is_relative_to(self.workspace):
                raise OperationBlocked("scope_mismatch")
            base = self.directory.parent
            if context.create:
                profile.mkdir(parents=True, exist_ok=True)
                base.mkdir(mode=0o700, exist_ok=True)
            self._base_identity = _private(base, directory=True)
            if context.create:
                self.directory.mkdir(mode=0o700)
                _sync_directory(base)
            self._directory_identity = _private(self.directory, directory=True)
            self._metadata_path = self.directory / "context.json"
            self._evidence_dir = self.directory / "evidence"
            self._guard_path = self.directory / ".guard"
            if not context.create:
                _private(self._guard_path)
            with wallet_process_lock(self._guard_path):
                if context.create:
                    self._key = secrets.token_bytes(32)
                    self._metadata = {"version": 1, "key": self._key.hex(),
                                      "binding": self._context_binding()}
                    _write_new(self._metadata_path, self._metadata)
                    self._evidence_dir.mkdir(mode=0o700)
                    _sync_directory(self.directory)
                else:
                    self._metadata = _read_record(self._metadata_path)
                    if (type(self._metadata) is not dict
                            or set(self._metadata) != {"version", "key", "binding"}
                            or type(self._metadata["version"]) is not int
                            or self._metadata["version"] != 1
                            or type(self._metadata["key"]) is not str
                            or not _DIGEST.fullmatch(self._metadata["key"])):
                        raise OperationBlocked("storage_unavailable")
                    self._key = bytes.fromhex(self._metadata["key"])
                    if not hmac.compare_digest(self._metadata["binding"], self._context_binding()):
                        raise OperationBlocked("scope_mismatch")
                self._evidence_identity = _private(self._evidence_dir, directory=True)
                self._metadata_identity = _private(self._metadata_path)
                self._guard_identity = _private(self._guard_path)
                self._journal = OperationJournal(self.directory / "operations.sqlite",
                                                 context.scope, create=context.create)
        except OperationBlocked:
            raise
        except Exception:
            raise OperationBlocked("storage_unavailable") from None

    def _digest(self, domain: str, value) -> str:
        return hmac.new(self._key, domain.encode("ascii") + b"\x00" + _json(value),
                        hashlib.sha256).hexdigest()

    def _context_binding(self) -> str:
        return self._digest("task-context-v1", [self.context.scope, self.context.task_id,
                            self.context.chat_id, os.path.normcase(str(self.workspace))])

    def _check_storage(self) -> None:
        for path, expected, directory in (
            (self.directory.parent, self._base_identity, True),
            (self.directory, self._directory_identity, True),
            (self._evidence_dir, self._evidence_identity, True),
            (self._metadata_path, self._metadata_identity, False),
            (self._guard_path, self._guard_identity, False),
        ):
            if _private(path, directory=directory) != expected:
                raise OperationBlocked("storage_unavailable")
        if _read_record(self._metadata_path) != self._metadata:
            raise OperationBlocked("storage_unavailable")
        if Path(self.context.workspace).resolve(strict=True)!=self.workspace:
            raise OperationBlocked("scope_mismatch")
        info=self.workspace.stat()
        if not stat.S_ISDIR(info.st_mode) or (info.st_dev,info.st_ino)!=self._workspace_identity:
            raise OperationBlocked("scope_mismatch")

    @contextmanager
    def _locked(self):
        with self._lock:
            if self._closed:
                raise OperationBlocked("storage_unavailable")
            try:
                self._check_storage()
                with wallet_process_lock(self._guard_path):
                    self._check_storage()
                    yield
            except OperationBlocked:
                raise
            except Exception:
                raise OperationBlocked("storage_unavailable") from None

    def _postcondition(self, state: file_evidence.FileState) -> dict:
        return {"state": state.state, "size": state.size,
                "digest": self._digest("file-postcondition-v1",
                                       [state.path, state.state, state.digest, state.size])}

    def _load_evidence(self, evidence_id: str, operation: str, binding: str) -> dict:
        try:
            _opaque(evidence_id)
            envelope = _read_record(self._evidence_dir / (evidence_id + ".json"))
            if type(envelope) is not dict or set(envelope) != {"payload", "mac"}:
                raise ValueError("Invalid evidence envelope")
            data = envelope["payload"]
            if (type(data) is not dict or set(data) != {
                    "version", "operation", "binding", "kind", "ok", "code", "source_check",
                    "changed", "before_state", "postcondition", "exit_code"}
                    or type(data["version"]) is not int or data["version"] != 1
                    or data["operation"] != operation or data["binding"] != binding
                    or type(data["ok"]) is not bool or type(data["changed"]) is not bool
                    or not hmac.compare_digest(envelope["mac"], self._digest("evidence-v1", data))):
                raise ValueError("Invalid bound evidence")
            return data
        except Exception:
            raise OperationBlocked("stale_evidence") from None

    def _persist_evidence(self, data: dict) -> str:
        evidence_id = uuid4().hex
        _write_new(self._evidence_dir / (evidence_id + ".json"),
                   {"payload": data, "mac": self._digest("evidence-v1", data)})
        return evidence_id

    def begin(self, name: str, args: dict) -> OperationPermit:
        """Claim an already-authorized mutation or verify its durable receipt."""
        if type(name) is not str or not 1 <= len(name) <= 128 or type(args) is not dict:
            raise OperationBlocked("invalid_operation")
        with self._locked():
            counts = self._journal.summary()
            if counts.pending or counts.uncertain:
                raise OperationBlocked("unresolved_operation")
            before = None
            normalized = dict(args)
            if name in FILE_TOOLS:
                path = args.get("path")
                if type(path) is not str or not path.strip():
                    raise OperationBlocked("invalid_operation")
                before = file_evidence.snapshot(self.workspace, path.strip(), max_bytes=MAX_FILE_BYTES)
                if before.state not in {"present", "missing"}:
                    raise OperationBlocked("stale_evidence")
                normalized["path"] = before.path
            try:
                call = [name, normalized]
                if len(_json(call)) > MAX_ARGUMENT_BYTES:
                    raise ValueError("Operation arguments exceed budget")
                base = self._digest("operation-v1", call)[:32]
                binding = self._digest("operation-binding-v1", call)[:32]
            except (TypeError, ValueError, RecursionError, OverflowError):
                raise OperationBlocked("invalid_operation") from None
            operation = base
            receipt = self._journal.read_receipt(operation, binding)
            if receipt is not None:
                if receipt.state != "confirmed":
                    raise OperationBlocked("unresolved_operation")
                evidence = self._load_evidence(receipt.evidence_id, operation, binding)
                if before is not None:
                    if evidence["kind"] != "file" or evidence["postcondition"] != self._postcondition(before):
                        raise OperationBlocked("stale_evidence")
                    details = {
                        "operation_replayed": True,
                        "operation_postcondition_verified": True,
                        "operation_recorded_ok": evidence["ok"],
                        "operation_recorded_code": evidence["code"],
                        "operation_recorded_changed": evidence["changed"],
                        "operation_recorded_before_state": evidence["before_state"],
                        "operation_recorded_source_check": evidence["source_check"],
                        "operation_evidence_id": receipt.evidence_id,
                        "file_path": before.path, "before_state": before.state,
                        "after_state": before.state, "change_verified": True, "changed": False,
                    }
                    if before.state == "present":
                        details.update(after_sha256=before.digest, after_size=before.size)
                    return OperationPermit(True, details)
                if name == "git_create_commit" and evidence["kind"] == "git_candidate" and evidence["ok"]:
                    from . import git_repo
                    try:
                        record = evidence["postcondition"]
                        verified = git_repo.verify_selected_commit(self.workspace, **normalized,
                                                                   commit=record["git_commit"])
                        if verified != record:
                            raise ValueError("candidate receipt mismatch")
                    except Exception:
                        raise OperationBlocked("stale_evidence") from None
                    return OperationPermit(True, dict(verified, operation_replayed=True,
                        operation_postcondition_verified=True, operation_recorded_ok=True,
                        operation_recorded_code=evidence["code"],
                        operation_evidence_id=receipt.evidence_id))
                # A historical command receipt has no generic current
                # postcondition. Only a subsequent actual file change in this
                # uninterrupted session can establish a new command attempt.
                previous_generation = self._generic_executed.get(base)
                if (name not in COMMAND_TOOLS or evidence["kind"] != "generic" or previous_generation is None
                        or previous_generation >= self._file_generation):
                    raise OperationBlocked("unverifiable_replay")
                operation = self._digest("live-command-attempt-v1",
                    [base, self.context.dispatch_id, self._file_generation])[:32]
            claim = self._journal.begin(operation, binding)
            if not claim.acquired:
                raise OperationBlocked("unverifiable_replay")
            permit = OperationPermit(False, {}, self, operation, binding, claim.token,
                                     base, name, before)
            self._owned[operation] = permit
            return permit

    @staticmethod
    def _source_check(details: dict) -> str:
        validation = details.get("validation")
        if not isinstance(validation, dict):
            return "not_checked"
        if validation.get("ok") is True and validation.get("checked") is True:
            return "passed"
        if validation.get("ok") is False:
            diagnostics = validation.get("diagnostics")
            if (isinstance(diagnostics, list) and diagnostics
                    and all(isinstance(item, dict) and item.get("code") in
                            {"PYTHON_SYNTAX", "JSON_SYNTAX", "JAVASCRIPT_SYNTAX"}
                            for item in diagnostics)):
                return "failed"
            return "unavailable"
        return "not_checked"

    def finish(self, permit: OperationPermit, result: ToolResult) -> None:
        """Persist observed evidence before confirming; ambiguous effects block."""
        with self._locked():
            if (type(permit) is not OperationPermit or permit.replayed
                    or permit._owner is not self or self._owned.get(permit._operation) is not permit):
                raise OperationBlocked("invalid_operation")
            details = result.details if isinstance(getattr(result, "details", None), dict) else {}
            ok = getattr(result, "ok", None)
            code = getattr(result, "code", "") or (Code.OK.value if ok is True else Code.EXECUTION_FAILED.value)
            if code not in {item.value for item in Code}:
                code = Code.OK.value if ok is True else Code.EXECUTION_FAILED.value
            after = None
            changed = False
            candidate = None
            known = type(ok) is bool and details.get("operation_exception") is not True
            exit_code = details.get("exit_code")
            exit_code = exit_code if type(exit_code) is int and 0 <= exit_code <= 2**32 - 1 else None
            if permit._before is not None:
                after = file_evidence.snapshot(self.workspace, permit._before.path, max_bytes=MAX_FILE_BYTES)
                known = known and after.state in {"present", "missing"} and after.path == permit._before.path
                changed = after != permit._before
                known = known and (ok is True or not changed)
            elif permit._name == "github_publish_candidate":
                if ok is True:
                    keys = {"git_remote_commit", "git_tree", "git_parent",
                            "git_plan_sha256", "git_publication_verified"}
                    candidate = {key: details.get(key) for key in keys}
                    known = (known and all(type(candidate[key]) is str
                                and re.fullmatch(r"[0-9a-f]{40}", candidate[key])
                                for key in ("git_remote_commit", "git_tree", "git_parent"))
                             and type(candidate["git_plan_sha256"]) is str
                             and _DIGEST.fullmatch(candidate["git_plan_sha256"]) is not None
                             and candidate["git_publication_verified"] is True)
                else:
                    known = (known and details.get("not_executed") is True
                             and code in {Code.INVALID_ARGUMENTS.value, Code.PERMISSION_DENIED.value})
            elif permit._name == "git_create_commit":
                if ok is True:
                    keys = {"git_commit", "git_tree", "git_parent", "git_plan_sha256",
                            "git_object_verified", "git_ref_updated"}
                    candidate = {key: details.get(key) for key in keys}
                    oid = candidate["git_commit"]
                    known = (known and type(oid) is str
                             and re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", oid) is not None
                             and all(type(candidate[key]) is str and len(candidate[key]) == len(oid)
                                     and re.fullmatch(r"[0-9a-f]+", candidate[key])
                                     for key in ("git_tree", "git_parent"))
                             and type(candidate["git_plan_sha256"]) is str
                             and _DIGEST.fullmatch(candidate["git_plan_sha256"]) is not None
                             and candidate["git_object_verified"] is True
                             and candidate["git_ref_updated"] is False)
                else:
                    known = (known and details.get("not_executed") is True
                             and code in {Code.INVALID_ARGUMENTS.value, Code.PERMISSION_DENIED.value})
            elif ok is not True:
                # An observed, completed failing validation command is a
                # definite failed outcome, allowing repair in this session.
                # Only trusted local command preflight can additionally attest
                # that refusal happened before execution. An external tool's
                # similarly named result field does not prove no side effect.
                completed_failure = exit_code is not None and code == Code.COMMAND_FAILED.value
                preflight_refusal = (details.get("not_executed") is True
                                     and code in {Code.INVALID_ARGUMENTS.value,
                                                  Code.PERMISSION_DENIED.value})
                known = known and permit._name in COMMAND_TOOLS and (
                    completed_failure or preflight_refusal)
            if not known:
                self._journal.finish(permit._operation, permit._token)
                self._owned.pop(permit._operation, None)
                raise OperationBlocked("unresolved_operation")
            evidence = {
                "version": 1, "operation": permit._operation, "binding": permit._binding,
                "kind": ("file" if after is not None else "git_candidate"
                         if candidate is not None and permit._name == "git_create_commit"
                         else "git_publication" if candidate is not None else "generic"), "ok": ok, "code": code,
                "source_check": self._source_check(details), "changed": changed,
                "before_state": permit._before.state if permit._before is not None else None,
                "postcondition": self._postcondition(after) if after is not None else candidate,
                "exit_code": exit_code if permit._name in COMMAND_TOOLS else None,
            }
            try:
                evidence_id = self._persist_evidence(evidence)
                if not self._journal.finish(permit._operation, permit._token, evidence_id=evidence_id):
                    raise OSError("Operation claim no longer owned")
            except Exception:
                # A failed evidence publication must never make replay safe.
                self._journal.finish(permit._operation, permit._token)
                self._owned.pop(permit._operation, None)
                raise OperationBlocked("storage_unavailable") from None
            self._owned.pop(permit._operation, None)
            if after is not None and changed:
                self._file_generation += 1
            if after is None:
                self._generic_executed[permit._base] = self._file_generation

    def summary(self) -> dict:
        with self._locked():
            counts = self._journal.summary()
            return {"status": "available", "pending": counts.pending,
                    "confirmed": counts.confirmed, "uncertain": counts.uncertain}

    def close(self) -> None:
        # Unfinished owned claims stay pending and block future mutations;
        # closing a session is not evidence that its side effects stopped.
        with self._lock:
            self._closed = True
            self._owned.clear()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()
