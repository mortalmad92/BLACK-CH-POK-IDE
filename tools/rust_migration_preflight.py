"""Read-only migration preflight: prepare a typed Python puzzle for review.

No imports of the inspected module, execution, dependencies, network, or writes.
A candidate is not accepted Rust. Exported source is local stdout only.
"""
from __future__ import annotations

import argparse
import ast
import hashlib
import json
from pathlib import Path
import symtable

MAX_SOURCE = 1024 * 1024
MAX_FUNCTIONS = 128
BUILTINS = frozenset({"abs", "all", "any", "bool", "bytes", "enumerate", "float",
                      "int", "len", "list", "max", "min", "range", "reversed",
                      "str", "sum", "tuple", "zip", "None", "True", "False"})
DYNAMIC = (ast.AsyncFunctionDef, ast.Await, ast.Yield, ast.YieldFrom, ast.ClassDef,
           ast.Lambda, ast.Global, ast.Nonlocal, ast.Import, ast.ImportFrom,
           ast.With, ast.AsyncWith, ast.Try, ast.Raise, ast.Delete)


def inspect_source(raw: bytes, names: list[str], *, emit_source=False) -> dict:
    if len(raw) > MAX_SOURCE or not names or len(names) > MAX_FUNCTIONS:
        raise ValueError("bounded source and explicit function names required")
    source = raw.decode("utf-8-sig", errors="strict")
    module = ast.parse(source)
    symbols = symtable.symtable(source, "<migration>", "exec")
    definitions = {}
    duplicates = set()
    for node in module.body:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            if node.name in definitions:
                duplicates.add(node.name)
            definitions[node.name] = node
    # Module-level rebindings invalidate an otherwise static function name.
    for node in module.body:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            continue
        for child in ast.walk(node):
            if isinstance(child, ast.Name) and isinstance(child.ctx, (ast.Store, ast.Del)):
                if child.id in definitions:
                    duplicates.add(child.id)
            if isinstance(child, ast.alias):
                name = child.asname or child.name.split(".")[0]
                if name in definitions or child.name == "*":
                    duplicates.update(definitions if child.name == "*" else [name])
    tables = {}
    for table in symbols.get_children():
        if table.get_type() == "function":
            tables.setdefault(table.get_name(), []).append(table)
    selected = {}
    blockers = set()
    pending = list(dict.fromkeys(names))
    while pending:
        name = pending.pop()
        if name in selected:
            continue
        if len(selected) >= MAX_FUNCTIONS:
            raise ValueError("dependency closure too large")
        node = definitions.get(name)
        if not isinstance(node, ast.FunctionDef):
            blockers.add(f"{name}: missing synchronous top-level function")
            continue
        selected[name] = node
        if name in duplicates or len(tables.get(name, [])) != 1:
            blockers.add(f"{name}: ambiguous/rebound definition")
            continue
        args = node.args
        params = [*args.posonlyargs, *args.args, *args.kwonlyargs]
        if (node.decorator_list or args.vararg or args.kwarg or args.defaults
                or any(item is not None for item in args.kw_defaults)):
            blockers.add(f"{name}: decorators, defaults or variadic arguments require review")
        if node.returns is None or any(p.annotation is None for p in params):
            blockers.add(f"{name}: explicit parameter and return types required")
        for child in ast.walk(node):
            if isinstance(child, DYNAMIC) or (isinstance(child, ast.FunctionDef) and child is not node):
                blockers.add(f"{name}: unsupported {type(child).__name__}")
            # Attribute dispatch may hide Python SDK, filesystem or other
            # behavior; subscript and arithmetic still require semantic review.
            if isinstance(child, ast.Attribute):
                blockers.add(f"{name}: attribute dispatch requires manual review")
        table = tables[name][0]
        if table.get_children():
            blockers.add(f"{name}: nested scopes require manual review")
        # Include annotations (symtable may evaluate them at module scope).
        annotation_nodes = [p.annotation for p in params] + [node.returns]
        refs = {s.get_name() for s in table.get_symbols()
                if s.is_global() and s.is_referenced()}
        refs.update(child.id for ann in annotation_nodes if ann is not None
                    for child in ast.walk(ann) if isinstance(child, ast.Name))
        for ref in sorted(refs):
            if ref in definitions:
                if ref not in selected:
                    pending.append(ref)
            elif ref not in BUILTINS:
                blockers.add(f"{name}: external/global dependency {ref}")
            elif ref in symbols.get_identifiers() and (symbols.lookup(ref).is_assigned() or symbols.lookup(ref).is_imported()):
                blockers.add(f"{name}: shadowed builtin {ref}")
    ordered = sorted(selected.values(), key=lambda n: n.lineno)
    result = {
        "schema": 1,
        "source_sha256": hashlib.sha256(raw).hexdigest(),
        "requested": names,
        "functions": [{"name": n.name, "line": n.lineno, "end_line": n.end_lineno}
                      for n in ordered],
        "status": "manual_review" if blockers else "candidate_source_ready",
        "blockers": sorted(blockers),
        "next": ["review source and dependencies", "generate isolated Rust candidate",
                 "differential tests against original Python", "adapter benchmark",
                 "security, target-platform and packaging acceptance"],
        "accepted": False,
    }
    if emit_source and not blockers:
        result["candidate_source"] = "\n\n".join(
            ast.get_source_segment(source, n) or "" for n in ordered) + "\n"
    return result


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("file", type=Path)
    parser.add_argument("--function", action="append", required=True)
    parser.add_argument("--emit-source", action="store_true",
                        help="include reviewed candidate input in local JSON output")
    args = parser.parse_args(argv)
    with args.file.open("rb") as stream:
        raw = stream.read(MAX_SOURCE + 1)
    try:
        result = inspect_source(raw, args.function, emit_source=args.emit_source)
    except (ValueError, SyntaxError, UnicodeError) as exc:
        parser.error(str(exc))
    print(json.dumps(result, ensure_ascii=False, indent=2))
    return 0 if result["status"] == "candidate_source_ready" else 2


if __name__ == "__main__":
    raise SystemExit(main())
