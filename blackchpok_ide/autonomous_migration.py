"""Host-owned continuous Rust staging under the existing autonomous UI."""
from __future__ import annotations

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading


def prevent_sleep(enabled: bool) -> bool:
    """Windows execution-state request for the calling UI thread; no settings changes."""
    if sys.platform != "win32":
        return False
    import ctypes
    request = ctypes.windll.kernel32.SetThreadExecutionState
    request.argtypes = [ctypes.c_uint32]
    request.restype = ctypes.c_uint32
    return bool(request(0x80000001 if enabled else 0x80000000))


class MigrationSession:
    """One supervisor, one model owner, cooperative stop, no automatic source edits."""
    def __init__(self, checkout: Path, model: str, runtime):
        self.checkout = checkout
        self.model = model
        self.runtime = runtime
        base = Path(os.environ.get("LOCALAPPDATA", str(Path.home()))) / "BlackChpokMigration"
        base.mkdir(parents=True, exist_ok=True)
        self.folder = Path(tempfile.mkdtemp(prefix="control-", dir=base))
        self.stop_file = self.folder / "stop"
        self.heartbeat_file = self.folder / "heartbeat"
        self.log_path = self.folder / "supervisor.log"
        self._stop = threading.Event()
        self.status = "preparing"
        self.thread = threading.Thread(target=self._run, name="rust-migration-supervisor", daemon=True)

    @property
    def active(self):
        return self.thread.is_alive()

    def start(self):
        self.thread.start()

    def request_stop(self):
        self._stop.set()
        try:
            self.stop_file.touch(exist_ok=True)
        except OSError:
            # Stopping heartbeat still makes the worker terminate cooperatively.
            self.status = "stop requested; waiting for heartbeat expiry"

    def _run(self):
        reserved = False
        try:
            while not self._stop.is_set():
                try:
                    if not reserved:
                        self.runtime.reserve_external_model()
                        reserved = True
                    if self._stop.is_set():
                        break
                    command = [sys.executable, "-X", "utf8", "-m",
                               "tools.rust_migration_nightly", "--continuous",
                               "--model", self.model, "--stop-file", str(self.stop_file),
                               "--heartbeat-file", str(self.heartbeat_file)]
                    with self.log_path.open("ab", buffering=0) as log:
                        self.heartbeat_file.touch(exist_ok=True)
                        self.status = "running"
                        child = subprocess.Popen(command, cwd=self.checkout, stdin=subprocess.DEVNULL,
                                                 stdout=log, stderr=subprocess.STDOUT,
                                                 creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
                        while True:
                            try:
                                code = child.wait(timeout=5)
                                break
                            except subprocess.TimeoutExpired:
                                if not self._stop.is_set():
                                    try:
                                        self.heartbeat_file.touch(exist_ok=True)
                                    except OSError:
                                        self.status = "heartbeat unavailable; waiting for worker exit"
                    if not self._stop.is_set():
                        self.status = f"worker exited ({code}); retrying in 30s"
                except Exception as exc:
                    self.status = f"{type(exc).__name__}: {str(exc)[:200]}; retrying in 30s"
                if self._stop.wait(30):
                    break
        finally:
            if reserved:
                self.runtime.release_external_model()
            self.status = "stopped"
