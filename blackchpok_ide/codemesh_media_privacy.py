# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-18/19 serialize media revocation and persist consent clock observations.
"""Explicit local media consent; no live network or confidential key release.

Only public/synthetic testnet media is eligible. PNG structural screening
cannot detect secrets in pixels, steganography or embedded prompt injection.
The trusted UI must show the exact selected image and obtain consent.
"""
from __future__ import annotations

from dataclasses import dataclass
from hashlib import sha256
from time import time
from threading import RLock

from .codemesh_media_protocol import MediaRequest
from .codemesh_media_artifacts import inspect_png
from .codemesh_privacy import BlobDisclosure, EXPORTABLE, RevocationStore, _consent_clock
from .codemesh_screening import approved_text_disclosure
from .codemesh_protocol import digest_value, integer


@dataclass(frozen=True)
class MediaGrant:
    request: str
    recipient: str
    expires: int
    blobs: tuple[BlobDisclosure,...]

    def __post_init__(self):
        digest_value(self.request)
        digest_value(self.recipient)
        integer(self.expires,1,2**63-1)
        if (type(self.blobs) is not tuple or not 1<=len(self.blobs)<=5
                or any(type(b) is not BlobDisclosure or b.classification not in EXPORTABLE
                       for b in self.blobs)):
            raise ValueError("Restricted or invalid media grant")


def prepare_media_grant(request, *, prompt, prompt_class, images,
                        expires, confirmed=False):
    """Local selection only; each image is (exact bytes, classification).

    Caller must separately validate actual provenance, visible pixel content
    and recipient consent. No automatic screenshot capture or disclosure.
    Do not invoke this from an agent tool as a substitute for user consent.
    """
    if confirmed is not True or type(request) is not MediaRequest:
        raise PermissionError("Explicit local media consent required")
    integer(expires,1,request.expires)
    task=request.task
    if type(images) is not tuple or len(images)!=len(task.references):
        raise ValueError("Image selection differs from contract")
    if type(prompt) is not bytes or not 1<=len(prompt)<=65536:
        raise ValueError("Prompt exceeds media runtime limit")
    text=approved_text_disclosure(prompt,classification=prompt_class)
    if text.digest!=task.prompt_digest:
        raise PermissionError("Prompt differs from approved task")
    blobs=[text]
    for expected,item in zip(task.references,images):
        if type(item) is not tuple or len(item)!=2:
            raise ValueError("Invalid selected image")
        body,classification=item
        if classification not in EXPORTABLE or inspect_png(body)!=expected:
            raise PermissionError("Restricted or changed image")
        blobs.append(BlobDisclosure.from_approved_bytes(body,classification=classification))
    if len({b.digest for b in blobs})!=len(blobs) or sum(b.size for b in blobs)>8*1024*1024:
        raise ValueError("Aggregate media disclosure budget exceeded")
    return MediaGrant(request.digest,request.capability.peer,expires,tuple(blobs))


class MediaDisclosure:
    """Explicit grant and durable revocation checked before each chunk.

    No adapter calls the transport yet. Do not route media via text grants.
    """
    def __init__(self,request,grant,revocations,*,clock=time):
        if (type(request) is not MediaRequest or type(grant) is not MediaGrant
                or type(revocations) is not RevocationStore
                or revocations.manifest!=request.task.manifest
                or grant.request!=request.digest or grant.recipient!=request.capability.peer
                or grant.expires>request.expires
                or tuple(b.digest for b in grant.blobs)!=(request.task.prompt_digest,)+tuple(r.digest for r in request.task.references)
                or tuple(b.size for b in grant.blobs[1:])!=tuple(r.size for r in request.task.references)
                or sum(b.size for b in grant.blobs)>8*1024*1024):
            raise PermissionError("Media consent scope mismatch")
        self.request,self.grant,self.revocations,self.clock=request,grant,revocations,clock
        if not callable(clock):
            raise ValueError("Expected local clock")
        self._closed=False
        self._lock=RLock()
        self._last_time=None

    def revoke(self):
        with self._lock:
            self._closed=True
            self.revocations.revoke(self.request.digest,self.grant.expires)

    def authorize(self,*,recipient):
        with self._lock:
            try:
                observed = _consent_clock(self.clock)
            except Exception as exc:
                self._closed=True
                raise PermissionError("Consent clock unavailable") from exc
            if self._last_time is not None and observed < self._last_time:
                self._closed=True
            self._last_time=observed
            if self._closed or recipient!=self.grant.recipient:
                raise PermissionError("Media consent expired or withdrawn")
            now = int(observed)
            try:
                denied=self.revocations.is_revoked(self.request.digest, now=now)
            except Exception as exc:
                self._closed=True
                raise PermissionError("Consent state unavailable") from exc
            if denied or now >= self.grant.expires:
                self._closed=True
                raise PermissionError("Media consent expired or withdrawn")
            return self.grant

    def authorize_chunk(self,*,recipient,digest,offset,body):
        self.authorize(recipient=recipient)
        for blob in self.grant.blobs:
            if blob.digest==digest and blob.verify_chunk(offset,body):
                return True
        raise PermissionError("Media chunk outside approved bytes")
