"""Authenticated read-only local control protocol.

A fresh 256-bit key is stored in the native per-user credential store for each
server lifetime. It is not a wallet credential and cannot authorize signing.
HMAC authenticates both directions, not confidentiality or hostile same-user
isolation. Only one fixed read-only operation is currently supported.
"""
from __future__ import annotations

from contextlib import contextmanager
import hashlib
import hmac
import http.client
import json
import re
import secrets
import threading
import time

from . import device_key_store as device
from .chain_client import HEALTH_PROTOCOL, validate_health

PROTOCOL = "blackchpok-control-v1"
PATH = "/control/v1/status"
MAX_BODY = 32768
WINDOW = 30
MAX_NONCES = 2048
HEX64 = re.compile(r"[0-9a-f]{64}")


def _account(port: int) -> str:
    if type(port) is not int or not 1 <= port <= 65535:
        raise ValueError("Invalid control port.")
    return f"chain-control-session-v1:{port}"


def _key(value) -> bytes:
    if not isinstance(value, str) or not HEX64.fullmatch(value):
        raise ValueError("Control session unavailable.")
    return bytes.fromhex(value)


@contextmanager
def native_session(port: int):
    """Publish only after exclusive listener binding; rotate on every restart."""
    account = _account(port)
    backend = device._native_backend()
    key = secrets.token_hex(32)
    device._call(backend, "set_password", account, key)
    try:
        stored = _key(device._call(backend, "get_password", account))
        if not hmac.compare_digest(stored, bytes.fromhex(key)):
            raise PermissionError("Native control enrollment not verified.")
        yield stored
    finally:
        # Never delete a different session's credential.
        if device._call(backend, "get_password", account) == key:
            device._call(backend, "delete_password", account)


def load_session(port: int) -> bytes:
    return _key(device._call(device._native_backend(), "get_password", _account(port)))


def _canonical(value: dict) -> bytes:
    return json.dumps(value, sort_keys=True, separators=(",", ":"),
                      ensure_ascii=True, allow_nan=False).encode("ascii")


def _mac(key: bytes, role: str, value: dict) -> str:
    if type(key) is not bytes or len(key) != 32:
        raise ValueError("Invalid control session key.")
    return hmac.new(key, (PROTOCOL + ":" + role + ":").encode() + _canonical(value),
                    hashlib.sha256).hexdigest()


def _unique(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("Duplicate control field.")
        result[key] = value
    return result


def decode(raw: bytes) -> dict:
    if not 0 < len(raw) <= MAX_BODY:
        raise ValueError("Invalid control message size.")
    result = json.loads(raw, object_pairs_hook=_unique)
    if type(result) is not dict:
        raise ValueError("Invalid control object.")
    return result


def make_request(key: bytes) -> dict:
    body = {"protocol": PROTOCOL, "action": "status", "nonce": secrets.token_hex(32),
            "timestamp": int(time.time())}
    return {"body": body, "mac": _mac(key, "REQUEST", body)}


class ControlSession:
    def __init__(self, key: bytes):
        if type(key) is not bytes or len(key) != 32:
            raise ValueError("Invalid control session key.")
        self._key = key
        self._lock = threading.Lock()
        self._seen = {}
        self._wall = time.time()
        self._mono = time.monotonic()

    def respond(self, request: dict, provider) -> dict:
        if type(request) is not dict or set(request) != {"body", "mac"}:
            raise PermissionError("Invalid control request.")
        body, mac = request["body"], request["mac"]
        if (type(body) is not dict or set(body) != {"protocol", "action", "nonce", "timestamp"}
                or body["protocol"] != PROTOCOL or body["action"] != "status"
                or not isinstance(body["nonce"], str) or not HEX64.fullmatch(body["nonce"])
                or type(body["timestamp"]) is not int
                or not isinstance(mac, str) or not HEX64.fullmatch(mac)
                or not hmac.compare_digest(mac, _mac(self._key, "REQUEST", body))):
            raise PermissionError("Invalid control authentication.")
        with self._lock:
            now, monotonic = time.time(), time.monotonic()
            # Detect wall clock discontinuities instead of silently reopening
            # a previous timestamp window after a backward clock adjustment.
            if abs((now - self._wall) - (monotonic - self._mono)) > 5:
                raise PermissionError("Control clock changed; restart required.")
            if abs(now - body["timestamp"]) > WINDOW:
                raise PermissionError("Expired control request.")
            self._seen = {n: expiry for n, expiry in self._seen.items() if expiry > monotonic}
            nonce = body["nonce"]
            if nonce in self._seen or len(self._seen) >= MAX_NONCES:
                raise PermissionError("Replay or control request capacity exceeded.")
            self._seen[nonce] = monotonic + 2 * WINDOW + 10
        health = validate_health(provider())
        result = {"protocol": PROTOCOL, "nonce": nonce,
                  "health": health, "wallet_operations_authorized": False}
        return {"body": result, "mac": _mac(self._key, "RESPONSE", result)}


def verify_response(key: bytes, request: dict, response: dict) -> dict:
    if type(response) is not dict or set(response) != {"body", "mac"}:
        raise PermissionError("Invalid control response.")
    body, mac = response["body"], response["mac"]
    if (type(body) is not dict or set(body) != {"protocol", "nonce", "health", "wallet_operations_authorized"}
            or body["protocol"] != PROTOCOL or body["nonce"] != request["body"]["nonce"]
            or body["wallet_operations_authorized"] is not False
            or not isinstance(mac, str) or not HEX64.fullmatch(mac)
            or not hmac.compare_digest(mac, _mac(key, "RESPONSE", body))):
        raise PermissionError("Invalid control response authentication.")
    health = validate_health(body["health"])
    return dict(health, authenticated=True, wallet_operations_authorized=False)


def secure_status(port: int = 39930) -> dict:
    """No redirect, proxy, unauthenticated fallback, or transmission of the key."""
    connection = None
    try:
        key = load_session(port)
        request = make_request(key)
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=3)
        connection.request("POST", PATH, body=_canonical(request),
                           headers={"Content-Type": "application/json", "Connection": "close"})
        response = connection.getresponse()
        if response.status != 200 or response.getheader("Content-Type", "").split(";")[0] != "application/json":
            raise PermissionError("Control request refused.")
        size = int(response.getheader("Content-Length", "0"))
        if not 0 < size <= MAX_BODY:
            raise ValueError("Control response too large.")
        data = response.read(size + 1)
        if len(data) != size:
            raise ValueError("Incomplete control response.")
        return verify_response(key, request, decode(data))
    except (OSError, RuntimeError, ValueError, TypeError, KeyError, AttributeError,
            RecursionError, http.client.HTTPException):
        return {"status": "UNAVAILABLE", "code": "AUTHENTICATED_CONTROL_UNAVAILABLE",
                "authenticated": False, "activation_authorized": False,
                "wallet_operations_authorized": False}
    finally:
        if connection is not None:
            connection.close()
