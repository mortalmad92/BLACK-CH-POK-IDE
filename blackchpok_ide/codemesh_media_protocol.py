# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-07/19 bound routing trust scope and create request from measured observation without extending expiry.
"""Versioned multimodal task and capability contracts for CodeMesh review.

Separate from v1 text patches: no changes to existing manifest identities,
roles or wallet rules. Routing is planning only. Local trusted enrollment
must establish actual capabilities, measurements and operator identity.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass
from functools import cached_property

from .codemesh_protocol import commitment, digest_value, identifier, integer
from .compute_market import CAP_MICRO

MODALITIES=frozenset(("vision","ocr","image_generate","image_edit","visual_qa"))
IMAGE_OUTPUT=frozenset(("image_generate","image_edit"))
MAX_BYTES=8*1024*1024
MAX_PIXELS=4*1024*1024
MAX_IMAGES=4
MAX_SIDE=4096


@dataclass(frozen=True)
class MediaRef:
    digest: str
    size: int
    width: int
    height: int
    mime: str="image/png"

    def __post_init__(self):
        digest_value(self.digest)
        integer(self.size,1,MAX_BYTES)
        integer(self.width,1,MAX_SIDE)
        integer(self.height,1,MAX_SIDE)
        if self.width*self.height>MAX_PIXELS or self.mime!="image/png":
            raise ValueError("Unsupported bounded media profile")


@dataclass(frozen=True)
class MediaTask:
    manifest: str
    piece: str
    modality: str
    prompt_digest: str
    rubric_digest: str
    references: tuple[MediaRef,...]
    deadline: int
    cap_micro: int
    output_width: int=0
    output_height: int=0
    output_count: int=0
    max_output_bytes: int=262144
    steps: int=0
    subjective_approval: bool=True

    def __post_init__(self):
        for v in (self.manifest,self.prompt_digest,self.rubric_digest):
            digest_value(v)
        identifier(self.piece)
        if type(self.modality) is not str or self.modality not in MODALITIES:
            raise ValueError("Unsupported modality")
        if (type(self.references) is not tuple or len(self.references)>MAX_IMAGES
                or any(type(r) is not MediaRef for r in self.references)
                or len({r.digest for r in self.references})!=len(self.references)
                or sum(r.size for r in self.references)>MAX_BYTES
                or sum(r.width*r.height for r in self.references)>MAX_PIXELS):
            raise ValueError("Invalid media input scope")
        if self.modality!="image_generate" and not self.references:
            raise ValueError("Image input required")
        integer(self.deadline,1,2**63-1)
        integer(self.cap_micro,0,CAP_MICRO)
        integer(self.max_output_bytes,1,MAX_BYTES)
        if type(self.subjective_approval) is not bool:
            raise ValueError("Explicit acceptance policy required")
        if self.modality in IMAGE_OUTPUT:
            integer(self.output_width,1,MAX_SIDE)
            integer(self.output_height,1,MAX_SIDE)
            integer(self.output_count,1,MAX_IMAGES)
            integer(self.steps,1,100)
            if self.output_width*self.output_height*self.output_count>MAX_PIXELS:
                raise ValueError("Output pixel budget exceeded")
        else:
            for v in (self.output_width,self.output_height,self.output_count,self.steps):
                integer(v,0,0)
            integer(self.max_output_bytes,1,262144)

    @cached_property
    def digest(self):
        return commitment("media-task-v1",asdict(self))


@dataclass(frozen=True)
class MediaCapability:
    peer: str
    operator: str
    model: str
    adapter: str
    environment: str
    modality: str
    input_images: int
    input_pixels: int
    output_pixels: int
    output_images: int
    input_bytes: int
    output_bytes: int
    max_steps: int

    def __post_init__(self):
        for v in (self.peer,self.model,self.adapter,self.environment):
            digest_value(v)
        identifier(self.operator)
        if type(self.modality) is not str or self.modality not in MODALITIES:
            raise ValueError("Unsupported capability")
        for v in (self.input_images,self.output_images):
            integer(v,0,MAX_IMAGES)
        for v in (self.input_pixels,self.output_pixels):
            integer(v,0,MAX_PIXELS)
        for v in (self.input_bytes,self.output_bytes):
            integer(v,0,MAX_BYTES)
        integer(self.max_steps,0,100)

    @cached_property
    def digest(self):
        return commitment("media-capability-v1",asdict(self))

    def supports(self,task):
        if type(task) is not MediaTask or self.modality!=task.modality:
            return False
        return (len(task.references)<=self.input_images
                and sum(r.width*r.height for r in task.references)<=self.input_pixels
                and sum(r.size for r in task.references)<=self.input_bytes
                and task.max_output_bytes<=self.output_bytes
                and task.output_count<=self.output_images
                and task.output_count*task.output_width*task.output_height<=self.output_pixels
                and task.steps<=self.max_steps)


@dataclass(frozen=True)
class MediaObservation:
    capability: MediaCapability
    benchmark: str
    quality_bp: int
    reliability_bp: int
    latency_ms: int
    quote_micro: int
    expires: int
    spare_slots: int

    def __post_init__(self):
        if type(self.capability) is not MediaCapability:
            raise ValueError("Expected enrolled capability")
        digest_value(self.benchmark)
        for v in (self.quality_bp,self.reliability_bp):
            integer(v,0,10000)
        integer(self.latency_ms,1,86400000)
        integer(self.quote_micro,0,CAP_MICRO)
        integer(self.expires,1,2**63-1)
        integer(self.spare_slots,0,16)


def select_media_peer(task, observations, *, approved_capabilities,
                      benchmark, now, remaining_micro, excluded_operators=()):
    """Local trusted measured observations only, not untrusted DHT claims.

    Returns a plan, never a disclosure or dispatch authorization. No local
    fallback, no silent reduction of dimensions, count or generation steps.
    """
    if type(task) is not MediaTask or type(observations) not in (tuple,list) or len(observations)>4096:
        raise ValueError("Invalid media routing inputs")
    integer(now,0,2**63-1)
    integer(remaining_micro,0,CAP_MICRO)
    digest_value(benchmark)
    if now>=task.deadline:
        return None
    if (type(approved_capabilities) not in (tuple,list,set,frozenset)
            or type(excluded_operators) not in (tuple,list,set,frozenset)
            or len(approved_capabilities)>4096 or len(excluded_operators)>4096):
        raise ValueError("Invalid bounded media trust scope")
    approved=frozenset(digest_value(v) for v in approved_capabilities)
    excluded=frozenset(identifier(v) for v in excluded_operators)
    candidates=[]
    seen=set()
    for obs in observations:
        if type(obs) is not MediaObservation or obs.capability.digest in seen:
            raise ValueError("Invalid or duplicate capability observation")
        cap=obs.capability
        seen.add(cap.digest)
        if (cap.digest not in approved or cap.operator in excluded
                or obs.benchmark!=benchmark or now>=obs.expires
                or not obs.spare_slots or obs.quality_bp<8000
                or obs.reliability_bp<9000 or obs.quote_micro>min(task.cap_micro,remaining_micro)
                or not cap.supports(task)):
            continue
        cost=(obs.latency_ms*100_000_000)//(obs.quality_bp*obs.reliability_bp)
        candidates.append((cost,obs.quote_micro,cap.digest,obs))
    return min(candidates,key=lambda v:v[:3])[-1] if candidates else None


@dataclass(frozen=True)
class MediaRequest:
    task: MediaTask
    attempt: str
    capability: MediaCapability
    quote_micro: int
    expires: int

    def __post_init__(self):
        if (type(self.task) is not MediaTask or type(self.capability) is not MediaCapability
                or not self.capability.supports(self.task)):
            raise ValueError("Incompatible media request")
        identifier(self.attempt)
        integer(self.quote_micro,0,self.task.cap_micro)
        integer(self.expires,1,self.task.deadline)

    @classmethod
    def from_observation(cls,task,attempt,observation,*,now,remaining_micro):
        """Build a review request from an already locally selected observation."""
        if type(task) is not MediaTask or type(observation) is not MediaObservation:
            raise ValueError("Invalid selected observation")
        integer(now,0,2**63-1)
        integer(remaining_micro,0,CAP_MICRO)
        expiry=min(task.deadline,observation.expires)
        if now>=expiry or not observation.spare_slots or observation.quality_bp<8000 or observation.reliability_bp<9000 or observation.quote_micro>remaining_micro:
            raise ValueError("Selected observation no longer usable")
        return cls(task,attempt,observation.capability,observation.quote_micro,expiry)

    @cached_property
    def digest(self):
        return commitment("media-request-v1",asdict(self))

# Bounded local video candidate profile. Deliberately not admitted by the
# image-only v1 wire/service; old commitments and limits remain unchanged.
MAX_VIDEO_FRAMES = 32
MAX_VIDEO_SIDE = 512
MAX_VIDEO_PIXELS = 8 * 1024 * 1024
MAX_VIDEO_BYTES = 8 * 1024 * 1024


@dataclass(frozen=True)
class VideoTask:
    """Local preview generation contract; no network or spending authority."""
    modality: str
    model: str
    adapter: str
    prompt_digest: str
    width: int
    height: int
    frames: int
    fps: int
    steps: int
    max_output_bytes: int
    reference: MediaRef | None = None

    def __post_init__(self):
        if self.modality not in ("text_to_video", "image_to_video"):
            raise ValueError("Unsupported local video profile")
        for value in (self.model, self.adapter, self.prompt_digest):
            digest_value(value)
        integer(self.width, 1, MAX_VIDEO_SIDE)
        integer(self.height, 1, MAX_VIDEO_SIDE)
        integer(self.frames, 2, MAX_VIDEO_FRAMES)
        integer(self.fps, 1, 60)
        integer(self.steps, 1, 100)
        integer(self.max_output_bytes, 1, MAX_VIDEO_BYTES)
        if self.width * self.height * self.frames > MAX_VIDEO_PIXELS:
            raise ValueError("Video decoded pixel budget exceeded")
        if self.modality == "image_to_video":
            if type(self.reference) is not MediaRef:
                raise ValueError("Exact PNG reference required")
        elif self.reference is not None:
            raise ValueError("Unexpected video reference")

    @cached_property
    def digest(self):
        return commitment("local-video-task-v1", asdict(self))

