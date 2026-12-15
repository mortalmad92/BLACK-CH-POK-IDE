# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-04/14 immutable adapter policy, clock rollback fence and cancellation before worker callbacks.
# Remaining: actual backend isolation, interruptibility and physical resource acceptance.
"""Trusted worker-side role adapter for the controlled CodeMesh testnet.

Only approved immutable request/blob grants are accepted. No arbitrary
shell, local IDE credentials or network supplied Python callables. The coder
callback and verifier registry must be provided by the actual trusted runtime.
"""
from __future__ import annotations

from dataclasses import asdict
from hashlib import sha256
import math
from threading import Lock
from types import MappingProxyType

from .codemesh_execution import RemoteRequest
from .codemesh_protocol import Manifest, canonical, digest_value, blob_digest, integer
from .codemesh_transfer import TransferStore, MAX_CHUNK
from .codemesh_verification import VerificationPlan, verify_piece
from .codemesh_wire import _strict_json, public_key_hex
from .scoped_code_edit import NativeScopedCoder, grants_from_blobs, validate_patch


class WorkerRoleAdapter:
    def __init__(self, *, manifest, store, identity, granted_requests,
                 plans, registry, coder=None, clock=None,
                 native_runtime=None, native_model="", scoped_output_tokens=2048):
        if type(manifest) is not Manifest or manifest.network!="testnet":
            raise ValueError("Testnet manifest required")
        if not isinstance(store,TransferStore) or store.manifest!=manifest.digest:
            raise ValueError("Transfer scope differs from manifest")
        key = public_key_hex(identity)
        if store.recipient!=key:
            raise ValueError("Worker identity mismatch")
        from collections.abc import Mapping
        if (type(granted_requests) not in (tuple,list,set,frozenset) or not isinstance(plans,Mapping)
                or not isinstance(registry,Mapping) or len(granted_requests)>4096 or len(plans)>2048 or len(registry)>128):
            raise ValueError("Adapter policy exceeds limits")
        self.manifest,self.store,self.identity = manifest,store,identity
        self.key = key
        self.grants = frozenset(digest_value(x) for x in granted_requests)
        self.plans = MappingProxyType(dict(plans))
        self.registry = MappingProxyType(dict(registry))
        if native_runtime is not None:
            if coder is not None:
                raise ValueError("Select one trusted coder backend")
            coder = NativeScopedCoder(native_runtime, contract_digest=manifest.contract_digest,
                                      expected_model=native_model, max_output_tokens=scoped_output_tokens)
        elif native_model:
            raise ValueError("Native model selection requires a native runtime")
        self.coder = coder
        if clock is None:
            from time import time
            clock = time
        if not callable(clock):
            raise ValueError("Expected trusted clock")
        self.clock=clock
        self._clock_lock = Lock()
        self._last_now = None
        self._clock_fault = False

    def _now(self):
        with self._clock_lock:
            if self._clock_fault:
                raise PermissionError("Worker clock unavailable")
            try:
                value = self.clock()
                if (type(value) not in (int, float) or not math.isfinite(value)
                        or not 0 <= value < 2**63 - 1
                        or (self._last_now is not None and value < self._last_now)):
                    raise ValueError("Invalid or rolled-back worker clock")
                self._last_now = value
                return int(value)
            except Exception as exc:
                self._clock_fault = True
                raise PermissionError("Worker clock unavailable") from exc

    def admit(self,request):
        if type(request) is not RemoteRequest:
            return False
        try:
            now = self._now()
        except PermissionError:
            return False
        if (request.digest not in self.grants
                or request.manifest_digest!=self.manifest.digest
                or request.peer_key!=self.key
                or not now<request.deadline<=self.manifest.deadline
                or request.charge_cap_micro>self.manifest.cap_micro):
            return False
        spec = next((p for p in self.manifest.pieces if p.piece_id==request.piece_id),None)
        if spec is None:
            return False
        if request.role=="coder":
            if not callable(self.coder):
                return False
        elif request.role=="verifier":
            plan = self.plans.get(request.piece_id)
            if (type(plan) is not VerificationPlan or plan.environment!=request.environment
                    or plan.digest!=spec.spec_digest):
                return False
        else:
            return False
        return self.store.complete_size(request.blob_digests,
                    authorized=request.blob_digests)==request.input_bytes

    def _read(self,request,stop):
        result = {}
        total = 0
        for digest in request.blob_digests:
            if stop():
                return None
            chunks,offset = [],0
            size = self.store.complete_size((digest,),authorized=request.blob_digests)
            if size is None:
                raise ValueError("Incomplete immutable input")
            while True:
                if stop():
                    return None
                chunk,chunk_hash = self.store.read_chunk(digest,offset,
                                             authorized=request.blob_digests)
                if type(chunk) is not bytes or len(chunk)!=min(MAX_CHUNK,size-offset) or sha256(chunk).hexdigest()!=chunk_hash:
                    raise ValueError("Stored chunk corrupted")
                chunks.append(chunk)
                total += len(chunk)
                if total>request.input_bytes:
                    raise ValueError("Actual input exceeds approved bound")
                offset += len(chunk)
                if offset>size:
                    raise ValueError("Stored blob changed")
                if offset==size:
                    break
                if len(chunk)!=MAX_CHUNK:
                    raise ValueError("Invalid chunk boundary")
            body = b"".join(chunks)
            if sha256(body).hexdigest()!=digest:
                raise ValueError("Stored blob digest mismatch")
            result[digest] = body
        if total!=request.input_bytes:
            raise ValueError("Input byte count mismatch")
        return result

    def execute(self,request,stop):
        """Called by BackgroundExecutor only after local admission."""
        if not callable(stop):
            raise ValueError("Expected cooperative cancellation callback")
        if stop():
            return b""
        if not self.admit(request):
            raise PermissionError("Request not locally authorized")
        original_stop=stop
        def stop():
            if original_stop():
                return True
            try:
                return self._now() >= request.deadline
            except PermissionError:
                return True
        blobs = self._read(request,stop)
        if blobs is None or stop():
            return b""
        if request.role=="coder":
            # Trusted callback owns model isolation, token limit, cancellation
            # acknowledgement and scoped context interpretation.
            grants = grants_from_blobs(blobs.values(),
                contract_digest=self.manifest.contract_digest, piece=request.piece_id)
            result=self.coder(request,blobs,stop)
            if stop():
                return b""
            spec=next(p for p in self.manifest.pieces if p.piece_id==request.piece_id)
            if type(result) is not bytes or not 1<=len(result)<=spec.max_bytes:
                raise ValueError("Coder output exceeds piece contract")
            if grants:
                validate_patch(result, grants, contract_digest=self.manifest.contract_digest,
                               piece=request.piece_id)
            return result
        # Coordinator uses the final reference for the canonical verifier
        # metadata. It is bound to the exact approved request digest.
        raw = blobs[request.blob_digests[-1]]
        data = _strict_json(raw)
        keys = {"manifest","piece","attempt","inputs","worker","artifact","context"}
        if type(data) is not dict or set(data)!=keys or canonical(data)!=raw:
            raise ValueError("Invalid verifier metadata")
        if (data["manifest"]!=request.manifest_digest or data["piece"]!=request.piece_id
                or data["attempt"]!=request.attempt_id or data["inputs"]!=request.input_digest
                or data["worker"]==self.key or type(data["context"]) is not list
                or len(data["context"])>254):
            raise PermissionError("Verifier metadata scope mismatch")
        digest_value(data["worker"])
        digest_value(data["artifact"])
        if any(type(v) is not str for v in data["context"]) or len(set(data["context"]))!=len(data["context"]):
            raise ValueError("Invalid verifier context references")
        for digest in data["context"]:
            digest_value(digest)
        expected = set(data["context"]) | {data["artifact"],request.blob_digests[-1]}
        if expected!=set(blobs):
            raise ValueError("Unexpected verification inputs")
        body = blobs[data["artifact"]]
        if blob_digest(body)!=data["artifact"]:
            raise ValueError("Candidate mismatch")
        plan = self.plans[request.piece_id]
        context = {digest:blobs[digest] for digest in data["context"]}
        grants = grants_from_blobs(context.values(),
            contract_digest=self.manifest.contract_digest, piece=request.piece_id)
        if grants:
            validate_patch(body, grants, contract_digest=self.manifest.contract_digest,
                           piece=request.piece_id)
        # The trusted gate registry receives the approved context as a
        # read-only mapping, not mutable host files or remote commands.
        from .codemesh_cache import CachedGate
        bound = {}
        gate_names = {gate.implementation: gate.name for gate in plan.gates}
        for implementation,check in self.registry.items():
            if type(check) is CachedGate and (check.implementation!=implementation
                    or gate_names.get(implementation)!=check.profile.gate
                    or check.cache.verifier!=self.key
                    or check.cache.manifest!=self.manifest.digest):
                continue  # Missing mandatory check must remain UNKNOWN.
            if callable(check):
                def gate(subject,stopping,check=check):
                    return check(subject,MappingProxyType(context),stopping)
                bound[implementation] = gate
        if stop():
            return b""
        evidence = verify_piece(self.manifest,plan,attempt=request.attempt_id,
            inputs=request.input_digest,body=body,worker_key=data["worker"],
            signer=self.identity,registry=bound,stop=stop,clock=self._now)
        return b"" if evidence is None or stop() else canonical(asdict(evidence))
