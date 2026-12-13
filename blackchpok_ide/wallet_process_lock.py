# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Release native descriptor after interrupted acquisition; preserve interruption semantics.
"""Non-blocking OS-managed lock for local wallet checkpoint transactions.

The stable file contains no credentials. Never unlink it on release: replacing
a locked inode could allow two cooperating processes to hold different locks.
The OS releases the lock when the last owning handle closes, including a crash.
"""
from __future__ import annotations

from contextlib import contextmanager
import os
import stat
from pathlib import Path


class WalletProcessLockError(RuntimeError):
    """The wallet transaction lock is busy or could not be acquired."""


@contextmanager
def wallet_process_lock(path: Path):
    """Serialize cooperating processes on one device; fail closed on errors."""
    path = Path(path)
    fd = None
    try:
        if path.is_symlink():
            raise OSError("Symbolic link lock path.")
        flags = (os.O_RDWR | os.O_CREAT | getattr(os, "O_BINARY", 0)
                 | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NOINHERIT", 0))
        fd = os.open(path, flags, 0o600)
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
            raise OSError("Invalid lock file.")
        if os.name == "nt":
            import msvcrt
            # Windows supports locking a byte range beyond end of file.
            os.lseek(fd, 0, os.SEEK_SET)
            msvcrt.locking(fd, msvcrt.LK_NBLCK, 1)
        elif os.name == "posix":
            import fcntl
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        else:
            raise OSError("Unsupported operating system.")
    except BaseException as exc:
        if fd is not None:
            os.close(fd)
        # An interrupted acquisition must release its descriptor as well,
        # but KeyboardInterrupt/SystemExit must not become a busy-lock error.
        if not isinstance(exc, Exception):
            raise
        raise WalletProcessLockError("Wallet transaction lock busy or unavailable.") from None
    try:
        yield
    finally:
        # Closing the only descriptor releases either native lock. Do not
        # delete the stable lock file, even if the protected operation fails.
        os.close(fd)
