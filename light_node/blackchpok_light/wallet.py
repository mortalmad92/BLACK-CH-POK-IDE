# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: LIGHT-03 exact decimal conversion and offline verification of review-only transfer drafts.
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
import tempfile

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
    """Publish complete encrypted bytes exclusively; never overwrite a wallet."""
    path = Path(path)
    if path.is_symlink() or path.parent.is_symlink():
        raise ValueError("Unsupported key path.")
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(dir=path.parent, prefix=".wallet-",
                                         delete=False) as stream:
            temporary = Path(stream.name)
            stream.write(raw)
            stream.flush()
            os.fsync(stream.fileno())
        # No fallback to a nonexclusive copy or replacement on unsupported FS.
        os.link(temporary, path)
    finally:
        if temporary is not None:
            try:
                temporary.unlink(missing_ok=True)
            except OSError:
                pass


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
    path = Path(path)
    if path.is_symlink() or path.parent.is_symlink() or not path.is_file():
        raise OSError("Existing wallet required.")
    flags = (os.O_RDONLY | getattr(os, "O_BINARY", 0)
             | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0))
    with os.fdopen(os.open(path, flags), "rb") as stream:
        info = os.fstat(stream.fileno())
        if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
                or not 0 < info.st_size <= 8192
                or getattr(info, "st_file_attributes", 0) & 0x400):
            raise ValueError("Invalid wallet file.")
        if os.name == "posix" and (info.st_uid != os.getuid() or info.st_mode & 0o077):
            raise PermissionError("Private wallet file permissions required.")
        raw = stream.read(8193)
        after = os.fstat(stream.fileno())
        current = path.lstat()
        def revision(value):
            return (value.st_dev, value.st_ino, value.st_size,
                    value.st_mtime_ns, value.st_ctime_ns)
        if revision(info) != revision(after) or revision(after) != revision(current):
            raise OSError("Wallet changed during read.")
    if len(raw) != info.st_size or not raw.startswith(b"-----BEGIN ENCRYPTED PRIVATE KEY-----"):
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
