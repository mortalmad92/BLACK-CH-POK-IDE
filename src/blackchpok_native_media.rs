//! First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-NATIVE-MEDIA; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: conservative local USB volume observation and ordinary unmount.
//! INVARIANT: discovery is not authorization; no force, elevation or formatting.
//! BOUNDARY: current OS mount observations, not hardware identity or hostile-OS defense.
//! HANDOFF: docs/blackchpok_handoff.md
use std::{io,path::{Path,PathBuf}};

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BlackChpokNativeVolume {
    mount:PathBuf,
    identity:String,
    device:String,
    available:u64,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokNativeRemoval { VolumeUnmounted, DeviceRemovalAccepted, SystemRemovalRequired }
fn blackchpok_invalid()->io::Error { io::ErrorKind::InvalidData.into() }
fn blackchpok_denied()->io::Error { io::ErrorKind::PermissionDenied.into() }
fn blackchpok_changed()->io::Error { io::ErrorKind::NotFound.into() }
impl BlackChpokNativeVolume {
    pub fn blackchpok_mount(&self)->&Path{&self.mount}
    pub fn blackchpok_available(&self)->u64{self.available}
    /// Current OS identity and device locator, never an authentication factor.
    #[allow(dead_code)]
    pub fn blackchpok_observation(&self)->(&str,&str){(&self.identity,&self.device)}
    fn blackchpok_same(&self,other:&Self)->bool{
        self.mount==other.mount&&self.identity==other.identity&&self.device==other.device
    }
    /// Fresh OS observation for the exact selected archive directory.
    /// Refuse nested/foreign mounts, changed device, unknown capacity.
    pub fn blackchpok_refresh(&self,root:&Path)->io::Result<Self>{
        let now=blackchpok_platform::blackchpok_probe(root)?;
        if !self.blackchpok_same(&now){return Err(blackchpok_changed());}
        Ok(now)
    }
    /// Ordinary volume unmount only. Never power off an entire multi-volume
    /// drive or force unmount. Windows requests only a uniquely matched
    /// removable volume devnode; unsupported mappings use the system UI.
    pub fn blackchpok_unmount(&self,consent:bool)->io::Result<BlackChpokNativeRemoval>{
        if !consent{return Err(blackchpok_denied());}
        self.blackchpok_refresh(&self.mount)?;
        blackchpok_platform::blackchpok_unmount(self)
    }
}
/// OS available bytes for an explicitly provisioned existing directory.
/// Does not authorize a write, reserve blocks or change OS quota policy.
pub fn blackchpok_disk_available(root:&Path)->io::Result<u64>{
    if !root.is_absolute(){return Err(blackchpok_denied());}
    let root=std::fs::canonicalize(root)?;
    if !root.is_dir(){return Err(blackchpok_denied());}
    #[cfg(windows)]
    {blackchpok_platform::blackchpok_disk_available(&root)}
    #[cfg(any(target_os="linux",target_os="macos"))]
    {
        #[cfg(target_os="linux")]
        let program="/usr/bin/df";
        #[cfg(target_os="macos")]
        let program="/bin/df";
        let raw=blackchpok_run(program,&[std::ffi::OsStr::new("-Pk"),root.as_os_str()])?;
        let text=std::str::from_utf8(&raw).map_err(|_|blackchpok_invalid())?;
        let device=text.lines().nth(1).and_then(|l|l.split_whitespace().next()).ok_or_else(blackchpok_invalid)?;
        blackchpok_df(&raw,device)
    }
    #[cfg(not(any(windows,target_os="linux",target_os="macos")))]
    {Err(io::ErrorKind::Unsupported.into())}
}
pub fn blackchpok_scan()->io::Result<Vec<BlackChpokNativeVolume>>{
    blackchpok_platform::blackchpok_scan()
}

#[cfg(any(target_os="linux",target_os="macos"))]
fn blackchpok_run(program:&str,args:&[&std::ffi::OsStr])->io::Result<Vec<u8>>{
    use std::{io::Read,process::{Command,Stdio},sync::mpsc,thread,time::{Duration,Instant}};
    // Call only fixed absolute system executables and separate arguments.
    // No shell, inherited PATH, interactive input or unbounded output.
    let mut child=Command::new(program).args(args).env_clear().env("LC_ALL","C")
        .env("PATH","/usr/bin:/bin:/usr/sbin:/sbin")
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let output=child.stdout.take().ok_or_else(blackchpok_invalid)?;
    let (send,receive)=mpsc::sync_channel(1);
    if thread::Builder::new().name("blackchpok_media_output".into()).spawn(move||{
        let mut bytes=Vec::new();
        let result=output.take(131_073).read_to_end(&mut bytes).and_then(|_|{
            if bytes.len()>131_072{Err(blackchpok_invalid())}else{Ok(bytes)}
        });
        let _=send.send(result);
    }).is_err(){
        let _=child.kill();let _=child.wait();
        return Err(io::ErrorKind::Other.into());
    }
    let deadline=Instant::now()+Duration::from_secs(8);
    loop{
        match child.try_wait(){
            Ok(Some(status))=>{
                if !status.success(){return Err(blackchpok_denied());}
                return receive.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .map_err(|_|io::Error::from(io::ErrorKind::TimedOut))?;
            }
            Ok(None) if Instant::now()<deadline=>thread::sleep(Duration::from_millis(20)),
            result=>{
                let _=child.kill();let _=child.wait();
                return Err(result.err().unwrap_or_else(||io::ErrorKind::TimedOut.into()));
            }
        }
    }
}
#[cfg(any(target_os="linux",target_os="macos"))]
fn blackchpok_df(raw:&[u8],device:&str)->io::Result<u64>{
    // POSIX df -Pk, one mounted filesystem, 1024-byte units.
    let text=std::str::from_utf8(raw).map_err(|_|blackchpok_invalid())?;
    let mut lines=text.lines();
    lines.next().ok_or_else(blackchpok_invalid)?;
    let mut cols=lines.next().ok_or_else(blackchpok_invalid)?.split_whitespace();
    if cols.next()!=Some(device)||lines.any(|l|!l.trim().is_empty()){return Err(blackchpok_invalid());}
    let total=cols.next().and_then(|s|s.parse::<u64>().ok()).ok_or_else(blackchpok_invalid)?;
    let used=cols.next().and_then(|s|s.parse::<u64>().ok()).ok_or_else(blackchpok_invalid)?;
    let available=cols.next().and_then(|s|s.parse::<u64>().ok()).ok_or_else(blackchpok_invalid)?;
    let percent=cols.next().ok_or_else(blackchpok_invalid)?;
    if total==0||used>total||available>total||!percent.ends_with('%')||cols.next().is_none(){
        return Err(blackchpok_invalid());
    }
    available.checked_mul(1024).ok_or_else(blackchpok_invalid)
}

#[cfg(target_os="linux")]
mod blackchpok_platform{
    use super::*;
    use std::{ffi::{OsStr,OsString},fs,io::Read,os::unix::{ffi::OsStringExt,fs::FileTypeExt}};
    struct BlackChpokMount {id:String,dev:String,root:PathBuf,mount:PathBuf,source:String,kind:String}
    fn blackchpok_path(raw:&str)->io::Result<PathBuf>{
        let mut bytes=Vec::new();let mut input=raw.as_bytes();
        while !input.is_empty(){
            if input[0]==b'\\'{
                let value=match input.get(1..4){
                    Some(b"040")=>b' ',Some(b"011")=>b'\t',Some(b"012")=>b'\n',
                    Some(b"134")=>b'\\',_=>return Err(blackchpok_invalid()),
                };
                bytes.push(value);input=&input[4..];
            }else{bytes.push(input[0]);input=&input[1..];}
        }
        let path=PathBuf::from(OsString::from_vec(bytes));
        if !path.is_absolute(){return Err(blackchpok_invalid());}Ok(path)
    }
    fn blackchpok_mounts(raw:&str)->io::Result<Vec<BlackChpokMount>>{
        let mut rows=Vec::new();
        for line in raw.lines(){
            if rows.len()>=4096{return Err(blackchpok_invalid());}
            let (before,after)=line.split_once(" - ").ok_or_else(blackchpok_invalid)?;
            let mut b=before.split_whitespace();let mut a=after.split_whitespace();
            let id=b.next().ok_or_else(blackchpok_invalid)?;
            let _parent=b.next().ok_or_else(blackchpok_invalid)?;
            let dev=b.next().ok_or_else(blackchpok_invalid)?;
            let root=blackchpok_path(b.next().ok_or_else(blackchpok_invalid)?)?;
            let mount=blackchpok_path(b.next().ok_or_else(blackchpok_invalid)?)?;
            let kind=a.next().ok_or_else(blackchpok_invalid)?;
            let source=a.next().ok_or_else(blackchpok_invalid)?;
            let (major,minor)=dev.split_once(':').ok_or_else(blackchpok_invalid)?;
            if id.parse::<u64>().is_err()||major.parse::<u32>().is_err()||minor.parse::<u32>().is_err(){
                return Err(blackchpok_invalid());
            }
            rows.push(BlackChpokMount{id:id.into(),dev:dev.into(),root,mount,source:source.into(),kind:kind.into()});
        }
        Ok(rows)
    }
    fn blackchpok_table()->io::Result<Vec<BlackChpokMount>>{
        let mut raw=Vec::new();
        fs::File::open("/proc/self/mountinfo")?.take(1_048_577).read_to_end(&mut raw)?;
        if raw.len()>1_048_576{return Err(blackchpok_invalid());}
        blackchpok_mounts(std::str::from_utf8(&raw).map_err(|_|blackchpok_invalid())?)
    }
    fn blackchpok_usb(row:&BlackChpokMount)->io::Result<String>{
        if row.root!=Path::new("/")||!["/media","/run/media","/mnt"].iter()
            .any(|p|row.mount.starts_with(p)&&row.mount!=Path::new(p))
            ||!["vfat","exfat","msdos","ntfs","ntfs3","fuseblk","ext4","xfs"].contains(&row.kind.as_str())
            ||!row.source.starts_with("/dev/"){return Err(blackchpok_denied());}
        let dev=fs::canonicalize(&row.source)?;
        if !dev.starts_with("/dev")||!fs::metadata(&dev)?.file_type().is_block_device(){
            return Err(blackchpok_denied());
        }
        let name=dev.file_name().and_then(OsStr::to_str).ok_or_else(blackchpok_invalid)?;
        if !name.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'||b==b'-'){return Err(blackchpok_denied());}
        let sys=fs::canonicalize(Path::new("/sys/dev/block").join(&row.dev))?;
        if !sys.starts_with("/sys/devices")||fs::canonicalize(Path::new("/sys/class/block").join(name))?!=sys{
            return Err(blackchpok_denied());
        }
        if !sys.ancestors().take(32).any(|p|fs::canonicalize(p.join("subsystem")).ok().as_deref()==Some(Path::new("/sys/bus/usb"))){
            return Err(blackchpok_denied());
        }
        Ok(format!("{}:{}:{}",row.id,row.dev,sys.display()))
    }
    fn blackchpok_from(row:&BlackChpokMount,root:&Path)->io::Result<BlackChpokNativeVolume>{
        let identity=blackchpok_usb(row)?;
        let output=blackchpok_run("/usr/bin/df",&[OsStr::new("-Pk"),root.as_os_str()])?;
        let available=blackchpok_df(&output,&row.source)?;
        Ok(BlackChpokNativeVolume{mount:row.mount.clone(),identity,device:row.source.clone(),available})
    }
    pub(super) fn blackchpok_probe(root:&Path)->io::Result<BlackChpokNativeVolume>{
        let root=fs::canonicalize(root)?;
        let table=blackchpok_table()?;
        let row=table.iter().filter(|m|root.starts_with(&m.mount))
            .max_by_key(|m|m.mount.components().count()).ok_or_else(blackchpok_changed)?;
        // Ambiguous duplicate mount/device, bind mount or nested foreign
        // filesystem cannot be selected for automatic unmount.
        if table.iter().filter(|m|m.mount==row.mount||m.dev==row.dev).count()!=1{
            return Err(blackchpok_denied());
        }
        blackchpok_from(row,&root)
    }
    pub(super) fn blackchpok_scan()->io::Result<Vec<BlackChpokNativeVolume>>{
        let table=blackchpok_table()?;
        let mut volumes=Vec::new();
        for row in table.iter().filter(|m|blackchpok_usb(m).is_ok()).take(16){
            if let Ok(v)=blackchpok_probe(&row.mount){volumes.push(v);}
        }
        Ok(volumes)
    }
    pub(super) fn blackchpok_unmount(volume:&BlackChpokNativeVolume)->io::Result<BlackChpokNativeRemoval>{
        if blackchpok_table()?.iter().any(|m|m.mount!=volume.mount&&m.mount.starts_with(&volume.mount)){
            return Err(blackchpok_denied());
        }
        blackchpok_run("/usr/bin/udisksctl",&[OsStr::new("unmount"),OsStr::new("--block-device"),
            OsStr::new(&volume.device),OsStr::new("--no-user-interaction")])?;
        if blackchpok_table()?.iter().any(|m|m.mount==volume.mount||m.source==volume.device){
            return Err(blackchpok_denied());
        }
        Ok(BlackChpokNativeRemoval::VolumeUnmounted)
    }
    #[cfg(test)]
    mod blackchpok_tests{
        use super::*;
        #[test]
        fn blackchpok_mount_paths_and_malformed_records(){
            let rows=blackchpok_mounts("31 20 8:17 / /run/media/user/My\\040USB rw - exfat /dev/sdb1 rw\n").unwrap();
            assert_eq!(rows[0].mount,Path::new("/run/media/user/My USB"));
            assert_eq!(rows[0].dev,"8:17");
            assert!(blackchpok_mounts("31 20 bad / /mnt/test rw - exfat /dev/sdb1 rw").is_err());
            assert!(blackchpok_path("/mnt/invalid\\777").is_err());
        }
    }
}

#[cfg(target_os="macos")]
mod blackchpok_platform{
    use super::*;
    use std::{ffi::OsStr,fs};
    // Deliberately narrow reader of scalar fields from trusted diskutil
    // plist output. No XML expansion, recursion or arbitrary deserialization.
    // Unknown/escaped values are unsupported rather than guessed.
    fn blackchpok_field<'a>(text:&'a str,key:&str)->io::Result<&'a str>{
        let tag=format!("<key>{key}</key>");
        let mut matches=text.match_indices(&tag);
        let (i,_)=matches.next().ok_or_else(blackchpok_invalid)?;
        if matches.next().is_some(){return Err(blackchpok_invalid());}
        Ok(text[i+tag.len()..].trim_start())
    }
    fn blackchpok_string<'a>(text:&'a str,key:&str)->io::Result<&'a str>{
        let field=blackchpok_field(text,key)?.strip_prefix("<string>").ok_or_else(blackchpok_invalid)?;
        let value=field.split_once("</string>").ok_or_else(blackchpok_invalid)?.0;
        if value.is_empty()||value.len()>4096||value.chars().any(|c|c.is_control()||matches!(c,'&'|'<'|'>')){
            return Err(blackchpok_invalid());
        }
        Ok(value)
    }
    fn blackchpok_disk(id:&str)->bool{
        let Some(tail)=id.strip_prefix("disk")else{return false;};
        let mut parts=tail.split('s');
        let valid=|s:&str|!s.is_empty()&&s.len()<=6&&s.bytes().all(|b|b.is_ascii_digit());
        parts.next().is_some_and(valid)&&parts.next().is_some_and(valid)&&parts.all(valid)&&id.len()<=32
    }
    fn blackchpok_info(mount:&Path)->io::Result<(String,String)>{
        let raw=blackchpok_run("/usr/sbin/diskutil",&[OsStr::new("info"),OsStr::new("-plist"),mount.as_os_str()])?;
        let text=std::str::from_utf8(&raw).map_err(|_|blackchpok_invalid())?;
        if !blackchpok_field(text,"Internal")?.starts_with("<false/>")
            ||blackchpok_string(text,"BusProtocol")?!="USB"
            ||Path::new(blackchpok_string(text,"MountPoint")?)!=mount{
            return Err(blackchpok_denied());
        }
        let id=blackchpok_string(text,"DeviceIdentifier")?;
        let uuid=blackchpok_string(text,"VolumeUUID")?;
        if !blackchpok_disk(id)||!uuid.bytes().all(|b|b.is_ascii_hexdigit()||b==b'-'){return Err(blackchpok_denied());}
        Ok((format!("{id}:{uuid}"),format!("/dev/{id}")))
    }
    pub(super) fn blackchpok_probe(root:&Path)->io::Result<BlackChpokNativeVolume>{
        use std::os::unix::fs::MetadataExt;
        let root=fs::canonicalize(root)?;
        let child=root.strip_prefix("/Volumes").map_err(|_|blackchpok_denied())?.components()
            .next().ok_or_else(blackchpok_denied)?;
        let mount=Path::new("/Volumes").join(child.as_os_str());
        if fs::canonicalize(&mount)?!=mount||fs::metadata(&mount)?.dev()!=fs::metadata(&root)?.dev(){
            return Err(blackchpok_denied());
        }
        let (identity,device)=blackchpok_info(&mount)?;
        let raw=blackchpok_run("/bin/df",&[OsStr::new("-Pk"),root.as_os_str()])?;
        let available=blackchpok_df(&raw,&device)?;
        Ok(BlackChpokNativeVolume{mount,identity,device,available})
    }
    pub(super) fn blackchpok_scan()->io::Result<Vec<BlackChpokNativeVolume>>{
        let mut volumes=Vec::new();
        for entry in fs::read_dir("/Volumes")?.take(16){
            if let Ok(v)=blackchpok_probe(&entry?.path()){volumes.push(v);}
        }
        Ok(volumes)
    }
    pub(super) fn blackchpok_unmount(volume:&BlackChpokNativeVolume)->io::Result<BlackChpokNativeRemoval>{
        blackchpok_run("/usr/sbin/diskutil",&[OsStr::new("unmount"),OsStr::new(&volume.device)])?;
        // Successful diskutil unmount is the OS acknowledgement, not a
        // physical eject, full-drive poweroff or guarantee against remount.
        Ok(BlackChpokNativeRemoval::VolumeUnmounted)
    }
    #[cfg(test)]
    mod blackchpok_tests{
        use super::*;
        #[test]
        fn blackchpok_strict_disk_and_plist_fields(){
            assert!(blackchpok_disk("disk4s1"));
            assert!(!blackchpok_disk("disk4"));assert!(!blackchpok_disk("disk4s1 -force"));
            assert_eq!(blackchpok_string("<key>BusProtocol</key><string>USB</string>","BusProtocol").unwrap(),"USB");
            assert!(blackchpok_string("<key>BusProtocol</key><string>USB&amp;</string>","BusProtocol").is_err());
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod blackchpok_platform{
    //! Narrow Win32 storage observation and consent-gated PnP boundary; no raw writes.
    #![deny(unsafe_op_in_unsafe_fn)]
    use super::*;
    use std::{ffi::c_void,fs::{self,OpenOptions},os::windows::{fs::OpenOptionsExt,io::AsRawHandle},
        path::{Component,Prefix}};
    #[link(name="kernel32")]
    extern "system"{
        fn GetLogicalDrives()->u32;
        fn GetDriveTypeW(root:*const u16)->u32;
        fn GetDiskFreeSpaceExW(root:*const u16,available:*mut u64,total:*mut u64,free:*mut u64)->i32;
        fn GetVolumeNameForVolumeMountPointW(root:*const u16,name:*mut u16,len:u32)->i32;
        fn DeviceIoControl(handle:*mut c_void,code:u32,input:*const c_void,input_len:u32,
            output:*mut c_void,output_len:u32,returned:*mut u32,overlapped:*mut c_void)->i32;
    }
    pub(super) fn blackchpok_disk_available(root:&Path)->io::Result<u64>{
        use std::os::windows::ffi::OsStrExt;
        let mut wide:Vec<u16>=root.as_os_str().encode_wide().collect();
        if wide.contains(&0)||wide.len()>32766{return Err(blackchpok_invalid());}
        wide.push(0);
        let (mut available,mut total,mut free)=(0u64,0u64,0u64);
        // SAFETY: NUL-terminated path and distinct initialized output values.
        if unsafe{GetDiskFreeSpaceExW(wide.as_ptr(),&mut available,&mut total,&mut free)}==0{
            return Err(io::Error::last_os_error());
        }
        if total==0||available>total||available>free{return Err(blackchpok_invalid());}
        Ok(available)
    }
    fn blackchpok_drive(path:&Path)->io::Result<u8>{
        match path.components().next(){
            Some(Component::Prefix(prefix))=>match prefix.kind(){
                Prefix::Disk(letter)|Prefix::VerbatimDisk(letter)=>Ok(letter.to_ascii_uppercase()),
                _=>Err(blackchpok_denied()),
            },_=>Err(blackchpok_denied()),
        }
    }
    fn blackchpok_usb_descriptor(bytes:&[u8])->bool{
        // STORAGE_DEVICE_DESCRIPTOR: Size at 4, BusType at 28.
        if bytes.len()<36{return false;}
        let size=u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        size>=36&&size<=bytes.len()&&u32::from_le_bytes(bytes[28..32].try_into().unwrap())==7
    }
    fn blackchpok_info(drive:u8)->io::Result<BlackChpokNativeVolume>{
        if !drive.is_ascii_uppercase(){return Err(blackchpok_denied());}
        let root=[u16::from(drive),58,92,0];
        // SAFETY: NUL-terminated UTF-16 root, synchronous read-only call.
        if !matches!(unsafe{GetDriveTypeW(root.as_ptr())},2|3){return Err(blackchpok_denied());}
        let device=format!(r"\\.\{}:",char::from(drive));
        // Zero desired access, OPEN_EXISTING, share read/write/delete.
        // The only IOCTL is a read-only storage property query.
        let file=OpenOptions::new().access_mode(0).share_mode(7).open(&device)?;
        let query=[0u32;3];let mut out=[0u32;1024];let mut returned=0u32;
        // SAFETY: live handle, distinct aligned initialized buffers with
        // lengths in bytes and synchronous operation (no overlapped pointer).
        if unsafe{DeviceIoControl(file.as_raw_handle(),0x002d1400,query.as_ptr().cast(),12,
            out.as_mut_ptr().cast(),4096,&mut returned,std::ptr::null_mut())}==0{
            return Err(io::Error::last_os_error());
        }
        // SAFETY: initialized 4096-byte buffer, bounded returned length.
        if returned>4096{return Err(blackchpok_invalid());}
        let bytes=unsafe{std::slice::from_raw_parts(out.as_ptr().cast::<u8>(),returned as usize)};
        if !blackchpok_usb_descriptor(bytes){return Err(blackchpok_denied());}
        drop(file);
        let mut guid=[0u16;128];
        // SAFETY: distinct fixed writable array, length in UTF-16 units.
        if unsafe{GetVolumeNameForVolumeMountPointW(root.as_ptr(),guid.as_mut_ptr(),guid.len() as u32)}==0{
            return Err(io::Error::last_os_error());
        }
        let end=guid.iter().position(|v|*v==0).ok_or_else(blackchpok_invalid)?;
        let identity=String::from_utf16(&guid[..end]).map_err(|_|blackchpok_invalid())?;
        if !identity.starts_with(r"\\?\Volume{")||!identity.ends_with("}\\"){return Err(blackchpok_invalid());}
        let (mut available,mut total,mut free)=(0u64,0u64,0u64);
        // SAFETY: root and independent writable u64 outputs live for call.
        if unsafe{GetDiskFreeSpaceExW(root.as_ptr(),&mut available,&mut total,&mut free)}==0{
            return Err(io::Error::last_os_error());
        }
        if total==0||available>total||available>free{return Err(blackchpok_invalid());}
        let mount=PathBuf::from(format!("{}:\\",char::from(drive))).canonicalize()?;
        Ok(BlackChpokNativeVolume{mount,identity,device,available})
    }
    pub(super) fn blackchpok_probe(root:&Path)->io::Result<BlackChpokNativeVolume>{
        use std::os::windows::fs::MetadataExt;
        let root=fs::canonicalize(root)?;
        let volume=blackchpok_info(blackchpok_drive(&root)?)?;
        if !root.starts_with(&volume.mount){return Err(blackchpok_denied());}
        // Reject all observed reparse ancestors below the drive root,
        // including directory mount points and junctions.
        for p in root.ancestors().take_while(|p|*p!=volume.mount.as_path()){
            if fs::symlink_metadata(p)?.file_attributes()&0x400!=0{return Err(blackchpok_denied());}
        }
        Ok(volume)
    }
    pub(super) fn blackchpok_scan()->io::Result<Vec<BlackChpokNativeVolume>>{
        // SAFETY: no pointer arguments, read-only OS drive mask.
        let mask=unsafe{GetLogicalDrives()};
        if mask==0{return Err(io::Error::last_os_error());}
        Ok((0..26).filter(|i|mask&(1u32<<i)!=0)
            .filter_map(|i|blackchpok_info(b'A'+i as u8).ok()).collect())
    }
    #[repr(C)]
    struct BlackChpokGuid { a:u32,b:u16,c:u16,d:[u8;8] }
    const BLACKCHPOK_VOLUME_GUID:BlackChpokGuid=BlackChpokGuid{
        a:0x53f5630d,b:0xb6bf,c:0x11d0,d:[0x94,0xf2,0x00,0xa0,0xc9,0x1e,0xfb,0x8b]};
    #[repr(C)]
    struct BlackChpokPropertyKey{guid:BlackChpokGuid,pid:u32}
    const BLACKCHPOK_INSTANCE_ID:BlackChpokPropertyKey=BlackChpokPropertyKey{
        guid:BlackChpokGuid{a:0x78c34fc8,b:0x104a,c:0x4aca,d:[0x9e,0xa4,0x52,0x4d,0x52,0x99,0x6e,0x57]},pid:256};
    #[link(name="cfgmgr32")]
    extern "system"{
        fn CM_Get_Device_Interface_List_SizeW(len:*mut u32,guid:*const BlackChpokGuid,id:*const u16,flags:u32)->u32;
        fn CM_Get_Device_Interface_ListW(guid:*const BlackChpokGuid,id:*const u16,buffer:*mut u16,len:u32,flags:u32)->u32;
        fn CM_Get_Device_Interface_PropertyW(interface:*const u16,key:*const BlackChpokPropertyKey,
            kind:*mut u32,buffer:*mut u8,len:*mut u32,flags:u32)->u32;
        fn CM_Locate_DevNodeW(node:*mut u32,id:*const u16,flags:u32)->u32;
        fn CM_Get_DevNode_Registry_PropertyW(node:u32,property:u32,kind:*mut u32,buffer:*mut c_void,len:*mut u32,flags:u32)->u32;
        fn CM_Request_Device_EjectW(node:u32,veto:*mut u32,name:*mut u16,len:u32,flags:u32)->u32;
    }
    // Exact current storage number plus Mount Manager unique ID; neither
    // alone is a physical device identity. Reject zero/unknown partition
    // and ambiguous mappings; never traverse to a parent/hub.
    fn blackchpok_volume_key(path:&Path)->io::Result<([u32;3],Vec<u8>)>{
        let file=OpenOptions::new().access_mode(0).share_mode(7).open(path)?;
        let mut number=[0u32;3];let mut returned=0u32;
        // SAFETY: fixed writable STORAGE_DEVICE_NUMBER and live file handle.
        if unsafe{DeviceIoControl(file.as_raw_handle(),0x002d1080,std::ptr::null(),0,
            number.as_mut_ptr().cast(),12,&mut returned,std::ptr::null_mut())}==0{
            return Err(io::Error::last_os_error());
        }
        if returned!=12||number[0]!=7||number[1]==u32::MAX||number[2]==0||number[2]==u32::MAX{
            return Err(blackchpok_denied());
        }
        let mut raw=[0u16;2048];returned=0;
        // SAFETY: IOCTL_MOUNTDEV_QUERY_UNIQUE_ID, fixed aligned output,
        // returned count checked before reading the variable-length payload.
        if unsafe{DeviceIoControl(file.as_raw_handle(),0x004d0000,std::ptr::null(),0,
            raw.as_mut_ptr().cast(),4096,&mut returned,std::ptr::null_mut())}==0{
            return Err(io::Error::last_os_error());
        }
        if !(3..=4096).contains(&returned){return Err(blackchpok_invalid());}
        let len=usize::from(raw[0]);
        if len==0||len>returned as usize-2{return Err(blackchpok_invalid());}
        // SAFETY: initialized output buffer; checked range above.
        let bytes=unsafe{std::slice::from_raw_parts(raw.as_ptr().cast::<u8>(),returned as usize)};
        Ok((number,bytes[2..2+len].to_vec()))
    }
    fn blackchpok_interfaces(raw:&[u16])->io::Result<Vec<&[u16]>>{
        if raw.len()<2||raw[raw.len()-2..]!=[0,0]{return Err(blackchpok_invalid());}
        let mut rest=raw;let mut result=Vec::new();
        while rest.first()!=Some(&0){
            let end=rest.iter().position(|x|*x==0).ok_or_else(blackchpok_invalid)?;
            if end==0||end>4096||result.len()>=256{return Err(blackchpok_invalid());}
            result.push(&rest[..=end]);rest=&rest[end+1..];
        }
        if rest.iter().any(|x|*x!=0){return Err(blackchpok_invalid());}
        Ok(result)
    }
    fn blackchpok_volume_devnode(volume:&BlackChpokNativeVolume)->io::Result<u32>{
        use std::os::windows::ffi::OsStringExt;
        let expected=blackchpok_volume_key(Path::new(&volume.device))?;
        let mut len=0u32;
        // SAFETY: static GUID, initialized length, no instance filter.
        if unsafe{CM_Get_Device_Interface_List_SizeW(&mut len,&BLACKCHPOK_VOLUME_GUID,std::ptr::null(),0)}!=0
            ||!(2..=65_536).contains(&len){return Err(blackchpok_denied());}
        let mut raw=vec![0u16;len as usize];
        // SAFETY: sized writable MULTI_SZ buffer. Refuse enumeration races.
        if unsafe{CM_Get_Device_Interface_ListW(&BLACKCHPOK_VOLUME_GUID,std::ptr::null(),raw.as_mut_ptr(),len,0)}!=0{
            return Err(blackchpok_denied());
        }
        let mut matched=None;
        for interface in blackchpok_interfaces(&raw)?{
            let path=PathBuf::from(std::ffi::OsString::from_wide(&interface[..interface.len()-1]));
            let Ok(key)=blackchpok_volume_key(&path)else{continue;};
            if key!=expected{continue;}
            if matched.is_some(){return Err(blackchpok_denied());}
            let mut id=[0u16;200];let mut kind=0u32;let mut size=400u32;
            // SAFETY: NUL-terminated interface, documented DEVPROPKEY,
            // aligned writable UTF-16 buffer and exact returned byte count.
            if unsafe{CM_Get_Device_Interface_PropertyW(interface.as_ptr(),&BLACKCHPOK_INSTANCE_ID,
                &mut kind,id.as_mut_ptr().cast(),&mut size,0)}!=0
                ||kind!=0x12||size<4||size>400||size%2!=0{return Err(blackchpok_denied());}
            let used=size as usize/2;
            if id[used-1]!=0||id[..used-1].contains(&0){return Err(blackchpok_invalid());}
            let mut node=0u32;
            // SAFETY: exact OS-provided NUL-terminated instance ID, output DEVINST.
            if unsafe{CM_Locate_DevNodeW(&mut node,id.as_ptr(),0)}!=0{return Err(blackchpok_denied());}
            let (mut caps,mut reg,mut size)=(0u32,0u32,4u32);
            // SAFETY: CM_DRP_CAPABILITIES, writable DWORD and size.
            if unsafe{CM_Get_DevNode_Registry_PropertyW(node,0x10,&mut reg,(&mut caps as *mut u32).cast(),&mut size,0)}!=0
                ||reg!=4||size!=4||caps&4==0{return Err(blackchpok_denied());}
            matched=Some(node);
        }
        let node=matched.ok_or_else(blackchpok_denied)?;
        // Revalidate the selected volume and its exact key immediately
        // before returning. No cached DEVINST across operations.
        volume.blackchpok_refresh(&volume.mount)?;
        if blackchpok_volume_key(Path::new(&volume.device))?!=expected{return Err(blackchpok_changed());}
        Ok(node)
    }
    pub(super) fn blackchpok_unmount(volume: &BlackChpokNativeVolume)->io::Result<BlackChpokNativeRemoval>{
        let node=match blackchpok_volume_devnode(volume){
            Ok(node)=>node,
            Err(_)=>return Ok(BlackChpokNativeRemoval::SystemRemovalRequired),
        };
        let mut veto=0u32;let mut name=[0u16;260];
        // SAFETY: current exact volume DEVINST, writable veto outputs,
        // ordinary PnP request only. No force, privilege elevation, parent
        // traversal, raw dismount or retry on veto.
        if unsafe{CM_Request_Device_EjectW(node,&mut veto,name.as_mut_ptr(),name.len() as u32,0)}!=0{
            return Err(blackchpok_denied());
        }
        Ok(BlackChpokNativeRemoval::DeviceRemovalAccepted)
    }

    #[cfg(test)]
    mod blackchpok_tests{
        use super::*;
        #[test]
        fn blackchpok_storage_descriptor_requires_usb_and_complete_header(){
            let mut bytes=[0u8;36];bytes[4..8].copy_from_slice(&36u32.to_le_bytes());
            bytes[28..32].copy_from_slice(&7u32.to_le_bytes());
            assert!(blackchpok_usb_descriptor(&bytes));assert!(!blackchpok_usb_descriptor(&bytes[..31]));
            bytes[28]=11;assert!(!blackchpok_usb_descriptor(&bytes));
        }
        #[test]
        fn blackchpok_pnp_multisz_is_bounded_and_exact(){
            let raw=[65u16,0,66,0,0];
            assert_eq!(blackchpok_interfaces(&raw).unwrap(),vec![&raw[..2],&raw[2..4]]);
            assert!(blackchpok_interfaces(&[65,0]).is_err());
            assert!(blackchpok_interfaces(&[65,0,0,66,0,0]).is_err());
        }
    }
}

#[cfg(not(any(windows,target_os="linux",target_os="macos")))]
mod blackchpok_platform{
    use super::*;
    pub(super) fn blackchpok_probe(_: &Path)->io::Result<BlackChpokNativeVolume>{Err(io::ErrorKind::Unsupported.into())}
    pub(super) fn blackchpok_scan()->io::Result<Vec<BlackChpokNativeVolume>>{Err(io::ErrorKind::Unsupported.into())}
    pub(super) fn blackchpok_unmount(_: &BlackChpokNativeVolume)->io::Result<BlackChpokNativeRemoval>{Err(io::ErrorKind::Unsupported.into())}
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[cfg(any(target_os="linux",target_os="macos"))]
    #[test]
    fn blackchpok_capacity_checked_and_exact_device(){
        let raw=b"Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/test 100 25 70 27% /mnt/USB test\n";
        assert_eq!(blackchpok_df(raw,"/dev/test").unwrap(),70*1024);
        assert!(blackchpok_df(raw,"/dev/other").is_err());
        assert!(blackchpok_df(b"header\n/dev/test 1 0 2 0% /mnt/test\n","/dev/test").is_err());
    }
    #[test]
    fn blackchpok_no_unmount_without_consent(){
        let volume=BlackChpokNativeVolume{mount:PathBuf::from("invalid"),identity:"fixture".into(),
            device:"fixture".into(),available:0};
        assert_eq!(volume.blackchpok_unmount(false).unwrap_err().kind(),io::ErrorKind::PermissionDenied);
    }
}
