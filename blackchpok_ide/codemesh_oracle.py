# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-14 validate typed candidate and reject Python keyword argument names.
"""Narrow independent functional oracle for pure integer expressions.

Only a deliberately small Python expression grammar is accepted. No eval,
exec, import, function calls, attribute access, loops or user-supplied tests.
Trusted contracts specify input vectors and expected integers before code
generation. Unsupported syntax is UNKNOWN, not PASS. This is a testnet
adapter for expression artifacts, not a general project correctness proof.
"""
from __future__ import annotations

import ast
import keyword
from dataclasses import asdict, dataclass
from hashlib import sha256

from .codemesh_protocol import commitment, identifier, integer
from .codemesh_verification import GateInput

MAX_INT = 2**31-1
MAX_SOURCE = 2048
MAX_NODES = 64
MAX_CASES = 128
MAX_ARGS = 8


class Unsupported(ValueError):
    pass


def _number(value):
    if type(value) is not int or not -MAX_INT<=value<=MAX_INT:
        raise Unsupported("Integer outside supported domain")
    return value


@dataclass(frozen=True)
class IntegerCase:
    args: tuple[int,...]
    expected: int

    def __post_init__(self):
        if type(self.args) is not tuple or len(self.args)>MAX_ARGS:
            raise ValueError("Invalid case arguments")
        for v in self.args:
            _number(v)
        _number(self.expected)


@dataclass(frozen=True)
class ExpressionContract:
    args: tuple[str,...]
    cases: tuple[IntegerCase,...]

    def __post_init__(self):
        if (type(self.args) is not tuple or not 1<=len(self.args)<=MAX_ARGS
                or any(type(name) is not str for name in self.args)
                or len(set(self.args))!=len(self.args)):
            raise ValueError("Invalid arguments")
        for name in self.args:
            identifier(name)
            if not name.isascii() or not name.isidentifier() or keyword.iskeyword(name):
                raise ValueError("Invalid expression variable")
        if (type(self.cases) is not tuple or not 1<=len(self.cases)<=MAX_CASES
                or any(type(c) is not IntegerCase or len(c.args)!=len(self.args) for c in self.cases)
                or len({c.args for c in self.cases})!=len(self.cases)):
            raise ValueError("Invalid independent test vectors")

    @property
    def implementation(self):
        return commitment("bounded-int-expression-oracle-v1",asdict(self))


def _interpret(node,values,depth=0):
    if depth>16:
        raise Unsupported("Expression depth exceeded")
    if type(node) is ast.Constant:
        return _number(node.value)
    if type(node) is ast.Name and node.id in values:
        return values[node.id]
    if type(node) is ast.UnaryOp and type(node.op) in (ast.UAdd,ast.USub):
        value=_interpret(node.operand,values,depth+1)
        return _number(value if type(node.op) is ast.UAdd else -value)
    if type(node) is ast.BinOp and type(node.op) in (
            ast.Add,ast.Sub,ast.Mult,ast.FloorDiv,ast.Mod):
        left=_interpret(node.left,values,depth+1)
        right=_interpret(node.right,values,depth+1)
        op=type(node.op)
        if op is ast.Add:
            return _number(left+right)
        if op is ast.Sub:
            return _number(left-right)
        if op is ast.Mult:
            return _number(left*right)
        if op is ast.FloorDiv:
            return _number(left//right)
        return _number(left%right)
    raise Unsupported("Unsupported expression")


class IntegerExpressionOracle:
    def __init__(self,contract):
        if type(contract) is not ExpressionContract:
            raise ValueError("Frozen local contract required")
        self.contract=contract

    @property
    def implementation(self):
        return self.contract.implementation

    def __call__(self,subject,context,stop):
        if (type(subject) is not GateInput or type(subject.body) is not bytes or stop() or
                not 1<=len(subject.body)<=MAX_SOURCE or
                sha256(subject.body).hexdigest()!=subject.artifact_digest):
            return "UNKNOWN"
        try:
            tree=ast.parse(subject.body.decode("utf-8"),mode="eval")
            if sum(1 for _ in ast.walk(tree))>MAX_NODES:
                return "UNKNOWN"
        except (SyntaxError,UnicodeError,ValueError,RecursionError,MemoryError):
            return "UNKNOWN"
        for case in self.contract.cases:
            if stop():
                return "UNKNOWN"
            try:
                actual=_interpret(tree.body,dict(zip(self.contract.args,case.args)))
            except Unsupported:
                return "UNKNOWN"
            except ZeroDivisionError:
                return "FAIL"
            if actual!=case.expected:
                return "FAIL"
        return "UNKNOWN" if stop() else "PASS"
