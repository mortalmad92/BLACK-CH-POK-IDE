# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-04/15/19 deterministic downstream impact analysis for mixed code and media repairs.
"""Mixed code/media task graph, separate versioned testnet contract.

This is a control plane only. Nodes reference frozen specifications and
opaque artifact commitments; no arbitrary commands or automatic disclosure.
Existing CodeMesh v1 manifests and settlement rules remain unchanged.
"""
from __future__ import annotations

from dataclasses import dataclass, asdict
from functools import cached_property
from .codemesh_protocol import commitment, identifier, identifiers, digest_value, integer, topological_order
from .codemesh_media_protocol import MODALITIES
from .compute_market import CAP_MICRO

KINDS = MODALITIES | frozenset(("code","assemble","preview","final_verify"))
MAX_NODES = 128


@dataclass(frozen=True)
class MixedNode:
    piece_id: str
    kind: str
    spec_digest: str
    dependencies: tuple[str,...]
    cap_micro: int

    def __post_init__(self):
        identifier(self.piece_id)
        if type(self.kind) is not str or self.kind not in KINDS:
            raise ValueError("Unsupported mixed task kind")
        digest_value(self.spec_digest)
        identifiers(self.dependencies,32,allow_empty=True)
        integer(self.cap_micro,0,CAP_MICRO)


@dataclass(frozen=True)
class MixedPlan:
    job_id: str
    base_digest: str
    policy_digest: str
    nodes: tuple[MixedNode,...]
    cap_micro: int
    deadline: int
    parallel_limit: int=4
    attempts: int=3

    def __post_init__(self):
        identifier(self.job_id)
        digest_value(self.base_digest)
        digest_value(self.policy_digest)
        integer(self.cap_micro,0,CAP_MICRO)
        integer(self.deadline,1,2**63-1)
        integer(self.parallel_limit,1,16)
        integer(self.attempts,1,8)
        if (type(self.nodes) is not tuple or not 2<=len(self.nodes)<=MAX_NODES
                or any(type(n) is not MixedNode for n in self.nodes)
                or sum(n.cap_micro for n in self.nodes)>self.cap_micro):
            raise ValueError("Invalid bounded mixed plan")
        order=topological_order(self.nodes)
        nodes={n.piece_id:n for n in self.nodes}
        finals=[n for n in self.nodes if n.kind=="final_verify"]
        if len(finals)!=1 or order[-1]!=finals[0].piece_id:
            raise ValueError("One terminal final verification required")
        ancestors=set()
        stack=list(finals[0].dependencies)
        while stack:
            key=stack.pop()
            if key not in ancestors:
                ancestors.add(key)
                stack.extend(nodes[key].dependencies)
        if ancestors!=set(nodes)-{finals[0].piece_id}:
            raise ValueError("Final verification must cover all tasks")
        for n in self.nodes:
            kinds={nodes[k].kind for k in n.dependencies}
            if n.kind=="preview" and "assemble" not in kinds:
                raise ValueError("Preview requires staged assembly")
            if n.kind=="visual_qa" and not kinds.intersection(("preview","image_generate","image_edit")):
                raise ValueError("Visual QA needs a concrete visual artifact")
            if n.kind=="assemble" and not n.dependencies:
                raise ValueError("Assembly needs accepted inputs")
        # A mixed project must not bypass visual QA on generated assets or UI.
        # Require downstream visual QA for every generated asset and preview.
        for n in self.nodes:
            if n.kind in ("image_generate","image_edit","preview"):
                if not any(q.kind=="visual_qa" and n.piece_id in q.dependencies for q in self.nodes):
                    raise ValueError("Visual artifact requires direct independent QA")
        closure={}
        for key in order:
            direct=set(nodes[key].dependencies)
            closure[key]=direct.union(*(closure[d] for d in direct))
        code={n.piece_id for n in self.nodes if n.kind=="code"}
        assets={n.piece_id for n in self.nodes if n.kind in ("image_generate","image_edit")}
        if code:
            assemblies={n.piece_id for n in self.nodes if n.kind=="assemble"
                        and code|assets <= closure[n.piece_id]}
            if not assemblies:
                raise ValueError("Integrated assembly must cover all code and generated assets")
            if assets and not any(n.kind=="preview" and assemblies.intersection(n.dependencies)
                                  for n in self.nodes):
                raise ValueError("Mixed code/asset project needs preview of integrated assembly")

    @cached_property
    def digest(self):
        return commitment("mixed-plan-v1",asdict(self))

    @cached_property
    def order(self):
        return topological_order(self.nodes)

    def affected_nodes(self, changed: tuple[str,...]) -> tuple[str,...]:
        """Return changed nodes and downstream dependents in execution order.

        Repair planning only; does not invalidate evidence or authorize runs.
        """
        identifiers(changed,MAX_NODES,allow_empty=True)
        if not set(changed).issubset(self.order):
            raise ValueError("Unknown changed task")
        affected=set(changed)
        by_id={n.piece_id:n for n in self.nodes}
        for key in self.order:
            if affected.intersection(by_id[key].dependencies):
                affected.add(key)
        return tuple(key for key in self.order if key in affected)
