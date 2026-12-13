# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-04/19 retain at-most-once job state on failed worker startup and enforce grant during result delivery.
"""One explicitly provisioned multimodal testnet job, signed TLS transport.

Reuse testnet_handler and TransferStore. No public listener, no arbitrary
requests, no private assets, no wallet. One worker and one bounded result.
The supplied gate MUST be the same gate used by conflicting local inference
and model loading. Host is responsible for real cancellation verification.
"""
from __future__ import annotations

import base64
from hashlib import sha256
from threading import Event, Lock, Thread
from time import time, monotonic

from .codemesh_media_privacy import MediaDisclosure
from .codemesh_media_backends import VisionAdapter, PipelineAdapter
from .codemesh_media_artifacts import inspect_png
from .codemesh_protocol import canonical, digest_value, integer
from .codemesh_transfer import TransferStore, MAX_CHUNK
from .codemesh_wire import WireHeader, _strict_json
from .provider_admission import OwnerFirstAdmission


class MediaService:
    """Trusted local enrollment, single exact request, at-most-once admission."""
    def __init__(self,*,policy,store,buyer,gate,backend,clock=time):
        if (type(policy) is not MediaDisclosure or type(store) is not TransferStore
                or not isinstance(gate,OwnerFirstAdmission)
                or type(backend) not in (VisionAdapter,PipelineAdapter)
                or backend.capability!=policy.request.capability
                or store.manifest!=policy.request.task.manifest
                or store.recipient!=policy.request.capability.peer):
            raise ValueError("Explicit matching provider scope required")
        self.policy,self.store,self.gate,self.backend=policy,store,gate,backend
        self.request=policy.request
        self.buyer=digest_value(buyer)
        if not callable(clock):
            raise ValueError("Expected trusted clock")
        self.clock=clock
        self._lock=Lock()
        self._stop=Event()
        self._state="waiting"
        self._output=None
        self._metadata=None
        self._thread=None
        self._uncertain=None
        self._blobs={b.digest:b for b in policy.grant.blobs}

    def _control(self,header,body):
        if (type(header) is not WireHeader or header.network!="testnet"
                or header.manifest!=self.store.manifest
                or header.recipient!=self.store.recipient or header.sender!=self.buyer):
            raise PermissionError("Unapproved media caller")
        data=_strict_json(body)
        if (type(data) is not dict or canonical(data)!=body
                or data.get("request")!=self.request.digest):
            raise PermissionError("Media request mismatch")
        if header.kind in ("job","status","cancel"):
            if set(data)!={"request"}:
                raise ValueError("Invalid media control")
        elif header.kind=="blob":
            if set(data) not in ({"request","op","digest","size"},
                                 {"request","op","digest","offset","data","chunk_digest"}):
                raise ValueError("Invalid upload")
            digest_value(data["digest"])
            blob=self._blobs.get(data["digest"])
            if blob is None:
                raise PermissionError("Unapproved input")
            if data["op"]=="begin" and set(data)=={"request","op","digest","size"}:
                if integer(data["size"],1,8*1024*1024)!=blob.size:
                    raise ValueError("Input size mismatch")
            elif data["op"]=="put" and set(data)=={"request","op","digest","offset","data","chunk_digest"}:
                integer(data["offset"],0,blob.size-1)
                digest_value(data["chunk_digest"])
                if type(data["data"]) is not str or len(data["data"])>175000:
                    raise ValueError("Oversized chunk")
            else:
                raise ValueError("Unsupported blob command")
        elif header.kind=="result":
            if set(data)!={"request","index","offset"}:
                raise ValueError("Invalid result request")
            integer(data["index"],0,3)
            integer(data["offset"],0,8*1024*1024-1)
        else:
            raise ValueError("Unsupported media command")
        if header.kind in ("job","blob","result","status"):
            self.policy.authorize(recipient=self.store.recipient)
            if self._stop.is_set() and header.kind!="status":
                raise PermissionError("Media request stopped")
        return data

    def authorize(self,header,body):
        try:
            self._control(header,body)
            return True
        except Exception:
            return False

    def _status(self):
        with self._lock:
            result={"request":self.request.digest,"state":self._state,"spend_authorized":False}
            if self._state=="completed":
                result.update(self._metadata)
            return canonical(result)

    def dispatch(self,header,body):
        """Call only after signed frame authentication and nonce consumption."""
        data=self._control(header,body)
        if header.kind=="blob":
            digest=data["digest"]
            if data["op"]=="begin":
                return canonical({"received":self.store.begin(digest,data["size"],authorized=self._blobs)})
            chunk=base64.b64decode(data["data"],validate=True)
            self.policy.authorize_chunk(recipient=self.store.recipient,digest=digest,
                                        offset=data["offset"],body=chunk)
            received,complete=self.store.put(digest,data["offset"],chunk,data["chunk_digest"],
                                             authorized=self._blobs)
            return canonical({"received":received,"complete":complete})
        if header.kind=="job":
            with self._lock:
                if self._state=="waiting":
                    size=self.store.complete_size(tuple(self._blobs),authorized=self._blobs)
                    if size==sum(b.size for b in self._blobs.values()):
                        if self.store.claim_job(self.request.digest,self.request.expires,now=int(self.clock())):
                            self._state="queued"
                            self._thread=Thread(target=self._run,name="BlackChpokMedia",daemon=True)
                            try:
                                self._thread.start()
                            except BaseException:
                                # The durable claim remains consumed. A fresh
                                # independently authorized attempt is needed.
                                self._thread=None
                                self._state="failed"
                                raise
                        else:
                            self._state="deferred"
        elif header.kind=="cancel":
            self._stop.set()
            with self._lock:
                if self._state in ("waiting","completed"):
                    self._state="canceled"
                    self._output=None
                    self._metadata=None
        elif header.kind=="result":
            with self._lock:
                self.policy.authorize(recipient=self.store.recipient)
                if self._state!="completed" or self._stop.is_set() or int(self.clock())>=self.request.expires:
                    raise PermissionError("Media result unavailable")
                blobs=(self._output.text,) if self._output.text else self._output.images
                index,offset=data["index"],data["offset"]
                if index>=len(blobs) or offset>=len(blobs[index]) or offset%MAX_CHUNK:
                    raise ValueError("Invalid output chunk")
                return blobs[index][offset:offset+MAX_CHUNK]
        return self._status()

    def _read(self,blob,stop):
        chunks=[]
        for offset in range(0,blob.size,MAX_CHUNK):
            if stop():
                return None
            chunk,_=self.store.read_chunk(blob.digest,offset,authorized=self._blobs)
            if not blob.verify_chunk(offset,chunk):
                raise ValueError("Stored media differs from consent")
            chunks.append(chunk)
        body=b"".join(chunks)
        if sha256(body).hexdigest()!=blob.digest:
            raise ValueError("Stored media hash mismatch")
        return body

    def _finish(self,state,output=None):
        metadata=None if output is None else {"result":output.digest,"text":bool(output.text),
            "blobs":[{"digest":sha256(b).hexdigest(),"size":len(b)}
                     for b in ((output.text,) if output.text else output.images)]}
        with self._lock:
            if self._stop.is_set() or (state=="completed" and int(self.clock())>=self.request.expires):
                state,output,metadata="canceled",None,None
            self._state,self._output,self._metadata=state,output,metadata

    def _run(self):
        lease=None
        returned=True  # No backend call until explicitly marked below.
        try:
            self.policy.authorize(recipient=self.store.recipient)
            if self._stop.is_set() or int(self.clock())>=self.request.expires:
                self._finish("canceled")
                return
            cap=self.backend.max_tokens if type(self.backend) is VisionAdapter else 1
            lease=self.gate.try_remote(cap)
            if lease is None:
                self._finish("deferred")
                return
            next_consent_check=0.0
            def stop():
                nonlocal next_consent_check
                if (self._stop.is_set() or int(self.clock())>=min(self.request.expires,self.policy.grant.expires)
                        or self.gate.remote_should_stop(lease)):
                    return True
                if monotonic()<next_consent_check:
                    return False
                try:
                    self.policy.authorize(recipient=self.store.recipient)
                    next_consent_check=monotonic()+0.5
                    return False
                except Exception:
                    return True
            self._finish("running")
            bodies=[]
            for blob in self.policy.grant.blobs:
                body=self._read(blob,stop)
                if body is None:
                    returned=True  # Backend never started.
                    self._finish("canceled")
                    return
                bodies.append(body)
            if stop():
                returned=True
                self._finish("canceled")
                return
            # Stored input recovery may finish inside the cached consent
            # interval. Check the durable grant directly before inference.
            self.policy.authorize(recipient=self.store.recipient)
            if stop():
                self._finish("canceled")
                return
            returned=False
            output=self.backend.run(self.request,bodies[0],tuple(bodies[1:]),stop)
            returned=True
            self.policy.authorize(recipient=self.store.recipient)
            if stop():
                self._finish("canceled")
            else:
                self._finish("completed",output)
        except Exception:
            self._finish("failed")
        finally:
            if lease is not None:
                if returned:
                    self.gate.finish_remote(lease)
                else:
                    self.gate.configure(enabled=False,cancellation_verified=False)
                    with self._lock:
                        self._uncertain=lease

    def confirm_backend_stopped(self):
        """Local trusted host only. Never exposed on the wire."""
        with self._lock:
            if self._uncertain is None:
                return False
            if not self.gate.finish_remote(self._uncertain):
                return False
            self._uncertain=None
            return True
