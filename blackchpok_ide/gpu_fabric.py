"""Distributed GPU Fabric: deterministic, review-only contiguous layer placement.

No model download, GPU allocation, native RPC, execution, or payment.
Inputs must come from trusted manifest and resource measurement adapters.
Free memory is measured *after* existing allocations; headroom is additional
owner reserve. Device IDs are host-provisioned physical resource identities,
not peer-supplied proof of unique hardware.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass
import re

from .codemesh_protocol import commitment,digest_value,identifier,integer
from .compute_market import CAP_MICRO,MAX_TOKENS

MAX_LAYERS=512
MAX_DEVICES=16
MAX_BYTES=2**50
MAX_STAGE_MS=86_400_000


@dataclass(frozen=True)
class Layer:
    """Logical indivisible layer, including assigned non-layer model weights."""
    weights_bytes: int
    kv_bytes_per_token: int

    def __post_init__(self):
        integer(self.weights_bytes,1,MAX_BYTES)
        integer(self.kv_bytes_per_token,0,MAX_BYTES)

    def memory(self,context_tokens):
        return self.weights_bytes+self.kv_bytes_per_token*context_tokens


@dataclass(frozen=True)
class ModelManifest:
    repository: str
    revision: str
    weights_digest: str
    tokenizer_digest: str
    architecture: str
    backend: str
    layers: tuple[Layer,...]
    max_context: int

    def __post_init__(self):
        if (type(self.repository) is not str or len(self.repository)>192
                or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]*/[A-Za-z0-9][A-Za-z0-9_.-]*",self.repository)):
            raise ValueError("Expected explicit repository identifier")
        if type(self.revision) is not str or not re.fullmatch(r"[0-9a-f]{40}",self.revision):
            raise ValueError("Immutable source revision required")
        for value in (self.weights_digest,self.tokenizer_digest):
            digest_value(value)
        identifier(self.architecture)
        identifier(self.backend)
        if (type(self.layers) is not tuple or not 1<=len(self.layers)<=MAX_LAYERS
                or any(type(layer) is not Layer for layer in self.layers)):
            raise ValueError("Expected bounded logical layer manifest")
        integer(self.max_context,1,MAX_TOKENS)

    @property
    def digest(self):
        return commitment("gpu-fabric-model-v1",asdict(self))


@dataclass(frozen=True)
class Device:
    device_id: str
    provider_id: str
    model_digest: str
    backend: str
    free_bytes: int
    owner_headroom_bytes: int
    stage_overhead_bytes: int
    max_context: int
    local: bool
    admitted: bool
    max_compute_ms: int
    rate_micro_per_second: int

    def __post_init__(self):
        for value in (self.device_id,self.provider_id,self.backend):
            identifier(value)
        digest_value(self.model_digest)
        for value in (self.free_bytes,self.owner_headroom_bytes,self.stage_overhead_bytes):
            integer(value,0,MAX_BYTES)
        integer(self.max_context,1,MAX_TOKENS)
        if type(self.local) is not bool or type(self.admitted) is not bool:
            raise ValueError("Explicit device admission and ownership required")
        integer(self.max_compute_ms,1,MAX_STAGE_MS)
        integer(self.rate_micro_per_second,0,CAP_MICRO)
        if self.local and self.rate_micro_per_second:
            raise ValueError("Local stage cannot charge its owner")

    @property
    def usable_bytes(self):
        return max(0,self.free_bytes-self.owner_headroom_bytes-self.stage_overhead_bytes)

    @property
    def max_charge(self):
        return (self.max_compute_ms*self.rate_micro_per_second+999)//1000


@dataclass(frozen=True)
class Stage:
    device_id: str
    provider_id: str
    start: int
    end: int
    required_bytes: int
    local: bool
    max_compute_ms: int
    rate_micro_per_second: int
    max_charge_micro: int


def plan_layers(model,devices,*,context_tokens,allow_local=False):
    """Place contiguous logical layers in explicit topology order.

    Greedily fills each eligible device up to its measured free memory minus
    owner reserve and scratch. For this fixed device order and indivisible
    positive-size layers the maximal-prefix strategy cannot reduce fit.
    It does not optimize latency, permutations, replicas or tensor splits.
    Returns no partial executable plan on insufficient capacity.
    """
    if type(model) is not ModelManifest or type(allow_local) is not bool:
        raise ValueError("Expected immutable model and explicit local policy")
    integer(context_tokens,1,model.max_context)
    if (type(devices) is not tuple or not 1<=len(devices)<=MAX_DEVICES
            or any(type(device) is not Device for device in devices)
            or len({device.device_id for device in devices})!=len(devices)):
        raise ValueError("Expected unique physical device roster")
    sizes=tuple(layer.memory(context_tokens) for layer in model.layers)
    stages=[]
    cursor=0
    for device in devices:
        if (not device.admitted or device.model_digest!=model.digest
                or device.backend!=model.backend or device.max_context<context_tokens
                or device.local and not allow_local):
            continue
        start=cursor
        used=0
        while cursor<len(sizes) and used+sizes[cursor]<=device.usable_bytes:
            used+=sizes[cursor]
            cursor+=1
        if cursor==start:
            continue
        stages.append(Stage(device.device_id,device.provider_id,start,cursor,
                    used+device.stage_overhead_bytes,device.local,
                    device.max_compute_ms,device.rate_micro_per_second,device.max_charge))
        if cursor==len(sizes):
            break
    complete=cursor==len(sizes)
    total=sum(stage.max_charge_micro for stage in stages) if complete else 0
    if total>CAP_MICRO:
        complete=False
    report={"status":"FIT_PREVIEW" if complete else "NO_FEASIBLE_PLAN",
            "model_digest":model.digest,"context_tokens":context_tokens,
            "layer_count":len(sizes),"stages":[asdict(stage) for stage in stages] if complete else [],
            "max_charge_micro":total if complete else 0,
            "unplaced_layers":len(sizes)-cursor,
            "reason":None if complete else ("price_overflow" if total>CAP_MICRO else "capacity"),
            "execution_authorized":False,"spend_authorized":False,
            "activation_authorized":False}
    return dict(report,plan_digest=commitment("gpu-fabric-plan-v1",report))
