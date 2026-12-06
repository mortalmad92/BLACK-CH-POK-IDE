"""Silent startup self-diagnostics for BlackChpok IDE 3.1.0.
Prints errors to stderr and records a bounded ledger audit in the application profile.
"""

from __future__ import annotations

import datetime
import importlib
from pathlib import Path
import ast
import sys
import threading


MODULES_TO_CHECK = (
    "blackchpok_ide.config",
    "blackchpok_ide.hardware",
    "blackchpok_ide.swarm_mesh",
    "blackchpok_ide.swarm_p2p",
    "blackchpok_ide.wallet_dialog",
)


def run_startup_diagnostics(log_path: Path | None = None) -> list[str]:
    """Runs fast syntax, module import, and blockchain integrity checks at startup."""
    errors: list[str] = []
    pkg_dir = Path(__file__).resolve().parent
    from .config import app_data_dir, write_text_atomic
    report_file = log_path or (app_data_dir() / "diagnostic_report.log")
    ledger_status = "NOT_CHECKED"

    # 1. Bytecode compile check across all .py files in blackchpok_ide
    for py_file in sorted(pkg_dir.glob("*.py")):
        try:
            ast.parse(py_file.read_text(encoding='utf-8'), filename=py_file.name)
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
        header = f"=== BlackChpok IDE 3.1.0 DIAGNOSTIC ERRORS ({ts}) ===\n"
        body = header + f"Ledger audit: {ledger_status}\n" + "\n\n".join(errors) + "\n"
        try:
            write_text_atomic(report_file, body)
        except Exception:
            pass
        print(body, file=sys.stderr, flush=True)
    else:
        try:
            write_text_atomic(report_file, f"[{ts}] 0 diagnostic errors; ledger audit: {ledger_status}.\n")
        except Exception:
            pass
    return errors



def start_background_diagnostics(log_path: Path | None = None) -> threading.Thread:
    """Start explicitly requested read-only diagnostics, not an import hook."""
    worker = threading.Thread(
        target=run_startup_diagnostics,
        args=(log_path,),
        daemon=True,
        name="BlackChpokSelfDiag",
    )
    worker.start()
    return worker
