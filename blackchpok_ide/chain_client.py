# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Reject malformed health mode and conflicting response framing; keep diagnostics unauthenticated.
"""Bounded, read-only loopback health client for the independent chain server.

Health is diagnostic information, not authentication of the server, wallet
access, or permission to sign transactions. No secrets are sent or returned.
"""
from __future__ import annotations

import http.client
import json
import re

HEALTH_PROTOCOL = "blackchpok-chain-health-v1"
DEFAULT_PORT = 39930
MAX_RESPONSE = 32768
MODES = {"HISTORICAL_REVIEW_ONLY", "LOCAL_RELAY"}


def validate_health(payload: dict) -> dict:
    if (type(payload) is not dict
            or payload.get("protocol") != HEALTH_PROTOCOL
            or not isinstance(payload.get("mode"), str)
            or payload.get("mode") not in MODES
            or payload.get("activation_authorized") is not False):
        raise ValueError("Invalid chain health protocol.")
    audit = payload.get("audit")
    if type(audit) is not dict or audit.get("status") not in ("PASS", "BLOCKED"):
        raise ValueError("Invalid chain audit status.")
    code = audit.get("code")
    count = audit.get("block_count")
    first = audit.get("first_block")
    if (not isinstance(code, str) or not re.fullmatch(r"[A-Z][A-Z0-9_]{0,79}", code)
            or type(count) is not int or not 0 <= count <= 10_000_000
            or (first is not None and (type(first) is not int or not 0 <= first < count))
            or (audit["status"] == "PASS") != (code == "OK")):
        raise ValueError("Invalid chain audit fields.")
    return {"status": "RUNNING", "protocol": HEALTH_PROTOCOL, "mode": payload["mode"],
            "activation_authorized": False, "authenticated": False,
            "audit": {"status": audit["status"], "code": code, "block_count": count,
                      "first_block": first}}


def read_chain_health(port: int = DEFAULT_PORT, *, timeout: float = 1.0) -> dict:
    """Only query a fixed literal loopback endpoint; no proxies or redirects."""
    if type(port) is not int or not 1 <= port <= 65535:
        raise ValueError("Invalid chain port.")
    if type(timeout) not in (float, int) or not 0 < timeout <= 5:
        raise ValueError("Invalid health timeout.")
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)
    try:
        connection.request("GET", "/health", headers={"Accept": "application/json",
                                                      "Connection": "close"})
        response = connection.getresponse()
        if response.status != 200 or response.getheader("Content-Type", "").split(";")[0].strip() != "application/json":
            raise ValueError("Unexpected health response.")
        lengths = response.headers.get_all("Content-Length", [])
        if (response.headers.get_all("Transfer-Encoding", []) or len(lengths) != 1
                or not lengths[0].isascii() or not lengths[0].isdigit()
                or len(lengths[0]) > 5):
            raise ValueError("Invalid health response framing.")
        size = int(lengths[0])
        if not 0 < size <= MAX_RESPONSE:
            raise ValueError("Invalid health response length.")
        raw = response.read(size)
        if len(raw) != size:
            raise ValueError("Incomplete health response.")
        return validate_health(json.loads(raw))
    except (OSError, ValueError, TypeError, http.client.HTTPException, RecursionError):
        return {"status": "UNAVAILABLE", "code": "HEALTH_UNAVAILABLE_OR_INVALID",
                "authenticated": False, "activation_authorized": False}
    finally:
        connection.close()
