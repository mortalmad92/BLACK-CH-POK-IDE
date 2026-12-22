"""Mechanical reference-evidence gate; not proof of reading or parity.

For each coherent Rust change append one JSON object per line to
docs/BLACKCHPOK_REFERENCE_EVIDENCE.jsonl. No private content or credentials.

Required keys:
  base: full pre-change Git commit SHA
  paths: changed .rs paths (including removed/renamed paths)
  python: {repository-relative .py path: exact Git blob SHA}
  rust: {existing .rs path: exact pre-change Git blob SHA}
  new_feature_reason: nonempty only if no Python counterpart, with roadmap ID/reason
  gap: observable missing behavior and existing symbol/caller comparison
  checks: nonempty list of concrete test/role checks with honest result/status

The ledger records provenance, not acceptance or completion percentages.
CI verifies Git identities and coverage; independent review and executable
parity tests remain mandatory. A record cannot establish that code was read.
"""
import argparse
import json
import pathlib
import re
import subprocess
import sys

ARCHIVE = "docs/BLACKCHPOK_AGENT_RULES.md"
ARCHIVE_BLOB = "25ff70631f8082a9e51e400dd5d15f06cb93292e"
LEDGER = "docs/BLACKCHPOK_REFERENCE_EVIDENCE.jsonl"
OID = re.compile(r"[0-9a-f]{40}(?:[0-9a-f]{24})?\Z")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def git(*args):
    return subprocess.check_output(["git", "--literal-pathspecs", *args])


def blob(rev, path):
    raw = git("ls-tree", "-z", rev, "--", path)
    if not raw:
        return None
    rows = raw.rstrip(b"\0").split(b"\0")
    require(len(rows) == 1, "Not a single tracked file: " + path)
    meta, name = rows[0].split(b"\t", 1)
    mode, kind, oid = meta.decode("ascii").split()
    require(name.decode("utf-8") == path and kind == "blob"
            and mode in ("100644", "100755"), "Not a regular tracked file: " + path)
    return oid


def read(rev, path):
    oid = blob(rev, path)
    return git("cat-file", "blob", oid) if oid else b""


def valid_path(path, suffix):
    return (isinstance(path, str) and path.endswith(suffix)
            and not path.startswith("/") and "\\" not in path
            and not any(c in ("", ".", "..") for c in path.split("/"))
            and not any(ord(c) < 32 or ord(c) == 127 for c in path))


def changed_rust(base, head):
    return {p.decode("utf-8") for p in git("diff", "--no-renames", "--name-only",
            "-z", base, head, "--").split(b"\0") if p.endswith(b".rs")}


def nonempty(value):
    return isinstance(value, str) and bool(value.strip())


def check_policy(head):
    raw = read(head, "AGENTS.md")
    text = raw.decode("utf-8")
    require(0 < len(text.splitlines()) <= 100 and len(raw) <= 12000,
            "AGENTS.md exceeds the compact root policy budget")
    require(blob(head, ARCHIVE) == ARCHIVE_BLOB, "Original rules archive changed")
    require(blob(head, LEDGER) is not None, "Reference ledger missing")
    require(ARCHIVE in text and "Python first" in text and "blackchpok_" in text,
            "Mandatory root policy pointers missing")
    for path in re.findall(r"\]\(([^)\s#]+)(?:#[^)]*)?\)", text):
        if "://" not in path:
            require(blob(head, path) is not None, "Missing policy link: " + path)


def check_record(record, head):
    require(isinstance(record, dict), "Evidence must be an object")
    required = {"base", "paths", "python", "rust", "new_feature_reason", "gap", "checks"}
    require(set(record) == required, "Unexpected or missing evidence fields")
    base = record["base"]
    require(isinstance(base, str) and OID.fullmatch(base), "Full evidence base SHA required")
    require(git("rev-parse", "--verify", base + "^{commit}").decode().strip() == base,
            "Evidence base is not an exact commit")
    require(subprocess.run(["git", "merge-base", "--is-ancestor", base, head],
                           check=False).returncode == 0, "Evidence base not in candidate history")
    paths = record["paths"]
    require(isinstance(paths, list) and paths and all(valid_path(p, ".rs") for p in paths),
            "Invalid changed Rust paths")
    require(len(set(paths)) == len(paths), "Duplicate changed path")
    require(set(paths) <= changed_rust(base, head), "Evidence covers unchanged Rust path")
    require(nonempty(record["gap"]), "Observable gap and comparison required")
    checks = record["checks"]
    require(isinstance(checks, list) and checks and all(nonempty(c) for c in checks),
            "Concrete verification checks/status required")
    for key, ext in (("python", ".py"), ("rust", ".rs")):
        refs = record[key]
        require(isinstance(refs, dict), "Invalid " + key + " references")
        for path, oid in refs.items():
            require(valid_path(path, ext) and isinstance(oid, str) and OID.fullmatch(oid),
                    "Invalid reference path/blob")
            require(blob(base, path) == oid, "Reference blob mismatch: " + path)
    reason = record["new_feature_reason"]
    require(isinstance(reason, str), "Invalid new feature reason")
    require(bool(record["python"]) != bool(reason.strip()),
            "Provide Python references OR an explicit new-feature justification")
    for path in paths:
        if blob(base, path) is not None:
            require(path in record["rust"], "Existing Rust preimage not recorded: " + path)
    return set(paths)


def check_changes(base, head):
    old = read(base, LEDGER)
    new = read(head, LEDGER)
    require(not old or old.endswith(b"\n"), "Prior ledger missing final newline")
    require(new.startswith(old), "Reference ledger must be append-only")
    tail = new[len(old):]
    require(not tail or tail.endswith(b"\n"), "Incomplete evidence record")
    covered = set()
    for line in tail.splitlines():
        covered.update(check_record(json.loads(line), head))
    missing = changed_rust(base, head) - covered
    require(not missing, "Missing Python/Rust reference evidence for: " + ", ".join(sorted(missing)))
    print("Reference evidence coverage:", len(covered), "Rust paths; not semantic acceptance.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", default="")
    parser.add_argument("--head", default="HEAD")
    args = parser.parse_args()
    try:
        head = git("rev-parse", "--verify", args.head + "^{commit}").decode().strip()
        check_policy(head)
        if args.base:
            require(OID.fullmatch(args.base) and set(args.base) != {"0"}, "Valid change base required")
            check_changes(args.base, head)
        else:
            print("Policy structure only; no changeset base supplied.")
        print("Compact root and immutable full rules verified.")
    except (ValueError, OSError, subprocess.CalledProcessError) as exc:
        print("Agent rules gate:", exc, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
