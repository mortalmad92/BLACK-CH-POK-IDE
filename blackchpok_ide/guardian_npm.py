# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01 preserve all independent npm launch denial reasons including environment overrides.
"""Conservative npm lockfile policy for managed project launches.

This validates metadata only, not the contents of installed dependencies.
It does not sandbox npm or prevent arbitrary shell execution.
"""
from __future__ import annotations

import base64
import binascii
import json
import re
from pathlib import Path
from urllib.parse import urlsplit

from . import skill_security

MAX_LOCK_BYTES = skill_security.MAX_SKILL_BYTES
MAX_PACKAGES = 2048
_DEPENDENCY_FIELDS = ("dependencies", "devDependencies", "optionalDependencies", "peerDependencies")
_PACKAGE_PATH = re.compile(r"(?:node_modules/(?:@[a-z0-9_.-]+/)?[a-z0-9_.-]+)(?:/node_modules/(?:@[a-z0-9_.-]+/)?[a-z0-9_.-]+)*", re.I|re.ASCII)


_PACKAGE_NAME = re.compile(r"(?:@[a-z0-9_.-]+/)?[a-z0-9_.-]+", re.I|re.ASCII)
_DEVICE = re.compile(r"(?:CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])", re.I|re.ASCII)


def _safe_parts(value):
    return all(part not in (".","..") and not part.endswith(".")
               and not _DEVICE.fullmatch(part.split(".")[0])
               for part in value.split("/"))


def _reject_constant(value):
    raise ValueError("Invalid JSON constant")


def _unique(pairs):
    value = {}
    for key, item in pairs:
        if key in value:
            raise ValueError("duplicate JSON key")
        value[key] = item
    return value


def _registry_tarball(value) -> bool:
    if not isinstance(value, str) or any(ord(c) <= 32 for c in value):
        return False
    try:
        url = urlsplit(value)
        return (url.scheme == "https" and url.netloc == "registry.npmjs.org"
                and re.fullmatch(r"/(?:@[a-zA-Z0-9_.-]+/)?[a-zA-Z0-9_.-]+/-/[a-zA-Z0-9_.-]+\.tgz", url.path) is not None
                and not any(part in (".", "..") for part in url.path.split("/"))
                and not url.query and not url.fragment)
    except ValueError:
        return False


def _integrity(value) -> bool:
    if not isinstance(value, str) or not value.startswith("sha512-"):
        return False
    try:
        return len(base64.b64decode(value[7:], validate=True)) == 64
    except (ValueError, binascii.Error):
        return False


def lock_findings(root: Path, manifest: dict, *, lock_text: str | None = None) -> tuple[str, ...]:
    """Require registry-only locked dependencies when dependencies are declared."""
    if type(manifest) is not dict:
        return ("npm-invalid-manifest",)
    if manifest.get("workspaces"):
        return ("npm-workspaces-review-required",)
    for field in _DEPENDENCY_FIELDS:
        values = manifest.get(field, {})
        if not isinstance(values, dict):
            return ("npm-invalid-dependencies",)
        for name, spec in values.items():
            if type(name) is not str or not _PACKAGE_NAME.fullmatch(name) or not _safe_parts(name):
                return ("npm-invalid-dependencies",)
            # Restrict to ordinary registry version/range/tag specifications.
            if (not isinstance(spec, str) or not spec.strip()
                    or not re.fullmatch(r"[a-zA-Z0-9.*^~<>=| +_-]+", spec)):
                return ("npm-nonregistry-dependency",)
    lock = root / "package-lock.json"
    shrinkwrap = root / "npm-shrinkwrap.json"
    if shrinkwrap.exists() or shrinkwrap.is_symlink():
        return ("npm-shrinkwrap-review-required",)
    if not lock.exists() and not lock.is_symlink():
        return ("npm-lock-required",) if any(manifest.get(k) for k in _DEPENDENCY_FIELDS) else ()
    try:
        raw = skill_security.read_bounded_text(lock, root) if lock_text is None else lock_text
        if type(raw) is not str or len(raw.encode("utf-8")) > MAX_LOCK_BYTES:
            return ("npm-lock-unavailable",)
        data = json.loads(raw, object_pairs_hook=_unique, parse_constant=_reject_constant)
        if not isinstance(data, dict) or type(data.get("lockfileVersion")) is not int or data["lockfileVersion"] not in (2, 3):
            return ("npm-unsupported-lock",)
        packages = data.get("packages")
        if not isinstance(packages, dict) or len(packages) > MAX_PACKAGES:
            return ("npm-invalid-lock-packages",)
        main = packages.get("")
        if not isinstance(main, dict):
            return ("npm-invalid-lock-root",)
        for field in _DEPENDENCY_FIELDS:
            if main.get(field, {}) != manifest.get(field, {}):
                return ("npm-lock-manifest-mismatch",)
        seen=set()
        prefixes={}
        for key,item in packages.items():
            if key == "":
                continue
            if not _PACKAGE_PATH.fullmatch(key) or not isinstance(item, dict):
                return ("npm-unsafe-lock-path",)
            if not _safe_parts(key) or key.casefold() in seen:
                return ("npm-unsafe-lock-path",)
            seen.add(key.casefold())
            parts=key.split("/")
            for depth in range(1,len(parts)+1):
                prefix="/".join(parts[:depth])
                alias=prefix.casefold()
                if prefixes.setdefault(alias,prefix)!=prefix:
                    return ("npm-unsafe-lock-path",)
            if item.get("link") or item.get("inBundle"):
                return ("npm-unverified-linked-package",)
            if not _registry_tarball(item.get("resolved")):
                return ("npm-nonregistry-resolution",)
            if not _integrity(item.get("integrity")):
                return ("npm-integrity-required",)
    except (OSError, ValueError, UnicodeError, RuntimeError):
        return ("npm-lock-unavailable",)
    return ()


def environment_findings(env: dict[str, str]) -> tuple[str, ...]:
    """Deny inherited npm/Node execution overrides; never log their values."""
    for key, value in env.items():
        name = key.casefold()
        if value and (name.startswith("npm_config_") or name in {
                "node_options", "node_path", "node_repl_external_module",
                "ld_preload", "ld_library_path", "dyld_insert_libraries",
                "dyld_library_path", "bash_env", "env"}):
            return ("npm-environment-review-required",)
    return ()


def direct_command_findings(command: str, root: Path, *, env: dict[str, str] | None = None) -> tuple[str, ...]:
    """Recognize common direct npm invocations; not a general shell parser."""
    match = re.match(r"^\s*npm(?:\.cmd|\.exe)?\s+([a-z-]+)(?:\s|$)", command, re.I|re.ASCII)
    if not match:
        return ()
    action=match.group(1).lower()
    environment=environment_findings(env) if env is not None else ()
    if action in {"install", "i", "ci", "add", "update", "up", "upgrade", "exec", "x", "rebuild"}:
        return ("npm-install-review-required",)+environment
    if action in {"run", "run-script", "start", "test", "restart", "stop"}:
        from .guardian_launch import npm_execution_findings
        return tuple(dict.fromkeys(npm_execution_findings(root)+environment))
    return environment
