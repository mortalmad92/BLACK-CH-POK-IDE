# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: CHAIN-02/03 validate bounded scalar event snapshot before opening-state verification and replay.
"""Deterministic v2 transfer-rule rehearsal, never connected to live consensus.

The opening candidate is authenticated by the existing three-party rotation.
Replay is in memory; no disk, network, wallet unlock, minting or governance
side effects are possible. A proposal containing unresolved accounts remains
review-only even if the transfer rules pass.
"""
from __future__ import annotations

from . import opening_state
from . import ledger_transition as transition
from . import swarm_mesh as mesh

DOMAIN = "BLACKCHPOK:V2:TRANSFER-REHEARSAL:v1"
MAX_TRANSFERS = 4096
_FIELDS = {"domain", "opening_sha256", "sequence", "previous_sha256",
           "sender", "recipient", "public_key", "amount_micro_chpok", "signature"}


def _hex(value, pattern):
    return isinstance(value, str) and pattern.fullmatch(value) is not None


def signing_message(event: dict) -> str:
    """Canonical, domain-separated message; signature is the sole excluded field."""
    if type(event) is not dict or set(event) != _FIELDS:
        raise ValueError("Invalid transfer fields.")
    return DOMAIN + ":" + transition._canonical({k: v for k, v in event.items() if k != "signature"})


def transfer_digest(event: dict) -> str:
    return transition._hash(event)


def replay(raw: bytes, receipt: dict, staged: dict, events: list[dict]) -> dict:
    """Reconstruct the exact candidate and validate a bounded ordered event stream.

    There is no chain selection, finality, public network acceptance or active
    ledger publication. Caller-supplied balances and checkpoints are not trusted.
    """
    if type(events) is not list or len(events) > MAX_TRANSFERS:
        raise ValueError("Invalid transfer batch.")
    # Snapshot only scalar protocol fields before costly opening verification.
    # This also prevents nested/mutable event values entering canonical hashing.
    frozen = []
    for event in events:
        if type(event) is not dict or set(event) != _FIELDS:
            raise ValueError("Invalid transfer shape.")
        event = dict(event)
        for field, value in event.items():
            if field in ("sequence", "amount_micro_chpok"):
                if type(value) is not int:
                    raise ValueError("Invalid integer transfer field.")
            elif type(value) is not str or len(value)>256:
                raise ValueError("Invalid text transfer field.")
        frozen.append(event)
    events = frozen
    candidate = opening_state.prepare(raw, receipt, staged)
    root = transition._hash(candidate)
    previous = root
    balances = dict(candidate["attributed_accounts_micro_chpok"])
    quarantined = dict(candidate["quarantined_accounts_micro_chpok"])
    forbidden = (set(candidate["retired_member_addresses"]) | set(quarantined)
                 | set(mesh.TEST_SIMULATION_ADDRESSES))
    total = candidate["minted_micro_chpok"] - candidate["burned_micro_chpok"]
    treasury = mesh.OWNER_TREASURY_ADDRESS
    for index, event in enumerate(events, 1):
        if type(event) is not dict or set(event) != _FIELDS:
            raise ValueError("Invalid transfer shape.")
        if (event["domain"] != DOMAIN or event["opening_sha256"] != root
                or type(event["sequence"]) is not int or event["sequence"] != index
                or event["previous_sha256"] != previous):
            raise PermissionError("Transfer chain, domain or sequence mismatch.")
        sender, recipient, public = event["sender"], event["recipient"], event["public_key"]
        if ((sender != treasury and not _hex(sender, transition.ADDRESS))
                or (recipient != treasury and not _hex(recipient, transition.ADDRESS))
                or not _hex(public, transition.HEX64) or not _hex(event["signature"], transition.HEX128)
                or sender == recipient or sender in forbidden or recipient in forbidden):
            raise PermissionError("Invalid or blocked transfer identity.")
        # Treasury authorization is separate and canonical. Old member keys,
        # simulated identities and unknown balances cannot authorize spending.
        if sender == treasury:
            if public != mesh.OWNER_PUBLIC_KEY_HEX:
                raise PermissionError("Canonical OWNER signature required.")
        elif public == mesh.OWNER_PUBLIC_KEY_HEX or mesh.address_from_pubkey(public) != sender:
            raise PermissionError("Sender key does not match account.")
        if not mesh.verify_ed25519_signature(public, signing_message(event), event["signature"]):
            raise PermissionError("Transfer signature invalid.")
        amount = opening_state._amount(event["amount_micro_chpok"])
        if not amount or amount > balances.get(sender, 0):
            raise PermissionError("Invalid amount or insufficient available balance.")
        balances[sender] -= amount
        if not balances[sender]:
            del balances[sender]
        balances[recipient] = opening_state._amount(balances.get(recipient, 0) + amount)
        if sum(balances.values()) + sum(quarantined.values()) != total:
            raise PermissionError("Transfer violates supply conservation.")
        previous = transfer_digest(event)
    state = {
        "opening_sha256": root,
        "last_transfer_sha256": previous,
        "sequence": len(events),
        "available_accounts_micro_chpok": balances,
        "quarantined_accounts_micro_chpok": quarantined,
        "minted_micro_chpok": candidate["minted_micro_chpok"],
        "burned_micro_chpok": candidate["burned_micro_chpok"],
        "activation_authorized": False,
    }
    return dict(state, state_sha256=transition._hash(state),
                consensus_transition_implemented=False)
