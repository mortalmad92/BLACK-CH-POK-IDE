"""Deterministic runtime checks; no natural-language intent classification."""
from __future__ import annotations

import json
import os
import shutil
import stat
import subprocess
from dataclasses import asdict, dataclass
from pathlib import Path


MAX_VALIDATION_BYTES = 4 * 1024 * 1024
MAX_VALIDATION_PATHS = 256
JS_SUFFIXES = frozenset({".js", ".mjs", ".cjs"})
VALIDATED_SUFFIXES = frozenset({".py", ".pyw", ".pyi", ".json"}) | JS_SUFFIXES
JS_CHECK_TIMEOUT = 5.0


@dataclass(frozen=True)
class Diagnostic:
    path: str
    code: str
    message: str
    line: int = 0
    column: int = 0


def _javascript_diagnostic(root: Path, relative: str, raw: bytes,
                           suffix: str) -> Diagnostic | None:
    """Parse source on stdin with an installed Node.js; never execute the file.

    No shell, package-manager invocation, project modules or NODE_OPTIONS.
    PATH is the installed-tool trust boundary; reject a workspace executable.
    """
    executable = shutil.which("node.exe" if os.name == "nt" else "node")
    if not executable:
        return Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                          "JavaScript syntax checking requires installed Node.js")
    try:
        node = Path(executable).resolve(strict=True)
        if node.is_relative_to(root) or not node.is_file():
            return Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                              "Node.js executable is not outside the workspace")
        env = {k: val for k, val in os.environ.items()
               if k.upper() not in {"NODE_OPTIONS", "NODE_PATH"}}
        # .js may be a browser script or ES module. Accept either syntax;
        # actual script/module loading and browser behavior require separate tests.
        modes = ("module",) if suffix == ".mjs" else (
            ("commonjs",) if suffix == ".cjs" else ("commonjs", "module"))
        for mode in modes:
            result = subprocess.run(
                [str(node), "--check", "--input-type=" + mode],
                input=raw, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                cwd=str(node.parent), env=env, timeout=JS_CHECK_TIMEOUT,
                shell=False, check=False,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
            if result.returncode == 0:
                return None
            # Infrastructure failures must not be mistaken for syntax failures.
            stderr = result.stderr.decode("utf-8", errors="replace")
            if "SyntaxError:" not in stderr:
                return Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                                  "Node.js syntax checker failed")
        import re
        line_match = re.search(r"(?m)^\[stdin\]:(\d+)", stderr)
        message = next((line.strip() for line in stderr.splitlines()
                        if line.startswith("SyntaxError:")), "JavaScript syntax error")
        return Diagnostic(relative, "JAVASCRIPT_SYNTAX", message[:300],
                          int(line_match.group(1)) if line_match else 0)
    except (OSError, subprocess.TimeoutExpired, ValueError):
        return Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                          "Node.js syntax checker unavailable or timed out")


def workspace_diagnostics(root: Path, paths: list[str]) -> list[Diagnostic]:
    """Check changed Python/JSON/JavaScript files without running project code."""
    root = root.resolve()
    diagnostics: list[Diagnostic] = []
    seen = set()
    for relative in paths:
        if relative in seen:
            continue
        if len(seen) >= MAX_VALIDATION_PATHS:
            diagnostics.append(Diagnostic("", "VALIDATION_LIMIT",
                                          "Too many changed paths to validate safely"))
            break
        seen.add(relative)
        try:
            target = (root / relative).resolve()
            if not target.is_relative_to(root):
                diagnostics.append(Diagnostic(relative, "OUTSIDE_WORKSPACE",
                                              "Path escapes workspace"))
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
            with target.open("rb") as stream:
                raw = stream.read(MAX_VALIDATION_BYTES + 1)
            after = target.stat()
            if len(raw) > MAX_VALIDATION_BYTES:
                diagnostics.append(Diagnostic(relative, "VALIDATION_LIMIT",
                                              "Source exceeds syntax validation size limit"))
                continue
            if ((before.st_dev, before.st_ino, before.st_size, before.st_mtime_ns)
                    != (after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns)):
                diagnostics.append(Diagnostic(relative, "VALIDATION_UNAVAILABLE",
                                              "Source changed during validation"))
                continue
            if suffix in JS_SUFFIXES:
                diagnostic = _javascript_diagnostic(root, relative, raw, suffix)
                if diagnostic is not None:
                    diagnostics.append(diagnostic)
            elif suffix == ".json":
                json.loads(raw.decode("utf-8-sig"))
            else:
                # Python's compiler handles the source encoding declaration.
                compile(raw, relative, "exec", dont_inherit=True)
        except SyntaxError as exc:
            diagnostics.append(Diagnostic(relative, "PYTHON_SYNTAX", exc.msg,
                                          exc.lineno or 0, exc.offset or 0))
        except json.JSONDecodeError as exc:
            diagnostics.append(Diagnostic(relative, "JSON_SYNTAX", exc.msg,
                                          exc.lineno, exc.colno))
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
    return finish_reason.lower() in {
        "length", "max_tokens", "max_output_tokens", "content_filter",
        "safety", "cancelled", "incomplete", "error",
    }
