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
from collections import OrderedDict
from copy import deepcopy

from .codemesh_sandbox import (DockerSandbox, SandboxProfile, BackendReleaseUncertain,
                               SandboxPreflightDenied)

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


# Fixed, public synthetic contracts for external source. Never use workspace
# data, private chat, or provider-supplied tests to decide acceptance.
_NATIVE_FILE_CASES = {
    "binary_search": [(([1, 3, 5, 7], 5), 2), (([], 2), -1), (([1, 3], 2), -1),
                      (([2], 2), 0), (([1, 3, 5], 1), 0), (([1, 3, 5], 5), 2)],
    "deduplicate": [(([3, 1, 3, 2, 1],), [3, 1, 2]), (([],), []),
                    ((["b", "a", "b"],), ["b", "a"])],
    "frequency": [((["a", "b", "a"],), {"a": 2, "b": 1}), (([],), {}),
                  (([2, 1, 2, 2],), {2: 3, 1: 1})],
    "merge_sorted": [(([1, 4], [2, 4, 7]), [1, 2, 4, 4, 7]),
                     (([], [1]), [1]), (([], []), [])],
    "paginate": [(([1, 2, 3, 4], 1, 2), [2, 3]), (([1], 2, 3), []),
                 (([1], 0, 0), []), (([1, 2], 0, 10), [1, 2])],
    "moving_average": [(([1, 3, 5], 2), [2.0, 4.0]), (([1, 2], 0), []),
                       (([1], 2), []), (([4], 1), [4.0]), (([], 1), [])],
    "group_records": [(([{"k": "a", "v": 1}, {"k": "b", "v": 2},
                         {"k": "a", "v": 3}], "k"),
                       {"a": [{"k": "a", "v": 1}, {"k": "a", "v": 3}],
                        "b": [{"k": "b", "v": 2}]}), (([], "k"), {})],
    "validate_range": [((3, 1, 5), True), ((1, 1, 5), True), ((5, 1, 5), True),
                       ((0, 1, 5), False), ((6, 1, 5), False), ((3, 5, 1), False)],
}


def verify_external_file(code: str, task: str, *, stop=None) -> tuple[bool, str]:
    """Evaluate a restricted AST against trusted fixtures, without exec/import.

    Only bounded primitive values and explicit interpreter operations exist.
    Unsupported syntax fails closed; this is not a sandbox for arbitrary Python.
    """
    import ast
    import copy
    import math
    import operator
    from time import monotonic
    from .skill_security import external_file_findings

    if type(task) is not str or task not in _NATIVE_FILE_CASES:
        return False, "unknown-task"
    if stop is not None and not callable(stop):
        return False, "invalid-cancellation"
    if external_file_findings(code):
        return False, "static-policy"
    deadline = monotonic() + 2
    budget = 30000
    cap = 256

    class Return(Exception):
        pass

    class Break(Exception):
        pass

    class Continue(Exception):
        pass

    def tick():
        nonlocal budget
        budget -= 1
        if budget < 0 or monotonic() >= deadline or (stop is not None and stop()):
            raise ValueError("budget")

    def bounded(value, depth=0):
        tick()
        if depth > 12:
            raise ValueError("depth")
        kind = type(value)
        if kind is bool or value is None:
            return value
        if kind is int and abs(value) <= 2**53:
            return value
        if kind is float and math.isfinite(value) and abs(value) <= 2**53:
            return value
        if kind is str and len(value) <= cap:
            return value
        if kind in (list, tuple) and len(value) <= cap:
            for item in value:
                bounded(item, depth + 1)
            return value
        if kind is dict and len(value) <= cap:
            for key, item in value.items():
                if type(key) not in (str, int, bool):
                    raise ValueError("key")
                bounded(key, depth + 1)
                bounded(item, depth + 1)
            return value
        raise ValueError("value")

    def sequence(value):
        if type(value) not in (list, tuple, str, dict):
            raise ValueError("sequence")
        return list(value)

    numeric = (int, float, bool)
    math_ops = {ast.Add: operator.add, ast.Sub: operator.sub, ast.Mult: operator.mul,
                ast.Div: operator.truediv, ast.FloorDiv: operator.floordiv, ast.Mod: operator.mod}
    comparisons = {ast.Eq: operator.eq, ast.NotEq: operator.ne, ast.Lt: operator.lt,
                   ast.LtE: operator.le, ast.Gt: operator.gt, ast.GtE: operator.ge,
                   ast.In: lambda a, b: a in b, ast.NotIn: lambda a, b: a not in b}

    def expr(node, env, depth=0):
        tick()
        if depth > 24:
            raise ValueError("expression-depth")
        def ev(child):
            return expr(child, env, depth + 1)
        kind = type(node)
        if kind is ast.Constant:
            result = node.value
        elif kind is ast.Name:
            result = env[node.id]
        elif kind in (ast.List, ast.Tuple):
            items = [ev(x) for x in node.elts]
            result = items if kind is ast.List else tuple(items)
        elif kind is ast.Dict:
            result = {ev(k): ev(v) for k, v in zip(node.keys, node.values)}
        elif kind is ast.Subscript:
            source = ev(node.value)
            if type(node.slice) is ast.Slice:
                index = slice(*(None if x is None else ev(x) for x in
                                (node.slice.lower, node.slice.upper, node.slice.step)))
            else:
                index = ev(node.slice)
            result = source[index]
        elif kind is ast.BinOp:
            left, right = ev(node.left), ev(node.right)
            op = type(node.op)
            if type(left) in numeric and type(right) in numeric and op in math_ops:
                result = math_ops[op](left, right)
            elif op is ast.Add and type(left) is type(right) and type(left) in (list, tuple, str):
                if len(left) + len(right) > cap:
                    raise ValueError("sequence-size")
                result = left + right
            else:
                raise ValueError("operation")
        elif kind is ast.UnaryOp:
            value = ev(node.operand)
            if type(node.op) is ast.Not:
                result = not value
            elif type(value) in numeric and type(node.op) in (ast.UAdd, ast.USub):
                result = value if type(node.op) is ast.UAdd else -value
            else:
                raise ValueError("unary")
        elif kind is ast.BoolOp:
            result = ev(node.values[0])
            for item in node.values[1:]:
                if bool(result) != (type(node.op) is ast.And):
                    break
                result = ev(item)
        elif kind is ast.Compare:
            left = ev(node.left)
            result = True
            for op, item in zip(node.ops, node.comparators):
                right = ev(item)
                if not comparisons[type(op)](left, right):
                    result = False
                    break
                left = right
        elif kind is ast.IfExp:
            result = ev(node.body if ev(node.test) else node.orelse)
        elif kind is ast.Call and type(node.func) is ast.Name and not node.keywords:
            name, args = node.func.id, [ev(x) for x in node.args]
            if name == "range" and 1 <= len(args) <= 3 and all(type(x) is int for x in args):
                values = range(*args)
                if len(values) > cap:
                    raise ValueError("range")
                result = list(values)
            elif name == "enumerate" and len(args) == 1:
                result = list(enumerate(sequence(args[0])))
            elif name == "zip" and 1 <= len(args) <= 4:
                result = list(zip(*(sequence(x) for x in args)))
            elif name in ("list", "tuple", "dict") and not args:
                result = {"list": list, "tuple": tuple, "dict": dict}[name]()
            elif name in ("len", "sum", "sorted", "min", "max", "all", "any", "list", "tuple") and len(args) == 1:
                values = sequence(args[0])
                result = {"len": len, "sum": sum, "sorted": sorted, "min": min, "max": max,
                          "all": all, "any": any, "list": list, "tuple": tuple}[name](values)
            elif name in ("min", "max") and 2 <= len(args) <= 8:
                result = (min if name == "min" else max)(args)
            elif name == "abs" and len(args) == 1 and type(args[0]) in numeric:
                result = abs(args[0])
            else:
                raise ValueError("call")
        else:
            raise ValueError("unsupported-expression")
        return bounded(result)

    # Track mutable fixture containers and live iterables by identity. Do not
    # permit temporary mutation of input objects or changes during iteration;
    # the interpreter uses a bounded snapshot of the iteration sequence.
    protected_inputs = set()
    active_iterations = []

    def protect(value):
        tick()
        if type(value) is dict:
            protected_inputs.add(id(value))
            for item in value.values():
                protect(item)
        elif type(value) in (list, tuple):
            protected_inputs.add(id(value))
            for item in value:
                protect(item)

    def assign(node, value, env):
        tick()
        if type(node) is ast.Name:
            env[node.id] = value
        elif type(node) in (ast.Tuple, ast.List):
            values = sequence(value)
            if len(values) != len(node.elts):
                raise ValueError("unpack")
            for part, item in zip(node.elts, values):
                assign(part, item, env)
        elif type(node) is ast.Subscript and type(node.slice) is not ast.Slice:
            dest, key = expr(node.value, env), expr(node.slice, env)
            if (type(dest) is not dict or type(key) not in (str, int, bool)
                    or id(dest) in protected_inputs
                    or any(dest is item for item in active_iterations)):
                raise ValueError("assignment")
            dest[key] = value
            bounded(dest)
        else:
            raise ValueError("assignment")

    def statements(nodes, env, depth=0):
        if depth > 24:
            raise ValueError("statement-depth")
        for node in nodes:
            tick()
            kind = type(node)
            if kind is ast.Return:
                raise Return(expr(node.value, env) if node.value is not None else None)
            if kind is ast.Assign:
                value = expr(node.value, env)
                for target in node.targets:
                    assign(target, value, env)
            elif kind is ast.If:
                statements(node.body if expr(node.test, env) else node.orelse, env, depth + 1)
            elif kind is ast.For:
                iterable = expr(node.iter, env)
                active_iterations.append(iterable)
                try:
                    for value in sequence(iterable):
                        tick()
                        assign(node.target, value, env)
                        try:
                            statements(node.body, env, depth + 1)
                        except Continue:
                            continue
                        except Break:
                            break
                    else:
                        statements(node.orelse, env, depth + 1)
                finally:
                    active_iterations.pop()
            elif kind is ast.Break:
                raise Break()
            elif kind is ast.Continue:
                raise Continue()
            elif kind is ast.Pass:
                pass
            elif kind is ast.Expr:
                expr(node.value, env)
            else:
                raise ValueError("unsupported-statement")

    def equivalent(actual, expected):
        tick()
        if type(expected) is bool:
            return type(actual) is bool and actual == expected
        if type(expected) is int:
            return type(actual) is int and actual == expected
        if type(expected) is float:
            return type(actual) in (int, float) and math.isclose(actual, expected, rel_tol=1e-12, abs_tol=1e-12)
        if type(actual) is not type(expected):
            return False
        if type(expected) is list:
            return len(actual) == len(expected) and all(equivalent(a, b) for a, b in zip(actual, expected))
        if type(expected) is dict:
            return actual.keys() == expected.keys() and all(equivalent(actual[k], v) for k, v in expected.items())
        return actual == expected

    try:
        tree = ast.parse(code)
        fn = tree.body[0]
        if fn.args.kwonlyargs or len(fn.args.posonlyargs + fn.args.args) != len(_NATIVE_FILE_CASES[task][0][0]):
            return False, "signature"
        # Reject unsupported syntax even when hidden in a branch not reached by
        # fixtures. The static admission gate already rejects imports/attributes.
        allowed = (ast.Module, ast.FunctionDef, ast.arguments, ast.arg, ast.Return,
                   ast.Assign, ast.If, ast.For, ast.Break, ast.Continue, ast.Pass,
                   ast.Expr, ast.Name, ast.Constant, ast.List, ast.Tuple, ast.Dict,
                   ast.Subscript, ast.Slice, ast.BinOp, ast.UnaryOp, ast.BoolOp,
                   ast.Compare, ast.IfExp, ast.Call, ast.Load, ast.Store,
                   ast.Add, ast.Sub, ast.Mult, ast.Div, ast.FloorDiv, ast.Mod,
                   ast.UAdd, ast.USub, ast.Not, ast.And, ast.Or, *comparisons)
        calls = {"range", "enumerate", "zip", "list", "tuple", "dict", "len", "sum",
                 "sorted", "min", "max", "all", "any", "abs"}
        for node in ast.walk(tree):
            if type(node) not in allowed:
                return False, "unsupported-syntax"
            if type(node) is ast.Call and (type(node.func) is not ast.Name or node.func.id not in calls or node.keywords):
                return False, "unsupported-call"
        params = [arg.arg for arg in fn.args.posonlyargs + fn.args.args]
        for inputs, expected in _NATIVE_FILE_CASES[task]:
            tick()
            args = copy.deepcopy(inputs)
            protected_inputs.clear()
            protect(args)
            env = dict(zip(params, args))
            try:
                statements(fn.body, env)
                actual = None
            except Return as result:
                actual = bounded(result.args[0])
            if not equivalent(actual, expected) or args != inputs:
                return False, "functional-mismatch"
        return True, "verified-fixtures"
    except Exception:
        return False, "interpreter-rejected"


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
    except SandboxPreflightDenied as exc:
        # Only a fixed allowlisted diagnostic is exposed. No daemon output,
        # local paths or environment variables are included.
        LOG.warning("Guardian sandbox preflight refused: %s", exc.code)
        return False, "Guardian: sandbox preflight refused [" + exc.code + "]; no host fallback."
    except Exception:
        LOG.warning("Guardian sandbox unavailable or failed", exc_info=True)
        return False, "Guardian: isolated execution failed; no host fallback."
    finally:
        _LOCK.release()


_RUST_APPROVED = os.environ.get("BLACKCHPOK_GUARDIAN_RUST", "") == "1"


def rust_diagnostic_locations(value):
    """Only typed positions; never forward compiler messages or file names."""
    import re
    if type(value) is not list:
        return []
    result = []
    for row in value[:16]:
        if type(row) is not dict or set(row) != {"code", "line", "column"}:
            continue
        code, line, column = row["code"], row["line"], row["column"]
        if (isinstance(code, str) and (code == "syntax" or re.fullmatch(r"E[0-9]{4}", code))
                and type(line) is int and 1 <= line <= 65536
                and type(column) is int and 1 <= column <= 65536 and row not in result):
            result.append(dict(row))
    return result


def rust_machine_suggestions(value, source):
    """Validate a bounded local patch receipt without applying or executing it."""
    if type(value) is not list or not 1 <= len(value) <= 4:
        return []
    result = []
    for group in value:
        if type(group) is not list or not 1 <= len(group) <= 8:
            continue
        checked = []
        for row in group:
            if type(row) is not dict or set(row) != {"start", "end", "replacement"}:
                break
            start, end, replacement = row["start"], row["end"], row["replacement"]
            if (type(start) is not int or type(end) is not int
                    or not 0 <= start <= end <= len(source)
                    or type(replacement) is not str or "\r" in replacement or "\x00" in replacement):
                break
            try:
                if len(replacement.encode("utf8")) > 256:
                    break
                source[:start].decode("utf8")
                source[:end].decode("utf8")
            except UnicodeError:
                break
            checked.append(dict(row))
        if len(checked) != len(group):
            continue
        checked.sort(key=lambda row: (row["start"], row["end"]))
        if any(left["end"] > right["start"] or left["start"] == right["start"]
               for left, right in zip(checked, checked[1:])):
            continue
        if checked not in result:
            result.append(checked)
    return result


# Cache negative compiler evidence only, never successful acceptance.
_RUST_FAILURE_CACHE = OrderedDict()
_RUST_FAILURE_LOCK = Lock()


def compile_rust_snapshot(source, *, stop=None):
    """Compile metadata only in a separately approved offline container."""
    import hashlib
    import json
    import re
    from .endpoint_security import scan_findings

    receipt = {"state": "blocked", "codes": [], "target": "linux-container"}
    if type(source) is not str or not source.strip():
        return dict(receipt, reason="invalid-source")
    try:
        raw = source.encode("utf-8")
    except UnicodeError:
        return dict(receipt, reason="invalid-source")
    receipt["sha256"] = hashlib.sha256(raw).hexdigest()
    if stop is not None and not callable(stop):
        return dict(receipt, reason="invalid-cancellation")
    if stop is not None and stop():
        return dict(receipt, state="cancelled", reason="cancelled")
    if len(raw) > 64 * 1024 or scan_findings(source):
        return dict(receipt, reason="guardian-policy")
    if re.search(r"\b(?:include|include_str|include_bytes|env|option_env)\s*!|\bextern\s+crate\b", source):
        return dict(receipt, reason="unsupported-dependency")
    if not _RUST_APPROVED or _CONFIG[2] != "1" or not all(_CONFIG[:2]) or _UNCERTAIN:
        return dict(receipt, reason="isolation-unavailable")
    cache_key = (_CONFIG[0], _CONFIG[1], "rust-metadata-v1", "1.85.1", receipt["sha256"])
    with _RUST_FAILURE_LOCK:
        cached = _RUST_FAILURE_CACHE.get(cache_key)
        if cached is not None:
            _RUST_FAILURE_CACHE.move_to_end(cache_key)
            return dict(deepcopy(cached), cache_hit=True)
    payload = json.dumps({"protocol": "rust-metadata-v1", "source": source},
                         ensure_ascii=False).encode("utf-8")
    if len(payload) > 128 * 1024:
        return dict(receipt, reason="input-limit")
    ok, body = run(payload, timeout=60, stop=stop)
    if stop is not None and stop():
        return dict(receipt, state="cancelled", reason="cancelled")
    if not ok:
        return dict(receipt, reason="sandbox-unavailable")
    try:
        data = json.loads(body)
        if (type(data) is not dict or data.get("protocol") != "rust-metadata-v1"
                or data.get("sha256") != receipt["sha256"]
                or data.get("compiler") != "1.85.1"
                or data.get("state") not in ("compiled", "failed", "blocked")
                or type(data.get("codes")) is not list
                or len(data["codes"]) > 32
                or any(type(code) is not str or not re.fullmatch(r"E[0-9]{4}", code)
                       for code in data["codes"])):
            raise ValueError("invalid receipt")
        verified = dict(receipt, state=data["state"], codes=data["codes"],
                        locations=rust_diagnostic_locations(data.get("locations", [])),
                        compiler="1.85.1", image=_CONFIG[1],
                        reason="compiler-" + data["state"])
        if verified["state"] == "failed" and "suggestions" in data:
            verified["suggestions"] = rust_machine_suggestions(data["suggestions"], raw)
        if verified["state"] == "failed" and (verified["codes"] or verified["locations"]):
            with _RUST_FAILURE_LOCK:
                _RUST_FAILURE_CACHE[cache_key] = deepcopy(verified)
                _RUST_FAILURE_CACHE.move_to_end(cache_key)
                while len(_RUST_FAILURE_CACHE) > 128:
                    _RUST_FAILURE_CACHE.popitem(last=False)
        return verified
    except (ValueError, TypeError, KeyError):
        return dict(receipt, reason="invalid-sandbox-receipt")


# Separate operator opt-in for tool-containing, reviewed immutable images.
_TRANSPILERS_APPROVED = os.environ.get("BLACKCHPOK_GUARDIAN_TRANSPILERS", "") == "1"
TRANSPILERS = ("py2many", "depyler")


def transpilers_available():
    return bool(_TRANSPILERS_APPROVED and _RUST_APPROVED and _CONFIG[2] == "1"
                and all(_CONFIG[:2]) and not _UNCERTAIN)


def transpile_rust_snapshot(source, engine, *, stop=None):
    """Fixed offline conversion only. No arbitrary command or host fallback."""
    import base64
    import hashlib
    import json
    from . import secrets
    if (not transpilers_available() or engine not in TRANSPILERS
            or type(source) is not str or not source.strip()
            or (stop is not None and not callable(stop))
            or (callable(stop) and stop())):
        return None
    try:
        raw = source.encode("utf8")
        if len(raw) > 16 * 1024 or secrets.redact(source) != source or "\x00" in source:
            return None
        digest = hashlib.sha256(raw).hexdigest()
        payload = json.dumps({"protocol": "python-rust-transpile-v1", "engine": engine,
                              "source": source}, ensure_ascii=True).encode("ascii")
        ok, body = run(payload, timeout=45, stop=stop)
        if not ok or (callable(stop) and stop()):
            return None
        data = json.loads(body)
        if (type(data) is not dict or set(data) != {"protocol", "engine", "source_sha256", "rust_b64"}
                or data["protocol"] != "python-rust-transpile-v1" or data["engine"] != engine
                or data["source_sha256"] != digest or type(data["rust_b64"]) is not str
                or len(data["rust_b64"]) > 16000):
            return None
        code = base64.b64decode(data["rust_b64"], validate=True).decode("utf8")
        if not code.strip() or "\x00" in code or len(code.encode("utf8")) > 12*1024:
            return None
        return code
    except (OSError, ValueError, TypeError, UnicodeError, RecursionError):
        return None


# A reviewed image binds all vendor sources; the profile binds the manifest
# and lock bytes. Neither value may come from model output.
_CARGO_PROFILE = os.environ.get("BLACKCHPOK_GUARDIAN_CARGO_PROFILE", "")


def cargo_profile():
    import re
    if (_RUST_APPROVED and _CONFIG[2] == "1" and all(_CONFIG[:2]) and not _UNCERTAIN
            and re.fullmatch(r"[a-f0-9]{64}", _CARGO_PROFILE)):
        return _CARGO_PROFILE
    return None


def check_cargo_snapshot(source, *, stop=None):
    """Dependency-aware check, separate from ordinary rustc metadata."""
    import hashlib
    import json
    import re
    from .endpoint_security import scan_findings
    profile = cargo_profile()
    receipt = {"state": "blocked", "codes": [], "target": "linux-cargo-container",
               "profile": profile, "image": _CONFIG[1]}
    if not profile or type(source) is not str or not source.strip():
        return dict(receipt, reason="cargo-profile-unavailable")
    if stop is not None and not callable(stop):
        return dict(receipt, reason="invalid-cancellation")
    try:
        raw = source.encode("utf8")
        receipt["sha256"] = hashlib.sha256(raw).hexdigest()
        if (len(raw) > 64*1024 or scan_findings(source)
                or re.search(r"\b(?:include|include_str|include_bytes|env|option_env)\s*!", source)):
            return dict(receipt, reason="guardian-policy")
        if stop is not None and stop():
            return dict(receipt, state="cancelled", reason="cancelled")
        cache_key = (_CONFIG[0], _CONFIG[1], "rust-cargo-check-v1", "1.85.1", profile, receipt["sha256"])
        with _RUST_FAILURE_LOCK:
            cached = _RUST_FAILURE_CACHE.get(cache_key)
            if cached is not None:
                _RUST_FAILURE_CACHE.move_to_end(cache_key)
                return dict(deepcopy(cached), cache_hit=True)
        payload = json.dumps({"protocol": "rust-cargo-check-v1", "source": source,
                              "profile": profile}, ensure_ascii=False).encode("utf8")
        if len(payload) > 128*1024:
            return dict(receipt, reason="input-limit")
        ok, body = run(payload, timeout=60, stop=stop)
        if stop is not None and stop():
            return dict(receipt, state="cancelled", reason="cancelled")
        if not ok:
            return dict(receipt, reason="sandbox-unavailable")
        data = json.loads(body)
        if (type(data) is not dict or data.get("protocol") != "rust-cargo-check-v1"
                or data.get("sha256") != receipt["sha256"] or data.get("profile") != profile
                or data.get("compiler") != "1.85.1" or data.get("state") not in ("compiled", "failed", "blocked")
                or not isinstance(data.get("codes"), list) or len(data["codes"]) > 32
                or any(not isinstance(code, str) or not re.fullmatch(r"E[0-9]{4}", code)
                       for code in data["codes"])):
            return dict(receipt, reason="invalid-sandbox-receipt")
        verified = dict(receipt, state=data["state"], codes=data["codes"], compiler="1.85.1",
                        reason="cargo-"+data["state"])
        if "locations" in data:
            verified["locations"] = rust_diagnostic_locations(data["locations"])
        if verified["state"] == "failed" and "suggestions" in data:
            verified["suggestions"] = rust_machine_suggestions(data["suggestions"], raw)
        if verified["state"] == "failed" and verified["codes"]:
            with _RUST_FAILURE_LOCK:
                _RUST_FAILURE_CACHE[cache_key] = deepcopy(verified)
                _RUST_FAILURE_CACHE.move_to_end(cache_key)
                while len(_RUST_FAILURE_CACHE) > 128:
                    _RUST_FAILURE_CACHE.popitem(last=False)
        return verified
    except (OSError, ValueError, TypeError, RecursionError):
        return dict(receipt, reason="invalid-sandbox-receipt")
