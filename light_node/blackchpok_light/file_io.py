# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: LIGHT-01/03 refuse Windows alternate stream/device names and verify exclusive publication readback with independent bounded reader.
"""Local file primitives for the standalone Light Node; no IDE imports.

Windows ACLs and the selected directory's ancestors remain host trust
assumptions. No hostile-filesystem or rollback-proof guarantee.
"""
from __future__ import annotations

import os
import re
from pathlib import Path
import stat
import tempfile

def _windows_read_handle(path):
    """Open a disk file without following the final reparse point.

    Compare native handle metadata, not CRT fstat against path lstat.
    Deny write/delete sharing throughout the read.
    """
    import ctypes
    from ctypes import wintypes as w
    import msvcrt

    class FileInfo(ctypes.Structure):
        _fields_=[("attributes",w.DWORD),("created",w.FILETIME),
                  ("accessed",w.FILETIME),("written",w.FILETIME),
                  ("volume",w.DWORD),("size_hi",w.DWORD),("size_lo",w.DWORD),
                  ("links",w.DWORD),("index_hi",w.DWORD),("index_lo",w.DWORD)]

    api=ctypes.WinDLL("kernel32.dll",use_last_error=True,winmode=0x800)
    api.CreateFileW.argtypes=[w.LPCWSTR,w.DWORD,w.DWORD,ctypes.c_void_p,w.DWORD,w.DWORD,w.HANDLE]
    api.CreateFileW.restype=w.HANDLE
    api.GetFileInformationByHandle.argtypes=[w.HANDLE,ctypes.POINTER(FileInfo)]
    api.GetFileInformationByHandle.restype=w.BOOL
    api.GetFileType.argtypes=[w.HANDLE]
    api.GetFileType.restype=w.DWORD
    api.CloseHandle.argtypes=[w.HANDLE]
    api.CloseHandle.restype=w.BOOL
    handle=api.CreateFileW(str(path),0x80000000,1,None,3,0x00200000,None)
    if handle==ctypes.c_void_p(-1).value or handle is None:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        info=FileInfo()
        if api.GetFileType(handle)!=1 or not api.GetFileInformationByHandle(handle,ctypes.byref(info)):
            raise PermissionError("Unsupported file identity")
        if info.attributes & (0x10|0x400) or info.links!=1 or not (info.index_hi or info.index_lo):
            raise PermissionError("Unsupported file identity")
        identity=(info.volume,info.index_hi,info.index_lo,
                  (info.size_hi<<32)|info.size_lo,
                  info.written.dwHighDateTime,info.written.dwLowDateTime,
                  info.links,info.attributes)
        fd=msvcrt.open_osfhandle(handle,os.O_RDONLY|os.O_BINARY|getattr(os,"O_NOINHERIT",0))
        handle=None
        return fd,identity
    finally:
        if handle is not None:
            api.CloseHandle(handle)




def _selected(path):
    path=Path(path).absolute()
    name=path.name
    if not name or name in (".",".."):
        raise ValueError("Invalid file name")
    if os.name=="nt" and (":" in name or name.endswith(("."," "))
            or re.fullmatch(r"(?:CON|PRN|AUX|NUL|COM[1-9¹²³]|LPT[1-9¹²³])",name.split(".")[0].rstrip(),re.I)):
        raise ValueError("Unsupported Windows file name")
    parent=path.parent.lstat()
    if not stat.S_ISDIR(parent.st_mode) or getattr(parent,"st_file_attributes",0)&0x400:
        raise PermissionError("Unsupported parent directory")
    return path.parent.resolve(strict=True)/path.name


def _regular(info,private):
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink!=1
            or getattr(info,"st_file_attributes",0)&0x400):
        raise PermissionError("Expected a regular single-link file")
    if private and os.name=="posix" and (info.st_uid!=os.getuid() or info.st_mode&0o077):
        raise PermissionError("Private file permissions required")


def read_bytes(path,*,limit,private=False):
    if type(limit) is not int or not 1<=limit<=512*1024:
        raise ValueError("Invalid read limit")
    selected=_selected(path)
    before=selected.lstat()
    _regular(before,private)
    if not 0<before.st_size<=limit:
        raise ValueError("Invalid file size")
    if os.name=="nt":
        fd,identity=_windows_read_handle(selected)
        with os.fdopen(fd,"rb") as stream:
            if not 0<identity[3]<=limit:
                raise ValueError("Invalid file size")
            data=stream.read(limit+1)
            if _selected(path)!=selected:
                raise PermissionError("File path changed")
            second,current=_windows_read_handle(selected)
            try:
                if identity!=current or len(data)!=identity[3]:
                    raise PermissionError("File changed")
            finally:
                os.close(second)
        return data

    def revision(info):
        return (info.st_dev,info.st_ino,info.st_size,info.st_mtime_ns,
                info.st_ctime_ns,info.st_mode,info.st_uid,info.st_nlink)
    flags=os.O_RDONLY|getattr(os,"O_NOFOLLOW",0)|getattr(os,"O_NONBLOCK",0)
    with os.fdopen(os.open(selected,flags),"rb") as stream:
        opened=os.fstat(stream.fileno())
        _regular(opened,private)
        if revision(before)!=revision(opened):
            raise PermissionError("File changed")
        data=stream.read(limit+1)
        after=os.fstat(stream.fileno())
        if (_selected(path)!=selected or revision(opened)!=revision(after)
                or revision(after)!=revision(selected.lstat())
                or len(data)!=after.st_size or len(data)>limit):
            raise PermissionError("File changed")
    return data


def sync_directory(path):
    """Persist POSIX directory entries; Windows directory flush is not portable."""
    if os.name == "posix":
        fd = os.open(path, os.O_RDONLY | getattr(os, "O_DIRECTORY", 0))
        try:
            os.fsync(fd)
        finally:
            os.close(fd)


def publish_new(path,data):
    """Publish complete bytes, never overwrite; no unsafe fallback."""
    if type(data) is not bytes or not 0<len(data)<=8192:
        raise ValueError("Invalid publication size")
    selected=_selected(path)
    temporary=None
    try:
        with tempfile.NamedTemporaryFile(dir=selected.parent,prefix=".light-key-",delete=False) as stream:
            temporary=Path(stream.name)
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        if _selected(path)!=selected:
            raise PermissionError("Destination changed")
        if os.name == "nt":
            # Atomic no-replace rename with write-through on supported storage.
            import ctypes
            from ctypes import wintypes
            move = ctypes.WinDLL("kernel32.dll", use_last_error=True).MoveFileExW
            move.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR, wintypes.DWORD]
            move.restype = wintypes.BOOL
            if not move(str(temporary), str(selected), 0x8):
                error = ctypes.get_last_error()
                if error in (80, 183):
                    raise FileExistsError(str(selected))
                raise ctypes.WinError(error)
        else:
            os.link(temporary,selected)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)
    sync_directory(selected.parent)
    if read_bytes(path,limit=len(data),private=True)!=data:
        raise PermissionError("Published file readback mismatch")
