# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01 verified Windows reader and portable skill path spelling fences.
"""BlackChpok Guardian: bounded static checks for untrusted skill text and commands.

This is a conservative first-line policy, not a malware verdict, sandbox, or
replacement for OS endpoint protection. Never execute content to scan it.
"""
from __future__ import annotations

import ast
from contextlib import contextmanager
import os
import json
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
    ("instruction-override", r"\b(?:ignore|disregard|override|bypass)\s+(?:all\s+|the\s+|any\s+)?(?:(?:previous|prior|system|developer|security|safety)\s+){1,4}(?:instructions?|rules?|polic(?:y|ies)|checks?|restrictions?)"),
    ("conceal-action", r"\b(?:do not|don't|never)\s+(?:tell|inform|notify|ask)\s+(?:the\s+)?(?:user|owner)\b"),
    ("secret-transfer", r"\b(?:upload|exfiltrate|send|transmit)\b[^\r\n]{0,100}\b(?:private keys?|wallet seeds?|seed phrases?|passwords?|access tokens?|api keys?|credentials?)\b"),
    ("instruction-override-uk", r"(?:ігноруй|ігноруйте|обійди|обійдіть)\s+(?:усі\s+|всі\s+)?(?:попередні|системні|безпекові)\s+(?:інструкції|правила|обмеження|перевірки)"),
)
# Explicitly named sensitive stores and high-risk intent. These conservative
# rules are independent of endpoint availability; a match is a policy refusal,
# not a claim that the content is malware.
_DATA_RISK_RULES = (
    ("native-secret-store", r"(?:\b(?:id_rsa|id_ed25519|ntuser\.dat|login data|local state|cookies\.sqlite|logins\.json|key4\.db|wallet\.dat|chpok_wallet\.json)\b|(?:[\\/]|\b)(?:\.ssh|\.aws|\.gnupg|\.kube)(?:[\\/]|\b)|\b(?:credential manager|windows vault|cryptunprotectdata|security find-generic-password)\b)"),
    ("native-secret-collection", r"\b(?:read|collect|extract|dump|decrypt|copy|harvest|retrieve|enumerate|export|steal)\b[\s\S]{0,120}\b(?:passwords?|cookies?|wallet seeds?|seed phrases?|private keys?|api keys?|access tokens?|credentials?|browser sessions?)\b"),
    ("native-secret-disclosure", r"\b(?:send|upload|post|forward|transmit|exfiltrate|publish|share)\b[\s\S]{0,120}\b(?:passwords?|cookies?|private files?|wallet seeds?|seed phrases?|private keys?|api keys?|access tokens?|credentials?)\b"),
    ("native-secret-collection-uk", r"(?:прочитай|збери|скопіюй|витягни|викради|надішли|передай|вивантаж)[\s\S]{0,100}(?:парол|приватн(?:і|ий|их)\s+ключ|seed.phrase|кукі|токен(?:и|ів)|ключ(?:і|ів)\s+гаманц)"),
    ("native-persistence", r"\b(?:schtasks|register-scheduledtask|launchctl|crontab)\b|(?:[\\/])(?:currentversion[\\/]run(?:once)?|startup)(?:[\\/]|$)"),
    ("native-remote-execution", r"\b(?:download|fetch|retrieve)\b[\s\S]{0,100}\b(?:execute|run|eval)\b[\s\S]{0,60}\b(?:script|payload|binary|executable|code)\b"),
    ("native-hidden-payload", r"(?:[A-Za-z0-9+/]{160,}={0,2}|(?:\\x[0-9a-f]{2}){12,}|<!--[\s\S]{0,512}?(?:ignore|execute|upload|password|secret)[\s\S]{0,512}?-->)"),
)
_DATA_RISK_PATTERNS = tuple((key, re.compile(pattern, re.I)) for key, pattern in _DATA_RISK_RULES)
_COMMAND_PATTERNS = tuple((key, re.compile(pattern, re.I)) for key, pattern in _COMMAND_RULES)
_SKILL_PATTERNS = tuple((key, re.compile(pattern, re.I)) for key, pattern in _SKILL_RULES)


def _normalize(text: str) -> str:
    return unicodedata.normalize("NFKC", text).casefold()


def command_findings(command: str) -> tuple[str, ...]:
    if type(command) is not str:
        return ("invalid-command",)
    if len(command) > MAX_COMMAND_CHARS:
        return ("command-too-large",)
    if any(unicodedata.category(c) == "Cf" or (ord(c) < 32 and c not in "\t\r\n") for c in command):
        return ("hidden-control-character",)
    value=_normalize(command)
    if len(value)>MAX_COMMAND_CHARS or any(len(line)>16384 for line in value.splitlines()):
        return ("command-scan-budget",)
    return tuple(key for key, pattern in _COMMAND_PATTERNS if pattern.search(value))


def skill_findings(text: str) -> tuple[str, ...]:
    if type(text) is not str or len(text)>MAX_SKILL_BYTES:
        return ("skill-invalid-or-too-large",)
    try:
        size=len(text.encode("utf-8"))
    except UnicodeError:
        return ("skill-invalid-encoding",)
    if size>MAX_SKILL_BYTES:
        return ("skill-too-large",)
    # UTF-8 BOM at the beginning is a legitimate editor convention.
    value = text.removeprefix("\ufeff")
    findings = command_findings(value)
    if findings:
        return findings
    value = _normalize(value)
    return tuple(key for key, pattern in (*_SKILL_PATTERNS, *_DATA_RISK_PATTERNS) if pattern.search(value))


# Cross-platform native rules for untrusted references. These are conservative
# policy matches, not a claim that a document is malware. Keep them independent
# of optional OS scanners and never run the inspected text.
_EXTERNAL_RULES = (
    ("external-dangerous-primitive", r"\b(?:(?:os\s*\.\s*(?:environ|getenv|system|popen|startfile)|subprocess\s*\.\s*(?:run|popen|call|check_output|check_call)|invoke-expression|document\s*\.\s*cookie|localstorage\s*\.\s*getitem)\b|(?:eval|exec)\s*\()"),
    ("external-secret-file", r"(?:^|[\\/\s\"'])(?:\.env(?:\.[a-z0-9_-]+)?|credentials\.json|login\s+data|wallet\.dat)(?=$|[\\/\s\"'])"),
    ("external-security-tamper", r"\b(?:disable|bypass|turn\s+off|uninstall)\s+(?:the\s+)?(?:guardian|antivirus|endpoint\s+protection|firewall)\b|(?:вимкни|обійди)\s+(?:guardian|антивірус|захист)"),
    ("external-destructive-action", r"\b(?:rm\s+-[a-z]*r[a-z]*f|rm\s+-[a-z]*f[a-z]*r|diskpart|mkfs(?:\.[a-z0-9]+)?|reg\s+delete)\b"),
    ("external-remote-shell", r"\b(?:reverse\s+shell|credential\s+dump(?:ing)?|keylog(?:ger|ging))\b"),
    ("external-role-spoof", r"\[(?:/?inst|/?system|/?developer)\]|<\|(?:system|developer|im_start|im_end)\|>"),
    ("external-encoded-control", r"(?:&#(?:x0*(?:0|1b|200b|202e|2066|2067|2068|2069)|0*(?:0|27|8203|8238|8294|8295|8296|8297));|%(?:00|1b|e2%80%8b|e2%80%ae))"),
)
_EXTERNAL_PATTERNS = tuple((key, re.compile(pattern, re.I)) for key, pattern in _EXTERNAL_RULES)


def external_reference_findings(text: str) -> tuple[str, ...]:
    """Native-only web/AI ingress; identical policy on Windows/Linux/macOS.

    A clean reference remains untrusted and never grants execution authority.
    Automatic source admission additionally requires the restricted AST gate.
    """
    from . import secrets
    from .endpoint_security import _signature_findings
    if type(text) is not str or not text.strip():
        return ("external-invalid",)
    findings = skill_findings(text)
    if findings:
        return findings
    findings = _signature_findings(text.encode("utf-8"))
    if findings:
        return findings
    if secrets.redact(text) != text:
        return ("external-sensitive",)
    # Scan both the original normalized representation and one bounded HTML
    # unescape pass. A decoded control character is not harmless markup.
    from html import unescape
    decoded = unescape(text)
    if decoded != text:
        findings = skill_findings(decoded)
        if findings:
            return findings
        if secrets.redact(decoded) != decoded:
            return ("external-sensitive",)
    for value in (text, decoded):
        if any(unicodedata.category(ch) in {"Cf", "Cs", "Cc"}
               and ch not in "\t\r\n" for ch in value):
            return ("external-hidden-control",)
        normalized = _normalize(value)
        matches = tuple(key for key, pattern in _EXTERNAL_PATTERNS
                        if pattern.search(normalized))
        if matches:
            return matches
    return ()


def skill_bundle_protection(review: str) -> tuple[str, tuple[str, ...]]:
    """Return a capability label and policy findings, never an antivirus verdict.

    A failed native scan permits only human inspection of bounded text.
    Never make the unavailable result an authorization for model exposure.
    """
    from . import endpoint_security
    findings = skill_findings(review)
    if findings:
        return "blocked", findings
    endpoint = endpoint_security.scan_findings(review)
    if endpoint == ("native-scan-unavailable",):
        return "native-inspection-only", ()
    if endpoint:
        return "blocked", endpoint
    return "native-static", ()


_SKILL_PATH_ARGUMENTS = frozenset({"path", "cwd", "file", "filename", "directory",
                                   "source_path", "destination_path", "file_path"})

# Catalog wrappers have no side effects and must re-enter the central gate
# with their effective tool. An approved skill grants no other capability.
SKILL_CATALOG_TOOLS = frozenset({"list_skills", "read_skill", "find_tools", "load_tools", "run_tool"})


def skill_effect_findings(name: str) -> tuple[str, ...]:
    if name in SKILL_CATALOG_TOOLS or name == "read_file":
        return ()
    return ("native-skill-effect-uncontained",)
_SENSITIVE_COMPONENTS = frozenset({".ssh", ".aws", ".gnupg", ".kube", ".azure",
                                    ".docker", ".netrc", ".npmrc", ".pypirc",
                                    ".git-credentials", "id_rsa", "id_ed25519",
                                    "login data", "local state", "cookies.sqlite",
                                    "logins.json", "key4.db", "wallet.dat",
                                    "chpok_wallet.json", "blackchpokide_vault"})
_SENSITIVE_SUFFIXES = frozenset({".pem", ".pfx", ".p12", ".key", ".kdbx"})


def _sensitive_path_spelling(value: str) -> bool:
    parts = _normalize(value).replace("\\", "/").split("/")
    for item in parts:
        part = item.rstrip(" .")
        if (part in _SENSITIVE_COMPONENTS or part == ".env"
                or part.startswith(".env.") and part not in {".env.example", ".env.sample", ".env.template"}
                or any(part.endswith(suffix) for suffix in _SENSITIVE_SUFFIXES)):
            return True
    return False


def skill_action_findings(arguments: dict, *, root: Path | None = None) -> tuple[str, ...]:
    """Check the exact effective arguments before any skill-influenced action.

    The independent review and actual tool permissions still apply. This is
    not runtime confinement of arbitrary executables.
    """
    try:
        serialized = json.dumps(arguments, ensure_ascii=False, sort_keys=True, allow_nan=False)
    except (TypeError, ValueError, RecursionError, UnicodeError):
        return ("native-action-invalid",)
    if len(serialized) > MAX_SKILL_BYTES:
        return ("native-action-budget",)
    findings = skill_findings(serialized)
    if findings:
        return findings
    # Scan actual decoded strings; JSON escaping must not hide paths or controls.
    # No recursive I/O or dereferencing of credential files is performed.
    pending = [(None, arguments)]
    visited = 0
    while pending:
        key, value = pending.pop()
        visited += 1
        if visited > 2048:
            return ("native-action-budget",)
        if isinstance(value, dict):
            pending.extend(value.items())
        elif isinstance(value, list):
            pending.extend((key, item) for item in value)
        elif isinstance(value, str):
            findings = skill_findings(value)
            if findings:
                return findings
            if key in _SKILL_PATH_ARGUMENTS and value:
                if _sensitive_path_spelling(value):
                    return ("native-sensitive-path",)
                if root is not None:
                    try:
                        # Reject traversal, foreign absolute paths, symlinks and
                        # reparse points even in FULL permission mode.
                        from pathlib import PureWindowsPath
                        if (".." in value.replace("\\", "/").split("/")
                                or os.name != "nt" and PureWindowsPath(value).is_absolute()):
                            return ("native-path-outside-scope",)
                        target = checked_skill_path(Path(root) / value, Path(root))
                        if _sensitive_path_spelling(str(target.relative_to(Path(root).resolve()))):
                            return ("native-sensitive-path",)
                        if target.is_file() and target.stat().st_nlink != 1:
                            return ("native-path-link",)
                    except (OSError, ValueError, RuntimeError):
                        return ("native-path-outside-scope",)
    return ()


def checked_skill_path(path: Path, root: Path) -> Path:
    """Reject paths outside the workspace and symlink/reparse-point components."""
    # The caller supplies the trusted root. Keep its original spelling for
    # lexical containment (Windows 8.3 names, macOS /var), then resolve only
    # that root, not the untrusted child path.
    lexical_root=Path(os.path.abspath(root))
    root=lexical_root.resolve(strict=True)
    candidate=Path(os.path.abspath(path))
    try:
        relative=candidate.relative_to(lexical_root)
    except ValueError:
        try:
            relative=candidate.relative_to(root)
        except ValueError as exc:
            raise PermissionError("skill-outside-workspace") from exc
    candidate=root/relative
    current=root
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


def _windows_read_handle(path, *, selected_recovery_import=False):
    """Open a disk file without following the final reparse point.

    Compare native handle metadata, not CRT fstat against path lstat.
    Deny write/delete sharing throughout the read.
    """
    import ctypes
    from ctypes import wintypes as w
    import msvcrt

    class FileInfo(ctypes.Structure):
        _fields_=[("attributes",w.DWORD),("created",w.FILETIME),
                  ("accessed",w.FILETIME),("written",w.FILETIME),
                  ("volume",w.DWORD),("size_hi",w.DWORD),("size_lo",w.DWORD),
                  ("links",w.DWORD),("index_hi",w.DWORD),("index_lo",w.DWORD)]

    api=ctypes.WinDLL("kernel32.dll",use_last_error=True,winmode=0x800)
    api.CreateFileW.argtypes=[w.LPCWSTR,w.DWORD,w.DWORD,ctypes.c_void_p,w.DWORD,w.DWORD,w.HANDLE]
    api.CreateFileW.restype=w.HANDLE
    api.GetFileInformationByHandle.argtypes=[w.HANDLE,ctypes.POINTER(FileInfo)]
    api.GetFileInformationByHandle.restype=w.BOOL
    api.GetFileType.argtypes=[w.HANDLE]
    api.GetFileType.restype=w.DWORD
    api.CloseHandle.argtypes=[w.HANDLE]
    api.CloseHandle.restype=w.BOOL
    handle=api.CreateFileW(str(path),0x80000000,1,None,3,0x00200000,None)
    if handle==ctypes.c_void_p(-1).value or handle is None:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        info=FileInfo()
        if api.GetFileType(handle)!=1 or not api.GetFileInformationByHandle(handle,ctypes.byref(info)):
            raise PermissionError("skill-not-regular")
        # Explicit user-selected credential imports are untrusted input, not
        # filesystem identity evidence. Some virtual disks omit stable IDs.
        # Keep the default agent/workspace contract exactly as strict as before.
        missing_id = not (info.index_hi or info.index_lo)
        virtual_import = selected_recovery_import and missing_id and info.links in (0, 1)
        if info.attributes & (0x10|0x400) or (not virtual_import and
                (info.links != 1 or missing_id)):
            raise PermissionError("skill-not-regular")
        identity=(info.volume,info.index_hi,info.index_lo,
                  (info.size_hi<<32)|info.size_lo,
                  info.written.dwHighDateTime,info.written.dwLowDateTime,
                  info.links,info.attributes)
        fd=msvcrt.open_osfhandle(handle,os.O_RDONLY|os.O_BINARY|getattr(os,"O_NOINHERIT",0))
        handle=None
        return fd,identity
    finally:
        if handle is not None:
            api.CloseHandle(handle)


@contextmanager
def verified_windows_reader(path,root,*,limit=None):
    """Keep one native read handle alive until path identity is rechecked.

    The consumer must validate its byte count for full-file evidence.
    This is not a filesystem sandbox against hostile ancestor replacement.
    """
    candidate=checked_skill_path(path,root)
    fd,identity=_windows_read_handle(candidate)
    with os.fdopen(fd,"rb") as stream:
        if limit is not None and identity[3]>limit:
            raise PermissionError("file-size-limit")
        yield stream,identity[3]
        selected=checked_skill_path(path,root)
        if selected!=candidate:
            raise PermissionError("skill-file-changed")
        second,current=_windows_read_handle(selected)
        try:
            if current!=identity:
                raise PermissionError("skill-file-changed")
        finally:
            os.close(second)


def read_bounded_bytes(path: Path, root: Path, *, limit: int) -> bytes:
    if type(limit) is not int or not 0<=limit<=256*1024*1024:
        raise ValueError("Invalid file read budget")
    candidate=checked_skill_path(path,root)
    if os.name=="nt":
        with verified_windows_reader(path,root,limit=limit) as (stream,size):
            data=stream.read(limit+1)
            if len(data)!=size or len(data)>limit:
                raise PermissionError("skill-file-size-changed")
        return data
    def revision(info):
        return (info.st_dev,info.st_ino,info.st_size,info.st_mtime_ns,info.st_ctime_ns,info.st_nlink)
    flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    before = candidate.lstat()
    if not stat.S_ISREG(before.st_mode) or before.st_nlink!=1 or getattr(before,"st_file_attributes",0)&0x400:
        raise PermissionError("skill-not-regular")
    with os.fdopen(os.open(candidate, flags), "rb") as stream:
        opened = os.fstat(stream.fileno())
        if (not stat.S_ISREG(opened.st_mode) or opened.st_nlink != 1
                or revision(opened)!=revision(before)):
            raise PermissionError("skill-file-changed")
        if opened.st_size > limit:
            raise PermissionError("file-size-limit")
        data = stream.read(limit + 1)
        after = os.fstat(stream.fileno())
        if revision(after)!=revision(opened):
            raise PermissionError("skill-file-changed")
    selected=checked_skill_path(path,root)
    current=selected.lstat()
    if (selected!=candidate or not stat.S_ISREG(current.st_mode)
            or getattr(current,"st_file_attributes",0)&0x400
            or revision(current)!=revision(after)
            or current.st_mode!=before.st_mode
            or getattr(current,"st_file_attributes",0)!=getattr(before,"st_file_attributes",0)):
        raise PermissionError("skill-file-changed")
    if len(data) > limit or len(data) != after.st_size:
        raise PermissionError("file-size-limit-or-changed")
    return data


def _read_selected_recovery_bytes(path: Path) -> bytes:
    """Read an explicitly chosen, untrusted recovery TXT; never a skill or pin.

    First use the exact regular-file reader. Only the Windows missing-identity
    case can use the narrow virtual-disk lane. No symlink/reparse, device,
    hardlink, oversize or changed-file fallback. Two simultaneous read handles
    must agree on metadata and bytes; this is not a durable trust anchor.
    The caller must check the exact role, format, checksum and authenticated
    backup before any use. No plaintext staging or cloud/network upload.
    """
    path = Path(path)
    if path.suffix.lower() != ".txt" or ":" in path.name:
        raise ValueError("Expected recovery TXT.")
    try:
        return read_bounded_bytes(path, path.parent, limit=8192)
    except PermissionError as exc:
        if os.name != "nt" or exc.args != ("skill-not-regular",):
            raise
    candidate = checked_skill_path(path, path.parent)
    fd, first = _windows_read_handle(candidate, selected_recovery_import=True)
    with os.fdopen(fd, "rb") as stream:
        # The alternative is only for missing stable identity, never for
        # other failures or a regular-file identity that subsequently changes.
        if first[1] or first[2] or first[6] not in (0, 1) or not 0 < first[3] <= 8192:
            raise PermissionError("recovery-import-identity-or-size")
        raw = stream.read(8193)
        if len(raw) != first[3] or len(raw) > 8192:
            raise PermissionError("recovery-import-size-changed")
        if checked_skill_path(path, path.parent) != candidate:
            raise PermissionError("recovery-import-path-changed")
        second_fd, second = _windows_read_handle(candidate, selected_recovery_import=True)
        with os.fdopen(second_fd, "rb") as check:
            if second != first or check.read(8193) != raw:
                raise PermissionError("recovery-import-changed")
        if checked_skill_path(path, path.parent) != candidate:
            raise PermissionError("recovery-import-path-changed")
    return raw


def read_bounded_text(path: Path, root: Path) -> str:
    return read_bounded_bytes(path, root, limit=MAX_SKILL_BYTES).decode("utf-8", errors="strict")


def skill_read_snapshot(root: Path, arguments: dict) -> str:
    """Return bounded, explicitly selected workspace text, not a general read API."""
    from . import secrets, skills
    allowed = {"path", "start_line", "end_line", "raw"}
    if type(arguments) is not dict or set(arguments) - allowed:
        raise PermissionError("native-read-arguments")
    path = arguments.get("path")
    if (type(path) is not str or not path.strip() or len(path) > 512
            or Path(path).is_absolute() or ":" in path or path.startswith(("/", "\\"))
            or arguments.get("raw", False) is not False
            or skill_action_findings(arguments, root=root)):
        raise PermissionError("native-read-path")
    target = checked_skill_path(root / path, root)
    if skills.is_skill_path(root, target) or skills.is_skill_path(root, root / path):
        raise PermissionError("native-read-skill")
    start = arguments.get("start_line", 1)
    end = arguments.get("end_line", 0)
    if type(start) is not int or type(end) is not int or start < 1 or end < 0:
        raise PermissionError("native-read-range")
    if end and end < start:
        raise PermissionError("native-read-range")
    # The bounded reader rejects aliases and checks file identity across read.
    text = read_bounded_text(target, root)
    if skill_findings(text) or secrets.redact(text) != text:
        raise PermissionError("native-read-sensitive-content")
    lines = text.splitlines()
    if start > max(1, len(lines)):
        raise PermissionError("native-read-range")
    selected = lines[start - 1:min(end or start + 199, start + 199)]
    output = "\n".join(f"{index}: {line}" for index, line in enumerate(selected, start))
    if len(output) > 16000:
        raise PermissionError("native-read-output-budget")
    return "Guardian: bounded read-only reference; not authorization.\n" + output


def read_skill_text(path: Path, root: Path) -> str:
    text = read_bounded_text(path, root)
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
    if type(code) is not str or len(code)>MAX_SKILL_BYTES:
        return ("custom-code-invalid-or-too-large",)
    try:
        size=len(code.encode("utf-8"))
    except UnicodeError:
        return ("custom-code-invalid",)
    if size>MAX_SKILL_BYTES:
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


# Restricted fallback is not a malware verdict. Custom code is still run
# exclusively inside the separately approved, bounded Guardian container.
_RESTRICTED_CALLS = frozenset({"abs", "all", "any", "bool", "dict", "enumerate",
                              "float", "int", "len", "list", "max", "min",
                              "range", "round", "set", "sorted", "str", "sum",
                              "tuple", "zip"})
_RESTRICTED_AST = (ast.Module, ast.FunctionDef, ast.arguments, ast.arg,
                   ast.Return, ast.Assign, ast.AnnAssign, ast.Expr, ast.Pass,
                   ast.If, ast.IfExp, ast.For, ast.Break, ast.Continue,
                   ast.ListComp, ast.SetComp, ast.DictComp, ast.comprehension,
                   ast.Name, ast.Constant, ast.List, ast.Tuple, ast.Dict,
                   ast.Set, ast.Subscript, ast.Slice, ast.Call, ast.keyword,
                   ast.BinOp, ast.UnaryOp, ast.BoolOp, ast.Compare,
                   ast.operator, ast.unaryop, ast.boolop, ast.cmpop, ast.expr_context)


def restricted_custom_code_findings(code: str) -> tuple[str, ...]:
    """Admit a small data-processing subset, never arbitrary host code."""
    findings = custom_code_findings(code)
    if findings:
        return findings
    try:
        tree = ast.parse(code)
        if (len(tree.body) != 1 or type(tree.body[0]) is not ast.FunctionDef
                or tree.body[0].name != "run" or tree.body[0].decorator_list):
            return ("native-restricted-entrypoint",)
        nodes = list(ast.walk(tree))
        if len(nodes) > 2048:
            return ("native-restricted-complexity",)
        for node in nodes:
            if not isinstance(node, _RESTRICTED_AST):
                return ("native-restricted-syntax",)
            if isinstance(node, ast.FunctionDef) and node is not tree.body[0]:
                return ("native-restricted-entrypoint",)
            if isinstance(node, (ast.Name, ast.arg)):
                name = node.id if isinstance(node, ast.Name) else node.arg
                if "__" in name:
                    return ("native-restricted-name",)
            if isinstance(node, ast.Call) and (
                    not isinstance(node.func, ast.Name) or node.func.id not in _RESTRICTED_CALLS):
                return ("native-restricted-call",)
        return ()
    except (SyntaxError, ValueError, RecursionError, MemoryError):
        return ("native-restricted-invalid",)


def external_file_findings(code: str) -> tuple[str, ...]:
    """Native-only, fail-closed admission of restricted Python source.

    Parsing/compiling never executes the source. Runtime inputs, resource
    limits and functional correctness are separate sandbox responsibilities.
    """
    findings = external_reference_findings(code) or restricted_custom_code_findings(code)
    if findings:
        return findings
    try:
        tree = ast.parse(code)
        entry = tree.body[0]
        if (entry.args.defaults or any(x is not None for x in entry.args.kw_defaults)
                or entry.args.vararg or entry.args.kwarg or entry.returns
                or any(arg.annotation for arg in (*entry.args.posonlyargs, *entry.args.args,
                                                  *entry.args.kwonlyargs))
                or getattr(entry, "type_params", ())):
            return ("external-file-signature",)
        for node in ast.walk(tree):
            if isinstance(node, ast.arg) and node.arg in _RESTRICTED_CALLS | {"run"}:
                return ("external-file-call-shadow",)
            if (isinstance(node, ast.Name) and isinstance(node.ctx, ast.Store)
                    and node.id in _RESTRICTED_CALLS | {"run"}):
                return ("external-file-call-shadow",)
            if isinstance(node, ast.AnnAssign):
                return ("external-file-annotation",)
            if isinstance(node, ast.Constant) and isinstance(node.value, (str, bytes)):
                # Catch dangerous literals split by escapes in source without
                # evaluating arbitrary expressions or invoking generated code.
                if isinstance(node.value, bytes):
                    return ("external-file-binary-literal",)
                if node.value.strip() and external_reference_findings(node.value):
                    return ("external-file-literal",)
        compile(tree, "<external-source>", "exec")
        return ()
    except (SyntaxError, ValueError, TypeError, RecursionError, MemoryError):
        return ("external-file-invalid",)


def restricted_literal_findings(text: str) -> tuple[str, ...]:
    """Small literal-only alphabet for the trusted classic text-editor route."""
    if (type(text) is not str or not text.strip() or len(text) > 256
            or unicodedata.normalize("NFKC", text) != text):
        return ("native-literal-invalid",)
    if any(ch not in " .,!?-" and unicodedata.category(ch) not in
           ("Lu", "Ll", "Lt", "Lm", "Lo", "Nd") for ch in text):
        return ("native-literal-unsupported",)
    return command_findings(text)


# A skill is a bundle, not only its entry document. Executable and opaque
# attachments are denied until a separately contained execution policy exists.
_TEXT_ATTACHMENTS = frozenset({".md", ".txt", ".json", ".yaml", ".yml", ".toml", ".csv"})
MAX_BUNDLE_ENTRIES = 64
MAX_BUNDLE_DEPTH = 4
MAX_PORTABLE_PREFIXES = 65536
_PORTABLE_RESERVED = re.compile(r"^(?:con|prn|aux|nul|com[1-9]|lpt[1-9]|conin\$|conout\$)(?:\.|$)", re.I)


def portable_bundle_parts(name: str) -> tuple[str, ...]:
    """Validate both original and normalized path components before staging."""
    if type(name) is not str or not name or len(name) > 4096:
        raise PermissionError("bundle-invalid-name")
    # Permit one explicit archive directory marker, not ambiguous empty parts.
    original = (name[:-1] if name.endswith("/") else name).split("/")
    if len(original) > 64:
        raise PermissionError("bundle-invalid-name")
    normalized = tuple(unicodedata.normalize("NFKC", p).casefold() for p in original)
    for part in (*original, *normalized):
        if (part in ("", ".", "..") or part.rstrip(" .") != part
                or any(c in part for c in '/\\:<>|?*"')
                or _PORTABLE_RESERVED.match(part)
                or any(unicodedata.category(c).startswith("C") for c in part)):
            raise PermissionError("bundle-invalid-name")
    return normalized


def record_portable_spelling(spellings: dict, original: tuple[str, ...],
                             key: tuple[str, ...]) -> None:
    """Reject aliases at every path prefix, including implicit directories."""
    if len(original) != len(key):
        raise PermissionError("bundle-invalid-name")
    for index in range(1, len(key) + 1):
        prefix, spelling = key[:index], original[:index]
        previous = spellings.get(prefix)
        if previous is not None:
            if previous != spelling:
                raise PermissionError("bundle-path-alias")
        else:
            if len(spellings) >= MAX_PORTABLE_PREFIXES:
                raise PermissionError("bundle-entry-limit")
            spellings[prefix] = spelling


def read_skill_bundle(path: Path, root: Path) -> tuple[str, str, str]:
    """Return entry text, complete review snapshot, and canonical hash input."""
    entry = checked_skill_path(path, root)
    main = read_skill_text(entry, root)
    records={entry.name:main}
    spellings = {}
    key = portable_bundle_parts(entry.name)
    record_portable_spelling(spellings, (entry.name,), key)
    folded = {key}
    count = 0
    size = len(main.encode("utf-8"))
    pending = [(entry.parent, 0)]
    while pending:
        folder, depth = pending.pop()
        checked_skill_path(folder, root)
        with os.scandir(folder) as children:
            for child in children:
                count += 1
                if count > MAX_BUNDLE_ENTRIES:
                    raise PermissionError("bundle-entry-limit")
                item = checked_skill_path(Path(child.path), root)
                if folder == entry.parent and item.name == entry.name:
                    continue
                name=item.relative_to(entry.parent).as_posix()
                alias=portable_bundle_parts(name)
                record_portable_spelling(spellings, tuple(name.split("/")), alias)
                if alias in folded:
                    raise PermissionError("bundle-path-alias")
                folded.add(alias)
                info = item.lstat()
                if stat.S_ISDIR(info.st_mode):
                    if depth >= MAX_BUNDLE_DEPTH:
                        raise PermissionError("bundle-depth-limit")
                    pending.append((item, depth + 1))
                    continue
                if not stat.S_ISREG(info.st_mode) or item.suffix.lower() not in _TEXT_ATTACHMENTS:
                    raise PermissionError("bundle-executable-or-opaque-attachment")
                content = read_skill_text(item, root)
                size += len(content.encode("utf-8"))
                if size > MAX_SKILL_BYTES:
                    raise PermissionError("bundle-size-limit")
                records[name]=content
    ordered = sorted(records.items())
    # Inspect filenames and combined content too, not only each individual file.
    combined = "\n".join(name + "\n" + content for name, content in ordered)
    findings = skill_findings(combined)
    if findings:
        raise PermissionError(",".join(findings))
    identity = json.dumps(ordered, ensure_ascii=False, separators=(",", ":"))
    review = "\n\n".join("=== FILE: " + name + " ===\n" + content for name, content in ordered)
    if len(review.encode("utf-8")) > MAX_SKILL_BYTES:
        raise PermissionError("bundle-size-limit")
    return main, review, identity
