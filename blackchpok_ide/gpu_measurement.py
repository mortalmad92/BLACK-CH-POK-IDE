# CHPOK-STABLE-REVIEW: 2026-12-15 | static-reviewed; runtime-tests=pending
# Scope: challenge-bound fresh signed resource observations for hybrid preview.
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
                     now, **preview_inputs):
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
    result = preview(policy, devices=tuple(devices), **preview_inputs)
    # Wrap rather than alter the exact preview consumed by the payment reviewer.
    report = {"preview": result, "measurement_digest": commitment(
        "gpu-measurement-roster-v1", evidence), "challenge": expected_challenge,
        "reviewed_at": now, "execution_authorized": False,
        "reservation_authorized": False, "spend_authorized": False}
    return dict(report, review_digest=commitment("gpu-measured-preview-v1", report))
