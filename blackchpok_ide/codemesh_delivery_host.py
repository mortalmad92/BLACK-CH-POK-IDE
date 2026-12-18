# CHPOK-STABLE-REVIEW: 2026-12-15 | implementation; runtime-tests=pending
# Scope: GPU-11/14 S2 bounded local reader and narrow Linux guarded replacement.
"""Local delivery host primitives, not exposed to agent tools.

The caller must additionally stop all other workspace/editor mutators and
bind the selected project and user consent. The cooperative fence here is
not a filesystem lock against other programs. Linux replacement is limited
to ordinary owner-only-writable files with no extended metadata. Windows
and macOS mutation deliberately remain unsupported until native metadata
and durability adapters are verified. Reads use the existing native reader.
"""
from __future__ import annotations

from contextlib import contextmanager, ExitStack
from pathlib import Path
from threading import Lock, get_ident
from uuid import uuid4
import os
import stat
import sys

from .codemesh_assembly import safe_relative_path, MAX_FILE_BYTES
from .codemesh_protocol import commitment
from .codemesh_screening import path_allowed
from .guardian_integrity import protected_write
from . import skill_security, endpoint_security

_FENCE=Lock()


def _identity(info):
    if not info.st_ino:
        raise PermissionError("Local file identity unavailable")
    return info.st_dev,info.st_ino


def _directory(info):
    if not stat.S_ISDIR(info.st_mode) or getattr(info,"st_file_attributes",0)&0x400:
        raise PermissionError("Unsupported workspace directory")
    return _identity(info)


def _revision(info):
    return (_identity(info),info.st_mode,info.st_uid,info.st_gid,info.st_nlink,
            info.st_size,info.st_mtime_ns,info.st_ctime_ns)


def _plain_file(info):
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink!=1
            or info.st_uid!=os.getuid() or info.st_mode&0o7022
            or info.st_size>MAX_FILE_BYTES):
        raise PermissionError("Unsupported file ownership, mode or size")


class ClosedFileHost:
    def __init__(self,root):
        self.root=Path(root).resolve(strict=True)
        self._root_identity=_directory(self.root.lstat())
        self.workspace=commitment("local-workspace-identity-v1",
            [str(self.root),*self._root_identity])
        self._owner=None

    def current_workspace(self):
        try:
            if (self.root.resolve(strict=True)==self.root
                    and _directory(self.root.lstat())==self._root_identity):
                return self.workspace
        except (OSError,RuntimeError,ValueError):
            pass
        return None

    def _target(self,relative):
        safe_relative_path(relative)
        if not path_allowed(relative):
            raise PermissionError("Sensitive delivery path refused")
        if self.current_workspace()!=self.workspace:
            raise PermissionError("Workspace identity changed")
        path=self.root/relative
        if skill_security.checked_skill_path(path,self.root)!=path or protected_write(path):
            raise PermissionError("Unapproved local delivery target")
        return path

    def read_current(self,relative):
        path=self._target(relative)
        body=skill_security.read_bounded_bytes(path,self.root,limit=MAX_FILE_BYTES)
        if self._target(relative)!=path:
            raise PermissionError("Workspace changed during read")
        return body

    @contextmanager
    def mutation_fence(self):
        """Nonreentrant process-local fence; host must coordinate other mutators."""
        if not _FENCE.acquire(blocking=False):
            raise PermissionError("Another delivery mutation is active")
        try:
            if self.current_workspace()!=self.workspace:
                raise PermissionError("Workspace identity changed")
            self._owner=get_ident()
            yield
        finally:
            self._owner=None
            _FENCE.release()

    def replace_verified(self,relative,before,after):
        """Linux-only durable replacement under a cooperative mutation fence."""
        if self._owner!=get_ident():
            raise PermissionError("Delivery mutation fence required")
        if sys.platform!="linux" or not hasattr(os,"listxattr"):
            raise PermissionError("Native guarded delivery replacement unavailable")
        for body in (before,after):
            if type(body) is not bytes or len(body)>MAX_FILE_BYTES or b"\0" in body:
                raise ValueError("Expected bounded UTF-8 delivery bytes")
            body.decode("utf-8",errors="strict")
        if before==after:
            raise ValueError("No-op delivery")
        path=self._target(relative)
        # Static policy plus endpoint scanner; absence of findings is not
        # independent group acceptance. Empty deletion is allowed only as
        # replacement content, not as a file unlink.
        if after and (skill_security.command_findings(after.decode("utf-8"))
                      or endpoint_security.scan_findings(after)):
            raise PermissionError("Guardian denied delivery bytes")
        flags=os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW
        with ExitStack() as stack:
            def keep(fd):
                stack.callback(os.close,fd)
                return fd
            parent=keep(os.open(self.root,flags))
            if _directory(os.fstat(parent))!=self._root_identity:
                raise PermissionError("Workspace root changed")
            for part in relative.split("/")[:-1]:
                parent=keep(os.open(part,flags,dir_fd=parent))
                _directory(os.fstat(parent))
            name=path.name
            original=keep(os.open(name,os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK,dir_fd=parent))
            info=os.fstat(original)
            _plain_file(info)
            if os.listxattr(original):
                raise PermissionError("Unsupported extended file metadata")
            with os.fdopen(os.dup(original),"rb") as stream:
                actual=stream.read(MAX_FILE_BYTES+1)
            if actual!=before or _revision(os.fstat(original))!=_revision(info):
                raise PermissionError("Delivery preimage changed")
            temporary=".chpok-delivery-"+uuid4().hex
            fd=os.open(temporary,os.O_WRONLY|os.O_CREAT|os.O_EXCL|os.O_NOFOLLOW,
                       0o600,dir_fd=parent)
            published=False
            try:
                with os.fdopen(fd,"wb") as stream:
                    staged=os.fstat(stream.fileno())
                    if staged.st_uid!=info.st_uid or staged.st_gid!=info.st_gid or os.listxattr(stream.fileno()):
                        raise PermissionError("Unsupported replacement metadata")
                    stream.write(after)
                    stream.flush()
                    os.fchmod(stream.fileno(),stat.S_IMODE(info.st_mode))
                    os.fsync(stream.fileno())
                    staged=os.fstat(stream.fileno())
                if (self._target(relative)!=path
                        or _directory(path.parent.lstat())!=_directory(os.fstat(parent))
                        or _revision(os.stat(name,dir_fd=parent,follow_symlinks=False))!=_revision(info)
                        or _revision(os.fstat(original))!=_revision(info)
                        or os.listxattr(original)
                        or _revision(os.stat(temporary,dir_fd=parent,follow_symlinks=False))!=_revision(staged)):
                    raise PermissionError("Delivery target or staging changed")
                # Atomic directory-entry replacement, NOT OS compare-and-swap.
                os.replace(temporary,name,src_dir_fd=parent,dst_dir_fd=parent)
                published=True
                os.fsync(parent)
                result=os.stat(name,dir_fd=parent,follow_symlinks=False)
                if (_identity(result)!=_identity(staged) or result.st_mode!=info.st_mode
                        or result.st_uid!=info.st_uid or result.st_gid!=info.st_gid
                        or self.read_current(relative)!=after):
                    raise OSError("Delivery readback or metadata mismatch")
            finally:
                if not published:
                    os.unlink(temporary,dir_fd=parent)
        return True
