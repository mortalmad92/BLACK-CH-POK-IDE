"""Read-only, bounded comparison of installed npm package files to audited archives.

Nested node_modules directories are intentionally excluded from a package's
own inventory. Locked nested packages are checked separately by the caller.
The separate tree inventory rejects unlocked package directories. Nonempty generated shim directories are rejected;
runtime resolution is not certified.
No network, execution, modification or persistent trust is provided here.
"""
from __future__ import annotations

import hashlib
import hmac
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


@dataclass
class ComparisonBudget:
    deadline: float
    entries: int = 0
    bytes_read: int = 0

    def visit(self, size: int = 0) -> None:
        self.entries += 1
        self.bytes_read += size
        if (self.entries > MAX_FILES or self.bytes_read > MAX_BYTES
                or monotonic() >= self.deadline):
            raise PermissionError("npm-installed-budget")


def compare_package(root: Path, key: str, inventory: dict[str, tuple[int, str]],
                    budget: ComparisonBudget) -> None:
    """Reject missing, changed, extra or linked package-owned files."""
    from .guardian_npm import _PACKAGE_PATH
    if not _PACKAGE_PATH.fullmatch(key) or any(p in (".", "..") for p in key.split("/")):
        raise PermissionError("npm-unsafe-lock-path")
    package = skill_security.checked_skill_path(root / key, root)
    if not package.is_dir():
        raise PermissionError("npm-installed-package-missing")
    seen = set()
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



def compare_tree(root: Path, keys: set[str], budget: ComparisonBudget) -> None:
    """Check top-level and nested node_modules against the exact lock paths.

    Inspect scope containers, not arbitrary source subdirectories. Empty .bin directories and hidden lock metadata are permitted;
    nonempty .bin directories fail closed until shim provenance is verified. Reject linked containers even
    where their contents are excluded.
    """
    from .guardian_npm import _PACKAGE_PATH
    expected = set(keys)
    for key in expected:
        if not _PACKAGE_PATH.fullmatch(key) or any(p in (".", "..") for p in key.split("/")):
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
                    # Generated launchers have no archive-backed provenance yet.
                    # Fail closed rather than certify executable, unchecked shims.
                    with os.scandir(path) as shims:
                        if next(shims, None) is not None:
                            budget.visit()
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
