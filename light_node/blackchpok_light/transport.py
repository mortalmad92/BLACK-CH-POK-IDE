# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: LIGHT-01/05 exclusive service identity publication, verified private reads, endpoint admission, absolute I/O deadlines and reachability monitor.
# Pass 91: explicit IPv4/IPv6 bind family, bounded reads, shared connect/benchmark budget.
# Pass 148: shared resolver/connect deadline, bounded DNS worker and local-only listener admission.
# Remaining: OS resolver cancellation, NAT/relay, firewall and physical network acceptance.
"""Standalone challenge/response transport prototype for BlackChpok Light Node.

Proof of possession and point-in-time reachability only. This is not DHT,
block validation, a relay, an encrypted transport, or proof of a full minute.
No wallet secrets, rewards, model runtime, Tk or IDE modules are involved.
"""
from __future__ import annotations

import hashlib
import ipaddress
import os
from pathlib import Path
import queue
import re
import secrets
import socket
import socketserver
import stat
import statistics
import threading
import time

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey, Ed25519PublicKey

DOMAIN = b"BLACKCHPOK:LIGHT:REACHABILITY:TEST:v1\x00"
REQUEST = b"BCL1"
RESPONSE = b"BCR1"
BENCH_REQUEST = b"BCB1"
BENCH_RESPONSE = b"BCB2"
BENCH_BYTES = 64 * 1024
BENCH_DOMAIN = b"BLACKCHPOK:LIGHT:LINK-BENCH:TEST:v1\x00"
TIMEOUT = 3.0
MAX_CONNECT_CANDIDATES = 16
DEFAULT_SERVICE_WORKERS = 4
MAX_SERVICE_WORKERS = 8
_DNS_SLOT = threading.BoundedSemaphore(1)
_PRIVATE_V4 = tuple(ipaddress.ip_network(cidr) for cidr in
                    ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16"))
_PRIVATE_V6 = ipaddress.ip_network("fc00::/7")


def _remaining(deadline):
    remaining=deadline-time.monotonic()
    if remaining<=0:
        raise TimeoutError("Message deadline expired.")
    return remaining


def _validate_endpoint(host, port, *, bind=False):
    if (type(host) is not str or not host or len(host) > 253
            or any(ch.isspace() or ord(ch) < 32 or ord(ch) == 127 for ch in host)
            or any(ch in host for ch in "/\\@?#[]")):
        raise ValueError("Invalid endpoint host.")
    if type(port) is not int or not (0 if bind else 1) <= port <= 65535:
        raise ValueError("Invalid endpoint port.")
    if bind:
        if host.lower() == "localhost":
            host = "127.0.0.1"
        try:
            address = ipaddress.ip_address(host)
        except ValueError as exc:
            raise ValueError("Listener requires an explicit IP address.") from exc
        # This unauthenticated-listener prototype is intentionally restricted
        # to explicit local interfaces. Private bind is not a firewall guarantee.
        local = (address.is_loopback or
                 (address.version == 4 and any(address in net for net in _PRIVATE_V4)) or
                 (address.version == 6 and (address in _PRIVATE_V6 or address.is_link_local)))
        if not local:
            raise ValueError("Prototype listener requires loopback or an explicit private LAN address.")
        return str(address), socket.AF_INET6 if address.version == 6 else socket.AF_INET
    # DNS names may be explicitly configured, but are never imported from DHT.
    return host, None


def _resolve_candidates(host, port, deadline):
    """Use one bounded resolver slot; a hung OS DNS call cannot multiply threads."""
    _remaining(deadline)
    # Plain numeric addresses need no OS DNS resolver. In particular, local
    # probes remain possible while an unrelated DNS lookup is stuck.
    try:
        numeric = ipaddress.ip_address(host) if "%" not in host else None
    except ValueError:
        numeric = None
    if numeric is not None:
        family = socket.AF_INET if numeric.version == 4 else socket.AF_INET6
        address = (str(numeric), port) if numeric.version == 4 else (str(numeric), port, 0, 0)
        return [(family, socket.SOCK_STREAM, socket.IPPROTO_TCP, address)]
    slot = _DNS_SLOT
    if not slot.acquire(blocking=False):
        raise TimeoutError("Previous endpoint resolution has not retired.")
    result = queue.Queue(maxsize=1)

    def resolve():
        try:
            entries = socket.getaddrinfo(host, port, type=socket.SOCK_STREAM,
                                         proto=socket.IPPROTO_TCP)
            candidates = []
            seen = set()
            for family, kind, proto, _name, address in entries[:MAX_CONNECT_CANDIDATES * 4]:
                if family not in (socket.AF_INET, socket.AF_INET6) or kind != socket.SOCK_STREAM:
                    continue
                entry = (family, kind, proto, address)
                if entry not in seen:
                    seen.add(entry)
                    candidates.append(entry)
                if len(candidates) >= MAX_CONNECT_CANDIDATES:
                    break
            if not candidates:
                raise OSError("No TCP endpoint resolved.")
            outcome = (True, candidates)
        except Exception as exc:
            outcome = (False, exc)
        finally:
            slot.release()
        # Publish only after releasing the slot, so an immediate second probe
        # does not spuriously see the completed resolver as still busy.
        result.put_nowait(outcome)

    try:
        threading.Thread(target=resolve, daemon=True, name="light-peer-resolver").start()
    except BaseException:
        slot.release()
        raise
    try:
        ok, value = result.get(timeout=_remaining(deadline))
    except queue.Empty as exc:
        raise TimeoutError("Endpoint resolution deadline expired.") from exc
    _remaining(deadline)
    if not ok:
        raise OSError("Endpoint resolution failed.") from value
    return value


def _connect_deadline(host, port, deadline):
    """All address attempts share one absolute deadline, including resolution."""
    candidates = _resolve_candidates(host, port, deadline)
    last_error = None
    for family, kind, proto, address in candidates:
        _remaining(deadline)
        sock = None
        try:
            sock = socket.socket(family, kind, proto)
            sock.settimeout(_remaining(deadline))
            sock.connect(address)
            _remaining(deadline)
            return sock
        except OSError as exc:
            last_error = exc
            if sock is not None:
                sock.close()
        except BaseException:
            if sock is not None:
                sock.close()
            raise
    _remaining(deadline)
    raise OSError("No resolved endpoint connected.") from last_error


def _read_exact(sock, count, *, deadline=None):
    if type(count) is not int or not 0 <= count <= 100 + BENCH_BYTES:
        raise ValueError("Invalid bounded message size.")
    end = time.monotonic() + TIMEOUT if deadline is None else deadline
    data = bytearray()
    while len(data) < count:
        sock.settimeout(_remaining(end))
        part = sock.recv(count - len(data))
        if not part:
            raise OSError("Incomplete message.")
        data.extend(part)
    _remaining(end)
    return bytes(data)


def public_hex(key):
    return key.public_key().public_bytes(serialization.Encoding.Raw,
                                         serialization.PublicFormat.Raw).hex()


def init_key(path: Path) -> str:
    """Generate a distinct service-only identity, never overwrite a key."""
    path = Path(path)
    if path.is_symlink() or path.parent.is_symlink():
        raise ValueError("Symbolic-link identity path refused.")
    key = Ed25519PrivateKey.generate()
    seed = key.private_bytes(serialization.Encoding.Raw, serialization.PrivateFormat.Raw,
                             serialization.NoEncryption())
    from .file_io import publish_new
    publish_new(path,seed)
    return public_hex(key)


def load_key(path: Path):
    from .file_io import read_bytes
    seed=read_bytes(path,limit=32,private=True)
    if len(seed)!=32:
        raise ValueError("Invalid identity file.")
    return Ed25519PrivateKey.from_private_bytes(seed)


def verify_response(nonce: bytes, response: bytes, expected_public: str) -> None:
    if (type(nonce) is not bytes or len(nonce) != 32 or type(response) is not bytes
            or len(response) != 100 or not response.startswith(RESPONSE)
            or not isinstance(expected_public, str) or not re.fullmatch(r"[0-9a-f]{64}", expected_public)):
        raise ValueError("Invalid challenge, response or pinned identity.")
    expected = bytes.fromhex(expected_public)
    if not secrets.compare_digest(response[4:36], expected):
        raise PermissionError("Peer identity mismatch.")
    Ed25519PublicKey.from_public_bytes(expected).verify(response[36:], DOMAIN + nonce)


def make_server(host: str, port: int, key, *, directory=None,max_workers=DEFAULT_SERVICE_WORKERS,recovery_endpoint=None):
    if type(max_workers) is not int or not 1<=max_workers<=MAX_SERVICE_WORKERS:
        raise ValueError("Invalid service worker limit")
    host, family = _validate_endpoint(host, port, bind=True)
    public = bytes.fromhex(public_hex(key))
    if recovery_endpoint is not None:
        from .recovery_link import RecoveryEndpoint
        if not isinstance(recovery_endpoint,RecoveryEndpoint):
            raise ValueError("Explicit authenticated recovery endpoint required")
        if directory is not None and directory.scope!=recovery_endpoint.scope:
            raise PermissionError("Directory and recovery scope mismatch")

    class Handler(socketserver.BaseRequestHandler):
        def handle(self):
            try:
                deadline=time.monotonic()+TIMEOUT
                request = _read_exact(self.request, 36, deadline=deadline)
                self.request.settimeout(_remaining(deadline))
                if request[:4] == REQUEST:
                    self.request.sendall(RESPONSE + public + key.sign(DOMAIN + request[4:]))
                elif request[:4] == BENCH_REQUEST:
                    payload = secrets.token_bytes(BENCH_BYTES)
                    signature = key.sign(BENCH_DOMAIN + request[4:] + hashlib.sha256(payload).digest())
                    self.request.settimeout(_remaining(deadline))
                    self.request.sendall(BENCH_RESPONSE + public + signature + payload)
                elif recovery_endpoint is not None and request[:4]==b"REC1":
                    recovery_endpoint.handle(self.request,request,deadline=deadline)
                elif directory is not None:
                    from . import mesh_directory
                    if request[:4] in (mesh_directory.FIND,mesh_directory.PUBLISH,mesh_directory.GET):
                        mesh_directory.handle(self.request,request,key,directory,deadline)
            except (OSError,ValueError,TypeError,RecursionError):
                return
            except Exception as exc:
                from cryptography.exceptions import InvalidSignature
                if not isinstance(exc,InvalidSignature):
                    raise

    # Admit at most the configured number of requests. No unbounded queue
    # or worker creation. Saturation closes new sockets without retaining IPs.
    class Server(socketserver.ThreadingMixIn,socketserver.TCPServer):
        address_family = family
        request_queue_size = 8
        daemon_threads=False
        block_on_close=True

        def __init__(self,*args):
            self._slots=threading.BoundedSemaphore(max_workers)
            super().__init__(*args)

        def process_request(self,request,client_address):
            if not self._slots.acquire(blocking=False):
                self.shutdown_request(request)
                return
            try:
                super().process_request(request,client_address)
            except BaseException:
                self._slots.release()
                raise

        def process_request_thread(self,request,client_address):
            try:
                super().process_request_thread(request,client_address)
            finally:
                self._slots.release()

        def server_close(self):
            try:
                super().server_close()
            finally:
                if recovery_endpoint is not None:
                    recovery_endpoint.close()

        def handle_error(self,request,client_address):
            # The default implementation logs the peer address and traceback.
            # Never disclose remote endpoints or payloads to the host log.
            return

    return Server((host, port), Handler)


def probe_transcript(host,port,expected_public,*,nonce):
    """Return exact verified response to an externally scoped 32-byte challenge."""
    if (not isinstance(expected_public,str) or not re.fullmatch(r"[0-9a-f]{64}",expected_public)
            or type(nonce) is not bytes or len(nonce)!=32):
        raise ValueError("Pinned identity and exact nonce required.")
    host,_=_validate_endpoint(host,port)
    deadline=time.monotonic()+TIMEOUT
    with _connect_deadline(host, port, deadline) as sock:
        sock.settimeout(_remaining(deadline))
        sock.sendall(REQUEST + nonce)
        response = _read_exact(sock, 100, deadline=deadline)
        verify_response(nonce, response, expected_public)
        _remaining(deadline)
    return response


def probe(host: str, port: int, expected_public: str) -> dict:
    nonce=secrets.token_bytes(32)
    start=time.monotonic()
    response=probe_transcript(host,port,expected_public,nonce=nonce)
    return {"status": "REACHABILITY_VERIFIED", "peer_public": expected_public,
            "round_trip_ms": round((time.monotonic() - start) * 1000, 2),
            "observation_sha256": hashlib.sha256(nonce + response).hexdigest(),
            "reward_eligible": False, "activation_authorized": False}


def watch_peer(host: str, port: int, expected_public: str, *,
               interval: int = 60, retry_interval: int = 5,
               samples: int = 0):
    """Yield fresh signed observations, with bounded retry after disconnection.

    Zero samples means explicitly continuous monitoring. Each attempt creates
    a new connection to the same pinned endpoint; DHT hints are never dialed.
    Counters are diagnostic only, not duration or reward evidence.
    """
    from cryptography.exceptions import InvalidSignature
    if not isinstance(expected_public, str) or not re.fullmatch(r"[0-9a-f]{64}", expected_public):
        raise ValueError("Pinned peer identity required.")
    host, _ = _validate_endpoint(host, port)
    if (type(interval) is not int or not 1 <= interval <= 3600
            or type(retry_interval) is not int or not 1 <= retry_interval <= interval
            or type(samples) is not int or not 0 <= samples <= 100000):
        raise ValueError("Invalid monitoring bounds.")
    attempt = failures = 0
    while samples == 0 or attempt < samples:
        started = time.monotonic()
        attempt += 1
        try:
            report = probe(host, port, expected_public)
        except (OSError, ValueError, InvalidSignature):
            failures += 1
            report = {"status": "REACHABILITY_UNCONFIRMED", "reconnected": False}
            delay = min(interval, retry_interval * 2 ** min(failures - 1, 12))
        else:
            report["reconnected"] = failures > 0
            failures = 0
            delay = interval
        yield dict(report, attempt=attempt, consecutive_failures=failures,
                   reward_eligible=False, activation_authorized=False)
        if samples == 0 or attempt < samples:
            time.sleep(max(0, delay - (time.monotonic() - started)))


def benchmark(host: str, port: int, expected_public: str, attempts: int = 3) -> dict:
    """Bounded signed 64 KiB download probes, not an ISP speed test or reward proof."""
    from cryptography.exceptions import InvalidSignature
    if type(attempts) is not int or not 1 <= attempts <= 5:
        raise ValueError("Invalid sample count.")
    if not isinstance(expected_public, str) or not re.fullmatch(r"[0-9a-f]{64}", expected_public):
        raise ValueError("Pinned peer identity required.")
    host, _ = _validate_endpoint(host, port)
    public = bytes.fromhex(expected_public)
    rtts, rates = [], []
    for _ in range(attempts):
        try:
            observed = probe(host, port, expected_public)
            nonce = secrets.token_bytes(32)
            deadline = time.monotonic() + TIMEOUT
            with _connect_deadline(host, port, deadline) as sock:
                start = time.monotonic()
                sock.settimeout(_remaining(deadline))
                sock.sendall(BENCH_REQUEST + nonce)
                response = _read_exact(sock, 100 + BENCH_BYTES, deadline=deadline)
                duration = time.monotonic() - start
            if response[:4] != BENCH_RESPONSE or not secrets.compare_digest(response[4:36], public):
                raise PermissionError("Benchmark peer identity mismatch.")
            Ed25519PublicKey.from_public_bytes(public).verify(response[36:100],
                BENCH_DOMAIN + nonce + hashlib.sha256(response[100:]).digest())
            _remaining(deadline)
            rtts.append(observed["round_trip_ms"])
            rates.append(BENCH_BYTES * 8 / max(duration, 1e-6) / 1_000_000)
        except (OSError, ValueError, InvalidSignature):
            continue
    return {"status": "LINK_MEASURED" if rtts else "LINK_UNCONFIRMED",
            "samples": len(rtts), "attempts": attempts,
            "success_percent": round(100 * len(rtts) / attempts, 2),
            "median_round_trip_ms": round(statistics.median(rtts), 2) if rtts else None,
            "round_trip_variation_ms": round(statistics.pstdev(rtts), 2) if rtts else None,
            "sample_download_mbps": round(statistics.median(rates), 3) if rates else None,
            "payload_bytes": BENCH_BYTES, "reward_eligible": False,
            "activation_authorized": False}
