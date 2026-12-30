//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-SERVICE-OBSERVATION; STATE=IMPLEMENTED_UNVERIFIED
//! Local read-only service-manager snapshot, not role or execution admission.
//! No service control, registration, elevation, PID attachment or ledger access.
#![deny(unsafe_code)]
use crate::blackchpok_language::BlackChpokLanguage;
use eframe::egui;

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

#[cfg(windows)]
#[allow(unsafe_code)] // Narrow documented, local read-only Win32 calls.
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
    #[link(name="advapi32")]
    extern "system"{
        fn OpenSCManagerW(machine:*const u16,database:*const u16,access:u32)->*mut c_void;
        fn OpenServiceW(manager:*mut c_void,name:*const u16,access:u32)->*mut c_void;
        fn QueryServiceStatusEx(service:*mut c_void,level:i32,buffer:*mut u8,size:u32,needed:*mut u32)->i32;
        fn CloseServiceHandle(handle:*mut c_void)->i32;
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
}
impl BlackChpokServiceOverview{
    fn blackchpok_refresh(&mut self,ctx:&egui::Context){
        if self.worker.is_some(){return;}
        self.result=None;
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
            self.result=Some(worker.join().unwrap_or([BlackChpokServiceObservation::Unavailable;2]));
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
