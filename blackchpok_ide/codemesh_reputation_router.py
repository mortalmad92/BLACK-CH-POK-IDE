# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-12 validate local benchmark mapping and skip empty reputation lookups.
"""Role-specific reputation filter for controlled testnet scheduling.

Live capacity/queue/transfer observations still require a trusted measurement
adapter. Benchmark quality is not production-code correctness. This filter
never adds a peer to the authorization set or permits private disclosure.
"""
from __future__ import annotations

from collections.abc import Mapping
from dataclasses import replace
from types import MappingProxyType

from .codemesh_execution import ExecutionPeer, MAX_PEERS
from .codemesh_protocol import ROLES, integer, commitment
from .codemesh_reputation import ReputationBook


class ReputationRouter:
    def __init__(self,book,*,benchmarks_by_role,min_samples=8,min_evaluators=2):
        if type(book) is not ReputationBook:
            raise ValueError("Expected local reputation book")
        integer(min_samples,1,30)
        integer(min_evaluators,1,16)
        if (not isinstance(benchmarks_by_role,Mapping) or not benchmarks_by_role
                or not set(benchmarks_by_role).issubset(ROLES)
                or any(b not in book.benchmarks for b in benchmarks_by_role.values())):
            raise ValueError("Unapproved role benchmark")
        self.book=book
        self.benchmarks=MappingProxyType(dict(benchmarks_by_role))
        self.min_samples=min_samples
        self.min_evaluators=min_evaluators
        identities={}
        for identity,p in book.providers.items():
            key=(p.key,p.role,p.environment)
            if key in identities:
                raise ValueError("Ambiguous enrolled model fingerprint")
            identities[key]=(identity,p)
        self.identities=MappingProxyType(identities)

    @property
    def digest(self):
        return commitment("reputation-routing-v1",[self.book.scope,self.book.registry_digest,
            sorted(self.benchmarks.items()),self.min_samples,self.min_evaluators])

    def operator(self,key,role,environment):
        entry=self.identities.get((key,role,environment))
        return None if entry is None else entry[1].operator

    def ranked(self,observations,role):
        """Ignore self-reported quality/reliability, require evidence history.

        The role benchmark must be representative of the intended workload.
        Benchmark latency is only a conservative scheduling estimate, not
        an actual completion-time guarantee. Cold-start peers must first
        complete separate authorized synthetic benchmark challenges.
        """
        if type(observations) not in (list,tuple) or len(observations)>MAX_PEERS:
            raise ValueError("Invalid observation batch")
        if role not in self.benchmarks:
            return ()
        candidates=[]
        seen=set()
        for p in observations:
            if type(p) is not ExecutionPeer or p.key in seen:
                raise ValueError("Invalid or duplicate observation")
            seen.add(p.key)
            entry=self.identities.get((p.key,role,p.environment))
            if (role not in p.roles or entry is None
                    or entry[1].operator!=p.operator_id):
                continue
            candidates.append((p,entry[0]))
        if not candidates:
            return ()
        scores=self.book.scores(tuple(identity for _,identity in candidates),
                               self.benchmarks[role])
        result=[]
        for peer,identity in candidates:
            s=scores[identity]
            if (s["quarantined"] or s["quality_samples"]<self.min_samples
                    or s["evaluator_operators"]<self.min_evaluators
                    or s["median_ms"] is None):
                continue
            result.append(replace(peer,roles=(role,),quality_bp=s["quality_bp"],
                reliability_bp=s["reliability_bp"],
                execution_ms=max(peer.execution_ms,s["median_ms"])))
        return tuple(result)
