# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-18 verify local request enrollment and refresh consent immediately before durable dispatch or result access.
"""Bind authenticated testnet frames to explicit local job and blob grants.

No public discovery, real-wallet spending, arbitrary shell or filesystem
access. A trusted operator must provision exact request digests before
dispatch; this deliberately cannot treat a signed remote request as consent.
"""
from __future__ import annotations

import base64
from hashlib import sha256

from .codemesh_background import BackgroundExecutor, Outcome
from .codemesh_execution import RemoteRequest
from .codemesh_privacy import DisclosurePolicy
from types import MappingProxyType
from .codemesh_protocol import canonical, digest_value, integer
from .codemesh_transfer import TransferStore, MAX_CHUNK, MAX_BLOB
from .codemesh_wire import _strict_json, MAX_BODY, WireHeader


def decode_request(body):
    data = _strict_json(body)
    if type(data) is not dict or canonical(data) != body:
        raise ValueError("Noncanonical request")
    if type(data.get("blob_digests")) is not list:
        raise ValueError("Invalid blob references")
    data["blob_digests"] = tuple(data["blob_digests"])
    return RemoteRequest(**data)


class GrantedService:
    """Small bridge for testnet_handler(authorize=..., dispatch=...).

    job_grants maps exact immutable RemoteRequest -> buyer public key.
    policy is independently provisioned local consent for those requests.
    Old sender-wide blob grants are intentionally unsupported.
    """
    def __init__(self, *, executor, store, job_grants, policy):
        if (not isinstance(executor, BackgroundExecutor)
                or not isinstance(store, TransferStore)
                or type(policy) is not DisclosurePolicy
                or policy.manifest != store.manifest):
            raise ValueError("Expected trusted executor, store and exact policy")
        from collections.abc import Mapping
        if not isinstance(job_grants,Mapping) or len(job_grants)>4096:
            raise ValueError("Grant budget exceeded")
        self.executor, self.store, self.policy = executor, store, policy
        jobs = {}
        for request, sender in job_grants.items():
            if (type(request) is not RemoteRequest
                    or request.manifest_digest != store.manifest
                    or request.peer_key != store.recipient):
                raise ValueError("Invalid local job enrollment")
            if request.digest in jobs:
                raise ValueError("Duplicate enrolled request")
            jobs[request.digest]=(request,digest_value(sender))
        self.jobs = MappingProxyType(jobs)

    def _enrolled(self, header, key):
        enrolled = self.jobs.get(digest_value(key))
        if enrolled is None or enrolled[1] != header.sender:
            raise PermissionError("Job outside granted scope")
        return enrolled[0]

    def _grant(self, request):
        if int(self.executor.clock()) >= request.deadline:
            raise PermissionError("Job expired")
        return self.policy.authorize(request, recipient=self.store.recipient)

    def _active(self, request):
        try:
            self._grant(request)
            return True
        except Exception:
            return False

    def _object(self, body, keys):
        data = _strict_json(body)
        if type(data) is not dict or set(data)!=set(keys) or canonical(data)!=body:
            raise ValueError("Invalid control payload")
        return data

    def _job(self, header, body):
        request = decode_request(body)
        if self._enrolled(header, request.digest) != request:
            raise PermissionError("Job outside granted scope")
        self._grant(request)
        return request

    def _job_control(self, header, body, *, with_offset=False):
        data = self._object(body, ("job","offset") if with_offset else ("job",))
        request = self._enrolled(header, data["job"])
        # Authenticated cleanup remains possible after consent withdrawal.
        if header.kind != "cancel":
            self._grant(request)
        if with_offset:
            integer(data["offset"], 0, MAX_BODY)
        return data

    def _blob_control(self, header, body):
        data = _strict_json(body)
        if type(data) is not dict or canonical(data)!=body:
            raise ValueError("Invalid blob request")
        operations = {"begin":{"job","op","digest","size"},
                      "put":{"job","op","digest","offset","data","chunk_digest"}}
        op = data.get("op")
        if type(op) is not str or op not in operations or set(data)!=operations[op]:
            raise ValueError("Unknown blob operation")
        request = self._enrolled(header, data["job"])
        grant = self._grant(request)
        digest = digest_value(data["digest"])
        blob = next((b for b in grant.blobs if b.digest == digest), None)
        if blob is None:
            raise PermissionError("Blob outside job grant")
        if op == "begin":
            if integer(data["size"], 1, MAX_BLOB) != blob.size:
                raise PermissionError("Blob size outside grant")
        else:
            if type(data["data"]) is not str or len(data["data"]) > 175000:
                raise ValueError("Invalid bounded chunk")
            raw = base64.b64decode(data["data"], validate=True)
            digest_value(data["chunk_digest"])
            if (sha256(raw).hexdigest() != data["chunk_digest"]
                    or not blob.verify_chunk(data["offset"], raw)):
                raise PermissionError("Chunk outside grant")
        return data

    def authorize(self, header, body):
        try:
            if (type(header) is not WireHeader or header.network!="testnet"
                    or header.manifest!=self.store.manifest
                    or header.recipient!=self.store.recipient):
                return False
            if header.kind=="job":
                self._job(header,body)
            elif header.kind in ("status","cancel","result"):
                self._job_control(header,body,with_offset=header.kind=="result")
            elif header.kind=="blob":
                self._blob_control(header,body)
            else:
                return False
            return True
        except Exception:
            return False

    def dispatch(self, header, body):
        """Only called after signature, authorization and replay checks."""
        if not self.authorize(header,body):
            raise PermissionError("Request not granted")
        if header.kind=="job":
            request = self._job(header,body)
            # Bound testnet inference to the conservative owner-first cap.
            # Real token budget/role capability must be in the lease adapter.
            size = self.store.complete_size(request.blob_digests,
                authorized=request.blob_digests)
            if size != request.input_bytes:
                return canonical({"job":request.digest,"state":"deferred",
                                  "payment_authorized":False})
            self._grant(request)
            if (self.executor.state(request.digest) is None
                    and self.store.claim_job(request.digest, request.deadline,
                                             now=int(self.executor.clock()))):
                self.executor.submit(request,token_cap=128, authorized=self._active)
            return self._status(request.digest)
        if header.kind in ("status","cancel","result"):
            data = self._job_control(header,body,with_offset=header.kind=="result")
            key = data["job"]
            if header.kind=="cancel":
                try:
                    self.policy.revoke(key)
                finally:
                    self.executor.cancel(key)
                # Acknowledged means cleanup requested, not backend stopped.
                return canonical({"job":key,"state":"acknowledged","payment_authorized":False})
            if header.kind=="result":
                outcome = self.executor.state(key)
                if not isinstance(outcome,Outcome) or outcome.status!="completed":
                    raise PermissionError("Result unavailable")
                offset = data["offset"]
                if offset>=len(outcome.output) or offset%MAX_CHUNK:
                    raise ValueError("Invalid result offset")
                self._grant(self._enrolled(header,key))
                return outcome.output[offset:offset+MAX_CHUNK]
            return self._status(key)
        data = self._blob_control(header,body)
        digest, op = data["digest"], data["op"]
        request=self._enrolled(header,data["job"])
        self._grant(request)
        allowed=request.blob_digests
        if op=="begin":
            return canonical({"received":self.store.begin(digest,data["size"],authorized=allowed)})
        raw = base64.b64decode(data["data"],validate=True)
        received,complete = self.store.put(digest,data["offset"],raw,
            data["chunk_digest"],authorized=allowed)
        return canonical({"received":received,"complete":complete})

    def _status(self,key):
        state = self.executor.state(key)
        if isinstance(state,Outcome):
            return canonical({"job":key,"state":state.status,
                "size":len(state.output),
                "digest":sha256(state.output).hexdigest() if state.output else None,
                "payment_authorized":False})
        return canonical({"job":key,"state":state or "deferred",
                          "payment_authorized":False})
