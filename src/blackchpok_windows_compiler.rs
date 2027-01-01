//! First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-WINDOWS-COMPILER; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Windows x64 LPAC + Job Object native metadata-only compiler.
//! HANDOFF: docs/blackchpok_handoff.md
//! Historical bounded lifecycle: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8.
//! No Docker, Python, shell, Cargo, ACL modification, profile provisioning,
//! network capability, candidate execution or unconfined fallback.
//! Exact Windows SDK ABI and physical isolation acceptance required.
#![deny(unsafe_op_in_unsafe_fn)]
use crate::{blackchpok_verification_compiler::{BlackChpokCompilerBackend,BlackChpokCompilerError,blackchpok_valid_compiler_profile,blackchpok_native_receipt},
    blackchpok_verification::{blackchpok_open_read,blackchpok_same_revision,blackchpok_single_link,blackchpok_linked},
    blackchpok_queue::BlackChpokWriterLease,blackchpok_os_sha256::{blackchpok_sha256,blackchpok_sha256_cancellable},
    blackchpok_durable::blackchpok_sync_directory};
use std::{ffi::c_void,fs::{self,File,OpenOptions},io::{Read,Write,Seek,SeekFrom},
    os::windows::{ffi::OsStrExt,io::{AsRawHandle,FromRawHandle,OwnedHandle}},
    path::{Path,PathBuf},ptr::{null,null_mut},sync::atomic::{AtomicBool,Ordering},time::{Duration,Instant}};
type BlackChpokResult<T>=Result<T,BlackChpokCompilerError>;
type BlackChpokHandle=*mut c_void;
const BLACKCHPOK_LIMIT:usize=64*1024;
const BLACKCHPOK_DIAGNOSTICS:usize=256*1024;
const BLACKCHPOK_MEMORY:usize=4*1024*1024*1024;
const BLACKCHPOK_MONIKER:&str="BlackChpok.Guardian.Compiler";
const BLACKCHPOK_FENCE:&str="blackchpok_queue.compiler.inflight";
const BLACKCHPOK_INPUT:&str="blackchpok_queue.compiler.input";
const BLACKCHPOK_OUTPUT:&str="candidate.rmeta";
const BLACKCHPOK_JOB_FLAGS:u32=0x2000|0x8|0x2|0x100|0x200|0x400;
const BLACKCHPOK_ATTR_SECURITY:usize=0x20009;
const BLACKCHPOK_ATTR_HANDLES:usize=0x20002;
const BLACKCHPOK_ATTR_JOB:usize=0x2000d;
#[cfg(test)]
const BLACKCHPOK_ATTR_CHILD:usize=0x2000e;
const BLACKCHPOK_ATTR_LPAC:usize=0x2000f;
#[repr(C)]
struct BlackChpokSecurityAttributes{length:u32,descriptor:*mut c_void,inherit:i32}
#[repr(C)]
struct BlackChpokSecurityCapabilities{sid:*mut c_void,capabilities:*mut c_void,count:u32,reserved:u32}
#[repr(C)]
struct BlackChpokStartupInfo{
    cb:u32,reserved:*mut u16,desktop:*mut u16,title:*mut u16,
    x:u32,y:u32,x_size:u32,y_size:u32,x_count:u32,y_count:u32,fill:u32,flags:u32,
    show:u16,reserved2_count:u16,reserved2:*mut u8,
    stdin:BlackChpokHandle,stdout:BlackChpokHandle,stderr:BlackChpokHandle,
}
#[repr(C)]
struct BlackChpokStartupEx{startup:BlackChpokStartupInfo,attributes:*mut c_void}
#[repr(C)]
struct BlackChpokProcessInfo{process:BlackChpokHandle,thread:BlackChpokHandle,pid:u32,tid:u32}
#[repr(C)]
struct BlackChpokBasicLimits{
    process_time:i64,job_time:i64,flags:u32,min_working:usize,max_working:usize,
    active:u32,affinity:usize,priority:u32,scheduling:u32,
}
#[repr(C)]
struct BlackChpokIoCounters{read_ops:u64,write_ops:u64,other_ops:u64,read_bytes:u64,write_bytes:u64,other_bytes:u64}
#[repr(C)]
struct BlackChpokExtendedLimits{
    basic:BlackChpokBasicLimits,io:BlackChpokIoCounters,process_memory:usize,job_memory:usize,
    peak_process:usize,peak_job:usize,
}
#[link(name="kernel32")]
extern "system"{
    fn CreateJobObjectW(attributes:*const c_void,name:*const u16)->BlackChpokHandle;
    fn SetInformationJobObject(job:BlackChpokHandle,class:i32,data:*const c_void,len:u32)->i32;
    fn QueryInformationJobObject(job:BlackChpokHandle,class:i32,data:*mut c_void,len:u32,returned:*mut u32)->i32;
    fn IsProcessInJob(process:BlackChpokHandle,job:BlackChpokHandle,result:*mut i32)->i32;
    fn TerminateJobObject(job:BlackChpokHandle,code:u32)->i32;
    fn TerminateProcess(process:BlackChpokHandle,code:u32)->i32;
    fn InitializeProcThreadAttributeList(list:*mut c_void,count:u32,flags:u32,size:*mut usize)->i32;
    fn UpdateProcThreadAttribute(list:*mut c_void,flags:u32,key:usize,value:*mut c_void,size:usize,previous:*mut c_void,returned:*mut usize)->i32;
    fn DeleteProcThreadAttributeList(list:*mut c_void);
    fn CreateProcessW(app:*const u16,command:*mut u16,process_security:*const c_void,thread_security:*const c_void,
        inherit:i32,flags:u32,environment:*const c_void,current_dir:*const u16,startup:*mut BlackChpokStartupInfo,info:*mut BlackChpokProcessInfo)->i32;
    fn ResumeThread(thread:BlackChpokHandle)->u32;
    fn WaitForSingleObject(handle:BlackChpokHandle,ms:u32)->u32;
    fn GetExitCodeProcess(process:BlackChpokHandle,code:*mut u32)->i32;
    fn GetCurrentProcess()->BlackChpokHandle;
    fn DuplicateHandle(source_process:BlackChpokHandle,source:BlackChpokHandle,target_process:BlackChpokHandle,
        target:*mut BlackChpokHandle,access:u32,inherit:i32,options:u32)->i32;
    fn CreatePipe(read:*mut BlackChpokHandle,write:*mut BlackChpokHandle,attributes:*const BlackChpokSecurityAttributes,size:u32)->i32;
    fn SetHandleInformation(handle:BlackChpokHandle,mask:u32,flags:u32)->i32;
    fn PeekNamedPipe(pipe:BlackChpokHandle,buffer:*mut c_void,len:u32,read:*mut u32,available:*mut u32,left:*mut u32)->i32;
    fn GetLastError()->u32;
    fn GetWindowsDirectoryW(buffer:*mut u16,size:u32)->u32;
    fn GetDriveTypeW(root:*const u16)->u32;
    fn LoadLibraryExW(path:*const u16,file:BlackChpokHandle,flags:u32)->BlackChpokHandle;
    fn GetProcAddress(module:BlackChpokHandle,name:*const std::ffi::c_char)->*mut c_void;
    fn FreeLibrary(module:BlackChpokHandle)->i32;
    fn GetProcessHeap()->BlackChpokHandle;
    fn HeapFree(heap:BlackChpokHandle,flags:u32,memory:*mut c_void)->i32;
    fn LocalFree(memory:*mut c_void)->*mut c_void;
}
#[link(name="advapi32")]
extern "system"{
    fn OpenProcessToken(process:BlackChpokHandle,access:u32,token:*mut BlackChpokHandle)->i32;
    fn GetTokenInformation(token:BlackChpokHandle,class:i32,out:*mut c_void,len:u32,returned:*mut u32)->i32;
    fn EqualSid(a:*const c_void,b:*const c_void)->i32;
    fn DuplicateToken(token:BlackChpokHandle,level:i32,out:*mut BlackChpokHandle)->i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(text:*const u16,revision:u32,
        descriptor:*mut *mut c_void,size:*mut u32)->i32;
    fn AccessCheck(descriptor:*const c_void,token:BlackChpokHandle,desired:u32,
        mapping:*mut BlackChpokGenericMapping,privileges:*mut c_void,privilege_bytes:*mut u32,
        granted:*mut u32,status:*mut i32)->i32;
    fn IsValidSid(sid:*const c_void)->i32;
    fn FreeSid(sid:*mut c_void)->*mut c_void;
    fn ConvertSidToStringSidW(sid:*const c_void,text:*mut *mut u16)->i32;
}
#[link(name="userenv")]
extern "system"{
    fn DeriveAppContainerSidFromAppContainerName(name:*const u16,sid:*mut *mut c_void)->i32;
    fn GetAppContainerFolderPath(sid:*const u16,path:*mut *mut u16)->i32;
}
#[link(name="ole32")]
extern "system"{
    fn CoTaskMemFree(memory:*mut c_void);
}
fn blackchpok_unavailable(_:std::io::Error)->BlackChpokCompilerError{BlackChpokCompilerError::Unavailable}
fn blackchpok_handle(raw:BlackChpokHandle)->BlackChpokResult<OwnedHandle>{
    if raw.is_null()||raw as isize == -1{return Err(BlackChpokCompilerError::Unavailable);}
    // SAFETY: fresh non-null non-pseudo handle owned by caller.
    Ok(unsafe{OwnedHandle::from_raw_handle(raw)})
}
fn blackchpok_wide(text:&std::ffi::OsStr)->BlackChpokResult<Vec<u16>>{
    let mut out=text.encode_wide().collect::<Vec<_>>();
    if out.is_empty()||out.len()>32760||out.contains(&0){return Err(BlackChpokCompilerError::Approval);}
    out.push(0);Ok(out)
}
fn blackchpok_absent(path:&Path)->bool{matches!(fs::symlink_metadata(path),Err(e) if e.kind()==std::io::ErrorKind::NotFound)}
fn blackchpok_local_path(path:&Path)->BlackChpokResult<PathBuf>{
    let p=path.canonicalize().map_err(blackchpok_unavailable)?;
    let text=p.to_str().filter(|s|s.is_ascii()&&!s.contains('"')).ok_or(BlackChpokCompilerError::Approval)?;
    // Initial x64 profile supports only canonical local fixed-drive paths.
    let drive=text.strip_prefix(r"\\?\").ok_or(BlackChpokCompilerError::Approval)?;
    let bytes=drive.as_bytes();
    if bytes.len()<4||!bytes[0].is_ascii_alphabetic()||&bytes[1..3]!=b":\\"{return Err(BlackChpokCompilerError::Approval);}
    let root=blackchpok_wide(std::ffi::OsStr::new(&drive[..3]))?;
    if unsafe{GetDriveTypeW(root.as_ptr())}!=3{return Err(BlackChpokCompilerError::Approval);}
    if blackchpok_linked(&fs::symlink_metadata(path).map_err(blackchpok_unavailable)?){return Err(BlackChpokCompilerError::Approval);}
    Ok(p)
}
fn blackchpok_directory(path:&Path)->BlackChpokResult<PathBuf>{
    let p=blackchpok_local_path(path)?;
    if !p.is_dir(){return Err(BlackChpokCompilerError::Approval);}Ok(p)
}
fn blackchpok_separate(a:&Path,b:&Path)->bool{
    let a=PathBuf::from(a.to_string_lossy().to_ascii_lowercase());let b=PathBuf::from(b.to_string_lossy().to_ascii_lowercase());
    !a.starts_with(&b)&&!b.starts_with(&a)
}
struct BlackChpokSid(*mut c_void);
impl Drop for BlackChpokSid{fn drop(&mut self){unsafe{FreeSid(self.0);}}}
fn blackchpok_sid()->BlackChpokResult<BlackChpokSid>{
    let name=blackchpok_wide(std::ffi::OsStr::new(BLACKCHPOK_MONIKER))?;
    let mut sid=null_mut();
    if unsafe{DeriveAppContainerSidFromAppContainerName(name.as_ptr(),&mut sid)}<0||sid.is_null(){
        return Err(BlackChpokCompilerError::Approval);
    }
    Ok(BlackChpokSid(sid))
}
// Read the system's loopback exemption list. Never invoke CheckNetIsolation,
// change firewall configuration, or elevate. System32-only dynamic import
// matches the documented FirewallAPI.dll interface without a new crate.
#[repr(C)]
struct BlackChpokSidAndAttributes{sid:*mut c_void,attributes:u32}

struct BlackChpokFirewallLibrary(BlackChpokHandle);
impl Drop for BlackChpokFirewallLibrary{
    fn drop(&mut self){unsafe{FreeLibrary(self.0);}}
}
struct BlackChpokLoopbackList{heap:BlackChpokHandle,entries:*mut BlackChpokSidAndAttributes,count:u32}
impl Drop for BlackChpokLoopbackList{
    fn drop(&mut self){
        // SAFETY: the native API supplies count separately allocated SIDs
        // and one array, all on the process heap, as documented by Microsoft.
        if !self.entries.is_null(){
            unsafe{
                for i in 0..self.count as usize{
                    let sid=(*self.entries.add(i)).sid;
                    if !sid.is_null(){HeapFree(self.heap,0,sid);}
                }
                HeapFree(self.heap,0,self.entries.cast());
            }
        }
    }
}
fn blackchpok_check_loopback_entries(sid:&BlackChpokSid,entries:&[BlackChpokSidAndAttributes])->BlackChpokResult<()>{
    for entry in entries{
        // SAFETY: entries originate in the system API, or owned synthetic
        // SID fixtures. Reject malformed data before comparing SIDs.
        if entry.sid.is_null()||unsafe{IsValidSid(entry.sid)}==0||unsafe{EqualSid(entry.sid,sid.0)}!=0{
            return Err(BlackChpokCompilerError::Approval);
        }
    }
    Ok(())
}
fn blackchpok_require_no_loopback(sid:&BlackChpokSid)->BlackChpokResult<()>{
    let name=blackchpok_wide(std::ffi::OsStr::new("FirewallAPI.dll"))?;
    let module=unsafe{LoadLibraryExW(name.as_ptr(),null_mut(),0x800)};
    if module.is_null(){return Err(BlackChpokCompilerError::Approval);}
    let library=BlackChpokFirewallLibrary(module);
    let symbol=unsafe{GetProcAddress(library.0,b"NetworkIsolationGetAppContainerConfig\0".as_ptr().cast())};
    if symbol.is_null(){return Err(BlackChpokCompilerError::Approval);}
    type BlackChpokGetLoopback=unsafe extern "system" fn(*mut u32,*mut *mut BlackChpokSidAndAttributes)->u32;
    // SAFETY: exact named documented Win32 ABI from System32.
    let query:BlackChpokGetLoopback=unsafe{std::mem::transmute(symbol)};
    let heap=unsafe{GetProcessHeap()};
    if heap.is_null(){return Err(BlackChpokCompilerError::Approval);}
    let mut list=BlackChpokLoopbackList{heap,entries:null_mut(),count:0};
    let rc=unsafe{query(&mut list.count,&mut list.entries)};
    if rc!=0||list.count>65536||(list.count!=0&&list.entries.is_null()){
        return Err(BlackChpokCompilerError::Approval);
    }
    if list.count==0{return Ok(());}
    // SAFETY: successful API supplies count initialized entries; list
    // retains ownership throughout the read and frees them on all paths.
    blackchpok_check_loopback_entries(sid,unsafe{std::slice::from_raw_parts(list.entries,list.count as usize)})
}
struct BlackChpokAttributes{storage:Vec<usize>,initialized:bool}
impl Drop for BlackChpokAttributes{
    fn drop(&mut self){if self.initialized{unsafe{DeleteProcThreadAttributeList(self.storage.as_mut_ptr().cast());}}}
}
impl BlackChpokAttributes{
    fn blackchpok_new()->BlackChpokResult<Self>{
        let mut size=0usize;
        unsafe{InitializeProcThreadAttributeList(null_mut(),5,0,&mut size);}
        if size==0||size>65536{return Err(BlackChpokCompilerError::Unavailable);}
        let mut out=Self{storage:vec![0;size.div_ceil(std::mem::size_of::<usize>())],initialized:false};
        if unsafe{InitializeProcThreadAttributeList(out.storage.as_mut_ptr().cast(),5,0,&mut size)}==0{
            return Err(BlackChpokCompilerError::Unavailable);
        }
        out.initialized=true;Ok(out)
    }
    // Values must stay alive until this attribute list is dropped.
    unsafe fn blackchpok_add<T>(&mut self,key:usize,value:&mut T)->BlackChpokResult<()>{
        if unsafe{UpdateProcThreadAttribute(self.storage.as_mut_ptr().cast(),0,key,(value as *mut T).cast(),std::mem::size_of::<T>(),null_mut(),null_mut())}==0{
            #[cfg(test)]
            eprintln!("BLACKCHPOK_LPAC_STAGE startup-attribute key={key:#x} win32={}",unsafe{GetLastError()});
            return Err(BlackChpokCompilerError::Approval);
        }
        Ok(())
    }
}
fn blackchpok_job()->BlackChpokResult<OwnedHandle>{
    let job=blackchpok_handle(unsafe{CreateJobObjectW(null(),null())})?;
    // SAFETY: integer-only repr(C) layout, zero is valid for each field.
    let mut limits:BlackChpokExtendedLimits=unsafe{std::mem::zeroed()};
    limits.basic.flags=BLACKCHPOK_JOB_FLAGS;limits.basic.process_time=20*10_000_000;
    limits.basic.active=1;limits.process_memory=BLACKCHPOK_MEMORY;limits.job_memory=BLACKCHPOK_MEMORY;
    let size=std::mem::size_of::<BlackChpokExtendedLimits>() as u32;
    if unsafe{SetInformationJobObject(job.as_raw_handle(),9,(&limits as *const BlackChpokExtendedLimits).cast(),size)}==0{
        return Err(BlackChpokCompilerError::Approval);
    }
    let mut observed:BlackChpokExtendedLimits=unsafe{std::mem::zeroed()};
    if unsafe{QueryInformationJobObject(job.as_raw_handle(),9,(&mut observed as *mut BlackChpokExtendedLimits).cast(),size,null_mut())}==0||
        observed.basic.flags!=BLACKCHPOK_JOB_FLAGS||observed.basic.active!=1||observed.basic.process_time!=20*10_000_000||
        observed.process_memory!=BLACKCHPOK_MEMORY||observed.job_memory!=BLACKCHPOK_MEMORY{return Err(BlackChpokCompilerError::Approval);}
    Ok(job)
}
fn blackchpok_read_candidate(path:&Path,source:&[u8])->BlackChpokResult<File>{
    if source.is_empty()||source.len()>BLACKCHPOK_LIMIT{return Err(BlackChpokCompilerError::Policy);}
    let before=fs::symlink_metadata(path).map_err(|_|BlackChpokCompilerError::Uncertain)?;
    if !before.is_file()||blackchpok_linked(&before)||before.len()!=source.len() as u64{
        return Err(BlackChpokCompilerError::Uncertain);
    }
    let mut file=blackchpok_open_read(path).map_err(|_|BlackChpokCompilerError::Uncertain)?;
    let opened=file.metadata().map_err(|_|BlackChpokCompilerError::Uncertain)?;
    if !blackchpok_single_link(&file).map_err(|_|BlackChpokCompilerError::Uncertain)?||
        !blackchpok_same_revision(&before,&opened){return Err(BlackChpokCompilerError::Uncertain);}
    let mut bytes=Vec::with_capacity(source.len());
    (&mut file).take((BLACKCHPOK_LIMIT+1) as u64).read_to_end(&mut bytes).map_err(|_|BlackChpokCompilerError::Uncertain)?;
    if bytes!=source||!blackchpok_same_revision(&opened,&file.metadata().map_err(|_|BlackChpokCompilerError::Uncertain)?)||
        !blackchpok_same_revision(&opened,&fs::symlink_metadata(path).map_err(|_|BlackChpokCompilerError::Uncertain)?){
        return Err(BlackChpokCompilerError::Uncertain);
    }
    file.seek(SeekFrom::Start(0)).map_err(|_|BlackChpokCompilerError::Uncertain)?;
    Ok(file)
}
fn blackchpok_inherit_read(file:&File)->BlackChpokResult<OwnedHandle>{
    let process=unsafe{GetCurrentProcess()};let mut target=null_mut();
    // Inherit exactly the access on the read-only source handle.
    if unsafe{DuplicateHandle(process,file.as_raw_handle(),process,&mut target,0,1,2)}==0{
        return Err(BlackChpokCompilerError::Unavailable);
    }
    blackchpok_handle(target)
}
fn blackchpok_pipe()->BlackChpokResult<(OwnedHandle,OwnedHandle)>{
    let attrs=BlackChpokSecurityAttributes{length:std::mem::size_of::<BlackChpokSecurityAttributes>() as u32,descriptor:null_mut(),inherit:1};
    let mut read=null_mut();let mut write=null_mut();
    if unsafe{CreatePipe(&mut read,&mut write,&attrs,16384)}==0{return Err(BlackChpokCompilerError::Unavailable);}
    let read=blackchpok_handle(read)?;let write=blackchpok_handle(write)?;
    if unsafe{SetHandleInformation(read.as_raw_handle(),1,0)}==0{return Err(BlackChpokCompilerError::Unavailable);}
    Ok((read,write))
}
// Keep the public failure type fail-closed; record only numerical
// Win32 status and static stage names in the hosted review build.
fn blackchpok_approval_stage(stage:&'static str)->BlackChpokCompilerError{
    #[cfg(test)]
    eprintln!("BLACKCHPOK_LPAC_STAGE {stage}");
    #[cfg(not(test))]
    let _=stage;
    BlackChpokCompilerError::Approval
}
fn blackchpok_token_buffer(token:BlackChpokHandle,class:i32)->BlackChpokResult<Vec<usize>>{
    let mut bytes=0u32;
    unsafe{GetTokenInformation(token,class,null_mut(),0,&mut bytes);}
    if bytes==0||bytes>65536{
        #[cfg(test)]
        eprintln!("BLACKCHPOK_LPAC_STAGE token-size class={class} bytes={bytes}");
        return Err(BlackChpokCompilerError::Approval);
    }
    let mut data=vec![0usize;(bytes as usize).div_ceil(std::mem::size_of::<usize>())];
    if unsafe{GetTokenInformation(token,class,data.as_mut_ptr().cast(),bytes,&mut bytes)}==0{
        #[cfg(test)]
        eprintln!("BLACKCHPOK_LPAC_STAGE token-read class={class} win32={}",unsafe{GetLastError()});
        return Err(BlackChpokCompilerError::Approval);
    }
    if bytes==0||bytes as usize>data.len()*std::mem::size_of::<usize>(){
        return Err(blackchpok_approval_stage("token-buffer-length"));
    }
    Ok(data)
}
fn blackchpok_token_dword(token:BlackChpokHandle,class:i32)->BlackChpokResult<u32>{
    let mut value=0u32;let mut bytes=0;
    let ok=unsafe{GetTokenInformation(token,class,(&mut value as *mut u32).cast(),4,&mut bytes)};
    if ok==0||bytes!=4{
        #[cfg(test)]
        eprintln!("BLACKCHPOK_LPAC_STAGE token-dword class={class} returned={bytes} win32={}",unsafe{GetLastError()});
        return Err(BlackChpokCompilerError::Approval);
    }
    Ok(value)
}
#[repr(C)]
struct BlackChpokGenericMapping{read:u32,write:u32,execute:u32,all:u32}
struct BlackChpokLocalAllocation(*mut c_void);
impl Drop for BlackChpokLocalAllocation{
    fn drop(&mut self){if !self.0.is_null(){unsafe{LocalFree(self.0);}}}
}
// Check actual access semantics using an in-memory descriptor; no object
// ACLs are modified and no thread adopts the child's identity.
fn blackchpok_access_probe(token:BlackChpokHandle,package:&str)->BlackChpokResult<bool>{
    let sddl=blackchpok_wide(std::ffi::OsStr::new(&format!(
        "O:SYG:SYD:(A;;0x1;;;WD)(A;;0x1;;;{package})")))?;
    let mut descriptor=BlackChpokLocalAllocation(null_mut());
    if unsafe{ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(),1,&mut descriptor.0,null_mut())}==0
        ||descriptor.0.is_null(){return Err(blackchpok_approval_stage("access-descriptor"));}
    let mut mapping=BlackChpokGenericMapping{read:1,write:2,execute:4,all:7};
    // PRIVILEGE_SET is DWORD-aligned. The requested private read bit
    // requires no privilege; reject any privilege-assisted result.
    let mut privileges=[0u32;256];
    let mut size=std::mem::size_of_val(&privileges) as u32;
    let mut granted=0;let mut status=0;
    let ok=unsafe{AccessCheck(descriptor.0,token,1,&mut mapping,privileges.as_mut_ptr().cast(),
        &mut size,&mut granted,&mut status)};
    if ok==0||size<8||size as usize>std::mem::size_of_val(&privileges)||privileges[0]!=0{
        return Err(blackchpok_approval_stage("access-check-api"));
    }
    match (status!=0,granted){
        (true,1)=>Ok(true),
        (false,0)=>Ok(false),
        _=>Err(blackchpok_approval_stage("access-check-mask")),
    }
}
fn blackchpok_package_access(token:BlackChpokHandle,sid:&BlackChpokSid)->BlackChpokResult<(bool,bool)>{
    let mut raw=null_mut();
    // SecurityIdentification: inspect the token, never impersonate it.
    if unsafe{DuplicateToken(token,1,&mut raw)}==0{
        return Err(blackchpok_approval_stage("access-token-duplicate"));
    }
    let identification=blackchpok_handle(raw)?;
    let mut text=null_mut();
    let ok=unsafe{ConvertSidToStringSidW(sid.0,&mut text)};
    let allocation=BlackChpokLocalAllocation(text.cast());
    if ok==0||allocation.0.is_null(){return Err(blackchpok_approval_stage("access-sid-text"));}
    let mut len=0usize;
    while len<184&&unsafe{*text.add(len)}!=0{len+=1;}
    if len==0||len==184{return Err(blackchpok_approval_stage("access-sid-length"));}
    let package=String::from_utf16(unsafe{std::slice::from_raw_parts(text,len)})
        .map_err(|_|blackchpok_approval_stage("access-sid-encoding"))?;
    if !package.starts_with("S-1-15-2-")||!package[2..].bytes().all(|b|b==b'-'||b.is_ascii_digit()){
        return Err(blackchpok_approval_stage("access-sid-format"));
    }
    let control=blackchpok_access_probe(identification.as_raw_handle(),&package)?;
    let ordinary=blackchpok_access_probe(identification.as_raw_handle(),"AC")?;
    Ok((control,ordinary))
}
fn blackchpok_require_lpac(token:BlackChpokHandle,sid:&BlackChpokSid)->BlackChpokResult<()>{
    // Class 46 is not implemented by GetTokenInformation on the hosted
    // Windows runner (ERROR_INVALID_PARAMETER). Its error is NOT a grant.
    // A successful negative or malformed class result always rejects.
    let mut value=0u32;let mut bytes=0u32;
    let result=unsafe{GetTokenInformation(token,46,(&mut value as *mut u32).cast(),4,&mut bytes)};
    if result!=0{
        if bytes!=4||value==0{return Err(blackchpok_approval_stage("child-not-lpac"));}
    }else{
        let error=unsafe{GetLastError()};
        if error!=87||bytes!=0{return Err(blackchpok_approval_stage("lpac-class-query"));}
        #[cfg(test)]
        eprintln!("BLACKCHPOK_LPAC_STAGE class-46-unavailable; checking actual package access");
    }
    // Independent effective-access gate: the exact package must grant
    // the private read bit and ALL APPLICATION PACKAGES must not.
    // Both descriptors have the same user/group grant. Any ambiguous
    // outcome or Win32 error fails closed before ResumeThread.
    // This is a candidate behavioral check, not a Microsoft-certified
    // LPAC identity API; independent host admission is still required.
    match blackchpok_package_access(token,sid)?{
        (true,false)=>{
            #[cfg(test)]
            eprintln!("BLACKCHPOK_LPAC_ACCESS_DIFFERENTIAL_OK");
            Ok(())
        },
        _=>Err(blackchpok_approval_stage("lpac-access-differential")),
    }
}
fn blackchpok_validate_child(process:BlackChpokHandle,job:BlackChpokHandle,sid:&BlackChpokSid,lpac:bool)->BlackChpokResult<()>{
    let mut member=0;
    if unsafe{IsProcessInJob(process,job,&mut member)}==0||member==0{
        return Err(blackchpok_approval_stage("child-job-membership"));
    }
    let mut token=null_mut();
    if unsafe{OpenProcessToken(process,8|2,&mut token)}==0{
        return Err(blackchpok_approval_stage("child-open-token"));
    }
    let token=blackchpok_handle(token)?;
    if blackchpok_token_dword(token.as_raw_handle(),29)?==0{
        return Err(blackchpok_approval_stage("child-not-appcontainer"));
    }
    let capabilities=blackchpok_token_buffer(token.as_raw_handle(),30)?;
    if capabilities[0] as u32!=0{return Err(blackchpok_approval_stage("child-capabilities-present"));}
    let data=blackchpok_token_buffer(token.as_raw_handle(),31)?;
    let actual=data[0] as *const c_void;
    if actual.is_null()||unsafe{IsValidSid(actual)}==0||unsafe{EqualSid(actual,sid.0)}==0{
        return Err(blackchpok_approval_stage("child-sid-mismatch"));
    }
    if lpac{
        blackchpok_require_lpac(token.as_raw_handle(),sid)
    }else{
        match blackchpok_package_access(token.as_raw_handle(),sid)?{
            (true,true)=>Ok(()),
            _=>Err(blackchpok_approval_stage("ordinary-appcontainer-access")),
        }
    }
}
// Microsoft documents LOCALAPPDATA as the AppContainer's own
// local folder (GetAppContainerFolderPath), not the broker's directory.
// An explicit environment block must not inherit the broker's secrets.
// https://learn.microsoft.com/windows/win32/secauthz/implementing-an-appcontainer
fn blackchpok_appcontainer_local(sid:&BlackChpokSid)->BlackChpokResult<PathBuf>{
    let mut sid_text=null_mut();
    if unsafe{ConvertSidToStringSidW(sid.0,&mut sid_text)}==0||sid_text.is_null(){
        return Err(BlackChpokCompilerError::Approval);
    }
    let mut path=null_mut();
    // SAFETY: ConvertSidToStringSidW returned a live terminated SID string.
    // The system allocates the output; release each allocation with its
    // documented allocator on success and failure.
    let hr=unsafe{GetAppContainerFolderPath(sid_text,&mut path)};
    unsafe{LocalFree(sid_text.cast());}
    if hr!=0||path.is_null(){
        if !path.is_null(){unsafe{CoTaskMemFree(path.cast());}}
        #[cfg(test)]
        eprintln!("BLACKCHPOK_LPAC_STAGE profile-folder hresult={hr:#x}");
        return Err(BlackChpokCompilerError::Approval);
    }
    let mut len=0usize;
    while len<32767&&unsafe{*path.add(len)}!=0{len+=1;}
    let value=if len>0&&len<32767{
        String::from_utf16(unsafe{std::slice::from_raw_parts(path,len)}).ok()
    }else{None};
    unsafe{CoTaskMemFree(path.cast());}
    let value=value.ok_or(BlackChpokCompilerError::Approval)?;
    if value.chars().any(char::is_control){return Err(BlackChpokCompilerError::Approval);}
    blackchpok_directory(Path::new(&value)).map_err(|e|{
        #[cfg(test)]
        eprintln!("BLACKCHPOK_LPAC_STAGE profile-folder-validation {e:?}");
        e
    })?;
    Ok(PathBuf::from(value))
}
fn blackchpok_uncertain_io(stage:&'static str,error:std::io::Error)->BlackChpokCompilerError{
    // Diagnostic codes only, never the source, path, environment or raw
    // compiler stderr. Production continues to expose the typed fence.
    #[cfg(test)]
    eprintln!("BLACKCHPOK_LPAC_STAGE {stage} io={:?} win32={:?}",error.kind(),error.raw_os_error());
    #[cfg(not(test))]
    let _=(stage,error);
    BlackChpokCompilerError::Uncertain
}
fn blackchpok_environment(scratch:&Path,local:&Path,sysroot:&Path)->BlackChpokResult<Vec<u16>>{
    let mut buffer=vec![0u16;32768];
    let n=unsafe{GetWindowsDirectoryW(buffer.as_mut_ptr(),buffer.len() as u32)} as usize;
    if n==0||n>=buffer.len(){return Err(BlackChpokCompilerError::Unavailable);}
    let system=String::from_utf16(&buffer[..n]).map_err(|_|BlackChpokCompilerError::Approval)?;
    let system32=Path::new(&system).join("System32");
    let compiler_bin=sysroot.join("bin");
    if !system32.is_dir()||!compiler_bin.is_dir(){return Err(BlackChpokCompilerError::Approval);}
    let scratch=scratch.to_str().ok_or(BlackChpokCompilerError::Approval)?;
    let local=local.to_str().ok_or(BlackChpokCompilerError::Approval)?;
    let system32=system32.to_str().ok_or(BlackChpokCompilerError::Approval)?;
    let compiler_bin=compiler_bin.to_str().ok_or(BlackChpokCompilerError::Approval)?;
    if [scratch,local,system.as_str(),system32,compiler_bin].iter().any(|v|v.chars().any(char::is_control)){
        return Err(BlackChpokCompilerError::Approval);
    }
    // Explicit, deterministic DLL/tool lookup: only the digest-pinned
    // toolchain directory and Windows System32. Never inherit the host PATH.
    // Sorted Unicode environment; scratch remains the only writable temp.
    let path=format!("{compiler_bin};{system32}");
    let mut block=format!("LOCALAPPDATA={local}\0PATH={path}\0SystemRoot={system}\0TEMP={scratch}\0TMP={scratch}\0\0").encode_utf16().collect::<Vec<_>>();
    if block.len()>32767{return Err(BlackChpokCompilerError::Approval);}block.shrink_to_fit();Ok(block)
}
fn blackchpok_stop_child(process:BlackChpokHandle,job:BlackChpokHandle)->BlackChpokResult<()>{
    // TerminateProcess covers the unexpected missing-job-membership case.
    unsafe{TerminateJobObject(job,1);TerminateProcess(process,1);}
    if unsafe{WaitForSingleObject(process,5000)}!=0{return Err(BlackChpokCompilerError::Uncertain);}Ok(())
}
pub(crate) struct BlackChpokWindowsCompiler{
    workspace_scope:crate::blackchpok_verification::BlackChpokWorkspaceTools,
    root:PathBuf,scratch:PathBuf,sysroot:PathBuf,rustc:PathBuf,pin:[u8;32],profile:String,_lease:BlackChpokWriterLease,
}
impl BlackChpokWindowsCompiler{
    /// SAFETY: host must independently review complete immutable toolchain,
    /// OS DLL loading, LPAC profile and ACLs: FILE_TRAVERSE on every ancestor
    /// of sysroot/scratch, read/execute only on pinned sysroot, and Modify
    /// only on private low-integrity scratch. Deny user/project files, keep
    /// loopback exemptions disabled, and reject unapproved broker/ambient
    /// handles. The LPAC must be dedicated to this compiler. No profile or
    /// ACL creation/elevation is performed here; host provisioning is required.
    pub(crate) unsafe fn blackchpok_open(root:&Path,workspace:&Path,sysroot:&Path,scratch:&Path,pin:[u8;32],profile:&str)->BlackChpokResult<Self>{
        if pin==[0;32]||!blackchpok_valid_compiler_profile(profile){return Err(BlackChpokCompilerError::Approval);}
        let root=blackchpok_directory(root)?;let workspace=blackchpok_directory(workspace)?;
        let sysroot=blackchpok_directory(sysroot)?;let scratch=blackchpok_directory(scratch)?;
        let folders=[&root,&workspace,&sysroot,&scratch];
        for i in 0..folders.len(){for j in i+1..folders.len(){if !blackchpok_separate(folders[i],folders[j]){return Err(BlackChpokCompilerError::Approval);}}}
        let workspace_scope=crate::blackchpok_verification::BlackChpokWorkspaceTools::blackchpok_new(&workspace)
            .map_err(|_|BlackChpokCompilerError::Approval)?;
        let rustc=blackchpok_local_path(&sysroot.join("bin").join("rustc.exe"))?;
        if rustc!=sysroot.join("bin").join("rustc.exe"){return Err(BlackChpokCompilerError::Approval);}
        let lease=BlackChpokWriterLease::blackchpok_acquire_named(&root,"blackchpok_queue.compiler.writer").map_err(blackchpok_unavailable)?;
        if !blackchpok_absent(&root.join(BLACKCHPOK_FENCE))||!blackchpok_absent(&root.join(BLACKCHPOK_INPUT))||
            fs::read_dir(&scratch).map_err(blackchpok_unavailable)?.next().is_some(){return Err(BlackChpokCompilerError::Uncertain);}
        let out=Self{workspace_scope,root,scratch,sysroot,rustc,pin,profile:profile.into(),_lease:lease};
        out.blackchpok_pinned_file(None)?;Ok(out)
    }
    fn blackchpok_pinned_file(&self,stop:Option<&AtomicBool>)->BlackChpokResult<File>{
        let before=fs::symlink_metadata(&self.rustc).map_err(blackchpok_unavailable)?;
        if !before.is_file()||blackchpok_linked(&before)||before.len()>512*1024*1024{return Err(BlackChpokCompilerError::Approval);}
        let mut file=blackchpok_open_read(&self.rustc).map_err(blackchpok_unavailable)?;
        if !blackchpok_single_link(&file).map_err(blackchpok_unavailable)?||
            !blackchpok_same_revision(&before,&file.metadata().map_err(blackchpok_unavailable)?)||
            (match stop{
                Some(stop)=>blackchpok_sha256_cancellable(&mut file,stop).map_err(|error|
                    if error.kind()==std::io::ErrorKind::Interrupted&&stop.load(Ordering::Acquire){
                        BlackChpokCompilerError::Cancelled
                    }else{blackchpok_unavailable(error)})?,
                None=>blackchpok_sha256(&mut file).map_err(blackchpok_unavailable)?,
            })!=self.pin||
            !blackchpok_same_revision(&before,&fs::symlink_metadata(&self.rustc).map_err(blackchpok_unavailable)?){
            return Err(BlackChpokCompilerError::Approval);
        }
        Ok(file)
    }
    fn blackchpok_run(&mut self,source:&str,stop:&AtomicBool)->BlackChpokResult<(i32,Vec<u8>,bool)>{
        if source.is_empty()||source.len()>BLACKCHPOK_LIMIT||source.contains('\0'){return Err(BlackChpokCompilerError::Policy);}
        if stop.load(Ordering::Acquire){return Err(BlackChpokCompilerError::Cancelled);}
        let _compiler=self.blackchpok_pinned_file(Some(stop))?;
        let fence=self.root.join(BLACKCHPOK_FENCE);let input=self.root.join(BLACKCHPOK_INPUT);
        if !blackchpok_absent(&fence)||!blackchpok_absent(&input)||fs::read_dir(&self.scratch).map_err(blackchpok_unavailable)?.next().is_some(){
            return Err(BlackChpokCompilerError::Uncertain);
        }
        // Stop after pin verification, before publishing compiler intent.
        if stop.load(Ordering::Acquire){return Err(BlackChpokCompilerError::Cancelled);}
        let mut marker=OpenOptions::new().write(true).create_new(true).open(&fence).map_err(|e|blackchpok_uncertain_io("create-intent",e))?;
        marker.write_all(b"BLACKCHPOK-WINDOWS-COMPILER-1\n").and_then(|_|marker.sync_all()).map_err(|e|blackchpok_uncertain_io("sync-intent",e))?;
        drop(marker);blackchpok_sync_directory(&self.root).map_err(|e|blackchpok_uncertain_io("sync-control",e))?;
        let mut source_file=OpenOptions::new().write(true).create_new(true).open(&input).map_err(|e|blackchpok_uncertain_io("create-input",e))?;
        source_file.write_all(source.as_bytes()).and_then(|_|source_file.sync_all()).map_err(|e|blackchpok_uncertain_io("sync-input",e))?;
        drop(source_file);
        let file=blackchpok_read_candidate(&input,source.as_bytes()).map_err(|e|{
            #[cfg(test)]
            eprintln!("BLACKCHPOK_LPAC_STAGE exact-input {e:?}");
            e
        })?;
        let result=self.blackchpok_spawn(&file,stop);drop(file);
        #[cfg(test)]
        if let Err(e)=&result{eprintln!("BLACKCHPOK_LPAC_STAGE child {e:?}");}
        if matches!(&result,Err(BlackChpokCompilerError::Uncertain)){return result;}
        // Never recursively delete a provisioned profile or unknown output.
        let artifact=self.scratch.join(BLACKCHPOK_OUTPUT);
        for entry in fs::read_dir(&self.scratch).map_err(|_|BlackChpokCompilerError::Uncertain)?{
            let entry=entry.map_err(|_|BlackChpokCompilerError::Uncertain)?;
            if entry.path()!=artifact{
                #[cfg(test)]
                eprintln!("BLACKCHPOK_LPAC_STAGE unexpected-scratch-entry");
                return Err(BlackChpokCompilerError::Uncertain);
            }
            let meta=fs::symlink_metadata(&artifact).map_err(|_|BlackChpokCompilerError::Uncertain)?;
            if !meta.is_file()||blackchpok_linked(&meta){return Err(BlackChpokCompilerError::Uncertain);}
            let file=blackchpok_open_read(&artifact).map_err(|_|BlackChpokCompilerError::Uncertain)?;
            if !blackchpok_single_link(&file).map_err(|_|BlackChpokCompilerError::Uncertain)?||
                !blackchpok_same_revision(&meta,&file.metadata().map_err(|_|BlackChpokCompilerError::Uncertain)?){
                return Err(BlackChpokCompilerError::Uncertain);
            }
            drop(file);
            fs::remove_file(&artifact).map_err(|_|BlackChpokCompilerError::Uncertain)?;
        }
        fs::remove_file(&input).and_then(|_|blackchpok_sync_directory(&self.root))
            .and_then(|_|fs::remove_file(&fence)).and_then(|_|blackchpok_sync_directory(&self.root))
            .map_err(|e|blackchpok_uncertain_io("cleanup-intent",e))?;
        result
    }
    fn blackchpok_spawn(&self,input:&File,stop:&AtomicBool)->BlackChpokResult<(i32,Vec<u8>,bool)>{
        self.blackchpok_spawn_mode(input,stop,false,true)
    }
    #[cfg(test)]
    fn blackchpok_probe_startup(&self,stop:&AtomicBool)->BlackChpokResult<(i32,Vec<u8>,bool)>{
        let input=self.blackchpok_pinned_file(None)?;
        self.blackchpok_spawn_mode(&input,stop,true,true)
    }
    #[cfg(test)]
    fn blackchpok_probe_ordinary_startup(&self,stop:&AtomicBool)->BlackChpokResult<(i32,Vec<u8>,bool)>{
        let input=self.blackchpok_pinned_file(None)?;
        self.blackchpok_spawn_mode(&input,stop,true,false)
    }
    #[cfg(test)]
    fn blackchpok_probe_host_startup(&self)->BlackChpokResult<(i32,Vec<u8>,bool)>{
        let sid=blackchpok_sid()?;
        let local=blackchpok_appcontainer_local(&sid)?;
        let encoded=blackchpok_environment(&self.scratch,&local,&self.sysroot)?;
        let decoded=String::from_utf16(&encoded).map_err(|_|BlackChpokCompilerError::Approval)?;
        let mut command=std::process::Command::new(&self.rustc);
        command.arg("--version").current_dir(&self.scratch).env_clear();
        for entry in decoded.split('\0').filter(|entry|!entry.is_empty()){
            let (key,value)=entry.split_once('=').ok_or(BlackChpokCompilerError::Approval)?;
            command.env(key,value);
        }
        let output=command.output().map_err(blackchpok_unavailable)?;
        let exit=output.status.code().unwrap_or(-1);
        let mut raw=output.stdout;
        raw.extend_from_slice(&output.stderr);
        let started=exit==0&&raw.starts_with(b"rustc 1.88.0");
        Ok((exit,raw,started))
    }
    fn blackchpok_spawn_mode(&self,input:&File,stop:&AtomicBool,startup_probe:bool,lpac:bool)->BlackChpokResult<(i32,Vec<u8>,bool)>{
        let job=blackchpok_job().map_err(|e|{
            #[cfg(test)]
            eprintln!("BLACKCHPOK_LPAC_STAGE job-creation {e:?}");
            e
        })?;
        let sid=blackchpok_sid()?;
        blackchpok_require_no_loopback(&sid).map_err(|e|{
            #[cfg(test)]
            eprintln!("BLACKCHPOK_LPAC_STAGE prelaunch-loopback {e:?}");
            e
        })?;
        let stdin=blackchpok_inherit_read(input)?;let (reader,writer)=blackchpok_pipe()?;
        let mut handles=[stdin.as_raw_handle(),writer.as_raw_handle()];
        let mut jobs=[job.as_raw_handle()];
        let mut caps=BlackChpokSecurityCapabilities{sid:sid.0,capabilities:null_mut(),count:0,reserved:0};
        let mut lpac_policy=1u32;
        let mut attrs=BlackChpokAttributes::blackchpok_new()?;
        // SAFETY: all attribute values outlive attrs; exact Windows ABI.
        unsafe{
            attrs.blackchpok_add(BLACKCHPOK_ATTR_SECURITY,&mut caps)?;
            attrs.blackchpok_add(BLACKCHPOK_ATTR_HANDLES,&mut handles)?;
            attrs.blackchpok_add(BLACKCHPOK_ATTR_JOB,&mut jobs)?;
            // The verified Job Object ACTIVE_PROCESS=1 limit blocks compiler children.
            // CHILD_PROCESS_POLICY causes rustc STATUS_DLL_INIT_FAILED in both AppContainer modes.
            if lpac{attrs.blackchpok_add(BLACKCHPOK_ATTR_LPAC,&mut lpac_policy)?;}
        }
        let application=blackchpok_wide(self.rustc.as_os_str())?;
        let work=blackchpok_wide(self.scratch.as_os_str())?;
        let command_text=if startup_probe{
            format!("\"{}\" --version",self.rustc.display())
        }else{
            format!("\"{}\" --sysroot \"{}\" --crate-name blackchpok_candidate --crate-type=lib --edition=2021 --emit=metadata --error-format=json -o candidate.rmeta -",
                self.rustc.display(),self.sysroot.display())
        };
        let mut command=blackchpok_wide(std::ffi::OsStr::new(&command_text))?;
        let local=blackchpok_appcontainer_local(&sid)?;
        let canonical=blackchpok_directory(&local)?;
        for path in [&self.root,&self.scratch,&self.sysroot,self.workspace_scope.blackchpok_workspace()]{
            if !blackchpok_separate(&canonical,path){
                return Err(blackchpok_approval_stage("profile-folder-overlap"));
            }
        }
        let env=blackchpok_environment(&self.scratch,&local,&self.sysroot)?;
        let mut startup:BlackChpokStartupEx=unsafe{std::mem::zeroed()};
        startup.startup.cb=std::mem::size_of::<BlackChpokStartupEx>() as u32;
        startup.startup.flags=0x100;startup.startup.stdin=handles[0];startup.startup.stdout=handles[1];startup.startup.stderr=handles[1];
        startup.attributes=attrs.storage.as_mut_ptr().cast();
        let mut info:BlackChpokProcessInfo=unsafe{std::mem::zeroed()};
        if stop.load(Ordering::Acquire){return Err(BlackChpokCompilerError::Cancelled);}
        // Atomic job assignment and suspended start. No fallback creation flags.
        let ok=unsafe{CreateProcessW(application.as_ptr(),command.as_mut_ptr(),null(),null(),1,0x00080000|0x4|0x400|0x08000000,
            env.as_ptr().cast(),work.as_ptr(),&mut startup.startup,&mut info)};
        // Capture the error immediately; destructors may call Win32
        // and overwrite GetLastError. Never retry without confinement.
        let launch_error=if ok==0{Some(std::io::Error::last_os_error())}else{None};
        drop(attrs);drop(stdin);drop(writer);
        if let Some(error)=launch_error{return Err(blackchpok_uncertain_io("CreateProcessW",error));}
        let process=blackchpok_handle(info.process).map_err(|_|BlackChpokCompilerError::Uncertain)?;
        let primary=blackchpok_handle(info.thread).map_err(|_|BlackChpokCompilerError::Uncertain)?;
        // Recheck after suspended creation. A trusted host must still
        // prevent concurrent policy changes during the compiler lifetime.
        let confined=blackchpok_validate_child(process.as_raw_handle(),job.as_raw_handle(),&sid,lpac)
            .and_then(|_|blackchpok_require_no_loopback(&sid).map_err(|e|{
                #[cfg(test)]
                eprintln!("BLACKCHPOK_LPAC_STAGE postlaunch-loopback {e:?}");
                e
            }));
        if confined.is_err(){
            blackchpok_stop_child(process.as_raw_handle(),job.as_raw_handle())?;
            return Err(BlackChpokCompilerError::Approval);
        }
        if stop.load(Ordering::Acquire){
            blackchpok_stop_child(process.as_raw_handle(),job.as_raw_handle())?;return Err(BlackChpokCompilerError::Cancelled);
        }
        if unsafe{ResumeThread(primary.as_raw_handle())}!=1{
            blackchpok_stop_child(process.as_raw_handle(),job.as_raw_handle())?;return Err(BlackChpokCompilerError::Uncertain);
        }
        let mut reader=File::from(reader);let mut raw=Vec::new();let start=Instant::now();
        let exit=loop{
            if stop.load(Ordering::Acquire)||start.elapsed()>=Duration::from_secs(30){
                blackchpok_stop_child(process.as_raw_handle(),job.as_raw_handle())?;
                return Err(if stop.load(Ordering::Acquire){BlackChpokCompilerError::Cancelled}else{BlackChpokCompilerError::Unavailable});
            }
            let mut available=0u32;
            let ok=unsafe{PeekNamedPipe(reader.as_raw_handle(),null_mut(),0,null_mut(),&mut available,null_mut())};
            if ok==0{
                let error=unsafe{GetLastError()};
                // A broken pipe means the inherited writer has closed;
                // wait for the process itself before interpreting status.
                if error!=109{
                    #[cfg(test)]
                    eprintln!("BLACKCHPOK_LPAC_STAGE peek-pipe win32={error}");
                    blackchpok_stop_child(process.as_raw_handle(),job.as_raw_handle())?;
                    return Err(BlackChpokCompilerError::Unavailable);
                }
            }
            if available>0{
                let mut buffer=[0u8;8192];let take=buffer.len().min(available as usize);
                let n=match reader.read(&mut buffer[..take]){
                    Ok(n) if n>0=>n,
                    result=>{
                        #[cfg(test)]
                        eprintln!("BLACKCHPOK_LPAC_STAGE read-pipe win32={:?}",
                            result.as_ref().err().and_then(std::io::Error::raw_os_error));
                        #[cfg(not(test))]
                        let _=result;
                        blackchpok_stop_child(process.as_raw_handle(),job.as_raw_handle())?;
                        return Err(BlackChpokCompilerError::Unavailable);
                    }
                };
                if raw.len()+n>BLACKCHPOK_DIAGNOSTICS{
                    blackchpok_stop_child(process.as_raw_handle(),job.as_raw_handle())?;return Err(BlackChpokCompilerError::Unavailable);
                }
                raw.extend_from_slice(&buffer[..n]);continue;
            }
            match unsafe{WaitForSingleObject(process.as_raw_handle(),10)}{
                0 if ok==0=>{
                    let mut code=0u32;
                    if unsafe{GetExitCodeProcess(process.as_raw_handle(),&mut code)}==0{
                        return Err(blackchpok_uncertain_io("GetExitCodeProcess",std::io::Error::last_os_error()));
                    }
                    break code as i32;
                }
                0=>{
                    // The process may have exited between peek and wait.
                    // Re-peek before considering the stream complete; an
                    // unexplained remaining writer is never a valid receipt.
                    std::thread::sleep(Duration::from_millis(1));
                }
                258=>(),
                _=>{blackchpok_stop_child(process.as_raw_handle(),job.as_raw_handle())?;return Err(BlackChpokCompilerError::Uncertain);}
            }
        };
        let artifact=self.scratch.join(BLACKCHPOK_OUTPUT);
        let compiled=if startup_probe{
            exit==0&&!raw.is_empty()&&raw.starts_with(b"rustc 1.88.0")
        }else{
            exit==0&&fs::symlink_metadata(&artifact).is_ok_and(|m|m.is_file()&&!blackchpok_linked(&m)&&m.len()>0&&m.len()<=16*1024*1024)
        };
        Ok((exit,raw,compiled))
    }
}
impl BlackChpokCompilerBackend for BlackChpokWindowsCompiler{
    fn blackchpok_profile(&self)->&str{&self.profile}
    fn blackchpok_check_workspace(&self,workspace:&Path)->BlackChpokResult<()>{
        crate::blackchpok_verification_compiler::blackchpok_check_compiler_workspace(&self.workspace_scope,workspace)
    }
    fn blackchpok_check_metadata(&mut self,source:&str,stop:&AtomicBool)->BlackChpokResult<Vec<u8>>{
        let (exit,raw,compiled)=self.blackchpok_run(source,stop)?;
        // Distinguish a loader/exception termination from a source
        // diagnostic or a missing artifact. No raw stderr, source, path
        // or environment is emitted, including in hosted review.
        #[cfg(test)]
        eprintln!("BLACKCHPOK_LPAC_COMPILER_EXIT status={:#010x} bytes={} artifact={compiled}",exit as u32,raw.len());
        blackchpok_native_receipt(&self.profile,source,Some(exit),&raw,compiled).map_err(|error|{
            #[cfg(test)]
            eprintln!("BLACKCHPOK_LPAC_STAGE compiler-receipt {error:?}");
            error
        })
    }
}

#[cfg(test)]
pub(crate) struct BlackChpokHostedCompilerFixture{
    base:PathBuf,
    pub(crate) workspace:PathBuf,
    pub(crate) queue:PathBuf,
    profile_created:bool,
}
#[cfg(test)]
#[link(name="userenv")]
extern "system"{
    fn CreateAppContainerProfile(name:*const u16,display:*const u16,description:*const u16,
        capabilities:*const c_void,count:u32,sid:*mut *mut c_void)->i32;
    fn DeleteAppContainerProfile(name:*const u16)->i32;
}
#[cfg(test)]
impl Drop for BlackChpokHostedCompilerFixture{
    fn drop(&mut self){
        if self.profile_created{
            if let Ok(name)=blackchpok_wide(std::ffi::OsStr::new(BLACKCHPOK_MONIKER)){
                // SAFETY: only a profile created by this disposable fixture.
                unsafe{DeleteAppContainerProfile(name.as_ptr());}
            }
        }
        let _=fs::remove_dir_all(&self.base);
    }
}
#[cfg(test)]
impl BlackChpokHostedCompilerFixture{
    pub(crate) fn blackchpok_create()->(Self,BlackChpokWindowsCompiler,String){
        use std::{ffi::OsString,process::Command};
        assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(),Ok("true"));
        assert_eq!(std::env::var("RUNNER_OS").as_deref(),Ok("Windows"));
        assert_eq!(std::env::var("RUNNER_ARCH").as_deref(),Ok("X64"));
        let temp=PathBuf::from(std::env::var_os("RUNNER_TEMP").unwrap());
        assert!(temp.is_absolute()&&temp.is_dir());
        let base=temp.join(format!("blackchpok_hosted_lpac_{}",std::process::id()));
        fs::create_dir(&base).unwrap();
        let mut fixture=Self{workspace:base.join("workspace"),queue:base.join("queue"),base,profile_created:false};
        let root=fixture.base.join("control");let scratch=fixture.base.join("scratch");
        let sysroot=fixture.base.join("sysroot");
        for dir in [&fixture.workspace,&fixture.queue,&root,&scratch,&sysroot]{fs::create_dir(dir).unwrap();}
        let source=PathBuf::from(std::env::var_os("BLACKCHPOK_REVIEW_RUSTC_SYSROOT").unwrap());
        assert!(source.is_absolute()&&source.join("bin/rustc.exe").is_file());
        assert!(!source.starts_with(&fixture.base));
        let system=PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        // No ACL change to the installed toolchain or the runner's normal
        // workspace. Copy only into the newly created fixture.
        let copy=Command::new(system.join("robocopy.exe")).arg(&source).arg(&sysroot)
            .args(["/E","/COPY:DAT","/DCOPY:DAT","/XJ","/R:0","/W:0","/NFL","/NDL","/NJH","/NJS","/NP"])
            .status().unwrap();
        assert!(copy.code().is_some_and(|n|(0..8).contains(&n)),"toolchain copy failed: {copy:?}");
        let mut source_file=File::open(source.join("bin/rustc.exe")).unwrap();
        let pin=blackchpok_sha256(&mut source_file).unwrap();
        assert_eq!(blackchpok_sha256(&mut File::open(sysroot.join("bin/rustc.exe")).unwrap()).unwrap(),pin);
        let name=blackchpok_wide(std::ffi::OsStr::new(BLACKCHPOK_MONIKER)).unwrap();
        let mut raw=null_mut();
        // Never reuse, alter or delete a pre-existing profile.
        let hr=unsafe{CreateAppContainerProfile(name.as_ptr(),name.as_ptr(),name.as_ptr(),null(),0,&mut raw)};
        assert_eq!(hr,0,"fresh hosted LPAC profile creation: {hr:#x}");
        fixture.profile_created=true;
        assert!(!raw.is_null());
        let sid=BlackChpokSid(raw);
        let expected=blackchpok_sid().unwrap();
        assert_ne!(unsafe{EqualSid(sid.0,expected.0)},0);
        blackchpok_require_no_loopback(&sid).unwrap();
        let mut text=null_mut();
        assert_ne!(unsafe{ConvertSidToStringSidW(sid.0,&mut text)},0);
        assert!(!text.is_null());
        let mut len=0;
        while len<184&&unsafe{*text.add(len)}!=0{len+=1;}
        let value=if len<184{String::from_utf16(unsafe{std::slice::from_raw_parts(text,len)}).ok()}else{None};
        unsafe{LocalFree(text.cast());}
        let value=value.expect("bounded SID");
        assert!(value.starts_with("S-1-15-2-")&&value.bytes().all(|b|b==b'S'||b==b'-'||b.is_ascii_digit()));
        let acl=|path:&Path,args:&[OsString]|{
            let status=Command::new(system.join("icacls.exe")).arg(path).args(args).status().unwrap();
            assert!(status.success(),"fixture ACL provisioning failed");
        };
        // AppContainer requires traverse permission on every ancestor,
        // while the fixture root grants the package read/execute and the
        // toolchain/scratch grant only their separate least-privilege ACLs.
        // The package SID needs traversal through the runner temp parent.
        // RX is non-inheriting here: it lists/traverses this one directory,
        // but grants no access to files beneath it. The fixture root and
        // pinned sysroot/scratch receive their own narrower ACLs.
        acl(&temp,&["/grant:r".into(),format!("*{value}:RX").into()]);
        acl(&fixture.base,&["/grant:r".into(),format!("*{value}:RX").into()]);
        acl(&sysroot,&["/grant:r".into(),format!("*{value}:(OI)(CI)RX").into(),"/T".into()]);
        acl(&scratch,&["/grant:r".into(),format!("*{value}:(OI)(CI)M").into()]);
        acl(&scratch,&["/setintegritylevel".into(),"(OI)(CI)L".into()]);
        for path in [&fixture.workspace,&fixture.queue,&root]{
            acl(path,&["/deny".into(),format!("*{value}:(OI)(CI)F").into()]);
        }
        let profile=format!("sha256:{}",crate::blackchpok_os_sha256::blackchpok_hex_sha256(pin));
        // SAFETY: only this isolated hosted test owns these temporary
        // paths, copied pinned toolchain and fresh confined profile.
        // This is not independent review or authority for a product host.
        let compiler=unsafe{BlackChpokWindowsCompiler::blackchpok_open(&root,&fixture.workspace,&sysroot,&scratch,pin,&profile)}.unwrap();
        fixture.workspace=fixture.workspace.canonicalize().unwrap();
        fixture.queue=fixture.queue.canonicalize().unwrap();
        (fixture,compiler,profile)
    }
}

#[cfg(test)]
mod blackchpok_tests{

    use super::*;
    // The negative control uses a real ordinary AppContainer with the
    // same package, zero capabilities and a Job Object. Never resume it.
    fn blackchpok_reject_ordinary_container(compiler:&BlackChpokWindowsCompiler){
        let job=blackchpok_job().unwrap();
        let sid=blackchpok_sid().unwrap();
        let mut caps=BlackChpokSecurityCapabilities{sid:sid.0,capabilities:null_mut(),count:0,reserved:0};
        let mut jobs=[job.as_raw_handle()];
        let mut attrs=BlackChpokAttributes::blackchpok_new().unwrap();
        unsafe{
            attrs.blackchpok_add(BLACKCHPOK_ATTR_SECURITY,&mut caps).unwrap();
            attrs.blackchpok_add(BLACKCHPOK_ATTR_JOB,&mut jobs).unwrap();
        }
        let application=blackchpok_wide(compiler.rustc.as_os_str()).unwrap();
        let work=blackchpok_wide(compiler.scratch.as_os_str()).unwrap();
        let mut command=blackchpok_wide(std::ffi::OsStr::new(&format!(
            "\"{}\" --version",compiler.rustc.display()))).unwrap();
        let local=blackchpok_appcontainer_local(&sid).unwrap();
        let env=blackchpok_environment(&compiler.scratch,&local,&compiler.sysroot).unwrap();
        let mut startup:BlackChpokStartupEx=unsafe{std::mem::zeroed()};
        startup.startup.cb=std::mem::size_of::<BlackChpokStartupEx>() as u32;
        startup.attributes=attrs.storage.as_mut_ptr().cast();
        let mut info:BlackChpokProcessInfo=unsafe{std::mem::zeroed()};
        let ok=unsafe{CreateProcessW(application.as_ptr(),command.as_mut_ptr(),null(),null(),0,
            0x00080000|0x4|0x400|0x08000000,env.as_ptr().cast(),work.as_ptr(),&mut startup.startup,&mut info)};
        assert_ne!(ok,0,"ordinary suspended AppContainer: {}",unsafe{GetLastError()});
        let process=blackchpok_handle(info.process).unwrap();
        let _primary=blackchpok_handle(info.thread).unwrap();
        let mut raw=null_mut();
        assert_ne!(unsafe{OpenProcessToken(process.as_raw_handle(),8|2,&mut raw)},0);
        let token=blackchpok_handle(raw).unwrap();
        assert_ne!(blackchpok_token_dword(token.as_raw_handle(),29).unwrap(),0);
        let observed=blackchpok_package_access(token.as_raw_handle(),&sid);
        let rejected=blackchpok_validate_child(process.as_raw_handle(),job.as_raw_handle(),&sid,true);
        blackchpok_stop_child(process.as_raw_handle(),job.as_raw_handle()).unwrap();
        assert_eq!(observed.unwrap(),(true,true),"ordinary AppContainer must retain package-group access");
        assert!(matches!(rejected,Err(BlackChpokCompilerError::Approval)));
        println!("BLACKCHPOK_LPAC_ORDINARY_CONTAINER_REJECTED");
    }
    fn blackchpok_probe_minimal_startup(
        compiler:&BlackChpokWindowsCompiler,executable:&Path,arguments:&str,lpac:bool,
    )->BlackChpokResult<i32>{
        let sid=blackchpok_sid()?;
        blackchpok_require_no_loopback(&sid)?;
        let local=blackchpok_appcontainer_local(&sid)?;
        let env=blackchpok_environment(&compiler.scratch,&local,&compiler.sysroot)?;
        let application=blackchpok_wide(executable.as_os_str())?;
        let mut command=blackchpok_wide(std::ffi::OsStr::new(&format!(
            "\"{}\" {arguments}",executable.display())))?;
        let work=blackchpok_wide(compiler.scratch.as_os_str())?;
        let mut caps=BlackChpokSecurityCapabilities{
            sid:sid.0,capabilities:null_mut(),count:0,reserved:0};
        let mut attrs=BlackChpokAttributes::blackchpok_new()?;
        let mut lpac_policy=1u32;
        unsafe{
            attrs.blackchpok_add(BLACKCHPOK_ATTR_SECURITY,&mut caps)?;
            if lpac{attrs.blackchpok_add(BLACKCHPOK_ATTR_LPAC,&mut lpac_policy)?;}
        }
        let mut startup:BlackChpokStartupEx=unsafe{std::mem::zeroed()};
        startup.startup.cb=std::mem::size_of::<BlackChpokStartupEx>() as u32;
        startup.attributes=attrs.storage.as_mut_ptr().cast();
        let mut info:BlackChpokProcessInfo=unsafe{std::mem::zeroed()};
        let flags=0x00080000|0x4|0x400|0x08000000;
        let created=unsafe{CreateProcessW(application.as_ptr(),command.as_mut_ptr(),null(),null(),0,
            flags,env.as_ptr().cast(),work.as_ptr(),&mut startup.startup,&mut info)};
        if created==0{return Err(blackchpok_approval_stage("minimal-container-create"));}
        let process=blackchpok_handle(info.process)?;
        let thread=blackchpok_handle(info.thread)?;
        let result=(||{
            let mut raw=null_mut();
            if unsafe{OpenProcessToken(process.as_raw_handle(),8|2,&mut raw)}==0{
                return Err(blackchpok_approval_stage("minimal-container-token"));
            }
            let token=blackchpok_handle(raw)?;
            if blackchpok_token_dword(token.as_raw_handle(),29)?==0{
                return Err(blackchpok_approval_stage("minimal-container-token-type"));
            }
            if lpac{
                blackchpok_require_lpac(token.as_raw_handle(),&sid)?;
            }else if blackchpok_package_access(token.as_raw_handle(),&sid)?!=(true,true){
                return Err(blackchpok_approval_stage("minimal-container-access"));
            }
            if unsafe{ResumeThread(thread.as_raw_handle())}==u32::MAX{
                return Err(blackchpok_approval_stage("minimal-container-resume"));
            }
            if unsafe{WaitForSingleObject(process.as_raw_handle(),10_000)}!=0{
                return Err(blackchpok_approval_stage("minimal-container-timeout"));
            }
            let mut exit=0u32;
            if unsafe{GetExitCodeProcess(process.as_raw_handle(),&mut exit)}==0{
                return Err(blackchpok_approval_stage("minimal-container-exit"));
            }
            Ok(exit as i32)
        })();
        if result.is_err(){unsafe{TerminateProcess(process.as_raw_handle(),1);}}
        result
    }
    fn blackchpok_probe_launch_variant(
        compiler:&BlackChpokWindowsCompiler,lpac:bool,use_job:bool,use_handles:bool,use_child:bool,
    )->BlackChpokResult<i32>{
        let sid=blackchpok_sid()?;
        blackchpok_require_no_loopback(&sid)?;
        let input=if use_handles{Some(compiler.blackchpok_pinned_file(None)?)}else{None};
        let stdin=match input.as_ref(){Some(file)=>Some(blackchpok_inherit_read(file)?),None=>None};
        let (reader,writer)=if use_handles{let (read,write)=blackchpok_pipe()?;(Some(read),Some(write))}else{(None,None)};
        let mut handles=match(stdin.as_ref(),writer.as_ref()){
            (Some(input),Some(output))=>Some([input.as_raw_handle(),output.as_raw_handle()]),
            _=>None,
        };
        let job=if use_job{Some(blackchpok_job()?)}else{None};
        let mut jobs=job.as_ref().map(|job|[job.as_raw_handle()]);
        let mut caps=BlackChpokSecurityCapabilities{sid:sid.0,capabilities:null_mut(),count:0,reserved:0};
        let mut child_policy=1u32;let mut lpac_policy=1u32;
        let mut attrs=BlackChpokAttributes::blackchpok_new()?;
        unsafe{
            attrs.blackchpok_add(BLACKCHPOK_ATTR_SECURITY,&mut caps)?;
            if let Some(handles)=handles.as_mut(){attrs.blackchpok_add(BLACKCHPOK_ATTR_HANDLES,handles)?;}
            if let Some(jobs)=jobs.as_mut(){attrs.blackchpok_add(BLACKCHPOK_ATTR_JOB,jobs)?;}
            if use_child{attrs.blackchpok_add(BLACKCHPOK_ATTR_CHILD,&mut child_policy)?;}
            if lpac{attrs.blackchpok_add(BLACKCHPOK_ATTR_LPAC,&mut lpac_policy)?;}
        }
        let application=blackchpok_wide(compiler.rustc.as_os_str())?;
        let work=blackchpok_wide(compiler.scratch.as_os_str())?;
        let mut command=blackchpok_wide(std::ffi::OsStr::new(&format!(
            r#""{}" --version"#,compiler.rustc.display())))?;
        let local=blackchpok_appcontainer_local(&sid)?;
        let env=blackchpok_environment(&compiler.scratch,&local,&compiler.sysroot)?;
        let mut startup:BlackChpokStartupEx=unsafe{std::mem::zeroed()};
        startup.startup.cb=std::mem::size_of::<BlackChpokStartupEx>() as u32;
        if let Some(handles)=handles.as_ref(){
            startup.startup.flags=0x100;
            startup.startup.stdin=handles[0];startup.startup.stdout=handles[1];startup.startup.stderr=handles[1];
        }
        startup.attributes=attrs.storage.as_mut_ptr().cast();
        let mut info:BlackChpokProcessInfo=unsafe{std::mem::zeroed()};
        let flags=0x00080000|0x4|0x400|0x08000000;
        let created=unsafe{CreateProcessW(application.as_ptr(),command.as_mut_ptr(),null(),null(),
            if use_handles{1}else{0},flags,env.as_ptr().cast(),work.as_ptr(),&mut startup.startup,&mut info)};
        if created==0{return Err(blackchpok_uncertain_io("variant-CreateProcessW",std::io::Error::last_os_error()));}
        let process=blackchpok_handle(info.process)?;
        let thread=blackchpok_handle(info.thread)?;
        drop(attrs);drop(stdin);drop(writer);drop(input);
        let result=(||{
            let mut raw=null_mut();
            if unsafe{OpenProcessToken(process.as_raw_handle(),8|2,&mut raw)}==0{
                return Err(blackchpok_approval_stage("variant-token"));
            }
            let token=blackchpok_handle(raw)?;
            if blackchpok_token_dword(token.as_raw_handle(),29)?==0{
                return Err(blackchpok_approval_stage("variant-token-type"));
            }
            if lpac{blackchpok_require_lpac(token.as_raw_handle(),&sid)?;}
            else if blackchpok_package_access(token.as_raw_handle(),&sid)?!=(true,true){
                return Err(blackchpok_approval_stage("variant-package-access"));
            }
            if let Some(job)=job.as_ref(){
                let mut assigned=0;
                if unsafe{IsProcessInJob(process.as_raw_handle(),job.as_raw_handle(),&mut assigned)}==0||assigned==0{
                    return Err(blackchpok_approval_stage("variant-job-membership"));
                }
            }
            if unsafe{ResumeThread(thread.as_raw_handle())}!=1{
                return Err(blackchpok_approval_stage("variant-resume"));
            }
            if unsafe{WaitForSingleObject(process.as_raw_handle(),10_000)}!=0{
                return Err(blackchpok_approval_stage("variant-timeout"));
            }
            let mut exit=0u32;
            if unsafe{GetExitCodeProcess(process.as_raw_handle(),&mut exit)}==0{
                return Err(blackchpok_approval_stage("variant-exit"));
            }
            Ok(exit as i32)
        })();
        if result.is_err(){
            if let Some(job)=job.as_ref(){unsafe{TerminateJobObject(job.as_raw_handle(),1);}}
            else{unsafe{TerminateProcess(process.as_raw_handle(),1);}}
            unsafe{WaitForSingleObject(process.as_raw_handle(),5_000);}
        }
        drop(reader);
        result
    }
    #[test]
    #[ignore="disposable hosted Windows x64 LPAC fixture only"]
    fn blackchpok_windows_lpac_hosted_rehearsal(){
        let (fixture,mut compiler,profile)=BlackChpokHostedCompilerFixture::blackchpok_create();
        blackchpok_reject_ordinary_container(&compiler);
        let stop=AtomicBool::new(false);
        // First isolate the security token from Job Object, inherited
        // handles and child-process attributes. These four probes launch
        // only trusted system/rustc binaries, with no inherited handles.
        let system=PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        for (label,executable,arguments,lpac) in [
            ("WHOAMI_APPCONTAINER",system.join("whoami.exe"),"/all",false),
            ("WHOAMI_LPAC",system.join("whoami.exe"),"/all",true),
            ("RUSTC_APPCONTAINER",compiler.rustc.clone(),"--version",false),
            ("RUSTC_LPAC",compiler.rustc.clone(),"--version",true),
        ]{
            match blackchpok_probe_minimal_startup(&compiler,&executable,arguments,lpac){
                Ok(exit)=>println!("BLACKCHPOK_LPAC_MINIMAL_{label} exit={:#010x}",exit as u32),
                Err(error)=>println!("BLACKCHPOK_LPAC_MINIMAL_{label} error={error:?}"),
            }
        }
        // Isolate each production-only process attribute without relaxing
        // the real Guardian launcher. Each disposable probe remains LPAC.
        for (label,use_job,use_handles,use_child) in [
            ("JOB",true,false,false),
            ("CHILD",false,false,true),
            ("HANDLES",false,true,false),
            ("JOB_CHILD",true,false,true),
            ("JOB_HANDLES",true,true,false),
            ("CHILD_HANDLES",false,true,true),
            ("FULL",true,true,true),
        ]{
            match blackchpok_probe_launch_variant(&compiler,true,use_job,use_handles,use_child){
                Ok(exit)=>{
                    println!("BLACKCHPOK_LPAC_VARIANT_{label} exit={:#010x}",exit as u32);
                    if !use_child{assert_eq!(exit,0,"confined variant {label} must start rustc");}
                },
                Err(error)=>{
                    println!("BLACKCHPOK_LPAC_VARIANT_{label} error={error:?}");
                    assert!(use_child,"confined variant {label} failed before rustc startup");
                },
            }
        }
        // Compare the complete production launch attributes separately.
        let host=compiler.blackchpok_probe_host_startup();
        let ordinary=compiler.blackchpok_probe_ordinary_startup(&stop);
        let restricted=compiler.blackchpok_probe_startup(&stop);
        let report=|label:&str,result:&BlackChpokResult<(i32,Vec<u8>,bool)>|{
            match result{
                Ok((exit,raw,started))=>println!("BLACKCHPOK_LPAC_STARTUP_{label} exit={:#010x} bytes={} started={started}",*exit as u32,raw.len()),
                Err(error)=>println!("BLACKCHPOK_LPAC_STARTUP_{label} error={error:?}"),
            }
        };
        report("HOST",&host);report("APPCONTAINER",&ordinary);report("LPAC",&restricted);
        let host_ok=host.as_ref().is_ok_and(|(_,_,started)|*started);
        let lpac_ok=restricted.as_ref().is_ok_and(|(_,_,started)|*started);
        assert!(host_ok&&lpac_ok,"rustc startup matrix did not admit host and LPAC");
        println!("BLACKCHPOK_LPAC_RUSTC_STARTUP_OK");
        use crate::blackchpok_verification_compiler::{blackchpok_verify_candidate,BlackChpokCompilerState};
        let secret=fixture.workspace.join("blackchpok_fixture_private.rs");
        fs::write(&secret,b"pub const FIXTURE:u32=42;").unwrap();
        assert_eq!(blackchpok_verify_candidate(&mut compiler,&profile,"pub fn f()->u32{42}",&stop).unwrap().blackchpok_state(),BlackChpokCompilerState::Compiled);
        assert_eq!(blackchpok_verify_candidate(&mut compiler,&profile,"pub fn f()->u32{false}",&stop).unwrap().blackchpok_state(),BlackChpokCompilerState::Failed);
        let denied=format!("#[path={:?}] mod private; pub fn f()->u32{{private::FIXTURE}}",secret.to_str().unwrap());
        assert_eq!(blackchpok_verify_candidate(&mut compiler,&profile,&denied,&stop).unwrap().blackchpok_state(),BlackChpokCompilerState::Failed);
        crate::blackchpok_native_model::blackchpok_tests::blackchpok_guardian_compiler_rehearsal(
            &mut compiler,&profile,&fixture.queue,&fixture.workspace);
        crate::blackchpok_native_model::blackchpok_tests::blackchpok_guardian_worker_rehearsal(
            compiler,&profile,&fixture.queue,&fixture.workspace);
        println!("BLACKCHPOK_LPAC_HOSTED_REAL_COMPILER_AND_WORKER_OK");
    }
    #[test]
    fn blackchpok_lpac_environment_contains_only_scoped_variables(){
        let local=Path::new(r"C:\fixture\AC");
        let scratch=Path::new(r"D:\fixture\scratch");
        let root=std::env::temp_dir().join(format!("blackchpok_lpac_env_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let sysroot=root.join("sysroot");
        fs::create_dir_all(sysroot.join("bin")).unwrap();
        let encoded=blackchpok_environment(scratch,local,&sysroot).unwrap();
        assert!(encoded.ends_with(&[0,0]));
        let decoded=String::from_utf16(&encoded[..encoded.len()-2]).unwrap();
        let entries=decoded.split('\0').collect::<Vec<_>>();
        assert_eq!(entries.len(),5);
        assert_eq!(entries[0],r"LOCALAPPDATA=C:\fixture\AC");
        let system_root=entries[2].strip_prefix("SystemRoot=").unwrap();
        assert_eq!(entries[1],format!("PATH={};{}\\System32",sysroot.join("bin").display(),system_root));
        assert_eq!(entries[3],r"TEMP=D:\fixture\scratch");
        assert_eq!(entries[4],r"TMP=D:\fixture\scratch");
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn blackchpok_windows_x64_sdk_layout_and_job_limits(){
        assert_eq!(std::mem::size_of::<BlackChpokStartupInfo>(),104);
        assert_eq!(std::mem::size_of::<BlackChpokStartupEx>(),112);
        assert_eq!(std::mem::size_of::<BlackChpokSecurityCapabilities>(),24);
        assert_eq!(std::mem::size_of::<BlackChpokExtendedLimits>(),144);
        assert_eq!(std::mem::offset_of!(BlackChpokExtendedLimits,process_memory),112);
        let _job=blackchpok_job().expect("Windows Job Object configuration must roundtrip");
    }
    #[test]
    fn blackchpok_windows_candidate_stdin_exact_bytes(){
        let root=std::env::temp_dir().join(format!("blackchpok_compiler_input_{}_{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        struct BlackChpokCleanup(PathBuf);
        impl Drop for BlackChpokCleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let _cleanup=BlackChpokCleanup(root.clone());
        let path=root.join("input");
        fs::write(&path,b"fn f() {}").unwrap();
        assert!(matches!(blackchpok_read_candidate(&path,b"fn g() {}"),Err(BlackChpokCompilerError::Uncertain)));
        let mut file=blackchpok_read_candidate(&path,b"fn f() {}").unwrap();
        let mut bytes=Vec::new();file.read_to_end(&mut bytes).unwrap();assert_eq!(bytes,b"fn f() {}");
        drop(file);
        fs::hard_link(&path,root.join("alias")).unwrap();
        assert!(matches!(blackchpok_read_candidate(&path,b"fn f() {}"),Err(BlackChpokCompilerError::Uncertain)));
    }
    // This explicitly ignored host acceptance test never provisions an LPAC,
    // changes ACLs, creates exemptions or uses real user workspace data.
    #[test]
    #[ignore="requires dedicated independently reviewed Windows LPAC profile and empty fixture directories"]
    fn blackchpok_windows_lpac_physical_rehearsal(){
        assert_eq!(std::env::var("BLACKCHPOK_TEST_LPAC_ADMITTED").as_deref(),Ok("explicit-host-review"));
        let dir=|name:&str|blackchpok_directory(&PathBuf::from(std::env::var_os(name).expect("explicit fixture path required"))).unwrap();
        let root=dir("BLACKCHPOK_TEST_LPAC_ROOT");
        let workspace=dir("BLACKCHPOK_TEST_LPAC_WORKSPACE");
        let queue=dir("BLACKCHPOK_TEST_LPAC_QUEUE");
        let scratch=dir("BLACKCHPOK_TEST_LPAC_SCRATCH");
        let sysroot=dir("BLACKCHPOK_TEST_LPAC_SYSROOT");
        let dirs=[&root,&workspace,&queue,&scratch,&sysroot];
        for i in 0..dirs.len(){for j in i+1..dirs.len(){assert!(blackchpok_separate(dirs[i],dirs[j]));}}
        for path in [&root,&workspace,&queue,&scratch]{assert!(fs::read_dir(path).unwrap().next().is_none());}
        let pin=crate::blackchpok_os_sha256::blackchpok_parse_sha256(
            &std::env::var("BLACKCHPOK_TEST_LPAC_RUSTC_SHA256").expect("independent compiler pin required")).unwrap();
        let profile=std::env::var("BLACKCHPOK_TEST_LPAC_PROFILE").expect("independent sandbox profile pin required");
        // SAFETY: explicit ignored test, separate reviewed local fixture
        // roots and preprovisioned LPAC. This does not verify ACLs by itself.
        let mut compiler=unsafe{BlackChpokWindowsCompiler::blackchpok_open(&root,&workspace,&sysroot,&scratch,pin,&profile)}.unwrap();
        assert!(compiler.blackchpok_check_workspace(&workspace).is_ok());
        assert_eq!(compiler.blackchpok_check_workspace(&root),Err(BlackChpokCompilerError::Approval));
        let stop=AtomicBool::new(true);
        assert!(matches!(compiler.blackchpok_pinned_file(Some(&stop)),Err(BlackChpokCompilerError::Cancelled)));
        assert!(matches!(compiler.blackchpok_run("pub fn f() {}",&stop),Err(BlackChpokCompilerError::Cancelled)));
        assert!(blackchpok_absent(&root.join(BLACKCHPOK_FENCE)));
        stop.store(false,Ordering::Release);
        use crate::blackchpok_verification_compiler::{blackchpok_verify_candidate,BlackChpokCompilerState};
        let secret=workspace.join("guardian_fixture_private.rs");
        OpenOptions::new().write(true).create_new(true).open(&secret).unwrap()
            .write_all(b"pub const FIXTURE:u32=42;").unwrap();
        let good=blackchpok_verify_candidate(&mut compiler,&profile,"pub fn f()->u32{42}",&stop).unwrap();
        assert_eq!(good.blackchpok_state(),BlackChpokCompilerState::Compiled);
        let denied=format!("#[path={:?}] mod private; pub fn f()->u32{{private::FIXTURE}}",secret.to_str().unwrap());
        let bad=blackchpok_verify_candidate(&mut compiler,&profile,&denied,&stop).unwrap();
        assert_eq!(bad.blackchpok_state(),BlackChpokCompilerState::Failed);
        crate::blackchpok_native_model::blackchpok_tests::blackchpok_guardian_compiler_rehearsal(
            &mut compiler,&profile,&queue,&workspace);
        assert!(blackchpok_absent(&root.join(BLACKCHPOK_FENCE)));
        assert!(blackchpok_absent(&root.join(BLACKCHPOK_INPUT)));
        assert!(fs::read_dir(&scratch).unwrap().next().is_none());
        println!("BLACKCHPOK_WINDOWS_LPAC_COMPILER_AGENT_EVIDENCE_OK");
        // Transfer the same independently admitted compiler into the
        // actual continuous worker. No new native admission or sandbox.
        crate::blackchpok_native_model::blackchpok_tests::blackchpok_guardian_worker_rehearsal(
            compiler,&profile,&queue,&workspace);
        assert!(blackchpok_absent(&root.join(BLACKCHPOK_FENCE)));
        assert!(blackchpok_absent(&root.join(BLACKCHPOK_INPUT)));
        assert!(fs::read_dir(&scratch).unwrap().next().is_none());
    }
    #[test]
    fn blackchpok_windows_loopback_exemption_is_fail_closed(){
        let sid=blackchpok_sid().unwrap();
        assert!(blackchpok_check_loopback_entries(&sid,&[]).is_ok());
        let entry=BlackChpokSidAndAttributes{sid:sid.0,attributes:0};
        assert!(matches!(blackchpok_check_loopback_entries(&sid,&[entry]),Err(BlackChpokCompilerError::Approval)));
        let invalid=BlackChpokSidAndAttributes{sid:null_mut(),attributes:0};
        assert!(matches!(blackchpok_check_loopback_entries(&sid,&[invalid]),Err(BlackChpokCompilerError::Approval)));
    }
    // Actual OS API rehearsal, not a synthetic SID-list check. This
    // performs no profile creation, firewall edits or child execution.
    // A missing service or dedicated SID exemption fails the gate.
    #[test]
    fn blackchpok_windows_system_loopback_query(){
        let sid=blackchpok_sid().expect("derive dedicated compiler SID");
        blackchpok_require_no_loopback(&sid).expect("read-only FirewallAPI policy admission failed");
    }
    #[test]
    fn blackchpok_windows_refuses_malformed_admission(){
        let p=Path::new("invalid");
        assert!(matches!(unsafe{BlackChpokWindowsCompiler::blackchpok_open(p,p,p,p,[0;32],"invalid")},Err(BlackChpokCompilerError::Approval)));
    }
}
