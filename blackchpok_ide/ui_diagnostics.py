# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-06/08 QA-01 compile source without execution, bound source reads and handle audit publication failures.
"""Non-destructive UI diagnostics: inspect actual controls and compile source."""
from __future__ import annotations

import logging
import threading
import time
import tkinter as tk
from pathlib import Path

from . import commands, widgets


def audit_action_bindings(root):
    """Inspect callbacks without executing actions or mistaking static icons for buttons."""
    findings = []
    stack = [root]
    while stack:
        widget = stack.pop()
        stack.extend(widget.winfo_children())
        if isinstance(widget, (widgets.HoverLabel, widgets.IconButton, widgets.IconRailButton)):
            callback = getattr(widget, "_command", getattr(widget, "_cmd", None))
            if callback is None and not isinstance(widget, widgets.IconRailButton):
                # Static icon labels deliberately have no callback and no
                # keyboard focus. A focusable control must have an action.
                if str(widget.cget("takefocus")) not in ("1", "True", "true"):
                    continue
            findings.append((callable(callback), str(widget)))
        elif widget.winfo_class() in ("Button", "TButton"):
            findings.append((bool(widget.cget("command")), str(widget)))
    return findings


def audit_header_geometry(header):
    """Measure real mapped groups; detect clipping and overlapping rectangles."""
    findings = []
    bounds = []
    for index, group in enumerate(getattr(header, "_header_groups", ())):
        if not group.winfo_ismapped():
            continue
        x, y = group.winfo_x(), group.winfo_y()
        w, h = group.winfo_width(), group.winfo_height()
        name = f"Header group {index + 1}"
        fits = (x >= 0 and y >= 0 and x + w <= header.winfo_width()
                and y + h <= header.winfo_height()
                and w >= group.winfo_reqwidth() and h >= group.winfo_reqheight())
        findings.append((fits, f"{name}: bounds / content"))
        for other, ox, oy, ow, oh in bounds:
            overlap = x < ox + ow and ox < x + w and y < oy + oh and oy < y + h
            findings.append((not overlap, f"{name} vs {other}: non-overlap"))
        bounds.append((name, x, y, w, h))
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
        for ok, detail in audit_header_geometry(header_bar):
            record(ok, detail)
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
        try:
            top.clipboard_clear()
            top.clipboard_append(result)
        except tk.TclError:
            logging.getLogger(__name__).warning("UI audit clipboard unavailable")
            top.set_status(f"Аудит: {sum(checks)}/{len(checks)}. Буфер недоступний.")
        else:
            top.set_status(f"Аудит прив'язок та синтаксису: {sum(checks)}/{len(checks)}. Звіт у буфері.")

    def work():
        try:
            package = Path(__file__).resolve().parent
            sources = sorted(package.rglob("*.py"))
            if not sources:
                report.append("[SKIP] Python compilation: source unavailable")
            for path in sources:
                try:
                    from .skill_security import read_bounded_bytes
                    raw = read_bounded_bytes(path, package, limit=8*1024*1024)
                    compile(raw, str(path), "exec", dont_inherit=True)
                    record(True, f"Python compilation: {path.relative_to(package)}")
                except (SyntaxError, OSError, ValueError, RecursionError, MemoryError) as exc:
                    record(False, f"Python compilation: {path.name}: {type(exc).__name__}")
        except Exception as exc:
            record(False, f"Source audit unavailable: {type(exc).__name__}")
        finally:
            report.append(f"=== {sum(checks)}/{len(checks)} checks | {time.perf_counter() - started:.2f}s ===")
            top._ui_call(publish)

    try:
        threading.Thread(target=work, daemon=True, name="ui-binding-audit").start()
    except BaseException:
        top._ui_audit_busy = False
        raise
