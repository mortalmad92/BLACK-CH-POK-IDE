"""Bounded local HTTP transport shared by standalone chain server modes."""
from __future__ import annotations

from http.server import ThreadingHTTPServer
import socket
import threading

from . import chain_control


class LocalChainHTTPServer(ThreadingHTTPServer):
    """Exclusive loopback listener with bounded concurrency."""
    allow_reuse_address = False
    # Drain in-flight local handlers before releasing process ownership.
    daemon_threads = False
    block_on_close = True

    def __init__(self, server_address, *args, **kwargs):
        if server_address[0] != "127.0.0.1":
            raise ValueError("Local chain listener requires literal IPv4 loopback.")
        self._slots = threading.BoundedSemaphore(8)
        super().__init__(server_address, *args, **kwargs)

    def server_bind(self):
        if hasattr(socket, "SO_EXCLUSIVEADDRUSE"):
            self.socket.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
        super().server_bind()

    def process_request(self, request, client_address):
        if not self._slots.acquire(blocking=False):
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, client_address)
        except BaseException:
            self._slots.release()
            raise

    def process_request_thread(self, request, client_address):
        try:
            super().process_request_thread(request, client_address)
        finally:
            self._slots.release()


def control_response(handler, control, provider):
    """Accept a single length-delimited JSON control request, no chunking."""
    if control is None:
        raise PermissionError("Authenticated control unavailable.")
    headers = handler.headers
    lengths = headers.get_all("Content-Length", [])
    types = headers.get_all("Content-Type", [])
    if (headers.get_all("Transfer-Encoding", []) or len(lengths) != 1
            or types != ["application/json"] or not lengths[0].isascii()
            or not lengths[0].isdigit() or len(lengths[0]) > 6):
        raise ValueError("Invalid control framing.")
    length = int(lengths[0])
    if not 0 < length <= chain_control.MAX_BODY:
        raise ValueError("Invalid control body size.")
    raw = handler.rfile.read(length)
    if len(raw) != length:
        raise ValueError("Incomplete control request.")
    return control.respond(chain_control.decode(raw), provider)
