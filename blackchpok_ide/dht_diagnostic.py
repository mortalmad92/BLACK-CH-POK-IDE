# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: NET-01 support headless scheduling hosts while fencing destroyed real Tk widgets.
"""Read-only Mainline DHT diagnostics shared by the IDE's Tk controls."""
from __future__ import annotations

import threading
import time
import tkinter as tk

from . import dht_discovery, i18n, theme

# Only the Tk thread starts checks. DNS may outlive the UI deadline, so keep
# the worker slot occupied until the resolver actually returns.
_worker: threading.Thread | None = None


def check_dht(host: tk.Misc, status: tk.Label) -> None:
    global _worker
    if _worker is not None and _worker.is_alive():
        status.configure(text=i18n.tr("dht.busy"), fg=theme.WARN)
        return

    deadline = time.monotonic() + 7.0
    stopped = threading.Event()
    counts = None

    def cancelled() -> bool:
        return stopped.is_set() or time.monotonic() >= deadline

    def lookup() -> None:
        nonlocal counts
        try:
            result = dht_discovery.MainlineDhtClient().discover_and_announce(
                timeout=2.5, max_hops=2, announce=False, cancelled=cancelled)
            counts = result["dht_nodes_responded"], len(result["peers"])
        except Exception:
            # Never show exception text or remote endpoints in the UI.
            return

    def poll() -> None:
        try:
            exists=getattr(host,"winfo_exists",None)
            if (callable(exists) and not exists()) or not status.winfo_exists():
                stopped.set()
                return
            if getattr(status, "_dht_worker", None) is not worker:
                stopped.set()
                return
            update_status()
        except tk.TclError:
            stopped.set()

    def update_status() -> None:
        if cancelled():
            stopped.set()
            status.configure(text=i18n.tr("dht.timeout"), fg=theme.WARN)
        elif worker.is_alive():
            host.after(75, poll)
        elif counts is None:
            status.configure(text=i18n.tr("dht.error"), fg=theme.ERROR)
        elif not counts[0]:
            status.configure(text=i18n.tr("dht.no_reply"), fg=theme.WARN)
        else:
            status.configure(text=i18n.tr("dht.result", replies=counts[0], candidates=counts[1]),
                             fg=theme.ACCENT)

    status.configure(text=i18n.tr("dht.running"), fg=theme.ACCENT)
    worker = threading.Thread(target=lookup, daemon=True, name="DHT diagnostic")
    _worker = worker
    status._dht_worker = worker
    try:
        worker.start()
    except RuntimeError:
        _worker = None
        stopped.set()
        status.configure(text=i18n.tr("dht.error"), fg=theme.ERROR)
        return
    try:
        host.after(75, poll)
    except tk.TclError:
        stopped.set()
