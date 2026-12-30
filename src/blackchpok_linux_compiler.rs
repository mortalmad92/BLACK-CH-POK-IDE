//! First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-LINUX-COMPILER; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Linux x86_64 native metadata-only rustc isolation candidate.
//! HANDOFF: docs/blackchpok_handoff.md
//! Historical bounded compiler lifecycle: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8.
//! Linux Landlock >=5, no_new_privs, seccomp allowlist, private scratch,
//! no shell, Cargo, Docker, proc-macro dependencies or candidate execution.
//! Host admission and independent kernel/toolchain review remain mandatory.
#![deny(unsafe_op_in_unsafe_fn)]
use crate::{blackchpok_verification_compiler::{BlackChpokCompilerBackend,BlackChpokCompilerError,blackchpok_valid_compiler_profile},
    blackchpok_verification::{blackchpok_open_read,blackchpok_same_revision,blackchpok_single_link},
    blackchpok_queue::BlackChpokWriterLease,blackchpok_durable::blackchpok_sync_directory,
    blackchpok_os_sha256::{blackchpok_sha256,blackchpok_sha256_cancellable},
    blackchpok_verification_compiler::blackchpok_native_receipt};
use std::{fs::{self,File,OpenOptions},io::{self,Read,Write},
    os::{fd::AsRawFd,unix::{fs::{DirBuilderExt,PermissionsExt,OpenOptionsExt,MetadataExt},process::CommandExt}},
    path::{Path,PathBuf},process::{Command,Stdio,ExitStatus},sync::atomic::{AtomicBool,Ordering},thread,time::{Duration,Instant}};
type BlackChpokResult<T>=Result<T,BlackChpokCompilerError>;
const BLACKCHPOK_LIMIT:usize=64*1024;
const BLACKCHPOK_DIAGNOSTICS:usize=256*1024;
const BLACKCHPOK_READ:u64=(1<<2)|(1<<3);
const BLACKCHPOK_EXEC:u64=1|(1<<2);
// rustc 1.88 encodes metadata in an rmeta child directory, then renames
// it into the output directory. REFER is necessary for this cross-directory
// move, even on the same filesystem. Grant it ONLY below private scratch;
// both source and destination must satisfy Landlock, never outside scratch.
const BLACKCHPOK_REFER:u64=1<<13;
const BLACKCHPOK_SCRATCH:u64=BLACKCHPOK_READ|(1<<1)|(1<<4)|(1<<5)|(1<<7)|(1<<8)|BLACKCHPOK_REFER|(1<<14);
const BLACKCHPOK_HANDLED:u64=(1<<16)-1;
const BLACKCHPOK_FENCE:&str="blackchpok_queue.compiler.inflight";
const BLACKCHPOK_WORK:&str="blackchpok_queue.compiler.work";
extern "C"{
    fn syscall(n:isize,...)->isize;
    fn prctl(option:i32,...)->i32;
    fn setrlimit(resource:i32,limit:*const BlackChpokRlimit)->i32;
    fn close(fd:i32)->i32;
    fn getuid()->u32;
    fn geteuid()->u32;
    fn getppid()->i32;
    fn umask(mask:u32)->u32;
}
#[repr(C)]
struct BlackChpokRlimit{current:u64,maximum:u64}
#[repr(C)]
struct BlackChpokLandlockAttr{fs:u64,net:u64}
#[repr(C,packed)]
struct BlackChpokLandlockPath{access:u64,fd:i32}
#[repr(C)]
#[derive(Clone,Copy,Debug)]
struct BlackChpokFilter{code:u16,jt:u8,jf:u8,k:u32}
#[repr(C)]
struct BlackChpokFilterProgram{len:u16,filter:*const BlackChpokFilter}
fn blackchpok_instruction(code:u16,jt:u8,jf:u8,k:u32)->BlackChpokFilter{BlackChpokFilter{code,jt,jf,k}}
fn blackchpok_filter()->Vec<BlackChpokFilter>{
    const ALLOW:u32=0x7fff0000;
    const KILL:u32=0x80000000;
    const DENY:u32=0x00050001; // EPERM
    let mut f=vec![
        blackchpok_instruction(0x20,0,0,4), // seccomp_data.arch
        blackchpok_instruction(0x15,1,0,0xc000003e), // AUDIT_ARCH_X86_64
        blackchpok_instruction(0x06,0,0,KILL),
        blackchpok_instruction(0x20,0,0,0), // nr
        blackchpok_instruction(0x35,0,1,0x40000000), // reject x32 ABI
        blackchpok_instruction(0x06,0,0,KILL),
    ];
    // Only glibc pthread clone flags, not process creation or namespaces.
    f.extend([
        blackchpok_instruction(0x15,0,8,56),
        blackchpok_instruction(0x20,0,0,20), // arg0 upper word
        blackchpok_instruction(0x15,1,0,0),
        blackchpok_instruction(0x06,0,0,DENY),
        blackchpok_instruction(0x20,0,0,16),
        blackchpok_instruction(0x15,1,0,0x003d0f00),
        blackchpok_instruction(0x15,0,1,0x013d0f00),
        blackchpok_instruction(0x06,0,0,ALLOW),
        blackchpok_instruction(0x06,0,0,DENY),
    ]);
    // clone3 is intentionally ENOSYS so glibc falls back to checked clone.
    for (nr,result) in [(435,0x00050026),(16,0x00050019)]{
        f.extend([blackchpok_instruction(0x15,0,1,nr),blackchpok_instruction(0x06,0,0,result)]);
    }
    // Narrow fcntl, prctl to local descriptor/thread bookkeeping only.
    for (nr,offset,values) in [(72,24,&[0,1,2,3,4,1030][..]),(157,16,&[15,16][..])]{
        let mut block=vec![blackchpok_instruction(0x20,0,0,offset+4),blackchpok_instruction(0x15,1,0,0),
            blackchpok_instruction(0x06,0,0,DENY),blackchpok_instruction(0x20,0,0,offset)];
        for value in values{block.extend([blackchpok_instruction(0x15,0,1,*value),blackchpok_instruction(0x06,0,0,ALLOW)]);}
        block.push(blackchpok_instruction(0x06,0,0,DENY));
        f.push(blackchpok_instruction(0x15,0,block.len() as u8,nr));f.extend(block);
    }
    // prlimit64: query own limits only; cannot change another process.
    let mut block=Vec::new();
    for offset in [16,20,32,36]{
        block.extend([blackchpok_instruction(0x20,0,0,offset),blackchpok_instruction(0x15,1,0,0),
            blackchpok_instruction(0x06,0,0,DENY)]);
    }
    block.push(blackchpok_instruction(0x06,0,0,ALLOW));
    f.push(blackchpok_instruction(0x15,0,block.len() as u8,302));f.extend(block);
    // x86_64 syscall allowlist. All path access is further constrained by
    // Landlock. No sockets, fork/vfork, ptrace, signals to other processes,
    // namespaces, mounts, io_uring, BPF, keyrings or permission changes.
    for nr in [0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,17,18,19,20,21,22,23,24,25,26,27,28,
        32,33,35,39,59,60,63,74,75,77,78,79,80,82,83,84,85,87,89,96,97,98,99,102,104,107,108,
        110,111,118,120,131,143,145,158,186,202,204,217,218,219,228,229,230,231,257,258,262,263,
        264,267,269,270,271,273,292,293,316,318,324,332,334,439,449]{
        f.extend([blackchpok_instruction(0x15,0,1,nr),blackchpok_instruction(0x06,0,0,ALLOW)]);
    }
    f.push(blackchpok_instruction(0x06,0,0,DENY));f
}
fn blackchpok_abi()->isize{
    // SAFETY: Landlock version query takes no pointer.
    unsafe{syscall(444, std::ptr::null::<BlackChpokLandlockAttr>(),0usize,1u32)}
}
fn blackchpok_unavailable(_:io::Error)->BlackChpokCompilerError{BlackChpokCompilerError::Unavailable}
fn blackchpok_absent(path:&Path)->bool{
    matches!(fs::symlink_metadata(path),Err(e) if e.kind()==io::ErrorKind::NotFound)
}
fn blackchpok_dir(path:&Path)->BlackChpokResult<PathBuf>{
    let meta=fs::symlink_metadata(path).map_err(blackchpok_unavailable)?;
    let p=path.canonicalize().map_err(blackchpok_unavailable)?;
    if !path.is_absolute()||p!=path||!meta.is_dir()||meta.file_type().is_symlink()||p.parent().is_none(){
        return Err(BlackChpokCompilerError::Approval);
    }
    Ok(p)
}
fn blackchpok_separate(a:&Path,b:&Path)->bool{!a.starts_with(b)&&!b.starts_with(a)}
fn blackchpok_path_rule(path:&Path,access:u64)->io::Result<(File,u64)>{
    let file=OpenOptions::new().read(true).custom_flags(0x200000|0x80000).open(path)?;
    Ok((file,access))
}
fn blackchpok_apply(rules:&[(File,u64)],filter:&[BlackChpokFilter],parent:i32)->io::Result<()>{
    // Runs after fork, before exec: only preallocated data and native calls.
    // No allocations, filesystem discovery, locks or Rust process APIs here.
    // SAFETY: C ABI structures and borrowed buffers remain valid through
    // synchronous calls. All raw fd/return values checked before exec.
    unsafe{
        if getuid()==0||geteuid()==0{return Err(io::Error::from_raw_os_error(1));}
        let mut cap_header=[0x20080522u32,0];
        let mut caps=[0u32;6];
        if syscall(125,cap_header.as_mut_ptr(),caps.as_mut_ptr())!=0||caps.iter().any(|&v|v!=0){
            return Err(io::Error::from_raw_os_error(1));
        }
        if prctl(1,9usize,0usize,0usize,0usize)!=0||getppid()!=parent{
            return Err(io::Error::from_raw_os_error(1));
        }
        umask(0o077);
        for (resource,value) in [(0,20),(1,16*1024*1024),(4,0),(7,64),(9,4*1024*1024*1024u64)]{
            if setrlimit(resource,&BlackChpokRlimit{current:value,maximum:value})!=0{return Err(io::Error::last_os_error());}
        }
        // All inherited non-stdio descriptors (including rule handles and
        // std's spawn error pipe) close atomically at exec.
        if syscall(436,3u32,u32::MAX,4u32)!=0{return Err(io::Error::last_os_error());}
        if prctl(38,1usize,0usize,0usize,0usize)!=0{return Err(io::Error::last_os_error());}
        let attr=BlackChpokLandlockAttr{fs:BLACKCHPOK_HANDLED,net:3};
        let fd=syscall(444,&attr as *const BlackChpokLandlockAttr,std::mem::size_of_val(&attr),0u32);
        if fd<0{return Err(io::Error::last_os_error());}
        for (file,access) in rules{
            let rule=BlackChpokLandlockPath{access:*access,fd:file.as_raw_fd()};
            if syscall(445,fd as i32,1u32,&rule as *const BlackChpokLandlockPath,0u32)!=0{
                let error=io::Error::last_os_error();close(fd as i32);return Err(error);
            }
        }
        let rc=syscall(446,fd as i32,0u32);let error=io::Error::last_os_error();close(fd as i32);
        if rc!=0{return Err(error);}
        let program=BlackChpokFilterProgram{len:filter.len() as u16,filter:filter.as_ptr()};
        if prctl(22,2usize,&program as *const BlackChpokFilterProgram,0usize,0usize)!=0{return Err(io::Error::last_os_error());}
        Ok(())
    }
}
pub(crate) struct BlackChpokLinuxCompiler{
    workspace_scope:crate::blackchpok_verification::BlackChpokWorkspaceTools,
    root:PathBuf,sysroot:PathBuf,rustc:PathBuf,pin:[u8;32],profile:String,_lease:BlackChpokWriterLease,
}
impl BlackChpokLinuxCompiler{
    /// SAFETY: independent host review must admit the complete immutable
    /// toolchain/sysroot, OS loader/libraries, kernel and this exact policy.
    /// The profile is externally pinned, not proof supplied by the model.
    /// Private profile and toolchain must not be adversarially writable.
    /// No product UI caller until native isolation is independently accepted.
    pub(crate) unsafe fn blackchpok_open(root:&Path,workspace:&Path,sysroot:&Path,pin:[u8;32],profile:&str)->BlackChpokResult<Self>{
        if !blackchpok_valid_compiler_profile(profile)||pin==[0;32]||blackchpok_abi()<5{return Err(BlackChpokCompilerError::Approval);}
        let root=blackchpok_dir(root)?;let workspace=blackchpok_dir(workspace)?;let sysroot=blackchpok_dir(sysroot)?;
        let meta=fs::metadata(&root).map_err(blackchpok_unavailable)?;
        if meta.permissions().mode()&0o077!=0||meta.uid()!=unsafe{geteuid()}||!blackchpok_separate(&root,&workspace)
            ||!blackchpok_separate(&sysroot,&workspace)||!blackchpok_separate(&sysroot,&root){
            return Err(BlackChpokCompilerError::Approval);
        }
        let workspace_scope=crate::blackchpok_verification::BlackChpokWorkspaceTools::blackchpok_new(&workspace)
            .map_err(|_|BlackChpokCompilerError::Approval)?;
        let rustc=sysroot.join("bin/rustc");
        if rustc.canonicalize().map_err(blackchpok_unavailable)?!=rustc||sysroot.join("lib").canonicalize().map_err(blackchpok_unavailable)?!=sysroot.join("lib"){
            return Err(BlackChpokCompilerError::Approval);
        }
        let _lease=BlackChpokWriterLease::blackchpok_acquire_named(&root,"blackchpok_queue.compiler.writer").map_err(blackchpok_unavailable)?;
        if !blackchpok_absent(&root.join(BLACKCHPOK_FENCE))||!blackchpok_absent(&root.join(BLACKCHPOK_WORK)){
            return Err(BlackChpokCompilerError::Uncertain);
        }
        let out=Self{workspace_scope,root,sysroot,rustc,pin,profile:profile.into(),_lease};
        out.blackchpok_check_pin(None)?;Ok(out)
    }
    fn blackchpok_check_pin(&self,stop:Option<&AtomicBool>)->BlackChpokResult<()>{
        let before=fs::symlink_metadata(&self.rustc).map_err(blackchpok_unavailable)?;
        if !before.is_file()||before.file_type().is_symlink()||before.len()>512*1024*1024{return Err(BlackChpokCompilerError::Approval);}
        let mut f=blackchpok_open_read(&self.rustc).map_err(blackchpok_unavailable)?;
        if !blackchpok_single_link(&f).map_err(blackchpok_unavailable)?||
            !blackchpok_same_revision(&before,&f.metadata().map_err(blackchpok_unavailable)?)||
            (match stop{
                Some(stop)=>blackchpok_sha256_cancellable(&mut f,stop).map_err(|error|
                    if error.kind()==std::io::ErrorKind::Interrupted&&stop.load(Ordering::Acquire){
                        BlackChpokCompilerError::Cancelled
                    }else{blackchpok_unavailable(error)})?,
                None=>blackchpok_sha256(&mut f).map_err(blackchpok_unavailable)?,
            })!=self.pin||
            !blackchpok_same_revision(&before,&fs::symlink_metadata(&self.rustc).map_err(blackchpok_unavailable)?){
            return Err(BlackChpokCompilerError::Approval);
        }
        Ok(())
    }
    fn blackchpok_run(&mut self,source:&str,stop:&AtomicBool)->BlackChpokResult<(ExitStatus,Vec<u8>,bool)>{
        if source.is_empty()||source.len()>BLACKCHPOK_LIMIT||source.contains('\0'){return Err(BlackChpokCompilerError::Policy);}
        if stop.load(Ordering::Acquire){return Err(BlackChpokCompilerError::Cancelled);}
        self.blackchpok_check_pin(Some(stop))?;
        let fence=self.root.join(BLACKCHPOK_FENCE);let work=self.root.join(BLACKCHPOK_WORK);
        if !blackchpok_absent(&fence)||!blackchpok_absent(&work){return Err(BlackChpokCompilerError::Uncertain);}
        // Stop after pin verification, before publishing compiler intent.
        if stop.load(Ordering::Acquire){return Err(BlackChpokCompilerError::Cancelled);}
        let mut marker=OpenOptions::new().write(true).create_new(true).mode(0o600).open(&fence).map_err(|_|BlackChpokCompilerError::Uncertain)?;
        marker.write_all(b"BLACKCHPOK-NATIVE-COMPILER-1\n").and_then(|_|marker.sync_all()).map_err(|_|BlackChpokCompilerError::Uncertain)?;
        drop(marker);blackchpok_sync_directory(&self.root).map_err(|_|BlackChpokCompilerError::Uncertain)?;
        fs::DirBuilder::new().mode(0o700).create(&work).map_err(|_|BlackChpokCompilerError::Uncertain)?;
        let result=self.blackchpok_spawn(source,stop,&work);
        // No cleanup on uncertain spawn or termination. Host must reconcile.
        if matches!(&result,Err(BlackChpokCompilerError::Uncertain)){return result;}
        fs::remove_dir_all(&work).and_then(|_|blackchpok_sync_directory(&self.root))
            .and_then(|_|fs::remove_file(&fence)).and_then(|_|blackchpok_sync_directory(&self.root))
            .map_err(|_|BlackChpokCompilerError::Uncertain)?;
        result
    }
    fn blackchpok_rules(&self,work:&Path)->BlackChpokResult<Vec<(File,u64)>>{
        let mut rules=vec![blackchpok_path_rule(&self.rustc,BLACKCHPOK_EXEC).map_err(blackchpok_unavailable)?,
            blackchpok_path_rule(&self.sysroot.join("lib"),BLACKCHPOK_READ).map_err(blackchpok_unavailable)?,
            blackchpok_path_rule(work,BLACKCHPOK_SCRATCH).map_err(blackchpok_unavailable)?];
        // Deliberately narrow initial Debian/Ubuntu x86_64 OS ABI. Other
        // layouts require a separately reviewed profile, never broad '/'.
        for (path,access) in [("/usr/lib/x86_64-linux-gnu",BLACKCHPOK_READ),("/etc/ld.so.cache",1<<2),
            ("/usr/lib/x86_64-linux-gnu/ld-linux-x86-64.so.2",BLACKCHPOK_EXEC)]{
            rules.push(blackchpok_path_rule(Path::new(path),access).map_err(blackchpok_unavailable)?);
        }
        Ok(rules)
    }
    fn blackchpok_spawn(&self,source:&str,stop:&AtomicBool,work:&Path)->BlackChpokResult<(ExitStatus,Vec<u8>,bool)>{
        let rules=self.blackchpok_rules(work)?;
        let filter=blackchpok_filter();let parent=std::process::id() as i32;
        let mut cmd=Command::new(&self.rustc);
        cmd.env_clear().env("LANG","C").env("TMPDIR",work).current_dir(work)
            .arg("--sysroot").arg(&self.sysroot)
            .args(["--crate-name","blackchpok_candidate","--crate-type=lib","--edition=2021","--emit=metadata",
                "--error-format=json","-o","candidate.rmeta","-"])
            .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        // SAFETY: pre_exec closure uses only prepared data/native calls.
        unsafe{cmd.pre_exec(move||blackchpok_apply(&rules,&filter,parent));}
        if stop.load(Ordering::Acquire){return Err(BlackChpokCompilerError::Cancelled);}
        let mut child=cmd.spawn().map_err(|_|BlackChpokCompilerError::Uncertain)?;
        let Some(mut reader)=child.stderr.take()else{let _=child.kill();let _=child.wait();return Err(BlackChpokCompilerError::Uncertain);};
        let Some(mut writer)=child.stdin.take()else{let _=child.kill();let _=child.wait();return Err(BlackChpokCompilerError::Uncertain);};
        let (status,raw,written)=thread::scope(|scope|{
            let read=scope.spawn(move||{let mut out=Vec::new();let mut buf=[0u8;8192];let mut excess=false;
                loop{let n=reader.read(&mut buf)?;if n==0{break;}
                    if out.len()+n<=BLACKCHPOK_DIAGNOSTICS&&!excess{out.extend_from_slice(&buf[..n]);}else{excess=true;}}
                if excess{Err(io::Error::from(io::ErrorKind::InvalidData))}else{Ok(out)}});
            let write=scope.spawn(move||writer.write_all(source.as_bytes()));
            let start=Instant::now();
            let status=loop{
                if stop.load(Ordering::Acquire)||start.elapsed()>=Duration::from_secs(30){
                    let _=child.kill();
                    break match child.wait(){Ok(_)=>Err(if stop.load(Ordering::Acquire){BlackChpokCompilerError::Cancelled}else{BlackChpokCompilerError::Unavailable}),
                        Err(_)=>Err(BlackChpokCompilerError::Uncertain)};
                }
                match child.try_wait(){
                    Ok(Some(status))=>break Ok(status),
                    Ok(None)=>thread::sleep(Duration::from_millis(10)),
                    Err(_)=>{let _=child.kill();break match child.wait(){Ok(_)=>Err(BlackChpokCompilerError::Unavailable),Err(_)=>Err(BlackChpokCompilerError::Uncertain)};}
                }
            };
            (status,read.join(),write.join())
        });
        let status=status?;let raw=raw.map_err(|_|BlackChpokCompilerError::Unavailable)?.map_err(blackchpok_unavailable)?;
        written.map_err(|_|BlackChpokCompilerError::Unavailable)?.map_err(blackchpok_unavailable)?;
        let artifact=work.join("candidate.rmeta");
        let compiled=status.success()&&fs::symlink_metadata(artifact).is_ok_and(|m|m.is_file()&&!m.file_type().is_symlink()&&m.nlink()==1&&m.len()>0);
        Ok((status,raw,compiled))
    }
}
impl BlackChpokCompilerBackend for BlackChpokLinuxCompiler{
    fn blackchpok_profile(&self)->&str{&self.profile}
    fn blackchpok_check_workspace(&self,workspace:&Path)->BlackChpokResult<()>{
        crate::blackchpok_verification_compiler::blackchpok_check_compiler_workspace(&self.workspace_scope,workspace)
    }
    fn blackchpok_check_metadata(&mut self,source:&str,stop:&AtomicBool)->BlackChpokResult<Vec<u8>>{
        let (status,raw,compiled)=self.blackchpok_run(source,stop)?;
        blackchpok_native_receipt(&self.profile,source,status.code(),&raw,compiled)
    }
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    // Pure BPF interpreter verifies branch offsets before kernel installation.
    fn blackchpok_evaluate(nr:u32,arch:u32,args:[u64;6])->u32{
        let f=blackchpok_filter();let mut words=[0u32;16];words[0]=nr;words[1]=arch;
        for (i,arg) in args.iter().enumerate(){words[4+2*i]=*arg as u32;words[5+2*i]=(*arg>>32) as u32;}
        let mut a=0;let mut pc=0;
        loop{let i=f[pc];pc+=1;match i.code{
            0x20=>a=words[i.k as usize/4],0x15=>pc+=(if a==i.k{i.jt}else{i.jf}) as usize,
            0x35=>pc+=(if a>=i.k{i.jt}else{i.jf}) as usize,0x06=>return i.k,_=>panic!("invalid filter")}}
    }
    #[test]
    fn blackchpok_filter_denies_network_processes_and_other_abis(){
        let arch=0xc000003e;let allow=0x7fff0000;
        for nr in [41,42,43,53,57,58,62,101,165,166,272,298,308,321,425,438,440,999]{
            assert_ne!(blackchpok_evaluate(nr,arch,[0;6]),allow,"{nr}");
        }
        assert_eq!(blackchpok_evaluate(0,arch,[0;6]),allow);
        assert_eq!(blackchpok_evaluate(0,0x40000003,[0;6]),0x80000000);
        assert_eq!(blackchpok_evaluate(0x40000000,arch,[0;6]),0x80000000);
        assert_eq!(blackchpok_evaluate(56,arch,[0x003d0f00,0,0,0,0,0]),allow);
        assert_ne!(blackchpok_evaluate(56,arch,[17,0,0,0,0,0]),allow);
        assert_eq!(blackchpok_evaluate(435,arch,[0;6]),0x00050026);
        assert_eq!(blackchpok_evaluate(72,arch,[3,1,0,0,0,0]),allow);
        assert_ne!(blackchpok_evaluate(72,arch,[3,8,0,0,0,0]),allow);
        assert_eq!(blackchpok_evaluate(157,arch,[15,0,0,0,0,0]),allow);
        assert_ne!(blackchpok_evaluate(157,arch,[4,0,0,0,0,0]),allow);
        assert_eq!(blackchpok_evaluate(302,arch,[0;6]),allow);
        assert_ne!(blackchpok_evaluate(302,arch,[1,0,0,0,0,0]),allow);
        assert_ne!(blackchpok_evaluate(302,arch,[0,0,1,0,0,0]),allow);
    }
    #[test]
    fn blackchpok_compiler_receipt_requires_real_exit_and_input_diagnostic(){
        let profile=format!("sha256:{}","a".repeat(64));
        let raw=br#"{"$message_type":"diagnostic","level":"error","code":{"code":"E0308"},"spans":[{"is_primary":true,"file_name":"<anon>","line_start":1,"column_start":12}],"message":"do not pass this raw message"}"#;
        let data=blackchpok_native_receipt(&profile,"fn f() {}",Some(1),raw,false).unwrap();
        let text=String::from_utf8(data).unwrap();assert!(text.contains("E0308")&&!text.contains("raw message"));
        assert!(blackchpok_native_receipt(&profile,"fn f() {}",Some(1),b"",false).is_err());
        assert!(blackchpok_native_receipt(&profile,"fn f() {}",Some(0),b"",false).is_err());
        assert!(blackchpok_native_receipt(&profile,"fn f() {}",None,raw,false).is_err());
    }
    #[test]
    fn blackchpok_native_compiler_ci_rehearsal(){
        // Only the pinned hosted CI fixture, never discover or admit a user toolchain.
        let Some(sysroot)=std::env::var_os("BLACKCHPOK_TEST_RUSTC_SYSROOT")else{
            eprintln!("BLACKCHPOK_NATIVE_COMPILER_NOT_REQUESTED");return;
        };
        assert!(blackchpok_abi()>=5,"Landlock ABI 5 required");
        let sysroot=PathBuf::from(sysroot).canonicalize().unwrap();
        let base=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_compiler_ci_{}_{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::DirBuilder::new().mode(0o700).create(&base).unwrap();
        struct BlackChpokCleanup(PathBuf);
        impl Drop for BlackChpokCleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let _cleanup=BlackChpokCleanup(base.clone());
        let profile_root=base.join("private");let workspace=base.join("workspace");
        for p in [&profile_root,&workspace]{fs::DirBuilder::new().mode(0o700).create(p).unwrap();}
        let secret=workspace.join("secret.rs");fs::write(&secret,b"pub const SECRET:u32=42;").unwrap();
        let pin=blackchpok_sha256(&mut File::open(sysroot.join("bin/rustc")).unwrap()).unwrap();
        let profile=format!("sha256:{}","a".repeat(64));
        // SAFETY: dedicated trusted hosted CI toolchain and temporary fixture,
        // no actual model source or private project data.
        let mut compiler=unsafe{BlackChpokLinuxCompiler::blackchpok_open(&profile_root,&workspace,&sysroot,pin,&profile)}.unwrap();
        // Real kernel regression, not just a bitmask assertion. Use the same
        // sandbox setup with a trusted pinned compiler --version probe.
        // All mutations are synthetic CI-only fixture files.
        {
            use std::{ffi::CString,os::unix::ffi::OsStrExt};
            let work=profile_root.join("refer_probe");
            fs::DirBuilder::new().mode(0o700).create(&work).unwrap();
            let stage=work.join("stage");
            fs::DirBuilder::new().mode(0o700).create(&stage).unwrap();
            let source=stage.join("fixture");let dest=work.join("fixture");
            let incoming=work.join("foreign");let outgoing=workspace.join("escaped");
            fs::write(&source,b"local fixture").unwrap();
            let names=[&source,&dest,&secret,&incoming,&outgoing].map(|p|CString::new(p.as_os_str().as_bytes()).unwrap());
            let rules=compiler.blackchpok_rules(&work).unwrap();
            assert_eq!(rules.iter().filter(|(_,access)|access&BLACKCHPOK_REFER!=0).count(),1);
            let filter=blackchpok_filter();let parent=std::process::id() as i32;
            let mut cmd=Command::new(&compiler.rustc);
            cmd.env_clear().env("LANG","C").env("TMPDIR",&work).current_dir(&work)
                .arg("--version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            // SAFETY: the child uses only prepared kernel arguments and the
            // exact same sandbox policy. No user code, allocations or shell.
            unsafe{cmd.pre_exec(move||{
                blackchpok_apply(&rules,&filter,parent)?;
                if syscall(82,names[0].as_ptr(),names[1].as_ptr())!=0{
                    return Err(io::Error::last_os_error());
                }
                // Neither import nor export may cross the scratch boundary.
                if syscall(82,names[2].as_ptr(),names[3].as_ptr())==0||
                    syscall(82,names[1].as_ptr(),names[4].as_ptr())==0{
                    return Err(io::Error::from_raw_os_error(1));
                }
                Ok(())
            });}
            assert!(cmd.status().expect("isolated REFER probe failed").success());
            assert!(!source.exists()&&!incoming.exists()&&!outgoing.exists());
            assert_eq!(fs::read(&dest).unwrap(),b"local fixture");
            assert_eq!(fs::read(&secret).unwrap(),b"pub const SECRET:u32=42;");
            fs::remove_dir_all(&work).unwrap();
        }
        assert!(compiler.blackchpok_check_workspace(&workspace).is_ok());
        assert_eq!(compiler.blackchpok_check_workspace(&profile_root),Err(BlackChpokCompilerError::Approval));
        let stop=AtomicBool::new(true);
        assert!(matches!(compiler.blackchpok_check_pin(Some(&stop)),Err(BlackChpokCompilerError::Cancelled)));
        assert!(matches!(compiler.blackchpok_run("pub fn f() {}",&stop),Err(BlackChpokCompilerError::Cancelled)));
        assert!(blackchpok_absent(&profile_root.join(BLACKCHPOK_FENCE)));
        stop.store(false,Ordering::Release);
        use crate::blackchpok_verification_compiler::{blackchpok_verify_candidate,BlackChpokCompilerState};
        // Preserve failure and expose bounded diagnostics only for the
        // public synthetic fixture. Never print real workspace source.
        let source="pub fn f()->u32{42}";
        let (status,raw,compiled)=compiler.blackchpok_run(source,&stop).expect("synthetic native spawn/cleanup failed");
        let proof=blackchpok_native_receipt(&profile,source,status.code(),&raw,compiled);
        assert!(proof.is_ok()&&compiled,"synthetic rustc exit={status:?}, metadata={compiled}, stderr={:?}",String::from_utf8_lossy(&raw[..raw.len().min(4096)]));
        let receipt=blackchpok_verify_candidate(&mut compiler,&profile,"pub fn f()->u32{false}",&stop).unwrap();
        assert_eq!(receipt.blackchpok_state(),BlackChpokCompilerState::Failed);
        assert!(receipt.blackchpok_codes().iter().any(|c|c=="E0308"));
        let denied=format!("#[path={:?}] mod secret; pub fn f()->u32{{secret::SECRET}}",secret.to_str().unwrap());
        let receipt=blackchpok_verify_candidate(&mut compiler,&profile,&denied,&stop).unwrap();
        assert_eq!(receipt.blackchpok_state(),BlackChpokCompilerState::Failed);
        assert!(blackchpok_absent(&profile_root.join(BLACKCHPOK_FENCE)));
        assert!(blackchpok_absent(&profile_root.join(BLACKCHPOK_WORK)));
        let queue_root=base.join("agent_queue");
        fs::DirBuilder::new().mode(0o700).create(&queue_root).unwrap();
        crate::blackchpok_native_model::blackchpok_tests::blackchpok_guardian_compiler_rehearsal(
            &mut compiler,&profile,&queue_root,&workspace);
        assert!(blackchpok_absent(&profile_root.join(BLACKCHPOK_FENCE)));
        assert!(blackchpok_absent(&profile_root.join(BLACKCHPOK_WORK)));
        println!("BLACKCHPOK_NATIVE_COMPILER_CI_METADATA_READ_DENIAL_AND_SCOPED_REFER_OK");
        println!("BLACKCHPOK_NATIVE_COMPILER_AGENT_DURABLE_EVIDENCE_OK");
        // Transfer the same independently admitted compiler into the
        // actual continuous worker. No new native admission or sandbox.
        crate::blackchpok_native_model::blackchpok_tests::blackchpok_guardian_worker_rehearsal(
            compiler,&profile,&queue_root,&workspace);
        assert!(blackchpok_absent(&profile_root.join(BLACKCHPOK_FENCE)));
        assert!(blackchpok_absent(&profile_root.join(BLACKCHPOK_WORK)));
    }
}
