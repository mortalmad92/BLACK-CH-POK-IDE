# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: NET-02 GPU-18 explicit trust collection admission at loopback handler.
# Pass 90: absolute post-connect exchange deadline, TLS revalidation and bounded response ownership.
# Remaining: OS DNS/connect deadline, TLS lifecycle and physical network tests.
"""Explicit testnet HTTPS transport for signed CodeMesh frames.

No automatic listener, public relay, peer discovery or real-wallet action.
Deploy only in controlled test networks; TLS configuration and authorization
are supplied by the operator. A signed frame alone never authorizes a job.
"""
from __future__ import annotations

from hashlib import sha256
from dataclasses import asdict
import base64
from http.client import HTTPSConnection
from http.server import BaseHTTPRequestHandler, HTTPServer
import ssl
from socket import SHUT_RDWR, socket
from threading import Timer
from time import monotonic, time

from .codemesh_protocol import canonical, digest_value, integer
from .pq_migration import require_hybrid_tls_context, require_hybrid_tls_socket
from .codemesh_wire import (MAX_BODY, MAX_FRAME, open_frame, public_key_hex, seal,
                            _strict_json, validate_trusted_keys)

PATH = "/codemesh/v1/frame"
MEDIA = "application/vnd.blackchpok.codemesh+json"


def _require_verified_tls(context):
    if (not isinstance(context, ssl.SSLContext)
            or context.verify_mode != ssl.CERT_REQUIRED or not context.check_hostname):
        raise ValueError("TLS hostname and certificate validation required")


def _remaining(deadline):
    remaining = deadline - monotonic()
    if remaining <= 0:
        raise TimeoutError("CodeMesh exchange deadline exceeded")
    return remaining


def _interrupt_socket(connected):
    # Interrupt the retained TCP socket without clearing the TLS object's
    # internal state while OpenSSL may be reading on the caller's thread.
    try:
        socket.shutdown(connected, SHUT_RDWR)
    except OSError:
        pass


class TestnetClient:
    def __init__(self, *, host, port, tls, certificate_digest, identity,
                 peer_key, manifest, network="testnet", timeout=5, require_hybrid_tls=False):
        if network != "testnet":
            raise ValueError("Only controlled testnet transport is enabled")
        _require_verified_tls(tls)
        if type(require_hybrid_tls) is not bool:
            raise ValueError("Explicit hybrid TLS policy must be boolean")
        if require_hybrid_tls:
            require_hybrid_tls_context(tls)
        self.require_hybrid_tls = require_hybrid_tls
        if (type(host) is not str or not host or len(host) > 253
                or any(ch.isspace() or ord(ch) < 32 or ord(ch) == 127 for ch in host)
                or any(ch in host for ch in "/\\@?#")):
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

    def _authorize_outgoing(self, kind, body, request, privacy):
        """Supported transport boundary; not a sandbox for hostile local Python."""
        from .codemesh_execution import RemoteRequest
        from .codemesh_privacy import DisclosurePolicy
        from .codemesh_media_protocol import MediaRequest
        from .codemesh_media_privacy import MediaDisclosure
        if type(body) is not bytes or not 1<=len(body)<=MAX_BODY:
            raise ValueError("Invalid bounded outgoing body")
        data=_strict_json(body)
        if type(data) is not dict or canonical(data)!=body:
            raise ValueError("Noncanonical outgoing control")
        # Old code status/cancel/result carry only a job digest and optional
        # offset; no prompt, file metadata or arbitrary fields. ThinClient
        # additionally checks its local authorized-job set.
        if request is None and privacy is None and kind in ("status","cancel","result"):
            if set(data)!=({"job","offset"} if kind=="result" else {"job"}):
                raise PermissionError("Unapproved control fields")
            digest_value(data["job"])
            if kind=="result":
                integer(data["offset"],0,MAX_BODY)
            return
        media=type(request) is MediaRequest and type(privacy) is MediaDisclosure
        code=type(request) is RemoteRequest and type(privacy) is DisclosurePolicy
        if media:
            if (privacy.request!=request or request.task.manifest!=self.manifest
                    or request.capability.peer!=self.peer_key or data.get("request")!=request.digest):
                raise PermissionError("Media transport scope mismatch")
            if kind=="cancel" and set(data)=={"request"}:
                return  # Allow cleanup after withdrawal.
            grant=privacy.authorize(recipient=self.peer_key)
        elif code:
            if request.manifest_digest!=self.manifest or request.peer_key!=self.peer_key:
                raise PermissionError("Code transport scope mismatch")
            grant=privacy.authorize(request,recipient=self.peer_key)
        else:
            raise PermissionError("Exact local disclosure policy required")
        if kind=="job":
            if data!=({"request":request.digest} if media else asdict(request)):
                # JSON roundtrip normalizes the code request tuple of digests.
                if media or body!=canonical(asdict(request)):
                    raise PermissionError("Job differs from approved request")
            return
        if media and kind in ("status","result"):
            if set(data)!=({"request","index","offset"} if kind=="result" else {"request"}):
                raise PermissionError("Invalid media control")
            if kind=="result":
                integer(data["index"],0,3)
                integer(data["offset"],0,8*1024*1024-1)
            return
        if kind!="blob":
            raise PermissionError("Unsupported outgoing operation")
        op=data.get("op")
        fields={"op","digest","size"} if op=="begin" else {"op","digest","offset","data","chunk_digest"} if op=="put" else set()
        if (not fields or set(data)!=(fields|{"request"} if media else fields|{"job"})
                or (code and data.get("job")!=request.digest)):
            raise PermissionError("Unsupported blob operation")
        blob=next((b for b in grant.blobs if b.digest==data["digest"]),None)
        if blob is None:
            raise PermissionError("Blob outside approved scope")
        if op=="begin":
            if integer(data["size"],1,8*1024*1024)!=blob.size:
                raise PermissionError("Blob size differs from consent")
        else:
            if type(data["data"]) is not str:
                raise ValueError("Invalid encoded chunk")
            raw=base64.b64decode(data["data"],validate=True)
            if sha256(raw).hexdigest()!=data["chunk_digest"] or not blob.verify_chunk(data["offset"],raw):
                raise PermissionError("Chunk differs from exact approved bytes")

    def exchange(self, kind, body, *, request=None, privacy=None):
        """Validate consent before connect and again immediately before send."""
        self._authorize_outgoing(kind,body,request,privacy)
        return self._exchange(kind,body,request,privacy)

    def _exchange(self, kind, body, request, privacy):
        _require_verified_tls(self.tls)
        if self.require_hybrid_tls:
            require_hybrid_tls_context(self.tls)
        deadline = monotonic() + self.timeout
        now = int(time())
        header, raw = seal(self.identity, network=self.network, manifest=self.manifest,
                           recipient=self.peer_key, kind=kind, body=body, now=now)
        conn = HTTPSConnection(self.host, self.port, context=self.tls, timeout=_remaining(deadline))
        timer = None
        response = None
        try:
            # DNS resolution is performed by the OS and is not interruptible
            # here. Reject any connection that already exhausted the budget.
            conn.connect()
            connected = conn.sock
            if connected is None:
                raise ConnectionError("Missing authenticated TLS socket")
            remaining = _remaining(deadline)
            connected.settimeout(remaining)
            timer = Timer(remaining, _interrupt_socket, args=(connected,))
            timer.daemon = True
            timer.start()
            certificate = connected.getpeercert(binary_form=True)
            if not certificate or sha256(certificate).hexdigest() != self.pin:
                raise PermissionError("Peer TLS certificate pin mismatch")
            _require_verified_tls(self.tls)
            if self.require_hybrid_tls:
                require_hybrid_tls_socket(connected)
            self._authorize_outgoing(kind,body,request,privacy)
            _remaining(deadline)
            conn.request("POST", PATH, body=raw, headers={
                "Content-Type": MEDIA, "Content-Length": str(len(raw)),
                "Connection": "close"})
            _remaining(deadline)
            response = conn.getresponse()
            _remaining(deadline)
            media = [v for k,v in response.getheaders() if k.lower()=="content-type"]
            if response.status != 200 or media != [MEDIA]:
                raise ConnectionError("Remote frame refused")
            if response.getheader("Transfer-Encoding") is not None:
                raise ValueError("Unexpected transfer encoding")
            lengths = [v for k,v in response.getheaders() if k.lower()=="content-length"]
            if len(lengths)!=1:
                raise ValueError("Expected one bounded response length")
            length = lengths[0]
            if not length.isascii() or not length.isdecimal() or len(length)>7:
                raise ValueError("Missing bounded response length")
            size = int(length)
            if not 1 <= size <= MAX_FRAME:
                raise ValueError("Oversized response")
            data = response.read(size)
            _remaining(deadline)
            if len(data) != size:
                raise ConnectionError("Truncated remote frame")
            _, result = open_frame(data, network=self.network, manifest=self.manifest,
                recipient=public_key_hex(self.identity), trusted_keys={self.peer_key},
                now=int(time()), expected_kind="reply", expected_reply_to=header.nonce)
            _remaining(deadline)
            return result
        finally:
            try:
                if timer is not None:
                    timer.cancel()
                    timer.join()
            finally:
                try:
                    if response is not None:
                        response.close()
                finally:
                    conn.close()


def testnet_handler(*, identity, manifest, trusted_keys, replay_store, authorize, dispatch):
    """Build a bounded handler; dispatch MUST be quick and authorization explicit.

    No caller-supplied shell or arbitrary path. For heavy work dispatch should
    enqueue a bounded background job and return a status reference immediately.
    """
    key = public_key_hex(identity)
    manifest = digest_value(manifest)
    trust = validate_trusted_keys(trusted_keys)
    if not trust or replay_store.manifest != manifest or replay_store.recipient != key:
        raise ValueError("Invalid handler trust scope")
    if not callable(authorize) or not callable(dispatch):
        raise ValueError("Explicit authorization and dispatch required")

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.0"

        def setup(self):
            # One absolute incoming budget, including TLS negotiation, request
            # line, headers and body. Buffered readline/read may otherwise
            # renew a socket inactivity timeout on every received byte.
            budget = getattr(self.server, "request_timeout", 5)
            self._input_deadline = monotonic() + budget
            self.request.settimeout(budget)
            self._input_timer = Timer(budget, self._abort_input)
            self._input_timer.daemon = True
            self._input_timer.start()
            try:
                self.request.do_handshake()
                if getattr(self.server, "require_hybrid_tls", False):
                    require_hybrid_tls_socket(self.request)
                super().setup()
            except BaseException:
                self._stop_input_timer()
                raise

        def _abort_input(self):
            # Interrupt only this accepted socket, never the listener or an
            # already admitted backend. shutdown wakes blocked TLS reads.
            try:
                # Bypass SSLSocket.shutdown: it clears _sslobj while the
                # handler may be inside an OpenSSL read or handshake.
                socket.shutdown(self.request, SHUT_RDWR)
            except OSError:
                pass

        def _stop_input_timer(self):
            self._input_timer.cancel()
            self._input_timer.join()

        def _finish_input(self):
            # Join before admission so a racing timer cannot close a socket
            # after a successfully accepted request has started dispatch.
            self._stop_input_timer()
            if monotonic() >= self._input_deadline:
                raise TimeoutError("Incoming request deadline exceeded")
            self.request.settimeout(5)

        def finish(self):
            try:
                super().finish()
            finally:
                self._stop_input_timer()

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
                if self.path != PATH or self.headers.get_all("Content-Type") != [MEDIA]:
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
                self._finish_input()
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
            except OSError:
                # The peer disconnected or the incoming deadline fired.
                self.close_connection = True
            except Exception:
                self._reply(503)

    return Handler


def loopback_server(port, tls, handler, *, request_timeout=5, require_hybrid_tls=False):
    """Manual loopback-only TLS listener; caller owns serve/stop lifecycle.

    Single connection at a time by design. Incoming TLS/HTTP has a total
    deadline; dispatch is trusted local work and is not forcibly interrupted.
    Public WAN admission/rate limits and certificate management are not implemented.
    """
    if not isinstance(tls, ssl.SSLContext) or tls.protocol != ssl.PROTOCOL_TLS_SERVER:
        raise ValueError("Explicit TLS server context required")
    if type(port) is not int or not 0 <= port <= 65535:
        raise ValueError("Invalid listener port")
    if type(request_timeout) not in (int, float) or not 0 < request_timeout <= 15:
        raise ValueError("Invalid incoming request timeout")
    if type(require_hybrid_tls) is not bool:
        raise ValueError("Explicit hybrid TLS policy must be boolean")
    if require_hybrid_tls:
        require_hybrid_tls_context(tls)
    server = HTTPServer(("127.0.0.1", port), handler, bind_and_activate=False)
    server.request_timeout = request_timeout
    server.require_hybrid_tls = require_hybrid_tls
    try:
        server.server_bind()
        server.socket = tls.wrap_socket(server.socket, server_side=True,
                                        do_handshake_on_connect=False)
        server.server_activate()
        return server
    except BaseException:
        server.server_close()
        raise
