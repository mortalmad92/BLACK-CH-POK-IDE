# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01 bound npm snapshots and shrinkwrap; MCP review binds launch values and directory identity.
"""Preflight for shell commands and detected development servers.

Inspect the actual command and selected local launch inputs without executing
them. This is not dependency scanning, a shell parser or OS containment.
"""
from __future__ import annotations

import hashlib
import json
import logging
import os
import re
from dataclasses import dataclass
from pathlib import Path

from . import endpoint_security, skill_security

LOG = logging.getLogger("blackchpok.guardian")
from collections import deque
from threading import Lock
from time import time

_EVENTS = deque(maxlen=200)
_EVENT_LOCK = Lock()


def recent_blocks() -> tuple[tuple[float, str, tuple[str, ...]], ...]:
    """Bounded session-only history; no command text or workspace paths."""
    with _EVENT_LOCK:
        return tuple(_EVENTS)



def record_block(surface: str, findings: tuple[str, ...]) -> None:
    # Call sites supply only fixed surface and rule identifiers, never input.
    with _EVENT_LOCK:
        _EVENTS.append((time(), surface, tuple(findings)))
    LOG.warning("Guardian blocked surface=%s rules=%s", surface, ",".join(findings))


def text_findings(text: str) -> tuple[str, ...]:
    return skill_security.command_findings(text) or endpoint_security.scan_findings(text)


def _unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON key")
        result[key] = value
    return result


def npm_findings(root: Path, *, manifest_text: str | None = None) -> tuple[str, ...]:
    try:
        source = (skill_security.read_bounded_text(root / "package.json", root)
                  if manifest_text is None else manifest_text)
        if type(source) is not str or len(source.encode("utf-8")) > skill_security.MAX_SKILL_BYTES:
            return ("npm-manifest-unavailable",)
        from .guardian_npm import _reject_constant
        data = json.loads(source, object_pairs_hook=_unique_object, parse_constant=_reject_constant)
        if not isinstance(data, dict):
            return ("npm-invalid-manifest",)
        scripts = data.get("scripts", {})
        if not isinstance(scripts, dict) or len(scripts) > 256:
            return ("npm-invalid-scripts",)
        # Scan all root scripts, including pre/post lifecycle hooks. npm may
        # execute them implicitly; do not trust the detected script name alone.
        for name, script in scripts.items():
            if not isinstance(script, str):
                return ("npm-invalid-script",)
            if text_findings(script):
                return ("npm-script-blocked",)
        from .guardian_npm import lock_findings
        return lock_findings(root, data)
    except (OSError, ValueError, UnicodeError, RuntimeError):
        return ("npm-manifest-unavailable",)
    return ()


def npm_execution_findings(root: Path) -> tuple[str, ...]:
    """Require a fresh installed-file audit for managed dependency launches."""
    try:
        root = root.resolve(strict=True)
        # npm configuration can alter script execution and module resolution.
        # Project configuration is untrusted until a dedicated policy exists.
        config = root / ".npmrc"
        if config.exists() or config.is_symlink():
            return ("npm-project-config-review-required",)
        lock = root / "package-lock.json"
        shrinkwrap = root / "npm-shrinkwrap.json"
        modules = root / "node_modules"

        def config_changed():
            return (config.exists() or config.is_symlink()
                    or shrinkwrap.exists() or shrinkwrap.is_symlink())
        manifest_text = skill_security.read_bounded_text(root / "package.json", root)
        findings = npm_findings(root, manifest_text=manifest_text)
        if findings:
            return findings
        manifest = json.loads(manifest_text, object_pairs_hook=_unique_object)
        from .guardian_npm import lock_findings
        if not lock.exists() and not lock.is_symlink():
            findings = lock_findings(root, manifest)
            if findings:
                return findings
            if modules.exists() or modules.is_symlink():
                return ("npm-installed-unlocked-tree",)
            if (config_changed() or lock.exists() or lock.is_symlink()
                    or modules.exists() or modules.is_symlink()
                    or skill_security.read_bounded_text(root / "package.json", root) != manifest_text):
                return ("npm-launch-input-changed",)
            return ()
        lock_text = skill_security.read_bounded_text(lock, root)
        findings = lock_findings(root, manifest, lock_text=lock_text)
        if findings:
            return findings
        data = json.loads(lock_text, object_pairs_hook=_unique_object)
        packages = data["packages"]
        if set(packages) == {""} and not modules.exists() and not modules.is_symlink():
            if (config_changed() or modules.exists() or modules.is_symlink()
                    or skill_security.read_bounded_text(root / "package.json", root) != manifest_text
                    or skill_security.read_bounded_text(lock, root) != lock_text):
                return ("npm-launch-input-changed",)
            return ()
        from .guardian_npm_artifacts import audit
        result = audit(root, verify_installed=True)
        if (config_changed()
                or skill_security.read_bounded_text(root / "package.json", root) != manifest_text
                or skill_security.read_bounded_text(lock, root) != lock_text):
            return ("npm-launch-input-changed",)
        return () if result.ok and result.reason == "npm-installed-files-reviewed" else (
            result.reason if not result.ok else "npm-installed-review-required",
        )
    except (OSError, ValueError, UnicodeError, RuntimeError, KeyError, TypeError):
        return ("npm-installed-review-unavailable",)


def managed_findings(command: tuple[str, ...], root: Path, *, kind: str,
                     entry: str = "") -> tuple[str, ...]:
    findings = text_findings(" ".join(command))
    if findings:
        return findings
    if kind == "node":
        return npm_execution_findings(root)
    if entry:
        try:
            source = skill_security.read_bounded_text(root / entry, root)
        except (OSError, ValueError, UnicodeError, RuntimeError):
            return ("launch-entry-unavailable",)
        if text_findings(source.removeprefix("\ufeff")):
            return ("launch-entry-blocked",)
    elif kind == "python":
        return ("launch-entry-unavailable",)
    return ()


# Workspace MCP starts only a specifically reviewed native executable.
# This is a file identity check, not a publisher signature or a sandbox.
MAX_MCP_EXECUTABLE = 64 * 1024 * 1024


@dataclass(frozen=True)
class McpLaunchInput:
    path: Path
    root: Path
    sha256: str
    scan: bool = False


@dataclass(frozen=True)
class McpExecutable:
    path: Path
    sha256: str
    root: Path
    cwd: Path
    root_identity: tuple[int, int]
    cwd_identity: tuple[int, int]
    launch_digest: str
    inputs: tuple[McpLaunchInput, ...] = ()


def _mcp_directory_identity(path: Path, root: Path) -> tuple[int, int]:
    import stat
    if (not path.is_absolute() or root.resolve(strict=True) != root
            or skill_security.checked_skill_path(path, root) != path
            or path.resolve(strict=True) != path):
        raise PermissionError("mcp-launch-directory-changed")
    info = path.lstat()
    if (not stat.S_ISDIR(info.st_mode) or stat.S_ISLNK(info.st_mode)
            or getattr(info, "st_file_attributes", 0) & 0x400
            or not info.st_ino):
        raise PermissionError("mcp-launch-directory-unavailable")
    return (info.st_dev, info.st_ino)


def _mcp_launch_digest(command: str, args: tuple[str, ...], env: dict,
                       cwd: str, source: str, source_sha256: str = "") -> str:
    # Internal binding only: never display or log the digest of env values.
    payload = json.dumps([command, list(args), env, cwd, source, source_sha256],
                         sort_keys=True, ensure_ascii=True, allow_nan=False)
    return hashlib.sha256(payload.encode("ascii")).hexdigest()


def mcp_review_matches(review: McpExecutable, root: Path, command: str,
                       args: tuple[str, ...], env: dict, cwd: str, source: str, *,
                       source_sha256: str = "") -> bool:
    return (review.root == root and review.launch_digest ==
            _mcp_launch_digest(command, args, env, cwd, source, source_sha256)
            and (not source_sha256 or (review.inputs and not review.inputs[0].scan
                                      and review.inputs[0].sha256 == source_sha256)))


def _mcp_executable_bytes(path: Path) -> bytes:
    if not path.is_absolute() or path.resolve(strict=True) != path:
        raise PermissionError("mcp-executable-path-changed")
    data = skill_security.read_bounded_bytes(path, path.parent, limit=MAX_MCP_EXECUTABLE)
    if os.name == "nt":
        valid = path.suffix.lower() == ".exe" and data.startswith(b"MZ")
    else:
        valid = os.access(path, os.X_OK) and data[:4] in {
            b"\x7fELF", b"\xfe\xed\xfa\xce", b"\xce\xfa\xed\xfe",
            b"\xfe\xed\xfa\xcf", b"\xcf\xfa\xed\xfe",
            b"\xca\xfe\xba\xbe", b"\xbe\xba\xfe\xca",
            b"\xca\xfe\xba\xbf", b"\xbf\xba\xfe\xca",
        }
    if not valid:
        raise PermissionError("mcp-native-executable-required")
    return data


def review_mcp_executable(command: str, root: Path, env: dict, *,
                          args: tuple[str, ...] = (), cwd: str = "",
                          source: str = "", source_sha256: str = "") -> McpExecutable:
    """Resolve using host PATH only; never project PATH, shell or implicit cwd."""
    if any(key.upper() in {"PATH", "PATHEXT", "COMSPEC", "PYTHONPATH",
                           "PYTHONHOME", "PYTHONSTARTUP", "NODE_OPTIONS", "NODE_PATH"}
           or key.upper().startswith(("LD_", "DYLD_")) for key in env):
        raise PermissionError("mcp-launch-environment-override")
    root = root.resolve(strict=True)
    directory = skill_security.checked_skill_path(Path(cwd or root), root)
    root_identity = _mcp_directory_identity(root, root)
    cwd_identity = _mcp_directory_identity(directory, root)
    requested = Path(command)
    if requested.is_absolute():
        selected = requested.resolve(strict=True)
    else:
        if requested.drive or requested.parent != Path(".") or "/" in command or "\\" in command:
            raise PermissionError("mcp-executable-absolute-path-required")
        filename = command
        if os.name == "nt" and not requested.suffix:
            filename += ".exe"
        selected = None
        for entry in os.get_exec_path():
            search_dir = Path(entry)
            if not search_dir.is_absolute():
                continue
            candidate = search_dir / filename
            if candidate.is_file():
                resolved = candidate.resolve(strict=True)
                if resolved.is_relative_to(root):
                    raise PermissionError("mcp-implicit-workspace-executable")
                selected = resolved
                break
        if selected is None:
            raise FileNotFoundError("mcp-executable-not-found")
    inputs = []
    def capture(path: Path, *, scan: bool) -> None:
        checked = skill_security.checked_skill_path(path, root)
        raw = skill_security.read_bounded_bytes(checked, root,
                                               limit=skill_security.MAX_SKILL_BYTES)
        if not raw:
            raise PermissionError("mcp-launch-input-empty")
        inputs.append(McpLaunchInput(checked, root, hashlib.sha256(raw).hexdigest(), scan))

    # Bind the reviewed configuration file itself. Direct Python/Node
    # script entrypoints additionally need exact content and a fresh scan.
    # Module discovery, eval flags and general shell execution are not
    # admitted by this limited policy.
    if source:
        capture(Path(source), scan=False)
        if source_sha256 and inputs[0].sha256 != source_sha256:
            raise PermissionError("mcp-configuration-changed-since-parse")
    elif source_sha256:
        raise PermissionError("mcp-configuration-source-required")
    names = {requested.name.lower().removesuffix(".exe"),
             selected.name.lower().removesuffix(".exe")}
    if names & {"cmd", "powershell", "pwsh", "sh", "bash", "zsh", "fish",
                "csh", "tcsh", "dash", "wscript", "cscript", "mshta"}:
        raise PermissionError("mcp-shell-launch-denied")
    python = any(re.fullmatch(r"python(?:[0-9]+(?:\.[0-9]+)*)?", name)
                 for name in names)
    node = bool(names & {"node", "nodejs"})
    if python or node:
        rest = list(args)
        if python and rest and rest[0] == "-u":
            rest.pop(0)
        if not rest or rest[0].startswith("-"):
            raise PermissionError("mcp-explicit-script-required")
        script = Path(rest[0])
        suffixes = {".py", ".pyw"} if python else {".js", ".mjs", ".cjs"}
        if script.suffix.lower() not in suffixes:
            raise PermissionError("mcp-explicit-script-required")
        if not script.is_absolute():
            script = directory / script
        capture(script, scan=True)
    return McpExecutable(
        selected, hashlib.sha256(_mcp_executable_bytes(selected)).hexdigest(),
        root, directory, root_identity, cwd_identity,
        _mcp_launch_digest(command, args, env, cwd, source, source_sha256), tuple(inputs))


def mcp_executable_current(review: McpExecutable, *, scan: bool = False) -> bool:
    try:
        if (_mcp_directory_identity(review.root, review.root) != review.root_identity
                or _mcp_directory_identity(review.cwd, review.root) != review.cwd_identity):
            return False
        data = _mcp_executable_bytes(review.path)
        if hashlib.sha256(data).hexdigest() != review.sha256:
            return False
        if scan and endpoint_security.scan_findings(data):
            # Opaque native programs are not considered safe by a text scanner.
            # Keep the existing exact identity and approval gate; refuse until
            # a dedicated native binary admission policy is implemented.
            return False
        for item in review.inputs:
            raw = skill_security.read_bounded_bytes(item.path, item.root,
                                                   limit=skill_security.MAX_SKILL_BYTES)
            if hashlib.sha256(raw).hexdigest() != item.sha256:
                return False
            if scan and item.scan:
                if endpoint_security.scan_findings(raw):
                    return False
                if skill_security.command_findings(raw.decode("utf-8-sig", errors="strict")):
                    return False
        # Scanning can take time. Re-read the exact admitted files after
        # it completes rather than accepting a pre-scan hash as current.
        if scan:
            return mcp_executable_current(review, scan=False)
        return True
    except (OSError, ValueError, RuntimeError, UnicodeError):
        return False
