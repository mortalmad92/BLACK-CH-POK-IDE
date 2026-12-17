# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Validate timeout and cancellation before starting an isolated execution.
"""Approved container execution and a separate bounded data-only interpreter.

Never execute arbitrary Python on the host. Native data evaluation is not an
OS sandbox and supports only a fixed expression grammar with no I/O.
"""
from __future__ import annotations

import logging
import os
import sys
from threading import Lock

from .codemesh_sandbox import DockerSandbox, SandboxProfile, BackendReleaseUncertain

LOG = logging.getLogger(__name__)
# Read once from the host environment; not from project files or tool arguments.
_CONFIG = (os.environ.get("BLACKCHPOK_GUARDIAN_DOCKER", ""),
           os.environ.get("BLACKCHPOK_GUARDIAN_IMAGE", ""),
           os.environ.get("BLACKCHPOK_GUARDIAN_APPROVED", ""))
_LOCK = Lock()
_BACKEND = None
_UNCERTAIN = False
# Separate operator opt-in: custom-tool approval is not project-test approval.
_TESTS_APPROVED = os.environ.get("BLACKCHPOK_GUARDIAN_TESTS", "") == "1"
_MAX_SNAPSHOT_BYTES = 64 * 1024
_MAX_SNAPSHOT_FILES = 32


def project_tests_available() -> bool:
    """Configuration admission only; physical backend preflight is still mandatory."""
    return bool(_TESTS_APPROVED and _CONFIG[2] == "1" and all(_CONFIG[:2])
                and not _UNCERTAIN)


def run_python_snapshot(root, files, test_file, *, stop=None):
    """Run one explicit unittest module in a disposable, approved container.

    No automatic discovery of host files, host imports, shell or dependency
    installation. Returns evidence for the copied bytes, not the live tree.
    """
    import base64
    import hashlib
    import json
    import re
    from pathlib import Path
    from . import secrets, skills
    from .git_repo import looks_like_secret, tool_owned
    from .skill_security import read_bounded_bytes

    def refusal(message):
        return False, message, {}

    if not project_tests_available():
        return refusal("Guardian: isolated project tests not approved or unavailable; no host fallback.")
    if stop is not None and not callable(stop):
        return refusal("Guardian: invalid cancellation callback.")
    if (type(files) is not list or not 1 <= len(files) <= _MAX_SNAPSHOT_FILES
            or type(test_file) is not str):
        return refusal("Guardian: provide a bounded explicit Python file list.")
    try:
        root = Path(root).resolve(strict=True)
        if not root.is_dir():
            raise ValueError("root")
        snapshot, revisions, seen = {}, {}, set()
        total = 0
        for name in files:
            if stop is not None and stop():
                return refusal("Guardian: isolated tests canceled before dispatch.")
            if (type(name) is not str or len(name) > 240
                    or re.fullmatch(r"(?:[A-Za-z_][A-Za-z0-9_]*/)*[A-Za-z_][A-Za-z0-9_]*[.]py", name) is None
                    or name.casefold() in seen or looks_like_secret(name) or tool_owned(name)
                    or skills.is_skill_path(root, root / name)
                    or any(part.casefold() in {"venv", "site_packages", "node_modules", "__pycache__"}
                           for part in name.split("/")[:-1])):
                raise ValueError("path")
            raw = read_bounded_bytes(root / name, root, limit=_MAX_SNAPSHOT_BYTES - total)
            source = raw.decode("utf-8")
            if "\x00" in source or secrets.redact(source) != source:
                raise ValueError("sensitive or binary source")
            total += len(raw)
            seen.add(name.casefold())
            snapshot[name] = base64.b64encode(raw).decode("ascii")
            revisions[name] = hashlib.sha256(raw).hexdigest()
        if test_file not in snapshot or not Path(test_file).name.startswith("test_"):
            raise ValueError("test selection")
        payload = json.dumps({"protocol": "python-unittest-snapshot-v1",
                              "files": snapshot, "test_file": test_file},
                             ensure_ascii=True, sort_keys=True).encode("ascii")
        if len(payload) > 128 * 1024:
            raise ValueError("payload")
    except (OSError, RuntimeError, TypeError, ValueError):
        return refusal("Guardian: snapshot refused (path, source, size or revision policy).")
    ok, output = run(payload, timeout=60, stop=stop)
    if not ok:
        return refusal(output)
    try:
        if stop is not None and stop():
            return refusal("Guardian: isolated test result canceled.")
        result = json.loads(output)
        if (type(result) is not dict or set(result) != {"protocol", "exit_code", "output"}
                or result["protocol"] != "python-unittest-snapshot-v1"
                or type(result["exit_code"]) is not int or not 0 <= result["exit_code"] <= 255
                or type(result["output"]) is not str or len(result["output"]) > 8000):
            raise ValueError("invalid response")
    except (TypeError, ValueError):
        return refusal("Guardian: isolated test result invalid; no success evidence.")
    code = result["exit_code"]
    # Do not present results for stale source bytes as current verification.
    try:
        for name, digest in revisions.items():
            if stop is not None and stop():
                return refusal("Guardian: isolated test result canceled.")
            current = read_bounded_bytes(root / name, root, limit=_MAX_SNAPSHOT_BYTES)
            if hashlib.sha256(current).hexdigest() != digest:
                return refusal("Guardian: tested snapshot differs from current workspace; rerun required.")
    except (OSError, RuntimeError, TypeError, ValueError):
        return refusal("Guardian: current snapshot could not be verified.")
    details = {"isolated": True, "snapshot_sha256": revisions, "exit_code": code,
               "test_file": test_file, "snapshot_current": True}
    return code == 0, secrets.redact(result["output"]), details


def native_data_available() -> bool:
    """Only an entirely unconfigured container, not a failed/uncertain one."""
    return _CONFIG == ("", "", "") and not _UNCERTAIN


def run_native_data(payload: bytes, *, timeout: int = 60, stop=None) -> tuple[bool, str]:
    """Interpret a tiny numeric expression language; never execute Python code."""
    import ast
    import json
    import math
    import operator
    from time import monotonic

    if (not native_data_available() or type(payload) is not bytes or len(payload) > 16384
            or type(timeout) is not int or not 1 <= timeout <= 60
            or stop is not None and not callable(stop)):
        return False, "Guardian Native: data-only route unavailable or invalid."
    if not _LOCK.acquire(blocking=False):
        return False, "Guardian Native: execution busy."
    deadline = monotonic() + timeout
    budget = 128

    def tick():
        nonlocal budget
        budget -= 1
        if budget < 0 or monotonic() >= deadline or (stop is not None and stop()):
            raise ValueError("budget")

    def number(value):
        if type(value) is int and abs(value) <= 2**53:
            return value
        if type(value) is float and math.isfinite(value) and abs(value) <= 2**53:
            return value
        raise ValueError("not bounded numeric data")

    binary = {ast.Add: operator.add, ast.Sub: operator.sub, ast.Mult: operator.mul,
              ast.Div: operator.truediv, ast.FloorDiv: operator.floordiv, ast.Mod: operator.mod}

    try:
        if not native_data_available():
            raise ValueError("configuration changed")
        tick()
        data = json.loads(payload.decode("utf-8"))
        if (type(data) is not dict or set(data) != {"code", "arguments"}
                or type(data["code"]) is not str or len(data["code"]) > 4096
                or type(data["arguments"]) is not dict or len(data["arguments"]) > 32):
            raise ValueError("payload")
        from .skill_security import restricted_custom_code_findings
        if restricted_custom_code_findings(data["code"]):
            raise ValueError("static policy")
        arguments = {key: number(value) for key, value in data["arguments"].items()
                     if type(key) is str and key.isidentifier() and "__" not in key}
        if len(arguments) != len(data["arguments"]):
            raise ValueError("arguments")
        tree = ast.parse(data["code"])
        if len(list(ast.walk(tree))) > 128 or len(tree.body) != 1:
            raise ValueError("grammar")
        function = tree.body[0]
        if type(function) is not ast.FunctionDef or function.name != "run":
            raise ValueError("entrypoint")
        signature = function.args
        if (signature.posonlyargs or signature.args or signature.vararg or signature.kwonlyargs
                or signature.defaults or signature.kw_defaults or signature.kwarg is None
                or signature.kwarg.arg != "kwargs" or signature.kwarg.annotation is not None
                or function.decorator_list or function.returns is not None
                or getattr(function, "type_params", ()) or len(function.body) != 1
                or type(function.body[0]) is not ast.Return):
            raise ValueError("grammar")

        def evaluate(node, depth=0):
            tick()
            if depth > 16:
                raise ValueError("depth")
            if type(node) is ast.Constant:
                return number(node.value)
            if (type(node) is ast.Subscript and type(node.value) is ast.Name
                    and node.value.id == "kwargs" and type(node.slice) is ast.Constant
                    and type(node.slice.value) is str):
                return arguments[node.slice.value]
            if type(node) is ast.BinOp and type(node.op) in binary:
                left = evaluate(node.left, depth + 1)
                right = evaluate(node.right, depth + 1)
                return number(binary[type(node.op)](left, right))
            if type(node) is ast.UnaryOp and type(node.op) in (ast.UAdd, ast.USub):
                value = evaluate(node.operand, depth + 1)
                return number(value if type(node.op) is ast.UAdd else -value)
            if (type(node) is ast.Call and type(node.func) is ast.Name and not node.keywords
                    and len(node.args) == 1 and type(node.args[0]) in (ast.List, ast.Tuple)
                    and 1 <= len(node.args[0].elts) <= 32
                    and node.func.id in {"sum", "min", "max", "len"}):
                values = [evaluate(item, depth + 1) for item in node.args[0].elts]
                if node.func.id == "sum":
                    result = 0
                    for value in values:
                        tick()
                        result = number(result + value)
                    return result
                return number({"min": min, "max": max, "len": len}[node.func.id](values))
            raise ValueError("unsupported expression")

        result = number(evaluate(function.body[0].value))
        tick()
        return True, json.dumps(result, allow_nan=False)
    except Exception:
        # Never expose payload, arguments, exception text or stack to the agent.
        return False, "Guardian Native: unsupported, invalid or canceled data expression; no Python execution."
    finally:
        _LOCK.release()


def run(payload: bytes, *, timeout: int = 60, stop=None) -> tuple[bool, str]:
    """Use an operator-approved local Linux container with no host mounts/network."""
    global _BACKEND, _UNCERTAIN
    if type(timeout) is not int or not 1 <= timeout <= 60:
        return False, "Guardian: invalid sandbox timeout."
    if stop is not None and not callable(stop):
        return False, "Guardian: invalid cancellation callback."
    executable, image, approved = _CONFIG
    if approved != "1" or not executable or not image:
        return False, "Guardian: isolated execution unavailable. Configure a reviewed local sandbox; no host fallback."
    if not _LOCK.acquire(blocking=False):
        return False, "Guardian: isolated execution is busy."
    try:
        if _UNCERTAIN:
            return False, "Guardian: previous sandbox cleanup uncertain; operator inspection required."
        if stop is not None and stop():
            return False, "Guardian: sandbox canceled."
        if _BACKEND is None:
            endpoint = ("npipe:////./pipe/dockerDesktopLinuxEngine" if sys.platform == "win32"
                        else "unix:///var/run/docker.sock")
            profile = SandboxProfile(image=image, entrypoint="/opt/blackchpok/guardian_harness.py",
                                     memory_mib=256, timeout_seconds=60, output_bytes=65536)
            _BACKEND = DockerSandbox(executable, endpoint, profile, approved=True)
        # Retain the same backend and cleanup fence across calls. A shorter
        # requested timeout is enforced via the stop callback as well.
        from time import monotonic
        deadline = monotonic() + timeout
        result = _BACKEND.run(payload, lambda: monotonic() >= deadline or
                              (callable(stop) and stop()))
        if result.status != "completed":
            return False, "Guardian: sandbox " + result.status
        return True, result.body.decode("utf-8", errors="replace")[:20000]
    except BackendReleaseUncertain:
        _UNCERTAIN = True
        return False, "Guardian: sandbox cleanup uncertain; subsequent runs blocked."
    except Exception:
        LOG.warning("Guardian sandbox unavailable or failed", exc_info=True)
        return False, "Guardian: isolated execution failed; no host fallback."
    finally:
        _LOCK.release()
