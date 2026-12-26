//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-STORAGE-LEASE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: shared existing Linux/macOS nonblocking flock adapter.
//! BOUNDARY: live owned File, local filesystem, cooperative exclusivity.
//! HANDOFF: docs/blackchpok_handoff.md
use std::{fs::File, io};

// Rust 1.88 predates stable std File locking. Reuse the historical native flock contract,
// restricted to the two verified ABI families. No custom crypto or pointers.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[allow(unsafe_code)]
pub(crate) fn blackchpok_lock(file: &File) -> io::Result<()> {
    use std::{os::fd::AsRawFd, os::raw::c_int};
    extern "C" { fn flock(fd: c_int, operation: c_int) -> c_int; }
    const BLACKCHPOK_LOCK_EX: c_int = 2;
    const BLACKCHPOK_LOCK_NB: c_int = 4;
    // SAFETY: owned live descriptor, documented Linux/macOS flock ABI.
    // No pointer, buffer or transferred ownership; File closes on drop.
    if unsafe { flock(file.as_raw_fd(), BLACKCHPOK_LOCK_EX | BLACKCHPOK_LOCK_NB) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
