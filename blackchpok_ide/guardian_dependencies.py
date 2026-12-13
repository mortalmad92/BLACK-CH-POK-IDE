# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01 exact wheel snapshot read, bounded archive paths/directory entries and bounded staged directory inventory.
"""Bounded inspection of staged Python wheels; never extract or import them.

Hash-pinned local installation binds pip to the scanned archive bytes.
This is not publisher authentication, vulnerability scanning or an OS sandbox.
"""
from __future__ import annotations

import hashlib
import io
import re
from email.parser import BytesParser
from email.policy import default
import stat
import unicodedata
import zipfile
from pathlib import Path, PurePosixPath

from . import endpoint_security, skill_security

MAX_WHEEL = 64 * 1024 * 1024
MAX_EXPANDED = 512 * 1024 * 1024
MAX_MEMBER = 64 * 1024 * 1024
MAX_MEMBERS = 20000
MAX_WHEELS = 128
MAX_TOTAL = 512 * 1024 * 1024
_EXECUTABLE_TEXT = frozenset({".py", ".pyw", ".ps1", ".bat", ".cmd", ".sh", ".pth"})
_WINDOWS_RESERVED = re.compile(r"^(?:con|prn|aux|nul|com[1-9]|lpt[1-9]|conin\$|conout\$)(?:\.|$)", re.I)


def _portable_parts(name: str) -> tuple[str, ...]:
    # Validate the same normalized spelling used for collision checks.
    parts = tuple(unicodedata.normalize("NFKC", p).casefold()
                  for p in name.rstrip("/").split("/"))
    for part in parts:
        if (part in ("", ".", "..") or part.rstrip(" .") != part
                or any(c in part for c in '/\\\\:<>|?*"' )
                or _WINDOWS_RESERVED.match(part)
                or any(unicodedata.category(c).startswith("C") for c in part)):
            raise PermissionError("wheel-unsafe-path")
    return parts


def _review_startup_file(parts: tuple[str, ...], data: bytes) -> None:
    filename = parts[-1]
    if filename in {"sitecustomize.py", "sitecustomize.pyc", "usercustomize.py", "usercustomize.pyc"} or (
            len(parts) > 1 and parts[-2] in {"sitecustomize", "usercustomize"} and filename.startswith("__init__.")):
        raise PermissionError("wheel-python-startup-hook")
    if filename.endswith(".pth"):
        try:
            text = data.decode("utf-8-sig")
        except UnicodeError as exc:
            raise PermissionError("wheel-pth-encoding") from exc
        # Reject executable hooks and arbitrary sys.path extensions, including
        # external relative paths. Blank/comment-only .pth files are inert.
        if any(line.strip() and not line.startswith("#") for line in text.splitlines()):
            raise PermissionError("wheel-active-pth")
    if filename == "metadata" and len(parts) > 1 and parts[-2].endswith(".dist-info"):
        if len(data) > 1024 * 1024:
            raise PermissionError("wheel-metadata-limit")
        message = BytesParser(policy=default).parsebytes(data, headersonly=True)
        if message.defects:
            raise PermissionError("wheel-invalid-metadata")
        # PEP 508 direct references use @. Reject them conservatively here;
        # this is a post-download check, not a restriction on the resolver.
        if any("@" in str(value) for value in message.get_all("Requires-Dist", [])):
            raise PermissionError("wheel-direct-dependency")


def review_wheel(path: Path) -> str:
    """Return SHA-256 of the exact archive inspected or raise on denial."""
    path=Path(path)
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
            or getattr(info, "st_file_attributes", 0) & 0x400):
        raise PermissionError("wheel-not-regular")
    raw=skill_security.read_bounded_bytes(path,path.parent,limit=MAX_WHEEL)
    if not raw or len(raw) > MAX_WHEEL:
        raise PermissionError("wheel-size-limit")
    if endpoint_security.scan_findings(raw):
        raise PermissionError("wheel-endpoint-block")
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        members = archive.infolist()
        if len(members) > MAX_MEMBERS:
            raise PermissionError("wheel-member-limit")
        names = set()
        files = set()
        directories = set()
        total = 0
        for member in members:
            name = member.orig_filename
            parts = name.rstrip("/").split("/")
            if (not name or len(name)>4096 or len(parts)>64 or "\\" in name or ":" in name
                    or any(p in ("", ".", "..") or p.rstrip(" .") != p for p in parts)
                    or any(unicodedata.category(c).startswith("C") for c in name)):
                raise PermissionError("wheel-unsafe-path")
            key = _portable_parts(name)
            if key in names:
                raise PermissionError("wheel-duplicate-path")
            names.add(key)
            parents = {key[:index] for index in range(1, len(key))}
            if parents & files or (not member.is_dir() and key in directories):
                raise PermissionError("wheel-file-directory-conflict")
            directories.update(parents)
            if member.is_dir():
                directories.add(key)
            else:
                files.add(key)
            mode = (member.external_attr >> 16) & 0xffff
            if stat.S_IFMT(mode) not in (0, stat.S_IFREG, stat.S_IFDIR) or member.flag_bits & 1:
                raise PermissionError("wheel-special-or-encrypted-entry")
            kind=stat.S_IFMT(mode)
            if member.is_dir():
                if member.file_size or kind not in (0,stat.S_IFDIR):
                    raise PermissionError("wheel-invalid-directory")
                continue
            if kind not in (0,stat.S_IFREG):
                raise PermissionError("wheel-invalid-file")
            total += member.file_size
            if member.file_size > MAX_MEMBER or total > MAX_EXPANDED:
                raise PermissionError("wheel-expanded-size-limit")
            with archive.open(member) as stream:
                data = stream.read(MAX_MEMBER + 1)
            if len(data) != member.file_size or len(data) > MAX_MEMBER:
                raise PermissionError("wheel-member-size-mismatch")
            if data and endpoint_security.scan_findings(data):
                raise PermissionError("wheel-member-endpoint-block")
            _review_startup_file(key, data)
            suffix = PurePosixPath(name).suffix.lower()
            if suffix in _EXECUTABLE_TEXT:
                # Python wheels can contain non-UTF8 source. The endpoint scan
                # covers bytes; apply static checks when source is decodable.
                try:
                    text = data.decode("utf-8-sig")
                except UnicodeError:
                    continue
                # Avoid treating ordinary large source files as oversized shell commands.
                if len(text) <= skill_security.MAX_COMMAND_CHARS and skill_security.command_findings(text):
                    raise PermissionError("wheel-static-block")
    return hashlib.sha256(raw).hexdigest()


def review_directory(folder: Path) -> list[tuple[Path, str]]:
    from itertools import islice
    folder=Path(folder)
    info=folder.lstat()
    if not stat.S_ISDIR(info.st_mode) or getattr(info,"st_file_attributes",0)&0x400:
        raise PermissionError("wheel-directory-invalid")
    files=list(islice(folder.iterdir(),MAX_WHEELS+1))
    if not files or len(files)>MAX_WHEELS:
        raise PermissionError("wheel-count-limit")
    reviewed = []
    total = 0
    for path in sorted(files):
        if path.suffix.lower() != ".whl":
            raise PermissionError("wheel-only-required")
        total += path.lstat().st_size
        if total > MAX_TOTAL:
            raise PermissionError("wheel-batch-size-limit")
        reviewed.append((path, review_wheel(path)))
    return reviewed
