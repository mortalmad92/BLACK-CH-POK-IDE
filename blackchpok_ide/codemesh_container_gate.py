# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-14/18 reject malformed verifier context before hashing or allocating its encoded envelope.
"""Trusted verifier harness adapter for the opt-in container testnet runner.

A pinned image must implement an independently protected test oracle. A
container exit code alone never proves quality. Do not run candidate-supplied
commands or trust its stdout as the verdict; the harness owns the protocol.
"""
from __future__ import annotations

import base64
from hashlib import sha256

from .codemesh_protocol import canonical, commitment, digest_value
from .codemesh_sandbox import DockerSandbox, BackendReleaseUncertain, MAX_INPUT
from .codemesh_verification import GateInput
from .codemesh_wire import _strict_json


class ContainerGate:
    def __init__(self,sandbox,*,gate_name,harness_digest):
        if type(sandbox) is not DockerSandbox:
            raise ValueError("Explicit trusted sandbox adapter required")
        from .codemesh_protocol import identifier
        self.gate_name=identifier(gate_name)
        self.harness_digest=digest_value(harness_digest)
        self.sandbox=sandbox

    @property
    def implementation(self):
        return commitment("container-check-v1",[self.gate_name,
                           self.harness_digest,self.sandbox.profile.digest])

    def __call__(self,subject,context,stop):
        from collections.abc import Mapping
        if (type(subject) is not GateInput or type(subject.body) is not bytes
                or not isinstance(context, Mapping) or not 1<=len(context)<=256):
            return "UNKNOWN"
        if stop() or sha256(subject.body).hexdigest()!=subject.artifact_digest:
            return "UNKNOWN"
        # The approved context is already bounded by WorkerRoleAdapter.
        # Bound the encoded envelope separately to avoid base64 amplification.
        items = tuple(context.items())
        if (any(type(digest) is not str or type(body) is not bytes for digest,body in items)
                or len(subject.body)+sum(len(body) for _,body in items)>MAX_INPUT*2//3):
            return "UNKNOWN"
        entries=[]
        for digest,body in sorted(items):
            if sha256(body).hexdigest()!=digest:
                return "UNKNOWN"
            entries.append([digest,base64.b64encode(body).decode("ascii")])
        envelope={"manifest":subject.manifest_digest,"piece":subject.subject,
            "attempt":subject.attempt,"inputs":subject.input_digest,
            "artifact":subject.artifact_digest,"environment":subject.environment,
            "gate":self.gate_name,"implementation":self.implementation,
            "candidate":base64.b64encode(subject.body).decode("ascii"),
            "context":entries}
        raw=canonical(envelope)
        if len(raw)>MAX_INPUT:
            return "UNKNOWN"
        result=self.sandbox.run(raw,stop)
        if result.status!="completed" or stop():
            return "UNKNOWN"
        try:
            reply=_strict_json(result.body)
            if (type(reply) is not dict or canonical(reply)!=result.body
                    or set(reply)!={"request","gate","status"}
                    or reply["request"]!=sha256(raw).hexdigest()
                    or reply["gate"]!=self.gate_name
                    or reply["status"] not in ("PASS","FAIL","UNKNOWN")):
                return "UNKNOWN"
            return reply["status"]
        except (ValueError,TypeError,KeyError,RecursionError):
            return "UNKNOWN"
