"""Read-only, bounded comparison of installed npm package files to audited archives.

Nested node_modules directories are intentionally excluded from a package's
own inventory. Locked nested packages are checked separately by the caller.
Generated shims, unlocked packages and runtime resolution are not certified.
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
