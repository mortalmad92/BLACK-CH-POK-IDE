# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: CHAIN-01 NET-02 bounded HTTP input and safe refusal of read-only POST bodies.
"""Bounded local HTTP transport shared by standalone chain server modes."""
from __future__ import annotations

from http.server import ThreadingHTTPServer
import io
import socket
import threading
from time import monotonic

from . import chain_control


class _RequestInput(io.RawIOBase):
    """Bound every underlying read, including request line and header reads."""

    def __init__(self, server, request):
        super().__init__()
        self.server = server
        self.request = request
        self.received = 0

    def readable(self):
        return True

    def readinto(self, buffer):
        # On Windows cross-thread shutdown may leave select() waiting until
        # its timeout. Poll only while receiving input, never during dispatch.
        previous = self.request.gettimeout()
        try:
            while True:
                remaining = self.server.remaining(self.request)
                self.request.settimeout(min(0.15, remaining))
                try:
                    count = self.request.recv_into(buffer)
                    self.received += count
                    # Bound aggregate input, not only individual HTTP lines.
                    if self.received > 65536 + chain_control.MAX_BODY:
                        raise OSError("Local request size exceeded")
                    return count
                except TimeoutError:
                    continue
        finally:
            self.request.settimeout(previous)


def install_bounded_input(handler):
    if isinstance(handler.server, LocalChainHTTPServer):
        handler.rfile.close()
        handler.rfile = io.BufferedReader(_RequestInput(handler.server, handler.request))


class LocalChainHTTPServer(ThreadingHTTPServer):
    """Exclusive loopback listener with bounded concurrency."""
    allow_reuse_address = False
    # Drain in-flight local handlers before releasing process ownership.
    daemon_threads = False
    block_on_close = True
    input_timeout = 5.0

    def __init__(self, server_address, *args, **kwargs):
        if server_address[0] != "127.0.0.1":
            raise ValueError("Local chain listener requires literal IPv4 loopback.")
        self._input_lock = threading.Lock()
        self._reading = {}
        self._closing = False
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
            deadline = monotonic() + self.input_timeout
            with self._input_lock:
                if self._closing:
                    self.shutdown_request(request)
                    self._slots.release()
                    return
                self._reading[request] = deadline
            super().process_request(request, client_address)
        except BaseException:
            self._discard_input(request)
            self._slots.release()
            raise

    def remaining(self, request):
        with self._input_lock:
            remaining = self._reading.get(request, float("-inf")) - monotonic()
            if self._closing or remaining <= 0:
                raise TimeoutError("Local request input expired")
            return remaining

    def _discard_input(self, request):
        with self._input_lock:
            self._reading.pop(request, None)

    def admit(self, request):
        # Buffered input must still pass the deadline before dispatch.
        with self._input_lock:
            deadline = self._reading.pop(request, None)
            return not self._closing and deadline is not None and monotonic() < deadline

    def server_close(self):
        with self._input_lock:
            self._closing = True
        # ThreadingMixIn joins admitted handlers outside the lock.
        super().server_close()

    def process_request_thread(self, request, client_address):
        try:
            super().process_request_thread(request, client_address)
        finally:
            self._discard_input(request)
            self._slots.release()


def discard_refused_body(handler):
    """Consume only an unambiguous bounded body, never decode or dispatch it.

    Closing a socket with unread input may reset the peer before it receives
    the refusal (observed on Windows). Invalid framing remains untrusted; do
    not drain arbitrary streams. The server's existing input deadline applies.
    """
    handler.close_connection = True
    lengths = handler.headers.get_all("Content-Length", [])
    if (handler.headers.get_all("Transfer-Encoding", []) or len(lengths) != 1
            or not lengths[0].isascii() or not lengths[0].isdigit()
            or len(lengths[0]) > 6):
        return
    length = int(lengths[0])
    if length > chain_control.MAX_BODY:
        return
    if len(handler.rfile.read(length)) != length:
        raise ValueError("Incomplete refused body")
    if isinstance(handler.server, LocalChainHTTPServer) and not handler.server.admit(handler.request):
        raise TimeoutError("Refused request input expired")


def control_response(handler, control, provider, *, transfer_provider=None, receipt_provider=None):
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
    if isinstance(handler.server, LocalChainHTTPServer) and not handler.server.admit(handler.request):
        raise TimeoutError("Control input expired.")
    request=chain_control.decode(raw)
    if transfer_provider is None and receipt_provider is None:
        return control.respond(request, provider)
    return control.respond(request, provider, transfer_provider=transfer_provider, receipt_provider=receipt_provider)
