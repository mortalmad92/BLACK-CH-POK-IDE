"""Expose bounded unittest stacks in CI without changing test verdicts."""
from __future__ import annotations

import faulthandler
import math
import os
import sys
import threading

import run_tests


MAX_THREADS = 32
MAX_FRAMES = 64
MAX_LABEL = 500
MAX_DUMP_BYTES = 64 * 1024
WATCHDOG_NAME = "ci-stack-watchdog"


def _frame_snapshot():
    """Copy metadata under Python execution; retain no frames for output/waits."""
    observed = sys._current_frames()
    frame = None
    rows = []
    try:
        observer = threading.get_ident()
        for identifier in sorted(observed):
            if identifier == observer:
                continue
            if len(rows) >= MAX_THREADS:
                break
            frame = observed[identifier]
            stack = []
            for _ in range(MAX_FRAMES):
                if frame is None:
                    break
                stack.append((frame.f_code.co_filename[:MAX_LABEL], frame.f_lineno,
                              frame.f_code.co_name[:MAX_LABEL]))
                frame = frame.f_back
            rows.append((identifier, tuple(stack)))
        return tuple(rows)
    finally:
        # In particular, don't leave the observer's own frame in a cycle or
        # retain completed GUI test frames while doing stderr I/O or waiting.
        frame = None
        observed.clear()


def _watch(stop, timeout, descriptor):
    while not stop.wait(timeout):
        try:
            snapshot = _frame_snapshot()
            lines = [f"Timeout ({timeout:g}s): diagnostic thread snapshot; runner continues."]
            for identifier, stack in snapshot:
                lines.append(f"Thread 0x{identifier:x} (most recent call first):")
                for filename, lineno, name in stack:
                    lines.append(f"  File {ascii(filename)}, line {lineno} in {ascii(name)}")
            payload = ("\n".join(lines) + "\n").encode("ascii")
            if len(payload) > MAX_DUMP_BYTES:
                note = b"\n  ... diagnostic output truncated.\n"
                payload = payload[:MAX_DUMP_BYTES - len(note)] + note
            remaining = memoryview(payload)
            # A blocked CI pipe must not leave a daemon holding Python's
            # buffered stderr lock during interpreter shutdown.
            while remaining and not stop.is_set():
                written = os.write(descriptor, remaining[:4096])
                if written <= 0:
                    return
                remaining = remaining[written:]
        except Exception:
            # A closed/unavailable diagnostic stream cannot replace the test
            # verdict. The workflow's hard timeout still covers a true stall.
            return


def _diagnostic_descriptor(stream):
    """No buffered-stream fallback: a missing/closed descriptor is unavailable."""
    try:
        descriptor = stream.fileno()
        if type(descriptor) is not int or descriptor < 0:
            return None
        os.fstat(descriptor)
        return descriptor
    except (AttributeError, OSError, TypeError, ValueError, RuntimeError):
        return None


def _enable_fatal_handler(descriptor):
    """Own a fatal handler only when none already exists."""
    if faulthandler.is_enabled():
        return False
    try:
        faulthandler.enable(file=descriptor, all_threads=True)
        return True
    except (AttributeError, OSError, TypeError, ValueError, RuntimeError):
        return False


def main(argv=None, *, timeout=120):
    interval = float(timeout)
    if not math.isfinite(interval) or interval <= 0:
        raise ValueError("The diagnostic interval must be positive and finite")
    # The asynchronous C frame walker can race changing/freeing interpreter
    # state. A Python observer takes a bounded metadata snapshot instead; the
    # existing CI job timeout remains the hard deadline, and every test runs.
    stream = sys.stderr
    descriptor = _diagnostic_descriptor(stream)
    if descriptor is None:
        return run_tests.main(argv)  # Safe periodic diagnostics unavailable.
    owned_fatal_handler = _enable_fatal_handler(descriptor)
    stop = threading.Event()
    worker = threading.Thread(target=_watch, args=(stop, interval, descriptor),
                              name=WATCHDOG_NAME, daemon=True)
    started = False
    try:
        try:
            worker.start()
            started = True
        except RuntimeError:
            pass  # Diagnostics being unavailable must not prevent the suite.
        return run_tests.main(argv)
    finally:
        stop.set()
        if started:
            worker.join(timeout=1)
        if owned_fatal_handler:
            faulthandler.disable()


if __name__ == "__main__":
    raise SystemExit(main())
