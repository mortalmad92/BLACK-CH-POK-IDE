# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-07 ECON-02 skip unaffordable valid offers without aborting other candidate ranking.
"""Review-only compute marketplace quote and selection policy.

No wallet access, reservations, dispatch, payments or network verification.
Peer records must eventually come from authenticated, independently measured
observations. A price quote is not authorization to spend.
"""
from __future__ import annotations

from dataclasses import dataclass

CAP_MICRO = 21_000_000_000_000
MAX_TOKENS = 1_048_576
EFFORT_LIMITS = {"low": 2, "medium": 4, "high": 8, "maximum": 16}


def _integer(value, low, high):
    if type(value) is not int or not low <= value <= high:
        raise ValueError("Invalid bounded integer.")
    return value


def _ceildiv(value, divisor):
    return (value + divisor - 1) // divisor


def quote_micro(input_tokens, output_tokens, input_rate_micro, output_rate_micro):
    """All-inclusive proposed charge, rates in micro-CHPOK per 1000 model tokens."""
    _integer(input_tokens, 0, MAX_TOKENS)
    _integer(output_tokens, 0, MAX_TOKENS)
    _integer(input_rate_micro, 0, CAP_MICRO)
    _integer(output_rate_micro, 0, CAP_MICRO)
    return _integer(_ceildiv(input_tokens * input_rate_micro +
                             output_tokens * output_rate_micro, 1000), 0, CAP_MICRO)


@dataclass(frozen=True)
class PeerObservation:
    peer_id: str
    model_compatible: bool
    context_tokens: int
    free_slots: int
    rtt_ms: int
    queue_ms: int
    transfer_ms: int
    prefill_tps: int
    decode_tps: int
    reliability_bp: int
    input_rate_micro: int
    output_rate_micro: int


def rank_candidates(peers, *, input_tokens, max_output_tokens, budget_micro,
                    effort="medium", min_reliability_bp=9000):
    """Rank one-job candidates by predicted completion time, then price.

    Effort limits bound parallel fan-out; they do not imply that an entire
    project may be charged this amount for every job. A separate atomic
    aggregate reservation is mandatory before future paid dispatch.
    """
    _integer(input_tokens, 0, MAX_TOKENS)
    _integer(max_output_tokens, 1, MAX_TOKENS)
    _integer(budget_micro, 0, CAP_MICRO)
    _integer(min_reliability_bp, 0, 10000)
    if not isinstance(effort, str) or effort not in EFFORT_LIMITS:
        raise ValueError("Unknown effort profile.")
    if not isinstance(peers, (list, tuple)) or len(peers) > 4096:
        raise ValueError("Invalid peer collection.")
    seen, ranked = set(), []
    for peer in peers:
        if (not isinstance(peer, PeerObservation) or not isinstance(peer.peer_id, str)
                or not 1 <= len(peer.peer_id) <= 128 or peer.peer_id in seen
                or type(peer.model_compatible) is not bool):
            raise ValueError("Invalid or duplicate peer observation.")
        seen.add(peer.peer_id)
        _integer(peer.context_tokens, 1, MAX_TOKENS)
        _integer(peer.free_slots, 0, 1024)
        for value in (peer.rtt_ms, peer.queue_ms, peer.transfer_ms):
            _integer(value, 0, 86_400_000)
        for value in (peer.prefill_tps, peer.decode_tps):
            _integer(value, 1, 1_000_000)
        _integer(peer.reliability_bp, 0, 10000)
        _integer(peer.input_rate_micro, 0, CAP_MICRO)
        _integer(peer.output_rate_micro, 0, CAP_MICRO)
        # A valid rate can still imply an unaffordable total; exclude that
        # candidate without rejecting unrelated affordable observations.
        price = _ceildiv(input_tokens * peer.input_rate_micro
                         + max_output_tokens * peer.output_rate_micro, 1000)
        if (not peer.model_compatible or not peer.free_slots
                or peer.context_tokens < input_tokens + max_output_tokens
                or peer.reliability_bp < min_reliability_bp or price > budget_micro):
            continue
        completion_ms = (peer.rtt_ms + peer.queue_ms + peer.transfer_ms
                         + _ceildiv(input_tokens * 1000, peer.prefill_tps)
                         + _ceildiv(max_output_tokens * 1000, peer.decode_tps))
        ranked.append({"peer_id": peer.peer_id, "estimated_completion_ms": completion_ms,
                       "max_charge_micro": price, "reliability_bp": peer.reliability_bp})
    ranked.sort(key=lambda row: (row["estimated_completion_ms"], row["max_charge_micro"],
                                 -row["reliability_bp"], row["peer_id"]))
    return {"candidates": ranked[:EFFORT_LIMITS[effort]],
            "parallel_limit": EFFORT_LIMITS[effort], "activation_authorized": False,
            "spend_authorized": False}


def preview_total(max_charges, *, available_micro, user_limit_micro):
    """Pure aggregate budget preview; not a persistent or atomic reservation."""
    _integer(available_micro, 0, CAP_MICRO)
    _integer(user_limit_micro, 0, CAP_MICRO)
    if not isinstance(max_charges, (list, tuple)) or len(max_charges) > 4096:
        raise ValueError("Invalid job quote collection.")
    total = sum(_integer(value, 0, CAP_MICRO) for value in max_charges)
    return {"max_charge_micro": total, "within_budget": total <= min(available_micro, user_limit_micro),
            "spend_authorized": False}
