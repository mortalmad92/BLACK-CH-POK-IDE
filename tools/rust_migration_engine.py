"""Local Python -> Rust candidate generator for a small typed integer subset.

Never imports or executes inspected Python. No network or dependencies.
Generated code is a candidate, not a semantic-equivalence certification.
"""
from __future__ import annotations

import argparse
import ast
import json
from pathlib import Path
import re
import subprocess
import tempfile

try:
    from .rust_migration_preflight import inspect_source, MAX_SOURCE
except ImportError:
    from rust_migration_preflight import inspect_source, MAX_SOURCE


def ident(name):
    if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", name):
        raise ValueError("unsupported identifier")
    # Prefix every name, including Rust keywords and Python builtins.
    return ("pypriv" if name.startswith("_") else "py_") + name


class Generator:
    def __init__(self, names):
        self.names = set(names)

    def expr(self, n):
        if isinstance(n, ast.Constant) and type(n.value) is int and -(2**63) < n.value < 2**63:
            return f"{n.value}i64"
        if isinstance(n, ast.Name):
            return ident(n.id)
        if isinstance(n, ast.BinOp) and type(n.op) in (ast.Add, ast.Sub, ast.Mult):
            op = {ast.Add: "checked_add", ast.Sub: "checked_sub", ast.Mult: "checked_mul"}[type(n.op)]
            return f"({self.expr(n.left)}).{op}({self.expr(n.right)}).expect(\"candidate integer overflow\")"
        if isinstance(n, ast.UnaryOp) and isinstance(n.op, ast.USub):
            return f"({self.expr(n.operand)}).checked_neg().expect(\"candidate integer overflow\")"
        if isinstance(n, ast.Compare) and len(n.ops) == 1:
            ops = {ast.Lt: "<", ast.LtE: "<=", ast.Gt: ">", ast.GtE: ">=", ast.Eq: "==", ast.NotEq: "!="}
            if type(n.ops[0]) in ops:
                return f"({self.expr(n.left)} {ops[type(n.ops[0])]} {self.expr(n.comparators[0])})"
        if isinstance(n, ast.BoolOp):
            op = " && " if isinstance(n.op, ast.And) else " || "
            return "(" + op.join(self.expr(x) for x in n.values) + ")"
        if isinstance(n, ast.IfExp):
            return f"(if {self.condition(n.test)} {{ {self.expr(n.body)} }} else {{ {self.expr(n.orelse)} }})"
        if isinstance(n, ast.Call) and isinstance(n.func, ast.Name) and not n.keywords:
            if n.func.id not in self.names and n.func.id not in self.params:
                if n.func.id in ("min", "max") and len(n.args) == 2:
                    return f"i64::{n.func.id}({self.expr(n.args[0])}, {self.expr(n.args[1])})"
                if (n.func.id == "int" and len(n.args) == 1 and isinstance(n.args[0], ast.Name)
                        and n.args[0].id in self.params):
                    return self.expr(n.args[0])
            if n.func.id == "abs" and len(n.args) == 1 and "abs" not in self.names:
                return f"({self.expr(n.args[0])}).checked_abs().expect(\"candidate integer overflow\")"
            if n.func.id in self.names:
                return f"{ident(n.func.id)}(" + ", ".join(self.expr(x) for x in n.args) + ")"
        if isinstance(n, ast.Tuple):
            return "(" + ", ".join(self.expr(x) for x in n.elts) + ("," if len(n.elts) == 1 else "") + ")"
        raise ValueError(f"unsupported expression: {type(n).__name__}")

    def condition(self, n):
        value = self.expr(n)
        if isinstance(n, (ast.Compare, ast.BoolOp)):
            return value[1:-1]
        return value

    def pattern(self, n):
        if isinstance(n, ast.Name):
            return ident(n.id)
        if isinstance(n, ast.Tuple):
            return "(" + ", ".join(self.pattern(x) for x in n.elts) + ("," if len(n.elts) == 1 else "") + ")"
        raise ValueError("unsupported assignment target")

    def body(self, nodes, depth, seen):
        result = []
        pad = "    " * depth
        for n in nodes:
            if isinstance(n, ast.Expr) and isinstance(n.value, ast.Constant) and isinstance(n.value.value, str):
                continue
            if isinstance(n, ast.Assign) and len(n.targets) == 1:
                target = n.targets[0]
                names = [x.id for x in ast.walk(target) if isinstance(x, ast.Name)]
                if len(names) != len(set(names)) or seen.intersection(names):
                    raise ValueError("reassignment requires manual review")
                result.append(f"{pad}let {self.pattern(target)} = {self.expr(n.value)};")
                seen.update(names)
            elif isinstance(n, ast.If):
                # A single conditional update of an existing integer can
                # shadow its old binding after evaluating both RHS scopes.
                if not n.orelse and len(n.body) == 1 and isinstance(n.body[0], ast.Assign):
                    update = n.body[0]
                    if len(update.targets) == 1 and isinstance(update.targets[0], ast.Name):
                        name = update.targets[0].id
                        if name in self.params:
                            var = ident(name)
                            result.append(f"{pad}let {var} = if {self.condition(n.test)} {{ "
                                          f"{self.expr(update.value)} }} else {{ {var} }};")
                            continue
                result.append(f"{pad}if {self.condition(n.test)} {{")
                result.extend(self.body(n.body, depth + 1, set(seen)))
                if n.orelse:
                    result.append(f"{pad}}} else {{")
                    result.extend(self.body(n.orelse, depth + 1, set(seen)))
                result.append(f"{pad}}}")
            elif isinstance(n, ast.Return) and n.value is not None:
                value = self.expr(n.value)
                if isinstance(n.value, (ast.IfExp, ast.Compare, ast.BoolOp)):
                    value = value[1:-1]
                result.append(f"{pad}return {value};")
            else:
                raise ValueError(f"unsupported statement: {type(n).__name__}")
        return result

    def function(self, n):
        args = n.args
        if args.posonlyargs or args.kwonlyargs or args.vararg or args.kwarg or args.defaults or n.decorator_list:
            raise ValueError("only simple positional signatures supported")
        if not all(isinstance(x.annotation, ast.Name) and x.annotation.id == "int" for x in args.args):
            raise ValueError("only int parameters supported")
        if not isinstance(n.returns, ast.Name) or n.returns.id != "int":
            raise ValueError("only int return supported")
        self.params = {x.arg for x in args.args}
        params = ", ".join(f"{ident(x.arg)}: i64" for x in args.args)
        return "\n".join([f"pub fn {ident(n.name)}({params}) -> i64 {{",
                          *self.body(n.body, 1, {x.arg for x in args.args}), "}"])


def generate(raw, names):
    manifest = inspect_source(raw, names, emit_source=True)
    if manifest["status"] != "candidate_source_ready":
        raise ValueError("; ".join(manifest["blockers"]))
    nodes = ast.parse(manifest["candidate_source"]).body
    generator = Generator(n.name for n in nodes)
    source = "// Generated candidate by rust_migration_engine.py; review before integration.\n"
    source += "\n\n".join(generator.function(n) for n in nodes) + "\n"
    return source, manifest


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("file", type=Path)
    parser.add_argument("--function", action="append", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--verify", action="store_true", help="compare with existing output without modifying it")
    parser.add_argument("--check", action="store_true", help="compile candidate in temporary directory using installed Rust 1.85.1")
    args = parser.parse_args(argv)
    try:
        with args.file.open("rb") as stream:
            source, manifest = generate(stream.read(MAX_SOURCE + 1), args.function)
        if args.check:
            with tempfile.TemporaryDirectory(prefix="chpok-rust-") as tmp:
                candidate = Path(tmp) / "candidate.rs"
                candidate.write_text(source, encoding="utf-8")
                subprocess.run(["rustc", "+1.85.1", "--edition=2021", "--crate-type=lib",
                                "--emit=metadata", "-o", str(Path(tmp) / "candidate.rmeta"), str(candidate)],
                               check=True, timeout=120)
        if args.verify:
            if args.output.read_text(encoding="utf-8") != source:
                raise ValueError("generated Rust differs from the checked-in candidate")
        else:
            with args.output.open("x", encoding="utf-8", newline="\n") as out:
                out.write(source)
    except (OSError, ValueError, SyntaxError, subprocess.SubprocessError) as exc:
        parser.exit(2, f"Migration candidate blocked: {exc}\n")
    print(json.dumps({"status": "candidate_generated", "source_sha256": manifest["source_sha256"],
                      "output": str(args.output), "verified_existing": args.verify, "compiled": args.check, "accepted": False}))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
