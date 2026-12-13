# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-04/18 enforce exact typed acknowledgements and final consent/stop checks.
"""Thin consumer client for the scoped testnet service.

Use from an IDE background thread, not a UI callback. Only networking, small
buffers, hashing and control messages; no local model, build or test runner.
No automatic fallback or payment authorization.
"""
from __future__ import annotations

import base64
from dataclasses import asdict
from hashlib import sha256

from .codemesh_execution import RemoteRequest
from .codemesh_protocol import canonical, digest_value, integer
from .codemesh_transfer import MAX_BLOB, MAX_CHUNK
from .codemesh_transport import TestnetClient
from .codemesh_wire import _strict_json, MAX_BODY
from .codemesh_privacy import DisclosurePolicy


class ThinClient:
    def __init__(self, transport, *, authorized_jobs, authorized_blobs, privacy=None):
        if not isinstance(transport, TestnetClient):
            raise ValueError("Expected configured testnet transport")
        if (type(authorized_jobs) not in (tuple,list,set,frozenset)
                or type(authorized_blobs) not in (tuple,list,set,frozenset)
                or len(authorized_jobs)>4096 or len(authorized_blobs)>2048):
            raise ValueError("Scope budget exceeded")
        if privacy is not None and (type(privacy) is not DisclosurePolicy
                or privacy.manifest != transport.manifest):
            raise ValueError("Disclosure policy scope mismatch")
        self.privacy = privacy
        self.transport = transport
        self.jobs = frozenset(digest_value(v) for v in authorized_jobs)
        self.blobs = frozenset(digest_value(v) for v in authorized_blobs)

    def _control(self, kind, payload, *, request=None):
        raw = self.transport.exchange(kind, canonical(payload), request=request,
                                      privacy=self.privacy if request is not None else None)
        data = _strict_json(raw)
        if type(data) is not dict or canonical(data)!=raw:
            raise ValueError("Invalid signed control reply")
        return data

    def _job(self, digest):
        if digest_value(digest) not in self.jobs:
            raise PermissionError("Unapproved job")
        return digest

    def _disclosure(self, request):
        if self.privacy is None:
            raise PermissionError("No explicit local disclosure policy")
        return self.privacy.authorize(request,recipient=self.transport.peer_key)

    def submit(self, request):
        if type(request) is not RemoteRequest:
            raise ValueError("Expected approved remote request")
        self._job(request.digest)
        self._disclosure(request)
        if (request.manifest_digest != self.transport.manifest
                or request.peer_key != self.transport.peer_key
                or not set(request.blob_digests).issubset(self.blobs)):
            raise PermissionError("Request outside approved scope")
        return self._job_status(request.digest,
            self._control("job", asdict(request), request=request))

    def status(self, job):
        return self._job_status(self._job(job),
                                self._control("status", {"job":job}))

    def cancel(self, job):
        return self._job_status(self._job(job),
                                self._control("cancel", {"job":job}))

    def _job_status(self, job, data):
        if (data.get("job") != job or data.get("payment_authorized") is not False
                or data.get("state") not in ("queued","running","completed",
                    "failed","expired","deferred","canceled","acknowledged")):
            raise ValueError("Invalid job status")
        if data["state"]=="completed":
            digest_value(data.get("digest"))
            integer(data.get("size"),1,MAX_BODY)
        return data

    def upload(self, digest, size, stream, *, request=None, should_stop=lambda:False):
        """Upload a seekable approved immutable stream in 128 KiB chunks.

        The receiver verifies the whole hash. The caller is responsible for
        obtaining the approved digest from an immutable local snapshot.
        """
        if digest_value(digest) not in self.blobs:
            raise PermissionError("Unapproved blob")
        integer(size,1,MAX_BLOB)
        self._disclosure(request)
        self._job(request.digest)
        grant = self.privacy.authorize_blob(request,recipient=self.transport.peer_key,
                                            digest=digest,size=size)
        if should_stop():
            return False
        reply = self._control("blob", {"job":request.digest,"op":"begin","digest":digest,"size":size}, request=request)
        offset = integer(reply.get("received"),0,size)
        if offset != size and offset % MAX_CHUNK:
            raise ValueError("Invalid resume offset")
        if should_stop():
            return False
        stream.seek(offset)
        while offset<size:
            if should_stop():
                return False
            count = min(MAX_CHUNK,size-offset)
            chunk = stream.read(count)
            if type(chunk) is not bytes or len(chunk)!=count:
                raise ValueError("Local snapshot changed or incomplete")
            self._disclosure(request)
            if not grant.verify_chunk(offset,chunk):
                raise PermissionError("Chunk differs from locally approved disclosure")
            response = self._control("blob", {"job":request.digest,"op":"put","digest":digest,
                "offset":offset,"data":base64.b64encode(chunk).decode("ascii"),
                "chunk_digest":sha256(chunk).hexdigest()}, request=request)
            offset += count
            if (integer(response.get("received"),0,size) != offset
                    or response.get("complete") is not (offset==size)):
                raise ValueError("Invalid transfer acknowledgement")
        if should_stop():
            return False
        self._disclosure(request)
        return not should_stop()

    def result(self, job, *, should_stop=lambda:False):
        """Fetch and hash one bounded candidate; it is NOT accepted code."""
        if should_stop():
            return None
        status = self.status(job)
        if status["state"]!="completed":
            return None
        size = status["size"]
        chunks = []
        for offset in range(0,size,MAX_CHUNK):
            if should_stop():
                return None
            body = self.transport.exchange("result",
                canonical({"job":job,"offset":offset}))
            if type(body) is not bytes or len(body)!=min(MAX_CHUNK,size-offset):
                raise ValueError("Unexpected result chunk size")
            chunks.append(body)
        result = b"".join(chunks)
        if sha256(result).hexdigest()!=status["digest"]:
            raise ValueError("Candidate result hash mismatch")
        return None if should_stop() else result
