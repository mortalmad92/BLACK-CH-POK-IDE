# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: LIGHT-01/05 pinned peer reconnection monitor with bounded exponential retry and finite sample option.
"""Standalone challenge/response transport prototype for BlackChpok Light Node.

Proof of possession and point-in-time reachability only. This is not DHT,
block validation, a relay, an encrypted transport, or proof of a full minute.
No wallet secrets, rewards, model runtime, Tk or IDE modules are involved.
"""
from __future__ import annotations

import hashlib
import os
from pathlib import Path
import re
import secrets
import socket
import socketserver
import stat
import statistics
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


def _read_exact(sock, count):
    end = time.monotonic() + TIMEOUT
    data = bytearray()
    while len(data) < count:
        remaining = end - time.monotonic()
        if remaining <= 0:
            raise TimeoutError("Message deadline expired.")
        sock.settimeout(remaining)
        part = sock.recv(count - len(data))
        if not part:
            raise OSError("Incomplete message.")
        data.extend(part)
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
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0)
    with os.fdopen(os.open(path, flags, 0o600), "wb") as stream:
        stream.write(seed)
        stream.flush()
        os.fsync(stream.fileno())
    return public_hex(key)


def load_key(path: Path):
    path = Path(path)
    flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0)
    if path.is_symlink() or path.parent.is_symlink() or not path.is_file():
        raise OSError("Existing service identity required.")
    with os.fdopen(os.open(path, flags), "rb") as stream:
        info = os.fstat(stream.fileno())
        if (not stat.S_ISREG(info.st_mode) or info.st_size != 32
                or info.st_nlink != 1 or getattr(info, "st_file_attributes", 0) & 0x400):
            raise ValueError("Invalid identity file.")
        if os.name == "posix" and (info.st_uid != os.getuid() or info.st_mode & 0o077):
            raise PermissionError("Identity file must be private (0600).")
        seed = stream.read(33)
    if len(seed) != 32:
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


def make_server(host: str, port: int, key):
    public = bytes.fromhex(public_hex(key))

    class Handler(socketserver.BaseRequestHandler):
        def handle(self):
            try:
                request = _read_exact(self.request, 36)
                self.request.settimeout(TIMEOUT)
                if request[:4] == REQUEST:
                    self.request.sendall(RESPONSE + public + key.sign(DOMAIN + request[4:]))
                elif request[:4] == BENCH_REQUEST:
                    payload = secrets.token_bytes(BENCH_BYTES)
                    signature = key.sign(BENCH_DOMAIN + request[4:] + hashlib.sha256(payload).digest())
                    self.request.sendall(BENCH_RESPONSE + public + signature + payload)
            except OSError:
                return

    # A bounded, sequential prototype; no unbounded thread per remote request.
    # It deliberately offers no proxy, arbitrary forwarding or external URL API.
    class Server(socketserver.TCPServer):
        request_queue_size = 8

    return Server((host, port), Handler)


def probe(host: str, port: int, expected_public: str) -> dict:
    if not isinstance(expected_public, str) or not re.fullmatch(r"[0-9a-f]{64}", expected_public):
        raise ValueError("Pinned peer identity required.")
    if type(port) is not int or not 1 <= port <= 65535:
        raise ValueError("Invalid peer port.")
    nonce = secrets.token_bytes(32)
    start = time.monotonic()
    with socket.create_connection((host, port), timeout=TIMEOUT) as sock:
        sock.sendall(REQUEST + nonce)
        response = _read_exact(sock, 100)
        verify_response(nonce, response, expected_public)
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
    if type(port) is not int or not 1 <= port <= 65535:
        raise ValueError("Invalid peer port.")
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
    if type(port) is not int or not 1 <= port <= 65535:
        raise ValueError("Invalid peer port.")
    public = bytes.fromhex(expected_public)
    rtts, rates = [], []
    for _ in range(attempts):
        try:
            observed = probe(host, port, expected_public)
            nonce = secrets.token_bytes(32)
            with socket.create_connection((host, port), timeout=TIMEOUT) as sock:
                start = time.monotonic()
                sock.sendall(BENCH_REQUEST + nonce)
                response = _read_exact(sock, 100 + BENCH_BYTES)
                duration = time.monotonic() - start
            if response[:4] != BENCH_RESPONSE or not secrets.compare_digest(response[4:36], public):
                raise PermissionError("Benchmark peer identity mismatch.")
            Ed25519PublicKey.from_public_bytes(public).verify(response[36:100],
                BENCH_DOMAIN + nonce + hashlib.sha256(response[100:]).digest())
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
