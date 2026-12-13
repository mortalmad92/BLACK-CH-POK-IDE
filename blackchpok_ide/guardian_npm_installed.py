# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01 deny Node interpreter shadowing and ambiguous installed path prefixes; exact inventory and launcher checks.
"""Read-only, bounded comparison of installed npm package files to audited archives.

Nested node_modules directories are intentionally excluded from a package's
own inventory. Locked nested packages are checked separately by the caller.
The separate tree inventory rejects unlocked package directories. POSIX bin symlinks may be matched to audited manifests;
runtime resolution is not certified.
No network, execution, modification or persistent trust is provided here.
"""
from __future__ import annotations

import hashlib
import hmac
import json
import math
import re
import os
import stat
from dataclasses import dataclass
from pathlib import Path
from time import monotonic

from . import skill_security

MAX_FILES = 50000
MAX_BYTES = 512 * 1024 * 1024
MAX_DEPTH = 64
MAX_FILE = 16 * 1024 * 1024
_NODE_SHADOWS=frozenset({"node","node.exe","node.cmd","node.bat","node.ps1","node.com"})


@dataclass
class ComparisonBudget:
    deadline: float
    entries: int = 0
    bytes_read: int = 0

    def visit(self, size: int = 0) -> None:
        if (type(size) is not int or size < 0
                or type(self.deadline) not in (int,float)
                or not math.isfinite(self.deadline)):
            raise PermissionError("npm-installed-budget")
        self.entries += 1
        self.bytes_read += size
        if (self.entries > MAX_FILES or self.bytes_read > MAX_BYTES
                or monotonic() >= self.deadline):
            raise PermissionError("npm-installed-budget")


def compare_package(root: Path, key: str, inventory: dict[str, tuple[int, str]],
                    budget: ComparisonBudget) -> None:
    """Reject missing, changed, extra or linked package-owned files."""
    from .guardian_npm import _PACKAGE_PATH, _safe_parts
    if type(key) is not str or not _PACKAGE_PATH.fullmatch(key) or not _safe_parts(key):
        raise PermissionError("npm-unsafe-lock-path")
    package = skill_security.checked_skill_path(root / key, root)
    if not package.is_dir():
        raise PermissionError("npm-installed-package-missing")
    seen = set()
    spellings = {}
    pending = [(package, 0)]
    while pending:
        folder, depth = pending.pop()
        if depth > MAX_DEPTH:
            raise PermissionError("npm-installed-depth")
        skill_security.checked_skill_path(folder, root)
        with os.scandir(folder) as children:
            for child in children:
                budget.visit()
                path = skill_security.checked_skill_path(Path(child.path), root)
                info = path.lstat()
                relative = path.relative_to(package).as_posix()
                try:
                    alias = skill_security.portable_bundle_parts(relative)
                    skill_security.record_portable_spelling(
                        spellings, tuple(relative.split("/")), alias)
                except PermissionError as exc:
                    raise PermissionError("npm-installed-path-conflict") from exc
                if "node_modules" in alias and relative != "node_modules":
                    raise PermissionError("npm-installed-path-conflict")
                if stat.S_ISDIR(info.st_mode):
                    # npm may install nested dependencies in this directory;
                    # their locked package paths are compared by the caller.
                    if relative == "node_modules":
                        continue
                    pending.append((path, depth + 1))
                    continue
                if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
                    raise PermissionError("npm-installed-special-file")
                if relative not in inventory:
                    raise PermissionError("npm-installed-extra-file")
                size, digest = inventory[relative]
                if size != info.st_size or size > MAX_FILE:
                    raise PermissionError("npm-installed-file-changed")
                budget.visit(size)
                data = skill_security.read_bounded_bytes(path, root, limit=size)
                if not hmac.compare_digest(hashlib.sha256(data).hexdigest(), digest):
                    raise PermissionError("npm-installed-file-changed")
                seen.add(relative)
    if seen != inventory.keys():
        raise PermissionError("npm-installed-file-missing")



def approved_posix_shims(root: Path, key: str, inventory: dict[str, tuple[int, str]],
                         budget: ComparisonBudget) -> dict[str, str]:
    """Derive exact relative symlink targets from archive-matched manifests."""
    package = root / key
    size, digest = inventory["package.json"]
    budget.visit(size)
    raw = skill_security.read_bounded_bytes(package / "package.json", root, limit=size)
    if hashlib.sha256(raw).hexdigest() != digest:
        raise PermissionError("npm-installed-file-changed")
    from .guardian_npm import _unique, _reject_constant, _safe_parts
    manifest = json.loads(raw.decode("utf-8"), object_pairs_hook=_unique,
                          parse_constant=_reject_constant)
    if type(manifest) is not dict:
        raise PermissionError("npm-installed-invalid-bin")
    bins = manifest.get("bin", {})
    if isinstance(bins, str):
        name = manifest.get("name", "")
        if not isinstance(name, str):
            raise PermissionError("npm-installed-invalid-bin")
        bins = {name.rsplit("/", 1)[-1]: bins}
    if not isinstance(bins, dict) or len(bins) > 256:
        raise PermissionError("npm-installed-invalid-bin")
    modules = package.parent.parent if package.parent.name.startswith("@") else package.parent
    result = {}
    names = set()
    for name, target in bins.items():
        if (type(name) is not str or not re.fullmatch(r"[a-zA-Z0-9_][a-zA-Z0-9_.-]*", name)
                or not _safe_parts(name) or name.casefold() in names
                or name.casefold() in _NODE_SHADOWS
                or not isinstance(target, str)):
            raise PermissionError("npm-installed-invalid-bin")
        names.add(name.casefold())
        target = target.removeprefix("./")
        if target not in inventory:
            raise PermissionError("npm-installed-invalid-bin")
        shim = modules / ".bin" / name
        result[shim.relative_to(root).as_posix()] = os.path.relpath(package / target, shim.parent)
    return result


def compare_tree(root: Path, keys: set[str], budget: ComparisonBudget, *,
                 shims: dict[str, str] | None = None, defer_shims: bool = False) -> None:
    """Check top-level and nested node_modules against the exact lock paths.

    Inspect scope containers, not arbitrary source subdirectories. Empty .bin directories and hidden lock metadata are permitted;
    nonempty .bin directories require exact approved links or Windows templates. Reject linked containers even
    where their contents are excluded.
    """
    from .guardian_npm import _PACKAGE_PATH, _safe_parts
    expected = set(keys)
    if any(type(key) is not str for key in expected) or len({key.casefold() for key in expected})!=len(expected):
        raise PermissionError("npm-unsafe-lock-path")
    for key in expected:
        if not _PACKAGE_PATH.fullmatch(key) or not _safe_parts(key):
            raise PermissionError("npm-unsafe-lock-path")
    seen = set()
    pending = [(root / "node_modules", 0)]
    while pending:
        folder, depth = pending.pop()
        if depth > MAX_DEPTH:
            raise PermissionError("npm-installed-depth")
        folder = skill_security.checked_skill_path(folder, root)
        if not folder.exists():
            continue
        if not stat.S_ISDIR(folder.lstat().st_mode):
            raise PermissionError("npm-installed-invalid-container")
        with os.scandir(folder) as children:
            for child in children:
                budget.visit()
                path = skill_security.checked_skill_path(Path(child.path), root)
                info = path.lstat()
                if child.name == ".bin":
                    if not stat.S_ISDIR(info.st_mode):
                        raise PermissionError("npm-installed-invalid-container")
                    with os.scandir(path) as launchers:
                        for launcher in launchers:
                            budget.visit()
                            if launcher.name.casefold() in _NODE_SHADOWS:
                                raise PermissionError("npm-installed-unverified-shim")
                            if defer_shims:
                                continue
                            candidate = Path(launcher.path)
                            expected_target = (shims or {}).get(candidate.relative_to(root).as_posix())
                            if os.name == "nt":
                                from .guardian_npm_shims import verify_windows_shim
                                expected_target = verify_windows_shim(candidate, root, shims or {}, budget)
                            elif (expected_target is None
                                  or not stat.S_ISLNK(candidate.lstat().st_mode)
                                  or os.readlink(candidate) != expected_target):
                                raise PermissionError("npm-installed-unverified-shim")
                            target = skill_security.checked_skill_path(
                                Path(os.path.abspath(candidate.parent / expected_target)), root)
                            if not stat.S_ISREG(target.lstat().st_mode):
                                raise PermissionError("npm-installed-unverified-shim")
                    continue
                if child.name == ".package-lock.json":
                    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
                        raise PermissionError("npm-installed-special-file")
                    continue
                if not stat.S_ISDIR(info.st_mode):
                    raise PermissionError("npm-installed-unlocked-entry")
                if child.name.startswith("@"):
                    with os.scandir(path) as scoped:
                        for entry in scoped:
                            budget.visit()
                            candidate = skill_security.checked_skill_path(Path(entry.path), root)
                            if not stat.S_ISDIR(candidate.lstat().st_mode):
                                raise PermissionError("npm-installed-unlocked-entry")
                            key = candidate.relative_to(root).as_posix()
                            if key not in expected:
                                raise PermissionError("npm-installed-unlocked-package")
                            seen.add(key)
                            pending.append((candidate / "node_modules", depth + 1))
                else:
                    key = path.relative_to(root).as_posix()
                    if key not in expected:
                        raise PermissionError("npm-installed-unlocked-package")
                    seen.add(key)
                    pending.append((path / "node_modules", depth + 1))
    if seen != expected:
        raise PermissionError("npm-installed-package-missing")
