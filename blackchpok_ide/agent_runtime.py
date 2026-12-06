"""Deterministic runtime checks; no natural-language intent classification."""
from __future__ import annotations

import json
import stat
from dataclasses import asdict, dataclass
from pathlib import Path


MAX_VALIDATION_BYTES = 4 * 1024 * 1024
MAX_VALIDATION_PATHS = 256
VALIDATED_SUFFIXES = frozenset({".py", ".pyw", ".pyi", ".json"})


@dataclass(frozen=True)
class Diagnostic:
    path: str
    code: str
    message: str
    line: int = 0
    column: int = 0


def workspace_diagnostics(root: Path, paths: list[str]) -> list[Diagnostic]:
    """Check changed Python/JSON files without executing or modifying them."""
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
            if suffix == ".json":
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
