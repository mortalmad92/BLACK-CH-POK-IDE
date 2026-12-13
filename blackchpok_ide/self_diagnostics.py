# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Compile source without execution, distinguish packaged source absence, report publication failures.
"""Silent startup self-diagnostics for BlackChpok IDE 3.1.0.
Prints errors to stderr and records a bounded ledger audit in the application profile.
"""

from __future__ import annotations

import datetime
import importlib
from pathlib import Path
import logging
import tokenize
import sys
import threading


MODULES_TO_CHECK = (
    "blackchpok_ide.config",
    "blackchpok_ide.hardware",
    "blackchpok_ide.swarm_mesh",
    "blackchpok_ide.swarm_p2p",
    "blackchpok_ide.wallet_dialog",
)


def run_startup_diagnostics(log_path: Path | None = None, *, publish=None) -> list[str]:
    """Runs fast syntax, module import, and blockchain integrity checks at startup."""
    errors: list[str] = []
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

    ts = datetime.datetime.now().strftime("%Y-%m-%d %H:%M:%S")
    if errors:
        body = (f"=== BlackChpok IDE 3.1.0 DIAGNOSTIC ERRORS ({ts}) ===\n"
                f"Source compilation: {source_status}; ledger audit: {ledger_status}\n"
                + "\n\n".join(errors) + "\n")
    else:
        body = (f"[{ts}] 0 diagnostic errors; source compilation: {source_status}; "
                f"ledger audit: {ledger_status}.\n")

    def write_report():
        try:
            write_text_atomic(report_file, body)
        except Exception:
            logging.getLogger(__name__).warning("Startup diagnostic report could not be saved")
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
