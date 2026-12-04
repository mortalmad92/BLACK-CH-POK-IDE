"""Non-destructive UI diagnostics: inspect actual controls and compile source."""
from __future__ import annotations

import ast
import threading
import time
import tkinter as tk
from pathlib import Path

from . import commands, widgets


def audit_action_bindings(root):
    """Return findings for actionable Tk widgets, without executing user actions."""
    findings = []
    stack = [root]
    while stack:
        widget = stack.pop()
        stack.extend(widget.winfo_children())
        if isinstance(widget, (widgets.HoverLabel, widgets.IconButton, widgets.IconRailButton)):
            callback = getattr(widget, "_command", getattr(widget, "_cmd", None))
            if callback is not None or widget.winfo_ismapped():
                # HoverLabel can be an intentional static label; only a
                # pointer-style mapped widget is a potential missing action.
                if callback is None and str(widget.cget("cursor")) != "hand2":
                    continue
                findings.append((callable(callback), str(widget)))
        elif widget.winfo_class() in ("Button", "TButton"):
            findings.append((bool(widget.cget("command")), str(widget)))
    return findings


def run_full_ui_audit(header_bar) -> None:
    """Check bindings and source, not arbitrary writes, payments or model actions."""
    top = header_bar.winfo_toplevel()
    if getattr(top, "_ui_audit_busy", False):
        top.set_status("Аудит інтерфейсу вже виконується.")
        return
    top._ui_audit_busy = True
    started = time.perf_counter()
    report = ["=== BLACKCHPOK UI: CALLBACK / GEOMETRY / SOURCE AUDIT ===",
              "Binding checks do not prove that external services or every action succeeds."]
    checks = []
    def record(ok, text):
        checks.append(bool(ok))
        report.append(f"[{'OK' if ok else 'FAIL'}] {text}")

    try:
        for ok, name in audit_action_bindings(top):
            record(ok, f"Action binding: {name}")
        for command in commands.all_commands():
            record(callable(command.action), f"Registered command: {command.key}")
        for key, button in header_bar._buttons.items():
            if not button.winfo_ismapped():
                report.append(f"[SKIP] Header {key}: hidden by layout")
                continue
            left = button.winfo_rootx()
            right = left + button.winfo_width()
            record(top.winfo_rootx() <= left and right <= top.winfo_rootx() + top.winfo_width() + 8,
                   f"Header geometry: {key}")
        top.set_status("Перевіряю прив'язки UI та синтаксис Python…")
    except Exception:
        top._ui_audit_busy = False
        raise

    def publish():
        top._ui_audit_busy = False
        result = "\n".join(report)
        print(result, flush=True)
        top.clipboard_clear()
        top.clipboard_append(result)
        top.set_status(f"Аудит прив'язок та синтаксису: {sum(checks)}/{len(checks)}. Звіт у буфері.")

    def work():
        try:
            package = Path(__file__).resolve().parent
            for path in sorted(package.rglob("*.py")):
                try:
                    ast.parse(path.read_bytes(), filename=str(path))
                    record(True, f"Python syntax: {path.relative_to(package)}")
                except (SyntaxError, OSError) as exc:
                    record(False, f"Python syntax: {path.name}: {exc}")
            report.append(f"=== {sum(checks)}/{len(checks)} checks | {time.perf_counter() - started:.2f}s ===")
        finally:
            top._ui_call(publish)

    threading.Thread(target=work, daemon=True, name="ui-binding-audit").start()
