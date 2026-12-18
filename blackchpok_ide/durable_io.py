"""Durable publication primitives for the local user and chain stores.

Same-directory publication; a successful return is not proof that a drive
honors flushes or that a distributed transaction has reached finality.
"""
import os
from pathlib import Path

def sync_directory(path):
    if os.name=="posix":
        fd=os.open(path,os.O_RDONLY|getattr(os,"O_DIRECTORY",0))
        try:
            os.fsync(fd)
        finally:
            os.close(fd)

def publish_staged(source,destination,*,replace):
    source,destination=Path(source),Path(destination)
    if source.parent.resolve()!=destination.parent.resolve():
        raise ValueError("Same-directory durable publication required")
    if os.name=="nt":
        import ctypes
        from ctypes import wintypes
        move=ctypes.WinDLL("kernel32.dll",use_last_error=True,winmode=0x800).MoveFileExW
        move.argtypes=[wintypes.LPCWSTR,wintypes.LPCWSTR,wintypes.DWORD]
        move.restype=wintypes.BOOL
        if not move(str(source),str(destination),0x8|(0x1 if replace else 0)):
            error=ctypes.get_last_error()
            if not replace and error in (80,183):
                raise FileExistsError(str(destination))
            raise ctypes.WinError(error)
    elif replace:
        os.replace(source,destination)
    else:
        os.link(source,destination)
