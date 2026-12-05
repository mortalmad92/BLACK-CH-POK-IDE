"""Explicit testnet HTTPS transport for signed CodeMesh frames.

No automatic listener, public relay, peer discovery or real-wallet action.
Deploy only in controlled test networks; TLS configuration and authorization
are supplied by the operator. A signed frame alone never authorizes a job.
"""
from __future__ import annotations

from hashlib import sha256
from http.client import HTTPSConnection
from http.server import BaseHTTPRequestHandler, HTTPServer
import ssl
from time import time

from .codemesh_protocol import digest_value, identifier
from .codemesh_wire import MAX_BODY, MAX_FRAME, open_frame, public_key_hex, seal

PATH = "/codemesh/v1/frame"
MEDIA = "application/vnd.blackchpok.codemesh+json"


class TestnetClient:
    def __init__(self, *, host, port, tls, certificate_digest, identity,
                 peer_key, manifest, network="testnet", timeout=5):
        if network != "testnet":
            raise ValueError("Only controlled testnet transport is enabled")
        if (not isinstance(tls, ssl.SSLContext) or tls.verify_mode != ssl.CERT_REQUIRED
                or not tls.check_hostname):
            raise ValueError("TLS hostname and certificate validation required")
        if type(host) is not str or not host or len(host) > 253 or "/" in host:
            raise ValueError("Invalid configured endpoint")
        if type(port) is not int or not 1 <= port <= 65535:
            raise ValueError("Invalid port")
        if type(timeout) not in (int, float) or not 0 < timeout <= 15:
            raise ValueError("Invalid network timeout")
        self.host, self.port, self.tls = host, port, tls
        self.pin = digest_value(certificate_digest)
        self.identity = identity
        self.peer_key = digest_value(peer_key)
        self.manifest = digest_value(manifest)
        self.network, self.timeout = network, timeout

    def exchange(self, kind, body):
        """One bounded request, signed reply and no redirects or fallback."""
        if kind == "reply":
            raise ValueError("Expected request kind")
        now = int(time())
        header, raw = seal(self.identity, network=self.network, manifest=self.manifest,
                           recipient=self.peer_key, kind=kind, body=body, now=now)
        conn = HTTPSConnection(self.host, self.port, context=self.tls, timeout=self.timeout)
        try:
            conn.connect()
            certificate = conn.sock.getpeercert(binary_form=True)
            if not certificate or sha256(certificate).hexdigest() != self.pin:
                raise PermissionError("Peer TLS certificate pin mismatch")
            conn.request("POST", PATH, body=raw, headers={
                "Content-Type": MEDIA, "Content-Length": str(len(raw)),
                "Connection": "close"})
            response = conn.getresponse()
            if response.status != 200 or response.getheader("Content-Type") != MEDIA:
                raise ConnectionError("Remote frame refused")
            if response.getheader("Transfer-Encoding") is not None:
                raise ValueError("Unexpected transfer encoding")
            length = response.getheader("Content-Length")
            if length is None or not length.isascii() or not length.isdecimal() or len(length)>7:
                raise ValueError("Missing bounded response length")
            size = int(length)
            if not 1 <= size <= MAX_FRAME:
                raise ValueError("Oversized response")
            data = response.read(size)
            if len(data) != size:
                raise ConnectionError("Truncated remote frame")
            _, result = open_frame(data, network=self.network, manifest=self.manifest,
                recipient=public_key_hex(self.identity), trusted_keys={self.peer_key},
                now=int(time()), expected_kind="reply", expected_reply_to=header.nonce)
            return result
        finally:
            conn.close()


def testnet_handler(*, identity, manifest, trusted_keys, replay_store, authorize, dispatch):
    """Build a bounded handler; dispatch MUST be quick and authorization explicit.

    No caller-supplied shell or arbitrary path. For heavy work dispatch should
    enqueue a bounded background job and return a status reference immediately.
    """
    key = public_key_hex(identity)
    manifest = digest_value(manifest)
    trust = frozenset(digest_value(value) for value in trusted_keys)
    if not trust or replay_store.manifest != manifest or replay_store.recipient != key:
        raise ValueError("Invalid handler trust scope")
    if not callable(authorize) or not callable(dispatch):
        raise ValueError("Explicit authorization and dispatch required")

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.0"

        def setup(self):
            self.request.settimeout(5)
            super().setup()

        def log_message(self, fmt, *args):
            # Never log private request bodies/identity metadata.
            pass

        def _reply(self, status, payload=b""):
            self.send_response(status)
            self.send_header("Content-Type", MEDIA)
            self.send_header("Content-Length", str(len(payload)))
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(payload)
            self.close_connection = True

        def do_POST(self):
            try:
                if self.path != PATH or self.headers.get("Content-Type") != MEDIA:
                    self._reply(404)
                    return
                if self.headers.get("Transfer-Encoding") is not None:
                    self._reply(400)
                    return
                lengths = self.headers.get_all("Content-Length") or []
                if (len(lengths)!=1 or not lengths[0].isascii()
                        or not lengths[0].isdecimal() or len(lengths[0])>7):
                    self._reply(400)
                    return
                size = int(lengths[0])
                if not 1 <= size <= MAX_FRAME:
                    self._reply(413)
                    return
                raw = self.rfile.read(size)
                if len(raw) != size:
                    self._reply(400)
                    return
                now = int(time())
                header, body = open_frame(raw, network="testnet", manifest=manifest,
                    recipient=key, trusted_keys=trust, now=now)
                if (header.kind == "reply" or authorize(header, body) is not True
                        or not replay_store.consume_nonce(header, now)):
                    self._reply(403)
                    return
                result = dispatch(header, body)
                if type(result) is not bytes or len(result)>MAX_BODY:
                    self._reply(500)
                    return
                _, response = seal(identity, network="testnet", manifest=manifest,
                    recipient=header.sender, kind="reply", body=result, now=int(time()),
                    reply_to=header.nonce)
                self._reply(200, response)
            except (ValueError, PermissionError):
                self._reply(403)
            except Exception:
                self._reply(503)

    return Handler


def loopback_server(port, tls, handler):
    """Manual loopback-only TLS listener; caller owns serve/stop lifecycle.

    Single connection at a time by design. Public WAN admission/rate limits,
    slow-client total deadlines and certificate management are not implemented.
    """
    if not isinstance(tls, ssl.SSLContext) or tls.protocol != ssl.PROTOCOL_TLS_SERVER:
        raise ValueError("Explicit TLS server context required")
    if type(port) is not int or not 0 <= port <= 65535:
        raise ValueError("Invalid listener port")
    server = HTTPServer(("127.0.0.1", port), handler, bind_and_activate=False)
    try:
        server.server_bind()
        server.socket = tls.wrap_socket(server.socket, server_side=True,
                                        do_handshake_on_connect=False)
        server.server_activate()
        return server
    except BaseException:
        server.server_close()
        raise
