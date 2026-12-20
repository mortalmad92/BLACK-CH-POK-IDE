//! Narrow OS durability primitives for native trusted-profile stores.
//! A successful flush is not proof that hardware honors it. File locking
//! serializes cooperating processes; it is not a hostile same-user sandbox.

use std::{fs::{self, File, OpenOptions}, io, path::Path};

/// Open read/write with an exclusive Windows share mode. On Unix acquire
/// a nonblocking advisory flock separately, using the lifetime of the File.
pub(crate) fn writer_options(create: bool) -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(create);
    #[cfg(windows)] {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    #[cfg(unix)] {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

pub(crate) fn lock_writer(file: &File) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::fd::AsRawFd;
        use std::os::raw::c_int;
        extern "C" { fn flock(fd: c_int, operation: c_int) -> c_int; }
        const LOCK_EX: c_int = 2;
        const LOCK_NB: c_int = 4;
        // SAFETY: File supplies a live owned descriptor; flock takes no
        // pointers. The descriptor remains owned by the returned lease.
        if unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        // The only caller opens this File with share_mode(0).
        let _ = file;
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = file;
        Err(io::Error::new(io::ErrorKind::Unsupported, "Native writer lock unavailable"))
    }
}

/// Explicitly release the Unix open-file-description lock before close.
 /// A concurrently forked child may temporarily retain an inherited descriptor
 /// until exec; closing only the parent's descriptor would then leave a stale
 /// lock. Do not unlink the marker. Windows still releases its exclusive share
 /// mode on close.
pub(crate) fn unlock_writer(file: &File) {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::fd::AsRawFd;
        use std::os::raw::c_int;
        extern "C" { fn flock(fd: c_int, operation: c_int) -> c_int; }
        const LOCK_UN: c_int = 8;
        // SAFETY: live owned descriptor; no pointers. Called only by the lease
        // that successfully acquired the lock and is no longer doing work.
        loop {
            if unsafe { flock(file.as_raw_fd(), LOCK_UN) } == 0 { break; }
            if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted { break; }
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let _ = file;
}

/// Same-directory staged replacement. Both paths must be in a trusted
/// directory; the caller flushes the source and checks the destination.
pub(crate) fn publish_replace(source: &Path, destination: &Path) -> io::Result<()> {
    if source.parent() != destination.parent() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Same-directory publication required"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
        }
        fn wide(path: &Path) -> io::Result<Vec<u16>> {
            let mut words: Vec<u16> = path.as_os_str().encode_wide().collect();
            if words.contains(&0) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid path"));
            }
            words.push(0);
            Ok(words)
        }
        let from = wide(source)?;
        let to = wide(destination)?;
        const MOVEFILE_REPLACE_EXISTING: u32 = 1;
        const MOVEFILE_WRITE_THROUGH: u32 = 8;
        // SAFETY: both buffers contain valid NUL-terminated UTF-16 paths
        // and remain alive until the synchronous Win32 call returns.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    { fs::rename(source, destination) }
}

pub(crate) fn sync_directory(root: &Path) -> io::Result<()> {
    #[cfg(unix)] { File::open(root)?.sync_all()?; }
    #[cfg(not(unix))] { let _ = root; }
    Ok(())
}

/// Existing workspace file replacement. Windows ReplaceFileW preserves
/// the destination DACL and other documented attributes; a failure is
/// treated as uncertain, never retried as a second replacement. Unix rename
/// preserves the staged inode's mode; extended ACL/xattr parity is not claimed.
pub(crate) fn publish_existing_edit(source: &Path, destination: &Path) -> io::Result<()> {
    if source.parent() != destination.parent() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Same-directory edit required"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn ReplaceFileW(replaced: *const u16, replacement: *const u16,
                backup: *const u16, flags: u32, exclude: *mut std::ffi::c_void,
                reserved: *mut std::ffi::c_void) -> i32;
        }
        fn wide(path: &Path) -> io::Result<Vec<u16>> {
            let mut words: Vec<u16> = path.as_os_str().encode_wide().collect();
            if words.contains(&0) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid path"));
            }
            words.push(0);
            Ok(words)
        }
        let from = wide(source)?;
        let to = wide(destination)?;
        // SAFETY: live NUL-terminated UTF-16 buffers, no optional backup or
        // reserved pointers. Do not ignore ACL/merge failures.
        if unsafe { ReplaceFileW(to.as_ptr(), from.as_ptr(), std::ptr::null(),
            0, std::ptr::null_mut(), std::ptr::null_mut()) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    { fs::rename(source, destination) }
}
