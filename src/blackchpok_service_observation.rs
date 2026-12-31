//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-SERVICE-OBSERVATION; STATE=IMPLEMENTED_UNVERIFIED
//! Local read-only service-manager snapshot, not role or execution admission.
//! Explicit lifecycle control and demand-start registration of exact offline roles; no elevation, process termination or ledger access.
#![deny(unsafe_code)]
use crate::blackchpok_language::BlackChpokLanguage;
use eframe::egui;
use std::{ffi::OsString,sync::atomic::AtomicBool};
use crate::blackchpok_readonly_client::BlackChpokQueryError;
#[cfg(windows)]
use std::path::Path;
#[cfg(windows)]
use crate::blackchpok_readonly_client::{BlackChpokPinnedReviewExecutable,blackchpok_review_pin,blackchpok_service_check_expected,blackchpok_service_check_held};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum BlackChpokServiceObservation{
    Missing,Stopped,Failed,Starting,Stopping,Running,Paused,Pausing,Continuing,
    Denied,Unavailable,Unsupported,Unexpected,
}
impl BlackChpokServiceObservation{
    pub(crate) fn blackchpok_wire(self)->&'static str{
        match self{
            Self::Missing=>"missing",Self::Stopped=>"stopped",Self::Failed=>"failed",
            Self::Starting=>"starting",Self::Stopping=>"stopping",Self::Running=>"running",
            Self::Paused=>"paused",Self::Pausing=>"pausing",Self::Continuing=>"continuing",
            Self::Denied=>"denied",Self::Unavailable=>"unavailable",Self::Unsupported=>"unsupported",
            Self::Unexpected=>"unexpected",
        }
    }
    fn blackchpok_language_key(self)->&'static str{
        match self{
            Self::Missing=>"blackchpok_service_missing",Self::Stopped=>"blackchpok_service_stopped",
            Self::Failed=>"blackchpok_service_failed",Self::Starting=>"blackchpok_service_starting",
            Self::Stopping=>"blackchpok_service_stopping",Self::Running=>"blackchpok_service_running",
            Self::Paused=>"blackchpok_service_paused",Self::Pausing=>"blackchpok_service_pausing",
            Self::Continuing=>"blackchpok_service_continuing",Self::Denied=>"blackchpok_service_denied",
            Self::Unavailable=>"blackchpok_service_unavailable",Self::Unsupported=>"blackchpok_service_unsupported",
            Self::Unexpected=>"blackchpok_service_unexpected",
        }
    }
}
#[cfg(any(windows,test))]
fn blackchpok_decode_scm(service_type:u32,state:u32,exit:u32)->BlackChpokServiceObservation{
    use BlackChpokServiceObservation as S;
    if service_type!=0x10{return S::Unexpected;} // SERVICE_WIN32_OWN_PROCESS only.
    match state{
        1 if exit!=0=>S::Failed,1=>S::Stopped,2=>S::Starting,3=>S::Stopping,4=>S::Running,
        5=>S::Continuing,6=>S::Pausing,7=>S::Paused,_=>S::Unexpected,
    }
}
#[cfg(any(windows,test))]
fn blackchpok_scm_error(code:Option<i32>,opening_service:bool)->BlackChpokServiceObservation{
    use BlackChpokServiceObservation as S;
    match code{
        Some(1060) if opening_service=>S::Missing, // ERROR_SERVICE_DOES_NOT_EXIST
        Some(5)=>S::Denied,
        _=>S::Unavailable,
    }
}

// Strict canonical registration format: no expansion, shell syntax,
// ambiguous quoting or extra arguments. The provisioner must use this
// exact encoding. This is not an installer or a general command parser.
#[cfg(any(windows,test))]
fn blackchpok_registered_command(args:&[std::ffi::OsString])->Option<Vec<u16>>{
    if !matches!(args.len(),14|16){return None;}
    // Local drive paths only; no UNC, device namespace or alternate
    // data stream in the executable or retained storage arguments.
    let paths:&[usize]=if args.len()==14{&[1,3,5,6]}else{&[1,3,5,6,9,12,14]};
    for &i in paths{
        let path=args[i].to_str()?;
        let b=path.as_bytes();
        if b.len()<3||!b[0].is_ascii_alphabetic()||b[1]!=b':'||b[2]!=b'\\'
            ||path[2..].contains(':')||path.contains('/')
            ||path[3..].split('\\').any(|s|s=="."||s==".."){return None;}
    }
    let mut command=String::new();
    for arg in std::iter::once(args[1].as_os_str()).chain(std::iter::once(std::ffi::OsStr::new("service"))).chain(args[2..].iter().map(|a|a.as_os_str())){
        let s=arg.to_str()?;
        if s.is_empty()||s.chars().any(|c|c.is_control()||matches!(c,'"'|'%')){return None;}
        if !command.is_empty(){command.push(' ');}
        command.push('"');
        command.push_str(s);
        // Windows CRT escaping: double trailing backslashes before a quote.
        command.extend(std::iter::repeat_n('\\',s.bytes().rev().take_while(|&b|b==b'\\').count()));
        command.push('"');
        if command.len()>8192{return None;}
    }
    let wide=command.encode_utf16().collect::<Vec<_>>();
    (wide.len()<4096).then_some(wide)
}

#[cfg(any(windows,test))]
fn blackchpok_control_allowed(start:bool,kind:u32,state:u32,accepted:u32,pid:u32)->bool{
    kind==0x10&&if start{state==1&&pid==0}else{state==4&&accepted&1!=0&&pid!=0}
}

#[cfg(any(windows,test))]
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum BlackChpokServiceTransition{Reached,Request,Wait}
#[cfg(any(windows,test))]
fn blackchpok_service_transition(start:bool,state:BlackChpokServiceObservation)
    ->Result<BlackChpokServiceTransition,BlackChpokQueryError>{
    use BlackChpokServiceObservation as S;
    use BlackChpokServiceTransition as T;
    match (start,state){
        (true,S::Running)|(false,S::Stopped)=>Ok(T::Reached),
        (true,S::Stopped)|(false,S::Running)=>Ok(T::Request),
        (true,S::Starting)|(false,S::Stopping)=>Ok(T::Wait),
        _=>Err(BlackChpokQueryError::Scope),
    }
}
#[cfg(windows)]
#[allow(unsafe_code)] // Narrow documented local Win32 service APIs.
mod blackchpok_scm{
    use super::*;
    use std::{ffi::c_void,io,ptr};
    use crate::blackchpok_service_identity::{BLACKCHPOK_CHAIN_SERVICE_NAME,BLACKCHPOK_LIGHT_NODE_SERVICE_NAME};
    #[repr(C)]
    #[derive(Default)]
    struct BlackChpokScmStatus{
        service_type:u32,state:u32,accepted:u32,win32_exit:u32,service_exit:u32,
        checkpoint:u32,wait_hint:u32,process_id:u32,flags:u32,
    }
    const _:()={
        assert!(std::mem::size_of::<BlackChpokScmStatus>()==36);
        assert!(std::mem::offset_of!(BlackChpokScmStatus,process_id)==28);
    };
    #[repr(C)]
    #[derive(Default)]
    struct BlackChpokScmControlStatus{
        service_type:u32,state:u32,accepted:u32,win32_exit:u32,service_exit:u32,checkpoint:u32,wait_hint:u32,
    }
    const _:()=assert!(std::mem::size_of::<BlackChpokScmControlStatus>()==28);
    #[repr(C)]
    struct BlackChpokScmConfig{
        service_type:u32,start_type:u32,error_control:u32,binary:*const u16,
        group:*const u16,tag:u32,dependencies:*const u16,account:*const u16,display:*const u16,
    }
    #[repr(align(8))]
    struct BlackChpokScmConfigBuffer([u8;8192]);
    #[link(name="advapi32")]
    extern "system"{
        fn OpenSCManagerW(machine:*const u16,database:*const u16,access:u32)->*mut c_void;
        fn OpenServiceW(manager:*mut c_void,name:*const u16,access:u32)->*mut c_void;
        fn QueryServiceStatusEx(service:*mut c_void,level:i32,buffer:*mut u8,size:u32,needed:*mut u32)->i32;
        fn CloseServiceHandle(handle:*mut c_void)->i32;
        fn QueryServiceConfigW(service:*mut c_void,buffer:*mut BlackChpokScmConfig,size:u32,needed:*mut u32)->i32;
        fn StartServiceW(service:*mut c_void,count:u32,args:*const *const u16)->i32;
        fn ControlService(service:*mut c_void,control:u32,status:*mut BlackChpokScmControlStatus)->i32;
        fn ChangeServiceConfigW(service:*mut c_void,service_type:u32,start_type:u32,error_control:u32,
            binary:*const u16,group:*const u16,tag:*mut u32,dependencies:*const u16,
            account:*const u16,password:*const u16,display:*const u16)->i32;
        fn CreateServiceW(manager:*mut c_void,name:*const u16,display:*const u16,access:u32,
            service_type:u32,start_type:u32,error_control:u32,binary:*const u16,group:*const u16,
            tag:*mut u32,dependencies:*const u16,account:*const u16,password:*const u16)->*mut c_void;
    }
    struct BlackChpokScmHandle(*mut c_void);
    impl Drop for BlackChpokScmHandle{
        fn drop(&mut self){
            // SAFETY: every non-null owned SCM handle is closed once.
            unsafe{CloseServiceHandle(self.0);}
        }
    }
    fn blackchpok_manager()->Result<BlackChpokScmHandle,BlackChpokServiceObservation>{
        // SAFETY: null machine/database means local active service
        // database; only SC_MANAGER_CONNECT (1) is requested.
        let handle=unsafe{OpenSCManagerW(ptr::null(),ptr::null(),1)};
        if handle.is_null(){return Err(blackchpok_scm_error(io::Error::last_os_error().raw_os_error(),false));}
        Ok(BlackChpokScmHandle(handle))
    }
    fn blackchpok_read(manager:&BlackChpokScmHandle,name:&str)->BlackChpokServiceObservation{
        let name:Vec<u16>=name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: borrowed manager handle and NUL-terminated static
        // service identity; SERVICE_QUERY_STATUS (4), no control rights.
        let handle=unsafe{OpenServiceW(manager.0,name.as_ptr(),4)};
        if handle.is_null(){return blackchpok_scm_error(io::Error::last_os_error().raw_os_error(),true);}
        let service=BlackChpokScmHandle(handle);
        let mut status=BlackChpokScmStatus::default();let mut needed=0u32;
        // SAFETY: SC_STATUS_PROCESS_INFO (0), exact writable 36-byte
        // SERVICE_STATUS_PROCESS and a valid DWORD output.
        if unsafe{QueryServiceStatusEx(service.0,0,(&mut status as *mut BlackChpokScmStatus).cast(),
            std::mem::size_of::<BlackChpokScmStatus>() as u32,&mut needed)}==0{
            return blackchpok_scm_error(io::Error::last_os_error().raw_os_error(),false);
        }
        blackchpok_decode_scm(status.service_type,status.state,status.win32_exit)
    }
    // Copy strings from the documented bounded QueryServiceConfigW
    // result, validating all returned pointers against the owned buffer.
    fn blackchpok_config_text(buffer:&BlackChpokScmConfigBuffer,p:*const u16)->Option<Vec<u16>>{
        if p.is_null(){return Some(Vec::new());}
        let start=(p as usize).checked_sub(buffer.0.as_ptr() as usize)?;
        if start<std::mem::size_of::<BlackChpokScmConfig>()||start%2!=0||start>=buffer.0.len(){return None;}
        let mut result=Vec::new();
        for pair in buffer.0[start..].chunks_exact(2){
            let value=u16::from_le_bytes([pair[0],pair[1]]);
            if value==0{return Some(result);}
            result.push(value);
        }
        None
    }
    fn blackchpok_exact_start_type(service:&BlackChpokScmHandle,expected:&[u16])->Option<u32>{
        let mut buffer=BlackChpokScmConfigBuffer([0;8192]);let mut needed=0;
        // SAFETY: documented max 8 KiB aligned buffer, initialized bytes,
        // handle with QUERY_CONFIG, and valid DWORD output.
        if unsafe{QueryServiceConfigW(service.0,buffer.0.as_mut_ptr().cast(),8192,&mut needed)}==0{return None;}
        // SAFETY: successful API returned the repr(C) structure in
        // aligned owned storage. Raw pointers are validated before use.
        let config=unsafe{std::ptr::read(buffer.0.as_ptr().cast::<BlackChpokScmConfig>())};
        if config.service_type!=0x10||!matches!(config.start_type,2|3)||config.tag!=0||config.error_control!=1{return None;}
        if blackchpok_config_text(&buffer,config.binary).as_deref()!=Some(expected)
            ||blackchpok_config_text(&buffer,config.group).as_deref()!=Some(&[])
            ||blackchpok_config_text(&buffer,config.dependencies).as_deref()!=Some(&[]){return None;}
        blackchpok_config_text(&buffer,config.account).and_then(|wide|String::from_utf16(&wide).ok())
            .filter(|name|name.eq_ignore_ascii_case(r"NT AUTHORITY\LocalService"))
            .map(|_|config.start_type)
    }
    fn blackchpok_exact_registration(service:&BlackChpokScmHandle,expected:&[u16])->bool{
        blackchpok_exact_start_type(service,expected).is_some()
    }
    // Inspect the exact registration, not merely a matching name.
    // Query-only handle; callers retain the independently pinned executable.
    pub(super) fn blackchpok_inspect_exact(chain:bool,expected:&[u16])
        ->Result<BlackChpokServiceObservation,BlackChpokQueryError>{
        use BlackChpokQueryError as E;
        let manager=blackchpok_manager().map_err(|_|E::Launch)?;
        let name=if chain{BLACKCHPOK_CHAIN_SERVICE_NAME}else{BLACKCHPOK_LIGHT_NODE_SERVICE_NAME};
        let name:Vec<u16>=name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: fixed local identity and QUERY_CONFIG | QUERY_STATUS.
        let raw=unsafe{OpenServiceW(manager.0,name.as_ptr(),5)};
        if raw.is_null(){return Err(E::Launch);}
        let service=BlackChpokScmHandle(raw);
        if !blackchpok_exact_registration(&service,expected){return Err(E::Scope);}
        let mut status=BlackChpokScmStatus::default();let mut needed=0;
        // SAFETY: owned handle and exact writable status buffer.
        if unsafe{QueryServiceStatusEx(service.0,0,(&mut status as *mut BlackChpokScmStatus).cast(),36,&mut needed)}==0{
            return Err(E::Launch);
        }
        if !blackchpok_exact_registration(&service,expected){return Err(E::Scope);}
        if (status.state==4&&status.process_id==0)||(status.state==1&&status.process_id!=0){
            return Err(E::Scope);
        }
        Ok(blackchpok_decode_scm(status.service_type,status.state,status.win32_exit))
    }
    // Only the fixed service name, exact demand-start registration,
    // no additional service args or elevation. A trusted OS administrator
    // must protect registration and installation ACLs from concurrent edits.
    // An accepted StartServiceW request is not a RUNNING/readiness receipt.
    pub(super) fn blackchpok_control_exact(chain:bool,expected:&[u16],start:bool,fence:impl FnOnce()->Result<(),crate::blackchpok_readonly_client::BlackChpokQueryError>)
        ->Result<(),crate::blackchpok_readonly_client::BlackChpokQueryError>{
        use crate::blackchpok_readonly_client::BlackChpokQueryError as E;
        let manager=blackchpok_manager().map_err(|_|E::Launch)?;
        let name=if chain{BLACKCHPOK_CHAIN_SERVICE_NAME}else{BLACKCHPOK_LIGHT_NODE_SERVICE_NAME};
        let name:Vec<u16>=name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: fixed local service, QUERY_CONFIG | QUERY_STATUS,
        // and exactly one control right (START or STOP).
        let access=0x5|if start{0x10}else{0x20};
        let raw=unsafe{OpenServiceW(manager.0,name.as_ptr(),access)};
        if raw.is_null(){return Err(E::Launch);}
        let service=BlackChpokScmHandle(raw);
        let mut status=BlackChpokScmStatus::default();let mut needed=0;
        // SAFETY: same exact status buffer as the read-only path.
        if unsafe{QueryServiceStatusEx(service.0,0,(&mut status as *mut BlackChpokScmStatus).cast(),36,&mut needed)}==0{return Err(E::Launch);}
        if !blackchpok_control_allowed(start,status.service_type,status.state,status.accepted,status.process_id)
            ||!blackchpok_exact_registration(&service,expected){return Err(E::Scope);}
        let before_pid=status.process_id;
        fence()?;
        // Recheck after the retained-file fence. No retry, no PID kill,
        // no claim that SCM configuration can be locked against admins.
        if !blackchpok_exact_registration(&service,expected){return Err(E::Scope);}
        // A competing launch may have occurred during the file check.
        if unsafe{QueryServiceStatusEx(service.0,0,(&mut status as *mut BlackChpokScmStatus).cast(),36,&mut needed)}==0{return Err(E::Launch);}
        if !blackchpok_control_allowed(start,status.service_type,status.state,status.accepted,status.process_id)
            ||(!start&&before_pid!=status.process_id){return Err(E::Scope);}
        // Once entered, cancellation cannot undo the OS request.
        if start{
            // SAFETY: exact handle with START; no extra arguments.
            if unsafe{StartServiceW(service.0,0,ptr::null())}==0{return Err(E::Launch);}
        }else{
            // SAFETY: exact handle with STOP; SERVICE_CONTROL_STOP (1)
            // and writable seven-DWORD SERVICE_STATUS. No process kill.
            let mut stopped=BlackChpokScmControlStatus::default();
            if unsafe{ControlService(service.0,1,&mut stopped)}==0{return Err(E::Launch);}
        }
        Ok(())
    }
    // Create only a new, fixed-name demand-start service. Never modify
    // an existing registration, grant storage rights or elevate the caller.
    // Provisioning requires an administrator-protected installation and
    // independent review of the LocalService access boundary.
    pub(super) fn blackchpok_register_exact(chain:bool,expected:&[u16],fence:impl FnOnce()->Result<(),crate::blackchpok_readonly_client::BlackChpokQueryError>)
        ->Result<(),crate::blackchpok_readonly_client::BlackChpokQueryError>{
        use crate::blackchpok_readonly_client::BlackChpokQueryError as E;
        // SAFETY: local SCM, CONNECT | CREATE_SERVICE. The OS enforces
        // the caller's existing privileges. No token manipulation.
        let raw=unsafe{OpenSCManagerW(ptr::null(),ptr::null(),3)};
        if raw.is_null(){return Err(E::Launch);}
        let manager=BlackChpokScmHandle(raw);
        let name=if chain{BLACKCHPOK_CHAIN_SERVICE_NAME}else{BLACKCHPOK_LIGHT_NODE_SERVICE_NAME};
        if blackchpok_read(&manager,name)!=BlackChpokServiceObservation::Missing{return Err(E::Scope);}
        let name:Vec<u16>=name.encode_utf16().chain(Some(0)).collect();
        let display:Vec<u16>=(if chain{"BlackChpok Chain"}else{"BlackChpok Light Node"}).encode_utf16().chain(Some(0)).collect();
        let account:Vec<u16>=r"NT AUTHORITY\LocalService".encode_utf16().chain(Some(0)).collect();
        let binary:Vec<u16>=expected.iter().copied().chain(Some(0)).collect();
        fence()?;
        // SAFETY: fixed NUL-terminated strings retained throughout the
        // call, QUERY_CONFIG | QUERY_STATUS, OWN_PROCESS, DEMAND_START,
        // ERROR_NORMAL, no dependencies or password. CreateServiceW
        // refuses duplicate service names atomically. No replacement.
        let raw=unsafe{CreateServiceW(manager.0,name.as_ptr(),display.as_ptr(),0x5,
            0x10,3,1,binary.as_ptr(),ptr::null(),ptr::null_mut(),ptr::null(),account.as_ptr(),ptr::null())};
        if raw.is_null(){return Err(E::Launch);}
        let service=BlackChpokScmHandle(raw);
        // If verification fails, the registration may nevertheless exist.
        // Never delete or retry an uncertain registration automatically.
        if blackchpok_exact_start_type(&service,expected)!=Some(3){return Err(E::Scope);}
        let mut status=BlackChpokScmStatus::default();let mut needed=0;
        // SAFETY: exact status buffer, owned QUERY_STATUS handle.
        if unsafe{QueryServiceStatusEx(service.0,0,(&mut status as *mut BlackChpokScmStatus).cast(),36,&mut needed)}==0{return Err(E::Launch);}
        if !blackchpok_control_allowed(true,status.service_type,status.state,status.accepted,status.process_id){return Err(E::Scope);}
        Ok(())
    }
    // Inspect or change only the startup type of an exact, provisioned
    // offline service. No launch, stop, ACL change, recovery or key access.
    pub(super) fn blackchpok_startup_exact(chain:bool,expected:&[u16],automatic:Option<bool>,
        fence:impl FnOnce()->Result<(),BlackChpokQueryError>)->Result<u32,BlackChpokQueryError>{
        use BlackChpokQueryError as E;
        let manager=blackchpok_manager().map_err(|_|E::Launch)?;
        let name=if chain{BLACKCHPOK_CHAIN_SERVICE_NAME}else{BLACKCHPOK_LIGHT_NODE_SERVICE_NAME};
        let name:Vec<u16>=name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: fixed service identity, QUERY_CONFIG and only when
        // explicitly requested CHANGE_CONFIG. No control rights.
        let raw=unsafe{OpenServiceW(manager.0,name.as_ptr(),if automatic.is_some(){3}else{1})};
        if raw.is_null(){return Err(E::Launch);}
        let service=BlackChpokScmHandle(raw);
        let before=blackchpok_exact_start_type(&service,expected).ok_or(E::Scope)?;
        fence()?;
        if blackchpok_exact_start_type(&service,expected)!=Some(before){return Err(E::Scope);}
        let Some(automatic)=automatic else{return Ok(before);};
        let target=if automatic{2}else{3};
        if before==target{return Ok(target);}
        // SAFETY: SERVICE_NO_CHANGE for all numeric fields except start
        // type, null pointers leave other configuration unchanged.
        if unsafe{ChangeServiceConfigW(service.0,u32::MAX,target,u32::MAX,
            ptr::null(),ptr::null(),ptr::null_mut(),ptr::null(),ptr::null(),ptr::null(),ptr::null())}==0{return Err(E::Launch);}
        if blackchpok_exact_start_type(&service,expected)!=Some(target){return Err(E::Scope);}
        Ok(target)
    }
    pub(super) fn blackchpok_observe()->[BlackChpokServiceObservation;2]{
        match blackchpok_manager(){
            Ok(manager)=>[blackchpok_read(&manager,BLACKCHPOK_CHAIN_SERVICE_NAME),
                blackchpok_read(&manager,BLACKCHPOK_LIGHT_NODE_SERVICE_NAME)],
            Err(state)=>[state;2],
        }
    }
    #[cfg(test)]
    mod blackchpok_tests{
        use super::*;
        #[test]
        fn blackchpok_native_scm_missing_query_is_read_only(){
            let manager=blackchpok_manager().expect("local SCM query connection");
            let name=format!("BlackChpok.Test.Missing.{}.{}",std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());
            assert_eq!(blackchpok_read(&manager,&name),BlackChpokServiceObservation::Missing);
            // Read the real fixed registrations without changing them;
            // the runner need not have either service installed.
            let _=blackchpok_observe();
        }
    }
}
#[cfg(windows)]
pub(crate) fn blackchpok_request_service_control(args:&[std::ffi::OsString],start:bool,fence:impl FnOnce()->Result<(),crate::blackchpok_readonly_client::BlackChpokQueryError>)
    ->Result<(),crate::blackchpok_readonly_client::BlackChpokQueryError>{
    use crate::blackchpok_readonly_client::BlackChpokQueryError as E;
    crate::blackchpok_readonly_client::blackchpok_service_check_expected(args)?;
    let expected=blackchpok_registered_command(args).ok_or(E::Arguments)?;
    blackchpok_scm::blackchpok_control_exact(args.len()==14,&expected,start,fence)
}
#[cfg(windows)]
pub(crate) fn blackchpok_register_service(args:&[std::ffi::OsString],fence:impl FnOnce()->Result<(),crate::blackchpok_readonly_client::BlackChpokQueryError>)
    ->Result<(),crate::blackchpok_readonly_client::BlackChpokQueryError>{
    use crate::blackchpok_readonly_client::BlackChpokQueryError as E;
    crate::blackchpok_readonly_client::blackchpok_service_check_expected(args)?;
    let expected=blackchpok_registered_command(args).ok_or(E::Arguments)?;
    blackchpok_scm::blackchpok_register_exact(args.len()==14,&expected,fence)
}
// Explicit start of an independently provisioned, exact Windows
// demand-start service. The local check is not service-account admission;
// the native service performs its own retained-state verification.
pub(crate) fn blackchpok_start_registered_service(args:&[OsString],cancel:&AtomicBool)->Result<Vec<u8>,BlackChpokQueryError>{
    #[cfg(windows)]{
        let expected=blackchpok_service_check_expected(args)?;
        let exe=Path::new(&args[1]);
        let pin=blackchpok_review_pin(args[0].to_str().ok_or(BlackChpokQueryError::Arguments)?)?;
        let held=BlackChpokPinnedReviewExecutable::blackchpok_open(exe,pin,cancel)?;
        blackchpok_service_check_held(args,cancel,&held,expected)?;
        blackchpok_request_service_control(args,true,||held.blackchpok_verify(exe,cancel))?;
        // No cancellation override after dispatch. The request may
        // have succeeded even if readiness subsequently fails.
        let name=if args.len()==14{"chain"}else{"light-node"};
        Ok(format!("BLACKCHPOK_SERVICE_START_V1 {name} requested\n").into_bytes())
    }
    #[cfg(not(windows))]{
        let _=(args,cancel);
        Err(BlackChpokQueryError::Launch)
    }
}

// Register only after an actual retained-state preflight and executable
// revision fence. Registration neither grants LocalService filesystem
// rights nor starts the role. The administrator must provision those
// rights independently; a caller-account preflight is not their proof.
pub(crate) fn blackchpok_register_offline_service(args:&[OsString],cancel:&AtomicBool)->Result<Vec<u8>,BlackChpokQueryError>{
    #[cfg(windows)]{
        let expected=blackchpok_service_check_expected(args)?;
        let exe=Path::new(&args[1]);
        let pin=blackchpok_review_pin(args[0].to_str().ok_or(BlackChpokQueryError::Arguments)?)?;
        let held=BlackChpokPinnedReviewExecutable::blackchpok_open(exe,pin,cancel)?;
        blackchpok_service_check_held(args,cancel,&held,expected)?;
        blackchpok_register_service(args,||held.blackchpok_verify(exe,cancel))?;
        let name=if args.len()==14{"chain"}else{"light-node"};
        Ok(format!("BLACKCHPOK_SERVICE_REGISTER_V1 {name} demand-start\n").into_bytes())
    }
    #[cfg(not(windows))]{
        let _=(args,cancel);
        Err(BlackChpokQueryError::Launch)
    }
}

// A running service holds the role/store lease, so a check-only child
// cannot be used to authorize Stop. Validate the same pinned installation
// and exact stopped/started registration, then request cooperative SCM Stop.
pub(crate) fn blackchpok_stop_registered_service(args:&[OsString],cancel:&AtomicBool)->Result<Vec<u8>,BlackChpokQueryError>{
    #[cfg(windows)]{
        blackchpok_service_check_expected(args)?;
        let exe=Path::new(&args[1]);
        let pin=blackchpok_review_pin(args[0].to_str().ok_or(BlackChpokQueryError::Arguments)?)?;
        let held=BlackChpokPinnedReviewExecutable::blackchpok_open(exe,pin,cancel)?;
        blackchpok_request_service_control(args,false,||held.blackchpok_verify(exe,cancel))?;
        let name=if args.len()==14{"chain"}else{"light-node"};
        Ok(format!("BLACKCHPOK_SERVICE_STOP_V1 {name} requested\n").into_bytes())
    }
    #[cfg(not(windows))]{
        let _=(args,cancel);
        Err(BlackChpokQueryError::Launch)
    }
}

/// Explicitly inspect or change future boot behavior, never start a role.
pub(crate) fn blackchpok_service_startup(args:&[OsString],automatic:Option<bool>,cancel:&AtomicBool)->Result<Vec<u8>,BlackChpokQueryError>{
    #[cfg(windows)]{
        let check=blackchpok_service_check_expected(args)?;
        let expected=blackchpok_registered_command(args).ok_or(BlackChpokQueryError::Arguments)?;
        let exe=Path::new(&args[1]);
        let pin=blackchpok_review_pin(args[0].to_str().ok_or(BlackChpokQueryError::Arguments)?)?;
        let held=BlackChpokPinnedReviewExecutable::blackchpok_open(exe,pin,cancel)?;
        // Enabling future execution requires the same real retained
        // preflight as Start. It refuses a busy role; disabling and
        // inspecting do not attempt to acquire its exclusive lease.
        if automatic==Some(true){blackchpok_service_check_held(args,cancel,&held,check)?;}
        let mode=blackchpok_scm::blackchpok_startup_exact(args.len()==14,&expected,automatic,||held.blackchpok_verify(exe,cancel))?;
        let name=if args.len()==14{"chain"}else{"light-node"};
        let mode=if mode==2{"automatic"}else{"demand-start"};
        Ok(format!("BLACKCHPOK_SERVICE_STARTUP_V1 {name} {mode}\n").into_bytes())
    }
    #[cfg(not(windows))]{
        let _=(args,automatic,cancel);
        Err(BlackChpokQueryError::Launch)
    }
}
/// Explicit idempotent desired-state operation. A successful receipt is
/// only an exact SCM observation under the existing trusted installation
/// assumption, not live network authentication. Never retry a control
/// request, kill a PID, elevate, register implicitly, or change boot mode.
pub(crate) fn blackchpok_ensure_service(args:&[OsString],start:bool,cancel:&AtomicBool)
    ->Result<Vec<u8>,BlackChpokQueryError>{
    #[cfg(windows)]{
        use BlackChpokQueryError as E;
        use BlackChpokServiceTransition as T;
        use std::{sync::atomic::Ordering,time::{Duration,Instant}};
        let check=blackchpok_service_check_expected(args)?;
        let expected=blackchpok_registered_command(args).ok_or(E::Arguments)?;
        let exe=Path::new(&args[1]);
        let pin=blackchpok_review_pin(args[0].to_str().ok_or(E::Arguments)?)?;
        let held=BlackChpokPinnedReviewExecutable::blackchpok_open(exe,pin,cancel)?;
        let chain=args.len()==14;
        let inspect=||blackchpok_scm::blackchpok_inspect_exact(chain,&expected);
        let initial=blackchpok_service_transition(start,inspect()?)?;
        if initial==T::Request{
            if start{blackchpok_service_check_held(args,cancel,&held,check)?;}
            blackchpok_scm::blackchpok_control_exact(chain,&expected,start,||held.blackchpok_verify(exe,cancel))?;
        }
        // No cancellation or repeat request after dispatch. Bound the
        // observation window; a timeout leaves the real state uncertain.
        let deadline=Instant::now()+Duration::from_secs(30);
        let mut requested=initial==T::Request;
        loop{
            let state=inspect()?;
            match blackchpok_service_transition(start,state)?{
                T::Reached=>{
                    held.blackchpok_verify(exe,&AtomicBool::new(false))?;
                    if blackchpok_service_transition(start,inspect()?)?!=T::Reached{return Err(E::Scope);}
                    let name=if chain{"chain"}else{"light-node"};
                    let state=if start{"running"}else{"stopped"};
                    return Ok(format!("BLACKCHPOK_SERVICE_STATE_V1 {name} {state} scm-observed\n").into_bytes());
                }
                T::Wait=>{requested=false;}
                T::Request if requested=>{},
                T::Request=>return Err(E::Scope),
            }
            if !requested&&initial!=T::Request&&cancel.load(Ordering::Acquire){return Err(E::Cancelled);}
            if Instant::now()>=deadline{return Err(E::Timeout);}
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    #[cfg(not(windows))]{
        let _=(args,start,cancel);
        Err(BlackChpokQueryError::Launch)
    }
}

/// Both profiles are validated before the first OS effect. Each role
/// is independent: a refused/unavailable role cannot hide the other
/// result. Stop in reverse dependency order; never roll back a service
/// or retry an uncertain result automatically.
pub(crate) fn blackchpok_ensure_service_pair(chain:&[OsString],light:&[OsString],start:bool,cancel:&AtomicBool)
    ->Result<Vec<u8>,BlackChpokQueryError>{
    use BlackChpokQueryError as E;
    crate::blackchpok_readonly_client::blackchpok_service_check_expected(chain)?;
    crate::blackchpok_readonly_client::blackchpok_service_check_expected(light)?;
    if chain.len()!=14||light.len()!=16{return Err(E::Arguments);}
    #[cfg(windows)]{
        blackchpok_registered_command(chain).ok_or(E::Arguments)?;
        blackchpok_registered_command(light).ok_or(E::Arguments)?;
    }
    let roles=if start{[(chain,"chain"),(light,"light-node")]}else{[(light,"light-node"),(chain,"chain")]};
    let mut report=b"BLACKCHPOK_SERVICE_PAIR_V1\n".to_vec();
    for (args,name) in roles{
        match blackchpok_ensure_service(args,start,cancel){
            Ok(bytes)=>report.extend_from_slice(&bytes),
            Err(error)=>report.extend_from_slice(format!("{name} not-confirmed {error:?}\n").as_bytes()),
        }
    }
    Ok(report)
}
pub(crate) fn blackchpok_inspect_registered_service(args:&[OsString],cancel:&AtomicBool)
    ->Result<Vec<u8>,BlackChpokQueryError>{
    #[cfg(windows)]{
        use BlackChpokQueryError as E;
        blackchpok_service_check_expected(args)?;
        let expected=blackchpok_registered_command(args).ok_or(E::Arguments)?;
        let exe=Path::new(&args[1]);
        let pin=blackchpok_review_pin(args[0].to_str().ok_or(E::Arguments)?)?;
        let held=BlackChpokPinnedReviewExecutable::blackchpok_open(exe,pin,cancel)?;
        let chain=args.len()==14;
        let state=blackchpok_scm::blackchpok_inspect_exact(chain,&expected)?;
        held.blackchpok_verify(exe,cancel)?;
        let name=if chain{"chain"}else{"light-node"};
        Ok(format!("BLACKCHPOK_SERVICE_STATE_V1 {name} {} scm-observed\n",state.blackchpok_wire()).into_bytes())
    }
    #[cfg(not(windows))]{
        let _=(args,cancel);
        Err(BlackChpokQueryError::Launch)
    }
}

pub(crate) fn blackchpok_observe_services()->[BlackChpokServiceObservation;2]{
    #[cfg(windows)]
    {blackchpok_scm::blackchpok_observe()}
    #[cfg(not(windows))]
    {[BlackChpokServiceObservation::Unsupported;2]}
}

/// One non-mutating local observation per explicit refresh or first
/// cabinet display. Never poll SCM continuously or wait in the UI.
#[derive(Default)]
pub(crate) struct BlackChpokServiceOverview{
    worker:Option<std::thread::JoinHandle<[BlackChpokServiceObservation;2]>>,
    result:Option<[BlackChpokServiceObservation;2]>,
    refresh_pending:bool,
}
impl BlackChpokServiceOverview{
    pub(crate) fn blackchpok_refresh(&mut self,ctx:&egui::Context){
        self.result=None;
        if self.worker.is_some(){self.refresh_pending=true;return;}
        self.refresh_pending=false;
        let ctx=ctx.clone();
        match std::thread::Builder::new().name("blackchpok_service_observation".into()).spawn(move||{
            let states=blackchpok_observe_services();ctx.request_repaint();states
        }){
            Ok(worker)=>self.worker=Some(worker),
            Err(_)=>self.result=Some([BlackChpokServiceObservation::Unavailable;2]),
        }
    }
    pub(crate) fn blackchpok_poll(&mut self,ctx:&egui::Context){
        if self.worker.as_ref().is_some_and(|worker|worker.is_finished()){
            let worker=self.worker.take().unwrap();
            let result=worker.join().unwrap_or([BlackChpokServiceObservation::Unavailable;2]);
            if self.refresh_pending{self.blackchpok_refresh(ctx);}else{self.result=Some(result);}
        }else if self.worker.is_some(){
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }
    }
    pub(crate) fn blackchpok_show(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage){
        let tr=|key:&str|language.blackchpok_text(key);
        ui.heading(tr("blackchpok_service_title"));
        if !cfg!(windows){
            ui.weak(tr("blackchpok_service_unsupported"));return;
        }
        ui.weak(tr("blackchpok_service_notice"));
        if self.worker.is_none()&&self.result.is_none(){self.blackchpok_refresh(ui.ctx());}
        if ui.add_enabled(self.worker.is_none(),egui::Button::new(tr("blackchpok_service_refresh"))).clicked(){
            self.blackchpok_refresh(ui.ctx());
        }
        if self.worker.is_some(){ui.label(tr("blackchpok_service_busy"));}
        if let Some(states)=self.result{
            for (name,state) in ["BlackChpok Chain","BlackChpok Light Node"].into_iter().zip(states){
                ui.horizontal_wrapped(|ui|{ui.label(name);ui.label(tr(state.blackchpok_language_key()));});
            }
        }
    }
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    use BlackChpokServiceObservation as S;
    #[test]
    fn blackchpok_desired_state_never_retries_or_controls_unexpected_service(){
        use BlackChpokServiceTransition as T;
        assert_eq!(blackchpok_service_transition(true,S::Running),Ok(T::Reached));
        assert_eq!(blackchpok_service_transition(false,S::Stopped),Ok(T::Reached));
        assert_eq!(blackchpok_service_transition(true,S::Stopped),Ok(T::Request));
        assert_eq!(blackchpok_service_transition(false,S::Running),Ok(T::Request));
        assert_eq!(blackchpok_service_transition(true,S::Starting),Ok(T::Wait));
        assert_eq!(blackchpok_service_transition(false,S::Stopping),Ok(T::Wait));
        for state in [S::Failed,S::Missing,S::Denied,S::Paused,S::Unexpected]{
            assert!(blackchpok_service_transition(true,state).is_err());
            assert!(blackchpok_service_transition(false,state).is_err());
        }
        assert!(blackchpok_service_transition(true,S::Stopping).is_err());
        assert!(blackchpok_service_transition(false,S::Starting).is_err());
    }
    #[test]
    fn blackchpok_scm_command_rejects_ambiguous_registration(){
        use std::ffi::OsString;
        let mut args=vec![OsString::from("pin");14];
        args[1]=OsString::from(r"C:\Program Files\BlackChpok\blackchpok_chain.exe");
        args[2]=OsString::from("segmented-offline");
        args[3]=OsString::from(r"C:\data folder\");
        args[5]=OsString::from(r"C:\archive");args[6]=OsString::from(r"C:\anchor");
        let wide=blackchpok_registered_command(&args).unwrap();
        let text=String::from_utf16(&wide).unwrap();
        assert!(text.starts_with(r#""C:\Program Files\BlackChpok\blackchpok_chain.exe" "service" "segmented-offline" "C:\data folder\\""#));
        for bad in ["a\"b","%TEMP%","a\nb","",r"\\server\share",r"C:\data:stream",r"C:\data\..\other"]{
            args[3]=bad.into();
            assert!(blackchpok_registered_command(&args).is_none());
        }
    }
    #[test]
    fn blackchpok_control_only_targets_exact_stopped_or_stoppable_running_role(){
        assert!(blackchpok_control_allowed(true,0x10,1,0,0));
        assert!(blackchpok_control_allowed(false,0x10,4,5,42));
        for state in 1..=7{
            if state!=1{assert!(!blackchpok_control_allowed(true,0x10,state,0,0));}
            if state!=4{assert!(!blackchpok_control_allowed(false,0x10,state,1,42));}
        }
        assert!(!blackchpok_control_allowed(false,0x10,4,4,42));
        assert!(!blackchpok_control_allowed(false,0x10,4,1,0));
        assert!(!blackchpok_control_allowed(false,0x20,4,1,42));
        assert!(!blackchpok_control_allowed(true,0x10,1,0,42));
    }
    #[test]
    fn blackchpok_scm_status_is_typed_not_authority(){
        let expected=[S::Stopped,S::Starting,S::Stopping,S::Running,S::Continuing,S::Pausing,S::Paused];
        for (index,state) in expected.into_iter().enumerate(){
            assert_eq!(blackchpok_decode_scm(0x10,index as u32+1,0),state);
        }
        assert_eq!(blackchpok_decode_scm(0x10,1,1066),S::Failed);
        assert_eq!(blackchpok_decode_scm(0x20,4,0),S::Unexpected);
        assert_eq!(blackchpok_decode_scm(0x10,8,0),S::Unexpected);
        assert_eq!(blackchpok_scm_error(Some(1060),true),S::Missing);
        assert_eq!(blackchpok_scm_error(Some(1060),false),S::Unavailable);
        assert_eq!(blackchpok_scm_error(Some(5),true),S::Denied);
        assert_eq!(S::Running.blackchpok_wire(),"running");
        #[cfg(not(windows))]
        assert_eq!(blackchpok_observe_services(),[S::Unsupported;2]);
    }
}
