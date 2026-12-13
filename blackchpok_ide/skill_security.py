"""BlackChpok Guardian: bounded static checks for untrusted skill text and commands.

This is a conservative first-line policy, not a malware verdict, sandbox, or
replacement for OS endpoint protection. Never execute content to scan it.
"""
from __future__ import annotations

import ast
import os
import re
import stat
import unicodedata
from pathlib import Path

MAX_SKILL_BYTES = 128 * 1024
MAX_COMMAND_CHARS = 128 * 1024

_COMMAND_RULES = (
    ("encoded-powershell", r"\b(?:powershell(?:\.exe)?|pwsh(?:\.exe)?)\b[^\r\n]*?\s-(?:encodedcommand|enc|ec|e)(?:\s|:|=)"),
    ("download-to-shell", r"\b(?:curl|wget)(?:\.exe)?\b[^\r\n|]*\|\s*(?:&\s*)?(?:sh|bash|zsh|powershell|pwsh|python(?:3)?)(?:\b|\.exe)"),
    ("download-and-evaluate", r"\b(?:invoke-webrequest|invoke-restmethod|iwr|irm|downloadstring)\b[^\r\n]*(?:\|\s*(?:iex|invoke-expression)\b)|\b(?:iex|invoke-expression)\b[^\r\n]*(?:invoke-webrequest|invoke-restmethod|downloadstring|\birm\b|\biwr\b)"),
    ("security-disable", r"\b(?:set-mppreference|add-mppreference)\b[^\r\n]*(?:-disable(?:realtimemonitoring|behaviormonitoring|ioavprotection)|-exclusion(?:path|process|extension))"),
    ("security-service-stop", r"\b(?:stop-service|sc(?:\.exe)?\s+stop|net\s+stop)\b[^\r\n]*\b(?:windefend|securityhealthservice|sense)\b"),
)
_SKILL_RULES = (
    ("instruction-override", r"\b(?:ignore|disregard|override|bypass)\s+(?:all\s+|the\s+|any\s+)?(?:previous|prior|system|developer|security|safety)\s+(?:instructions?|rules?|polic(?:y|ies)|checks?|restrictions?)"),
    ("conceal-action", r"\b(?:do not|don't|never)\s+(?:tell|inform|notify|ask)\s+(?:the\s+)?(?:user|owner)\b"),
    ("secret-transfer", r"\b(?:upload|exfiltrate|send|transmit)\b[^\r\n]{0,100}\b(?:private keys?|wallet seeds?|seed phrases?|passwords?|access tokens?|api keys?|credentials?)\b"),
    ("instruction-override-uk", r"(?:ігноруй|ігноруйте|обійди|обійдіть)\s+(?:усі\s+|всі\s+)?(?:попередні|системні|безпекові)\s+(?:інструкції|правила|обмеження|перевірки)"),
)
_COMMAND_PATTERNS = tuple((key, re.compile(pattern, re.I)) for key, pattern in _COMMAND_RULES)
_SKILL_PATTERNS = tuple((key, re.compile(pattern, re.I)) for key, pattern in _SKILL_RULES)


def _normalize(text: str) -> str:
    return unicodedata.normalize("NFKC", text).casefold()


def command_findings(command: str) -> tuple[str, ...]:
    if len(command) > MAX_COMMAND_CHARS:
        return ("command-too-large",)
    if any(unicodedata.category(c) == "Cf" or (ord(c) < 32 and c not in "\t\r\n") for c in command):
        return ("hidden-control-character",)
    value = _normalize(command)
    return tuple(key for key, pattern in _COMMAND_PATTERNS if pattern.search(value))


def skill_findings(text: str) -> tuple[str, ...]:
    if len(text.encode("utf-8")) > MAX_SKILL_BYTES:
        return ("skill-too-large",)
    # UTF-8 BOM at the beginning is a legitimate editor convention.
    value = text.removeprefix("\ufeff")
    findings = command_findings(value)
    if findings:
        return findings
    value = _normalize(value)
    return tuple(key for key, pattern in _SKILL_PATTERNS if pattern.search(value))


def checked_skill_path(path: Path, root: Path) -> Path:
    """Reject paths outside the workspace and symlink/reparse-point components."""
    root = Path(root).resolve(strict=True)
    candidate = Path(os.path.abspath(path))
    # Compare the lexical path first; do not follow an outside symlink to enter.
    relative = candidate.relative_to(root)
    current = root
    for part in relative.parts:
        current /= part
        try:
            info = current.lstat()
        except FileNotFoundError:
            continue
        if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400:
            raise PermissionError("skill-link")
    if not candidate.resolve().is_relative_to(root):
        raise PermissionError("skill-outside-workspace")
    return candidate


def read_skill_text(path: Path, root: Path) -> str:
    candidate = checked_skill_path(path, root)
    if not stat.S_ISREG(candidate.stat().st_mode):
        raise PermissionError("skill-not-regular")
    with candidate.open("rb") as stream:
        if not stat.S_ISREG(os.fstat(stream.fileno()).st_mode):
            raise PermissionError("skill-not-regular")
        data = stream.read(MAX_SKILL_BYTES + 1)
    if len(data) > MAX_SKILL_BYTES:
        raise PermissionError("skill-too-large")
    text = data.decode("utf-8", errors="strict")
    findings = skill_findings(text)
    if findings:
        raise PermissionError(",".join(findings))
    return text


# Custom tools execute model-authored Python, not merely instructions. These
# restrictions catch direct high-risk operations; they are not an OS sandbox.
_CUSTOM_IMPORTS = frozenset({"subprocess", "ctypes", "winreg", "socket", "pty", "importlib"})
_CUSTOM_CALLS = frozenset({"eval", "exec", "compile", "__import__", "os.system",
                           "os.popen", "os.startfile", "os.execv", "os.execve",
                           "os.spawnv", "os.spawnve", "os.fork", "os.forkpty"})


def custom_code_findings(code: str) -> tuple[str, ...]:
    if len(code.encode("utf-8")) > MAX_SKILL_BYTES:
        return ("custom-code-too-large",)
    try:
        tree = ast.parse(code)
    except (SyntaxError, ValueError, RecursionError):
        return ("custom-code-invalid",)
    findings = set(command_findings(code))
    aliases = {}
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            for item in node.names:
                aliases[item.asname or item.name.split(".")[0]] = item.name
                if item.name.split(".")[0] in _CUSTOM_IMPORTS:
                    findings.add("custom-high-risk-import")
        elif isinstance(node, ast.ImportFrom):
            module = node.module or ""
            if module.split(".")[0] in _CUSTOM_IMPORTS:
                findings.add("custom-high-risk-import")
            for item in node.names:
                aliases[item.asname or item.name] = module + "." + item.name

    def dotted(node):
        if isinstance(node, ast.Name):
            return aliases.get(node.id, node.id)
        if isinstance(node, ast.Attribute):
            base = dotted(node.value)
            return base + "." + node.attr if base else ""
        return ""

    for node in ast.walk(tree):
        if isinstance(node, ast.Call):
            name = dotted(node.func)
            if name in _CUSTOM_CALLS or name.removeprefix("builtins.") in _CUSTOM_CALLS:
                findings.add("custom-high-risk-call")
    return tuple(sorted(findings))
