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


def prefixed_rust_output(path):
    """Canonical new Rust source path; never move existing evidence."""
    path = Path(path)
    if path.suffix != ".rs" or not re.fullmatch(r"[A-Za-z0-9_]+", path.stem):
        raise ValueError("Expected a Rust source basename using letters, digits and underscores")
    return path if path.stem.startswith("blackchpok_") else path.with_name("blackchpok_" + path.name)


def function_ident(name):
    return "blackchpok_" + ident(name)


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
                return f"{function_ident(n.func.id)}(" + ", ".join(self.expr(x) for x in n.args) + ")"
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
        return "\n".join([f"pub fn {function_ident(n.name)}({params}) -> i64 {{",
                          *self.body(n.body, 1, {x.arg for x in args.args}), "}"])


def generate(raw, names):
    manifest = inspect_source(raw, names, emit_source=True)
    if manifest["status"] != "candidate_source_ready":
        raise ValueError("; ".join(manifest["blockers"]))
    nodes = ast.parse(manifest["candidate_source"]).body
    generator = Generator(n.name for n in nodes)
    source = "// Generated candidate by rust_migration_engine.py; review before integration.\n"
    source += "\n\n".join(generator.function(n) for n in nodes) + "\n"
    source += "\n" + "\n".join(f"pub use self::{function_ident(n.name)} as {ident(n.name)};" for n in nodes) + "\n"
    return source, manifest


def generate_expression_candidate(source):
    """Emit a narrow typed expression candidate without invoking Python or AI.

    This is not a general translator. The caller independently checks bounded
    arithmetic parity and rustc metadata before accepting even a draft.
    """
    if not isinstance(source, str) or len(source) > 4096:
        return None
    try:
        tree = ast.parse(source)
        nodes = tree.body[1:] if ast.get_docstring(tree) is not None else tree.body
        if len(nodes) != 1 or not isinstance(nodes[0], ast.FunctionDef):
            return None
        fn = nodes[0]
        args = fn.args
        body = fn.body[1:] if ast.get_docstring(fn) is not None else fn.body
        if (fn.decorator_list or args.posonlyargs or args.kwonlyargs or args.vararg
                or args.kwarg or args.defaults or len(args.args) > 3
                or len(body) != 1 or not isinstance(body[0], ast.Return)
                or not isinstance(fn.returns, ast.Name) or fn.returns.id != "int"
                or any(not isinstance(a.annotation, ast.Name) or a.annotation.id != "int"
                       for a in args.args)):
            return None
        names = {a.arg for a in args.args}
        if not all(re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", name)
                   for name in names | {fn.name}):
            return None
        expr = body[0].value
        if expr is None:
            return None
        children = list(ast.walk(expr))
        if len(children) > 64:
            return None
        for child in children:
            if isinstance(child, ast.Name):
                if child.id not in names:
                    return None
            elif isinstance(child, ast.Constant):
                if type(child.value) is not int or abs(child.value) > 2**31:
                    return None
            elif not isinstance(child, (ast.Load, ast.BinOp, ast.UnaryOp, ast.Add,
                                        ast.Sub, ast.Mult, ast.USub)):
                return None
        params = ", ".join(a.arg + ": i64" for a in args.args)
        return "pub fn " + fn.name + "(" + params + ") -> i64 { " + ast.unparse(expr) + " }"
    except (SyntaxError, ValueError, RecursionError, TypeError):
        return None


def formula_prompt(root):
    """Pin the actual Python oracles; never send unrelated source to inference."""
    import hashlib
    functions = []
    for module, name, digest in (
        ("layout", "clamp", "1033972456085c3a82ff7ce4ff7e2e3b1edfa8f6118ca1049449464a9a5632d3"),
        ("context_budget", "_snap_up", "5da37b08e9662944cc280c01b492446c0ca0490849f8cd794ec177569b0c1cc3"),
    ):
        path = root / "blackchpok_ide" / (module + ".py")
        tree = ast.parse(path.read_text(encoding="utf8"))
        fn, = [n for n in tree.body if isinstance(n, ast.FunctionDef)
               and n.name == "_python_" + name.lstrip("_")]
        fn.name = name
        if hashlib.sha256(ast.unparse(fn).encode()).hexdigest() != digest:
            raise ValueError("Python oracle changed; review the translation contract")
        fn.body = fn.body[1:]
        fn.name = name.lstrip("_")
        functions.append(ast.unparse(fn))
    return ("Translate both functions to integer expressions for a Rust generator. "
            "Return only a JSON object with keys clamp and snap_up, values are Python expression strings. "
            "Use only min, max, +, -, *, // and integer parameters. Omit int conversions. "
            "Use step as a positive parameter instead of CONTEXT_STEP. Keep the outer max(step, ...). "
            "For clamp simplify the redundant high assignment. No prose or markdown.\n"
            + "\n".join(functions))


def formula_source(reply):
    """Only proven expression trees can reach the host-owned Rust emitter."""
    if len(reply) > 1024:
        raise ValueError("Oversized plan")
    reply = reply.strip()
    if reply.startswith("```json\n") and reply.endswith("```"):
        reply = reply[8:-3]
    plan = json.loads(reply)
    if type(plan) is not dict or set(plan) != {"clamp", "snap_up"}:
        raise ValueError("Unexpected formula names")
    contracts = {
        "clamp": ("max(low, min(value, high))", "max(low, min(high, value))",
                  "max(low, min(value, high)) if high >= low else max(low, low)"),
        "snap_up": ("max(step, ((max(0, target) + step - 1) // step) * step)",
                    "max(step, ((max(target, 0) + step - 1) // step) * step)"),
    }

    def emit(node):
        if isinstance(node, ast.IfExp):
            return f"if high >= low {{ {emit(node.body)} }} else {{ {emit(node.orelse)} }}"
        if isinstance(node, ast.Name):
            return f"i128::from({node.id})"
        if isinstance(node, ast.Constant):
            return str(node.value)
        if isinstance(node, ast.Call):
            return f"i128::{node.func.id}({emit(node.args[0])}, {emit(node.args[1])})"
        op = {ast.Add: "+", ast.Sub: "-", ast.Mult: "*", ast.FloorDiv: "/"}[type(node.op)]
        return f"({emit(node.left)} {op} {emit(node.right)})"

    lines = ["// Generated from verified local integer expressions. No model text is executed."]
    for name, allowed in contracts.items():
        text = plan[name]
        if type(text) is not str or len(text) > 160 or not text.isascii():
            raise ValueError("Invalid expression")
        try:
            expr = ast.parse(text.strip(), mode="eval")
        except SyntaxError as exc:
            raise ValueError("Invalid formula syntax") from exc
        if ast.dump(expr) not in {ast.dump(ast.parse(s, mode="eval")) for s in allowed}:
            raise ValueError("Unproven expression: " + name)
        args = "value: i64, low: i64, high: i64" if name == "clamp" else "target: i64, step: i64"
        lines += [f'#[export_name = "chpok_{name}_v1"]', f'pub extern "C" fn blackchpok_{name}_v1({args}) -> i64 {{']
        if name == "snap_up":
            lines.append("    if step <= 0 { return 0; }")
        lines += [f"    let result = {emit(expr.body)};",
                  "    i64::try_from(result).unwrap_or(0)", "}"]
    lines += ["", "pub use self::blackchpok_clamp_v1 as chpok_clamp_v1;", "pub use self::blackchpok_snap_up_v1 as chpok_snap_up_v1;"]
    return "\n".join(lines) + "\n"


def install_formulas(root, reply, stopped):
    """Check deterministic output before exclusive publication. Never replace user files."""
    import itertools
    import os
    source = formula_source(reply)
    from blackchpok_ide.layout import _python_clamp
    from blackchpok_ide.context_budget import _python_snap_up, CONTEXT_STEP
    directory = root / "rust"
    if directory.resolve() != directory or directory.is_symlink():
        raise ValueError("Unexpected Rust output directory")
    dest = prefixed_rust_output(directory / "generated_local.rs")
    values = [-2**63, -1, 0, 1, 2047, 2048, 2049, 65535, 2**63-1]
    checks = [f"assert_eq!(chpok_clamp_v1({a},{b},{c}),{_python_clamp(a,b,c)});"
              for a,b,c in itertools.product(values, repeat=3)]
    for a in values:
        expected = _python_snap_up(a)
        checks.append(f"assert_eq!(chpok_snap_up_v1({a},{CONTEXT_STEP}),{expected if expected < 2**63 else 0});")
    with tempfile.TemporaryDirectory(dir=directory, prefix=".migration-") as tmp:
        path = Path(tmp) / "candidate.rs"
        exe = Path(tmp) / ("verify.exe" if os.name == "nt" else "verify")
        path.write_text(source + "fn main(){\n" + "\n".join(checks) + "\n}", encoding="utf8")
        subprocess.run(["rustc", "+1.85.1", "--edition=2021", str(path), "-o", str(exe)],
                       check=True, timeout=60, stdin=subprocess.DEVNULL,
                       env=dict(os.environ, RUSTUP_AUTO_INSTALL="0"))
        if stopped():
            raise InterruptedError("Migration stopped")
        subprocess.run([str(exe)], check=True, timeout=10, stdin=subprocess.DEVNULL)
        if stopped():
            raise InterruptedError("Migration stopped")
        path.write_bytes(source.encode())
        try:
            os.link(path, dest)
        except FileExistsError:
            if dest.is_symlink() or dest.read_text(encoding="utf8") != source:
                raise ValueError("Existing Rust module differs; preserving it")
        print(f"[Migration] {len(checks)} differential checks passed")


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
        args.output = prefixed_rust_output(args.output)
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
