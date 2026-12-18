"""Private staging for verified official llama.cpp POSIX release archives.

The caller authenticates the release bytes before invoking this module. A
fresh runtime is published only after the supplied compatibility probe passes.
Existing runtime files are never replaced by this first-install path.
"""
from __future__ import annotations

import os
from pathlib import Path
import re
import shutil
import stat
import tarfile
import tempfile
from typing import Callable

MAX_ENTRIES = 10000
MAX_EXPANDED = 8 * 1024 ** 3
CHUNK = 1024 * 1024


class PosixInstallError(RuntimeError):
    pass


def _check_stop(stop: Callable[[], bool]) -> None:
    if stop():
        raise PosixInstallError("Installation cancelled")


def _parts(name: str) -> tuple[str, ...]:
    parts = tuple(name.rstrip("/").split("/"))
    if (not parts or any(not part or part in {".", ".."}
                         or part.endswith((" ", "."))
                         or re.search(r'[<>:"\\|?*\x00-\x1f]', part)
                         for part in parts)):
        raise PosixInstallError("Unsafe release archive path")
    return parts


def _archive_path(name: str, root: str) -> tuple[str, ...]:
    parts = _parts(name)
    if parts[0] != root:
        raise PosixInstallError("Unexpected release archive root")
    return parts[1:]


def _copy_member(source, destination: Path, size: int, stop) -> None:
    remaining = size
    with destination.open("xb") as output:
        while remaining:
            _check_stop(stop)
            data = source.read(min(remaining, CHUNK))
            if not data:
                raise PosixInstallError("Truncated release archive member")
            output.write(data)
            remaining -= len(data)


def _extract(archive: Path, stage: Path, tag: str, stop) -> None:
    root = "llama-" + tag
    seen: set[str] = set()
    links: dict[tuple[str, ...], tuple[str, ...]] = {}
    total = count = 0
    budget = min(MAX_EXPANDED, shutil.disk_usage(stage).free)
    with tarfile.open(archive, mode="r|gz") as tar:
        for member in tar:
            _check_stop(stop)
            count += 1
            if count > MAX_ENTRIES:
                raise PosixInstallError("Too many release archive entries")
            path = _archive_path(member.name, root)
            key = "/".join(path).casefold()
            if key in seen:
                raise PosixInstallError("Duplicate release archive path")
            seen.add(key)
            if not path:
                if not member.isdir():
                    raise PosixInstallError("Release root must be a directory")
                continue
            if path[0].casefold() in {"version.txt", "backend.txt"}:
                raise PosixInstallError("Release archive contains reserved metadata")
            destination = stage.joinpath(*path)
            destination.parent.mkdir(parents=True, exist_ok=True)
            if member.isdir():
                destination.mkdir(exist_ok=True)
            elif member.issym() or member.islnk():
                # Materialize only internal file aliases as hard links, never
                # create archive-controlled symlinks or traverse them on write.
                target = (_archive_path(member.linkname, root) if member.islnk()
                          else path[:-1] + _parts(member.linkname))
                if not target or destination.exists():
                    raise PosixInstallError("Invalid release archive alias")
                links[path] = target
            elif member.isfile() and not member.issparse():
                if member.size < 0:
                    raise PosixInstallError("Invalid release archive member size")
                total += member.size
                if total > budget:
                    raise PosixInstallError("Release archive exceeds expansion or disk limit")
                source = tar.extractfile(member)
                if source is None:
                    raise PosixInstallError("Missing release archive member")
                with source:
                    _copy_member(source, destination, member.size, stop)
                destination.chmod(0o700 if member.mode & stat.S_IXUSR else 0o600)
            else:
                raise PosixInstallError("Unsupported release archive member type")
    for alias, target in links.items():
        _check_stop(stop)
        visited = {alias}
        while target in links:
            if target in visited or len(visited) >= 64:
                raise PosixInstallError("Cyclic or excessive release alias chain")
            visited.add(target)
            target = links[target]
        source = stage.joinpath(*target)
        if not source.is_file() or source.is_symlink():
            raise PosixInstallError("Release alias target is not an internal file")
        os.link(source, stage.joinpath(*alias))


def install_archive(archive: Path, target: Path, *, tag: str, backend: str,
                    stop: Callable[[], bool], smoke: Callable[[Path], bool]) -> Path:
    """Publish a fresh verified runtime after extraction and a compatibility probe."""
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,127}", tag):
        raise PosixInstallError("Invalid release tag")
    if backend not in {"cpu", "metal"}:
        raise PosixInstallError("Unsupported POSIX runtime backend")
    target = Path(target)
    if target.is_symlink() or (target.exists() and
                               (not target.is_dir() or any(target.iterdir()))):
        raise PosixInstallError("Existing runtime preserved; automatic upgrade is not supported")
    target.parent.mkdir(parents=True, exist_ok=True)
    _check_stop(stop)
    with tempfile.TemporaryDirectory(prefix=".chpok-runtime-", dir=target.parent) as temp:
        stage = Path(temp) / "payload"
        stage.mkdir(mode=0o700)
        _extract(archive, stage, tag, stop)
        server = stage / "llama-server"
        if not server.is_file() or not server.stat().st_mode & stat.S_IXUSR:
            raise PosixInstallError("Release does not contain an executable llama-server")
        _check_stop(stop)
        if not smoke(server):
            raise PosixInstallError("Runtime compatibility probe failed")
        _check_stop(stop)
        (stage / "version.txt").write_text(tag, encoding="utf-8")
        (stage / "backend.txt").write_text(backend, encoding="utf-8")
        # POSIX rename replaces only an empty directory, not a populated one.
        # Recheck immediately before publication; a concurrent nonempty target
        # causes rename to fail rather than erasing a working runtime.
        if target.is_symlink() or (target.exists() and
                                   (not target.is_dir() or any(target.iterdir()))):
            raise PosixInstallError("Runtime destination changed during installation")
        _check_stop(stop)
        os.rename(stage, target)
    return target / "llama-server"
