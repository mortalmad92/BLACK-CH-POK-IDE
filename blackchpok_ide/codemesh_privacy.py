"""Fail-closed disclosure grants for CodeMesh review/testnet.

This is a local consent boundary, NOT a TEE or an automatic secret scanner.
Only explicitly classified public/synthetic artifacts may leave the client
through this adapter. Private/confidential work remains blocked until an
audited protected-execution/key-release path exists. Never export credentials.
A remote worker, model, or discovery advertisement cannot issue these grants.
"""
from __future__ import annotations

from dataclasses import dataclass
from hashlib import sha256
from time import time
from types import MappingProxyType

from .codemesh_execution import RemoteRequest
from .codemesh_protocol import digest_value, integer
from .codemesh_transfer import MAX_BLOB, MAX_CHUNK

CLASSES = frozenset(("public", "synthetic", "private", "confidential", "secret", "unknown"))
EXPORTABLE = frozenset(("public", "synthetic"))


@dataclass(frozen=True)
class BlobDisclosure:
    digest: str
    size: int
    classification: str
    chunks: tuple[str, ...]

    def __post_init__(self):
        digest_value(self.digest)
        integer(self.size, 1, MAX_BLOB)
        if self.classification not in CLASSES:
            raise ValueError("Unknown disclosure classification")
        count = (self.size + MAX_CHUNK - 1) // MAX_CHUNK
        if type(self.chunks) is not tuple or len(self.chunks) != count:
            raise ValueError("Invalid immutable chunk commitments")
        for item in self.chunks:
            digest_value(item)

    @classmethod
    def from_approved_bytes(cls, body, *, classification):
        """Trusted local consent adapter only; never classify by model output."""
        if type(body) is not bytes or not 1 <= len(body) <= MAX_BLOB:
            raise ValueError("Invalid bounded immutable artifact")
        return cls(sha256(body).hexdigest(), len(body), classification,
                   tuple(sha256(body[i:i+MAX_CHUNK]).hexdigest()
                         for i in range(0, len(body), MAX_CHUNK)))

    def verify_chunk(self, offset, body):
        integer(offset, 0, self.size-1)
        if offset % MAX_CHUNK:
            return False
        return (type(body) is bytes
                and len(body) == min(MAX_CHUNK, self.size-offset)
                and sha256(body).hexdigest() == self.chunks[offset//MAX_CHUNK])


@dataclass(frozen=True)
class DisclosureGrant:
    request_digest: str
    recipient: str
    expires_at: int
    blobs: tuple[BlobDisclosure, ...]

    def __post_init__(self):
        digest_value(self.request_digest)
        digest_value(self.recipient)
        integer(self.expires_at, 1, 2**63-1)
        if (type(self.blobs) is not tuple or not 1 <= len(self.blobs) <= 256
                or any(type(b) is not BlobDisclosure for b in self.blobs)
                or len({b.digest for b in self.blobs}) != len(self.blobs)
                or sum(b.size for b in self.blobs) > MAX_BLOB):
            raise ValueError("Invalid bounded disclosure scope")


class DisclosurePolicy:
    """Immutable per-manifest local grants; fail closed on missing consent.

    Do not pass grants constructed from network input. A trusted local UI
    must obtain explicit consent for each recipient, role and artifact.
    Request digest binds the role, peer, manifest, inputs and deadline.
    This gate intentionally has no "attested=True" bypass.
    """
    def __init__(self, manifest, grants, *, clock=time):
        self.manifest = digest_value(manifest)
        if (type(grants) is not tuple or len(grants)>4096
                or any(type(grant) is not DisclosureGrant for grant in grants)
                or len({g.request_digest for g in grants})!=len(grants)):
            raise ValueError("Invalid local disclosure grants")
        if not callable(clock):
            raise ValueError("Expected local clock")
        self._grants = MappingProxyType({g.request_digest:g for g in grants})
        self._clock = clock

    def authorize(self, request, *, recipient):
        if type(request) is not RemoteRequest:
            raise PermissionError("Explicit approved request required")
        now = integer(int(self._clock()), 0, 2**63-1)
        grant = self._grants.get(request.digest)
        if (grant is None or request.manifest_digest!=self.manifest
                or request.peer_key!=recipient or grant.recipient!=recipient
                or now>=min(grant.expires_at,request.deadline)
                or tuple(b.digest for b in grant.blobs)!=request.blob_digests
                or sum(b.size for b in grant.blobs)!=request.input_bytes):
            raise PermissionError("No current exact disclosure consent")
        if any(b.classification not in EXPORTABLE for b in grant.blobs):
            raise PermissionError("Private, secret or unknown data blocked on ordinary workers")
        return grant

    def authorize_blob(self, request, *, recipient, digest, size):
        grant = self.authorize(request,recipient=recipient)
        for blob in grant.blobs:
            if blob.digest==digest and blob.size==size:
                return blob
        raise PermissionError("Artifact outside current disclosure scope")
