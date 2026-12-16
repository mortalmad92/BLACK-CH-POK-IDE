# CHPOK-STABLE-REVIEW: 2026-12-16 | static-reviewed; runtime-tests=pending
# Scope: challenge-bound signed resource observations and independent premium assessors.
"""Review-only measured device admission.

Approved measurement keys and fresh challenges must come from a trusted host,
not the remote peer. Signatures authenticate claims, not actual GPU capacity
or unique physical identity. This is not a live resource reservation.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass, replace

from .codemesh_protocol import canonical, commitment, digest_value, identifier, integer
from .codemesh_payment_contract import valid_signature
from .gpu_fabric import Device, MAX_DEVICES
from .hybrid_assistance import ChatPolicy, preview

MAX_AGE_SECONDS = 15
MAX_PREMIUM_BP = 30000  # review ceiling, not an active rate or mint policy


@dataclass(frozen=True)
class PremiumQualification:
    """Independent assessment for one exact model/backend and measured workload.

    Hardware branding is descriptive only. A host-provisioned evaluator
    attests to the benchmark and quality; the buyer must still approve the
    resulting price and an independent result reviewer must accept delivery.
    """
    device_id: str
    provider_id: str
    model_digest: str
    backend: str
    benchmark_digest: str
    challenge: str
    workload: str
    base_rate_micro: int
    premium_bp: int
    quality_bp: int
    reliability_bp: int
    expires_at: int

    def __post_init__(self):
        from .compute_market import CAP_MICRO
        for value in (self.device_id, self.provider_id, self.backend):
            identifier(value)
        for value in (self.model_digest, self.benchmark_digest, self.challenge):
            digest_value(value)
        if self.workload not in ("text", "code", "vision", "image_generate", "image_edit", "visual_qa", "ocr"):
            raise ValueError("Unsupported measured workload")
        integer(self.base_rate_micro, 1, CAP_MICRO)
        integer(self.premium_bp, 10000, MAX_PREMIUM_BP)
        integer(self.quality_bp, 0, 10000)
        integer(self.reliability_bp, 0, 10000)
        integer(self.expires_at, 1, 2**63-1)

    @property
    def qualified_rate(self):
        from .compute_market import CAP_MICRO
        return integer((self.base_rate_micro * self.premium_bp + 9999) // 10000, 1, CAP_MICRO)

    def message(self):
        return b"blackchpok/premium-qualification/v1\x00" + canonical(asdict(self))


def review_premium_offer(qualification, *, device, assessor_key, signature,
                         expected_challenge, expected_benchmark, workload,
                         now, approved_rate_cap):
    """Verify a proposed higher rate; never approve payment or new issuance.

    The assessor key and challenge are supplied by trusted enrollment, not
    advertised by the provider. The device must also have passed the existing
    measured-preview admission before any future dispatch.
    """
    from .compute_market import CAP_MICRO
    if type(qualification) is not PremiumQualification or type(device) is not Device:
        raise ValueError("Expected immutable qualification and device")
    digest_value(assessor_key)
    digest_value(expected_challenge)
    digest_value(expected_benchmark)
    integer(now, 1, 2**63-1)
    integer(approved_rate_cap, 0, CAP_MICRO)
    q = qualification
    if (device.local or not device.admitted or assessor_key == device.provider_id
            or q.device_id != device.device_id or q.provider_id != device.provider_id
            or q.model_digest != device.model_digest or q.backend != device.backend
            or q.challenge != expected_challenge or q.benchmark_digest != expected_benchmark
            or q.workload != workload or not now < q.expires_at
            or q.quality_bp < 8000 or q.reliability_bp < 9000
            or q.qualified_rate > approved_rate_cap
            or device.rate_micro_per_second != q.qualified_rate
            or not valid_signature(assessor_key, q.message(), signature)):
        raise PermissionError("Premium rate not independently qualified")
    return {"status": "PREMIUM_RATE_REVIEW_ONLY", "workload": q.workload,
            "rate_micro_per_second": q.qualified_rate,
            "qualification_digest": commitment("premium-qualification-v1", asdict(q)),
            "execution_authorized": False, "spend_authorized": False,
            "settlement_authorized": False, "activation_authorized": False}


@dataclass(frozen=True)
class Observation:
    device: Device
    challenge: str
    observed_at: int
    owner_busy: bool

    def __post_init__(self):
        if type(self.device) is not Device or type(self.owner_busy) is not bool:
            raise ValueError("Explicit resource and owner activity required")
        digest_value(self.challenge)
        integer(self.observed_at, 1, 2**63 - 1)

    def message(self):
        return b"blackchpok/gpu-measurement/v1\x00" + canonical(asdict(self))


def measured_preview(policy, *, observations, approved_keys, expected_challenge,
                     now, premium_offers=(), approved_assessors=None,
                     approved_premium_caps=None, expected_benchmark=None,
                     workload=None, **preview_inputs):
    """Validate a complete supplied measurement roster before planning.

    Busy owner devices are not offered to either assistance mode. No fallback
    to unsigned measurements or lower owner reserve. The trusted host must
    issue a fresh unpredictable challenge per planning request.
    """
    if type(policy) is not ChatPolicy or "devices" in preview_inputs:
        raise ValueError("Measured preview requires explicit policy and roster")
    digest_value(expected_challenge)
    integer(now, 1, 2**63 - 1)
    if (type(approved_keys) is not dict or len(approved_keys) > MAX_DEVICES
            or type(observations) is not tuple or len(observations) > MAX_DEVICES):
        raise ValueError("Invalid bounded measurement roster")
    keys = dict(approved_keys)
    for device_id, key in keys.items():
        identifier(device_id)
        digest_value(key)
    devices = []
    evidence = []
    seen = set()
    for row in observations:
        if type(row) is not tuple or len(row) != 2 or type(row[0]) is not Observation:
            raise ValueError("Invalid signed observation")
        obs, signature = row
        device = obs.device
        key = keys.get(device.device_id)
        if (device.device_id in seen or key is None
                or obs.challenge != expected_challenge
                or not 0 <= now - obs.observed_at <= MAX_AGE_SECONDS
                or not valid_signature(key, obs.message(), signature)):
            raise PermissionError("Untrusted, duplicate or stale GPU measurement")
        seen.add(device.device_id)
        devices.append(replace(device, admitted=False) if obs.owner_busy else device)
        evidence.append({"observation": asdict(obs), "key": key, "signature": signature})
    premium_reviews = []
    premium_evidence = []
    if type(premium_offers) is not tuple or len(premium_offers) > MAX_DEVICES:
        raise ValueError("Expected bounded premium offer roster")
    if premium_offers:
        if not policy.distributed:
            raise PermissionError("Per-second premium offers require distributed assistance")
        if type(approved_assessors) is not dict or type(approved_premium_caps) is not dict:
            raise ValueError("Trusted assessor and buyer price cap required")
        digest_value(expected_benchmark)
        roster = {device.device_id: device for device in devices}
        # Measurement credentials can be controlled by participating providers.
        # A distinct wallet address alone does not make an assessor independent.
        conflicting_keys = {policy.owner_id, *keys.values(),
                            *(peer.provider_id for peer in devices)}
        reviewed = set()
        for row in premium_offers:
            if type(row) is not tuple or len(row) != 2 or type(row[0]) is not PremiumQualification:
                raise ValueError("Invalid premium qualification envelope")
            q, signature = row
            device = roster.get(q.device_id)
            if (device is None or q.device_id in reviewed
                    or q.device_id not in approved_assessors or q.device_id not in approved_premium_caps):
                raise PermissionError("Premium device not independently enrolled")
            key = approved_assessors[q.device_id]
            digest_value(key)
            if key in conflicting_keys:
                raise PermissionError("Premium assessor must be independent of buyer, providers and measurement signers")
            premium_reviews.append(review_premium_offer(q, device=device, assessor_key=key,
                signature=signature, expected_challenge=expected_challenge,
                expected_benchmark=expected_benchmark, workload=workload,
                now=now, approved_rate_cap=approved_premium_caps[q.device_id]))
            premium_evidence.append({"qualification": asdict(q), "assessor": key,
                                     "signature": signature, "approved_cap": approved_premium_caps[q.device_id]})
            reviewed.add(q.device_id)
    result = preview(policy, devices=tuple(devices), **preview_inputs)
    measurement_digest = commitment("gpu-measurement-roster-v1", evidence)
    # Bind the payable preview to the exact measured quote, including assessor
    # evidence and the buyer-approved cap. A raw roster preview cannot stand in.
    binding = commitment("gpu-measured-quote-v1", {
        "measurement_digest": measurement_digest, "challenge": expected_challenge,
        "reviewed_at": now, "premium_evidence": premium_evidence})
    result = dict(result, measurement_binding=binding)
    del result["preview_digest"]
    result["preview_digest"] = commitment("hybrid-assistance-preview-v1", result)
    report = {"preview": result, "measurement_digest": measurement_digest,
        "challenge": expected_challenge,
        "reviewed_at": now, "execution_authorized": False,
        "reservation_authorized": False, "spend_authorized": False}
    if premium_reviews:
        report["premium_rate_reviews"] = premium_reviews
    return dict(report, review_digest=commitment("gpu-measured-preview-v1", report))
