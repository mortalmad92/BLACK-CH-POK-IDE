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

    job_grants maps request digest -> requester public key. blob_grants maps
    requester key -> explicitly permitted digest collection. The caller must
    build these from local consent and a testnet lease, not a remote message.
    """
    def __init__(self, *, executor, store, job_grants, blob_grants):
        if not isinstance(executor, BackgroundExecutor) or not isinstance(store, TransferStore):
            raise ValueError("Expected trusted executor and transfer store")
        if len(job_grants)>4096 or len(blob_grants)>256:
            raise ValueError("Grant budget exceeded")
        self.executor, self.store = executor, store
        self.jobs = {digest_value(job):digest_value(sender)
                     for job,sender in job_grants.items()}
        self.blobs = {}
        for sender, digests in blob_grants.items():
            if len(digests)>2048:
                raise ValueError("Blob grant budget exceeded")
            self.blobs[digest_value(sender)] = frozenset(digest_value(d) for d in digests)

    def _object(self, body, keys):
        data = _strict_json(body)
        if type(data) is not dict or set(data)!=set(keys) or canonical(data)!=body:
            raise ValueError("Invalid control payload")
        return data

    def _job(self, header, body):
        request = decode_request(body)
        if (request.manifest_digest != self.store.manifest
                or request.peer_key != self.store.recipient
                or self.jobs.get(request.digest) != header.sender
                or not set(request.blob_digests).issubset(self.blobs.get(header.sender, ()))):
            raise PermissionError("Job outside granted scope")
        return request

    def _job_control(self, header, body, *, with_offset=False):
        data = self._object(body, ("job","offset") if with_offset else ("job",))
        key = digest_value(data["job"])
        if self.jobs.get(key) != header.sender:
            raise PermissionError("Job outside granted scope")
        if with_offset:
            integer(data["offset"], 0, MAX_BODY)
        return data

    def _blob_control(self, header, body):
        data = _strict_json(body)
        if type(data) is not dict or canonical(data)!=body:
            raise ValueError("Invalid blob request")
        operations = {"begin":{"op","digest","size"},
                      "put":{"op","digest","offset","data","chunk_digest"},
                      "read":{"op","digest","offset"}}
        op = data.get("op")
        if op not in operations or set(data)!=operations[op]:
            raise ValueError("Unknown blob operation")
        digest = digest_value(data["digest"])
        if digest not in self.blobs.get(header.sender, ()):
            raise PermissionError("Blob outside granted scope")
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
        except (ValueError, TypeError, KeyError, PermissionError, RecursionError):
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
                authorized=self.blobs.get(header.sender, ()))
            if size != request.input_bytes:
                return canonical({"job":request.digest,"state":"deferred",
                                  "payment_authorized":False})
            if (self.executor.state(request.digest) is None
                    and self.store.claim_job(request.digest, request.deadline,
                                             now=int(self.executor.clock()))):
                self.executor.submit(request,token_cap=128)
            return self._status(request.digest)
        if header.kind in ("status","cancel","result"):
            data = self._job_control(header,body,with_offset=header.kind=="result")
            key = data["job"]
            if header.kind=="cancel":
                self.executor.cancel(key)
            if header.kind=="result":
                outcome = self.executor.state(key)
                if not isinstance(outcome,Outcome) or outcome.status!="completed":
                    raise PermissionError("Result unavailable")
                offset = data["offset"]
                if offset>=len(outcome.output) or offset%MAX_CHUNK:
                    raise ValueError("Invalid result offset")
                return outcome.output[offset:offset+MAX_CHUNK]
            return self._status(key)
        data = self._blob_control(header,body)
        digest, op = data["digest"], data["op"]
        allowed = self.blobs[header.sender]
        if op=="begin":
            return canonical({"received":self.store.begin(digest,data["size"],authorized=allowed)})
        if op=="read":
            chunk,_ = self.store.read_chunk(digest,data["offset"],authorized=allowed)
            return chunk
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
