//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-DURABLE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Queue marker and same-directory durable publication using native OS primitives.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_durable.rs.
//! Cooperative local filesystem only; no physical power-loss claim.
#![deny(unsafe_op_in_unsafe_fn)]
use std::{fs::{self,File,OpenOptions},io,path::Path};
pub(crate) fn blackchpok_writer_options(create: bool) -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(create);
    #[cfg(windows)] {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0).custom_flags(0x00200000); // OPEN_REPARSE_POINT
    }
    #[cfg(unix)] {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

pub(crate) fn blackchpok_lock_writer(file:&File)->io::Result<()>{
    #[cfg(any(target_os="linux",target_os="macos"))]
    {crate::blackchpok_host_lease::blackchpok_unix_lock::blackchpok_lock(file)}
    #[cfg(windows)]
    {let _=file;Ok(())}
    #[cfg(not(any(windows,target_os="linux",target_os="macos")))]
    {let _=file;Err(io::ErrorKind::Unsupported.into())}
}
pub(crate) fn blackchpok_unlock_writer(file:&File){
    #[cfg(any(target_os="linux",target_os="macos"))]
    crate::blackchpok_host_lease::blackchpok_unix_lock::blackchpok_unlock(file);
    #[cfg(not(any(target_os="linux",target_os="macos")))]
    let _=file;
}
/// Same-directory staged replacement. Both paths must be in a trusted
/// directory; the caller flushes the source and checks the destination.
pub(crate) fn blackchpok_publish_replace(source: &Path, destination: &Path) -> io::Result<()> {
    if source.parent() != destination.parent() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Same-directory publication required"));
    }
    blackchpok_publish_same_parent(source,destination,true)
}

/// Python durable_io.publish_staged reference, restricted to trusted
/// directories. Resolve parent identities before publication; caller owns
/// the source flush, directory sync and effect reconciliation.
pub(crate) fn blackchpok_publish_staged(source:&Path,destination:&Path,replace:bool)->io::Result<()>{
    fn blackchpok_parent(path:&Path)->io::Result<std::path::PathBuf>{
        let parent=path.parent().ok_or_else(||io::Error::new(io::ErrorKind::InvalidInput,"Publication parent required"))?;
        fs::canonicalize(if parent.as_os_str().is_empty(){Path::new(".")}else{parent})
    }
    if blackchpok_parent(source)?!=blackchpok_parent(destination)?{
        return Err(io::Error::new(io::ErrorKind::InvalidInput,"Same-directory durable publication required"));
    }
    blackchpok_publish_same_parent(source,destination,replace)
}

#[allow(unsafe_code)]
fn blackchpok_publish_same_parent(source:&Path,destination:&Path,replace:bool)->io::Result<()>{
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
        }
        fn blackchpok_wide(path: &Path) -> io::Result<Vec<u16>> {
            let mut words: Vec<u16> = path.as_os_str().encode_wide().collect();
            if words.contains(&0) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid path"));
            }
            words.push(0);
            Ok(words)
        }
        let from = blackchpok_wide(source)?;
        let to = blackchpok_wide(destination)?;
        const BLACKCHPOK_MOVEFILE_REPLACE_EXISTING: u32 = 1;
        const BLACKCHPOK_MOVEFILE_WRITE_THROUGH: u32 = 8;
        // SAFETY: both buffers contain valid NUL-terminated UTF-16 paths
        // and remain alive until the synchronous Win32 call returns.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(),
            BLACKCHPOK_MOVEFILE_WRITE_THROUGH | if replace { BLACKCHPOK_MOVEFILE_REPLACE_EXISTING } else { 0 }) } == 0
        {
            let error=io::Error::last_os_error();
            if !replace&&matches!(error.raw_os_error(),Some(80|183)){
                return Err(io::Error::new(io::ErrorKind::AlreadyExists,error));
            }
            return Err(error);
        }
        Ok(())
    }
    #[cfg(not(windows))]
    { if replace { fs::rename(source, destination) } else { fs::hard_link(source,destination) } }
}

pub(crate) fn blackchpok_sync_directory(root: &Path) -> io::Result<()> {
    #[cfg(unix)] { File::open(root)?.sync_all()?; }
    #[cfg(not(unix))] { let _ = root; }
    Ok(())
}

/// Existing workspace file replacement. Windows ReplaceFileW preserves
/// the destination DACL and other documented attributes; a failure is
/// treated as uncertain, never retried as a second replacement. Unix rename
/// preserves the staged inode's mode; extended ACL/xattr parity is not claimed.
#[allow(unsafe_code)]
pub(crate) fn blackchpok_publish_existing_edit(source: &Path, destination: &Path) -> io::Result<()> {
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
        fn blackchpok_wide(path: &Path) -> io::Result<Vec<u16>> {
            let mut words: Vec<u16> = path.as_os_str().encode_wide().collect();
            if words.contains(&0) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid path"));
            }
            words.push(0);
            Ok(words)
        }
        let from = blackchpok_wide(source)?;
        let to = blackchpok_wide(destination)?;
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

