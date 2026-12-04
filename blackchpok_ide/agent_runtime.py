"""Deterministic runtime checks; no natural-language intent classification."""
from __future__ import annotations

import json
from dataclasses import asdict, dataclass
from pathlib import Path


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
    for relative in dict.fromkeys(paths):
        try:
            target = (root / relative).resolve()
            if not target.is_relative_to(root):
                diagnostics.append(Diagnostic(relative, "OUTSIDE_WORKSPACE",
                                              "Path escapes workspace"))
                continue
            suffix = target.suffix.lower()
            if suffix not in {".py", ".pyw", ".pyi", ".json"}:
                continue
            if not target.exists():
                continue
            source = target.read_text(encoding="utf-8-sig")
            if suffix == ".json":
                json.loads(source)
            else:
                compile(source, str(target), "exec", dont_inherit=True)
        except SyntaxError as exc:
            diagnostics.append(Diagnostic(relative, "PYTHON_SYNTAX", exc.msg,
                                          exc.lineno or 0, exc.offset or 0))
        except json.JSONDecodeError as exc:
            diagnostics.append(Diagnostic(relative, "JSON_SYNTAX", exc.msg,
                                          exc.lineno, exc.colno))
        except (OSError, ValueError, RuntimeError) as exc:
            diagnostics.append(Diagnostic(relative, "VALIDATION_ERROR", str(exc)))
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
