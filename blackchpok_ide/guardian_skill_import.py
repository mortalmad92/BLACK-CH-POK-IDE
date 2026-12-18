# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01 reject ambiguous archive paths, including directory spelling aliases, before staging.
"""Import downloaded text-only Skill ZIPs without executing or trusting them."""
from __future__ import annotations

import os
from pathlib import Path
import re
import stat
import tempfile
import uuid
import zipfile

from . import skill_security, skills
from .guardian_dependencies import _portable_parts

MAX_ZIP = 2 * 1024 * 1024


def import_zip(root: Path, source: Path) -> Path:
    """Scan privately, publish a new unapproved bundle, leave source untouched."""
    root = Path(root).resolve(strict=True)
    source = Path(source)
    raw = skill_security.read_bounded_bytes(source, source.parent.resolve(strict=True),
                                            limit=MAX_ZIP)
    import io
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        members = archive.infolist()
        if not members or len(members) > skill_security.MAX_BUNDLE_ENTRIES:
            raise PermissionError("bundle-entry-limit")
        records = {}
        seen = set()
        spellings = {}
        files = set()
        directories = set()
        expanded = 0
        for member in members:
            # orig_filename preserves embedded NULs which ZipInfo.filename
            # may truncate before policy checks.
            name = member.orig_filename
            parts = _portable_parts(name)
            original = name.rstrip("/").split("/")
            skill_security.record_portable_spelling(spellings, tuple(original), parts)
            if len(parts) > skill_security.MAX_BUNDLE_DEPTH + 2 or parts in seen:
                raise PermissionError("bundle-invalid-name")
            seen.add(parts)
            parents = {parts[:index] for index in range(1, len(parts))}
            if parents & files or (not member.is_dir() and parts in directories):
                raise PermissionError("bundle-file-directory-conflict")
            directories.update(parents)
            if member.is_dir():
                directories.add(parts)
            else:
                files.add(parts)
            mode = member.external_attr >> 16
            if stat.S_IFMT(mode) not in (0, stat.S_IFREG, stat.S_IFDIR):
                raise PermissionError("bundle-executable-or-opaque-attachment")
            if member.flag_bits & 1:
                raise PermissionError("bundle-encrypted")
            if member.is_dir():
                if member.file_size or stat.S_IFMT(mode) == stat.S_IFREG:
                    raise PermissionError("bundle-invalid-directory")
                continue
            if stat.S_IFMT(mode) == stat.S_IFDIR:
                raise PermissionError("bundle-invalid-file")
            if Path(original[-1]).suffix.lower() not in skill_security._TEXT_ATTACHMENTS:
                raise PermissionError("bundle-executable-or-opaque-attachment")
            expanded += member.file_size
            if expanded > skill_security.MAX_SKILL_BYTES:
                raise PermissionError("bundle-size-limit")
            with archive.open(member) as stream:
                data = stream.read(member.file_size + 1)
            if len(data) != member.file_size:
                raise PermissionError("bundle-size-limit")
            text = data.decode("utf-8")
            _protection, findings = skill_security.skill_bundle_protection(text)
            if findings:
                raise PermissionError("bundle-content-blocked")
            records[tuple(original)] = data
        entries = [parts for parts in records if parts[-1] == skills.SKILL_FILE]
        if len(entries) != 1 or len(entries[0]) > 2:
            raise PermissionError("bundle-invalid-entry")
        prefix = entries[0][:-1]
        if any(parts[:len(prefix)] != prefix for parts in records):
            raise PermissionError("bundle-invalid-entry")
        slug = re.sub(r"[^a-zA-Z0-9_-]", "-", source.stem)[:50].strip("-") or "skill"
        base = skill_security.checked_skill_path(root / skills.SEARCH_DIRS[0], root)
        base.mkdir(parents=True, exist_ok=True)
        base = skill_security.checked_skill_path(base, root)
        # Stage outside discoverable skill directories.
        staging = skill_security.checked_skill_path(root / ".agents", root)
        with tempfile.TemporaryDirectory(prefix=".guardian-import-", dir=staging) as folder:
            bundle = Path(folder) / "bundle"
            bundle.mkdir()
            for parts, data in records.items():
                target = skill_security.checked_skill_path(bundle.joinpath(*parts[len(prefix):]), bundle)
                target.parent.mkdir(parents=True, exist_ok=True)
                with target.open("xb") as output:
                    output.write(data)
            entry = bundle / skills.SKILL_FILE
            skill = skills.load_skill(entry, root=bundle)
            if skill is None or not skills.is_meaningful(skill):
                raise PermissionError("bundle-content-blocked")
            protection, findings = skill_security.skill_bundle_protection(skill.review_text)
            if findings or protection != skill.protection:
                raise PermissionError("bundle-content-blocked")
            destination = skill_security.checked_skill_path(base / (slug + "-" + uuid.uuid4().hex), root)
            bundle.rename(destination)
        return destination / skills.SKILL_FILE
