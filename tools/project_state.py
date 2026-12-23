"""Local, standard-library project handoff and evidence consistency checks.

MASTER_ROADMAP remains the requirements authority. Ordinary checks are offline.
Only explicit --check-component-ci reads GitHub via gh; no action publishes refs,
runs product tests or grants permissions. --render writes only PROJECT_STATUS.md.
"""
from __future__ import annotations

import argparse
from dataclasses import dataclass
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import re
import sys
import subprocess
from urllib.parse import urlsplit


ROOT = Path(__file__).resolve().parents[1]
STATE_PATH = Path("docs/project_state.json")
ROADMAP_PATH = Path("docs/MASTER_ROADMAP.md")
STATUS_PATH = Path("docs/PROJECT_STATUS.md")
FAMILIES = {"IDE": 8, "SEC": 2, "CHAIN": 4, "NET": 3, "GPU": 19,
            "LIGHT": 6, "ECON": 4, "QA": 1}
REQUIREMENTS = tuple(f"{family}-{number:02d}" for family, count in FAMILIES.items()
                     for number in range(1, count + 1))
STAGES = tuple(f"S{number}" for number in range(8))
GATES = tuple(f"P{number}" for number in range(5))
IMPLEMENTATION = {"legacy_unrevalidated", "not_started", "partial", "complete", "regressed"}
VERIFICATION = {"legacy_unrevalidated", "not_run", "partial", "passed", "failed", "blocked", "stale"}
INTEGRATION = {"legacy_unrevalidated", "unpublished", "published", "merged", "reverted"}
WORK_STATES = {"todo", "in_progress", "blocked", "review", "done"}
GATE_STATES = {"open", "planned", "active", "blocked", "accepted"}
EVIDENCE_KINDS = {"implementation", "ci", "integration", "acceptance", "documentation", "manual"}
OUTCOMES = {"recorded", "passed", "failed", "cancelled", "pending", "unavailable"}
SHA = re.compile(r"[0-9a-f]{40}\Z")
IDENTIFIER = re.compile(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,99}\Z")


class StateError(ValueError):
    """A concrete inconsistency in the local progress records."""


def require(condition, message):
    if not condition:
        raise StateError(message)


def nonempty(value):
    return isinstance(value, str) and bool(value.strip())


def timestamp(value, label):
    try:
        parsed = datetime.fromisoformat(value.replace("Z", "+00:00"))
    except (AttributeError, TypeError, ValueError) as exc:
        raise StateError(f"{label}: expected an ISO timestamp with timezone") from exc
    require(parsed.tzinfo is not None, f"{label}: timezone is required")
    return parsed


def sha(value, label):
    require(isinstance(value, str) and SHA.fullmatch(value), f"{label}: expected a full lowercase Git SHA")


def public_url(value, label):
    require(isinstance(value, str), f"{label}: expected a public GitHub URL")
    try:
        parsed = urlsplit(value)
        valid = (parsed.scheme == "https" and parsed.hostname == "github.com"
                 and not parsed.username and not parsed.password and not parsed.query
                 and bool(parsed.path.strip("/")))
    except ValueError:
        valid = False
    require(valid, f"{label}: use a public https://github.com URL without credentials/query")


def repo_path(value, label):
    require(nonempty(value) and not value.startswith(("/", "\\")) and "\\" not in value
            and ":" not in value and not any(part in {"", ".", ".."} for part in value.split("/")),
            f"{label}: expected a repository-relative path")


def index_rows(rows, label, expected=None):
    require(isinstance(rows, list), f"{label}: expected an array")
    result = {}
    for row in rows:
        require(isinstance(row, dict), f"{label}: expected object records")
        identifier = row.get("id")
        require(isinstance(identifier, str) and IDENTIFIER.fullmatch(identifier), f"{label}: invalid ID")
        require(identifier not in result, f"{label}: duplicate ID {identifier}")
        result[identifier] = row
    if expected is not None:
        missing, extra = set(expected) - result.keys(), result.keys() - set(expected)
        require(not missing and not extra,
                f"{label}: missing IDs={sorted(missing)}; unknown IDs={sorted(extra)}")
    return result


@dataclass(frozen=True)
class Roadmap:
    requirements: dict
    stages: dict
    gates: dict
    packages: tuple[str, ...]
    scope_digest: str


def read_roadmap(path):
    requirements, stages, gates, packages = {}, {}, {}, []
    lines = Path(path).read_text(encoding="utf-8").splitlines()
    for number, line in enumerate(lines, 1):
        if line.startswith("|"):
            cells = [item.strip() for item in re.split(r"(?<!\\)\|", line)[1:-1]]
            identifier = cells[0] if cells else ""
            if re.fullmatch(r"[A-Z]+-\d+", identifier):
                require(len(cells) == 4, f"roadmap line {number}: expected four requirement columns")
                require(identifier not in requirements, f"roadmap: duplicate requirement {identifier}")
                require(re.fullmatch(r"\d{1,3}%", cells[2]), f"roadmap {identifier}: invalid legacy estimate")
                require(int(cells[2][:-1]) <= 100, f"roadmap {identifier}: invalid legacy estimate")
                requirements[identifier] = {"title": cells[1], "estimate": cells[2], "remaining": cells[3]}
            elif re.fullmatch(r"S\d+", identifier):
                require(len(cells) == 3 and identifier not in stages, f"roadmap: invalid/duplicate stage {identifier}")
                stages[identifier] = {"title": cells[1], "exit": cells[2]}
        gate = re.match(r"^\*\*(P\d+)\s+[—–-]\s*(.*?)\*\*\s*(.+)$", line)
        if gate:
            identifier, title, condition = gate.groups()
            require(identifier not in gates, f"roadmap: duplicate gate {identifier}")
            gates[identifier] = {"title": title.rstrip(":"), "exit": condition}
        package = re.match(r"^###\s+(S\d+\.\d+)\b", line)
        if package and package[1] not in packages:
            packages.append(package[1])
    for label, found, expected in (("requirements", requirements, REQUIREMENTS),
                                   ("stages", stages, STAGES), ("gates", gates, GATES)):
        require(set(found) == set(expected),
                f"roadmap {label}: missing={sorted(set(expected)-set(found))}; unknown={sorted(set(found)-set(expected))}")
    start = next((index for index, line in enumerate(lines) if line.startswith("## 1.")), None)
    end = next((index for index, line in enumerate(lines) if re.match(r"^### S0\.1\b", line)), None)
    require(start is not None and end is not None and start < end, "roadmap: missing normative scope boundaries")
    # Operational introduction and the S0.1+ history do not redefine scope.
    # Conservatively bind the existing normative sections 1 through 8.1.
    scope = "\n".join(line.rstrip() for line in lines[start:end]).strip() + "\n"
    return Roadmap(requirements, stages, gates, tuple(packages), hashlib.sha256(scope.encode("utf-8")).hexdigest())


def _unique_object(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"JSON: duplicate object key {key}")
        result[key] = value
    return result


def load_state(path):
    data = Path(path).read_bytes()
    require(len(data) <= 2 * 1024 * 1024, "state: exceeds 2 MiB")
    try:
        return json.loads(data.decode("utf-8"), object_pairs_hook=_unique_object,
                          parse_constant=lambda value: (_ for _ in ()).throw(StateError(f"JSON: invalid {value}")))
    except (UnicodeError, json.JSONDecodeError) as exc:
        raise StateError(f"Invalid state JSON: {exc}") from exc


def validate_rust_baseline(row, evidence, label):
    reference = row.get("baseline_benchmark_id")
    if reference is None:
        return
    require(isinstance(reference, str) and reference in evidence,
            f"{label}: unknown baseline benchmark evidence")
    proof = evidence[reference]
    require(proof["kind"] in {"manual", "ci"} and proof["outcome"] == "passed"
            and proof["skips"] == 0 and proof["subject_sha"] == row["source_sha"]
            and "RUST-RUNTIME-MIGRATION" in proof["scope"]
            and row["id"] in proof.get("rust_puzzles", []),
            f"{label}: benchmark must bind exact source and puzzle")
    record = proof.get("benchmark")
    require(isinstance(record, dict) and record.get("schema") == 1
            and record.get("source_blob") == row["source_blob"]
            and nonempty(record.get("environment")),
            f"{label}: invalid benchmark identity")
    for field in ("script_sha256", "source_sha256"):
        require(isinstance(record.get(field), str)
                and re.fullmatch(r"[0-9a-f]{64}", record[field]),
                f"{label}: invalid benchmark hash")
    cases = record.get("cases")
    require(isinstance(cases, list) and 0 < len(cases) <= 100,
            f"{label}: invalid benchmark cases")
    seen = set()
    for case in cases:
        require(isinstance(case, dict) and nonempty(case.get("case")),
                f"{label}: invalid benchmark case")
        for field in ("input_bytes", "samples", "warmups", "wall_p50_ns",
                      "wall_p95_ns", "cpu_p50_ns", "python_traced_peak_bytes"):
            require(type(case.get(field)) is int and case[field] > 0,
                    f"{label}: invalid benchmark {field}")
        require(case["samples"] >= 21 and case["warmups"] >= 2
                and case["wall_p95_ns"] >= case["wall_p50_ns"],
                f"{label}: insufficient samples or invalid percentile")
        for field in ("input_sha256", "output_sha256"):
            require(isinstance(case.get(field), str)
                    and re.fullmatch(r"[0-9a-f]{64}", case[field]),
                    f"{label}: invalid workload hash")
        key = (case["case"], case["input_bytes"])
        require(key not in seen, f"{label}: duplicate benchmark workload")
        seen.add(key)


def rust_baseline_progress(state):
    evidence = {item["id"]: item for item in state["evidence"]}
    baselines = []
    for row in state.get("rust_puzzles", []):
        reference = row.get("baseline_benchmark_id")
        if reference is not None:
            proof = evidence[reference]
            baselines.append({"puzzle": row["id"], "evidence_id": reference,
                              "source_sha": proof["subject_sha"], **proof["benchmark"]})
    return baselines


def validate_rust_puzzles(rows, evidence):
    """Validate recorded per-source-file migration credit, not live GitHub state."""
    puzzles = index_rows(rows, "rust_puzzles")
    seen = set()
    for identifier, row in puzzles.items():
        label = f"rust_puzzles.{identifier}"
        path = row.get("source_path")
        repo_path(path, label)
        require(path.endswith(".py"), f"{label}: expected original Python source file")
        require(path not in seen, f"{label}: duplicate source file")
        seen.add(path)
        sha(row.get("source_sha"), label + ".source_sha")
        sha(row.get("source_blob"), label + ".source_blob")
        status = row.get("status")
        require(status in {"candidate", "accepted", "published", "revoked"},
                f"{label}: invalid status")
        validate_rust_baseline(row, evidence, label)
        if status in {"candidate", "revoked"}:
            continue
        paths = row.get("replacement_paths")
        require(isinstance(paths, list) and paths and all(isinstance(p, str) for p in paths),
                f"{label}: replacement paths required")
        for replacement in paths:
            repo_path(replacement, label)
        require(len(paths) == len(set(paths)) and any(p.endswith(".rs") for p in paths),
                f"{label}: unique Rust replacement required")
        for field in ("candidate_sha", "candidate_tree"):
            sha(row.get(field), label + "." + field)
        require(nonempty(row.get("reviewed_by")), f"{label}: reviewer required")
        timestamp(row.get("reviewed_at"), label + ".reviewed_at")
        ids = row.get("evidence_ids")
        require(isinstance(ids, list) and all(isinstance(i, str) and i in evidence for i in ids),
                f"{label}: unknown evidence")
        require(len(ids) == len(set(ids)), f"{label}: duplicate evidence")
        proofs = [evidence[i] for i in ids]
        def bound(proof, kind, subject):
            return (proof["kind"] == kind and proof["subject_sha"] == subject
                    and identifier in proof.get("rust_puzzles", [])
                    and "RUST-RUNTIME-MIGRATION" in proof["scope"])
        def passed(proof, kind, subject):
            return bound(proof, kind, subject) and proof["outcome"] == "passed" and proof["skips"] == 0
        require(any(passed(p, "acceptance", row["source_sha"])
                    and p.get("full_scope") is True for p in proofs),
                f"{label}: exact Python baseline acceptance required")
        def candidate_proof(proof, kind):
            return (passed(proof, kind, row["candidate_sha"])
                    and proof.get("subject_tree_sha") == row["candidate_tree"])
        require(any(candidate_proof(p, "ci") for p in proofs),
                f"{label}: exact candidate CI required")
        require(any(candidate_proof(p, "acceptance") and p.get("full_scope") is True
                    for p in proofs), f"{label}: full differential/integration/benchmark acceptance required")
        if status == "published":
            require(row.get("main_sha") == row["candidate_sha"],
                    f"{label}: exact main candidate required")
            require(any(bound(p, "integration", row["main_sha"])
                        and p["outcome"] in {"passed", "recorded"}
                        and p.get("subject_tree_sha") == row["candidate_tree"]
                        and p.get("branch") == "main" for p in proofs),
                    f"{label}: verified main publication evidence required")
    return puzzles


def rust_puzzle_progress(state):
    rows = state.get("rust_puzzles", [])
    published = sum(row["status"] == "published" for row in rows)
    accepted = sum(row["status"] in {"accepted", "published"} for row in rows)
    return {"candidates": sum(row["status"] == "candidate" for row in rows),
            "accepted": accepted, "published": published,
            "revoked": sum(row["status"] == "revoked" for row in rows),
            "index_target": 100, "migration_index_percent": min(published, 100),
            "program_modernization_index_percent": min(published, 100)}


def validate_rust_source_inventory(inventory):
    """Validate a recorded fixed baseline, not a live Git tree proof."""
    if inventory is None:
        return
    require(isinstance(inventory, dict), "Rust source inventory: expected object")
    sha(inventory.get("baseline_sha"), "Rust inventory baseline SHA")
    sha(inventory.get("baseline_tree"), "Rust inventory baseline tree")
    require(nonempty(inventory.get("scope")), "Rust inventory scope required")
    paths = inventory.get("paths")
    require(isinstance(paths, list) and bool(paths), "Rust inventory paths required")
    for path in paths:
        repo_path(path, "Rust inventory")
        require(path.endswith(".py") and not any(
            p == "tests" or p.startswith("test_") or p == "conftest.py"
            for p in path.split("/")), "Rust inventory: non-test Python paths only")
    require(paths == sorted(set(paths)), "Rust inventory: sorted unique paths required")


def rust_source_coverage(state):
    inventory = state.get("rust_source_inventory")
    if inventory is None:
        return None
    paths = set(inventory["paths"])
    rows = [p for p in state.get("rust_puzzles", []) if p["source_path"] in paths]
    counts = {
        "candidate_or_better": len({p["source_path"] for p in rows if p["status"] in
                                    {"candidate", "accepted", "published"}}),
        "accepted": len({p["source_path"] for p in rows if p["status"] in
                         {"accepted", "published"}}),
        "published": len({p["source_path"] for p in rows if p["status"] == "published"}),
    }
    total = len(paths)
    return {"baseline_sha": inventory["baseline_sha"], "total": total, **counts,
            **{key + "_percent": round(100 * count / total, 2)
               for key, count in counts.items()}}


def validate(state, roadmap):
    require(isinstance(state, dict), "state: expected an object")
    require(type(state.get("schema_version")) is int and state["schema_version"] == 1,
            "state: unsupported schema_version (expected 1)")
    require(type(state.get("scope_version")) is int and state["scope_version"] > 0, "state: invalid scope_version")
    timestamp(state.get("updated_at"), "updated_at")
    for name in ("last_code_sha", "source_code_sha", "integrated_code_sha"):
        sha(state.get(name), name)
    for name in ("work_branch", "canonical_branch"):
        require(nonempty(state.get(name)) and not any(char.isspace() for char in state[name]), f"{name}: invalid branch")
    pr = state.get("pull_request", {})
    require(isinstance(pr, dict), "pull_request: expected an object")
    require(type(pr.get("number")) is int and pr["number"] > 0, "pull_request: invalid number")
    public_url(pr.get("url"), "pull_request.url")
    require(pr.get("state") in {"open", "merged", "closed"}, "pull_request: invalid state")
    require(nonempty(pr.get("head")) and nonempty(pr.get("base")), "pull_request: head/base required")
    requirements = index_rows(state.get("requirements"), "requirements", REQUIREMENTS)
    stages = index_rows(state.get("stages"), "stages", STAGES)
    gates = index_rows(state.get("gates"), "gates", GATES)
    work = index_rows(state.get("work_items"), "work_items")
    evidence = index_rows(state.get("evidence"), "evidence")
    scopes = set(REQUIREMENTS + STAGES + GATES + roadmap.packages) | set(work) | {"PROJECT"}

    def references(ids, label, *, required=False):
        require(isinstance(ids, list) and (bool(ids) or not required), f"{label}: expected evidence IDs")
        require(all(isinstance(item, str) and item in evidence for item in ids), f"{label}: unknown evidence ID")
        require(len(ids) == len(set(ids)), f"{label}: duplicate evidence ID")
        return [evidence[item] for item in ids]

    for identifier, row in evidence.items():
        sha(row.get("subject_sha"), f"evidence {identifier}.subject_sha")
        if row.get("subject_tree_sha") is not None:
            sha(row["subject_tree_sha"], f"evidence {identifier}.subject_tree_sha")
        public_url(row.get("url"), f"evidence {identifier}.url")
        require(row.get("kind") in EVIDENCE_KINDS and row.get("outcome") in OUTCOMES,
                f"evidence {identifier}: invalid kind/outcome")
        require(isinstance(row.get("scope"), list) and row["scope"]
                and all(isinstance(item, str) and item in scopes for item in row["scope"]),
                f"evidence {identifier}: unknown/empty scope")
        require(isinstance(row.get("platforms"), list) and row["platforms"]
                and all(nonempty(item) for item in row["platforms"]), f"evidence {identifier}: platforms required")
        require(nonempty(row.get("environment")) and nonempty(row.get("summary")), f"evidence {identifier}: environment/summary required")
        timestamp(row.get("observed_at"), f"evidence {identifier}.observed_at")
        require(row.get("skips") is None or type(row.get("skips")) is int and row["skips"] >= 0,
                f"evidence {identifier}: skips must be nonnegative or null (unknown)")
        require(isinstance(row.get("checks", []), list), f"evidence {identifier}: checks must be an array")
        for check in row.get("checks", []):
            require(isinstance(check, dict) and nonempty(check.get("name")) and nonempty(check.get("platform")),
                    f"evidence {identifier}: invalid check")
            for count in ("tests", "skips"):
                require(check.get(count) is None or type(check[count]) is int and check[count] >= 0,
                        f"evidence {identifier}: invalid {count}")
            if check.get("tests") is not None and check.get("skips") is not None:
                require(check["skips"] <= check["tests"], f"evidence {identifier}: skips exceed tests")
        if row.get("superseded_by") is not None:
            replacement = evidence.get(row["superseded_by"])
            require(replacement is not None and replacement is not row,
                    f"evidence {identifier}: unknown/self superseded_by")
            require(replacement.get("outcome") == "passed"
                    and set(row["scope"]).issubset(replacement.get("scope", []))
                    and set(row["platforms"]).issubset(replacement.get("platforms", [])),
                    f"evidence {identifier}: replacement does not pass the same scope/platforms")

    provenance = state.get("code_provenance")
    if provenance is not None:
        require(isinstance(provenance, dict), "code_provenance: expected object/null")
        for field in ("source_sha", "integrated_sha", "source_tree_sha", "integrated_tree_sha"):
            sha(provenance.get(field), f"code_provenance.{field}")
        require(provenance["source_sha"] == state["source_code_sha"], "code_provenance: wrong source candidate")
        require(provenance["integrated_sha"] == state["integrated_code_sha"], "code_provenance: wrong integrated candidate")
        proofs = references(provenance.get("evidence_ids"), "code_provenance", required=True)
        require(any(item["kind"] == "integration" and item["outcome"] in {"passed", "recorded"}
                    and item["subject_sha"] == provenance["integrated_sha"]
                    and item.get("subject_tree_sha") == provenance["integrated_tree_sha"] for item in proofs),
                "code_provenance: no completed evidence for the exact integrated SHA/tree")

    def current_evidence(row):
        if row["subject_sha"] == state["last_code_sha"]:
            return True
        return bool(provenance and state["last_code_sha"] == provenance["integrated_sha"]
                    and row["subject_sha"] == provenance["source_sha"]
                    and row.get("subject_tree_sha") == provenance["source_tree_sha"]
                    == provenance["integrated_tree_sha"])

    def accepted(row, identifier, scope):
        decision = row.get("decision")
        require(isinstance(decision, dict), f"{identifier}: accepted without an explicit decision")
        require(decision.get("scope") == scope and decision.get("full_scope") is True,
                f"{identifier}: full-scope acceptance is required")
        require(decision.get("scope_version") == state["scope_version"], f"{identifier}: stale acceptance scope")
        require(decision.get("scope_digest") == roadmap.scope_digest,
                f"{identifier}: missing/stale canonical acceptance scope digest")
        require(decision.get("candidate_sha") == state["last_code_sha"] == state["integrated_code_sha"],
                f"{identifier}: acceptance candidate is stale or not integrated")
        require(nonempty(decision.get("reviewed_by")) and nonempty(decision.get("criteria_ref")),
                f"{identifier}: reviewer and canonical criteria reference required")
        timestamp(decision.get("reviewed_at"), f"{identifier}.reviewed_at")
        proofs = references(decision.get("evidence_ids"), f"{identifier}.decision", required=True)
        require(all(item["outcome"] == "passed" and current_evidence(item) for item in proofs),
                f"{identifier}: failed/unavailable/stale acceptance evidence")
        for proof in proofs:
            if proof["kind"] == "acceptance" and proof.get("full_scope") is True:
                require(all(check.get("skips") == 0 and type(check.get("tests")) is int
                            and check["tests"] > 0 for check in proof.get("checks", [])),
                        f"{identifier}: detailed acceptance checks are skipped, empty or unobserved")
        require(any(item["kind"] == "acceptance" and item.get("full_scope") is True
                    and identifier in item["scope"] and item["skips"] == 0 for item in proofs),
                f"{identifier}: no current full-scope acceptance evidence with zero required skips")
        for item in evidence.values():
            if (item["outcome"] in {"failed", "cancelled", "pending", "unavailable"}
                    and current_evidence(item) and (identifier in item["scope"] or identifier == "PROJECT")):
                replacement = evidence.get(item.get("superseded_by"))
                require(replacement is not None and current_evidence(replacement)
                        and timestamp(replacement["observed_at"], "replacement.observed_at")
                        >= timestamp(item["observed_at"], "failed.observed_at"),
                        f"{identifier}: unresolved current {item['outcome']} evidence {item['id']}")

    for identifier, row in requirements.items():
        require(not any(key in row for key in ("estimate", "percent", "title", "remaining")),
                f"{identifier}: canonical estimate/title/remaining belong only in MASTER_ROADMAP")
        require(row.get("implementation") in IMPLEMENTATION, f"{identifier}: invalid implementation state")
        require(row.get("verification") in VERIFICATION, f"{identifier}: invalid verification state")
        require(row.get("integration") in INTEGRATION, f"{identifier}: invalid integration state")
        require(row.get("acceptance") in {"open", "blocked", "accepted", "revoked"}, f"{identifier}: invalid acceptance state")
        references(row.get("evidence_ids", []), identifier)
        if row["acceptance"] == "accepted":
            require((row["implementation"], row["verification"], row["integration"]) == ("complete", "passed", "merged"),
                    f"{identifier}: accepted while implementation/verification/integration incomplete")
            accepted(row, identifier, "full_requirement")
    for identifier, row in {**stages, **gates}.items():
        require(row.get("status") in GATE_STATES, f"{identifier}: invalid stage/gate state")
        references(row.get("evidence_ids", []), identifier)
        if row["status"] == "accepted":
            accepted(row, identifier, "full_stage" if identifier in stages else "full_gate")
    for identifier, row in work.items():
        require(row.get("status") in WORK_STATES, f"{identifier}: invalid work state")
        require(nonempty(row.get("title")) and nonempty(row.get("next_action")), f"{identifier}: title/next_action required")
        require(isinstance(row.get("scope"), list) and row["scope"] and all(item in scopes for item in row["scope"]),
                f"{identifier}: invalid scope")
        require(isinstance(row.get("blocker"), str), f"{identifier}: blocker must be a string")
        require(row["status"] != "blocked" or bool(row["blocker"].strip()), f"{identifier}: blocked without reason")
        proofs = references(row.get("evidence_ids", []), identifier)
        if row["status"] == "done":
            require(proofs and all(item["outcome"] in {"passed", "recorded"} for item in proofs),
                    f"{identifier}: done without completed evidence")
    active = state.get("active_work_item")
    if active is None:
        require(all(row["status"] == "done" for row in work.values())
                and isinstance(state.get("release_acceptance"), dict)
                and state["release_acceptance"].get("status") == "accepted",
                "active_work_item: unfinished checkpoints require a concrete next task")
    else:
        require(active in work and work[active]["status"] != "done", "active_work_item: unknown/already done")
    partial = state.get("partial_work")
    require(isinstance(partial, list), "partial_work: expected an array")
    for row in partial:
        require(isinstance(row, dict) and row.get("work_item") in work and nonempty(row.get("note")), "partial_work: invalid record")
        require(row.get("state") in {"unpublished", "published_partial", "included_in_checkpoint"}, "partial_work: invalid state")
        require(isinstance(row.get("paths"), list) and row["paths"], "partial_work: paths required")
        for path in row["paths"]:
            repo_path(path, "partial_work.path")
    coordination = state.get("coordination", {})
    require(isinstance(coordination, dict), "coordination: expected an object")
    require(coordination.get("force_push_allowed") is False, "coordination: force pushes must remain forbidden")
    sha(coordination.get("expected_ref"), "coordination.expected_ref")
    claim = coordination.get("claim")
    if claim is not None:
        require(isinstance(claim, dict) and nonempty(claim.get("owner")) and claim.get("work_item") in work,
                "coordination.claim: invalid owner/work_item")
        sha(claim.get("expected_ref"), "coordination.claim.expected_ref")
        start = timestamp(claim.get("claimed_at"), "claim.claimed_at")
        end = timestamp(claim.get("expires_at"), "claim.expires_at")
        require(0 < (end-start).total_seconds() <= 14400, "claim: expiry must be within four hours")
    release = state.get("release_acceptance", {})
    require(isinstance(release, dict), "release_acceptance: expected an object")
    require(release.get("status") in {"open", "blocked", "accepted"}, "release_acceptance: invalid status")
    if release["status"] == "accepted":
        require(all(row["acceptance"] == "accepted" for row in requirements.values())
                and all(row["status"] == "accepted" for row in [*stages.values(), *gates.values()]),
                "release_acceptance: all 47 requirements, S0-S7 and P0-P4 must be accepted")
        accepted(release, "PROJECT", "full_project")
    production = state.get("production_authorization", {})
    require(isinstance(production, dict), "production_authorization: expected an object")
    require(production.get("status") in {"not_granted", "granted", "revoked"}
            and nonempty(production.get("note")), "production_authorization: explicit separate status/note required")
    if production["status"] == "granted":
        require(release["status"] == "accepted" and nonempty(production.get("authorized_by")),
                "production_authorization: release acceptance and explicit owner decision required")
        public_url(production.get("decision_url"), "production_authorization.decision_url")
        timestamp(production.get("authorized_at"), "production_authorization.authorized_at")
    catalog = state.get("ci_snapshot", {})
    require(isinstance(catalog, dict), "ci_snapshot: expected an object")
    sha(catalog.get("subject_sha"), "ci_snapshot.subject_sha")
    timestamp(catalog.get("observed_at"), "ci_snapshot.observed_at")
    for key in ("successful_jobs", "failed_jobs", "cancelled_jobs", "pending_jobs"):
        require(type(catalog.get(key)) is int and catalog[key] >= 0, f"ci_snapshot.{key}: invalid count")
    references(catalog.get("evidence_ids"), "ci_snapshot", required=True)
    require(nonempty(catalog.get("note")), "ci_snapshot: limitations note required")
    if release["status"] == "accepted":
        require(not any(catalog[key] for key in ("failed_jobs", "cancelled_jobs", "pending_jobs")),
                "release_acceptance: CI catalog still has failed/cancelled/pending jobs")
    if state.get("rolling_component") is not None:
        validate_component(state["rolling_component"])
    validate_rust_puzzles(state.get("rust_puzzles", []), evidence)
    validate_rust_source_inventory(state.get("rust_source_inventory"))
    return state


def validate_component(plan):
    """One immutable candidate recipe, never an acceptance or deployment grant."""
    require(type(plan) is dict and set(plan) == {
        "id", "base", "source", "commits", "candidate", "tree", "paths", "scope"
    }, "component: invalid recipe")
    require(isinstance(plan["id"], str) and IDENTIFIER.fullmatch(plan["id"]),
            "component: invalid ID")
    for key in ("base", "source", "candidate", "tree"):
        sha(plan[key], "component." + key)
    require(nonempty(plan["scope"]), "component: scope required")
    require(type(plan["commits"]) is list and 1 <= len(plan["commits"]) <= 64,
            "component: bounded commit list required")
    for commit in plan["commits"]:
        sha(commit, "component.commit")
    require(len(set(plan["commits"])) == len(plan["commits"]),
            "component: duplicate commit")
    require(type(plan["paths"]) is list and 1 <= len(plan["paths"]) <= 256,
            "component: bounded file list required")
    for path in plan["paths"]:
        repo_path(path, "component.path")
        require(re.fullmatch(r"[A-Za-z0-9_.-]+(?:/[A-Za-z0-9_.-]+)*", path)
                and all(part.casefold() != ".git" for part in path.split("/")),
                "component: unsupported path")
    require(len({path.casefold() for path in plan["paths"]}) == len(plan["paths"]),
            "component: duplicate/case-colliding path")
    return plan


def check_component(root, plan, *, base, head):
    """Read Git objects only. Verify an exact single-parent candidate.

    No cherry-pick heuristics, checkout, index changes, ref writes or network.
    Every selected commit must be reachable in the source history, and every
    touched file must have exactly the expected preimage (mode AND object ID).
    CI and separate functional acceptance remain mandatory.
    """
    plan = validate_component(plan)
    sha(base, "component.live_base")
    sha(head, "component.live_head")
    require(plan["base"] == base, "component: main moved; rebuild candidate")
    root = Path(root)

    def git(*args):
        result = subprocess.run(["git", "-C", str(root), "--literal-pathspecs", *args],
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                check=False, timeout=30)
        require(result.returncode == 0, "component: git object or ancestry check failed")
        return result.stdout

    def ancestors(commit, descendant):
        git("merge-base", "--is-ancestor", commit, descendant)

    def parent(commit):
        row = git("rev-list", "--parents", "-n", "1", commit).decode("ascii").split()
        require(len(row) == 2 and row[0] == commit,
                "component: only exact single-parent commits supported")
        return row[1]

    def changed(before, after):
        raw = git("diff", "--no-renames", "--name-only", "-z", before, after, "--")
        return set(raw.decode("utf-8").rstrip("\0").split("\0")) if raw else set()

    def blob(commit, path):
        raw = git("ls-tree", "-z", commit, "--", path)
        if not raw:
            return None
        require(raw.count(b"\0") == 1, "component: ambiguous tree entry")
        metadata, name = raw.rstrip(b"\0").split(b"\t", 1)
        mode, kind, digest = metadata.decode("ascii").split()
        require(name.decode("utf-8") == path and kind == "blob"
                and mode in {"100644", "100755"}, "component: non-regular file")
        sha(digest, "component.blob")
        return mode, digest

    ancestors(plan["source"], head)
    ancestors(plan["candidate"], head)
    require(parent(plan["candidate"]) == base, "component: candidate parent differs from main")
    tree = git("rev-parse", plan["candidate"] + "^{tree}").decode("ascii").strip()
    require(tree == plan["tree"], "component: candidate tree mismatch")
    declared = set(plan["paths"])
    selected = {}
    for commit in plan["commits"]:
        ancestors(commit, plan["source"])
        before = parent(commit)
        affected = changed(before, commit)
        require(affected and affected <= declared, "component: undeclared commit changes")
        for path in affected:
            previous = selected[path] if path in selected else blob(base, path)
            require(previous == blob(before, path),
                    "component: preimage differs; dependencies or main conflict: " + path)
            selected[path] = blob(commit, path)
    require(set(selected) == declared, "component: declared paths differ from selected commits")
    require(changed(base, plan["candidate"]) == declared,
            "component: candidate has missing or unrelated changes")
    for path, expected in selected.items():
        require(blob(plan["candidate"], path) == expected,
                "component: candidate content differs: " + path)
    return {"id": plan["id"], "base": base, "candidate": plan["candidate"],
            "tree": tree, "source": plan["source"], "paths": sorted(declared)}


# This is a CI evidence gate, NOT a release/merge authorization. Keep the
# expected workflow contract explicit so a skipped or renamed required step
# cannot turn an incomplete run into a successful candidate.
_COMPONENT_REPO = "mortalmad92/BLACK-CH-POK-IDE"
_COMPONENT_WORKFLOW = ".github/workflows/project-state.yml"
_COMPONENT_COMMON = ("Bind exact candidate SHA, tree and disposable profile",
                     "Install candidate dependencies", "Compile candidate",
                     "Compare Point Edit against exact main baseline",
                     "Record evidence boundary")
_COMPONENT_JOBS = {
    "checkpoint": ("Check roadmap coverage and generated handoff",
                   "Verify checkpoint validator contracts",
                   "Require a checkpoint update with implementation changes"),
    "component-plan": ("Verify exact selected commits, preimages and candidate tree",),
    "Component candidate (ubuntu-latest)": _COMPONENT_COMMON + (
        "Install Linux display fixture", "Full candidate regression with Linux display",
        "Actual candidate window smoke (Linux)"),
    "Component candidate (windows-latest)": _COMPONENT_COMMON + (
        "Full candidate regression on Windows and macOS",
        "Actual candidate workspace smoke (Windows)"),
    "Component candidate (macos-latest)": _COMPONENT_COMMON + (
        "Full candidate regression on Windows and macOS",),
}


def validate_component_ci(plan, run, jobs, *, run_id, head, pr_number=51):
    """Check metadata from the authenticated GitHub API, never local assertions.

    Caller additionally verifies the historical recipe, workflow and live refs.
    A successful result is only CI evidence; scope-specific real acceptance,
    review of test skips, and a non-forced expected-main update are separate.
    """
    validate_component(plan)
    sha(head, "component.ci_head")
    require(type(run_id) is int and run_id > 0, "component: invalid run ID")
    require(type(run) is dict and run.get("id") == run_id
            and run.get("head_sha") == head
            and run.get("head_branch") == "STABLE"
            and run.get("path") == _COMPONENT_WORKFLOW
            and run.get("event") in {"pull_request", "push"}
            and run.get("repository", {}).get("full_name") == _COMPONENT_REPO
            and run.get("head_repository", {}).get("full_name") == _COMPONENT_REPO,
            "component: CI run identity mismatch")
    require(run.get("status") == "completed" and run.get("conclusion") == "success",
            "component: CI run is not successful")
    if run["event"] == "pull_request":
        prs = run.get("pull_requests")
        require(type(pr_number) is int and pr_number > 0
                and type(prs) is list and len(prs) == 1
                and prs[0].get("number") == pr_number
                and prs[0].get("head", {}).get("ref") == "STABLE"
                and prs[0]["head"].get("sha") == head
                and prs[0].get("base", {}).get("ref") == "main"
                and prs[0]["base"].get("sha") == plan["base"],
                "component: CI pull request/base mismatch")
    # STABLE push route has no merge ref. The required component-plan job
    # independently binds the recipe to the live main SHA before testing.
    attempt = run.get("run_attempt")
    require(type(attempt) is int and attempt > 0, "component: invalid run attempt")
    require(type(jobs) is dict and jobs.get("total_count") == len(_COMPONENT_JOBS)
            and type(jobs.get("jobs")) is list
            and len(jobs["jobs"]) == len(_COMPONENT_JOBS),
            "component: missing or unexpected CI jobs")
    observed = {}
    ids = set()
    for job in jobs["jobs"]:
        name = job.get("name")
        identifier = job.get("id")
        require(name in _COMPONENT_JOBS and name not in observed
                and type(identifier) is int and identifier > 0 and identifier not in ids,
                "component: duplicate or unexpected CI job")
        require(job.get("head_sha") == head and job.get("run_attempt") == attempt
                and job.get("run_id") == run_id
                and job.get("status") == "completed" and job.get("conclusion") == "success",
                "component: required job failed, pending or stale: " + name)
        steps = job.get("steps")
        require(type(steps) is list, "component: missing CI steps: " + name)
        for required_step in _COMPONENT_JOBS[name]:
            matches = [step for step in steps if step.get("name") == required_step]
            require(len(matches) == 1 and matches[0].get("status") == "completed"
                    and matches[0].get("conclusion") == "success",
                    "component: required CI step not successful: " + required_step)
        ids.add(identifier)
        observed[name] = identifier
    return {"candidate": plan["candidate"], "tree": plan["tree"], "base": plan["base"],
            "ci_head": head, "run_id": run_id, "attempt": attempt, "jobs": observed,
            "ci_passed": True, "publication_authorized": False}


def check_live_component_ci(root, plan, run_id, *, api=None):
    """Explicit opt-in, read-only GitHub verification via authenticated gh CLI.

    No writes, pushes, token output, or automatic publication. The current
    checkout must contain the relevant Git objects, and the live refs must
    remain identical across the check. A newer STABLE checkpoint may retain
    older evidence only when the exact recipe and workflow are unchanged.
    """
    validate_component(plan)
    require(type(run_id) is int and run_id > 0, "component: invalid run ID")
    root = Path(root)
    if api is None:
        def api(path):
            result = subprocess.run(
                ["gh", "api", "--hostname", "github.com",
                 "repos/" + _COMPONENT_REPO + "/" + path],
                cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                check=False, timeout=30)
            require(result.returncode == 0 and len(result.stdout) <= 4 * 1024 * 1024,
                    "component: GitHub API unavailable")
            return json.loads(result.stdout)

    def git(*args):
        result = subprocess.run(["git", "-C", str(root), *args],
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                check=False, timeout=30)
        require(result.returncode == 0, "component: local Git objects unavailable or stale")
        return result.stdout

    run = api("actions/runs/" + str(run_id))
    event = run.get("event")
    require(event in {"pull_request", "push"}, "component: unsupported CI event")
    def refs():
        base = api("branches/main")["commit"]["sha"]
        head = api("branches/STABLE")["commit"]["sha"]
        if event == "pull_request":
            record = json.loads(git("show", head + ":" + STATE_PATH.as_posix()))["pull_request"]
            number = record["number"]
            require(type(number) is int and number > 0, "component: invalid PR number")
            pr = api("pulls/" + str(number))
            require(record.get("state") == "open" and pr.get("state") == "open"
                    and pr["head"]["ref"] == "STABLE"
                    and pr["head"]["sha"] == head and pr["base"]["ref"] == "main"
                    and pr["base"]["sha"] == base
                    and pr["head"]["repo"]["full_name"] == _COMPONENT_REPO
                    and pr["base"]["repo"]["full_name"] == _COMPONENT_REPO,
                    "component: live PR/ref mismatch")
        return base, head

    base, live_head = refs()
    check_component(root, plan, base=base, head=live_head)
    historical = json.loads(git("show", live_head + ":" + STATE_PATH.as_posix()))
    require(historical.get("rolling_component") == plan, "component: live recipe changed")
    run_head = run.get("head_sha")
    sha(run_head, "component.ci_head")
    git("merge-base", "--is-ancestor", run_head, live_head)
    historical = json.loads(git("show", run_head + ":" + STATE_PATH.as_posix()))
    require(historical.get("rolling_component") == plan, "component: CI recipe differs")
    require(git("show", run_head + ":" + _COMPONENT_WORKFLOW)
            == git("show", live_head + ":" + _COMPONENT_WORKFLOW),
            "component: CI workflow changed; fresh evidence required")
    attempt = run.get("run_attempt")
    require(type(attempt) is int and attempt > 0, "component: invalid run attempt")
    jobs = api("actions/runs/" + str(run_id) + "/attempts/" + str(attempt)
               + "/jobs?per_page=100")
    pr_number = historical["pull_request"]["number"] if event == "pull_request" else 51
    if event == "pull_request":
        live_record = json.loads(git("show", live_head + ":" + STATE_PATH.as_posix()))["pull_request"]
        require(live_record["number"] == pr_number, "component: PR record changed")
    receipt = validate_component_ci(plan, run, jobs, run_id=run_id, head=run_head, pr_number=pr_number)
    latest = api("actions/runs/" + str(run_id))
    require(latest.get("run_attempt") == attempt and latest.get("status") == "completed"
            and latest.get("conclusion") == "success" and latest.get("head_sha") == run_head,
            "component: CI attempt changed; recheck")
    require(refs() == (base, live_head), "component: live refs changed; recheck")
    return receipt


def require_public_release(state, roadmap):
    """Fail closed for full public Stable publication, not component merges or internal testing.

    Records are validated offline; the caller must still verify live GitHub
    checks, the actual candidate tree, signed artifacts and owner approval.
    """
    validate(state, roadmap)
    require(state["release_acceptance"]["status"] == "accepted",
            "public release: 100% full-project acceptance required")
    require(state["production_authorization"]["status"] == "granted",
            "public release: explicit owner production authorization required")
    require(state["active_work_item"] is None
            and all(row["status"] == "done" for row in state["work_items"])
            and all(row["state"] == "included_in_checkpoint" for row in state["partial_work"]),
            "public release: unfinished work or partial changes remain")
    catalog = state["ci_snapshot"]
    candidate = state["last_code_sha"]
    require(catalog["subject_sha"] == candidate and catalog["successful_jobs"] > 0
            and not any(catalog[key] for key in
                        ("failed_jobs", "cancelled_jobs", "pending_jobs")),
            "public release: successful CI for the exact integrated candidate required")
    evidence = {row["id"]: row for row in state["evidence"]}
    require(any(evidence[key]["kind"] == "ci" and evidence[key]["outcome"] == "passed"
                and evidence[key]["subject_sha"] == candidate
                and "QA-01" in evidence[key]["scope"]
                for key in catalog["evidence_ids"]),
            "public release: current successful CI evidence required")
    return candidate


def cell(value):
    return str(value).replace("|", "\\|").replace("\n", " ")


def release_progress(state):
    """Count recorded milestones; never average legacy estimates or infer an ETA."""
    def metric(rows, field, value):
        total = len(rows)
        done = sum(row[field] == value for row in rows)
        return {"done": done, "total": total,
                "remaining": total - done,
                "percent": round(100 * done / total, 2) if total else None}

    requirements = state["requirements"]
    work = state["work_items"]
    return {
        "as_of": state["updated_at"],
        "source_code_sha": state["source_code_sha"],
        "last_code_sha": state["last_code_sha"],
        "requirements": metric(requirements, "acceptance", "accepted"),
        "implementation_complete": metric(requirements, "implementation", "complete"),
        "verification_passed": metric(requirements, "verification", "passed"),
        "integration_merged_recorded": metric(requirements, "integration", "merged"),
        "legacy_unrevalidated": sum(row["implementation"] == "legacy_unrevalidated"
                                    for row in requirements),
        "work_items": metric(work, "status", "done"),
        "work_status": {status: sum(row["status"] == status for row in work)
                        for status in sorted(WORK_STATES)},
        "stages": metric(state["stages"], "status", "accepted"),
        "release_gates": metric(state["gates"], "status", "accepted"),
        "release_acceptance": state["release_acceptance"]["status"],
        "production_authorization": state["production_authorization"]["status"],
        "rust_puzzles": rust_puzzle_progress(state),
        "rust_source_coverage": rust_source_coverage(state),
        "rust_performance_baselines": rust_baseline_progress(state),
        "rolling_candidate": state.get("rolling_component"),
        "eta": None,
    }


def render(state, roadmap, *, detailed=False):
    count = sum(row["acceptance"] == "accepted" for row in state["requirements"])
    complete = state["release_acceptance"]["status"] == "accepted"
    lines = ["# Стан проєкту / Project status", "",
             "<!-- Generated by tools/project_state.py --render. Edit project_state.json and MASTER_ROADMAP.md. -->", "",
             "Вимоги: [MASTER_ROADMAP.md](MASTER_ROADMAP.md). Машинний стан: [project_state.json](project_state.json).", "",
             f"**Повністю прийняті вимоги: {count}/{len(REQUIREMENTS)} ({count / len(REQUIREMENTS):.1%}).**",
             "Це частка формального приймання, не відсоток написаного коду. Нуль прийнятих вимог не означає нуль реалізації.", "",
             f"**Повне приймання проєкту: {'підтверджене записами' if complete else 'не завершено'}.** "
             "Потрібні всі 47 вимог, S0–S7, P0–P4, інтеграція, актуальні докази та окреме release acceptance.",
             f"Production authorization: **{state['production_authorization']['status']}**. {state['production_authorization']['note']}", "",
             "Локальна перевірка підтверджує узгодженість записів, а не достовірність GitHub/CI чи роботу фізичного обладнання. "
             "Перед продовженням звірити живі refs, PR та Actions.", "",
             "## Контрольна точка", "",
             f"- Оновлено: `{state['updated_at']}`.",
             f"- Гілка роботи: `{state['work_branch']}`; канонічна інтеграція: `{state['canonical_branch']}`.",
             f"- Остання база коду продукту: `{state['last_code_sha']}`; інтегрована база: `{state['integrated_code_sha']}`. "
             "Пізніші checkpoint-коміти документації та інструментів передачі стану не змінюють цю базу.",
             f"- Перевірений вихідний кандидат: `{state['source_code_sha']}`.",
             f"- Digest критеріїв §1–8.1: `{roadmap.scope_digest}`.",
             f"- [PR #{state['pull_request']['number']}]({state['pull_request']['url']}): `{state['pull_request']['state']}`.", ""]
    progress = release_progress(state)
    def fraction(key):
        value = progress[key]
        return f"{value['done']}/{value['total']} ({value['percent']:.1f}%)" if value["total"] else "—"
    lines += ["## Прогрес Stable — облік, не прогноз", "",
              "| Показник | Виконано |", "|---|---:|",
              f"| Формальне приймання вимог | {fraction('requirements')} |",
              f"| Завершена реалізація (запис) | {fraction('implementation_complete')} |",
              f"| Підтверджена перевірка (запис) | {fraction('verification_passed')} |",
              f"| Інтегровані вимоги (історичний запис, не доказ main) | {fraction('integration_merged_recorded')} |",
              f"| Закриті обліковані робочі завдання | {fraction('work_items')} |",
              f"| Прийняті інженерні етапи | {fraction('stages')} |",
              f"| Прийняті релізні ворота | {fraction('release_gates')} |", "",
              f"Історичних непереоцінених вимог: {progress['legacy_unrevalidated']}. "
              f"Робочі завдання: review={progress['work_status']['review']}, "
              f"blocked={progress['work_status']['blocked']}, todo={progress['work_status']['todo']}, "
              f"in_progress={progress['work_status']['in_progress']}.",
              "Завдання мають різний обсяг; їх частка не є часткою готовності продукту. "
              "Загальний відсоток приймання — лише частка прийнятих вимог; "
              "дату релізу не оцінено без актуальної декомпозиції та виміряної швидкості.", ""]
    rust = progress["rust_puzzles"]
    lines += ["## Rust Puzzle Migration — 1 файл = 1%", "",
              f"- Кандидати: {rust['candidates']}; прийняті: {rust['accepted']}; у main: {rust['published']}; відкликані: {rust['revoked']}.",
              f"- Індекс перенесення: **{rust['migration_index_percent']}%**; індекс модернізації програми: **{rust['program_modernization_index_percent']}%**.",
              "Один унікальний вихідний файл, прийнятий на Rust і підтверджено опублікований у main, дає 1 пункт. "
              "Індекси обмежені 100%; фактичний лічильник файлів не обмежений. Це не формальна готовність релізу.", "",
              "| Puzzle | Source file | Status |", "|---|---|---|"]
    for row in state.get("rust_puzzles", []):
        lines.append(f"| {cell(row['id'])} | `{cell(row['source_path'])}` | {row['status']} |")
    lines += [""]
    coverage = progress["rust_source_coverage"]
    if coverage is not None:
        lines += ["## Rust — охоплення фіксованої бази Python", "",
                  f"- База: `{coverage['baseline_sha']}`; {coverage['total']} файлів.",
                  f"- Є Rust-кандидат (можливо частковий): **{coverage['candidate_or_better']}/{coverage['total']} ({coverage['candidate_or_better_percent']:.2f}%)**.",
                  f"- Повністю прийняті: **{coverage['accepted']}/{coverage['total']} ({coverage['accepted_percent']:.2f}%)**.",
                  f"- Опубліковані у main: **{coverage['published']}/{coverage['total']} ({coverage['published_percent']:.2f}%)**.",
                  "Це рівнозважений облік вихідних файлів, не оцінка обсягу роботи, готовності релізу чи повноти кандидата. Нові Rust-only функції не збільшують чисельник.", ""]
    lines += ["## Rust performance — вимірювання, не оцінка", "",
              "Python baseline; приріст Rust і загальний приріст IDE не виміряні цими записами. "
              "Python traced peak не включає native heap, RSS або VRAM.", ""]
    for baseline in progress["rust_performance_baselines"]:
        lines += [f"### {cell(baseline['puzzle'])} — `{baseline['source_sha'][:12]}`", "",
                  cell(baseline["environment"]), "",
                  "| Workload | Input B | p50 ms | p95 ms | CPU p50 ms | Python peak B |",
                  "|---|---:|---:|---:|---:|---:|"]
        for case in baseline["cases"]:
            lines.append(f"| {cell(case['case'])} | {case['input_bytes']} | "
                         f"{case['wall_p50_ns']/1e6:.3f} | {case['wall_p95_ns']/1e6:.3f} | "
                         f"{case['cpu_p50_ns']/1e6:.3f} | {case['python_traced_peak_bytes']} |")
        lines += [""]
    catalog = state["ci_snapshot"]
    lines += [f"CI snapshot `{catalog['subject_sha'][:12]}`: {catalog['successful_jobs']} successful, "
              f"{catalog['failed_jobs']} failed, {catalog['cancelled_jobs']} cancelled, {catalog['pending_jobs']} pending. "
              f"Observed `{catalog['observed_at']}`. {catalog['note']}", "",
              "## Продовження роботи", "",
              "| Work item | Стан | Scope | Наступна дія | Блокер |", "|---|---|---|---|---|"]
    for row in state["work_items"]:
        marker = " **active**" if row["id"] == state["active_work_item"] else ""
        action = row["next_action"] if detailed or marker else "See work_items in project_state.json"
        blocker = (row["blocker"] or "—") if detailed or marker else ("Recorded; see work_items" if row["blocker"] else "—")
        lines.append(f"| {cell(row['id'])}{marker} | {row['status']} | {cell(', '.join(row['scope']))} | {cell(action)} | {cell(blocker)} |")
    component = state.get("rolling_component")
    if component is not None:
        lines += ["", "### Rolling main candidate (not accepted)", "",
                  f"- ID: `{component['id']}`; main base: `{component['base']}`.",
                  f"- Candidate: `{component['candidate']}`; tree: `{component['tree']}`.",
                  f"- Scope: {component['scope']}",
                  "- Candidate verification and independent functional acceptance required before any main update."]
    lines += ["", "### Часткова / ще не опублікована робота", ""]
    for row in state["partial_work"]:
        if detailed or row["work_item"] == state["active_work_item"]:
            lines.append(f"- `{row['work_item']}` — `{row['state']}`: {', '.join('`'+p+'`' for p in row['paths'])}. {row['note']}")
        else:
            lines.append(f"- `{row['work_item']}` — `{row['state']}`: {len(row['paths'])} paths; see partial_work in project_state.json.")
    if not state["partial_work"]:
        lines.append("Не записана. Це не замінює перевірку `git status` у поточному checkout.")
    lines += ["", "## 47 вимог — стан і приблизна оцінка", "",
              "Назви, повні критерії та залишок — тільки в [MASTER_ROADMAP](MASTER_ROADMAP.md). "
              "Оцінки читаються звідти, не усереднюються й не зростають від кількості тестів. "
              "`legacy` = історичний стан, ще не переоцінений; `partial` = частково, не повне приймання.", "",
              "| ID | Roadmap estimate | Implementation | Verification | Integration | Acceptance |",
              "|---|---:|---|---|---|---|"]
    rows = {row["id"]: row for row in state["requirements"]}
    for identifier in REQUIREMENTS:
        row, source = rows[identifier], roadmap.requirements[identifier]
        lines.append("| " + " | ".join(cell(item).replace("legacy_unrevalidated", "legacy") for item in
                     (identifier, source["estimate"], row["implementation"], row["verification"],
                      row["integration"], row["acceptance"])) + " |")
    for title, key, source in (("Інженерні етапи S0–S7", "stages", roadmap.stages),
                                ("Релізні ворота P0–P4", "gates", roadmap.gates)):
        section = "§8.1" if key == "stages" else "§8"
        lines += ["", f"## {title}", "", "| ID | Стан | Canonical criteria |", "|---|---|---|"]
        for row in state[key]:
            lines.append(f"| {row['id']} | {row['status']} | [MASTER_ROADMAP {section}](MASTER_ROADMAP.md) |")
    lines += ["", "Історичні пакети roadmap (не додаються до знаменника вимог): " + ", ".join(f"`{item}`" for item in roadmap.packages) + ".", "",
              "## Докази та їхні межі", "",
              "`skips=null` означає, що точне число тут не зафіксоване; це не нуль. Успішний CI не є повним прийманням вимоги.", "",
              f"Повний журнал: {len(state['evidence'])} записів у [project_state.json](project_state.json). "
              "Детальний звіт без втрат: `python tools/project_state.py --details`.", ""]
    if detailed:
        lines += ["| Evidence | Subject SHA | Scope / platforms | Outcome / skips | Запис |", "|---|---|---|---|---|"]
        for row in state["evidence"]:
            lines.append(f"| [{row['id']}]({row['url']}) | `{row['subject_sha']}` | {cell(', '.join(row['scope']))}; {cell(', '.join(row['platforms']))} | {row['outcome']}; skips={row['skips'] if row['skips'] is not None else 'unknown'} | {cell(row['summary'])} |")
            for check in row.get("checks", []):
                lines.append(f"| ↳ {cell(check['name'])} | | {cell(check['platform'])} | tests={check.get('tests') if check.get('tests') is not None else 'unknown'}; skips={check.get('skips') if check.get('skips') is not None else 'unknown'} | |")
    claim = state["coordination"]["claim"]
    lines += ["", "## Спільна робота та захист від застарілого запису", "",
              "Claim: `docs/project_state.json#/coordination/claim`. Claim є advisory, не lock і не дозвіл на force push.",
              (f"Власник: `{claim['owner']}`; work item: `{claim['work_item']}`; expires: `{claim['expires_at']}`. "
               "Актуальність перевіряє `--resume`." if claim else "Активний advisory claim не записаний."), "",
              f"Збережений expected ref гілки роботи: `{state['coordination']['expected_ref']}`. Перед записом fetch/read "
              "живий ref і порівняти його зі спостереженим expected SHA. При розбіжності зупинити запис, перечитати стан "
              "і узгодити зміни. Публікувати лише fast-forward; жодних force push чи перезапису чужого результату. "
              "Прострочений claim не дозволяє втратити чужу роботу.", "",
              "```bash", "python tools/project_state.py --resume", "python tools/project_state.py --check",
              "# Після зміни стану або roadmap:", "python tools/project_state.py --render",
              "python tools/project_state.py --check", "```", "",
              "`--check` і `--resume` лише читають локальні файли. `--render` змінює тільки цей звіт. "
              "Жодна команда не запускає продукт, тести, мережу або GitHub mutations.", ""]
    return "\n".join(lines)


def check(root=None):
    root = Path(root) if root is not None else ROOT
    roadmap = read_roadmap(root / ROADMAP_PATH)
    state = validate(load_state(root / STATE_PATH), roadmap)
    expected = render(state, roadmap)
    try:
        actual = (root / STATUS_PATH).read_text(encoding="utf-8")
    except FileNotFoundError as exc:
        raise StateError("PROJECT_STATUS.md missing; run --render") from exc
    require(actual == expected, "PROJECT_STATUS.md is stale; run python tools/project_state.py --render")
    return state, roadmap


def resume(state, now=None):
    now = now or datetime.now(timezone.utc)
    active = next((row for row in state["work_items"] if row["id"] == state["active_work_item"]), None)
    claim = state["coordination"]["claim"]
    claim_text = "none recorded"
    if claim:
        expiry = timestamp(claim["expires_at"], "claim.expires_at")
        claim_text = f"{claim['owner']} / {claim['work_item']} — {'expired; inspect before taking over' if expiry <= now else 'unexpired; coordinate before overlapping work'} ({claim['expires_at']})"
    count = sum(row["acceptance"] == "accepted" for row in state["requirements"])
    return "\n".join([
        f"LOCAL SNAPSHOT {state['updated_at']} — recheck live GitHub refs, PR and CI before acting.",
        f"Work branch: {state['work_branch']}; canonical: {state['canonical_branch']}.",
        f"Product-code baseline (excluding later handoff/tooling checkpoints): {state['last_code_sha']}; integrated: {state['integrated_code_sha']}.",
        f"PR #{state['pull_request']['number']}: {state['pull_request']['state']} {state['pull_request']['url']}",
        (f"NEXT {active['id']} [{active['status']}]: {active['title']}" if active else "NEXT: none — all recorded work is done and release acceptance is recorded."),
        (f"Action: {active['next_action']}" if active else "Action: no new task is invented; production authorization remains separate."),
        f"Blocker: {active['blocker'] or 'none recorded'}" if active else "Blocker: none recorded for accepted scope",
        f"Partial work records: {len(state['partial_work'])}; inspect their paths plus actual git status.",
        f"Claim (advisory): {claim_text}",
        f"Expected work ref: {state['coordination']['expected_ref']}; fetch/read, compare, reconcile mismatch; never force-push.",
        f"Accepted requirements: {count}/47 ({count/47:.1%}); zero accepted does not mean zero implemented.",
        f"Release acceptance: {state['release_acceptance']['status']}; production authorization: {state['production_authorization']['status']}.",
    ])


def select_record(state, roadmap, collection, identifier):
    """Return one exact canonical record, never the whole ledger or a guessed match."""
    allowed = {"work_items", "evidence", "requirements", "stages", "gates", "rust_puzzles"}
    require(collection in allowed, "record: unknown collection")
    require(isinstance(identifier, str) and IDENTIFIER.fullmatch(identifier),
            "record: invalid identifier")
    matches = [row for row in state.get(collection, []) if row["id"] == identifier]
    require(len(matches) == 1, "record: unknown or ambiguous identifier")
    result = {"collection": collection, "id": identifier,
              "checkpoint": state["updated_at"], "code_sha": state["last_code_sha"],
              "record": matches[0]}
    if collection in {"requirements", "stages", "gates"}:
        result["criteria"] = getattr(roadmap, collection)[identifier]
    if collection == "work_items":
        result["partial_work"] = [row for row in state["partial_work"]
                                  if row["work_item"] == identifier]
        result["active"] = state["active_work_item"] == identifier
    return result



def select_work_context(state, roadmap, identifier):
    """Exact scoped handoff: no unrelated work or historical evidence payloads."""
    result = select_record(state, roadmap, "work_items", identifier)
    scope = set(result["record"]["scope"])
    result["scope_digest"] = roadmap.scope_digest
    result["criteria"] = {
        key: {item: value for item, value in getattr(roadmap, key).items() if item in scope}
        for key in ("requirements", "stages", "gates")
    }
    result["unmapped_scope"] = sorted(scope - set().union(*(set(v) for v in result["criteria"].values())))
    result["production_authorization"] = state["production_authorization"]["status"]
    result["release_acceptance"] = state["release_acceptance"]["status"]
    return result


def document_snapshot(root, document):
    """Read one bounded Markdown snapshot and index its actual headings."""
    repo_path(document, "document")
    require(document == "AGENTS.md" or
            (document.startswith("docs/") and document.endswith(".md")),
            "document: expected AGENTS.md or docs Markdown")
    root = Path(root).resolve()
    candidate = root / document
    resolved = candidate.resolve(strict=True)
    require(resolved == candidate and resolved.is_file(),
            "document: symlinks and nonregular files are not allowed")
    require(resolved.stat().st_size <= 2 * 1024 * 1024, "document: exceeds 2 MiB")
    raw = resolved.read_bytes()
    require(len(raw) <= 2 * 1024 * 1024, "document: exceeds 2 MiB")
    lines = raw.decode("utf-8").splitlines(keepends=True)
    headings = []
    fence = None
    for number, line in enumerate(lines, 1):
        value = line.rstrip("\r\n")
        opening = re.match(r"^ {0,3}(\x60{3,}|~{3,})(.*)$", value)
        if fence:
            if (opening and opening[1][0] == fence[0]
                    and len(opening[1]) >= len(fence) and not opening[2].strip()):
                fence = None
            continue
        if opening:
            fence = opening[1]
            continue
        match = re.match(r"^ {0,3}(#{1,6})[ \t]+(.+)$", value)
        if match:
            title = re.sub(r"[ \t]+#+[ \t]*$", "", match[2]).strip()
            if title:
                headings.append({"heading": title, "level": len(match[1]), "start": number})
    for index, heading in enumerate(headings):
        heading["end"] = headings[index + 1]["start"] - 1 if index + 1 < len(headings) else len(lines)
    return hashlib.sha256(raw).hexdigest(), lines, headings


def document_context(root, document, selector=None):
    """Return a heading index or one exact Markdown section, never a full archive."""
    digest, lines, headings = document_snapshot(root, document)
    result = {"document": document, "sha256": digest}
    if selector is None:
        result["sections"] = headings
    else:
        matches = [row for row in headings if row["heading"] == selector
                   or str(row["start"]) == selector]
        require(len(matches) == 1, "document: unknown or ambiguous heading; use --sections and exact line")
        section = matches[0]
        result["section"] = section
        result["content"] = "".join(lines[section["start"] - 1:section["end"]])
    return result


def duplicate_report(groups, *, kind, counts):
    """Bound the output; fingerprints describe candidates, not safe deletions."""
    repeated = [(digest, locations) for digest, locations in groups.items()
                if len(locations) > 1]
    repeated.sort(key=lambda pair: (-len(pair[1]), pair[0]))
    return {**counts, "kind": kind, "advisory_only": True,
            "duplicate_groups": len(repeated),
            "duplicate_occurrences": sum(len(locations) for _, locations in repeated),
            "groups": [{"sha256": digest, "occurrences": len(locations),
                        "locations": locations[:20]}
                       for digest, locations in repeated[:30]],
            "group_limit": 30, "location_limit": 20,
            "note": ("Exact fingerprints only; different contracts, scopes, callers, "
                     "legal notices and historical references may intentionally match. "
                     "No semantic equivalence, deletion or acceptance inferred.")}


def duplicate_document_bodies(root, documents):
    """Reuse the Markdown heading index; exclude short and heading-only matches."""
    require(1 <= len(documents) <= 16 and len(set(documents)) == len(documents),
            "duplicate documents: choose 1–16 distinct documents")
    groups = {}
    scanned = eligible = total_bytes = 0
    for document in sorted(documents):
        digest, lines, headings = document_snapshot(root, document)
        total_bytes += sum(len(line.encode("utf-8")) for line in lines)
        require(total_bytes <= 16 * 1024 * 1024, "duplicate documents: byte budget exceeded")
        for section in headings:
            scanned += 1
            body = "".join(lines[section["start"]:section["end"]])
            body = body.replace("\r\n", "\n").replace("\r", "\n").strip()
            if len(body) < 160:
                continue
            eligible += 1
            key = hashlib.sha256(body.encode("utf-8")).hexdigest()
            groups.setdefault(key, []).append({"document": document, "document_sha256": digest,
                                               **section})
    return duplicate_report(groups, kind="exact_markdown_section_bodies",
                            counts={"documents": len(documents), "sections_scanned": scanned,
                                    "eligible_sections": eligible, "minimum_body_characters": 160})


def duplicate_python_functions(root):
    """Read tracked Python files without importing or executing their code."""
    import ast
    from copy import copy

    root = Path(root).resolve()
    raw_paths = subprocess.check_output(["git", "-C", str(root), "ls-files", "--cached", "-z", "--", "*.py"])
    paths = sorted(set(part.decode("utf-8") for part in raw_paths.split(b"\0") if part))
    require(len(paths) <= 2000, "duplicate functions: file-count budget exceeded")
    groups = {}
    errors = []
    scanned = eligible = parsed_files = total_bytes = 0
    for path in paths:
        repo_path(path, "duplicate function source")
        candidate = root / path
        try:
            require(candidate.resolve(strict=True) == candidate and candidate.is_file(),
                    "Nonregular or linked Python source")
            require(candidate.stat().st_size <= 2 * 1024 * 1024,
                    "Python source size budget exceeded")
            raw = candidate.read_bytes()
            require(len(raw) <= 2 * 1024 * 1024, "Python source size budget exceeded")
            total_bytes += len(raw)
            require(total_bytes <= 64 * 1024 * 1024, "Static analysis byte budget exceeded")
            syntax = ast.parse(raw, filename=path, type_comments=True)
            digest = hashlib.sha256(raw).hexdigest()
            file_groups = []
            file_scanned = 0
            for node in ast.walk(syntax):
                if not isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                    continue
                file_scanned += 1
                if sum(1 for _ in ast.walk(node)) < 30:
                    continue
                # Ignore only the declaration name; preserve signatures, decorators,
                # nested code, async/sync distinction, literals and every AST field.
                normalized = copy(node)
                normalized.name = "__duplicate_candidate__"
                fingerprint = hashlib.sha256(ast.dump(normalized, include_attributes=False)
                                             .encode("utf-8")).hexdigest()
                file_groups.append((fingerprint, {"path": path, "source_sha256": digest,
                                                  "name": node.name, "start": node.lineno,
                                                  "end": node.end_lineno}))
            require(eligible + len(file_groups) <= 100000,
                    "Duplicate function count budget exceeded")
            for key, location in file_groups:
                groups.setdefault(key, []).append(location)
            scanned += file_scanned
            eligible += len(file_groups)
            parsed_files += 1
        except (SyntaxError, ValueError, TypeError, OSError, UnicodeError, RecursionError) as exc:
            errors.append({"path": path, "error_type": type(exc).__name__})
            if total_bytes > 64 * 1024 * 1024:
                break
    return duplicate_report(groups, kind="python_exact_ast_except_declaration_name",
                            counts={"tracked_files": len(paths), "parsed_files": parsed_files,
                                    "complete": parsed_files == len(paths),
                                    "functions_scanned": scanned, "eligible_functions": eligible,
                                    "minimum_ast_nodes": 30, "error_count": len(errors),
                                    "errors": errors[:20],
                                    "rust_function_analysis": "not_supported"})


def find_work(state, query):
    """Find candidate tasks without loading unrelated evidence into the output."""
    require(isinstance(query, str) and 0 < len(query) <= 240,
            "work search: query must contain 1–240 characters")
    terms = sorted(set(query.casefold().split()))
    require(0 < len(terms) <= 12, "work search: use 1–12 search terms")
    matches = []
    for row in state["work_items"]:
        fields = (row["id"], row["title"], " ".join(row["scope"]),
                  row["next_action"], row["blocker"])
        text = " ".join(fields).casefold()
        if not all(term in text for term in terms):
            continue
        primary = " ".join(fields[:3]).casefold()
        active = row["id"] == state["active_work_item"]
        score = sum(term in primary for term in terms)
        item = {"id": row["id"], "title": row["title"], "status": row["status"],
                "scope": row["scope"], "active": active}
        matches.append((not active, -score, row["id"], item))
    matches.sort(key=lambda match: match[:3])
    return {"query": query, "total": len(matches), "limit": 20,
            "results": [match[3] for match in matches[:20]],
            "note": "Discovery only; inspect work-context and applicable contracts before acting."}


def work_overlap(state, identifier):
    """Report recorded shared paths, not semantic duplicates or live file locks."""
    require(isinstance(identifier, str) and IDENTIFIER.fullmatch(identifier),
            "work overlap: invalid identifier")
    rows = index_rows(state["work_items"], "work overlap")
    require(identifier in rows, "work overlap: unknown work item")
    by_task = {key: set(row.get("affected_paths", [])) for key, row in rows.items()}
    for partial in state["partial_work"]:
        by_task[partial["work_item"]].update(partial["paths"])
    selected = by_task[identifier]
    overlaps = []
    for key, row in rows.items():
        if key == identifier or row["status"] == "done":
            continue
        shared = sorted(selected.intersection(by_task[key]))
        if shared:
            overlaps.append({"id": key, "status": row["status"],
                             "active": key == state["active_work_item"],
                             "shared_path_count": len(shared), "shared_paths": shared[:30],
                             "shared_scope": sorted(set(rows[identifier]["scope"]).intersection(row["scope"]))})
    overlaps.sort(key=lambda row: (not row["active"], -row["shared_path_count"], row["id"]))
    claim = state["coordination"]["claim"]
    team = state["coordination"].get("automation_team")
    return {"work_item": identifier, "recorded_path_count": len(selected),
            "overlap_count": len(overlaps), "overlaps": overlaps[:20],
            "unmapped_open_tasks": sorted(key for key, row in rows.items()
                                          if row["status"] != "done" and not by_task[key]),
            "claim_record_present": claim is not None,
            "team_registry_state": team.get("state") if isinstance(team, dict) else None,
            "advisory_only": True,
            "note": ("Recorded path intersections only; no duplicate-function verdict, live lease, "
                     "assignment, global lock or proof of disjoint changes. Missing paths are unknown. "
                     "Inspect actual refs, working trees, contracts and any current peer receipts.")}


def migration_context(root, source_path):
    """Select existing migration-plan routes and check the exact local preimage.

    This is a read-only navigation aid, not a parser, dispatch decision or parity
    verdict. Raw worktree bytes are compared without Git filters.
    """
    repo_path(source_path, "migration source")
    require(source_path.endswith(".py"), "migration source: expected Python path")
    root = Path(root).resolve()
    plan_path = root / "docs/NATIVE_MODULE_PLAN.json"
    require(plan_path.resolve(strict=True) == plan_path and plan_path.is_file(),
            "migration plan: expected regular repository file")
    raw = plan_path.read_bytes()
    require(len(raw) <= 2 * 1024 * 1024, "migration plan: exceeds 2 MiB")
    try:
        plan = json.loads(raw.decode("utf-8"), object_pairs_hook=_unique_object)
    except json.JSONDecodeError as exc:
        raise StateError("migration plan: invalid JSON") from exc
    inventory = plan["source_migration_map"]
    sources = inventory["sources"]
    require(inventory["inventory_count"] == len(sources),
            "migration plan: source inventory count mismatch")
    matches = [row for row in sources if row["source_path"] == source_path]
    require(len(matches) == 1, "migration source: unknown or ambiguous path")
    source = matches[0]
    sha(source["source_blob"], "migration source blob")
    module_ids = [source["primary_module"], *source["secondary_modules"]]
    modules = index_rows(plan["modules"], "migration modules")
    require(all(identifier in modules for identifier in module_ids),
            "migration source: unknown module")
    submodules = index_rows(inventory["submodules"], "migration submodules")
    require(source["submodule"] in submodules and
            submodules[source["submodule"]]["module"] == source["primary_module"],
            "migration source: invalid submodule")
    routes = [row for row in plan["migration_function_routes"]
              if row["source_path"] == source_path]

    def git(*args, data=None):
        return subprocess.check_output(["git", "-C", str(root), *args], input=data)

    head = git("rev-parse", "--verify", "HEAD").decode("ascii").strip()
    sha(head, "migration HEAD")
    entry = git("--literal-pathspecs", "ls-tree", "-z", head, "--", source_path)
    head_blob = None
    if entry:
        rows = entry.rstrip(b"\0").split(b"\0")
        require(len(rows) == 1, "migration source: ambiguous tracked path")
        metadata, name = rows[0].split(b"\t", 1)
        mode, kind, head_blob = metadata.decode("ascii").split()
        require(name.decode("utf-8") == source_path and kind == "blob"
                and mode in ("100644", "100755"),
                "migration source: expected regular tracked source")
        sha(head_blob, "migration HEAD blob")
    candidate = root / source_path
    worktree_blob = None
    if candidate.exists() or candidate.is_symlink():
        require(candidate.resolve(strict=True) == candidate and candidate.is_file(),
                "migration source: symlinks and nonregular files are not allowed")
        require(candidate.stat().st_size <= 2 * 1024 * 1024,
                "migration source: exceeds 2 MiB")
        content = candidate.read_bytes()
        require(len(content) <= 2 * 1024 * 1024, "migration source: exceeds 2 MiB")
        worktree_blob = git("hash-object", "--no-filters", "--stdin", data=content).decode("ascii").strip()
        sha(worktree_blob, "migration worktree blob")
    for route in routes:
        sha(route["source_blob"], "migration function route blob")
    return {
        "plan_sha256": hashlib.sha256(raw).hexdigest(),
        "inventory_baseline": inventory["baseline_commit"],
        "head": head, "head_blob": head_blob, "worktree_blob_raw": worktree_blob,
        "plan_matches_head": head_blob == source["source_blob"],
        "plan_matches_worktree_raw": worktree_blob == source["source_blob"],
        "source": source, "submodule": submodules[source["submodule"]],
        "modules": [modules[identifier] for identifier in dict.fromkeys(module_ids)],
        "function_routes": [
            {**route, "matches_head": route["source_blob"] == head_blob,
             "matches_worktree_raw": route["source_blob"] == worktree_blob}
            for route in routes],
        "note": ("Candidate routes only. Read actual Python/Rust code, callers and tests. "
                 "Missing or changed blobs require review; CRLF/filter differences may "
                 "make raw worktree bytes differ. No parity, acceptance or dispatch inferred."),
    }


def focused_test_plan(root, base):
    """Suggest early tests from the existing suite manifest and static imports.

    No tests run here. Dynamic loading, native calls, fixtures and behavior
    still require independent review and the existing full acceptance gates.
    """
    import ast

    sha(base, "test plan base")
    root = Path(root).resolve()

    def git(*args):
        return subprocess.check_output(["git", "-C", str(root), *args])

    def paths(raw):
        result = sorted(set(part.decode("utf-8") for part in raw.split(b"\0") if part))
        for path in result:
            repo_path(path, "test plan path")
        return result

    require(git("cat-file", "-t", base).strip() == b"commit", "test plan base: expected commit")
    head = git("rev-parse", "--verify", "HEAD").decode("ascii").strip()
    sha(head, "test plan HEAD")
    changed = paths(git("diff", "--no-ext-diff", "--no-renames", "--name-only", "-z", base, "--"))
    untracked = paths(git("ls-files", "--others", "--exclude-standard", "-z"))
    tracked = paths(git("ls-files", "--cached", "-z"))
    python_paths = [path for path in tracked if path.endswith(".py")]
    result = {"base": base, "head": head, "changed_paths": changed,
              "untracked_count": len(untracked), "candidate_tests": [],
              "candidate_groups": [], "full_suite_command": [sys.executable, "run_tests.py", "all", "-v"],
              "advisory_only": True, "full_acceptance_unchanged": True,
              "limitations": ("Static imports are not a complete dependency graph. Dynamic imports, "
                              "mock targets, external files, native ABI and behavior need independent review. "
                              "Never use this plan to skip mandatory tests or infer acceptance.")}
    reasons = []
    if untracked:
        reasons.append("Untracked files require review; no narrowing.")
    if any(path not in tracked or not path.endswith(".py")
           or path in {"run_tests.py", "main.py"} or path.endswith("/__init__.py")
           or path.endswith("/conftest.py") for path in changed):
        reasons.append("Deleted, non-Python, shared entrypoint or package-initialization change.")
    if not changed:
        reasons.append("No tracked changes detected; no inferred test coverage.")
    if len(python_paths) > 2000:
        reasons.append("Static analysis file-count budget exceeded.")
    if reasons:
        return {**result, "mode": "full_review", "reasons": reasons}

    parsed = {}
    total_bytes = 0
    try:
        for path in python_paths:
            candidate = root / path
            require(candidate.resolve(strict=True) == candidate and candidate.is_file(),
                    "Nonregular or linked Python source")
            require(candidate.stat().st_size <= 2 * 1024 * 1024, "Python source size budget exceeded")
            raw = candidate.read_bytes()
            total_bytes += len(raw)
            require(len(raw) <= 2 * 1024 * 1024 and total_bytes <= 64 * 1024 * 1024,
                    "Static analysis byte budget exceeded")
            parsed[path] = ast.parse(raw, filename=path)
        manifest = parsed.get("run_tests.py")
        require(manifest is not None, "Existing test suite manifest missing")
        assignments = [node.value for node in manifest.body if isinstance(node, ast.Assign)
                       and any(isinstance(target, ast.Name) and target.id == "GROUPS" for target in node.targets)]
        require(len(assignments) == 1, "Ambiguous test suite manifest")
        groups = ast.literal_eval(assignments[0])
        require(isinstance(groups, dict) and groups and
                all(isinstance(group, str) and isinstance(names, (tuple, list))
                    and all(isinstance(name, str) for name in names)
                    for group, names in groups.items()), "Invalid suite manifest")
        test_groups = {}
        for group, names in groups.items():
            for name in names:
                path = "tests/" + name
                repo_path(path, "suite module")
                require(path not in test_groups, "Duplicate suite module")
                test_groups[path] = group
        require(set(test_groups) == {path for path in python_paths if path.startswith("tests/")
                                    and Path(path).name.startswith("test_")},
                "Suite manifest does not cover tracked test modules")
    except (SyntaxError, ValueError, TypeError, OSError, UnicodeError, RecursionError) as exc:
        return {**result, "mode": "full_review",
                "reasons": [f"Static analysis or manifest unavailable ({type(exc).__name__})."]}

    modules = {}
    for path in python_paths:
        module = path[:-3].replace("/", ".")
        if module.endswith(".__init__"):
            module = module[:-9]
        modules.setdefault(module, set()).add(path)
        # unittest discovery also imports test modules by bare basename.
        if path.startswith("tests/"):
            modules.setdefault(Path(path).stem, set()).add(path)

    def resolve(name):
        found = set()
        while name:
            found.update(modules.get(name, ()))
            name = name.rpartition(".")[0]
        return found

    reverse = {}
    for path, syntax in parsed.items():
        package = path.rpartition("/")[0].replace("/", ".")
        dependencies = set()
        for node in ast.walk(syntax):
            if isinstance(node, ast.Import):
                for alias in node.names:
                    dependencies.update(resolve(alias.name))
            elif isinstance(node, ast.ImportFrom):
                prefix = node.module or ""
                if node.level:
                    parts = package.split(".") if package else []
                    if node.level > len(parts):
                        continue
                    prefix = ".".join(parts[:len(parts) - node.level + 1] + ([prefix] if prefix else []))
                dependencies.update(resolve(prefix))
                for alias in node.names:
                    if alias.name != "*":
                        dependencies.update(resolve(f"{prefix}.{alias.name}" if prefix else alias.name))
        for dependency in dependencies:
            reverse.setdefault(dependency, set()).add(path)

    affected = set(changed)
    pending = list(changed)
    while pending:
        for importer in reverse.get(pending.pop(), ()):
            if importer not in affected:
                affected.add(importer)
                pending.append(importer)
    selected = sorted(affected.intersection(test_groups))
    if not selected:
        return {**result, "mode": "full_review",
                "reasons": ["No static path to a declared test; inspect actual callers and run the full suite."]}
    return {**result, "mode": "focused_candidates", "candidate_tests": selected,
            "candidate_groups": sorted({test_groups[path] for path in selected}),
            "declared_test_modules": len(test_groups),
            "commands": [[sys.executable, "-m", "unittest", "discover", "-s",
                          str(Path(path).parent.as_posix()), "-p", Path(path).name, "-v"] for path in selected],
            "reasons": ["Changed tests and reverse transitive static import paths."]}


def context_json(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def context_delta(value, known_digest):
    """Conditional retrieval, not a cache of source or proof of inspection."""
    require(known_digest == "initial" or
            (isinstance(known_digest, str) and re.fullmatch(r"[0-9a-f]{64}", known_digest)),
            "context digest: expected initial or lowercase SHA-256")
    payload = context_json(value).encode("utf-8")
    digest = hashlib.sha256(payload).hexdigest()
    unchanged = known_digest == digest
    result = {"context_sha256": digest, "unchanged": unchanged,
              "payload_bytes": len(payload), "omitted_payload_bytes": len(payload) if unchanged else 0}
    if not unchanged:
        result["context"] = value
    return result


def context_metrics(root, state, roadmap, identifier):
    """Measure actual serialized context bytes, not estimated model tokens.

    Compare different scopes explicitly. The repeated retrieval comparison
    includes the full JSON envelope and one logical LF per response.
    No persistent cache, telemetry transmission or acceptance is created.
    """
    value = select_work_context(state, roadmap, identifier)
    initial = context_delta(value, "initial")
    hit = context_delta(value, initial["context_sha256"])

    def output_bytes(item):
        return len(context_json(item).encode("utf-8")) + 1

    plain_bytes = output_bytes(value)
    initial_bytes = output_bytes(initial)
    hit_bytes = output_bytes(hit)
    raw_state = (Path(root) / STATE_PATH).stat().st_size
    raw_roadmap = (Path(root) / ROADMAP_PATH).stat().st_size
    return {
        "work_item": identifier, "checkpoint": state["updated_at"],
        "scope_digest": roadmap.scope_digest,
        "context_sha256": initial["context_sha256"],
        "unit": "UTF-8 bytes (JSON responses include one LF)",
        "full_state_file_bytes": raw_state,
        "full_roadmap_file_bytes": raw_roadmap,
        "full_files_total_bytes": raw_state + raw_roadmap,
        "scoped_response_bytes": plain_bytes,
        "initial_conditional_response_bytes": initial_bytes,
        "unchanged_conditional_response_bytes": hit_bytes,
        "repeat_net_bytes_saved": plain_bytes - hit_bytes,
        "two_reads_plain_bytes": 2 * plain_bytes,
        "two_reads_conditional_bytes": initial_bytes + hit_bytes,
        "two_reads_net_bytes_saved": 2 * plain_bytes - initial_bytes - hit_bytes,
        "note": ("Full files and scoped context contain different information; their size "
                 "comparison is not equivalent coverage. Repeat savings require actually retained "
                 "unchanged context. Negative savings are possible for small responses. "
                 "No token, wall-clock, API cost or product performance claim."),
    }


def print_context(value, known_digest=None):
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    if known_digest is not None:
        value = context_delta(value, known_digest)
    print(context_json(value))


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_mutually_exclusive_group(required=True)
    actions.add_argument("--check", action="store_true")
    actions.add_argument("--render", action="store_true")
    actions.add_argument("--details", action="store_true", help="Print the complete historical dashboard without writing files")
    actions.add_argument("--record", nargs=2, metavar=("COLLECTION", "ID"),
                         help="Print one exact work_items/evidence/requirements/stages/gates/rust_puzzles record")
    actions.add_argument("--resume", action="store_true")
    actions.add_argument("--work-context", metavar="ID", help="Print one work item and its scoped canonical criteria")
    actions.add_argument("--context-metrics", metavar="ID", help="Measure exact context and repeat-response bytes")
    actions.add_argument("--find-work", metavar="QUERY", help="Find up to 20 task IDs by text or scope")
    actions.add_argument("--work-overlap", metavar="ID", help="Report recorded shared paths among unfinished work")
    actions.add_argument("--migration-context", metavar="PYTHON_PATH",
                         help="Print existing native migration routes and current source identities")
    actions.add_argument("--sections", metavar="DOCUMENT", help="List Markdown headings and exact line ranges")
    actions.add_argument("--section", nargs=2, metavar=("DOCUMENT", "HEADING_OR_LINE"),
                         help="Print one exact Markdown section with content digest")
    actions.add_argument("--check-public-release", action="store_true")
    actions.add_argument("--check-component", action="store_true")
    actions.add_argument("--check-component-ci", action="store_true")
    actions.add_argument("--progress", action="store_true")
    actions.add_argument("--test-plan", metavar="BASE_SHA",
                         help="Suggest focused Python tests against a full Git base SHA; never runs tests")
    actions.add_argument("--duplicate-docs", nargs="+", metavar="DOCUMENT",
                         help="Report exact substantial section-body matches in selected Markdown documents")
    actions.add_argument("--duplicate-functions", action="store_true",
                         help="Report exact AST function matches in tracked Python files; never modifies code")
    parser.add_argument("--if-digest", metavar="INITIAL_OR_SHA256",
                        help="Conditional context retrieval: initial or retained response digest")
    parser.add_argument("--expect-document-sha256", metavar="SHA256",
                        help="Reject section lookup if the document digest changed")
    parser.add_argument("--component-run", type=int)
    parser.add_argument("--component-base")
    parser.add_argument("--component-head")
    args = parser.parse_args(argv)
    try:
        if args.if_digest is not None:
            require(args.record or args.work_context or args.find_work or args.work_overlap
                    or args.migration_context or args.sections or args.section
                    or args.duplicate_docs or args.duplicate_functions,
                    "--if-digest requires a context retrieval action")
        if args.expect_document_sha256 is not None:
            require(args.section and re.fullmatch(r"[0-9a-f]{64}", args.expect_document_sha256),
                    "--expect-document-sha256 requires --section and a lowercase SHA-256")
        if args.duplicate_docs:
            print_context(duplicate_document_bodies(ROOT, args.duplicate_docs), args.if_digest)
        elif args.duplicate_functions:
            print_context(duplicate_python_functions(ROOT), args.if_digest)
        elif args.test_plan:
            print_context(focused_test_plan(ROOT, args.test_plan))
        elif args.progress:
            state, _roadmap = check()
            print(json.dumps(release_progress(state), ensure_ascii=True, sort_keys=True))
        elif args.record:
            state, roadmap = check()
            print_context(select_record(state, roadmap, *args.record), args.if_digest)
        elif args.context_metrics:
            state, roadmap = check()
            print_context(context_metrics(ROOT, state, roadmap, args.context_metrics))
        elif args.work_context:
            state, roadmap = check()
            print_context(select_work_context(state, roadmap, args.work_context), args.if_digest)
        elif args.find_work:
            state, _roadmap = check()
            print_context(find_work(state, args.find_work), args.if_digest)
        elif args.work_overlap:
            state, _roadmap = check()
            print_context(work_overlap(state, args.work_overlap), args.if_digest)
        elif args.migration_context:
            print_context(migration_context(ROOT, args.migration_context), args.if_digest)
        elif args.sections:
            print_context(document_context(ROOT, args.sections), args.if_digest)
        elif args.section:
            selected = document_context(ROOT, *args.section)
            if args.expect_document_sha256 is not None:
                require(selected["sha256"] == args.expect_document_sha256,
                        "document changed; retrieve the current heading index")
            print_context(selected, args.if_digest)
        elif args.details:
            state, roadmap = check()
            if hasattr(sys.stdout, "reconfigure"):
                sys.stdout.reconfigure(encoding="utf-8")
            print(render(state, roadmap, detailed=True), end="")
        elif args.check_component_ci:
            state, _roadmap = check()
            print(json.dumps(check_live_component_ci(ROOT, state.get("rolling_component"),
                                                     args.component_run),
                             ensure_ascii=True, sort_keys=True))
        elif args.check_component:
            state, _roadmap = check()
            plan = state.get("rolling_component")
            result = (check_component(ROOT, plan, base=args.component_base,
                                      head=args.component_head)
                      if plan is not None else {"candidate": None})
            print(json.dumps(result, ensure_ascii=True, sort_keys=True))
        elif args.check_public_release:
            state, roadmap = check()
            print(require_public_release(state, roadmap))
        elif args.check or args.resume:
            state, _roadmap = check()
            if args.resume and hasattr(sys.stdout, "reconfigure"):
                sys.stdout.reconfigure(encoding="utf-8")
            print(resume(state) if args.resume else "Project state OK: 47 requirements, 8 stages, 5 gates; generated dashboard is current.")
        else:
            roadmap = read_roadmap(ROOT / ROADMAP_PATH)
            state = validate(load_state(ROOT / STATE_PATH), roadmap)
            (ROOT / STATUS_PATH).write_text(render(state, roadmap), encoding="utf-8")
            print(f"Rendered {STATUS_PATH.as_posix()}")
        return 0
    except (StateError, OSError, TypeError, KeyError, AttributeError, subprocess.SubprocessError, UnicodeError) as exc:
        print(f"Project state ERROR: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
