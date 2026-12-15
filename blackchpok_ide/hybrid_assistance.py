"""Pure per-chat exclusive A or B assistance resource and budget preview.

The host supplies an independently provisioned device roster, local owner
identity, task bounds and model manifests. No dispatch, signed quote
verification, persistent reservation or wallet authorization. One physical
device may run at most one planned remote role in this conservative preview.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass

from .codemesh_protocol import commitment,digest_value,identifier,integer
from .compute_market import CAP_MICRO,MAX_TOKENS,EFFORT_LIMITS,quote_micro
from .gpu_fabric import Device,ModelManifest,MAX_DEVICES,MAX_BYTES,plan_layers


@dataclass(frozen=True)
class ChatPolicy:
    chat_id: str
    workspace_digest: str
    owner_id: str
    independent: bool = False
    distributed: bool = False
    local_gpu_opt_in: bool = False
    effort: str = "medium"
    budget_micro: int = 0

    def __post_init__(self):
        identifier(self.chat_id)
        digest_value(self.workspace_digest)
        identifier(self.owner_id)
        if any(type(v) is not bool for v in
               (self.independent,self.distributed,self.local_gpu_opt_in)):
            raise ValueError("Explicit assistant switches required")
        if self.independent and self.distributed:
            raise ValueError("Select exactly one network assistance mode")
        if self.local_gpu_opt_in and not self.distributed:
            raise ValueError("Local GPU opt-in requires distributed assistance")
        if type(self.effort) is not str or self.effort not in EFFORT_LIMITS:
            raise ValueError("Invalid effort profile")
        integer(self.budget_micro,0,CAP_MICRO)


@dataclass(frozen=True)
class IndependentTask:
    task_id: str
    contract_digest: str
    device_id: str
    model_digest: str
    required_bytes: int
    input_tokens: int
    max_output_tokens: int
    input_rate_micro: int
    output_rate_micro: int

    def __post_init__(self):
        identifier(self.task_id)
        identifier(self.device_id)
        digest_value(self.contract_digest)
        digest_value(self.model_digest)
        integer(self.required_bytes,1,MAX_BYTES)
        integer(self.input_tokens,0,MAX_TOKENS)
        integer(self.max_output_tokens,1,MAX_TOKENS)
        integer(self.input_rate_micro,0,CAP_MICRO)
        integer(self.output_rate_micro,0,CAP_MICRO)

    @property
    def max_charge_micro(self):
        return quote_micro(self.input_tokens,self.max_output_tokens,
                          self.input_rate_micro,self.output_rate_micro)


def preview(policy,*,devices=(),tasks=(),fabric_model=None,fabric_device_ids=(),
            fabric_context=0,available_micro=0,approved_fees_micro=0):
    """Preview one wave of independent agents OR one distributed model.

    All planned roles and fees share one explicit user budget and balance
    snapshot. No partial paid dispatch on a failed fit or budget check.
    """
    if type(policy) is not ChatPolicy:
        raise ValueError("Expected immutable chat policy")
    integer(available_micro,0,CAP_MICRO)
    integer(approved_fees_micro,0,CAP_MICRO)
    if (type(devices) is not tuple or len(devices)>MAX_DEVICES
            or any(type(d) is not Device for d in devices)
            or len({d.device_id for d in devices})!=len(devices)):
        raise ValueError("Expected unique device roster")
    roster={d.device_id:d for d in devices}
    if any(d.local!=(d.provider_id==policy.owner_id) for d in devices):
        raise PermissionError("Inconsistent owner/device identity")
    if (type(tasks) is not tuple or len(tasks)>EFFORT_LIMITS[policy.effort]
            or any(type(t) is not IndependentTask for t in tasks)
            or len({t.task_id for t in tasks})!=len(tasks)
            or len({t.device_id for t in tasks})!=len(tasks)):
        raise ValueError("Invalid independent task assignments")
    if tasks and not policy.independent:
        raise PermissionError("Independent assistance disabled")
    if (type(fabric_device_ids) is not tuple or len(fabric_device_ids)>MAX_DEVICES
            or any(type(value) is not str or value not in roster for value in fabric_device_ids)
            or len(set(fabric_device_ids))!=len(fabric_device_ids)):
        raise ValueError("Invalid distributed device order")
    if policy.distributed:
        if type(fabric_model) is not ModelManifest or not fabric_device_ids:
            raise ValueError("Explicit distributed model and device order required")
        integer(fabric_context,1,fabric_model.max_context)
    elif fabric_model is not None or fabric_device_ids or type(fabric_context) is not int or fabric_context!=0:
        raise PermissionError("Distributed assistance disabled")
    assigned=[]
    blocked=None
    for task in tasks:
        device=roster.get(task.device_id)
        if (device is None or device.local or not device.admitted
                or task.model_digest!=device.model_digest
                or task.input_tokens+task.max_output_tokens>device.max_context
                or task.required_bytes>max(0,device.free_bytes-device.owner_headroom_bytes)):
            blocked="independent_capacity_or_admission"
            break
        try:
            charge=task.max_charge_micro
        except ValueError:
            blocked="independent_price_overflow"
            break
        assigned.append({"task":asdict(task),"provider_id":device.provider_id,
                         "max_charge_micro":charge})
    fabric=None
    used={task.device_id for task in tasks}
    if blocked is None and policy.distributed:
        eligible=tuple(roster[d] for d in fabric_device_ids if d not in used)
        if not eligible:
            blocked="distributed_capacity"
        else:
            fabric=plan_layers(fabric_model,eligible,context_tokens=fabric_context,
                               allow_local=policy.local_gpu_opt_in)
            if fabric["status"]!="FIT_PREVIEW":
                blocked="distributed_"+fabric["reason"]
    independent_cap=sum(row["max_charge_micro"] for row in assigned)
    fabric_cap=fabric["max_charge_micro"] if fabric is not None else 0
    remote=bool(assigned or (fabric and any(not stage["local"] for stage in fabric["stages"])))
    if approved_fees_micro and not remote:
        blocked=blocked or "fees_without_remote_service"
    total=independent_cap+fabric_cap+approved_fees_micro
    if blocked is None and total>min(available_micro,policy.budget_micro):
        blocked="aggregate_budget"
    status=("BLOCKED" if blocked else "ASSISTANCE_PREVIEW" if remote or fabric
            else "LOCAL_ONLY")
    report={"status":status,"reason":blocked,"chat_id":policy.chat_id,
            "policy_digest":commitment("hybrid-chat-policy-v1",asdict(policy)),
            "resource_snapshot_digest":commitment("hybrid-device-roster-v1",
                                                   [asdict(d) for d in devices]),
            "independent_tasks":assigned if not blocked else [],
            "distributed_plan":fabric if not blocked else None,
            "independent_cap_micro":independent_cap if not blocked else 0,
            "distributed_cap_micro":fabric_cap if not blocked else 0,
            "fees_cap_micro":approved_fees_micro if not blocked else 0,
            "aggregate_cap_micro":total if not blocked else 0,
            "available_micro":available_micro,"user_limit_micro":policy.budget_micro,
            "execution_authorized":False,"spend_authorized":False,
            "activation_authorized":False}
    return dict(report,preview_digest=commitment("hybrid-assistance-preview-v1",report))
