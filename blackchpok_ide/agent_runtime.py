# CHPOK-STABLE-REVIEW: 2026-12-16 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-02 QA-01 preserve path/revision checks; bound late Node results and exclude Node environment side effects.
"""Deterministic runtime checks; no natural-language intent classification."""
from __future__ import annotations

import json
import os
import re
import shutil
import stat
import subprocess
import time
from dataclasses import asdict, dataclass
from pathlib import Path


MAX_VALIDATION_BYTES = 4 * 1024 * 1024
MAX_VALIDATION_PATHS = 256
JS_SUFFIXES = frozenset({".js", ".mjs", ".cjs"})
VALIDATED_SUFFIXES = frozenset({".py", ".pyw", ".pyi", ".json"}) | JS_SUFFIXES
# Share one file budget between CommonJS/ESM instead of giving each process
# a fresh timeout. A cold Node startup can use the available file budget.
# Windows CI observed a cold Node process exceeding 10s. Keep a bounded
# shared budget and do not reinterpret timeouts as successful validation.
JS_CHECK_TIMEOUT = 20.0
JS_BATCH_TIMEOUT = 60.0


@dataclass(frozen=True)
class Diagnostic:
    path: str
    code: str
    message: str
    line: int = 0
    column: int = 0


def _javascript_diagnostic(root: Path, relative: str, raw: bytes,
                           suffix: str, *, batch_deadline: float | None = None
                           ) -> Diagnostic | None:
    """Parse source on stdin with an installed Node.js; never execute the file.

    No shell, package-manager invocation, project modules or NODE_OPTIONS.
    PATH is the installed-tool trust boundary; reject a workspace executable.
    Timeouts bound process communication, not OS process-creation latency.
    """
    file_deadline = time.monotonic() + JS_CHECK_TIMEOUT
    deadline = min(file_deadline, batch_deadline) if batch_deadline is not None else file_deadline
    budget = "batch" if batch_deadline is not None and batch_deadline <= file_deadline else "file"
    if time.monotonic() >= deadline:
        return Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                          f"JavaScript {budget} validation time budget exhausted")
    try:
        executable = shutil.which("node.exe" if os.name == "nt" else "node")
        if not executable:
            return Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                              "JavaScript syntax checking requires installed Node.js")
        node = Path(executable).resolve(strict=True)
        if node.is_relative_to(root) or not node.is_file():
            return Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                              "Node.js executable is not outside the workspace")
    except (OSError, ValueError, RuntimeError) as exc:
        return Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                          f"Node.js executable lookup failed ({type(exc).__name__})")

    # Node-specific inherited settings can enable coverage/cache writes,
    # preload modules or redirect warnings. Syntax checks need none of them.
    env = {k: val for k, val in os.environ.items()
           if not k.upper().startswith("NODE_")}
    # .js may be a browser script or ES module. Accept either syntax;
    # actual script/module loading and browser behavior require separate tests.
    modes = ("module",) if suffix == ".mjs" else (
        ("commonjs",) if suffix == ".cjs" else ("commonjs", "module"))
    for mode in modes:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            return Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                              f"JavaScript {budget} validation time budget exhausted before {mode}")
        try:
            result = subprocess.run(
                [str(node), "--check", "--input-type=" + mode],
                input=raw, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                cwd=str(node.parent), env=env, timeout=remaining,
                shell=False, check=False,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        except subprocess.TimeoutExpired:
            return Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                              f"Node.js syntax checker timed out in {mode} mode "
                              f"({remaining:.2f}s {budget} budget remaining)")
        except (OSError, ValueError) as exc:
            return Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                              f"Node.js syntax checker could not start in {mode} mode "
                              f"({type(exc).__name__})")
        # subprocess timeout does not include all OS creation/cleanup time.
        # Even a successful parser result arriving after the shared deadline
        # cannot establish an in-budget validation or permit a second mode.
        if time.monotonic() >= deadline:
            return Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                              f"JavaScript {budget} validation time budget exhausted during {mode}")
        if result.returncode == 0:
            return None
        # Only the ordinary parser failure with an actual diagnostic is syntax
        # evidence. Never echo infrastructure stderr, which may include source.
        stderr = result.stderr.decode("utf-8", errors="replace")
        syntax = re.search(r"(?m)^SyntaxError:[^\r\n]*", stderr)
        if result.returncode != 1 or syntax is None:
            return Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                              f"Node.js syntax checker failed in {mode} mode "
                              f"(exit {result.returncode}; no confirmed syntax result)")
    line_match = re.search(r"(?m)^\[stdin\]:(\d+)", stderr)
    return Diagnostic(relative, "JAVASCRIPT_SYNTAX", syntax.group(0)[:300],
                      int(line_match.group(1)) if line_match else 0)


def workspace_diagnostics(root: Path, paths: list[str]) -> list[Diagnostic]:
    """Check changed Python/JSON/JavaScript files without running project code."""
    root = root.resolve()
    diagnostics: list[Diagnostic] = []
    seen = set()
    javascript_deadline = None
    for relative in paths:
        if type(relative) is not str or not relative.strip():
            diagnostics.append(Diagnostic("", "VALIDATION_ERROR", "Invalid source path"))
            break
        if relative in seen:
            continue
        if len(seen) >= MAX_VALIDATION_PATHS:
            diagnostics.append(Diagnostic("", "VALIDATION_LIMIT",
                                          "Too many changed paths to validate safely"))
            break
        seen.add(relative)
        try:
            from .skill_security import checked_skill_path,read_bounded_bytes
            lexical=Path(os.path.abspath(root/relative))
            if not lexical.is_relative_to(root):
                diagnostics.append(Diagnostic(relative, "OUTSIDE_WORKSPACE",
                                              "Path escapes workspace"))
                continue
            try:
                target=checked_skill_path(lexical,root)
            except PermissionError:
                diagnostics.append(Diagnostic(relative,"VALIDATION_UNAVAILABLE",
                                              "Linked or inaccessible source path"))
                continue
            suffix = target.suffix.lower()
            if suffix not in VALIDATED_SUFFIXES:
                continue
            try:
                before = target.stat()
            except FileNotFoundError:
                continue  # Intentional deletion is allowed.
            if not stat.S_ISREG(before.st_mode):
                diagnostics.append(Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                                              "Expected a regular source file"))
                continue
            if before.st_size > MAX_VALIDATION_BYTES:
                diagnostics.append(Diagnostic(relative, "VALIDATION_LIMIT",
                                              "Source exceeds syntax validation size limit"))
                continue
            def revision(info):
                return (info.st_dev,info.st_ino,info.st_size,info.st_mtime_ns,info.st_ctime_ns)
            raw=read_bounded_bytes(target,root,limit=MAX_VALIDATION_BYTES)
            after=target.stat()
            if len(raw) > MAX_VALIDATION_BYTES:
                diagnostics.append(Diagnostic(relative, "VALIDATION_LIMIT",
                                              "Source exceeds syntax validation size limit"))
                continue
            if (revision(before)!=revision(after) or len(raw)!=after.st_size
                    or checked_skill_path(root/relative,root)!=target):
                diagnostics.append(Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                                              "Source changed during validation"))
                continue
            diagnostic=None
            try:
                if suffix in JS_SUFFIXES:
                    if javascript_deadline is None:
                        javascript_deadline=time.monotonic()+JS_BATCH_TIMEOUT
                    diagnostic=_javascript_diagnostic(
                        root,relative,raw,suffix,batch_deadline=javascript_deadline)
                elif suffix==".json":
                    json.loads(raw.decode("utf-8-sig"))
                else:
                    compile(raw,relative,"exec",dont_inherit=True)
            except SyntaxError as exc:
                diagnostic=Diagnostic(relative,"PYTHON_SYNTAX",exc.msg,
                                      exc.lineno or 0,exc.offset or 0)
            except json.JSONDecodeError as exc:
                diagnostic=Diagnostic(relative,"JSON_SYNTAX",exc.msg,exc.lineno,exc.colno)
            # Do not publish even a syntax error for an obsolete revision.
            if (checked_skill_path(lexical,root)!=target
                    or revision(target.stat())!=revision(after)
                    or read_bounded_bytes(target,root,limit=MAX_VALIDATION_BYTES)!=raw):
                diagnostics.append(Diagnostic(relative,"VALIDATION_UNAVAILABLE",
                                              "Source changed while syntax checker was running"))
            elif diagnostic is not None:
                diagnostics.append(diagnostic)
        except (OSError, ValueError, RuntimeError, RecursionError, OverflowError) as exc:
            diagnostics.append(Diagnostic(relative, "VALIDATION_ERROR", type(exc).__name__))
    return diagnostics


def validation_feedback(diagnostics: list[Diagnostic]) -> str:
    """Machine-readable evidence for the model, separate from user messages."""
    return json.dumps({"event": "workspace_validation",
                       "ok": not diagnostics,
                       "diagnostics": [asdict(item) for item in diagnostics]},
                      ensure_ascii=False)


def incomplete_reason(finish_reason: str) -> bool:
    """Provider protocol status, not words in the generated answer."""
    if not isinstance(finish_reason,str):
        return True
    return finish_reason.strip().lower() in {
        "length", "max_tokens", "max_output_tokens", "content_filter",
        "safety", "cancelled", "canceled", "incomplete", "error", "max_length",
        "invalid_tool_call",
    }
