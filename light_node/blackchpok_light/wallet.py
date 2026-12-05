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
import stat
import secrets

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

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


def create(path: Path, password: str) -> str:
    path = Path(path)
    if path.is_symlink() or path.parent.is_symlink():
        raise ValueError("Unsupported key path.")
    key = Ed25519PrivateKey.generate()
    raw = key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                            serialization.BestAvailableEncryption(_password(password)))
    flags = os.O_CREAT | os.O_EXCL | os.O_WRONLY | getattr(os, "O_BINARY", 0)
    with os.fdopen(os.open(path, flags, 0o600), "wb") as stream:
        stream.write(raw)
        stream.flush()
        os.fsync(stream.fileno())
    return address(key)


def unlock(path: Path, password: str):
    path = Path(path)
    if path.is_symlink() or path.parent.is_symlink() or not path.is_file():
        raise OSError("Existing wallet required.")
    flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0)
    with os.fdopen(os.open(path, flags), "rb") as stream:
        info = os.fstat(stream.fileno())
        if not stat.S_ISREG(info.st_mode) or not 0 < info.st_size <= 8192:
            raise ValueError("Invalid wallet file.")
        if os.name == "posix" and info.st_mode & 0o077:
            raise PermissionError("Private wallet file permissions required.")
        raw = stream.read(8193)
    if len(raw) > 8192 or not raw.startswith(b"-----BEGIN ENCRYPTED PRIVATE KEY-----"):
        raise ValueError("Encrypted wallet required.")
    key = serialization.load_pem_private_key(raw, _password(password))
    if not isinstance(key, Ed25519PrivateKey):
        raise ValueError("Invalid wallet key type.")
    return key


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
