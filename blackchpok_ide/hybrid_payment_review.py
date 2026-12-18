"""Signed synthetic acceptance and cost review for mixed assistance.

No actual wallet, reservation, settlement, transfer or minting. A trusted
local caller must retain the exact preview inputs, approved auditor and
buyer identity. Signatures authenticate review claims, not physical GPU
time, correctness or independence of operators. Replays are read-only;
persistent exactly-once settlement is a separate consensus requirement.
"""
from __future__ import annotations

from dataclasses import asdict,dataclass

from .codemesh_protocol import canonical,commitment,digest_value,identifier,integer
from hashlib import sha256
from .codemesh_payment_contract import valid_signature
from .compute_market import CAP_MICRO,MAX_TOKENS,quote_micro
from .gpu_fabric import MAX_DEVICES,MAX_STAGE_MS
from .hybrid_assistance import ChatPolicy,preview


@dataclass(frozen=True)
class TaskAcceptance:
    task_id: str
    result_digest: str
    evidence_digest: str
    input_tokens: int
    output_tokens: int

    def __post_init__(self):
        identifier(self.task_id)
        digest_value(self.result_digest)
        digest_value(self.evidence_digest)
        integer(self.input_tokens,0,MAX_TOKENS)
        # No input-only charge for a failed or empty generation.
        integer(self.output_tokens,1,MAX_TOKENS)


@dataclass(frozen=True)
class StageAcceptance:
    device_id: str
    evidence_digest: str
    compute_ms: int

    def __post_init__(self):
        identifier(self.device_id)
        digest_value(self.evidence_digest)
        integer(self.compute_ms,1,MAX_STAGE_MS)


@dataclass(frozen=True)
class Acceptance:
    preview_digest: str
    buyer: str
    auditor: str
    tasks: tuple[TaskAcceptance,...]
    fabric_result_digest: str | None
    stages: tuple[StageAcceptance,...]
    fees_micro: int
    expires_at: int

    def __post_init__(self):
        for value in (self.preview_digest,self.buyer,self.auditor):
            digest_value(value)
        if self.buyer==self.auditor:
            raise ValueError("Separate buyer and auditor required")
        for values,kind,key in ((self.tasks,TaskAcceptance,"task_id"),
                                (self.stages,StageAcceptance,"device_id")):
            if (type(values) is not tuple or len(values)>MAX_DEVICES
                    or any(type(v) is not kind for v in values)
                    or tuple(sorted(values,key=lambda v:getattr(v,key)))!=values
                    or len({getattr(v,key) for v in values})!=len(values)):
                raise ValueError("Expected unique canonical acceptance items")
        if self.fabric_result_digest is not None:
            digest_value(self.fabric_result_digest)
        if bool(self.stages)!=(self.fabric_result_digest is not None):
            raise ValueError("Fabric usage requires accepted whole-model result")
        integer(self.fees_micro,0,CAP_MICRO)
        integer(self.expires_at,1,2**63-1)
        evidence=[v.evidence_digest for v in (*self.tasks,*self.stages)]
        if len(set(evidence))!=len(evidence):
            raise ValueError("Repeated usage evidence")

    @property
    def digest(self):
        return commitment("hybrid-accepted-usage-review-v1",asdict(self))

    def message(self,role):
        if role not in ("buyer","auditor"):
            raise ValueError("Invalid acceptance role")
        return bytes.fromhex(commitment("hybrid-acceptance-"+role+"-v1",self.digest))


def review(policy,*,preview_inputs=None,expected_preview_digest,acceptance,
           buyer_signature,auditor_signature,approved_auditor,now,measured_inputs=None):
    """Compute accepted cost and unused cap from a freshly recomputed preview.

    Only separately accepted A tasks are charged; B requires a complete
    accepted session with every planned stage represented exactly once.
    Local GPU stages are zero-cost. No unaccepted/retry usage is charged.
    Fees require an accepted remote result and signed aggregate approval.
    Measured quotes must be revalidated using their original trusted inputs;
    raw roster previews cannot reproduce a measured quote digest.
    This is neither proof of actual compute nor a settlement authorization.
    """
    if (type(policy) is not ChatPolicy or type(acceptance) is not Acceptance
            or (preview_inputs is None)==(measured_inputs is None)
            or (preview_inputs is not None and type(preview_inputs) is not dict)
            or (measured_inputs is not None and type(measured_inputs) is not dict)):
        raise ValueError("Expected exactly one trusted quote input and frozen acceptance")
    digest_value(policy.owner_id)
    digest_value(approved_auditor)
    digest_value(expected_preview_digest)
    integer(now,0,2**63-1)
    if measured_inputs is not None:
        from .gpu_measurement import measured_preview
        # Revalidate at the original host-approved quote time, not the later
        # delivery time. The retained digest commits that time and evidence.
        quote_time=integer(measured_inputs.get("now"),1,2**63-1)
        if quote_time>now:
            raise PermissionError("Quote time cannot follow delivery review")
        plan=measured_preview(policy,**measured_inputs)["preview"]
    else:
        plan=preview(policy,**preview_inputs)
    if (plan["status"] not in ("ASSISTANCE_PREVIEW","LOCAL_ONLY")
            or plan["preview_digest"]!=expected_preview_digest
            or acceptance.preview_digest!=expected_preview_digest
            or acceptance.buyer!=policy.owner_id or acceptance.auditor!=approved_auditor
            or now>=acceptance.expires_at
            or not valid_signature(acceptance.buyer,acceptance.message("buyer"),buyer_signature)
            or not valid_signature(approved_auditor,acceptance.message("auditor"),auditor_signature)):
        raise PermissionError("Exact independently signed acceptance required")
    tasks={row["task"]["task_id"]:row for row in plan["independent_tasks"]}
    fabric=plan["distributed_plan"]
    stages={row["device_id"]:row for row in fabric["stages"]} if fabric else {}
    # All paid roles must have pinned public identities distinct from buyer
    # and auditor. A local stage is allowed only under the owner's own key.
    for row in (*tasks.values(),*stages.values()):
        provider=row["provider_id"]
        digest_value(provider)
        if provider==approved_auditor or (provider==policy.owner_id)!=row.get("local",False):
            raise PermissionError("Overlapping payment and independent review identities")
    task_cost=0
    stage_cost=0
    by_provider={}
    accepted_remote=False
    def add(provider,amount):
        if amount:
            by_provider[provider]=by_provider.get(provider,0)+amount
    for item in acceptance.tasks:
        row=tasks.get(item.task_id)
        if row is None:
            raise PermissionError("Unplanned task acceptance")
        task=row["task"]
        if item.input_tokens>task["input_tokens"] or item.output_tokens>task["max_output_tokens"]:
            raise PermissionError("Task usage exceeds frozen quote")
        amount=quote_micro(item.input_tokens,item.output_tokens,
                           task["input_rate_micro"],task["output_rate_micro"])
        if amount>row["max_charge_micro"]:
            raise PermissionError("Task cost exceeds cap")
        task_cost+=amount
        accepted_remote=True
        add(row["provider_id"],amount)
    if acceptance.fabric_result_digest is not None:
        if not stages or set(stages)!={item.device_id for item in acceptance.stages}:
            raise PermissionError("Incomplete distributed result acceptance")
        for item in acceptance.stages:
            row=stages[item.device_id]
            if item.compute_ms>row["max_compute_ms"]:
                raise PermissionError("Stage usage exceeds frozen quote")
            amount=(item.compute_ms*row["rate_micro_per_second"]+999)//1000
            if amount>row["max_charge_micro"] or row["local"] and amount:
                raise PermissionError("Stage cost exceeds cap")
            stage_cost+=amount
            accepted_remote=accepted_remote or not row["local"]
            add(row["provider_id"],amount)
    if (acceptance.fees_micro>plan["fees_cap_micro"]
            or acceptance.fees_micro and not accepted_remote):
        raise PermissionError("Unapproved fees")
    total=task_cost+stage_cost+acceptance.fees_micro
    if total>plan["aggregate_cap_micro"]:
        raise PermissionError("Aggregate cost exceeds cap")
    result={"status":"SIGNED_SYNTHETIC_COST_REVIEW_ONLY",
            "preview_digest":expected_preview_digest,"acceptance_digest":acceptance.digest,
            "independent_cost_micro":task_cost,"distributed_cost_micro":stage_cost,
            "reviewed_fees_micro":acceptance.fees_micro,
            "provider_cost_micro":dict(sorted(by_provider.items())),
            "total_reviewed_micro":total,
            "unused_cap_micro":plan["aggregate_cap_micro"]-total,
            "spend_authorized":False,"settlement_authorized":False,"activation_authorized":False}
    return dict(result,review_digest=commitment("hybrid-cost-review-v1",result))


AI_DOMAIN="BLACKCHPOK:AI:FUNDED-REVIEW:v1"


def _chain_terms(policy,*,measured_inputs,expected_preview_digest,scope,escrow,
                 approved_auditor,issued,expires):
    """Prepare the exact standalone Chain fixture grant from a measured quote.

    No signature, key access, reservation, dispatch or live wallet action.
    Fee routing is deliberately unsupported until a frozen fee recipient exists.
    """
    from .gpu_measurement import measured_preview
    if type(policy) is not ChatPolicy or type(measured_inputs) is not dict:
        raise ValueError("Expected independently retained measured quote")
    for value in (scope,escrow,approved_auditor,policy.owner_id,expected_preview_digest):
        digest_value(value)
    # Standalone Chain fixture epoch (20 * 365 days), not wall-clock time.
    fixture_minutes=20*365*24*60
    integer(issued,0,fixture_minutes-1)
    integer(expires,issued+1,min(issued+15,fixture_minutes))
    plan=measured_preview(policy,**measured_inputs)["preview"]
    if (plan["status"]!="ASSISTANCE_PREVIEW" or plan["preview_digest"]!=expected_preview_digest
            or plan["fees_cap_micro"] or approved_auditor==policy.owner_id):
        raise PermissionError("Exact measured remote quote without fees required")
    caps={}
    fabric=plan["distributed_plan"]
    for row in (*plan["independent_tasks"],*(fabric["stages"] if fabric else ())):
        key=digest_value(row["provider_id"])
        if key==approved_auditor or (key==policy.owner_id)!=row.get("local",False):
            raise PermissionError("Overlapping payment identities")
        amount=row["max_charge_micro"]
        if amount:
            caps[key]=caps.get(key,0)+amount
    if not caps or sum(caps.values())!=plan["aggregate_cap_micro"]:
        raise PermissionError("No payable remote quote or inconsistent cap")
    return dict(domain=AI_DOMAIN,scope=scope,escrow=escrow,buyer=policy.owner_id,
                auditor=approved_auditor,quote=expected_preview_digest,caps=dict(sorted(caps.items())),
                issued=issued,expires=expires)


def chain_grant_body(policy,**inputs):
    """Return the exact unsigned synthetic grant body for explicit buyer review."""
    return _chain_terms(policy,**inputs)


def chain_signing_message(body,role):
    """Shared wire bytes; caller must explicitly authorize signing elsewhere."""
    if role not in ("GRANT","BUYER","AUDITOR") or type(body) is not dict:
        raise ValueError("Invalid fixture signing role")
    expected=AI_DOMAIN if role=="GRANT" else AI_DOMAIN+":RECEIPT"
    if body.get("domain")!=expected:
        raise ValueError("Wrong fixture signing domain")
    return AI_DOMAIN.encode("ascii")+b":"+role.encode("ascii")+b":"+canonical(body)


def chain_receipt_body(policy,*,terms,measured_inputs,acceptance,buyer_signature,
                       auditor_signature,approved_auditor,now,minute):
    """Recompute the signed cost review, then prepare an unsigned Chain receipt.

    The trusted caller retains the originally approved grant and measured
    inputs. Standalone Chain checks separate buyer/auditor receipt signatures;
    it does not independently establish semantic correctness of inference.
    """
    if type(terms) is not dict:
        raise ValueError("Expected frozen grant")
    expected=_chain_terms(policy,measured_inputs=measured_inputs,
        expected_preview_digest=terms["quote"],scope=terms["scope"],escrow=terms["escrow"],
        approved_auditor=approved_auditor,issued=terms["issued"],expires=terms["expires"])
    if terms!=expected:
        raise PermissionError("Original measured grant changed")
    integer(minute,terms["issued"],terms["expires"]-1)
    result=review(policy,measured_inputs=measured_inputs,expected_preview_digest=terms["quote"],
        acceptance=acceptance,buyer_signature=buyer_signature,auditor_signature=auditor_signature,
        approved_auditor=approved_auditor,now=now)
    payouts=result["provider_cost_micro"]
    if (result["reviewed_fees_micro"] or sum(payouts.values())!=result["total_reviewed_micro"]
            or any(amount>terms["caps"].get(key,0) for key,amount in payouts.items())):
        raise PermissionError("Reviewed payouts outside frozen grant")
    return dict(domain=AI_DOMAIN+":RECEIPT",terms=sha256(canonical(terms)).hexdigest(),
                quote=terms["quote"],acceptance=result["acceptance_digest"],
                review=result["review_digest"],payouts=payouts,minute=minute)
