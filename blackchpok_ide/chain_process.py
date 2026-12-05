"""Exclusive process ownership of a live chain directory.

Cooperating IDE and standalone entry points share this OS-managed lock.
Keep it until process termination, not merely until a UI window disappears.
"""
from __future__ import annotations

import atexit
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
        _HELD[path] = lease


def _release_at_exit() -> None:
    with _LOCK:
        for lease in _HELD.values():
            lease.__exit__(None, None, None)
        _HELD.clear()


atexit.register(_release_at_exit)
