# CHPOK-STABLE-REVIEW: 2026-12-15 | static-reviewed; runtime-tests=pending
# Scope: pinned artifact identity, bounded piece verification and whole-stream integrity.
"""Review-only weight artifact verification, separate from logical layer placement.

An independently approved manifest digest is required. No downloads, paths,
model execution, GPU allocation, redistribution authorization or payment.
A verified stream is evidence of bytes read, not a durable file admission.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass
from hashlib import sha256
from functools import cached_property

from .codemesh_protocol import commitment, digest_value, integer
from .gpu_fabric import ModelManifest

MAX_CHUNK = 4 * 1024 * 1024
MAX_CHUNKS = 131072


@dataclass(frozen=True)
class WeightArtifact:
    model_digest: str
    weights_digest: str
    license_digest: str
    total_bytes: int
    chunk_bytes: int
    chunks: tuple[str, ...]

    def __post_init__(self):
        for value in (self.model_digest, self.weights_digest, self.license_digest):
            digest_value(value)
        integer(self.chunk_bytes, 1, MAX_CHUNK)
        integer(self.total_bytes, 1, self.chunk_bytes * MAX_CHUNKS)
        count = (self.total_bytes + self.chunk_bytes - 1) // self.chunk_bytes
        if type(self.chunks) is not tuple or len(self.chunks) != count:
            raise ValueError("Invalid immutable chunk table")
        for digest in self.chunks:
            digest_value(digest)

    @cached_property
    def digest(self):
        return commitment("gpu-weight-artifact-v1", asdict(self))

    def size_at(self, index):
        integer(index, 0, len(self.chunks) - 1)
        return min(self.chunk_bytes, self.total_bytes - index * self.chunk_bytes)


def _admit(model, artifact, approved_digest, approved_license_digest):
    if type(model) is not ModelManifest or type(artifact) is not WeightArtifact:
        raise ValueError("Immutable model and artifact required")
    digest_value(approved_digest)
    digest_value(approved_license_digest)
    if (artifact.digest != approved_digest or artifact.model_digest != model.digest
            or artifact.weights_digest != model.weights_digest
            or artifact.license_digest != approved_license_digest):
        raise PermissionError("Artifact or license approval mismatch")


def _piece(artifact, index, data):
    if (type(data) is not bytes or len(data) != artifact.size_at(index)
            or sha256(data).hexdigest() != artifact.chunks[index]):
        raise ValueError("Weight chunk length or digest mismatch")


def verify_chunk(model, artifact, index, data, *, approved_digest, approved_license_digest):
    """Check a single piece against an independently pinned artifact."""
    _admit(model, artifact, approved_digest, approved_license_digest)
    _piece(artifact, index, data)
    return True


def verify_stream(model, artifact, stream, *, approved_digest, approved_license_digest):
    """Read one complete ordered artifact with bounded memory.

    Caller owns the binary stream and deadline. Short reads are permitted;
    premature EOF, overlong reads and trailing bytes fail closed.
    """
    _admit(model, artifact, approved_digest, approved_license_digest)
    whole = sha256()
    for index in range(len(artifact.chunks)):
        remaining = artifact.size_at(index)
        piece = bytearray()
        while remaining:
            data = stream.read(remaining)
            if type(data) is not bytes or not 1 <= len(data) <= remaining:
                raise ValueError("Invalid or truncated weight stream")
            piece.extend(data)
            remaining -= len(data)
        _piece(artifact, index, bytes(piece))
        whole.update(piece)
    if stream.read(1) != b"" or whole.hexdigest() != artifact.weights_digest:
        raise ValueError("Trailing bytes or whole weight digest mismatch")
    return {"status": "VERIFIED_BYTES", "artifact_digest": artifact.digest,
            "weights_digest": whole.hexdigest(), "total_bytes": artifact.total_bytes,
            "execution_authorized": False, "redistribution_authorized": False,
            "spend_authorized": False}


def validate_range_headers(model, artifact, index, *, status, content_range,
                           content_encoding, approved_digest, approved_license_digest):
    """Reject a full-body or wrong range before any response body is read."""
    _admit(model, artifact, approved_digest, approved_license_digest)
    length = artifact.size_at(index)
    start = index * artifact.chunk_bytes
    expected = f"bytes {start}-{start + length - 1}/{artifact.total_bytes}"
    if (type(status) is not int or status != 206
            or type(content_range) is not str or content_range != expected
            or (content_encoding is not None and
                (type(content_encoding) is not str or content_encoding != "identity"))
            or length == artifact.total_bytes):
        raise ValueError("Exact partial identity-encoded response required")
    return length


def verify_range_response(model, artifact, index, data, **headers):
    """Validate exact partial response headers and immutable bytes."""
    validate_range_headers(model, artifact, index, **headers)
    _piece(artifact, index, data)
    return True


def read_verified_range(model, artifact, index, stream, **headers):
    """Read at most one approved chunk plus one trailing-byte probe.

    The trusted transport owns connection identity, redirect policy, deadline
    and response framing. Never pass an unbounded or non-deadlined network
    stream. This is a bounded reader, not a network transport.
    """
    remaining = validate_range_headers(model, artifact, index, **headers)
    piece = bytearray()
    while remaining:
        data = stream.read(remaining)
        if type(data) is not bytes or not 1 <= len(data) <= remaining:
            raise ValueError("Invalid or truncated range body")
        piece.extend(data)
        remaining -= len(data)
    if stream.read(1) != b"":
        raise ValueError("Trailing range body bytes")
    data = bytes(piece)
    _piece(artifact, index, data)
    return data
