# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: LIGHT-02 explicit local lease availability diagnostic; classify socket setup failure.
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
    try:
        guard = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        try:
            if hasattr(socket, "SO_EXCLUSIVEADDRUSE"):
                guard.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
            # POSIX deliberately does not enable SO_REUSEADDR.
            guard.bind(("127.0.0.1", LOCK_PORT))
            guard.listen(1)
        except BaseException:
            guard.close()
            raise
    except OSError as exc:
        raise PermissionError(
            "Light Node singleton port 39932 is held or unavailable."
        ) from exc
    with guard:
        yield


def lease_status() -> str:
    """Instantaneous availability, never a claim about process identity."""
    try:
        with host_lease():
            return "AVAILABLE"
    except PermissionError:
        return "HELD_OR_UNAVAILABLE"
