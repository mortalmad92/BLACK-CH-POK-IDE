# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Classify outside-root requests as denied and persist completed quarantine status.
"""Owner-initiated relocation of blocked skill bundles.

This is a local holding area, not an OS-enforced antivirus quarantine. Never
execute, copy, follow nested links, or automatically restore suspect content.
"""
from __future__ import annotations

import json
import logging
import os
from pathlib import Path
import stat
import tempfile
from datetime import datetime, timezone

from . import skill_security, skills

LOG = logging.getLogger("blackchpok.guardian")


def relocate_blocked(root: Path, entry: Path, *, profile: Path) -> Path:
    """Move one freshly blocked bundle atomically, with a recovery receipt.

    The caller must obtain explicit human consent. No agent tool exposes this
    operation. Cross-device moves fail rather than copying untrusted files.
    """
    root = Path(root).resolve(strict=True)
    entry = Path(os.path.abspath(entry))
    try:
        relative = entry.relative_to(root)
    except ValueError as exc:
        raise PermissionError("not-a-skill-bundle") from exc
    if entry.name != skills.SKILL_FILE or not any(
        relative.parent.parent == Path(directory) for directory in skills.SEARCH_DIRS
    ):
        raise PermissionError("not-a-skill-bundle")
    source = skill_security.checked_skill_path(entry.parent, root)
    before = source.lstat()
    if not stat.S_ISDIR(before.st_mode):
        raise PermissionError("not-a-directory")
    blocked = []
    skills.load_skill(entry, root=root, blocked=blocked)
    if blocked != [entry]:
        raise PermissionError("bundle-no-longer-blocked")
    profile = Path(profile).resolve(strict=True)
    holding = profile / "guardian-quarantine"
    if holding.is_relative_to(root) or root.is_relative_to(holding):
        raise PermissionError("quarantine-overlaps-workspace")
    skill_security.checked_skill_path(holding, profile)
    holding.mkdir(mode=0o700, exist_ok=True)
    skill_security.checked_skill_path(holding, profile)
    if not holding.is_dir():
        raise PermissionError("invalid-quarantine-directory")

    record = Path(tempfile.mkdtemp(prefix="blocked-", dir=holding))
    receipt = record / "receipt.json"
    destination = record / "bundle.blocked"
    try:
        with receipt.open("x", encoding="utf-8") as stream:
            json.dump({"version": 1, "original": str(source),
                       "recorded_at": datetime.now(timezone.utc).isoformat(),
                       "state": "relocation_requested",
                       "payload": destination.name}, stream, ensure_ascii=False, indent=2)
            stream.flush()
            os.fsync(stream.fileno())
        current = skill_security.checked_skill_path(source, root).lstat()
        if (current.st_dev, current.st_ino, current.st_mtime_ns) != (
                before.st_dev, before.st_ino, before.st_mtime_ns):
            raise PermissionError("bundle-changed")
        # Destination is in a newly created private directory; never replace
        # an existing bundle or use shutil.move's cross-device copy fallback.
        if destination.exists() or destination.is_symlink():
            raise PermissionError("quarantine-destination-exists")
        os.rename(source, destination)
    except Exception:
        # Preserve evidence if the outcome is uncertain. Never delete source
        # or payload, even if an unexpected error occurs after relocation.
        if source.exists() and not destination.exists() and not destination.is_symlink():
            try:
                receipt.unlink(missing_ok=True)
                record.rmdir()
            except OSError:
                pass
        raise
    # The original receipt is retained if this final status update fails.
    # The completed move must not be reported as a failed relocation.
    try:
        data = {"version": 1, "original": str(source),
                "recorded_at": datetime.now(timezone.utc).isoformat(),
                "state": "relocated", "payload": destination.name}
        from .config import write_text_atomic
        write_text_atomic(receipt, json.dumps(data, ensure_ascii=False, indent=2))
    except Exception:
        LOG.warning("Guardian relocation completed; receipt finalization unavailable")
    LOG.warning("Guardian relocated blocked skill bundle")
    return record
