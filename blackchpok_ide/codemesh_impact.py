# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-15 escalate security-critical module changes and malformed dependency edge shapes.
"""Conservative incremental verification planning for remote CodeMesh runners.

A dependency index is evidence only if produced from the exact approved
snapshot by an authorized analyzer. Unknown coverage forces escalation.
No source scanning or compiler startup on a Network Only consumer.
"""
from __future__ import annotations

from collections import deque
from dataclasses import dataclass
from functools import cached_property

from .codemesh_protocol import commitment, digest_value, identifier, integer
from .codemesh_assembly import safe_relative_path

MAX_NODES = 8192
MAX_EDGES = 65536
MAX_TESTS = 8192
MAX_SCOPE = 256

ALWAYS = ("integrity", "scope", "functional", "security")


@dataclass(frozen=True)
class IndexedFile:
    path: str
    digest: str
    imports: tuple[str, ...]
    tests: tuple[str, ...]
    risk: str = "normal"

    def __post_init__(self):
        safe_relative_path(self.path)
        digest_value(self.digest)
        if self.risk not in ("normal", "interface", "critical", "unknown"):
            raise ValueError("Invalid risk tag")
        for values in (self.imports, self.tests):
            if (type(values) is not tuple or len(values)>MAX_NODES
                    or any(type(value) is not str for value in values)
                    or len(set(values)) != len(values)):
                raise ValueError("Invalid index edge collection")
        for name in self.imports:
            safe_relative_path(name)
        for name in self.tests:
            identifier(name)


@dataclass(frozen=True)
class DependencyIndex:
    snapshot: str
    analyzer: str
    complete: bool
    files: tuple[IndexedFile, ...]

    def __post_init__(self):
        digest_value(self.snapshot)
        digest_value(self.analyzer)
        if type(self.complete) is not bool:
            raise ValueError("Invalid completeness flag")
        if (type(self.files) is not tuple or len(self.files)>MAX_NODES
                or any(type(f) is not IndexedFile for f in self.files)):
            raise ValueError("Invalid indexed files")
        names = {f.path for f in self.files}
        if len(names) != len(self.files) or len({n.casefold() for n in names}) != len(names):
            raise ValueError("Duplicate or ambiguous path")
        if sum(len(f.imports)+len(f.tests) for f in self.files)>MAX_EDGES:
            raise ValueError("Index edge budget exceeded")
        if self.complete and any(dep not in names for f in self.files for dep in f.imports):
            raise ValueError("Complete index contains unresolved dependencies")

    @cached_property
    def by_path(self):
        from types import MappingProxyType
        return MappingProxyType({f.path: f for f in self.files})

    @cached_property
    def reverse(self):
        from types import MappingProxyType
        table = {f.path: [] for f in self.files}
        for f in self.files:
            for dep in f.imports:
                if dep in table:
                    table[dep].append(f.path)
        return MappingProxyType({key: tuple(sorted(value)) for key,value in table.items()})


def _critical_path(path):
    name = path.rsplit("/", 1)[-1].casefold()
    return (name in ("pyproject.toml", "package.json", "package-lock.json",
                     "cargo.toml", "cargo.lock", "requirements.txt",
                     "dockerfile", "makefile", "tsconfig.json")
            or name.endswith((".lock", ".sql")) or name.startswith("requirements")
            or name.startswith(("guardian_", "encrypted_", "wallet_", "ledger_", "chain_"))
            or name in ("secrets.py","skill_security.py","endpoint_security.py","provider_admission.py")
            or any(part in path.casefold().split("/") for part in
                   ("wallet", "chain", "auth", "security", "migrations")))


def verification_plan(index, changed, *, expected_snapshot, max_scope=MAX_SCOPE):
    """Return a remote-only plan. Full means run frozen full policy, not pass."""
    if type(index) is not DependencyIndex:
        raise ValueError("Expected approved dependency index")
    digest_value(expected_snapshot)
    integer(max_scope, 1, MAX_SCOPE)
    if type(changed) not in (list, tuple) or not 1<=len(changed)<=MAX_SCOPE:
        raise ValueError("Invalid changed path collection")
    changed = tuple(sorted(set(safe_relative_path(p) for p in changed)))
    def full(reason):
        return {"scope": "full", "reason": reason, "files": (), "tests": (),
                "required_gates": ALWAYS+("integration","regression","build"),
                "execution": "remote", "accepted": False}
    if not index.complete or index.snapshot != expected_snapshot:
        return full("index_unavailable_or_stale")
    if any(p not in index.by_path or _critical_path(p)
           or index.by_path[p].risk in ("critical","unknown") for p in changed):
        return full("unknown_or_critical_impact")
    affected = set(changed)
    queue = deque(changed)
    while queue:
        path = queue.popleft()
        for dependent in index.reverse[path]:
            if dependent not in affected:
                affected.add(dependent)
                if len(affected)>max_scope:
                    return full("impact_scope_exceeds_budget")
                queue.append(dependent)
    if len(affected)>max_scope or any(_critical_path(p) or index.by_path[p].risk in ("critical","unknown")
                                     for p in affected):
        return full("critical_dependency")
    tests = set()
    for path in affected:
        tests.update(index.by_path[path].tests)
        if len(tests)>MAX_TESTS:
            return full("test_scope_exceeds_budget")
    if not tests:
        return full("no_independent_test_mapping")
    gates = ALWAYS+("targeted_tests",)
    if len(affected)>1 or any(index.by_path[p].risk=="interface" for p in affected):
        gates += ("contract_tests","integration")
    return {"scope": "targeted", "reason": "known_impact",
            "files": tuple(sorted(affected)), "tests": tuple(sorted(tests)),
            "required_gates": gates, "execution": "remote", "accepted": False}


def evidence_cache_key(*, policy, checker, toolchain, environment, test_plan,
                       inputs, trust_scope):
    """Exact-input cache key; never reuse evidence across a changed environment."""
    for value in (policy, checker, toolchain, environment, test_plan, trust_scope):
        digest_value(value)
    if type(inputs) is not tuple or not 1<=len(inputs)<=MAX_NODES:
        raise ValueError("Invalid input collection")
    seen = set()
    for item in inputs:
        if type(item) is not tuple or len(item)!=2:
            raise ValueError("Invalid input pair")
        path,digest=item
        safe_relative_path(path)
        digest_value(digest)
        if path.casefold() in seen:
            raise ValueError("Duplicate input path")
        seen.add(path.casefold())
    return commitment("verification-cache-key",
                      [policy,checker,toolchain,environment,test_plan,trust_scope,
                       sorted(inputs)])
