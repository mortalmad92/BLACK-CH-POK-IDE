"""Cooperative host-wide single-instance lease, independent of key and install paths.

A fixed loopback TCP port is held exclusively for the life of the service.
This stops cooperating copies across OS users on the same network namespace,
not modified clients, virtual machines, containers or separate hosts.

See MASTER_ROADMAP LIGHT-02: cooperative lease only; not hardware attestation
or Sybil resistance.
"""
from contextlib import contextmanager
import socket

LOCK_PORT = 39932


@contextmanager
def host_lease():
    """Acquire an exclusive loopback lease or raise PermissionError."""
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as guard:
        if hasattr(socket, "SO_EXCLUSIVEADDRUSE"):
            # Windows: prevent other binds to the same port.
            guard.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
        else:
            # POSIX: SO_REUSEADDR is intentionally NOT set so a second bind fails.
            pass
        try:
            guard.bind(("127.0.0.1", LOCK_PORT))
            guard.listen(1)
        except OSError as exc:
            raise PermissionError(
                "Light Node already running (singleton port 39932 held) or "
                "the port is unavailable on this host."
            ) from exc
        yield
