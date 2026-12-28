//! First-party material under BCCL-1.0; see LICENSE.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-DEVICE-CABINET; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: actual native device status and explicitly approved signed revocation.
//! INVARIANT: no key material, no implicit authorization, one supervised child.
//! BOUNDARY: trusted local executable and independently pinned profile; external signer.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use std::{ffi::{OsStr,OsString},io::Read,path::Path,process::{Command,Stdio},
    sync::{Arc,atomic::{AtomicBool,Ordering},mpsc},thread,time::{Duration,Instant}};
use eframe::egui;
use crate::blackchpok_language::BlackChpokLanguage;
#[path="blackchpok_device_wire.rs"]
mod blackchpok_device_wire;
use blackchpok_device_wire::*;

type BlackChpokStatus=BlackChpokCabinetDeviceStatus;
#[derive(Clone,Copy,Debug)]
enum BlackChpokDeviceClientError{Refused,Cancelled,Timeout,Transport}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum BlackChpokReconnectAction{Status,Tick,Stop,RecoverProfile}
enum BlackChpokDeviceEvent{Challenge(String),Finished(Result<BlackChpokStatus,BlackChpokDeviceClientError>)}
struct BlackChpokDeviceJob{
    cancel:Arc<AtomicBool>,signature:mpsc::SyncSender<Vec<u8>>,events:mpsc::Receiver<BlackChpokDeviceEvent>,
    worker:thread::JoinHandle<()>,
}
fn blackchpok_device_bounded(input:impl Read)->std::io::Result<Vec<u8>>{
    let mut bytes=Vec::new();input.take(513).read_to_end(&mut bytes)?;
    if bytes.len()>512{return Err(std::io::ErrorKind::InvalidData.into());}Ok(bytes)
}
fn blackchpok_device_worker(args:&[OsString],prior:Option<BlackChpokStatus>,action:Option<BlackChpokReconnectAction>,
    cancel:&AtomicBool,signature:mpsc::Receiver<Vec<u8>>,events:&mpsc::Sender<BlackChpokDeviceEvent>)
    ->Result<BlackChpokStatus,BlackChpokDeviceClientError>{
    use BlackChpokDeviceClientError as E;
    if cancel.load(Ordering::Acquire){return Err(E::Cancelled);}
    let exe=Path::new(&args[0]).canonicalize().map_err(|_|E::Transport)?;
    if !exe.is_file()||exe.file_name()!=Path::new(&args[0]).file_name(){return Err(E::Transport);}
    let mut command=Command::new(exe);
    let native=prior.is_some()&&args.len()>=7;
    command.arg("review").arg(match action{
        Some(BlackChpokReconnectAction::Status)=>"device-reconnect-status",
        Some(BlackChpokReconnectAction::Tick)=>"device-reconnect-tick",
        Some(BlackChpokReconnectAction::Stop)=>"device-reconnect-stop",
        Some(BlackChpokReconnectAction::RecoverProfile)=>"device-profile-recover",
        None if native=>"device-revoke-native",None if prior.is_some()=>"device-revoke",None=>"device-status"})
        .args(&args[1..6]);
    let reconnect=matches!(action,Some(BlackChpokReconnectAction::Status|BlackChpokReconnectAction::Tick|BlackChpokReconnectAction::Stop));
    if reconnect{command.args(&args[7..9]);}
    if action==Some(BlackChpokReconnectAction::RecoverProfile){command.arg("reconcile-initial-profile");}
    if let Some(p)=&prior{
        command.arg(p.revision.to_string()).arg(&p.registry).arg(p.height.to_string()).arg(&p.record);
        if native{command.arg(&args[6]);}
    }
    let mut child=command.stdin(if prior.is_some()&&!native{Stdio::piped()}else{Stdio::null()})
        .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_|E::Transport)?;
    let mut stdout=child.stdout.take().expect("owned stdout");
    let stderr=child.stderr.take().expect("owned stderr");
    let revoke=prior.is_some();let check=if native{None}else{prior.clone()};let out_events=events.clone();
    let reader=thread::spawn(move||->Result<Vec<u8>,E>{
        if let Some(prior)=check{
            let bytes=blackchpok_cabinet_read_challenge(&mut stdout).map_err(|_|E::Transport)?;
            blackchpok_cabinet_revoke_challenge(&bytes,&prior).map_err(|_|E::Refused)?;
            out_events.send(BlackChpokDeviceEvent::Challenge(blackchpok_device_encode(&bytes))).map_err(|_|E::Cancelled)?;
        }
        blackchpok_device_bounded(stdout).map_err(|_|E::Transport)
    });
    let errors=thread::spawn(move||blackchpok_device_bounded(stderr).map_err(|_|E::Transport));
    let mut writer=None;let mut stdin=child.stdin.take();
    let deadline=Instant::now()+Duration::from_secs(if revoke{125}else{30});
    let outcome=loop{
        if cancel.load(Ordering::Acquire){break Err(E::Cancelled);}
        if Instant::now()>=deadline{break Err(E::Timeout);}
        if let Some(pipe)=stdin.take(){
            match signature.try_recv(){
                Ok(bytes)=>{
                    writer=Some(thread::spawn(move||{let mut pipe=pipe;blackchpok_cabinet_write_signature(&mut pipe,&bytes)}));
                }
                Err(mpsc::TryRecvError::Empty)=>stdin=Some(pipe),
                Err(mpsc::TryRecvError::Disconnected)=>break Err(E::Cancelled),
            }
        }
        match child.try_wait(){
            Ok(Some(status))=>break Ok(status),
            Ok(None)=>{},
            Err(_)=>break Err(E::Transport),
        }
        thread::sleep(Duration::from_millis(20));
    };
    drop(stdin);
    if outcome.is_err(){let _=child.kill();let _=child.wait();}
    let bytes=reader.join().map_err(|_|E::Transport)?;
    let diagnostics=errors.join().map_err(|_|E::Transport)?;
    let written=writer.map(|w|w.join().map_err(|_|E::Transport).and_then(|r|r.map_err(|_|E::Transport)));
    let status=outcome?;
    if !status.success(){return Err(E::Refused);}
    if !diagnostics?.is_empty()||written.is_some_and(|r|r.is_err()){return Err(E::Transport);}
    let status=BlackChpokStatus::blackchpok_parse(&bytes?).map_err(|_|E::Transport)?;
    if prior.as_ref().is_some_and(|p|!status.blackchpok_revoked_from(p)){return Err(E::Refused);}
    if status.reconnect.is_some()!=reconnect
        ||action==Some(BlackChpokReconnectAction::RecoverProfile)&&(status.revision!=1||status.height!=0)
        ||action==Some(BlackChpokReconnectAction::Stop)&&status.reconnect.as_ref().is_none_or(|p|p.revision!=2){
        return Err(E::Refused);
    }
    Ok(status)
}
#[derive(Default)]
pub(crate) struct BlackChpokDeviceCabinet{
    args:Option<Vec<OsString>>,status:Option<BlackChpokStatus>,job:Option<BlackChpokDeviceJob>,
    challenge:Option<String>,signature:String,confirm:bool,submitted:bool,error:Option<BlackChpokDeviceClientError>,
    auto_enabled:bool,auto_pending:bool,stop_confirm:bool,recover_confirm:bool,
}
impl BlackChpokDeviceCabinet{
    pub(crate) fn blackchpok_configure(&mut self,args:Vec<OsString>)->bool{
        let filename=if cfg!(windows){"blackchpok_chain.exe"}else{"blackchpok_chain"};
        if !matches!(args.len(),6|7|9)||[0,1,3,4,5].iter().any(|&i|!Path::new(&args[i]).is_absolute())
            ||args.get(6).is_some_and(|p|!Path::new(p).is_absolute())
            ||args.get(7).is_some_and(|p|!Path::new(p).is_absolute())
            ||args.get(8).is_some_and(|p|!p.to_str().is_some_and(|s|blackchpok_device_hex(s,48)&&s.bytes().any(|b|b!=b'0')))
            ||Path::new(&args[0]).file_name()!=Some(OsStr::new(filename))
            ||!args[2].to_str().is_some_and(|s|blackchpok_device_hex(s,48)&&s.bytes().any(|b|b!=b'0')){
            return false;
        }
        self.args=Some(args);true
    }
    fn blackchpok_start(&mut self,revoke:bool,ctx:&egui::Context){
        self.auto_enabled=false;self.auto_pending=false;
        let action=if !revoke&&self.args.as_ref().is_some_and(|a|a.len()==9){Some(BlackChpokReconnectAction::Status)}else{None};
        self.blackchpok_start_action(revoke,action,ctx);
    }
    fn blackchpok_start_action(&mut self,revoke:bool,action:Option<BlackChpokReconnectAction>,ctx:&egui::Context){
        if self.job.is_some(){return;}
        let Some(args)=self.args.clone()else{return;};
        if matches!(action,Some(BlackChpokReconnectAction::Status|BlackChpokReconnectAction::Tick|BlackChpokReconnectAction::Stop))&&args.len()!=9{return;}
        if action==Some(BlackChpokReconnectAction::RecoverProfile)&&!self.recover_confirm{return;}
        self.stop_confirm=false;self.recover_confirm=false;
        let prior=if revoke{
            if !self.confirm{return;}
            match self.status.clone(){Some(p) if p.revision==1=>Some(p),_=>return}
        }else{None};
        self.status=None;self.challenge=None;self.signature.clear();self.confirm=false;self.submitted=false;self.error=None;
        let cancel=Arc::new(AtomicBool::new(false));let flag=cancel.clone();
        let (signature,input)=mpsc::sync_channel(1);let (send,events)=mpsc::channel();
        let ctx=ctx.clone();
        match thread::Builder::new().name("blackchpok_device_cabinet".into()).spawn(move||{
            let result=blackchpok_device_worker(&args,prior,action,&flag,input,&send);
            let _=send.send(BlackChpokDeviceEvent::Finished(result));ctx.request_repaint();
        }){
            Ok(worker)=>self.job=Some(BlackChpokDeviceJob{cancel,signature,events,worker}),
            Err(_)=>self.error=Some(BlackChpokDeviceClientError::Transport),
        }
    }
    pub(crate) fn blackchpok_media_changed(&mut self){
        if self.auto_enabled{self.auto_pending=true;}
    }
    fn blackchpok_finish(&mut self,result:Result<BlackChpokStatus,BlackChpokDeviceClientError>){
        match result{
            Ok(status)=>{
                if self.auto_enabled{
                    match status.reconnect.as_ref().map(|r|r.state.as_str()){
                        Some("copied")=>self.auto_pending=true,
                        Some("waiting"|"ready")=>{},
                        _=>{self.auto_enabled=false;self.auto_pending=false;}
                    }
                }
                self.status=Some(status);
            }
            Err(error)=>{self.status=None;self.error=Some(error);self.auto_enabled=false;self.auto_pending=false;}
        }
    }
    pub(crate) fn blackchpok_poll(&mut self,ctx:&egui::Context){
        if let Some(job)=self.job.take(){
            while let Ok(event)=job.events.try_recv(){
                match event{
                    BlackChpokDeviceEvent::Challenge(value)=>self.challenge=Some(value),
                    BlackChpokDeviceEvent::Finished(result)=>{
                        self.challenge=None;self.signature.clear();self.submitted=false;self.blackchpok_finish(result);
                    }
                }
            }
            if !job.worker.is_finished(){
                self.job=Some(job);ctx.request_repaint_after(Duration::from_millis(100));return;
            }
            if job.worker.join().is_err(){self.blackchpok_finish(Err(BlackChpokDeviceClientError::Transport));}
            while let Ok(event)=job.events.try_recv(){
                if let BlackChpokDeviceEvent::Finished(result)=event{self.blackchpok_finish(result);}
            }
            self.challenge=None;self.signature.clear();self.submitted=false;
        }
        if self.auto_enabled&&self.auto_pending{
            self.auto_pending=false;
            self.blackchpok_start_action(false,Some(BlackChpokReconnectAction::Tick),ctx);
        }
    }
    pub(crate) fn blackchpok_cancel(&mut self){
        if let Some(job)=&self.job{job.cancel.store(true,Ordering::Release);}
        self.challenge=None;self.signature.clear();self.confirm=false;
        self.auto_enabled=false;self.auto_pending=false;self.stop_confirm=false;self.recover_confirm=false;
    }
    pub(crate) fn blackchpok_show(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage){
        let tr=|key:&str|language.blackchpok_text(key);
        ui.separator();ui.label(egui::RichText::new(tr("blackchpok_device_service_title")).strong());
        if self.args.is_none(){ui.label(tr("blackchpok_device_service_unconfigured"));return;}
        let native=self.args.as_ref().is_some_and(|a|a.len()>=7);
        ui.label(tr(if native{"blackchpok_device_native_boundary"}else{"blackchpok_device_service_boundary"}));
        if let Some(args)=&self.args{
            ui.label(tr("blackchpok_device_profile_pin"));
            ui.label(egui::RichText::new(args[2].to_string_lossy()).monospace().small());
        }
        if ui.add_enabled(self.job.is_none(),egui::Button::new(tr("blackchpok_device_status_refresh"))).clicked(){
            self.blackchpok_start(false,ui.ctx());
        }
        // Recovery is an explicit one-time maintenance action, not a
        // retry after any generic error. Never automatically recreate.
        if self.error.is_some()&&self.job.is_none(){
            ui.collapsing(tr("blackchpok_device_profile_recovery"),|ui|{
                ui.label(tr("blackchpok_device_profile_recovery_boundary"));
                ui.checkbox(&mut self.recover_confirm,tr("blackchpok_device_profile_recovery_confirm"));
                if ui.add_enabled(self.recover_confirm,egui::Button::new(tr("blackchpok_device_profile_recovery_run"))).clicked(){
                    self.auto_enabled=false;self.auto_pending=false;
                    self.blackchpok_start_action(false,Some(BlackChpokReconnectAction::RecoverProfile),ui.ctx());
                }
            });
        }
        if let Some(status)=&self.status{
            ui.label(tr(if status.revision==1{"blackchpok_device_grant_active"}else{"blackchpok_device_grant_revoked"}));
            ui.label(format!("{}: {}",tr("blackchpok_device_progress"),status.height));
            ui.label(format!("{}: {} MiB",tr("blackchpok_device_budget"),status.budget/1_048_576));
            ui.label(egui::RichText::new(&status.registry).monospace().small());
            ui.label(egui::RichText::new(&status.record).monospace().small());
            if status.revision==1{
                ui.checkbox(&mut self.confirm,tr("blackchpok_device_revoke_confirm"));
                if ui.add_enabled(self.confirm&&self.job.is_none(),egui::Button::new(tr(if native{"blackchpok_device_revoke_native"}else{"blackchpok_device_revoke_prepare"}))).clicked(){
                    self.blackchpok_start(true,ui.ctx());
                }
            }
        }
        if let Some(policy)=self.status.as_ref().and_then(|s|s.reconnect.clone()){
            ui.separator();ui.label(tr("blackchpok_reconnect_title"));
            ui.label(format!("{}: {}",tr("blackchpok_reconnect_ceiling"),policy.target));
            ui.label(tr(match policy.state.as_str(){
                "revoked"=>"blackchpok_reconnect_revoked","complete"=>"blackchpok_reconnect_complete",
                "waiting"=>"blackchpok_reconnect_waiting","disabled"=>"blackchpok_reconnect_disabled",
                _=>"blackchpok_reconnect_ready"}));
            if policy.revision==1{
                if ui.add_enabled(!self.auto_enabled&&self.job.is_none()&&matches!(policy.state.as_str(),"ready"|"waiting"|"copied"),
                    egui::Button::new(tr("blackchpok_reconnect_start"))).clicked(){
                    self.auto_enabled=true;self.auto_pending=true;ui.ctx().request_repaint();
                }
                ui.checkbox(&mut self.stop_confirm,tr("blackchpok_reconnect_stop_confirm"));
                if ui.add_enabled(self.stop_confirm&&self.job.is_none(),egui::Button::new(tr("blackchpok_reconnect_stop"))).clicked(){
                    self.auto_enabled=false;self.auto_pending=false;
                    self.blackchpok_start_action(false,Some(BlackChpokReconnectAction::Stop),ui.ctx());
                }
            }
        }
        if self.auto_enabled{
            ui.label(tr("blackchpok_reconnect_session"));
            if ui.button(tr("blackchpok_reconnect_pause")).clicked(){self.blackchpok_cancel();}
        }
        if let Some(challenge)=&self.challenge{
            ui.label(tr("blackchpok_device_external_signer"));
            if ui.button(tr("blackchpok_device_copy_challenge")).clicked(){ui.ctx().copy_text(challenge.clone());}
            ui.add(egui::TextEdit::singleline(&mut self.signature).char_limit(BLACKCHPOK_DEVICE_SIGNATURE_BYTES*2)
                .hint_text(tr("blackchpok_device_signature")));
            let valid=blackchpok_device_hex(&self.signature,BLACKCHPOK_DEVICE_SIGNATURE_BYTES);
            if ui.add_enabled(valid&&!self.submitted,egui::Button::new(tr("blackchpok_device_submit_signature"))).clicked(){
                if let (Some(job),Ok(bytes))=(&self.job,blackchpok_device_decode(&self.signature,BLACKCHPOK_DEVICE_SIGNATURE_BYTES)){
                    if job.signature.try_send(bytes).is_ok(){self.submitted=true;self.signature.clear();}
                }
            }
        }
        if self.job.is_some(){
            ui.spinner();
            if self.submitted||native{ui.label(tr("blackchpok_device_uncertain"));}
            if ui.button(tr("blackchpok_review_cancel")).clicked(){self.blackchpok_cancel();}
        }
        if let Some(error)=self.error{
            ui.label(tr(match error{BlackChpokDeviceClientError::Cancelled=>"blackchpok_device_uncertain",
                BlackChpokDeviceClientError::Timeout=>"blackchpok_review_timeout",
                BlackChpokDeviceClientError::Refused=>"blackchpok_review_refused",
                BlackChpokDeviceClientError::Transport=>"blackchpok_review_invalid"}));
            ui.label(tr("blackchpok_device_uncertain"));
        }
    }
}
impl Drop for BlackChpokDeviceCabinet{
    fn drop(&mut self){self.blackchpok_cancel();if let Some(job)=self.job.take(){let _=job.worker.join();}}
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_unconfigured_device_cabinet_never_launches(){
        let mut cabinet=BlackChpokDeviceCabinet::default();
        assert!(!cabinet.blackchpok_configure(vec![]));
        cabinet.blackchpok_start(false,&egui::Context::default());assert!(cabinet.job.is_none());
    }
}
