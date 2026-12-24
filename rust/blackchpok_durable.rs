//! Narrow OS durability primitives for native trusted-profile stores.
//! A successful flush is not proof that hardware honors it. File locking
//! serializes cooperating processes; it is not a hostile same-user sandbox.

use std::{fs::{self, File, OpenOptions}, io, path::Path};

// Read-only bounded evidence for existing protected stores. The caller
// supplies a trusted root; this is not a hostile same-user sandbox.
#[derive(Clone,Copy,PartialEq,Eq)]
struct BlackchpokFileIdentity([u64;8]);
pub(crate) struct BlackchpokVerifiedRead{
    pub(crate) bytes:Vec<u8>,
    identity:BlackchpokFileIdentity,
}
impl BlackchpokVerifiedRead{
    pub(crate) fn blackchpok_same_file(&self,other:&Self)->bool{
        self.identity.0[..2]==other.identity.0[..2]
    }
}
fn blackchpok_read_denied()->io::Error{
    io::Error::new(io::ErrorKind::PermissionDenied,"Verified file read refused")
}
fn blackchpok_is_link(info:&fs::Metadata)->bool{
    if info.file_type().is_symlink(){return true;}
    #[cfg(windows)]{
        use std::os::windows::fs::MetadataExt;
        if info.file_attributes()&0x400!=0{return true;}
    }
    false
}
// Only explicit Publisher setup creates this fixed child directory.
// Existing root is required, links/reparse points and alternate names
// are refused. Cooperating local users only; not a hostile-user sandbox.
#[cfg(any(windows,test))]
pub(crate) fn blackchpok_prepare_publication_root(root:&Path)->io::Result<std::path::PathBuf>{
    let info=fs::symlink_metadata(root)?;
    if !info.is_dir()||blackchpok_is_link(&info){return Err(blackchpok_read_denied());}
    let parent=root.canonicalize()?;
    let child=parent.join("public_publisher");
    match fs::create_dir(&child){
        Ok(())=>(),
        Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>(),
        Err(e)=>return Err(e),
    }
    let info=fs::symlink_metadata(&child)?;
    if !info.is_dir()||blackchpok_is_link(&info)||child.canonicalize()?!=child{
        return Err(blackchpok_read_denied());
    }
    Ok(child)
}
pub(crate) fn blackchpok_checked_read_path(root:&Path,relative:&Path)->io::Result<Option<std::path::PathBuf>>{
    use std::path::Component;
    if relative.as_os_str().is_empty()||relative.components().any(|c|!matches!(c,Component::Normal(_))){
        return Err(blackchpok_read_denied());
    }
    let info=fs::symlink_metadata(root)?;
    if !info.is_dir()||blackchpok_is_link(&info){return Err(blackchpok_read_denied());}
    let mut current=root.canonicalize()?;
    let mut parts=relative.components().peekable();
    while let Some(part)=parts.next(){
        current.push(part.as_os_str());
        let info=match fs::symlink_metadata(&current){
            Ok(v)=>v,
            Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(None),
            Err(e)=>return Err(e),
        };
        if blackchpok_is_link(&info)||(if parts.peek().is_some(){!info.is_dir()}else{!info.is_file()}){
            return Err(blackchpok_read_denied());
        }
    }
    if current.canonicalize()?!=current{return Err(blackchpok_read_denied());}
    Ok(Some(current))
}
fn blackchpok_open_verified_read(path:&Path)->io::Result<File>{
    let mut options=OpenOptions::new();
    options.read(true);
    #[cfg(windows)]{
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ; FILE_FLAG_OPEN_REPARSE_POINT.
        options.share_mode(1).custom_flags(0x00200000);
    }
    #[cfg(all(target_os="linux",any(target_arch="x86",target_arch="x86_64")))]{
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0x20000|0x800); // O_NOFOLLOW | O_NONBLOCK
    }
    #[cfg(target_os="macos")]{
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0x100|0x4); // O_NOFOLLOW | O_NONBLOCK
    }
    #[cfg(not(any(windows,target_os="macos",all(target_os="linux",any(target_arch="x86",target_arch="x86_64")))))]
    {return Err(io::Error::new(io::ErrorKind::Unsupported,"Verified file handle unavailable"));}
    #[allow(unreachable_code)]
    options.open(path)
}
#[cfg(any(windows,test))]
fn blackchpok_windows_read_identity_allowed(attributes:u32,links:u32,index:u64,selected_recovery:bool)->bool{
    attributes&(0x10|0x400)==0 &&
        (if index==0{selected_recovery&&links<=1}else{links==1})
}
#[cfg(windows)]
fn blackchpok_read_identity(file:&File)->io::Result<BlackchpokFileIdentity>{
    blackchpok_windows_read_identity(file,false)
}
#[cfg(windows)]
fn blackchpok_windows_read_identity(file:&File,selected_recovery:bool)->io::Result<BlackchpokFileIdentity>{
    use std::{ffi::c_void,os::windows::io::AsRawHandle};
    #[repr(C)]
    struct Info{attributes:u32,created:[u32;2],accessed:[u32;2],written:[u32;2],
        volume:u32,size_hi:u32,size_lo:u32,links:u32,index_hi:u32,index_lo:u32}
    #[link(name="kernel32")]
    extern "system"{
        fn GetFileInformationByHandle(handle:*mut c_void,info:*mut Info)->i32;
        fn GetFileType(handle:*mut c_void)->u32;
    }
    let mut info=std::mem::MaybeUninit::<Info>::uninit();
    let handle=file.as_raw_handle();
    // SAFETY: live owned File handle and valid writable Win32 output.
    if unsafe{GetFileType(handle)}!=1||unsafe{GetFileInformationByHandle(handle,info.as_mut_ptr())}==0{
        return Err(blackchpok_read_denied());
    }
    let info=unsafe{info.assume_init()};
    let join=|hi:u32,lo:u32|(u64::from(hi)<<32)|u64::from(lo);
    let index=join(info.index_hi,info.index_lo);
    if !blackchpok_windows_read_identity_allowed(info.attributes,info.links,index,selected_recovery){
        return Err(blackchpok_read_denied());
    }
    Ok(BlackchpokFileIdentity([u64::from(info.volume),index,join(info.size_hi,info.size_lo),
        join(info.written[1],info.written[0]),u64::from(info.links),u64::from(info.attributes),
        join(info.created[1],info.created[0]),0]))
}
#[cfg(unix)]
fn blackchpok_unix_identity(info:&fs::Metadata)->io::Result<BlackchpokFileIdentity>{
    use std::os::unix::fs::MetadataExt;
    if !info.is_file()||info.nlink()!=1||info.ino()==0{return Err(blackchpok_read_denied());}
    Ok(BlackchpokFileIdentity([info.dev(),info.ino(),info.len(),info.mtime() as u64,
        info.mtime_nsec() as u64,info.ctime() as u64,info.ctime_nsec() as u64,u64::from(info.mode())]))
}
#[cfg(unix)]
fn blackchpok_read_identity(file:&File)->io::Result<BlackchpokFileIdentity>{
    blackchpok_unix_identity(&file.metadata()?)
}
#[cfg(not(any(windows,unix)))]
fn blackchpok_read_identity(_:&File)->io::Result<BlackchpokFileIdentity>{Err(blackchpok_read_denied())}

/// Only a missing path returns None. Unstable identities, links, oversized
/// content and provider failures are errors, never a missing-copy signal.
pub(crate) const BLACKCHPOK_HISTORY_ARCHIVE_LIMIT:usize=4*1024*1024;

pub(crate) fn blackchpok_read_verified_file(root:&Path,relative:&Path,limit:usize)->io::Result<Option<BlackchpokVerifiedRead>>{
    if limit==0||limit>1024*1024{return Err(blackchpok_read_denied());}
    blackchpok_read_verified_bounded(root,relative,limit)
}

// Only the canonical ledger file may use the larger historical parser
// budget. Existing credential and public-envelope read limits stay intact.
#[cfg(any(windows,test))]
pub(crate) fn blackchpok_read_verified_history(root:&Path)->io::Result<Option<BlackchpokVerifiedRead>>{
    blackchpok_read_verified_bounded(root,Path::new("chpok_ledger.json"),BLACKCHPOK_HISTORY_ARCHIVE_LIMIT)
}
fn blackchpok_read_verified_bounded(root:&Path,relative:&Path,limit:usize)->io::Result<Option<BlackchpokVerifiedRead>>{
    use std::io::Read;
    let Some(path)=blackchpok_checked_read_path(root,relative)? else{return Ok(None)};
    #[cfg(unix)]
    let before=blackchpok_unix_identity(&fs::symlink_metadata(&path)?)?;
    let mut file=blackchpok_open_verified_read(&path)?;
    let identity=blackchpok_read_identity(&file)?;
    #[cfg(unix)]
    if before!=identity{return Err(blackchpok_read_denied());}
    let size=identity.0[2];
    if size==0||size>limit as u64{return Err(blackchpok_read_denied());}
    let mut bytes=Vec::with_capacity(size as usize);
    (&mut file).take(limit as u64+1).read_to_end(&mut bytes)?;
    if bytes.len() as u64!=size||blackchpok_read_identity(&file)?!=identity||
        blackchpok_checked_read_path(root,relative)?.as_ref()!=Some(&path){
        return Err(blackchpok_read_denied());
    }
    let current=blackchpok_open_verified_read(&path)?;
    if blackchpok_read_identity(&current)?!=identity{return Err(blackchpok_read_denied());}
    Ok(Some(BlackchpokVerifiedRead{bytes,identity}))
}


// Recovery input is untrusted credential material, never a trust anchor.
// Best-effort wipe of owned bytes on every exit.
pub(crate) struct BlackchpokRecoveryBytes(Vec<u8>);
impl BlackchpokRecoveryBytes{
    pub(crate) fn blackchpok_bytes(&self)->&[u8]{&self.0[..self.0.len()-1]}
}
impl Drop for BlackchpokRecoveryBytes{
    fn drop(&mut self){
        for byte in &mut self.0{unsafe{std::ptr::write_volatile(byte,0);}}
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}
fn blackchpok_selected_recovery_identity(file:&File)->io::Result<BlackchpokFileIdentity>{
    #[cfg(windows)]{blackchpok_windows_read_identity(file,true)}
    #[cfg(not(windows))]{blackchpok_read_identity(file)}
}
fn blackchpok_recovery_read(file:&mut File,size:usize)->io::Result<BlackchpokRecoveryBytes>{
    use std::io::Read;
    let mut bytes=BlackchpokRecoveryBytes(vec![0;size+1]);
    file.read_exact(&mut bytes.0[..size])?;
    if file.read(&mut bytes.0[size..])?!=0{return Err(blackchpok_read_denied());}
    Ok(bytes)
}
// Do not let the cabinet's typed path initiate an arbitrary SMB/UNC or
// device-namespace open. Explicitly mounted provider drives remain eligible.
pub(crate) fn blackchpok_selected_local_path(path:&Path)->bool{
    if !path.is_absolute(){return false;}
    #[cfg(windows)]{
        use std::path::{Component,Prefix};
        matches!(path.components().next(),Some(Component::Prefix(p))
            if matches!(p.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]{true}
}
#[cfg(all(test,windows))]
#[test]
fn blackchpok_selected_recovery_rejects_unc_and_device_paths(){
    assert!(blackchpok_selected_local_path(Path::new(r"C:\Vault\history.txt")));
    assert!(blackchpok_selected_local_path(Path::new(r"\\?\G:\My Drive\history.txt")));
    for path in [r"\\server\share\history.txt",r"\\?\UNC\server\share\history.txt",
        r"\\.\C:\Vault\history.txt",r"C:history.txt"]{
        assert!(!blackchpok_selected_local_path(Path::new(path)));
    }
}

/// Explicit selected TXT only; two open handles must agree on bounded
/// bytes and identity metadata. A zero Windows file index is allowed only
/// in this lane, not for the generic verified reader or any trusted pin.
pub(crate) fn blackchpok_read_selected_recovery(path:&Path)->io::Result<BlackchpokRecoveryBytes>{
    let name=path.file_name().ok_or_else(blackchpok_read_denied)?;
    if !blackchpok_selected_local_path(path)||name.to_string_lossy().contains(':')||
        !path.extension().and_then(|v|v.to_str()).is_some_and(|v|v.eq_ignore_ascii_case("txt")){
        return Err(blackchpok_read_denied());
    }
    let root=path.parent().ok_or_else(blackchpok_read_denied)?;
    let relative=Path::new(name);
    let candidate=blackchpok_checked_read_path(root,relative)?.ok_or_else(blackchpok_read_denied)?;
    if !blackchpok_selected_local_path(&candidate){return Err(blackchpok_read_denied());}
    #[cfg(unix)]
    let before=blackchpok_unix_identity(&fs::symlink_metadata(&candidate)?)?;
    let mut first=blackchpok_open_verified_read(&candidate)?;
    let identity=blackchpok_selected_recovery_identity(&first)?;
    #[cfg(unix)]
    if before!=identity{return Err(blackchpok_read_denied());}
    let size=identity.0[2];
    if size==0||size>8192{return Err(blackchpok_read_denied());}
    let mut second=blackchpok_open_verified_read(&candidate)?;
    if blackchpok_selected_recovery_identity(&second)?!=identity{return Err(blackchpok_read_denied());}
    let raw=blackchpok_recovery_read(&mut first,size as usize)?;
    let check=blackchpok_recovery_read(&mut second,size as usize)?;
    if raw.blackchpok_bytes()!=check.blackchpok_bytes()||
        blackchpok_selected_recovery_identity(&first)?!=identity||
        blackchpok_selected_recovery_identity(&second)?!=identity||
        blackchpok_checked_read_path(root,relative)?.as_ref()!=Some(&candidate){
        return Err(blackchpok_read_denied());
    }
    let current=blackchpok_open_verified_read(&candidate)?;
    if blackchpok_selected_recovery_identity(&current)?!=identity{return Err(blackchpok_read_denied());}
    Ok(raw)
}
#[cfg(test)]
#[test]
fn blackchpok_virtual_recovery_identity_never_weakens_generic_reads(){
    assert!(blackchpok_windows_read_identity_allowed(0,1,7,false));
    for links in [0,1]{
        assert!(!blackchpok_windows_read_identity_allowed(0,links,0,false));
        assert!(blackchpok_windows_read_identity_allowed(0,links,0,true));
    }
    for attrs in [0x10,0x400]{
        assert!(!blackchpok_windows_read_identity_allowed(attrs,1,0,true));
        assert!(!blackchpok_windows_read_identity_allowed(attrs,1,7,true));
    }
    assert!(!blackchpok_windows_read_identity_allowed(0,2,0,true));
    assert!(!blackchpok_windows_read_identity_allowed(0,0,7,true));
}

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

/// Fixed-name exclusive writer marker in an existing trusted directory.
/// Never truncate or delete the marker. Windows share_mode(0) holds the
/// lease until the owned File drops. Reuse handle identity checks to reject
/// hard links, devices and reparse points. This is a cooperating-writer
/// lock, not a sandbox against same-user mutation of parent directories.
#[cfg(windows)]
pub(crate) fn blackchpok_open_publication_writer(root:&Path)->io::Result<File>{
    blackchpok_open_native_writer_marker(root,Path::new(".native_publisher.lock"))
}

/// The existing Python checkpoint namespace uses this same fixed marker.
/// An exclusive read/write handle conflicts with another cooperating
/// reader/writer's open handle, including the legacy Python lock holder.
/// No network operation may hold this checkpoint lease.
#[cfg(windows)]
pub(crate) fn blackchpok_open_checkpoint_writer(root:&Path)->io::Result<File>{
    blackchpok_open_native_writer_marker(root,Path::new(".native_checkpoint.lock"))
}

#[cfg(windows)]
fn blackchpok_open_native_writer_marker(root:&Path,relative:&Path)->io::Result<File>{
    use std::os::windows::fs::OpenOptionsExt;
    let existing=blackchpok_checked_read_path(root,relative)?;
    let path=match &existing{
        Some(path)=>path.clone(),
        None=>root.canonicalize()?.join(relative),
    };
    let mut options=blackchpok_writer_options(existing.is_none());
    options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    let file=options.open(path)?;
    blackchpok_read_identity(&file)?;
    blackchpok_lock_writer(&file)?;
    Ok(file)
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
    #[cfg(any(windows,target_os="macos",all(target_os="linux",any(target_arch="x86",target_arch="x86_64"))))]
    #[test]
    fn blackchpok_verified_reader_preserves_bounded_exact_bytes(){
        let dir=std::env::temp_dir().join(format!("blackchpok-read-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let _guard=Cleanup(dir.clone());
        let name=Path::new("fixture.enc");
        assert!(blackchpok_read_verified_file(&dir,name,32).unwrap().is_none());
        fs::write(dir.join(name),b"ciphertext fixture").unwrap();
        let first=blackchpok_read_verified_file(&dir,name,32).unwrap().unwrap();
        let second=blackchpok_read_verified_file(&dir,name,32).unwrap().unwrap();
        assert_eq!(first.bytes,b"ciphertext fixture");
        assert!(first.blackchpok_same_file(&second));
        assert!(blackchpok_read_verified_file(&dir,name,3).is_err());
        assert!(blackchpok_read_verified_file(&dir,Path::new("../fixture.enc"),32).is_err());
        fs::create_dir(dir.join("directory")).unwrap();
        assert!(blackchpok_read_verified_file(&dir,Path::new("directory"),32).is_err());
        let link=dir.join("alias.enc");
        if fs::hard_link(dir.join(name),&link).is_ok(){
            assert!(blackchpok_read_verified_file(&dir,name,32).is_err());
            fs::remove_file(link).unwrap();
        }
        #[cfg(unix)]{
            std::os::unix::fs::symlink(dir.join(name),dir.join("symbolic.enc")).unwrap();
            assert!(blackchpok_read_verified_file(&dir,Path::new("symbolic.enc"),32).is_err());
        }
        assert_eq!(fs::read(dir.join(name)).unwrap(),b"ciphertext fixture");
    }
    #[cfg(windows)]
    #[test]
    fn blackchpok_checkpoint_lease_excludes_legacy_handles_and_preserves_marker(){
        use std::os::windows::fs::OpenOptionsExt;
        let dir=std::env::temp_dir().join(format!("blackchpok-checkpoint-lock-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&dir).unwrap();
        struct BlackchpokLockFixture(std::path::PathBuf);
        impl Drop for BlackchpokLockFixture{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let _fixture=BlackchpokLockFixture(dir.clone());
        let marker=dir.join(".native_checkpoint.lock");
        fs::write(&marker,b"fixture marker").unwrap();
        let legacy=OpenOptions::new().read(true).write(true).share_mode(3).open(&marker).unwrap();
        assert!(blackchpok_open_checkpoint_writer(&dir).is_err());
        drop(legacy);
        let lease=blackchpok_open_checkpoint_writer(&dir).unwrap();
        assert!(OpenOptions::new().read(true).write(true).share_mode(3).open(&marker).is_err());
        assert!(blackchpok_open_checkpoint_writer(&dir).is_err());
        // Publisher and wallet checkpoint namespaces remain separate.
        let publisher=blackchpok_open_publication_writer(&dir).unwrap();
        drop(publisher);
        drop(lease);
        assert_eq!(fs::read(&marker).unwrap(),b"fixture marker");
        let reopened=blackchpok_open_checkpoint_writer(&dir).unwrap();
        drop(reopened);
        assert!(marker.is_file());
    }
    #[test]
    fn blackchpok_publication_root_is_fixed_and_non_destructive(){
        let dir=std::env::temp_dir().join(format!("blackchpok-publisher-root-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&dir).unwrap();
        struct BlackchpokRootFixture(std::path::PathBuf);
        impl Drop for BlackchpokRootFixture{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let _fixture=BlackchpokRootFixture(dir.clone());
        assert!(blackchpok_prepare_publication_root(&dir.join("missing")).is_err());
        let child=dir.join("public_publisher");
        fs::write(&child,b"existing file").unwrap();
        assert!(blackchpok_prepare_publication_root(&dir).is_err());
        assert_eq!(fs::read(&child).unwrap(),b"existing file");
        fs::remove_file(&child).unwrap();
        let first=blackchpok_prepare_publication_root(&dir).unwrap();
        assert_eq!(first,dir.canonicalize().unwrap().join("public_publisher"));
        fs::write(first.join("retained"),b"evidence").unwrap();
        assert_eq!(blackchpok_prepare_publication_root(&dir).unwrap(),first);
        assert_eq!(fs::read(first.join("retained")).unwrap(),b"evidence");
        #[cfg(unix)]{
            fs::rename(&first,dir.join("other")).unwrap();
            std::os::unix::fs::symlink(dir.join("other"),&child).unwrap();
            assert!(blackchpok_prepare_publication_root(&dir).is_err());
        }
    }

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
