# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-04/07/19 propagate measured expiry and enforce approved frozen route before provisioning.
"""Bridge mixed graph leases to the existing typed MediaClient.

Trusted local host owns enrollment, exact recipient consent/provisioning,
independent review, and scoped candidate persistence. This adapter never
creates grants, starts a model locally, spends tokens or applies files.
"""
from __future__ import annotations

from dataclasses import dataclass, asdict, replace
from functools import cached_property
from time import time

from .codemesh_protocol import commitment, digest_value, identifier, integer
from .codemesh_mixed_plan import MixedPlan, MixedNode
from .codemesh_mixed_coordinator import Route
from .codemesh_mixed_journal import MixedReceipt
from .codemesh_media_protocol import (MediaTask, MediaRef, MediaRequest, MediaCapability,
    MODALITIES, IMAGE_OUTPUT, select_media_peer, MAX_IMAGES, MAX_BYTES, MAX_PIXELS)
from .codemesh_media_client import MediaClient
from .codemesh_media_backends import MediaOutput
from .codemesh_media_artifacts import inspect_png, decode_png_worker
from .codemesh_media_quality import MediaEvidence, acceptance_preview
from .codemesh_wire import public_key_hex
from .compute_market import CAP_MICRO


@dataclass(frozen=True)
class VisualBundle:
    """Commit exact visual descriptors, producing result and optional staged tree."""
    result: str
    references: tuple[MediaRef,...]
    tree: str | None=None

    def __post_init__(self):
        digest_value(self.result)
        if self.tree is not None:
            digest_value(self.tree)
        if (type(self.references) is not tuple or not 1<=len(self.references)<=MAX_IMAGES
                or any(type(r) is not MediaRef for r in self.references)
                or sum(r.size for r in self.references)>MAX_BYTES
                or sum(r.width*r.height for r in self.references)>MAX_PIXELS):
            raise ValueError("Invalid bounded visual reference bundle")

    @cached_property
    def digest(self):
        return commitment("mixed-visual-bundle-v1",asdict(self))


@dataclass(frozen=True)
class MediaNodeSpec:
    """Freeze intent before generated reference hashes are known."""
    modality: str
    prompt_digest: str
    rubric_digest: str
    buyer: str
    benchmark: str
    capabilities: tuple[str,...]
    reviewers: tuple[tuple[str,str,str],...]
    static_refs: tuple[MediaRef,...]=()
    reference_sources: tuple[str,...]=()
    output_width: int=0
    output_height: int=0
    output_count: int=0
    max_output_bytes: int=262144
    steps: int=0
    subjective_approval: bool=True
    review_cap_micro: int=0

    def __post_init__(self):
        if type(self.modality) is not str or self.modality not in MODALITIES:
            raise ValueError("Unsupported media modality")
        for v in (self.prompt_digest,self.rubric_digest,self.buyer,self.benchmark):
            digest_value(v)
        if (type(self.capabilities) is not tuple or not 1<=len(self.capabilities)<=256
                or len(set(self.capabilities))!=len(self.capabilities)):
            raise ValueError("Explicit approved capabilities required")
        for cap in self.capabilities:
            digest_value(cap)
        if (type(self.reviewers) is not tuple or not 1<=len(self.reviewers)<=32
                or any(type(r) is not tuple or len(r)!=3 for r in self.reviewers)
                or len({r[0] for r in self.reviewers})!=len(self.reviewers)):
            raise ValueError("Explicit independent reviewer registry required")
        for key,operator,environment in self.reviewers:
            digest_value(key)
            identifier(operator)
            digest_value(environment)
        if (type(self.static_refs) is not tuple or len(self.static_refs)>MAX_IMAGES
                or any(type(r) is not MediaRef for r in self.static_refs)
                or type(self.reference_sources) is not tuple or len(self.reference_sources)>MAX_IMAGES
                or len(set(self.reference_sources))!=len(self.reference_sources)):
            raise ValueError("Invalid reference scope")
        for key in self.reference_sources:
            identifier(key)
        integer(self.review_cap_micro,0,CAP_MICRO)
        integer(self.max_output_bytes,1,MAX_BYTES)
        if type(self.subjective_approval) is not bool:
            raise ValueError("Explicit acceptance policy required")
        if self.modality in IMAGE_OUTPUT:
            integer(self.output_width,1,4096)
            integer(self.output_height,1,4096)
            integer(self.output_count,1,MAX_IMAGES)
            integer(self.steps,1,100)
            if self.output_width*self.output_height*self.output_count>MAX_PIXELS:
                raise ValueError("Output pixel budget exceeded")
        else:
            for value in (self.output_width,self.output_height,self.output_count,self.steps):
                integer(value,0,0)
            integer(self.max_output_bytes,1,262144)

    @cached_property
    def digest(self):
        return commitment("mixed-media-spec-v1",asdict(self))

    def task(self,plan,node,refs,resolve):
        if (type(plan) is not MixedPlan or type(node) is not MixedNode
                or node.spec_digest!=self.digest or node.kind!=self.modality
                or not set(self.reference_sources).issubset(node.dependencies)
                or self.review_cap_micro>node.cap_micro):
            raise ValueError("Media specification outside frozen plan")
        if self.modality=="visual_qa":
            visual={n.piece_id for n in plan.nodes if n.piece_id in node.dependencies
                    and n.kind in ("preview","image_generate","image_edit")}
            if not visual or not visual.issubset(self.reference_sources):
                raise ValueError("Visual QA must analyze the actual visual dependencies")
        references=list(self.static_refs)
        parents={key:artifact for key,artifact,_ in refs}
        for key in self.reference_sources:
            bundle=resolve(parents[key])
            if type(bundle) is not VisualBundle or bundle.digest!=parents[key]:
                raise ValueError("Visual dependency commitment mismatch")
            if next(n for n in plan.nodes if n.piece_id==key).kind=="preview" and bundle.tree is None:
                raise ValueError("Preview must bind staged tree")
            references.extend(bundle.references)
        return MediaTask(plan.digest,node.piece_id,self.modality,self.prompt_digest,
            self.rubric_digest,tuple(references),plan.deadline,node.cap_micro-self.review_cap_micro,
            self.output_width,self.output_height,self.output_count,self.max_output_bytes,
            self.steps,self.subjective_approval)


class MixedMediaAdapter:
    """Concrete media driver, with trusted host adapters for missing services.

    client_for(request) must return an exact approved MediaClient or None
    while consent/provisioning is pending. stream_for(digest) returns an
    authorized immutable stream. candidate_for(request, client, stop) owns
    bounded encrypted persistence/resume and returns the exact MediaOutput
    from client.result (or authenticated recovery). review(request,output)
    returns (MediaEvidence, buyer signature) or None while pending. Reviewer
    dispatch needs its own explicit media disclosure grant. publish stores
    the accepted artifact and optional VisualBundle for dependency lookup.
    cancel_for(lease) reconciles a previously provisioned exact request even
    after dependency invalidation/restart; it must never start a new job.
    """
    def __init__(self,plan,*,specs,capabilities,observations,resolve,client_for,
                 stream_for,candidate_for,review,publish,cancel_for,signer,clock=time):
        if type(plan) is not MixedPlan:
            raise ValueError("Frozen mixed plan required")
        callbacks=(observations,resolve,client_for,stream_for,candidate_for,review,publish,cancel_for,clock)
        if not all(callable(cb) for cb in callbacks):
            raise ValueError("Explicit host services required")
        if (type(capabilities) is not tuple or len(capabilities)>4096
                or any(type(c) is not MediaCapability for c in capabilities)):
            raise ValueError("Invalid enrolled media capabilities")
        self.plan=plan
        self.specs=dict(specs)
        media={n.piece_id:n for n in plan.nodes if n.kind in MODALITIES}
        if set(self.specs)!=set(media):
            raise ValueError("Incomplete media specifications")
        for key,spec in self.specs.items():
            if type(spec) is not MediaNodeSpec or spec.digest!=media[key].spec_digest:
                raise ValueError("Unapproved media specification")
        self.caps={c.digest:c for c in capabilities}
        if len(self.caps)!=len(capabilities):
            raise ValueError("Duplicate capability")
        self.observations,self.resolve,self.client_for=observations,resolve,client_for
        self.stream_for,self.candidate_for,self.review=stream_for,candidate_for,review
        self.publish,self.cancel_for,self.clock=publish,cancel_for,clock
        self.signer=signer
        self.acceptor=public_key_hex(signer)

    def choose(self,node,refs,budget):
        spec=self.specs[node.piece_id]
        task=spec.task(self.plan,node,refs,self.resolve)
        if budget<spec.review_cap_micro:
            return None
        raw=self.observations(task)
        if type(raw) not in (tuple,list) or len(raw)>4096:
            raise ValueError("Invalid bounded media observations")
        from .codemesh_media_protocol import MediaObservation
        if any(type(o) is not MediaObservation for o in raw):
            raise ValueError("Untrusted observation shape")
        observations=tuple(o for o in raw
                           if self.caps.get(o.capability.digest)==o.capability
                           and o.capability.peer!=self.acceptor
                           and o.capability.peer!=spec.buyer)
        now=int(self.clock())
        chosen=select_media_peer(task,observations,approved_capabilities=spec.capabilities,
            benchmark=spec.benchmark,now=now,remaining_micro=budget-spec.review_cap_micro)
        if chosen is None:
            return None
        # At most 600 seconds, never extend the measured offer freshness.
        ttl=min(600,chosen.expires-now,self.plan.deadline-now)
        if ttl<1:
            return None
        return Route(chosen.capability.peer,chosen.capability.digest,
                     chosen.quote_micro+spec.review_cap_micro,ttl,
                     min(chosen.expires,self.plan.deadline))

    def _request(self,node,lease,refs):
        spec=self.specs[node.piece_id]
        cap=self.caps.get(lease["route"])
        if (cap is None or cap.digest not in spec.capabilities or cap.peer!=lease["worker"]
                or lease["quote_micro"]<spec.review_cap_micro):
            raise PermissionError("Persisted media route no longer approved")
        task=spec.task(self.plan,node,refs,self.resolve)
        if (cap.peer in (self.acceptor,spec.buyer) or int(self.clock())>=lease["deadline"]):
            raise PermissionError("Media route expired or conflicts with local authority")
        return MediaRequest(task,lease["attempt"],cap,
            lease["quote_micro"]-spec.review_cap_micro,lease["deadline"])

    def advance(self,node,lease,refs,stop):
        if stop():
            return None
        request=self._request(node,lease,refs)
        client=self.client_for(request)
        if client is None:
            return None
        if type(client) is not MediaClient or client.request!=request:
            raise PermissionError("Unapproved media client")
        if stop() or int(self.clock())>=request.expires:
            return None
        client.policy.authorize(recipient=request.capability.peer)
        status=client.status()
        state=status["state"]
        if state=="waiting":
            for blob in client.policy.grant.blobs:
                if stop():
                    return None
                with self.stream_for(blob.digest) as stream:
                    if not client.upload(stream,blob.digest,stop=stop):
                        return None
            if not stop():
                client.submit()
            return None
        if state in ("queued","running"):
            return None
        if state!="completed":
            raise ValueError("Media provider did not produce candidate")
        output=self.candidate_for(request,client,stop)
        if output is None or stop():
            return None
        if type(output) is not MediaOutput or output.request!=request.digest or output.digest!=status.get("result"):
            raise ValueError("Recovered media candidate mismatch")
        task=request.task
        if task.modality in IMAGE_OUTPUT:
            if output.text or len(output.images)!=task.output_count or sum(map(len,output.images))>task.max_output_bytes:
                raise ValueError("Image candidate outside contract")
            descriptors=tuple(inspect_png(body) for body in output.images)
            if any((r.width,r.height)!=(task.output_width,task.output_height) for r in descriptors):
                raise ValueError("Unexpected candidate geometry")
            # A recovered/remote candidate is untrusted even if its container
            # commitment matches. Decode in this worker before review or publish.
            for body,descriptor in zip(output.images,descriptors):
                if stop():
                    return None
                client.policy.authorize(recipient=request.capability.peer)
                decode_png_worker(body,descriptor)
            bundle=VisualBundle(output.digest,descriptors)
        else:
            if output.images or not 1<=len(output.text)<=task.max_output_bytes:
                raise ValueError("Vision candidate outside contract")
            output.text.decode("utf-8",errors="strict")
            bundle=None
        # Recovery may have taken long enough for the original grant to expire
        # or be withdrawn. Never hand such a candidate to the reviewer.
        if stop():
            return None
        client.policy.authorize(recipient=request.capability.peer)
        if stop():
            return None
        reviewed=self.review(request,output)
        if reviewed is None or stop():
            return None
        evidence,approval=reviewed
        spec=self.specs[node.piece_id]
        if type(evidence) is not MediaEvidence:
            raise ValueError("Expected independent media evidence")
        verdict=acceptance_preview(request,evidence,result_digest=output.digest,
            reviewers={k:(o,e) for k,o,e in spec.reviewers},buyer=spec.buyer,
            now=int(self.clock()),approval_signature=approval)
        if not verdict["evidence_accepted"]:
            raise PermissionError("Media quality or consent not accepted")
        client.policy.authorize(recipient=request.capability.peer)
        if stop():
            return None
        artifact=output.digest if bundle is None else bundle.digest
        if self.publish(request,output,bundle,evidence) is not True:
            return None
        # Persistence is not acceptance: do not sign a receipt after a
        # callback has crossed a cancellation, consent or evidence boundary.
        if stop():
            return None
        client.policy.authorize(recipient=request.capability.peer)
        if stop():
            return None
        if int(self.clock())>=min(evidence.expires,request.expires):
            raise PermissionError("Media acceptance expired during publication")
        receipt=MixedReceipt(self.plan.digest,node.piece_id,lease["attempt"],lease["inputs"],
            artifact,evidence.digest,self.acceptor,lease["worker"],lease["route"],
            lease["quote_micro"],min(evidence.expires,request.expires))
        return replace(receipt,signature=self.signer.sign(receipt.message()).hex())

    def cancel(self,node,lease):
        return self.cancel_for(lease)
