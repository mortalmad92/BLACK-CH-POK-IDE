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
