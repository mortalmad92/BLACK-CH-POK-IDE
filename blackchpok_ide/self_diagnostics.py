# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Compile source without execution, distinguish packaged source absence, report publication failures.
"""Bounded startup self-diagnostics for BlackChpok IDE 3.1.0.
Reports actual results to the startup console, terminal panel and profile.
"""

from __future__ import annotations

import datetime
import importlib
from pathlib import Path
import logging
import tokenize
import sys
import threading
import time


MODULES_TO_CHECK = (
    "blackchpok_ide.config",
    "blackchpok_ide.hardware",
    "blackchpok_ide.swarm_mesh",
    "blackchpok_ide.swarm_p2p",
    "blackchpok_ide.wallet_dialog",
)



# Immutable, process-local display snapshot. Only the existing diagnostic
# publisher updates it; the GUI reads it on its own event loop, never on a
# background thread. Nothing is restored from an older session's report.
_latest_summary: tuple[str, ...] = ()


def latest_startup_summary() -> tuple[str, ...]:
    return _latest_summary


def point_edit_smoke() -> tuple[str, list[str]]:
    """Exercise the actual selected backend on tiny in-memory fixtures only."""
    started = time.perf_counter()
    try:
        from . import point_edit as pe
        backend = pe.runtime_backend()
        if backend not in ("python", "rust"):
            raise ValueError("unknown backend")
    except Exception:
        return "Point Edit [unknown]: NOT CHECKED", ["[POINT EDIT] Backend unavailable."]

    base = b"x\r\n"
    edit = (0, 3, b"y\r\n")

    def rejects_split_crlf():
        try:
            pe.apply_changes(base, [(2, 3, b"")])
        except ValueError:
            return True
        return False

    checks = (
        ("line_span", lambda: pe.line_span(base, 1, 1) == (0, 3)),
        ("line_change", lambda: pe.line_change(base, 1, 1, "y") == edit),
        ("exact_changes", lambda: pe.exact_changes(base, "x", "y") == ((0, 1, b"y"),)),
        ("append_text", lambda: pe.append_text(base, "y") == b"x\r\ny\r\n"),
        ("apply_changes", lambda: pe.apply_changes(base, [edit]) == b"y\r\n"),
        ("reject_split_crlf", rejects_split_crlf),
    )
    failed = []
    for name, check in checks:
        try:
            passed = check() is True
        except Exception:
            passed = False
        if not passed:
            failed.append(f"[POINT EDIT] {name} failed.")
    label = "Rust" if backend == "rust" else "Python"
    status = "FAIL" if failed else "PASS"
    elapsed = (time.perf_counter() - started) * 1000
    return (f"Point Edit [{label}]: {status} {len(checks)-len(failed)}/{len(checks)} "
            f"({elapsed:.2f} ms; startup smoke only)", failed)


def image_rust_smoke() -> tuple[str, list[str]]:
    """Exercise the selected native image operations; no disk or model work."""
    from . import point_edit as pe
    from . import multiscale
    try:
        png, rgb = pe.native_png_backend(), pe.native_rgb_backend()
        frame = pe.native_png_frame_backend()
        if png != "rust" and rgb != "rust" and frame != "rust":
            return "Image kernels: Python (Rust not selected)", []
        checks = []
        if frame == "rust":
            checks.append(pe.native_png_frame(bytes([0,1,2,3,255,2,4,5,6,1]), 1, 2, 4)
                          == bytes([1,2,3,5,7,9]))
        if png == "rust":
            row, prev = bytes([10,20,30,2,3,4]), bytes([1,2,3,4,5,6])
            for kind, expected in enumerate(([10,20,30,12,23,34],
                                             [11,22,33,6,8,10],
                                             [10,21,31,9,16,22],
                                             [11,22,33,13,25,37]), 1):
                checks.append(pe.native_png_row(row, prev, 3, kind) == bytes(expected))
        if rgb == "rust":
            pixels = bytes([10,20,30,30,40,50,50,60,70,70,80,90])
            checks.extend((
                multiscale.crop_rgb(pixels, 2, 2, (1,0,2,2)) == (1,2,bytes([30,40,50,70,80,90])),
                multiscale.resize_rgb(pixels, 2, 2, 1, 1) == (1,1,bytes([40,50,60])),
            ))
        passed = sum(checks)
        errors = [] if passed == len(checks) else ["[IMAGE] Native image kernel mismatch."]
        return (f"Image kernels [PNG={png}; RGB={rgb}; PNG frame={frame}]: "
                f"{'FAIL' if errors else 'PASS'} {passed}/{len(checks)} (startup smoke only)", errors)
    except Exception as exc:
        return f"Image kernels: FAIL ({type(exc).__name__})", ["[IMAGE] Native image check failed."]


def run_startup_diagnostics(log_path: Path | None = None, *, publish=None) -> list[str]:
    """Runs fast syntax, module import, and blockchain integrity checks at startup."""
    errors: list[str] = []
    point_status, point_errors = point_edit_smoke()
    errors.extend(point_errors)
    image_status, image_errors = image_rust_smoke()
    errors.extend(image_errors)
    pkg_dir = Path(__file__).resolve().parent
    from .config import app_data_dir, write_text_atomic
    report_file = log_path or (app_data_dir() / "diagnostic_report.log")
    ledger_status = "NOT_CHECKED"

    # Compile without executing modules or writing bytecode. Unlike ast.parse,
    # this checks context-dependent syntax (e.g. return outside a function).
    sources = sorted(pkg_dir.glob("*.py"))
    source_status = f"CHECKED_{len(sources)}" if sources else "NOT_CHECKED_NO_SOURCES"
    for py_file in sources:
        try:
            with tokenize.open(py_file) as source:
                compile(source.read(), py_file.name, "exec", dont_inherit=True)
        except Exception as exc:
            errors.append(f"[SYNTAX/COMPILE] {py_file.name}: {type(exc).__name__}")

    # 2. Import core modules
    for mod_name in MODULES_TO_CHECK:
        try:
            importlib.import_module(mod_name)
        except Exception as exc:
            errors.append(f"[IMPORT] {mod_name}: {type(exc).__name__}")

    # 3. Verify local CHPOK blockchain & Ed25519 crypto
    try:
        from blackchpok_ide import swarm_mesh
        priv, pub = swarm_mesh.generate_ed25519_keypair("startup_diag_probe")
        sig = swarm_mesh.sign_ed25519_message(priv, "ping")
        if not swarm_mesh.verify_ed25519_signature(pub, "ping", sig):
            errors.append("[CRYPTO] Ed25519 signature self-check failed.")
        # Do not construct a live chain: its constructor can migrate keys,
        # synchronize Drive and publish ledger state before the process lock.
        from .ledger_audit import audit_file
        ledger = swarm_mesh.default_chain_dir(create=False) / "chpok_ledger.json"
        if ledger.exists() or ledger.is_symlink():
            report = audit_file(ledger)
            ledger_status = str(report["code"])
            if report["status"] != "PASS":
                errors.append(f"[BLOCKCHAIN] Read-only audit blocked ({ledger_status}).")
        else:
            ledger_status = "NOT_CHECKED_NO_LEDGER"
    except Exception:
        ledger_status = "AUDIT_UNAVAILABLE"
        errors.append("[BLOCKCHAIN] Read-only startup audit unavailable.")

    benchmark_lines, benchmark_raw = (), None
    if point_errors:
        benchmark_lines = ("Point Edit benchmark: NOT RUN (smoke failed)",)
    else:
        try:
            from .bench import active_point_edit_benchmark
            benchmark_lines, benchmark_raw = active_point_edit_benchmark()
        except Exception as exc:
            benchmark_lines = (f"Point Edit benchmark: FAIL ({type(exc).__name__})",)
            errors.append("[POINT EDIT] Benchmark failed.")

    summary = (point_status, image_status, *benchmark_lines,
               f"Source compilation: {source_status}; ledger audit: {ledger_status}",
               f"Startup diagnostics: {len(errors)} error(s); full suite NOT RUN")
    ts = datetime.datetime.now().strftime("%Y-%m-%d %H:%M:%S")
    if errors:
        body = (f"=== BlackChpok IDE 3.1.0 DIAGNOSTIC ERRORS ({ts}) ===\n"
                f"Source compilation: {source_status}; ledger audit: {ledger_status}\n"
                + point_status + "\n" + "\n\n".join(errors) + "\n")
    else:
        body = (f"[{ts}] 0 diagnostic errors; source compilation: {source_status}; "
                f"ledger audit: {ledger_status}.\n{point_status}\n")

    body += image_status + "\n" + "\n".join(benchmark_lines) + "\n"
    disk_body = body
    if benchmark_raw is not None:
        import json
        disk_body += "BENCHMARK_RAW " + json.dumps(benchmark_raw, sort_keys=True) + "\n"

    def write_report():
        global _latest_summary
        try:
            write_text_atomic(report_file, disk_body)
        except Exception:
            logging.getLogger(__name__).warning("Startup diagnostic report could not be saved")
        _latest_summary = summary
        logger = logging.getLogger("blackchpok.tests")
        for line in summary:
            logger.info("%s", line)
        if errors and sys.stderr is not None:
            try:
                print(body, file=sys.stderr, flush=True)
            except (OSError, ValueError):
                logging.getLogger(__name__).warning("Startup diagnostic output unavailable")

    if publish is None:
        write_report()
    else:
        publish(write_report)
    return errors


class DiagnosticWorker(threading.Thread):
    """Cancellation fences publication, not ongoing read-only computation."""
    def __init__(self, log_path: Path | None):
        super().__init__(target=run_startup_diagnostics, args=(log_path,),
                         kwargs={"publish": self._publish}, daemon=True,
                         name="BlackChpokSelfDiag")
        self._publication_lock = threading.Lock()
        self._cancelled = False

    def _publish(self, writer):
        with self._publication_lock:
            if not self._cancelled:
                writer()

    def cancel_publication(self) -> None:
        """After return, this worker cannot write a late diagnostic report."""
        with self._publication_lock:
            self._cancelled = True


def start_background_diagnostics(log_path: Path | None = None) -> DiagnosticWorker:
    """Start explicitly requested read-only diagnostics, not an import hook."""
    worker = DiagnosticWorker(log_path)
    worker.start()
    return worker
