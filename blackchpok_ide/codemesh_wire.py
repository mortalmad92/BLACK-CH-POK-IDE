# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-18 NET-02 reject malformed wire payloads and ambiguous trust containers.
"""Authenticated bounded CodeMesh wire messages (review/testnet only).

Ed25519 authenticates messages; TLS is still required for confidentiality.
Trust keys are configured locally, never taken from a discovery advertisement.
This module never authorizes execution, file access, or payments.
"""
from __future__ import annotations

import base64
import binascii
import json
import math
import re
from dataclasses import asdict, dataclass
from hashlib import sha256
from uuid import uuid4

from .codemesh_protocol import canonical, commitment, digest_value, identifier, integer

MAX_BODY = 262144
MAX_FRAME = 360448
MAX_TTL = 120
KINDS = frozenset(("offer", "job", "blob", "result", "cancel", "status", "reply"))


def _strict_json(raw):
    def pairs(items):
        result = {}
        for key, value in items:
            if key in result:
                raise ValueError("Duplicate JSON key")
            result[key] = value
        return result
    def finite_float(value):
        number = float(value)
        if not math.isfinite(number):
            raise ValueError("Nonfinite JSON number")
        return number
    if type(raw) is not bytes:
        raise ValueError("Expected exact JSON bytes")
    return json.loads(raw.decode("ascii"), object_pairs_hook=pairs,
                      parse_float=finite_float,
                      parse_constant=lambda value: (_ for _ in ()).throw(ValueError(value)))


@dataclass(frozen=True)
class WireHeader:
    network: str
    manifest: str
    sender: str
    recipient: str
    kind: str
    nonce: str
    reply_to: str
    issued: int
    expires: int
    body_digest: str
    body_size: int

    def __post_init__(self):
        identifier(self.network)
        for value in (self.manifest, self.sender, self.recipient, self.body_digest):
            digest_value(value)
        if type(self.kind) is not str or self.kind not in KINDS:
            raise ValueError("Unsupported message kind")
        if type(self.nonce) is not str or not re.fullmatch(r"[0-9a-f]{32}", self.nonce):
            raise ValueError("Invalid nonce")
        if type(self.reply_to) is not str or (self.reply_to and
                not re.fullmatch(r"[0-9a-f]{32}", self.reply_to)):
            raise ValueError("Invalid reply binding")
        if (self.kind == "reply") != bool(self.reply_to):
            raise ValueError("Invalid request/reply relationship")
        integer(self.issued, 0, 2**63 - 1)
        integer(self.expires, self.issued + 1, min(self.issued + MAX_TTL, 2**63 - 1))
        integer(self.body_size, 0, MAX_BODY)

    def signing_message(self):
        return bytes.fromhex(commitment("wire-header", asdict(self)))


def public_key_hex(private_key):
    from cryptography.hazmat.primitives import serialization
    return private_key.public_key().public_bytes(
        serialization.Encoding.Raw, serialization.PublicFormat.Raw).hex()


def seal(private_key, *, network, manifest, recipient, kind, body, now,
         ttl=30, reply_to=""):
    if type(body) is not bytes or len(body) > MAX_BODY:
        raise ValueError("Oversized body")
    integer(ttl, 1, MAX_TTL)
    header = WireHeader(network, manifest, public_key_hex(private_key),
                        recipient, kind, uuid4().hex, reply_to, now, now + ttl,
                        sha256(body).hexdigest(), len(body))
    signature = private_key.sign(header.signing_message()).hex()
    raw = canonical({"header": asdict(header), "signature": signature,
                     "body": base64.b64encode(body).decode("ascii")})
    if len(raw) > MAX_FRAME:
        raise ValueError("Oversized frame")
    return header, raw


def validate_trusted_keys(keys):
    """Trust is an explicit bounded collection of complete pinned identities."""
    if type(keys) not in (tuple, list, set, frozenset) or not 1 <= len(keys) <= 4096:
        raise ValueError("Invalid pinned trust collection")
    return frozenset(digest_value(key) for key in keys)


def open_frame(raw, *, network, manifest, recipient, trusted_keys, now,
               expected_kind=None, expected_reply_to=None):
    """Validate exact bytes, freshness, identity, scope and reply binding.

    Caller MUST consume the nonce in durable replay storage before handling
    a request with side effects. A successful parse is not job authorization.
    """
    if type(raw) is not bytes or not 1 <= len(raw) <= MAX_FRAME:
        raise ValueError("Invalid frame size")
    integer(now, 0, 2**63 - 1)
    identifier(network)
    digest_value(manifest)
    digest_value(recipient)
    trust = validate_trusted_keys(trusted_keys)
    if expected_kind is not None and (type(expected_kind) is not str or expected_kind not in KINDS):
        raise ValueError("Invalid expected message kind")
    if expected_reply_to is not None and (type(expected_reply_to) is not str
            or not re.fullmatch(r"[0-9a-f]{32}", expected_reply_to)):
        raise ValueError("Invalid expected reply nonce")
    try:
        data = _strict_json(raw)
        if type(data) is not dict or set(data) != {"header", "signature", "body"}:
            raise ValueError("Invalid frame shape")
        if canonical(data) != raw:
            raise ValueError("Noncanonical encoding")
        if type(data["header"]) is not dict or type(data["body"]) is not str:
            raise ValueError("Invalid header or body type")
        header = WireHeader(**data["header"])
        if (header.network != network or header.manifest != manifest
                or header.recipient != recipient or header.sender not in trust
                or header.issued > now or now >= header.expires
                or (expected_kind is not None and header.kind != expected_kind)
                or (expected_reply_to is not None and header.reply_to != expected_reply_to)):
            raise ValueError("Message outside trust, time or request scope")
        signature = data["signature"]
        if type(signature) is not str or not re.fullmatch(r"[0-9a-f]{128}", signature):
            raise ValueError("Invalid signature encoding")
        if len(data["body"]) != 4*((header.body_size+2)//3):
            raise ValueError("Body encoding size mismatch")
        body = base64.b64decode(data["body"], validate=True)
        if (len(body) != header.body_size or sha256(body).hexdigest() != header.body_digest
                or base64.b64encode(body).decode("ascii") != data["body"]):
            raise ValueError("Body integrity mismatch")
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(header.sender)).verify(
            bytes.fromhex(signature), header.signing_message())
        return header, body
    except (TypeError, KeyError, UnicodeError, binascii.Error, RecursionError) as exc:
        raise ValueError("Malformed CodeMesh frame") from exc
    except Exception as exc:
        if isinstance(exc, ValueError):
            raise
        raise ValueError("Frame authentication failed") from exc
