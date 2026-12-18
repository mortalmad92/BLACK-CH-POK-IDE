# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: ECON-01 LIGHT-06 exact constant-participation interval simulation, no payout authority.
"""Proposed 20-year integer emission envelope; not an active monetary policy.

The baseline is the verified cumulative historical issuance, not circulating
supply. Burning does not restore mint capacity. Protocol minutes must come
from finalized consensus, never a client wall clock.
"""
from __future__ import annotations

MICRO = 1_000_000
CAP = 21_000_000 * MICRO
MINUTES_PER_YEAR = 365 * 24 * 60
YEARS = 20
TERM_MINUTES = YEARS * MINUTES_PER_YEAR
MAX_LIGHT_PER_NODE_MINUTE = 1_000  # 0.001 CHPOK; prevents early-network windfalls


def _integer(value: int, low: int, high: int) -> int:
    if type(value) is not int or not low <= value <= high:
        raise ValueError("Integer out of range.")
    return value


def pools(historical_minted: int) -> dict[str, int]:
    remaining = CAP - _integer(historical_minted, 0, CAP)
    compute = remaining * 70 // 100
    light = remaining * 20 // 100
    return {"compute": compute, "light": light, "reserve": remaining - compute - light}


def minute_budget(historical_minted: int, minute: int) -> dict[str, int]:
    """Zero-based finalized minute; no issuance outside the schedule.

    Cumulative floor differences avoid floating-point drift or rounding
    inflation across the full term. Reserve has no automatic mint rule.
    """
    _integer(minute, 0, TERM_MINUTES - 1)
    return {role: pool * (minute + 1) // TERM_MINUTES - pool * minute // TERM_MINUTES
            for role, pool in pools(historical_minted).items() if role != "reserve"}


def equal_light_reward(historical_minted: int, minute: int, verified_count: int) -> int:
    """Illustrative share for already independently verified unique nodes.

    Eligibility, Sybil resistance and proof settlement are NOT implemented.
    Any rounding remainder or unused minute budget stays unissued.
    """
    _integer(verified_count, 0, 1_000_000_000)
    budget = minute_budget(historical_minted, minute)["light"]
    return min(MAX_LIGHT_PER_NODE_MINUTE, budget // verified_count) if verified_count else 0


def simulate_interval(historical_minted: int, start: int, minutes: int,
                      verified_count: int) -> dict:
    """Exact integer simulation for a constant hypothetical qualified count.

    No identities, receipts or authorization are inferred. Uses floor
    differences and the two possible minute sizes; no per-minute loop.
    """
    _integer(start, 0, TERM_MINUTES)
    _integer(minutes, 0, TERM_MINUTES - start)
    _integer(verified_count, 0, 1_000_000_000)
    p = pools(historical_minted)
    end = start + minutes
    budgets = {role: p[role] * end // TERM_MINUTES
               - p[role] * start // TERM_MINUTES for role in ("compute", "light")}
    base = p["light"] // TERM_MINUTES
    larger_minutes = budgets["light"] - base * minutes

    def share(budget):
        return min(MAX_LIGHT_PER_NODE_MINUTE, budget // verified_count) if verified_count else 0

    per_node = share(base) * (minutes - larger_minutes) + share(base + 1) * larger_minutes
    allocated = per_node * verified_count
    return {"status": "PROPOSED_INTERVAL_SIMULATION_ONLY", "start_minute": start,
            "minutes": minutes, "assumed_verified_light_nodes": verified_count,
            "budgets_micro": budgets, "per_node_micro": per_node,
            "simulated_light_allocation_micro": allocated,
            "unissued_light_micro": budgets["light"] - allocated,
            "activation_authorized": False, "reward_eligible": False}


def forecast(historical_minted: int, verified_count: int) -> dict:
    """Annual mean estimates at a constant number of qualifying participants."""
    _integer(verified_count, 0, 1_000_000_000)
    p = pools(historical_minted)
    return {"status": "PROPOSED_ECONOMICS_ONLY", "historical_minted_micro": historical_minted,
            "max_supply_micro": CAP, "pools_micro": p, "years": YEARS,
            "minutes_per_year": MINUTES_PER_YEAR,
            "assumed_verified_light_nodes": verified_count,
            "mean_annual_light_budget_micro": p["light"] // YEARS,
            "max_light_per_node_minute_micro": MAX_LIGHT_PER_NODE_MINUTE,
            "approx_daily_per_light_node_micro": min(MAX_LIGHT_PER_NODE_MINUTE * 1440,
                p["light"] // (YEARS * 365 * verified_count)) if verified_count else 0,
            "activation_authorized": False}
