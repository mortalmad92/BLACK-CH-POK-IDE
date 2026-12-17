# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01 exact wheel snapshot read, portable path prefix spelling and bounded inventory.
"""Bounded inspection of staged Python wheels; never extract or import them.

Hash-pinned local installation binds pip to the scanned archive bytes.
This is not publisher authentication, vulnerability scanning or an OS sandbox.
"""
from __future__ import annotations

import hashlib
import io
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
def _portable_parts(name: str) -> tuple[str, ...]:
    try:
        return skill_security.portable_bundle_parts(name)
    except PermissionError as exc:
        raise PermissionError("wheel-unsafe-path") from exc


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


class WheelEndpointDenied(PermissionError):
    """A policy refusal carrying rule identifiers, never inspected content."""

    def __init__(self, code: str, findings: tuple[str, ...]):
        super().__init__(code)
        self.findings = findings


# Inert source snapshots are not executable dependency admission. These two
# exact files from Packaging 26.0 have reviewed upstream platform probes:
# https://github.com/pypa/packaging/blob/26.0/src/packaging/_musllinux.py
# https://github.com/pypa/packaging/blob/26.0/src/packaging/tags.py
# Bind BOTH the published wheel and member bytes. Any new version, path,
# source bytes or additional finding remains denied. Never use this route
# for pip, imports, activation, subprocess launch or project execution.
_INERT_SOURCE_WHEEL = "b36f1fef9334a5588b4166f8bcd26a14e521f2b55e6b9de3aaa80d3ff7a37529"
_INERT_SOURCE_MEMBERS = {
    "packaging/_musllinux.py": "67ab308c7dcc03b5d2dea5e798c37b40f86a3f77e7a18234790d7c7bdf878001",
    "packaging/tags.py": "7172d5d69243dd4b4994383b5b3df3adf75085166aafc8ee99200a28001ddb11",
}


def _inert_source_member(archive_digest, name, data, findings):
    return (archive_digest == _INERT_SOURCE_WHEEL
            and findings == ("external-dangerous-primitive",)
            and _INERT_SOURCE_MEMBERS.get(name) == hashlib.sha256(data).hexdigest())


def review_wheel(path: Path) -> str:
    """Strict executable dependency preflight. No inert-source exceptions."""
    return _review_wheel(path, inert_source=False)


def review_managed_source_snapshot(path: Path) -> str:
    """Review an inert catalog snapshot only; never evidence for execution."""
    return _review_wheel(path, inert_source=True)


def _review_wheel(path: Path, *, inert_source: bool) -> str:
    """Return SHA-256 of exact inspected archive or raise on denial."""
    path=Path(path)
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
            or getattr(info, "st_file_attributes", 0) & 0x400):
        raise PermissionError("wheel-not-regular")
    raw=skill_security.read_bounded_bytes(path,path.parent,limit=MAX_WHEEL)
    if not raw or len(raw) > MAX_WHEEL:
        raise PermissionError("wheel-size-limit")
    archive_digest = hashlib.sha256(raw).hexdigest()
    findings = endpoint_security.scan_findings(raw, container="zip")
    if findings:
        raise WheelEndpointDenied("wheel-endpoint-block", findings)
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        members = archive.infolist()
        if len(members) > MAX_MEMBERS:
            raise PermissionError("wheel-member-limit")
        names = set()
        spellings = {}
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
            skill_security.record_portable_spelling(spellings, tuple(parts), key)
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
            findings = endpoint_security.scan_findings(data) if data else ()
            if findings and not (inert_source and
                    _inert_source_member(archive_digest, name, data, findings)):
                raise WheelEndpointDenied("wheel-member-endpoint-block", findings)
            _review_startup_file(key, data)
            suffix = PurePosixPath(name).suffix.lower()
            if suffix in _EXECUTABLE_TEXT:
                # Native inspection never silently skips undecodable executable text.
                try:
                    text = data.decode("utf-8-sig")
                except UnicodeError as exc:
                    raise PermissionError("wheel-script-encoding") from exc
                # Avoid treating ordinary large source files as oversized shell commands.
                if len(text) <= skill_security.MAX_COMMAND_CHARS and skill_security.command_findings(text):
                    raise PermissionError("wheel-static-block")
    return archive_digest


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
