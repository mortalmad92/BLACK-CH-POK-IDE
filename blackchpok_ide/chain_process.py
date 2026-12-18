# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Release native lease if registration fails and continue cleanup of remaining leases.
"""Exclusive process ownership of a live chain directory.

Cooperating IDE and standalone entry points share this OS-managed lock.
Keep it until process termination, not merely until a UI window disappears.
"""
from __future__ import annotations

import atexit
import logging
from pathlib import Path
import threading

from .wallet_process_lock import wallet_process_lock

_LOCK = threading.Lock()
_HELD = {}


def claim_chain_directory(directory: Path) -> None:
    path = Path(directory).resolve()
    with _LOCK:
        if path in _HELD:
            raise PermissionError("This process already owns a live chain session.")
        path.mkdir(parents=True, exist_ok=True)
        lease = wallet_process_lock(path / ".chain-process.lock")
        lease.__enter__()
        try:
            _HELD[path] = lease
        except BaseException:
            lease.__exit__(None, None, None)
            raise


def _release_at_exit() -> None:
    with _LOCK:
        for path in tuple(_HELD):
            lease = _HELD.pop(path)
            try:
                lease.__exit__(None, None, None)
            except Exception:
                logging.getLogger(__name__).exception("Chain process lock cleanup failed")


atexit.register(_release_at_exit)
