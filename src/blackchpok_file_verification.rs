//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-FILE-VERIFICATION; STATE=IMPLEMENTED_UNVERIFIED
//! Shared read-only file verification, independent of the IDE and TLS caller.
//! Existing native filesystem checks and OS digest provider; no execution authority.
#![deny(unsafe_code)]
use std::{fs::{self,File,Metadata,OpenOptions},io,path::Path,sync::atomic::AtomicBool};
use crate::blackchpok_os_sha256::{blackchpok_sha256,blackchpok_sha256_cancellable};
fn blackchpok_invalid()->io::Error{io::ErrorKind::InvalidData.into()}
fn blackchpok_denied()->io::Error{io::ErrorKind::PermissionDenied.into()}

pub(crate) fn blackchpok_linked(m: &Metadata) -> bool {
    if m.file_type().is_symlink() { return true; }
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 { return true; }
    }
    #[cfg(unix)] {
        use std::os::unix::fs::MetadataExt;
        if m.is_file() && m.nlink() != 1 { return true; }
    }
    false
}

#[cfg(unix)]
pub(crate) fn blackchpok_same_revision(a: &Metadata, b: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (a.dev(), a.ino(), a.mode(), a.nlink(), a.len(), a.mtime(), a.mtime_nsec(), a.ctime(), a.ctime_nsec())
        == (b.dev(), b.ino(), b.mode(), b.nlink(), b.len(), b.mtime(), b.mtime_nsec(), b.ctime(), b.ctime_nsec())
}
#[cfg(windows)]
pub(crate) fn blackchpok_same_revision(a: &Metadata, b: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    (a.file_attributes(), a.creation_time(), a.last_write_time(), a.file_size())
        == (b.file_attributes(), b.creation_time(), b.last_write_time(), b.file_size())
}
#[cfg(not(any(unix, windows)))]
pub(crate) fn blackchpok_same_revision(_: &Metadata, _: &Metadata) -> bool { false }

#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn blackchpok_single_link(file: &File) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use std::ffi::c_void;
    // BY_HANDLE_FILE_INFORMATION: 13 DWORDs, with FILETIME pairs.
    #[repr(C)]
    struct Info {
        attributes: u32, creation: [u32;2], access: [u32;2], write: [u32;2],
        volume: u32, size_high: u32, size_low: u32, links: u32, index_high: u32, index_low: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(handle: *mut c_void, info: *mut Info) -> i32;
    }
    let mut info = std::mem::MaybeUninit::<Info>::uninit();
    // SAFETY: valid owned file handle and correctly laid out writable struct.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful Win32 call initialized the entire structure.
    let info = unsafe { info.assume_init() };
    Ok(info.links == 1 && info.attributes & 0x400 == 0)
}
#[cfg(not(windows))]
pub(crate) fn blackchpok_single_link(file: &File) -> io::Result<bool> { Ok(!blackchpok_linked(&file.metadata()?)) }

pub(crate) fn blackchpok_open_read(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")] {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0x20000 | 0x800); // O_NOFOLLOW | O_NONBLOCK
    }
    #[cfg(target_os = "macos")] {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0x100 | 0x4); // O_NOFOLLOW | O_NONBLOCK
    }
    #[cfg(windows)] {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1).custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    options.open(path)
}
pub(crate) fn blackchpok_open_exact(path:&Path,max:u64)->io::Result<File>{
    let before=fs::symlink_metadata(path)?;
    if !before.is_file()||blackchpok_linked(&before)||before.len()==0||before.len()>max{
        return Err(blackchpok_denied());
    }
    let file=blackchpok_open_read(path)?;
    if !blackchpok_single_link(&file)?||!blackchpok_same_revision(&before,&file.metadata()?){
        return Err(blackchpok_denied());
    }
    Ok(file)
}
pub(crate) fn blackchpok_check_digest(file:&mut File,path:&Path,expected:[u8;32],stop:Option<&AtomicBool>)->io::Result<()>{
    let before=file.metadata()?;
    let actual=match stop{Some(stop)=>blackchpok_sha256_cancellable(file,stop)?,None=>blackchpok_sha256(file)?};
    if actual!=expected{return Err(blackchpok_invalid());}
    if !blackchpok_single_link(file)?||!blackchpok_same_revision(&before,&file.metadata()?)
        ||!blackchpok_same_revision(&before,&fs::symlink_metadata(path)?){
        return Err(blackchpok_denied());
    }
    Ok(())
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_shared_file_verification_rejects_wrong_digest_and_size(){
        let root=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_shared_file_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        struct BlackChpokTemp(std::path::PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let root=BlackChpokTemp(root);
        let path=root.0.join("fixture.bin");
        fs::write(&path,b"abc").unwrap();
        assert!(blackchpok_open_exact(&path,2).is_err());
        let mut file=blackchpok_open_exact(&path,3).unwrap();
        let pin=crate::blackchpok_os_sha256::blackchpok_sha256_bytes(b"abc").unwrap();
        assert!(blackchpok_check_digest(&mut file,&path,[0;32],None).is_err());
        blackchpok_check_digest(&mut file,&path,pin,None).unwrap();
        let cancel=AtomicBool::new(true);
        assert!(blackchpok_check_digest(&mut file,&path,pin,Some(&cancel)).is_err());
        drop(file);
        #[cfg(unix)]{
            let link=root.0.join("alias.bin");
            std::os::unix::fs::symlink(&path,&link).unwrap();
            assert!(blackchpok_open_exact(&link,3).is_err());
            fs::hard_link(&path,root.0.join("hard.bin")).unwrap();
            assert!(blackchpok_open_exact(&path,3).is_err());
        }
    }
}
