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
enum BlackChpokReconnectAction{Status,Tick,Stop,RecoverProfile,Rotate,RecoverRotation}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum BlackChpokSetupAction{Create,Recover}
enum BlackChpokDeviceResult{Status(BlackChpokStatus),Setup(BlackChpokDeviceSetupReceipt),Rotation(BlackChpokDeviceRotationReceipt)}
enum BlackChpokDeviceEvent{Challenge(String),Finished(Result<BlackChpokDeviceResult,BlackChpokDeviceClientError>)}
struct BlackChpokDeviceJob{
    cancel:Arc<AtomicBool>,signature:mpsc::SyncSender<Vec<u8>>,events:mpsc::Receiver<BlackChpokDeviceEvent>,
    worker:thread::JoinHandle<()>,
}
fn blackchpok_device_bounded(input:impl Read,maximum:usize)->std::io::Result<Vec<u8>>{
    let mut bytes=Vec::new();input.take(maximum as u64+1).read_to_end(&mut bytes)?;
    if bytes.len()>maximum{return Err(std::io::ErrorKind::InvalidData.into());}Ok(bytes)
}
fn blackchpok_device_worker(args:&[OsString],prior:Option<BlackChpokStatus>,action:Option<BlackChpokReconnectAction>,
    setup:Option<BlackChpokSetupAction>,cancel:&AtomicBool,signature:mpsc::Receiver<Vec<u8>>,events:&mpsc::Sender<BlackChpokDeviceEvent>)
    ->Result<BlackChpokDeviceResult,BlackChpokDeviceClientError>{
    use BlackChpokDeviceClientError as E;
    if cancel.load(Ordering::Acquire){return Err(E::Cancelled);}
    let exe=Path::new(&args[0]).canonicalize().map_err(|_|E::Transport)?;
    if !exe.is_file()||exe.file_name()!=Path::new(&args[0]).file_name(){return Err(E::Transport);}
    let mut command=Command::new(exe);
    let native=prior.is_some()&&args.len()>=7;
    let rotating=matches!(action,Some(BlackChpokReconnectAction::Rotate|BlackChpokReconnectAction::RecoverRotation));
    if rotating&&(args.len()!=12||prior.is_none()||setup.is_some()){return Err(E::Refused);}
    command.arg("review");
    if let Some(setup)=setup{
        if args.len()!=10||prior.is_some()||action.is_some(){return Err(E::Refused);}
        command.arg("device-profile-provision-native").args(&args[1..7])
            .arg(&args[8]).arg(&args[9]).arg(&args[7])
            .arg(match setup{BlackChpokSetupAction::Create=>"create-dedicated-operator",
                BlackChpokSetupAction::Recover=>"recover-dedicated-operator"});
    }else{
    command.arg(match action{
        Some(BlackChpokReconnectAction::Status)=>"device-reconnect-status",
        Some(BlackChpokReconnectAction::Tick)=>"device-reconnect-tick",
        Some(BlackChpokReconnectAction::Stop)=>"device-reconnect-stop",
        Some(BlackChpokReconnectAction::RecoverProfile)=>"device-profile-recover",
        Some(BlackChpokReconnectAction::Rotate)=>"device-rotate-native",
        Some(BlackChpokReconnectAction::RecoverRotation)=>"device-rotation-resume",
        None if native=>"device-revoke-native",None if prior.is_some()=>"device-revoke",None=>"device-status"})
        .args(&args[1..6]);
    let reconnect=matches!(action,Some(BlackChpokReconnectAction::Status|BlackChpokReconnectAction::Tick|BlackChpokReconnectAction::Stop));
    if reconnect{command.args(&args[7..9]);}
    if action==Some(BlackChpokReconnectAction::RecoverProfile){command.arg("reconcile-initial-profile");}
    if let Some(p)=&prior{
        command.arg(p.revision.to_string()).arg(&p.registry).arg(p.height.to_string()).arg(&p.record);
        if native{command.arg(&args[6]);}
        if rotating{
            command.args(&args[7..12]).arg(if action==Some(BlackChpokReconnectAction::Rotate){
                "rotate-dedicated-operator"}else{"resume-dedicated-rotation"});
        }
    }
    }
    let reconnect=matches!(action,Some(BlackChpokReconnectAction::Status|BlackChpokReconnectAction::Tick|BlackChpokReconnectAction::Stop));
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
        blackchpok_device_bounded(stdout,if rotating{768}else{512}).map_err(|_|E::Transport)
    });
    let errors=thread::spawn(move||blackchpok_device_bounded(stderr,512).map_err(|_|E::Transport));
    let mut writer=None;let mut stdin=child.stdin.take();
    let deadline=Instant::now()+Duration::from_secs(if revoke||setup.is_some(){125}else{30});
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
    let bytes=bytes?;
    if setup.is_some(){
        let budget=args[9].to_str().and_then(|v|v.parse::<u64>().ok()).ok_or(E::Refused)?;
        return BlackChpokDeviceSetupReceipt::blackchpok_parse(&bytes,budget)
            .map(BlackChpokDeviceResult::Setup).map_err(|_|E::Transport);
    }
    if rotating{
        return BlackChpokDeviceRotationReceipt::blackchpok_parse(&bytes,prior.as_ref().ok_or(E::Refused)?,
            action==Some(BlackChpokReconnectAction::RecoverRotation))
            .map(BlackChpokDeviceResult::Rotation).map_err(|_|E::Transport);
    }
    let status=BlackChpokStatus::blackchpok_parse(&bytes).map_err(|_|E::Transport)?;
    if prior.as_ref().is_some_and(|p|!status.blackchpok_revoked_from(p)){return Err(E::Refused);}
    if status.reconnect.is_some()!=reconnect
        ||action==Some(BlackChpokReconnectAction::RecoverProfile)&&(status.revision!=1||status.height!=0)
        ||action==Some(BlackChpokReconnectAction::Stop)&&status.reconnect.as_ref().is_none_or(|p|p.revision!=2){
        return Err(E::Refused);
    }
    Ok(BlackChpokDeviceResult::Status(status))
}
#[derive(Default)]
pub(crate) struct BlackChpokDeviceCabinet{
    args:Option<Vec<OsString>>,status:Option<BlackChpokStatus>,job:Option<BlackChpokDeviceJob>,
    challenge:Option<String>,signature:String,confirm:bool,submitted:bool,error:Option<BlackChpokDeviceClientError>,
    auto_enabled:bool,auto_pending:bool,stop_confirm:bool,recover_confirm:bool,
    setup_args:Option<Vec<OsString>>,setup_receipt:Option<BlackChpokDeviceSetupReceipt>,
    setup_confirm:bool,setup_attempted:bool,setup_retained:bool,
    rotation_confirm:bool,rotation_attempted:bool,rotation_retained:bool,
    rotation_receipt:Option<BlackChpokDeviceRotationReceipt>,
}
impl BlackChpokDeviceCabinet{
    // A host configuration is immutable for this cabinet session.
    // Switching profiles is a separate receipt-bound transition below;
    // never let a fresh argument vector inherit old status or consent.
    pub(crate) fn blackchpok_configure(&mut self,args:Vec<OsString>)->bool{
        if self.job.is_some()||self.setup_args.is_some(){return false;}
        if let Some(old)=&self.args{return old==&args;}
        if !Self::blackchpok_valid_config(&args){return false;}
        self.args=Some(args);true
    }
    fn blackchpok_valid_config(args:&[OsString])->bool{
        let filename=if cfg!(windows){"blackchpok_chain.exe"}else{"blackchpok_chain"};
        if !matches!(args.len(),6|7|9|12)||[0,1,3,4,5].iter().any(|&i|!Path::new(&args[i]).is_absolute())
            ||args.get(6).is_some_and(|p|!Path::new(p).is_absolute())
            ||args.get(7).is_some_and(|p|!Path::new(p).is_absolute())
            ||args.len()==9&&!args[8].to_str().is_some_and(|s|blackchpok_device_hex(s,48)&&s.bytes().any(|b|b!=b'0'))
            ||args.len()==12&&args[7..].iter().any(|p|!Path::new(p).is_absolute())
            ||Path::new(&args[0]).file_name()!=Some(OsStr::new(filename))
            ||!args[2].to_str().is_some_and(|s|blackchpok_device_hex(s,48)&&s.bytes().any(|b|b!=b'0')){
            return false;
        }
        true
    }
    pub(crate) fn blackchpok_configure_setup(&mut self,args:Vec<OsString>)->bool{
        if self.job.is_some()||self.args.is_some(){return false;}
        if let Some(old)=&self.setup_args{return old==&args;}
        let filename=if cfg!(windows){"blackchpok_chain.exe"}else{"blackchpok_chain"};
        if args.len()!=10||[0,1,3,4,5,6,7].iter().any(|&i|!Path::new(&args[i]).is_absolute())
            ||Path::new(&args[0]).file_name()!=Some(OsStr::new(filename))
            ||!args[2].to_str().is_some_and(|s|blackchpok_device_hex(s,48)&&s.bytes().any(|b|b!=b'0'))
            ||!args[8].to_str().is_some_and(|s|blackchpok_device_hex(s,32)&&s.bytes().any(|b|b!=b'0'))
            ||!args[9].to_str().is_some_and(|s|s.parse::<u64>().is_ok_and(|n|n>0&&n.to_string()==s)){
            return false;
        }
        self.setup_args=Some(args);true
    }
    // Adopt only the exact completed and retained receipt belonging to
    // this session. The destination is derived from the original inputs,
    // not supplied by another host request or by the signing response.
    fn blackchpok_adopt_setup(&mut self)->bool{
        if self.job.is_some()||!self.setup_retained||self.args.is_some(){return false;}
        let (Some(args),Some(receipt))=(&self.setup_args,&self.setup_receipt)else{return false;};
        let path=Path::new(&args[3]).join("blackchpok_review_0000000000000001.bin");
        let configured=vec![args[0].clone(),path.into_os_string(),receipt.pin.clone().into(),
            args[4].clone(),args[5].clone(),args[6].clone(),args[7].clone()];
        if !Self::blackchpok_valid_config(&configured){return false;}
        let status=receipt.status.clone();
        self.blackchpok_cancel();
        self.args=Some(configured);self.status=Some(status);
        self.setup_args=None;self.setup_receipt=None;self.setup_attempted=false;self.error=None;
        true
    }
    fn blackchpok_adopt_rotation(&mut self)->bool{
        if self.job.is_some()||!self.rotation_retained||self.setup_args.is_some(){return false;}
        let (Some(args),Some(receipt))=(&self.args,&self.rotation_receipt)else{return false;};
        if args.len()!=12||self.status.as_ref()!=Some(&receipt.predecessor){return false;}
        let path=Path::new(&args[7]).join("blackchpok_review_0000000000000001.bin");
        let configured=vec![args[0].clone(),path.into_os_string(),receipt.successor.pin.clone().into(),
            args[8].clone(),args[9].clone(),args[10].clone(),args[11].clone()];
        if !Self::blackchpok_valid_config(&configured){return false;}
        let status=receipt.successor.status.clone();
        self.blackchpok_cancel();
        self.args=Some(configured);self.status=Some(status);
        self.rotation_receipt=None;self.rotation_attempted=false;self.error=None;
        true
    }
    fn blackchpok_start_setup(&mut self,action:BlackChpokSetupAction,ctx:&egui::Context){
        if self.job.is_some()||!self.setup_confirm||self.setup_receipt.is_some()
            ||action==BlackChpokSetupAction::Create&&self.setup_attempted{return;}
        let Some(args)=self.setup_args.clone()else{return;};
        self.setup_confirm=false;self.setup_attempted=true;self.error=None;
        self.blackchpok_launch(args,None,None,Some(action),ctx);
    }
    fn blackchpok_start_rotation(&mut self,recover:bool,ctx:&egui::Context){
        if self.job.is_some()||!self.rotation_confirm||self.rotation_receipt.is_some()
            ||!recover&&self.rotation_attempted{return;}
        let Some(args)=self.args.clone()else{return;};
        let Some(prior)=self.status.clone()else{return;};
        if args.len()!=12||prior.revision!=if recover{2}else{1}{return;}
        self.auto_enabled=false;self.auto_pending=false;self.rotation_confirm=false;self.rotation_attempted=true;
        self.status=None;self.error=None;self.confirm=false;
        self.blackchpok_launch(args,Some(prior),Some(if recover{BlackChpokReconnectAction::RecoverRotation}
            else{BlackChpokReconnectAction::Rotate}),None,ctx);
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
        if action==Some(BlackChpokReconnectAction::Stop)&&(!self.stop_confirm||revoke){return;}
        if action==Some(BlackChpokReconnectAction::Tick)&&(!self.auto_enabled||revoke){return;}
        self.stop_confirm=false;self.recover_confirm=false;
        let prior=if revoke{
            if !self.confirm{return;}
            match self.status.clone(){Some(p) if p.revision==1=>Some(p),_=>return}
        }else{None};
        self.status=None;self.challenge=None;self.signature.clear();self.confirm=false;self.submitted=false;self.error=None;
        self.blackchpok_launch(args,prior,action,None,ctx);
    }
    fn blackchpok_launch(&mut self,args:Vec<OsString>,prior:Option<BlackChpokStatus>,
        action:Option<BlackChpokReconnectAction>,setup:Option<BlackChpokSetupAction>,ctx:&egui::Context){
        let cancel=Arc::new(AtomicBool::new(false));let flag=cancel.clone();
        let (signature,input)=mpsc::sync_channel(1);let (send,events)=mpsc::channel();
        let ctx=ctx.clone();
        match thread::Builder::new().name("blackchpok_device_cabinet".into()).spawn(move||{
            let result=blackchpok_device_worker(&args,prior,action,setup,&flag,input,&send);
            let _=send.send(BlackChpokDeviceEvent::Finished(result));ctx.request_repaint();
        }){
            Ok(worker)=>self.job=Some(BlackChpokDeviceJob{cancel,signature,events,worker}),
            Err(_)=>self.blackchpok_finish(Err(BlackChpokDeviceClientError::Transport)),
        }
    }
    pub(crate) fn blackchpok_media_changed(&mut self){
        if self.auto_enabled{self.auto_pending=true;}
    }
    fn blackchpok_finish(&mut self,result:Result<BlackChpokDeviceResult,BlackChpokDeviceClientError>){
        match result{
            Ok(BlackChpokDeviceResult::Setup(receipt))=>{self.setup_receipt=Some(receipt);self.setup_retained=false;}
            Ok(BlackChpokDeviceResult::Rotation(receipt))=>{
                self.status=Some(receipt.predecessor.clone());self.rotation_receipt=Some(receipt);
                self.rotation_retained=false;self.auto_enabled=false;self.auto_pending=false;
            }
            Ok(BlackChpokDeviceResult::Status(status))=>{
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
                    BlackChpokDeviceEvent::Challenge(value)=>{
                        if !job.cancel.load(Ordering::Acquire){self.challenge=Some(value);}
                    },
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
    pub(crate) fn blackchpok_shutdown_busy(&self)->bool{self.job.is_some()}
    pub(crate) fn blackchpok_cancel(&mut self){
        if let Some(job)=&self.job{job.cancel.store(true,Ordering::Release);}
        self.challenge=None;self.signature.clear();self.confirm=false;
        self.auto_enabled=false;self.auto_pending=false;self.stop_confirm=false;self.recover_confirm=false;
        self.setup_confirm=false;self.setup_retained=false;
        self.rotation_confirm=false;self.rotation_retained=false;
    }
    fn blackchpok_show_setup(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage){
        let tr=|key:&str|language.blackchpok_text(key);
        let Some(args)=self.setup_args.clone()else{return;};
        ui.label(egui::RichText::new(tr("blackchpok_device_setup_title")).strong());
        ui.label(tr("blackchpok_device_setup_boundary"));
        for (index,key) in [(1,"blackchpok_device_setup_config"),(2,"blackchpok_device_setup_config_pin"),
            (3,"blackchpok_device_setup_profile"),(4,"blackchpok_device_setup_registry"),
            (5,"blackchpok_device_setup_policy"),(6,"blackchpok_device_setup_progress"),
            (7,"blackchpok_device_setup_vault"),(8,"blackchpok_device_setup_account"),(9,"blackchpok_device_setup_budget")]{
            ui.label(tr(key));ui.label(egui::RichText::new(args[index].to_string_lossy()).monospace().small());
        }
        if let Some(receipt)=self.setup_receipt.clone(){
            ui.separator();ui.label(tr("blackchpok_device_setup_retain"));
            ui.label(egui::RichText::new(&receipt.pin).monospace());
            if ui.button(tr("blackchpok_device_setup_copy_pin")).clicked(){ui.ctx().copy_text(receipt.pin.clone());}
            let path=Path::new(&args[3]).join("blackchpok_review_0000000000000001.bin");
            ui.label(path.to_string_lossy());
            ui.checkbox(&mut self.setup_retained,tr("blackchpok_device_setup_retained"));
            if ui.add_enabled(self.setup_retained&&self.job.is_none(),egui::Button::new(tr("blackchpok_device_setup_open"))).clicked(){
                if !self.blackchpok_adopt_setup(){self.error=Some(BlackChpokDeviceClientError::Transport);}
            }
        }else{
            ui.checkbox(&mut self.setup_confirm,tr("blackchpok_device_setup_confirm"));
            if ui.add_enabled(self.setup_confirm&&!self.setup_attempted&&self.job.is_none(),
                egui::Button::new(tr("blackchpok_device_setup_create"))).clicked(){
                self.blackchpok_start_setup(BlackChpokSetupAction::Create,ui.ctx());
            }
            if ui.add_enabled(self.setup_confirm&&self.job.is_none(),
                egui::Button::new(tr("blackchpok_device_setup_recover"))).clicked(){
                self.blackchpok_start_setup(BlackChpokSetupAction::Recover,ui.ctx());
            }
        }
        if self.job.is_some(){
            ui.spinner();ui.label(tr("blackchpok_device_uncertain"));
            if ui.button(tr("blackchpok_review_cancel")).clicked(){self.blackchpok_cancel();}
        }
        if self.error.is_some(){ui.label(tr("blackchpok_device_setup_failed"));}
    }
    fn blackchpok_show_rotation(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage){
        let tr=|key:&str|language.blackchpok_text(key);
        let Some(args)=self.args.clone()else{return;};
        if args.len()!=12{return;}
        ui.separator();ui.label(egui::RichText::new(tr("blackchpok_device_rotation_title")).strong());
        ui.label(tr("blackchpok_device_rotation_boundary"));
        for (index,key) in [(7,"blackchpok_device_setup_profile"),(8,"blackchpok_device_setup_registry"),
            (9,"blackchpok_device_setup_policy"),(10,"blackchpok_device_setup_progress"),(11,"blackchpok_device_setup_vault")]{
            ui.label(tr(key));ui.label(egui::RichText::new(args[index].to_string_lossy()).monospace().small());
        }
        if let Some(receipt)=self.rotation_receipt.clone(){
            ui.label(tr("blackchpok_device_grant_revoked"));
            ui.label(egui::RichText::new(&receipt.predecessor.registry).monospace().small());
            ui.label(tr("blackchpok_device_setup_retain"));
            ui.label(egui::RichText::new(&receipt.successor.pin).monospace());
            if ui.button(tr("blackchpok_device_setup_copy_pin")).clicked(){ui.ctx().copy_text(receipt.successor.pin.clone());}
            ui.checkbox(&mut self.rotation_retained,tr("blackchpok_device_setup_retained"));
            if ui.add_enabled(self.rotation_retained&&self.job.is_none(),egui::Button::new(tr("blackchpok_device_setup_open"))).clicked(){
                if !self.blackchpok_adopt_rotation(){self.error=Some(BlackChpokDeviceClientError::Transport);}
            }
            return;
        }
        if let Some(status)=self.status.clone(){
            ui.checkbox(&mut self.rotation_confirm,tr("blackchpok_device_rotation_confirm"));
            if ui.add_enabled(self.rotation_confirm&&self.job.is_none()&&status.revision==1&&!self.rotation_attempted,
                egui::Button::new(tr("blackchpok_device_rotation_run"))).clicked(){
                self.blackchpok_start_rotation(false,ui.ctx());
            }
            if ui.add_enabled(self.rotation_confirm&&self.job.is_none()&&status.revision==2,
                egui::Button::new(tr("blackchpok_device_rotation_recover"))).clicked(){
                self.blackchpok_start_rotation(true,ui.ctx());
            }
        }
        if self.rotation_attempted&&self.rotation_receipt.is_none(){ui.label(tr("blackchpok_device_rotation_uncertain"));}
    }
    pub(crate) fn blackchpok_show(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage){
        let tr=|key:&str|language.blackchpok_text(key);
        ui.separator();ui.label(egui::RichText::new(tr("blackchpok_device_service_title")).strong());
        if self.setup_args.is_some(){self.blackchpok_show_setup(ui,language);return;}
        if self.args.is_none(){ui.label(tr("blackchpok_device_service_unconfigured"));return;}
        if self.rotation_receipt.is_some(){self.blackchpok_show_rotation(ui,language);return;}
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
        self.blackchpok_show_rotation(ui,language);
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
    fn blackchpok_device_configuration_and_receipt_adoption_are_scoped(){
        let root=std::env::temp_dir();
        let path=|name:&str|root.join(name).into_os_string();
        let exe=path(if cfg!(windows){"blackchpok_chain.exe"}else{"blackchpok_chain"});
        let args=vec![exe.clone(),path("config"),"11".repeat(48).into(),path("profile"),
            path("registry"),path("policy"),path("progress"),path("vault"),
            "22".repeat(32).into(),"1024".into()];
        let mut cabinet=BlackChpokDeviceCabinet::default();
        assert!(cabinet.blackchpok_configure_setup(args.clone()));
        let mut changed=args.clone();changed[3]=path("other_profile");
        assert!(!cabinet.blackchpok_configure_setup(changed));
        let receipt=BlackChpokDeviceSetupReceipt::blackchpok_parse(format!(
            "BLACKCHPOK_DEVICE_PROFILE_V1 {}\nBLACKCHPOK_DEVICE_STATUS_V1 1 {} 0 {} 1024\n",
            "33".repeat(48),"44".repeat(48),"55".repeat(48)).as_bytes(),1024).unwrap();
        cabinet.setup_receipt=Some(receipt.clone());cabinet.setup_attempted=true;
        assert!(!cabinet.blackchpok_adopt_setup());
        cabinet.setup_retained=true;
        assert!(cabinet.blackchpok_adopt_setup());
        assert_eq!(cabinet.status,Some(receipt.status.clone()));
        assert_eq!(cabinet.args.as_ref().unwrap()[2],OsString::from(receipt.pin));
        assert!(!cabinet.blackchpok_configure_setup(args));
        let current=cabinet.args.clone().unwrap();
        assert!(cabinet.blackchpok_configure(current.clone()));
        let mut foreign=current.clone();foreign[2]="66".repeat(48).into();
        cabinet.confirm=true;
        assert!(!cabinet.blackchpok_configure(foreign));
        assert_eq!(cabinet.args,Some(current));
        assert!(cabinet.confirm);
        assert!(!cabinet.blackchpok_adopt_rotation());
        assert!(cabinet.job.is_none());
    }
    #[test]
    fn blackchpok_unconfirmed_reconnect_stop_and_tick_never_launch(){
        let root=std::env::temp_dir();
        let path=|name:&str|root.join(name).into_os_string();
        let mut cabinet=BlackChpokDeviceCabinet::default();
        assert!(cabinet.blackchpok_configure(vec![path(if cfg!(windows){"blackchpok_chain.exe"}else{"blackchpok_chain"}),
            path("config"),"11".repeat(48).into(),path("registry"),path("policy"),path("progress"),path("vault"),
            path("reconnect"),"22".repeat(48).into()]));
        let ctx=egui::Context::default();
        cabinet.blackchpok_start_action(false,Some(BlackChpokReconnectAction::Stop),&ctx);
        cabinet.blackchpok_start_action(false,Some(BlackChpokReconnectAction::Tick),&ctx);
        assert!(cabinet.job.is_none());
    }
    #[test]
    fn blackchpok_unconfigured_device_cabinet_never_launches(){
        let mut cabinet=BlackChpokDeviceCabinet::default();
        assert!(!cabinet.blackchpok_configure(vec![]));
        assert!(!cabinet.blackchpok_configure_setup(vec![]));
        cabinet.blackchpok_start_rotation(false,&egui::Context::default());
        cabinet.blackchpok_start_rotation(true,&egui::Context::default());
        cabinet.blackchpok_start_setup(BlackChpokSetupAction::Create,&egui::Context::default());
        assert!(cabinet.job.is_none());
        cabinet.blackchpok_start(false,&egui::Context::default());assert!(cabinet.job.is_none());
    }
}
