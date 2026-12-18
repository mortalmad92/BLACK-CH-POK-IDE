# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-18 SEC-01 screen credential backup paths and normalized text without rewriting exports.
"""Bounded local secret screening for explicitly selected CodeMesh artifacts.

Defense in depth only: regex screening cannot prove absence of secrets or
classify private source as public. Never scan the entire user's workspace
automatically. No file reads, telemetry, or secret values in diagnostics.
"""
from __future__ import annotations

import re
import unicodedata
from dataclasses import dataclass

from .codemesh_assembly import safe_relative_path
from .codemesh_privacy import (BlobDisclosure, DisclosureGrant, EXPORTABLE,
                              inherited_classification)
from .codemesh_execution import RemoteRequest
from .codemesh_protocol import integer
from .codemesh_transfer import MAX_BLOB

MAX_TEXT = MAX_BLOB
_BLOCKED_NAMES = frozenset(("id_rsa","id_ed25519","id_ecdsa","credentials",
    "credentials.json","secrets.json","wallet.json","owner_key.json",
    ".npmrc",".pypirc",".netrc",".git-credentials","kubeconfig"))
_BLOCKED_COMPONENTS = frozenset((".git",".ssh",".aws",".gnupg",".kube",
    ".azure",".config","wallet","wallets","secrets","vault"))
_BLOCKED_SUFFIXES = (".pem",".key",".p12",".pfx",".kdbx",".keystore")
_PATTERNS = (
    ("private_key", re.compile(rb"-----BEGIN [A-Z0-9 ]{0,48}PRIVATE KEY-----")),
    ("known_token", re.compile(rb"(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[A-Z0-9]{16}|xox[baprs]-[A-Za-z0-9-]{12,}|sk-(?:proj-)?[A-Za-z0-9_-]{20,})")),
    ("credential_assignment", re.compile(rb"""(?im)\b(?:api[_-]?key|access[_-]?token|client[_-]?secret|password|passwd|private[_-]?key|mnemonic|seed[_-]?phrase|totp[_-]?secret)\b[ \t"']{0,4}[:=][ \t]{0,8}["'][^"'\r\n]{8,}["']""")),
    ("authorization_header", re.compile(rb"(?i)\b(?:Bearer|Basic)[ \t]+[A-Za-z0-9+/_.=-]{16,}")),
)


def path_allowed(path):
    """Portable exact relative path filter, not a filesystem authorization."""
    try:
        safe_relative_path(path)
    except (ValueError,TypeError):
        return False
    components = path.casefold().split("/")
    def sensitive(part):
        # Also protect credential backups and nested environment directories.
        while part.endswith((".bak", ".backup", ".old", ".orig", "~")):
            part = part[:part.rfind(".")] if not part.endswith("~") else part[:-1]
        return (part in _BLOCKED_COMPONENTS or part in _BLOCKED_NAMES
                or part.startswith(".env") or part.endswith(_BLOCKED_SUFFIXES))
    return not any(sensitive(part) for part in components)


def screen_text(body):
    """Return reason codes only. Binary/unsupported text is blocked."""
    if type(body) is not bytes or not 1<=len(body)<=MAX_TEXT:
        return ("unsupported_size",)
    if b"\0" in body:
        return ("unsupported_binary",)
    try:
        text = body.decode("utf-8",errors="strict")
    except UnicodeError:
        return ("unsupported_encoding",)
    normalized = unicodedata.normalize("NFKC", text)
    normalized = "".join(c for c in normalized if unicodedata.category(c) != "Cf")
    # Normalization is only for screening, not rewriting the approved bytes.
    normalized_bytes = normalized.encode("utf-8")
    return tuple(code for code,pattern in _PATTERNS
                 if pattern.search(body) or pattern.search(normalized_bytes))


def approved_text_disclosure(body, *, classification, path=None, parent_classes=None):
    """Trusted local consent preparation; never called on model authority.

    Source artifacts require an explicit local classification. Derived
    artifacts must additionally supply their actual parent classifications.
    This helper only prepares commitments; DisclosurePolicy still requires
    exact recipient/request consent. No silent redaction or rewriting.
    """
    if classification not in EXPORTABLE:
        raise PermissionError("Nonpublic data blocked on ordinary testnet workers")
    if parent_classes is not None and inherited_classification(parent_classes) not in EXPORTABLE:
        raise PermissionError("Derived artifact inherits restricted confidentiality")
    if path is not None and not path_allowed(path):
        raise PermissionError("Sensitive or unsupported path")
    if screen_text(body):
        raise PermissionError("Selected artifact failed local secret screening")
    return BlobDisclosure.from_approved_bytes(body,classification=classification)


@dataclass(frozen=True)
class SelectedText:
    """Local selection, never populated from a remote classification claim."""
    body: bytes
    classification: str
    path: str | None = None
    parent_classes: tuple[str,...] | None = None


def prepare_grant(request, artifacts, *, expires_at):
    """Prepare exact screened grant after the host obtains local consent.

    The caller must present the actual peer, purpose, data scope and retention
    policy to the user. This method does not itself obtain that consent.
    Returns only commitments, never secret values or full workspace content.
    """
    if type(request) is not RemoteRequest:
        raise ValueError("Expected exact approved request")
    integer(expires_at,1,request.deadline)
    if (type(artifacts) is not tuple or len(artifacts)!=len(request.blob_digests)
            or not 1<=len(artifacts)<=256
            or any(type(a) is not SelectedText or type(a.body) is not bytes for a in artifacts)
            or sum(len(a.body) for a in artifacts)!=request.input_bytes
            or request.input_bytes>MAX_BLOB):
        raise ValueError("Selection differs from request budget")
    blobs = tuple(approved_text_disclosure(a.body,classification=a.classification,
                                          path=a.path,parent_classes=a.parent_classes)
                  for a in artifacts)
    if tuple(b.digest for b in blobs)!=request.blob_digests:
        raise PermissionError("Selection differs from exact approved input")
    return DisclosureGrant(request.digest,request.peer_key,expires_at,blobs)
