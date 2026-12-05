"""Cooperative host-wide single-instance lease, independent of key and install paths.

A fixed loopback TCP port is held exclusively for the life of the service.
This stops cooperating copies across OS users on the same network namespace,
not modified clients, virtual machines, containers or separate hosts.
"""
from contextlib import contextmanager
import socket

LOCK_PORT = 39932


@contextmanager
def host_lease():
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as guard:
        if hasattr(socket, "SO_EXCLUSIVEADDRUSE"):
            guard.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
        try:
            guard.bind(("127.0.0.1", LOCK_PORT))
            guard.listen(1)
        except OSError:
            raise PermissionError("Light Node already running or singleton port unavailable.") from None
        yield
