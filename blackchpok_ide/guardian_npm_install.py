# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01 validate exact manifest JSON and recheck package inventory after shim staging.
"""Conservative staged npm installer: no npm process or lifecycle scripts.

Only fresh, registry-locked trees are supported. Existing installations are
never intentionally replaced. The workspace must not have concurrent writers.
"""
from __future__ import annotations

import hashlib
import io
import json
import os
from pathlib import Path
import tarfile
import tempfile
from threading import Lock
from time import monotonic

from . import guardian_npm, guardian_npm_artifacts as artifacts, skill_security
from .guardian_npm_installed import (ComparisonBudget, approved_posix_shims,
                                    compare_package, compare_tree)

_LOCK = Lock()


def install(root: Path) -> artifacts.AuditResult:
    if not _LOCK.acquire(blocking=False):
        return artifacts.AuditResult(False, 0, 0, "npm-install-busy")
    checked = total = 0
    try:
        root = Path(root).resolve(strict=True)
        destination = root / "node_modules"
        config = root / ".npmrc"
        if destination.exists() or destination.is_symlink():
            return artifacts.AuditResult(False, 0, 0, "npm-install-existing-tree")
        if config.exists() or config.is_symlink():
            return artifacts.AuditResult(False, 0, 0, "npm-project-config-review-required")
        manifest_text = skill_security.read_bounded_text(root / "package.json", root)
        lock_text = skill_security.read_bounded_text(root / "package-lock.json", root)
        manifest = json.loads(manifest_text, object_pairs_hook=guardian_npm._unique,
                              parse_constant=guardian_npm._reject_constant)
        if not isinstance(manifest, dict):
            raise PermissionError("npm-invalid-manifest")
        findings = guardian_npm.lock_findings(root, manifest, lock_text=lock_text)
        if findings:
            raise PermissionError(findings[0])
        packages = json.loads(lock_text, object_pairs_hook=guardian_npm._unique,
                              parse_constant=guardian_npm._reject_constant)["packages"]
        entries = {key: item for key, item in packages.items() if key}
        total = len(entries)
        if not total or total > artifacts.MAX_ARTIFACTS:
            raise PermissionError("npm-install-count-limit")
        # Reject unsupported platform selection rather than silently install
        # the wrong optional/native package.
        if any(item.get("optional") or item.get("os") or item.get("cpu")
               or item.get("libc") or item.get("hasInstallScript") for item in entries.values()):
            raise PermissionError("npm-install-platform-or-script-review-required")
        deadline = monotonic() + artifacts.MAX_SECONDS
        budget = ComparisonBudget(deadline=deadline)
        remaining = artifacts.MAX_BATCH
        with tempfile.TemporaryDirectory(prefix=".guardian-npm-", dir=root) as directory:
            stage = Path(directory)
            inventories = {}
            for key, item in sorted(entries.items()):
                if monotonic() >= deadline:
                    raise PermissionError("npm-install-budget")
                raw = artifacts.fetch_archive(item["resolved"], deadline, remaining)
                remaining -= len(raw)
                if remaining < 0:
                    raise PermissionError("npm-install-budget")
                inventory = artifacts.review_archive(raw, item["integrity"])
                package = skill_security.checked_skill_path(stage / key, stage)
                package.mkdir(parents=True, exist_ok=True)
                with tarfile.open(fileobj=io.BytesIO(raw), mode="r:gz") as archive:
                    for member in archive:
                        if member.isdir():
                            continue
                        relative = member.name.removeprefix("package/")
                        size, digest = inventory[relative]
                        budget.visit(size)
                        stream = archive.extractfile(member)
                        if stream is None:
                            raise PermissionError("npm-install-member-unavailable")
                        with stream:
                            data = stream.read(size + 1)
                        if len(data) != size or hashlib.sha256(data).hexdigest() != digest:
                            raise PermissionError("npm-install-member-changed")
                        target = skill_security.checked_skill_path(package / relative, stage)
                        target.parent.mkdir(parents=True, exist_ok=True)
                        with target.open("xb") as output:
                            output.write(data)
                        if os.name != "nt":
                            target.chmod(0o755 if member.mode & 0o111 else 0o644)
                inventories[key] = inventory
                checked += 1
            shims = {}
            for key, inventory in inventories.items():
                compare_package(stage, key, inventory, budget)
                for name, target in approved_posix_shims(stage, key, inventory, budget).items():
                    if name in shims and shims[name] != target:
                        raise PermissionError("npm-installed-ambiguous-bin")
                    shims[name] = target
            for name, target in shims.items():
                candidate = skill_security.checked_skill_path(stage / name, stage)
                candidate.parent.mkdir(parents=True, exist_ok=True)
                if os.name == "nt":
                    from .guardian_npm_shims import expected_windows_shims
                    for suffix, data in expected_windows_shims(target).items():
                        with candidate.with_name(candidate.name + suffix).open("xb") as output:
                            output.write(data)
                else:
                    candidate.symlink_to(target)
            # A staged tree is private to this installer by contract; verify
            # each package again after writing launchers before publishing.
            for key, inventory in inventories.items():
                compare_package(stage,key,inventory,budget)
            compare_tree(stage, set(entries), budget, shims=shims)
            if (destination.exists() or destination.is_symlink()
                    or config.exists() or config.is_symlink()
                    or (root / "npm-shrinkwrap.json").exists()
                    or (root / "npm-shrinkwrap.json").is_symlink()
                    or skill_security.read_bounded_text(root / "package.json", root) != manifest_text
                    or skill_security.read_bounded_text(root / "package-lock.json", root) != lock_text):
                raise PermissionError("npm-install-input-changed")
            # Same-filesystem publication; no recursive copy of an audited tree.
            (stage / "node_modules").rename(destination)
        return artifacts.AuditResult(True, checked, total, "npm-install-reviewed")
    except PermissionError as exc:
        reason = str(exc)
        if not reason.startswith("npm-") or len(reason) > 80 or not all(
                c.isascii() and (c.isalnum() or c == "-") for c in reason):
            reason = "npm-install-blocked"
        return artifacts.AuditResult(False, checked, total, reason)
    except (OSError, ValueError, RuntimeError, KeyError, TypeError, EOFError,
            tarfile.TarError):
        return artifacts.AuditResult(False, checked, total, "npm-install-unavailable")
    finally:
        _LOCK.release()
