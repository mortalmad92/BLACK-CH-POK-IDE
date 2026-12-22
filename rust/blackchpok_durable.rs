//! Narrow OS durability primitives for native trusted-profile stores.
//! A successful flush is not proof that hardware honors it. File locking
//! serializes cooperating processes; it is not a hostile same-user sandbox.

use std::{fs::{self, File, OpenOptions}, io, path::Path};

/// Open read/write with an exclusive Windows share mode. On Unix acquire
/// a nonblocking advisory flock separately, using the lifetime of the File.
pub(crate) fn blackchpok_writer_options(create: bool) -> OpenOptions {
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

pub(crate) fn blackchpok_lock_writer(file: &File) -> io::Result<()> {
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
pub(crate) fn blackchpok_unlock_writer(file: &File) {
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
pub(crate) fn blackchpok_publish_replace(source: &Path, destination: &Path) -> io::Result<()> {
    if source.parent() != destination.parent() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Same-directory publication required"));
    }
    publish_same_parent(source,destination,true)
}

/// Python durable_io.publish_staged reference, restricted to trusted
/// directories. Resolve parent identities before publication; caller owns
/// the source flush, directory sync and effect reconciliation.
pub(crate) fn blackchpok_publish_staged(source:&Path,destination:&Path,replace:bool)->io::Result<()>{
    fn parent(path:&Path)->io::Result<std::path::PathBuf>{
        let parent=path.parent().ok_or_else(||io::Error::new(io::ErrorKind::InvalidInput,"Publication parent required"))?;
        fs::canonicalize(if parent.as_os_str().is_empty(){Path::new(".")}else{parent})
    }
    if parent(source)?!=parent(destination)?{
        return Err(io::Error::new(io::ErrorKind::InvalidInput,"Same-directory durable publication required"));
    }
    publish_same_parent(source,destination,replace)
}

fn publish_same_parent(source:&Path,destination:&Path,replace:bool)->io::Result<()>{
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
            MOVEFILE_WRITE_THROUGH | if replace { MOVEFILE_REPLACE_EXISTING } else { 0 }) } == 0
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

/// Same-user Windows protection, matching the existing DPAPI decryptor.
/// No plaintext file or subprocess. Unsupported platforms fail closed.
#[cfg(windows)]
pub(crate) fn blackchpok_protect_user_secret(secret:&[u8])->io::Result<Vec<u8>>{
    use std::{ffi::c_void,ptr};
    #[repr(C)]struct Blob{len:u32,data:*mut u8}
    #[link(name="crypt32")]extern "system"{
        fn CryptProtectData(input:*const Blob,description:*const u16,entropy:*const Blob,reserved:*mut c_void,prompt:*mut c_void,flags:u32,output:*mut Blob)->i32;
    }
    #[link(name="kernel32")]extern "system"{fn LocalFree(p:*mut c_void)->*mut c_void;}
    if !(1..=256).contains(&secret.len()){return Err(io::Error::new(io::ErrorKind::InvalidInput,"Invalid credential length"));}
    let mut input=secret.to_vec();
    let source=Blob{len:input.len() as u32,data:input.as_mut_ptr()};
    let mut output=Blob{len:0,data:ptr::null_mut()};
    // SAFETY: owned bounded input and output, same-user DPAPI, no UI,
    // entropy or machine scope. Free the OS allocation on every path.
    let ok=unsafe{CryptProtectData(&source,ptr::null(),ptr::null(),ptr::null_mut(),ptr::null_mut(),1,&mut output)};
    for b in &mut input{unsafe{ptr::write_volatile(b,0);}}
    let result=if ok!=0&&!output.data.is_null()&&(1..=65536).contains(&output.len){
        Ok(unsafe{std::slice::from_raw_parts(output.data,output.len as usize)}.to_vec())
    }else{Err(io::Error::other("Windows credential protection failed"))};
    if !output.data.is_null(){unsafe{LocalFree(output.data.cast());}}
    result
}
#[cfg(not(windows))]
pub(crate) fn blackchpok_protect_user_secret(_:&[u8])->io::Result<Vec<u8>>{
    Err(io::Error::new(io::ErrorKind::Unsupported,"Native credential protection unavailable"))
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

#[cfg(test)]
mod staged_publication_tests{
    use super::*;
    #[test]
    fn no_replace_preserves_existing_and_platform_source_semantics(){
        let dir=std::env::temp_dir().join(format!("chpok-publish-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let _guard=Cleanup(dir.clone());
        let source=dir.join("stage");let dest=dir.join("active");
        fs::write(&source,b"new").unwrap();fs::write(&dest,b"old").unwrap();
        assert_eq!(publish_staged(&source,&dest,false).unwrap_err().kind(),io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&dest).unwrap(),b"old");
        assert_eq!(fs::read(&source).unwrap(),b"new");
        fs::remove_file(&dest).unwrap();
        publish_staged(&source,&dest,false).unwrap();
        assert_eq!(fs::read(&dest).unwrap(),b"new");
        #[cfg(unix)] assert!(source.is_file());
        #[cfg(windows)] assert!(!source.exists());
        let other=dir.join("other");fs::create_dir(&other).unwrap();
        let staged=dir.join("second");fs::write(&staged,b"second").unwrap();
        assert_eq!(publish_staged(&staged,&other.join("wrong"),true).unwrap_err().kind(),io::ErrorKind::InvalidInput);
        publish_replace(&staged,&dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(),b"second");
    }
}

// Legacy Rust API names refer to the same function items.
pub(crate) use self::blackchpok_writer_options as writer_options;
pub(crate) use self::blackchpok_lock_writer as lock_writer;
pub(crate) use self::blackchpok_unlock_writer as unlock_writer;
pub(crate) use self::blackchpok_publish_replace as publish_replace;
pub(crate) use self::blackchpok_publish_staged as publish_staged;
pub(crate) use self::blackchpok_protect_user_secret as protect_user_secret;
pub(crate) use self::blackchpok_sync_directory as sync_directory;
pub(crate) use self::blackchpok_publish_existing_edit as publish_existing_edit;
