# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: LIGHT-03 independent verified encrypted wallet reads, exclusive publication and existing offline draft verification.
"""Separate encrypted spending-key foundation; no balance or transfer authority.

A draft is not a transaction and cannot be broadcast to the legacy chain.
The service identity is never used to sign spending instructions.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import secrets

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey, Ed25519PublicKey
from cryptography.exceptions import InvalidSignature

DOMAIN = "BLACKCHPOK:LIGHT:TRANSFER-INTENT:REVIEW-ONLY:v1"
CAP_MICRO = 21_000_000_000_000


def _password(password):
    if not isinstance(password, str) or not 16 <= len(password) <= 256:
        raise ValueError("Use a strong separate wallet password (16–256 characters).")
    return password.encode("utf-8")


def public_hex(key):
    return key.public_key().public_bytes(serialization.Encoding.Raw,
                                         serialization.PublicFormat.Raw).hex()


def address(key):
    return "chpok1" + hashlib.sha256(bytes.fromhex(public_hex(key))).hexdigest()[:38]


def _publish_new(path: Path, raw: bytes) -> None:
    from .file_io import publish_new
    publish_new(path,raw)


def create(path: Path, password: str) -> str:
    path = Path(path)
    if path.is_symlink() or path.parent.is_symlink():
        raise ValueError("Unsupported key path.")
    key = Ed25519PrivateKey.generate()
    raw = key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                            serialization.BestAvailableEncryption(_password(password)))
    _publish_new(path, raw)
    return address(key)


def _read_encrypted(path: Path) -> bytes:
    from .file_io import read_bytes
    raw=read_bytes(path,limit=8192,private=True)
    if not raw.startswith(b"-----BEGIN ENCRYPTED PRIVATE KEY-----"):
        raise ValueError("Encrypted wallet required.")
    return raw


def _decrypt(raw: bytes, password: str):
    key = serialization.load_pem_private_key(raw, _password(password))
    if not isinstance(key, Ed25519PrivateKey):
        raise ValueError("Invalid wallet key type.")
    return key


def unlock(path: Path, password: str):
    return _decrypt(_read_encrypted(path), password)


def copy_encrypted_wallet(source: Path, destination: Path, password: str, *,
                          expected_address: str | None = None) -> str:
    """Backup or restore exact encrypted bytes after verifying the identity.

    Existing destinations are never overwritten, even if the bytes match.
    The caller must choose a trusted private destination directory.
    """
    raw = _read_encrypted(source)
    identity = address(_decrypt(raw, password))
    if expected_address is not None and identity != expected_address:
        raise PermissionError("Wallet identity does not match expected address.")
    _publish_new(destination, raw)
    return identity


def parse_amount(text: str) -> int:
    """Exact micro-CHPOK conversion; no Decimal rounding or exponent notation."""
    if type(text) is not str or len(text)>40:
        raise ValueError("Invalid amount.")
    match=re.fullmatch(r"([0-9]{1,14})(?:[.,]([0-9]{1,6}))?",text.strip())
    if match is None:
        raise ValueError("Invalid amount.")
    units=int(match[1])*1_000_000+int((match[2] or "").ljust(6,"0"))
    if not 0<units<=CAP_MICRO:
        raise ValueError("Invalid amount.")
    return units


def verify_draft(document: dict) -> bool:
    """Authenticate only the draft domain, never authorize spending."""
    fields={"domain","sender","public_key","recipient","amount_micro_chpok",
            "nonce","activation_authorized","signature","broadcast_allowed"}
    try:
        if type(document) is not dict or set(document)!=fields:
            return False
        if (document["domain"]!=DOMAIN or document["activation_authorized"] is not False
                or document["broadcast_allowed"] is not False):
            return False
        for name,size in (("public_key",64),("nonce",64),("signature",128)):
            if type(document[name]) is not str or not re.fullmatch("[0-9a-f]{%d}"%size,document[name]):
                return False
        public=bytes.fromhex(document["public_key"])
        sender="chpok1"+hashlib.sha256(public).hexdigest()[:38]
        recipient=document["recipient"]
        units=document["amount_micro_chpok"]
        if (document["sender"]!=sender or type(recipient) is not str
                or not re.fullmatch(r"chpok1[0-9a-f]{38}",recipient)
                or recipient==sender or type(units) is not int or not 0<units<=CAP_MICRO):
            return False
        payload={k:v for k,v in document.items() if k not in ("signature","broadcast_allowed")}
        message=json.dumps(payload,sort_keys=True,separators=(",",":")).encode("ascii")
        Ed25519PublicKey.from_public_bytes(public).verify(bytes.fromhex(document["signature"]),message)
        return True
    except (ValueError,TypeError,InvalidSignature,UnicodeError):
        return False


def draft(key, recipient: str, amount_micro: int) -> dict:
    if (not isinstance(recipient, str) or not re.fullmatch(r"chpok1[0-9a-f]{38}", recipient)
            or recipient == address(key) or type(amount_micro) is not int
            or not 0 < amount_micro <= CAP_MICRO):
        raise ValueError("Invalid recipient or amount.")
    intent = {"domain": DOMAIN, "sender": address(key), "public_key": public_hex(key),
              "recipient": recipient, "amount_micro_chpok": amount_micro,
              "nonce": secrets.token_hex(32), "activation_authorized": False}
    message = json.dumps(intent, sort_keys=True, separators=(",", ":")).encode("ascii")
    return dict(intent, signature=key.sign(message).hex(), broadcast_allowed=False)
