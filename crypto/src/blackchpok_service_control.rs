//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-SERVICE-CONTROL; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: translate native system service stop and verified readiness into the existing retained role lifecycle.
//! INVARIANT: stop is monotone; readiness follows actual admission; no service installation or network activation.
//! BOUNDARY: explicit dedicated host process, native service-manager invocation only; no privilege elevation.
//! HANDOFF: docs/blackchpok_handoff.md
#![deny(unsafe_op_in_unsafe_fn)]

use std::{io,sync::atomic::{AtomicBool,Ordering}};
#[cfg(windows)]
#[path="../../src/blackchpok_service_identity.rs"]
mod blackchpok_service_identity;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokSystemRole {Chain,LightNode}

/// A control signal is not an authorization credential. Only the
/// separately admitted, verified role may announce readiness.
pub struct BlackChpokServiceControl<'a>{
    pub(crate) stop:&'a AtomicBool,
    pub(crate) ready:&'a mut dyn FnMut()->io::Result<()>,
}
impl<'a> BlackChpokServiceControl<'a>{
    pub fn blackchpok_from_host(stop:&'a AtomicBool,ready:&'a mut dyn FnMut()->io::Result<()>)->Self{
        Self{stop,ready}
    }
    pub fn blackchpok_stop_requested(&self)->bool{self.stop.load(Ordering::Acquire)}
    /// Share the monotone native stop flag with a bounded transport.
    /// It does not confer any role or peer authorization.
    pub fn blackchpok_stop_flag(&self)->&'a AtomicBool{self.stop}
    pub fn blackchpok_ready(&mut self)->io::Result<()>{(self.ready)()}
}
type BlackChpokServiceWork=Box<dyn for<'a> FnOnce(BlackChpokServiceControl<'a>)->io::Result<()>+Send+'static>;

/// Retain an already admitted, read-only role. No implicit recovery, work
/// selection or restart. The caller owns all authority leases until return.
/// Check once before readiness, periodically while idle, and on clean stop.
pub fn blackchpok_serve_retained_idle(mut control:BlackChpokServiceControl<'_>,
    poll:std::time::Duration,mut check:impl FnMut()->io::Result<()>)->io::Result<()>{
    use std::time::{Duration,Instant};
    if !(Duration::from_millis(250)..=Duration::from_secs(60)).contains(&poll){
        return Err(io::ErrorKind::InvalidInput.into());
    }
    check()?;
    if control.blackchpok_stop_requested(){return Ok(());}
    control.blackchpok_ready()?;
    while !control.blackchpok_stop_requested(){
        let deadline=Instant::now()+poll;
        while !control.blackchpok_stop_requested(){
            let Some(remaining)=deadline.checked_duration_since(Instant::now())else{break;};
            std::thread::park_timeout(remaining.min(Duration::from_millis(250)));
        }
        if !control.blackchpok_stop_requested(){check()?;}
    }
    check()
}

/// Called once, at the entrypoint of a dedicated explicitly provisioned
/// service host, before opening identities or archives and spawning work.
/// The supplied closure owns admission, exact pin retention and the
/// existing role lifecycle. This does not install/start a service, grant
/// permission, or bypass the independent operational transport gate.
/// The process must exit after return; this is not an IDE/library-wide
/// signal handler that may be installed and removed on arbitrary threads.
pub fn blackchpok_run_system_service(role:BlackChpokSystemRole,
    work:impl for<'a> FnOnce(BlackChpokServiceControl<'a>)->io::Result<()>+Send+'static)
    ->io::Result<()>{
    blackchpok_platform::blackchpok_run(role,Box::new(work))
}

#[cfg(any(all(target_os="linux",target_env="gnu",any(target_arch="x86_64",target_arch="aarch64")),
    all(target_os="macos",any(target_arch="x86_64",target_arch="aarch64"))))]
mod blackchpok_platform{
    use super::*;
    use std::sync::OnceLock;
    static BLACKCHPOK_ENTERED:OnceLock<()>=OnceLock::new();
    static BLACKCHPOK_STOP:AtomicBool=AtomicBool::new(false);
    const BLACKCHPOK_SIGTERM:i32=15;
    const BLACKCHPOK_SIGINT:i32=2;
    const BLACKCHPOK_SIG_ERR:usize=usize::MAX;
    // The supported GNU libc and Darwin 64-bit ABIs represent sig_t
    // with pointer-sized bits, including SIG_DFL=0 and SIG_ERR=-1.
    // Use the libc symbol, not an architecture-specific kernel syscall.
    extern "C"{
        fn signal(signum:i32,handler:usize)->usize;
    }
    extern "C" fn blackchpok_stop_signal(_:i32){
        // Lock-free atomic on all admitted 64-bit targets. No I/O,
        // allocation, locks, logging, unwinding or storage in a handler.
        BLACKCHPOK_STOP.store(true,Ordering::Release);
    }
    fn blackchpok_install(signum:i32)->io::Result<()>{
        let handler=blackchpok_stop_signal as *const () as usize;
        // SAFETY: fixed supported signal numbers, static C ABI function,
        // one-shot dedicated process; no foreign callback dereference.
        let previous=unsafe{signal(signum,handler)};
        if previous==BLACKCHPOK_SIG_ERR{return Err(io::Error::last_os_error());}
        if previous!=0{
            // Never take over an existing custom/ignored disposition.
            // SAFETY: restore the handler returned by libc. The
            // dedicated host must exit on rejection; signal() does not
            // preserve arbitrary previous sigaction flags or masks.
            let restored=unsafe{signal(signum,previous)};
            if restored==BLACKCHPOK_SIG_ERR{return Err(io::Error::last_os_error());}
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        Ok(())
    }
    pub(super) fn blackchpok_run(role:BlackChpokSystemRole,work:BlackChpokServiceWork)->io::Result<()>{
        BLACKCHPOK_ENTERED.set(()).map_err(|_|io::ErrorKind::AlreadyExists)?;
        blackchpok_install(BLACKCHPOK_SIGTERM)?;
        if let Err(error)=blackchpok_install(BLACKCHPOK_SIGINT){
            // SAFETY: restore the default SIGTERM disposition established
            // by successful admission; the caller must exit on failure.
            let _=unsafe{signal(BLACKCHPOK_SIGTERM,0)};
            return Err(error);
        }
        let mut announced=false;
        let result=work(BlackChpokServiceControl::blackchpok_from_host(&BLACKCHPOK_STOP,&mut ||{
            if announced{return Err(io::ErrorKind::AlreadyExists.into());}
            if BLACKCHPOK_STOP.load(Ordering::Acquire){return Err(io::ErrorKind::Interrupted.into());}
            // Foreground process readiness only. The owned stdout pipe
            // can acknowledge actual admission to a trusted supervisor.
            // This is not authentication, network readiness or sd_notify.
            use std::io::Write;
            let name=match role{BlackChpokSystemRole::Chain=>"chain",BlackChpokSystemRole::LightNode=>"light-node"};
            let mut output=io::stdout().lock();
            writeln!(output,"BLACKCHPOK_SERVICE_READY_V1 {name} retained-only")?;
            output.flush()?;
            announced=true;
            Ok(())
        }));
        result?;
        if !announced&&!BLACKCHPOK_STOP.load(Ordering::Acquire){
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(())
    }
}

#[cfg(windows)]
mod blackchpok_platform{
    use super::*;
    use std::{ffi::c_void,ptr,sync::{Mutex,OnceLock,atomic::AtomicPtr},panic::{catch_unwind,AssertUnwindSafe}};
    const BLACKCHPOK_STOPPED:u32=1;
    const BLACKCHPOK_START_PENDING:u32=2;
    const BLACKCHPOK_STOP_PENDING:u32=3;
    const BLACKCHPOK_RUNNING:u32=4;
    const BLACKCHPOK_SERVICE_OWN_PROCESS:u32=0x10;
    const BLACKCHPOK_ACCEPT_STOP:u32=1;
    const BLACKCHPOK_ACCEPT_SHUTDOWN:u32=4;
    const BLACKCHPOK_CONTROL_STOP:u32=1;
    const BLACKCHPOK_CONTROL_INTERROGATE:u32=4;
    const BLACKCHPOK_CONTROL_SHUTDOWN:u32=5;
    const BLACKCHPOK_SERVICE_ERROR:u32=1066;
    const BLACKCHPOK_WAIT_HINT:u32=120_000;
    #[repr(C)]
    struct BlackChpokScmTable{
        name:*mut u16,
        main:Option<extern "system" fn(u32,*mut *mut u16)>,
    }
    #[repr(C)]
    struct BlackChpokScmStatus{
        service_type:u32,state:u32,accepted:u32,win32_exit:u32,
        service_exit:u32,checkpoint:u32,wait_hint:u32,
    }
    #[link(name="advapi32")]
    extern "system"{
        fn StartServiceCtrlDispatcherW(table:*const BlackChpokScmTable)->i32;
        fn RegisterServiceCtrlHandlerExW(name:*const u16,
            handler:extern "system" fn(u32,u32,*mut c_void,*mut c_void)->u32,
            context:*mut c_void)->*mut c_void;
        fn SetServiceStatus(handle:*mut c_void,status:*const BlackChpokScmStatus)->i32;
    }
    struct BlackChpokScm{
        name:Vec<u16>,job:Mutex<Option<BlackChpokServiceWork>>,
        result:Mutex<Option<io::Result<()>>>,handle:AtomicPtr<c_void>,
        stop:AtomicBool,status_failed:AtomicBool,state:Mutex<u32>,
    }
    static BLACKCHPOK_SCM:OnceLock<BlackChpokScm>=OnceLock::new();

    impl BlackChpokScm{
        // Call only with the state mutex held, so a STOP cannot be
        // overwritten by a later RUNNING report.
        fn blackchpok_report(&self,state:&mut u32,next:u32,failed:bool)->io::Result<()>{
            let valid=matches!((*state,next),(0,BLACKCHPOK_START_PENDING)
                |(BLACKCHPOK_START_PENDING,BLACKCHPOK_RUNNING|BLACKCHPOK_STOPPED)
                |(BLACKCHPOK_RUNNING,BLACKCHPOK_STOP_PENDING|BLACKCHPOK_STOPPED)
                |(BLACKCHPOK_STOP_PENDING,BLACKCHPOK_STOPPED));
            if !valid{return Err(io::ErrorKind::InvalidData.into());}
            let pending=matches!(next,BLACKCHPOK_START_PENDING|BLACKCHPOK_STOP_PENDING);
            let status=BlackChpokScmStatus{service_type:BLACKCHPOK_SERVICE_OWN_PROCESS,state:next,
                accepted:if next==BLACKCHPOK_RUNNING{BLACKCHPOK_ACCEPT_STOP|BLACKCHPOK_ACCEPT_SHUTDOWN}else{0},
                win32_exit:if failed{BLACKCHPOK_SERVICE_ERROR}else{0},
                service_exit:if failed{1}else{0},checkpoint:if pending{1}else{0},
                wait_hint:if pending{BLACKCHPOK_WAIT_HINT}else{0}};
            let handle=self.handle.load(Ordering::Acquire);
            if handle.is_null(){return Err(io::ErrorKind::NotConnected.into());}
            // Never report STOPPED more than once even if SCM rejects it.
            if next==BLACKCHPOK_STOPPED{*state=next;}
            // SAFETY: registered SCM handle, repr(C) native status with
            // exactly seven DWORDs; the pointer is valid for this call.
            if unsafe{SetServiceStatus(handle,&status)}==0{
                self.status_failed.store(true,Ordering::Release);
                self.stop.store(true,Ordering::Release);
                return Err(io::Error::last_os_error());
            }
            *state=next;
            Ok(())
        }
        fn blackchpok_ready(&self)->io::Result<()>{
            let mut state=self.state.lock().map_err(|_|io::ErrorKind::Other)?;
            if self.stop.load(Ordering::Acquire){return Err(io::ErrorKind::Interrupted.into());}
            self.blackchpok_report(&mut state,BLACKCHPOK_RUNNING,false)
        }
        fn blackchpok_work(&self,argc:u32)->io::Result<()>{
            let mut state=self.state.lock().map_err(|_|io::ErrorKind::Other)?;
            self.blackchpok_report(&mut state,BLACKCHPOK_START_PENDING,false)?;
            drop(state);
            // SCM additional start arguments cannot replace the trusted
            // entrypoint configuration. Only the service name is allowed.
            if argc!=1{return Err(io::ErrorKind::InvalidInput.into());}
            let job=self.job.lock().map_err(|_|io::ErrorKind::Other)?
                .take().ok_or(io::ErrorKind::AlreadyExists)?;
            job(BlackChpokServiceControl::blackchpok_from_host(&self.stop,&mut ||self.blackchpok_ready()))?;
            if self.status_failed.load(Ordering::Acquire){return Err(io::ErrorKind::Other.into());}
            if *self.state.lock().map_err(|_|io::ErrorKind::Other)?==BLACKCHPOK_START_PENDING{
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok(())
        }
    }
    extern "system" fn blackchpok_handler(control:u32,_:u32,_:*mut c_void,_:*mut c_void)->u32{
        catch_unwind(AssertUnwindSafe(||{
            let Some(scm)=BLACKCHPOK_SCM.get()else{return 1062;};
            match control{
                BLACKCHPOK_CONTROL_INTERROGATE=>0,
                BLACKCHPOK_CONTROL_STOP|BLACKCHPOK_CONTROL_SHUTDOWN=>{
                    // No join, disk, IPC or network work on SCM dispatcher.
                    scm.stop.store(true,Ordering::Release);
                    let Ok(mut state)=scm.state.lock()else{return 1064;};
                    if *state==BLACKCHPOK_RUNNING&&scm.blackchpok_report(&mut state,BLACKCHPOK_STOP_PENDING,false).is_err(){
                        return 1064;
                    }
                    0
                }
                _=>120,
            }
        })).unwrap_or(1064)
    }
    extern "system" fn blackchpok_service_main(argc:u32,_:*mut *mut u16){
        let Some(scm)=BLACKCHPOK_SCM.get()else{return;};
        let result=catch_unwind(AssertUnwindSafe(||->io::Result<()>{
            // SAFETY: static callback and NUL-terminated name retained in
            // OnceLock until process exit; no caller-selected context.
            let handle=unsafe{RegisterServiceCtrlHandlerExW(scm.name.as_ptr(),blackchpok_handler,ptr::null_mut())};
            if handle.is_null(){return Err(io::Error::last_os_error());}
            scm.handle.store(handle,Ordering::Release);
            scm.blackchpok_work(argc)
        })).unwrap_or_else(|_|Err(io::ErrorKind::Other.into()));
        let mut result=result;
        // Hold the result slot across STOPPED publication. The dispatcher
        // may return as soon as SCM observes STOPPED, before ServiceMain
        // has returned; the caller must not see a transient empty slot.
        let Ok(mut slot)=scm.result.lock()else{return;};
        if !scm.handle.load(Ordering::Acquire).is_null(){
            let final_report=(||->io::Result<()>{
                let mut state=scm.state.lock().map_err(|_|io::ErrorKind::Other)?;
                // START_PENDING may have failed before publication.
                if *state==0{*state=BLACKCHPOK_START_PENDING;}
                scm.blackchpok_report(&mut state,BLACKCHPOK_STOPPED,result.is_err())
            })();
            if let Err(error)=final_report{result=Err(error);}
        }
        *slot=Some(result);
    }
    pub(super) fn blackchpok_run(role:BlackChpokSystemRole,work:BlackChpokServiceWork)->io::Result<()>{
        use super::blackchpok_service_identity::{BLACKCHPOK_CHAIN_SERVICE_NAME,BLACKCHPOK_LIGHT_NODE_SERVICE_NAME};
        let name=match role{BlackChpokSystemRole::Chain=>BLACKCHPOK_CHAIN_SERVICE_NAME,
            BlackChpokSystemRole::LightNode=>BLACKCHPOK_LIGHT_NODE_SERVICE_NAME};
        let name:Vec<u16>=name.encode_utf16().chain(std::iter::once(0)).collect();
        BLACKCHPOK_SCM.set(BlackChpokScm{name,job:Mutex::new(Some(work)),result:Mutex::new(None),
            handle:AtomicPtr::new(ptr::null_mut()),stop:AtomicBool::new(false),status_failed:AtomicBool::new(false),
            state:Mutex::new(0)}).map_err(|_|io::ErrorKind::AlreadyExists)?;
        let scm=BLACKCHPOK_SCM.get().ok_or(io::ErrorKind::Other)?;
        // Windows own-process service table is terminated by a null
        // entry; mutable name storage remains valid until dispatch exits.
        let mut name=scm.name.clone();
        let table=[BlackChpokScmTable{name:name.as_mut_ptr(),main:Some(blackchpok_service_main)},
            BlackChpokScmTable{name:ptr::null_mut(),main:None}];
        // SAFETY: exact native table layout and static callbacks; SCM
        // owns the dispatch lifetime. No installation/elevation call.
        if unsafe{StartServiceCtrlDispatcherW(table.as_ptr())}==0{
            return Err(io::Error::last_os_error()); // no console fallback
        }
        let result=scm.result.lock().map_err(|_|io::ErrorKind::Other)?
            .take().ok_or(io::ErrorKind::InvalidData)?;
        result
    }
}

#[cfg(not(any(windows,all(target_os="linux",target_env="gnu",any(target_arch="x86_64",target_arch="aarch64")),
    all(target_os="macos",any(target_arch="x86_64",target_arch="aarch64")))))]
mod blackchpok_platform{
    use super::*;
    pub(super) fn blackchpok_run(_:BlackChpokSystemRole,_:BlackChpokServiceWork)->io::Result<()>{
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    const BLACKCHPOK_TEST_MODE:&str="BLACKCHPOK_SERVICE_CONTROL_TEST_CHILD";
    #[test]
    fn blackchpok_native_control_child(){
        if std::env::var_os(BLACKCHPOK_TEST_MODE).as_deref()!=Some(std::ffi::OsStr::new("1")){return;}
        #[cfg(any(all(target_os="linux",target_env="gnu",any(target_arch="x86_64",target_arch="aarch64")),target_os="macos"))]
        {
            extern "C"{fn raise(signum:i32)->i32;}
            blackchpok_run_system_service(BlackChpokSystemRole::LightNode,|mut control|{
                assert!(!control.blackchpok_stop_requested());
                control.blackchpok_ready()?;
                assert!(control.blackchpok_ready().is_err());
                // SAFETY: send SIGTERM only to this disposable test
                // process after its handler was installed.
                assert_eq!(unsafe{raise(15)},0);
                assert!(control.blackchpok_stop_requested());
                Ok(())
            }).unwrap();
            assert!(blackchpok_run_system_service(BlackChpokSystemRole::LightNode,
                |_|panic!("second service entry")).is_err());
        }
        #[cfg(windows)]
        {
            let error=blackchpok_run_system_service(BlackChpokSystemRole::LightNode,
                |_|panic!("SCM admission bypass")).unwrap_err();
            // ERROR_FAILED_SERVICE_CONTROLLER_CONNECT: this test child
            // is not an installed SCM service. No console fallback.
            assert_eq!(error.raw_os_error(),Some(1063));
        }
        println!("BLACKCHPOK_NATIVE_CONTROL_CHILD_OK");
    }
    #[test]
    fn blackchpok_retained_idle_checks_before_ready_and_stop(){
        use std::{cell::Cell,time::Duration};
        let stop=AtomicBool::new(false);
        let checked=Cell::new(0);
        let mut ready=0;
        blackchpok_serve_retained_idle(BlackChpokServiceControl::blackchpok_from_host(&stop,&mut ||{
            assert_eq!(checked.get(),1);ready+=1;stop.store(true,Ordering::Release);Ok(())
        }),Duration::from_millis(250),||{checked.set(checked.get()+1);Ok(())}).unwrap();
        assert_eq!((ready,checked.get()),(1,2));
        stop.store(false,Ordering::Release);
        assert!(blackchpok_serve_retained_idle(BlackChpokServiceControl::blackchpok_from_host(&stop,
            &mut ||panic!("invalid retained state cannot announce readiness")),Duration::from_secs(1),
            ||Err(io::ErrorKind::InvalidData.into())).is_err());
    }
    #[test]
    fn blackchpok_native_control_process_boundary(){
        let output=std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact","blackchpok_service_control::blackchpok_tests::blackchpok_native_control_child","--nocapture"])
            .env(BLACKCHPOK_TEST_MODE,"1").output().unwrap();
        assert!(output.status.success(),"{:?}",output);
        let stdout=String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("BLACKCHPOK_NATIVE_CONTROL_CHILD_OK"));
        #[cfg(any(target_os="linux",target_os="macos"))]
        assert_eq!(stdout.matches("BLACKCHPOK_SERVICE_READY_V1 light-node retained-only").count(),1);
        #[cfg(windows)]
        assert!(!stdout.contains("BLACKCHPOK_SERVICE_READY_V1"));
    }
}
