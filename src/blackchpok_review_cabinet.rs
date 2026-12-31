//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-REVIEW-CABINET; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: localized exact-receipt review, one cancellable query at a time.
//! INVARIANT: no wallet authority, live freshness, persistence or service startup.
//! BOUNDARY: explicitly provisioned trusted local executable and receipt.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use std::{ffi::OsString, sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc}, thread::JoinHandle};
use eframe::egui;
use crate::{blackchpok_language::BlackChpokLanguage, blackchpok_readonly_client::{
    BlackChpokQueryError as E, blackchpok_validate_query, blackchpok_validate_pinned_query, blackchpok_review_pin, BlackChpokReadonlySession,
}};

#[derive(Debug, PartialEq, Eq)]
enum BlackChpokBalance { NotRequested, Unknown, Known(String, String) }
#[derive(Debug, PartialEq, Eq)]
struct BlackChpokSnapshot { height: String, digests: [String; 3], balance: BlackChpokBalance }

fn blackchpok_amount(raw: &str, decimals: usize) -> Result<String, E> {
    if decimals > 38 || raw.is_empty() || raw.len() > 39 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(E::Output);
    }
    if decimals == 0 { return Ok(raw.to_owned()); }
    let mut value = "0".repeat((decimals + 1).saturating_sub(raw.len()));
    value.push_str(raw);
    value.insert(value.len() - decimals, '.');
    Ok(value)
}
impl BlackChpokSnapshot {
    // Only used on a response already validated by the read-only client.
    fn blackchpok_parse(bytes: &[u8]) -> Result<Self, E> {
        let mut lines = std::str::from_utf8(bytes).map_err(|_| E::Output)?.lines();
        let head: Vec<_> = lines.next().ok_or(E::Output)?.split(' ').collect();
        let ["BLACKCHPOK_REVIEW_HEAD_V1", height, block, state, record] = head.as_slice()
            else { return Err(E::Output); };
        let balance = match lines.next() {
            None => BlackChpokBalance::NotRequested,
            Some("BLACKCHPOK_REVIEW_BALANCE_V1 unknown") => BlackChpokBalance::Unknown,
            Some(line) => {
                let fields: Vec<_> = line.split(' ').collect();
                let ["BLACKCHPOK_REVIEW_BALANCE_V1", amount, symbol, decimals, _, _, _, _] = fields.as_slice()
                    else { return Err(E::Output); };
                BlackChpokBalance::Known(blackchpok_amount(amount, decimals.parse().map_err(|_| E::Output)?)?,
                    (*symbol).to_owned())
            }
        };
        if lines.next().is_some() { return Err(E::Output); }
        Ok(Self { height: (*height).to_owned(), digests: [*block, *state, *record].map(str::to_owned), balance })
    }
}
enum BlackChpokSessionCommand { Read, Stop }
struct BlackChpokJob {
    cancel: Arc<AtomicBool>,
    commands: mpsc::SyncSender<BlackChpokSessionCommand>,
    replies: mpsc::Receiver<(BlackChpokSnapshot, bool)>,
    worker: JoinHandle<Result<(), E>>,
    busy: bool,
    closing: bool,
}
fn blackchpok_session_worker(args: &[OsString],pin:Option<[u8;32]>, cancel: &AtomicBool,
    commands: mpsc::Receiver<BlackChpokSessionCommand>, replies: mpsc::Sender<(BlackChpokSnapshot, bool)>)
    -> Result<(), E> {
    let mut session = match pin{
        Some(pin)=>BlackChpokReadonlySession::blackchpok_open_pinned(args,pin,cancel)?,
        None=>BlackChpokReadonlySession::blackchpok_open(args,cancel)?,
    };
    loop {
        let snapshot = BlackChpokSnapshot::blackchpok_parse(&session.blackchpok_read(cancel)?)?;
        let exhausted = session.blackchpok_exhausted();
        replies.send((snapshot, exhausted)).map_err(|_| E::Cancelled)?;
        if exhausted { return session.blackchpok_stop(cancel); }
        loop {
            if cancel.load(Ordering::Acquire) { return Err(E::Cancelled); }
            match commands.recv_timeout(std::time::Duration::from_millis(50)) {
                Ok(BlackChpokSessionCommand::Read) => break,
                Ok(BlackChpokSessionCommand::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) =>
                    return session.blackchpok_stop(cancel),
                Err(mpsc::RecvTimeoutError::Timeout) => session.blackchpok_check_alive(cancel)?,
            }
        }
    }
}

struct BlackChpokCacheJob{
    cancel:Arc<AtomicBool>,
    worker:JoinHandle<Result<crate::blackchpok_retained_cache::BlackChpokCacheObservation,E>>,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum BlackChpokServiceAction{Check,Register,Start,Stop,StartupInspect,StartupEnable,StartupDisable,StartBoth,StopBoth,Inspect}
impl BlackChpokServiceAction{
    fn blackchpok_effect(self)->bool{!matches!(self,Self::Check|Self::StartupInspect|Self::Inspect)}
}
struct BlackChpokServiceCheckJob{
    action:BlackChpokServiceAction,
    cancel:Arc<AtomicBool>,
    worker:JoinHandle<Result<Vec<u8>,E>>,
}
// A structured argument list, not a shell command. Preserve spaces in
// local paths and reject ambiguous/extra fields before any child starts.
fn blackchpok_service_check_draft(text:&str)->Result<Vec<OsString>,E>{
    if text.len()>65536||text.contains('\0'){return Err(E::Arguments);}
    let args:Vec<OsString>=text.lines().map(OsString::from).collect();
    if args.iter().any(|s|s.is_empty()||s.len()>4096){return Err(E::Arguments);}
    crate::blackchpok_readonly_client::blackchpok_service_check_expected(&args)?;
    Ok(args)
}
#[derive(Default)]
pub(crate) struct BlackChpokReviewCabinet {
    args: Option<Vec<OsString>>,
    session_pin:Option<[u8;32]>,
    session_draft:[String;11],
    session_pin_draft:String,
    session_confirmed:bool,
    session_draft_error:bool,
    service_overview:crate::blackchpok_service_observation::BlackChpokServiceOverview,
    service_check_draft:String,
    service_other_draft:String,
    service_light_selected:bool,
    service_check_confirmed:bool,
    service_check_job:Option<BlackChpokServiceCheckJob>,
    service_check_result:Option<Result<Vec<u8>,E>>,
    service_effect_attempted:bool,
    result: Option<Result<BlackChpokSnapshot, E>>,
    job: Option<BlackChpokJob>,
    cache_args:Option<Vec<OsString>>,
    direct_cache_args:Option<Vec<OsString>>,
    cache_draft:[String;4],
    cache_draft_error:bool,
    cache_job:Option<BlackChpokCacheJob>,
    cache_result:Option<Result<crate::blackchpok_retained_cache::BlackChpokCacheObservation,E>>,
    media_scan: Option<mpsc::Receiver<std::io::Result<Vec<crate::blackchpok_native_media::BlackChpokNativeVolume>>>>,
    media_result: Option<std::io::Result<Vec<crate::blackchpok_native_media::BlackChpokNativeVolume>>>,
    media_watch: Option<crate::blackchpok_media_events::BlackChpokMediaEvents>,
    media_pending: bool,
    device:crate::blackchpok_device_cabinet::BlackChpokDeviceCabinet,
}
impl BlackChpokReviewCabinet {
    pub(crate) fn blackchpok_restore_service_preferences(&mut self,
        saved:&[Option<crate::blackchpok_preferences::BlackChpokServicePreference>;2]){
        // Restore text only. Never inherit the previous confirmation,
        // launch a process or query SCM while loading preferences.
        if !self.service_check_draft.is_empty()||!self.service_other_draft.is_empty(){return;}
        if let Some(profile)=&saved[0]{self.service_check_draft=profile.draft.clone();}
        if let Some(profile)=&saved[1]{self.service_other_draft=profile.draft.clone();}
        self.service_light_selected=false;self.service_check_confirmed=false;
    }
    pub(crate) fn blackchpok_new(args: Option<Vec<OsString>>) -> Result<Self, E> {
        if let Some(args) = &args { blackchpok_validate_query(args)?; }
        let mut cabinet = Self::default();
        cabinet.args = args;
        Ok(cabinet)
    }
    fn blackchpok_configure_pinned_session(&mut self)->bool{
        if !self.session_confirmed||self.args.is_some()||self.job.is_some()
            ||self.cache_args.is_some()||self.direct_cache_args.is_some()||self.cache_job.is_some(){return false;}
        let Ok(pin)=blackchpok_review_pin(&self.session_pin_draft)else{return false;};
        let balance=self.session_draft[9..].iter().any(|s|!s.is_empty());
        let count=if balance{11}else{9};
        let args:Vec<OsString>=self.session_draft[..count].iter().map(|s|OsString::from(s.as_str())).collect();
        if blackchpok_validate_pinned_query(&args).is_err(){return false;}
        self.args=Some(args);self.session_pin=Some(pin);self.result=None;
        self.session_confirmed=false;true
    }
    fn blackchpok_start(&mut self, ctx: &egui::Context) {
        if self.service_check_job.is_some(){return;}
        if let Some(job) = &mut self.job {
            if !job.busy && job.commands.try_send(BlackChpokSessionCommand::Read).is_ok() {
                job.busy = true;
                self.result = None;
                ctx.request_repaint();
            }
            return;
        }
        let Some(args) = self.args.clone() else { return; };
        let pin=self.session_pin;
        self.result = None;
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let (commands, receive) = mpsc::sync_channel(1);
        let (send, replies) = mpsc::channel();
        match std::thread::Builder::new().name("blackchpok_review_session".into())
            .spawn(move || blackchpok_session_worker(&args,pin, &flag, receive, send)) {
            Ok(worker) => self.job = Some(BlackChpokJob { cancel, commands, replies, worker, busy: true, closing: false }),
            Err(_) => self.result = Some(Err(E::Launch)),
        }
        ctx.request_repaint();
    }
    pub(crate) fn blackchpok_configure_cache(&mut self,args:Vec<OsString>)->bool{
        if self.args.is_some()||self.job.is_some()||self.cache_job.is_some()||self.direct_cache_args.is_some()
            ||crate::blackchpok_retained_cache::blackchpok_validate_cache_query(&args).is_err(){return false;}
        self.cache_args=Some(args);self.cache_result=None;true
    }
    fn blackchpok_configure_direct_cache(&mut self,args:Vec<OsString>)->bool{
        if self.args.is_some()||self.job.is_some()||self.cache_job.is_some()||self.cache_args.is_some()
            ||crate::blackchpok_retained_cache::blackchpok_validate_direct_cache(&args).is_err(){return false;}
        self.direct_cache_args=Some(args);self.cache_result=None;true
    }
    fn blackchpok_start_cache(&mut self,ctx:&egui::Context){
        if self.cache_job.is_some()||self.service_check_job.is_some(){return;}
        let direct=self.direct_cache_args.is_some();
        let Some(args)=self.direct_cache_args.clone().or_else(||self.cache_args.clone())else{return;};
        self.cache_result=None;
        let cancel=Arc::new(AtomicBool::new(false));let flag=cancel.clone();let ctx=ctx.clone();
        match std::thread::Builder::new().name("blackchpok_cache_review".into()).spawn(move||{
            let result=if direct{crate::blackchpok_retained_cache::blackchpok_direct_cache_observation(&args,Some(&flag))}
                else{crate::blackchpok_retained_cache::blackchpok_cache_observation(&args,Some(&flag))};
            ctx.request_repaint();result
        }){
            Ok(worker)=>self.cache_job=Some(BlackChpokCacheJob{cancel,worker}),
            Err(_)=>self.cache_result=Some(Err(E::Launch)),
        }
    }
    pub(crate) fn blackchpok_configure_device(&mut self,args:Vec<OsString>)->bool{self.device.blackchpok_configure(args)}
    pub(crate) fn blackchpok_configure_device_setup(&mut self,args:Vec<OsString>)->bool{self.device.blackchpok_configure_setup(args)}
    pub(crate) fn blackchpok_cancel_device(&mut self){self.device.blackchpok_cancel();}
    fn blackchpok_start_service_check(&mut self,ctx:&egui::Context){
        self.blackchpok_service_action(ctx,BlackChpokServiceAction::Check);
    }
    fn blackchpok_service_action(&mut self,ctx:&egui::Context,action:BlackChpokServiceAction){
        if action.blackchpok_effect()&&!cfg!(windows){return;}
        if self.service_check_job.is_some()||self.job.is_some()||self.cache_job.is_some()
            ||self.device.blackchpok_shutdown_busy()||!self.service_check_confirmed{return;}
        self.service_check_confirmed=false;
        self.service_check_result=None;
        self.service_effect_attempted=action.blackchpok_effect();
        let args=match blackchpok_service_check_draft(&self.service_check_draft){
            Ok(args)=>args,Err(e)=>{self.service_check_result=Some(Err(e));return;}
        };
        if cfg!(windows)&&(args.len()==16)!=self.service_light_selected{
            self.service_check_result=Some(Err(E::Arguments));return;
        }
        let pair=if matches!(action,BlackChpokServiceAction::StartBoth|BlackChpokServiceAction::StopBoth){
            let other=match blackchpok_service_check_draft(&self.service_other_draft){
                Ok(args)=>args,Err(e)=>{self.service_check_result=Some(Err(e));return;}
            };
            if args.len()==other.len(){self.service_check_result=Some(Err(E::Arguments));return;}
            Some(other)
        }else{None};
        let cancel=Arc::new(AtomicBool::new(false));let flag=cancel.clone();let ctx=ctx.clone();
        match std::thread::Builder::new().name("blackchpok_service_check".into()).spawn(move||{
            use crate::blackchpok_readonly_client as client;
            let result=match action{
                BlackChpokServiceAction::Check=>client::blackchpok_service_check(&args,&flag),
                BlackChpokServiceAction::Register=>crate::blackchpok_service_observation::blackchpok_register_offline_service(&args,&flag),
                BlackChpokServiceAction::Start=>crate::blackchpok_service_observation::blackchpok_ensure_service(&args,true,&flag),
                BlackChpokServiceAction::Stop=>crate::blackchpok_service_observation::blackchpok_ensure_service(&args,false,&flag),
                BlackChpokServiceAction::Inspect=>crate::blackchpok_service_observation::blackchpok_inspect_registered_service(&args,&flag),
                BlackChpokServiceAction::StartupInspect=>crate::blackchpok_service_observation::blackchpok_service_startup(&args,None,&flag),
                BlackChpokServiceAction::StartupEnable=>crate::blackchpok_service_observation::blackchpok_service_startup(&args,Some(true),&flag),
                BlackChpokServiceAction::StartupDisable=>crate::blackchpok_service_observation::blackchpok_service_startup(&args,Some(false),&flag),
                BlackChpokServiceAction::StartBoth|BlackChpokServiceAction::StopBoth=>{
                    let other=pair.as_ref().ok_or(E::Arguments)?;
                    let (chain,light)=if args.len()==14{(&args,other)}else{(other,&args)};
                    crate::blackchpok_service_observation::blackchpok_ensure_service_pair(chain,light,
                        action==BlackChpokServiceAction::StartBoth,&flag)
                }

            };
            ctx.request_repaint();result
        }){
            Ok(worker)=>self.service_check_job=Some(BlackChpokServiceCheckJob{action,cancel,worker}),
            Err(_)=>self.service_check_result=Some(Err(E::Launch)),
        }
    }
    fn blackchpok_show_service_check(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage,
        saved:&mut [Option<crate::blackchpok_preferences::BlackChpokServicePreference>;2]){
        let tr=|key:&str|language.blackchpok_text(key);
        ui.collapsing(tr("blackchpok_service_check_title"),|ui|{
            ui.label(tr("blackchpok_service_check_notice"));
            ui.collapsing(tr("blackchpok_service_check_format"),|ui|{
                ui.monospace("SHA256\nEXE\nsegmented-offline\nCONFIG\nCONFIG_SHA384\nSEGMENT_ROOT\nANCHOR_ROOT\nBUDGET\nRESERVE\nREVISION\nHEIGHT\nFLOOR_SHA384\nSEGMENT_SHA384\nconfirm-segmented-offline");
                ui.separator();
                ui.monospace("SHA256\nEXE\nretained-offline\nCONFIG\nCONFIG_SHA384\nARCHIVE\nANCHOR\nHEIGHT\nFLOOR_SHA384\nNATIVE_ROOT\nNATIVE_PROFILE\nREVISION\nHOST_ROOT\nHOST_PROFILE\nCACHE\nconfirm-retained-offline");
            });
            let idle=self.service_check_job.is_none();
            if cfg!(windows){
                let mut light=self.service_light_selected;
                ui.add_enabled_ui(idle,|ui|ui.horizontal(|ui|{
                    ui.selectable_value(&mut light,false,"BlackChpok Chain");
                    ui.selectable_value(&mut light,true,"BlackChpok Light Node");
                }));
                if light!=self.service_light_selected{
                    std::mem::swap(&mut self.service_check_draft,&mut self.service_other_draft);
                    self.service_light_selected=light;
                    self.service_check_confirmed=false;self.service_check_result=None;
                }
            }
            if ui.add_enabled(idle,egui::TextEdit::multiline(&mut self.service_check_draft)
                .char_limit(65536).desired_rows(5).desired_width(f32::INFINITY)).changed(){
                self.service_check_confirmed=false;self.service_check_result=None;
            }
            if cfg!(windows){
                let index=usize::from(self.service_light_selected);
                let candidate=crate::blackchpok_preferences::BlackChpokServicePreference::blackchpok_new(
                    &self.service_check_draft,self.service_light_selected);
                ui.horizontal_wrapped(|ui|{
                    let can_save=candidate.is_some()&&candidate!=saved[index];
                    if ui.add_enabled(idle&&can_save,egui::Button::new(tr("blackchpok_service_remember"))).clicked(){
                        saved[index]=candidate;
                    }
                    if ui.add_enabled(idle&&saved[index].is_some(),egui::Button::new(tr("blackchpok_service_forget"))).clicked(){
                        saved[index]=None;
                    }
                });
                ui.weak(tr("blackchpok_service_remember_notice"));
            }
            ui.add_enabled(idle,egui::Checkbox::new(&mut self.service_check_confirmed,tr("blackchpok_review_local_confirm")));
            if ui.add_enabled(idle&&self.job.is_none()&&self.cache_job.is_none()
                &&!self.device.blackchpok_shutdown_busy()&&self.service_check_confirmed,
                egui::Button::new(tr("blackchpok_service_check_run"))).clicked(){self.blackchpok_start_service_check(ui.ctx());}
            if cfg!(windows){
                if ui.add_enabled(idle&&self.job.is_none()&&self.cache_job.is_none()
                    &&!self.device.blackchpok_shutdown_busy()&&self.service_check_confirmed,
                    egui::Button::new(tr("blackchpok_service_exact_status"))).clicked(){
                    self.blackchpok_service_action(ui.ctx(),BlackChpokServiceAction::Inspect);
                }
                ui.weak(tr("blackchpok_service_start_notice"));
                ui.weak(tr("blackchpok_service_register_notice"));
                if ui.add_enabled(idle&&self.job.is_none()&&self.cache_job.is_none()
                    &&!self.device.blackchpok_shutdown_busy()&&self.service_check_confirmed,
                    egui::Button::new(tr("blackchpok_service_register_run"))).clicked(){
                    self.blackchpok_service_action(ui.ctx(),BlackChpokServiceAction::Register);
                }
                ui.horizontal_wrapped(|ui|{
                    let enabled=idle&&self.job.is_none()&&self.cache_job.is_none()
                        &&!self.device.blackchpok_shutdown_busy()&&self.service_check_confirmed;
                    if ui.add_enabled(enabled,egui::Button::new(tr("blackchpok_service_start_run"))).clicked(){
                        self.blackchpok_service_action(ui.ctx(),BlackChpokServiceAction::Start);
                    }
                    if ui.add_enabled(enabled&&self.service_check_job.is_none(),egui::Button::new(tr("blackchpok_service_stop_run"))).clicked(){
                        self.blackchpok_service_action(ui.ctx(),BlackChpokServiceAction::Stop);
                    }
                });
                ui.weak(tr("blackchpok_service_pair_notice"));
                ui.horizontal_wrapped(|ui|{
                    let pair_ready=blackchpok_service_check_draft(&self.service_check_draft).ok()
                        .zip(blackchpok_service_check_draft(&self.service_other_draft).ok())
                        .is_some_and(|(a,b)|a.len()!=b.len());
                    let enabled=pair_ready&&self.service_check_job.is_none()&&self.job.is_none()&&self.cache_job.is_none()
                        &&!self.device.blackchpok_shutdown_busy()&&self.service_check_confirmed;
                    if ui.add_enabled(enabled,egui::Button::new(tr("blackchpok_service_pair_start"))).clicked(){
                        self.blackchpok_service_action(ui.ctx(),BlackChpokServiceAction::StartBoth);
                    }
                    if ui.add_enabled(enabled&&self.service_check_job.is_none(),egui::Button::new(tr("blackchpok_service_pair_stop"))).clicked(){
                        self.blackchpok_service_action(ui.ctx(),BlackChpokServiceAction::StopBoth);
                    }
                });
                ui.weak(tr("blackchpok_service_startup_notice"));
                ui.horizontal_wrapped(|ui|{
                    for (action,key) in [
                        (BlackChpokServiceAction::StartupInspect,"blackchpok_service_startup_inspect"),
                        (BlackChpokServiceAction::StartupEnable,"blackchpok_service_startup_enable"),
                        (BlackChpokServiceAction::StartupDisable,"blackchpok_service_startup_disable"),
                    ]{
                        if ui.add_enabled(self.service_check_job.is_none()&&self.job.is_none()&&self.cache_job.is_none()
                            &&!self.device.blackchpok_shutdown_busy()&&self.service_check_confirmed,
                            egui::Button::new(tr(key))).clicked(){self.blackchpok_service_action(ui.ctx(),action);}
                    }
                });
            }
            if let Some(job)=&self.service_check_job{
                ui.spinner();
                if !job.action.blackchpok_effect()&&ui.button(tr("blackchpok_review_cancel")).clicked(){job.cancel.store(true,Ordering::Release);}
                if job.action.blackchpok_effect(){ui.weak(tr("blackchpok_service_control_pending"));}
            }
            match &self.service_check_result{
                Some(Ok(bytes))=>{
                    ui.label(tr(if bytes.starts_with(b"BLACKCHPOK_SERVICE_PAIR_V1\n"){
                        "blackchpok_service_pair_result"
                    }else if bytes.starts_with(b"BLACKCHPOK_SERVICE_STATE_V1 "){
                        "blackchpok_service_exact_status_result"
                    }else if bytes.starts_with(b"BLACKCHPOK_SERVICE_START_V1 "){
                        "blackchpok_service_start_requested"
                    }else if bytes.starts_with(b"BLACKCHPOK_SERVICE_STOP_V1 "){
                        "blackchpok_service_stop_requested"
                    }else if bytes.starts_with(b"BLACKCHPOK_SERVICE_REGISTER_V1 "){
                        "blackchpok_service_register_done"
                    }else if bytes.starts_with(b"BLACKCHPOK_SERVICE_STARTUP_V1 "){
                        if bytes.ends_with(b" automatic\n"){"blackchpok_service_startup_automatic"}else{"blackchpok_service_startup_manual"}
                    }else{"blackchpok_service_check_pass"}));
                    if let Ok(text)=std::str::from_utf8(bytes){ui.add(egui::Label::new(text.trim_end()).selectable(true));}
                }
                Some(Err(error))=>{
                    let key=match error{E::Cancelled=>"blackchpok_review_cancelled",E::Timeout=>"blackchpok_service_check_timeout",
                        E::Arguments=>"blackchpok_review_invalid",_=>"blackchpok_review_refused"};
                    ui.label(tr(key));
                    if self.service_effect_attempted{ui.weak(tr("blackchpok_service_control_uncertain"));}
                }
                None=>{}
            }
        });
    }
    pub(crate) fn blackchpok_shutdown_busy(&self)->bool{
        self.job.is_some()||self.cache_job.is_some()||self.service_check_job.is_some()||self.device.blackchpok_shutdown_busy()
    }
    pub(crate) fn blackchpok_begin_shutdown(&mut self){
        self.blackchpok_cancel_device();
        self.blackchpok_close_review();
        // Read-only media scans have no authority; cease automatic scans.
        self.media_watch=None;self.media_pending=false;
    }
    // Closing the cabinet must not keep a hidden Light Node lease.
    // Idle sessions stop via the acknowledged protocol; active requests
    // are cancelled. An already closing worker is never restarted.
    pub(crate) fn blackchpok_close_review(&mut self) {
        self.service_check_confirmed=false;
        if let Some(job)=&self.service_check_job{if !job.action.blackchpok_effect(){job.cancel.store(true,Ordering::Release);}}
        if let Some(job)=&self.cache_job{job.cancel.store(true,Ordering::Release);}
        if let Some(job) = &mut self.job {
            if job.closing { return; }
            job.closing = true;
            if job.busy || job.commands.try_send(BlackChpokSessionCommand::Stop).is_err() {
                job.cancel.store(true, Ordering::Release);
            }
            job.busy = true;
        }
    }
    pub(crate) fn blackchpok_poll(&mut self, ctx: &egui::Context) {
        self.device.blackchpok_poll(ctx);
        self.service_overview.blackchpok_poll(ctx);
        if self.service_check_job.as_ref().is_some_and(|job|job.worker.is_finished()){
            let job=self.service_check_job.take().unwrap();
            let result=job.worker.join().unwrap_or(Err(E::Output));
            self.service_check_result=Some(if !job.action.blackchpok_effect()&&job.cancel.load(Ordering::Acquire){Err(E::Cancelled)}else{result});
            if job.action.blackchpok_effect(){self.service_overview.blackchpok_refresh(ctx);}
        }else if self.service_check_job.is_some(){ctx.request_repaint_after(std::time::Duration::from_millis(100));}
        if self.cache_job.as_ref().is_some_and(|job|job.worker.is_finished()){
            let job=self.cache_job.take().unwrap();
            let outcome=job.worker.join().unwrap_or(Err(E::Output));
            self.cache_result=Some(if job.cancel.load(Ordering::Acquire){Err(E::Cancelled)}else{outcome});
        }else if self.cache_job.is_some(){ctx.request_repaint_after(std::time::Duration::from_millis(100));}
        if let Some(job) = &mut self.job {
            while let Ok((snapshot, closing)) = job.replies.try_recv() {
                if !job.cancel.load(Ordering::Acquire) {
                    self.result = Some(Ok(snapshot));
                }
                // The last accepted snapshot cannot authorize a new command
                // while the worker is completing the reserved stop.
                job.closing |= closing;
                job.busy = job.closing || job.cancel.load(Ordering::Acquire);
            }
            // Cancellation wins over queued replies, including a reply
            // produced just before the user cancelled or closed the cabinet.
            if job.cancel.load(Ordering::Acquire) {
                job.busy = true;
                self.result = Some(Err(E::Cancelled));
            }
            if !job.worker.is_finished() {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            let job = self.job.take().expect("active worker");
            let outcome = job.worker.join().unwrap_or(Err(E::Output));
            // A last response may arrive between the first drain and join.
            if job.cancel.load(Ordering::Acquire) {
                self.result = Some(Err(E::Cancelled));
            } else {
                while let Ok((snapshot, _)) = job.replies.try_recv() { self.result = Some(Ok(snapshot)); }
                if let Err(error) = outcome { self.result = Some(Err(error)); }
            }
        }
    }
    pub(crate) fn blackchpok_show(&mut self, ui: &mut egui::Ui, language: &BlackChpokLanguage,
        saved:&mut [Option<crate::blackchpok_preferences::BlackChpokServicePreference>;2]) {
        let tr = |key: &str| language.blackchpok_text(key);
        ui.label(tr("blackchpok_review_notice"));
        self.service_overview.blackchpok_show(ui,language);
        self.blackchpok_show_service_check(ui,language,saved);
        // Do not launch another cabinet/maintenance operation while a
        // service check or lifecycle request owns the local admission path.
        if self.service_check_job.is_some(){return;}
        ui.separator();
        ui.collapsing(tr("blackchpok_device_title"), |ui| {
            ui.label(tr("blackchpok_device_observation_only"));
            let mut watching=self.media_watch.is_some();
            if ui.checkbox(&mut watching,tr("blackchpok_device_watch")).changed(){
                if watching{
                    match crate::blackchpok_media_events::BlackChpokMediaEvents::blackchpok_open(){
                        Ok(watch)=>{self.media_watch=Some(watch);self.media_pending=true;}
                        Err(error)=>self.media_result=Some(Err(error)),
                    }
                }else{
                    self.media_watch=None;
                    self.media_pending=false;
                }
            }
            if let Some(watch)=&mut self.media_watch{
                match watch.blackchpok_take(){
                    Ok(true)=>{self.media_pending=true;self.media_result=None;self.device.blackchpok_media_changed();}
                    Ok(false)=>{},
                    Err(error)=>{self.media_watch=None;self.media_result=Some(Err(error));}
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            }
            if ui.add_enabled(self.media_scan.is_none(),egui::Button::new(tr("blackchpok_device_scan"))).clicked(){
                self.media_pending=true;
            }
            if self.media_pending&&self.media_scan.is_none(){
                self.media_pending=false;
                self.media_result=None;
                let (send,receive)=mpsc::sync_channel(1);
                let ctx=ui.ctx().clone();
                match std::thread::Builder::new().name("blackchpok_media_scan".into()).spawn(move||{
                    let _=send.send(crate::blackchpok_native_media::blackchpok_scan());
                    ctx.request_repaint();
                }){
                    Ok(_)=>self.media_scan=Some(receive),
                    Err(error)=>self.media_result=Some(Err(error)),
                }
            }
            let received=self.media_scan.as_ref().map(|r|r.try_recv());
            match received{
                Some(Ok(result))=>{self.media_scan=None;if !self.media_pending{self.media_result=Some(result);}else{ui.ctx().request_repaint();}}
                Some(Err(mpsc::TryRecvError::Disconnected))=>{
                    self.media_scan=None;self.media_result=Some(Err(std::io::ErrorKind::Other.into()));
                }
                _=>{}
            }
            if self.media_scan.is_some(){ui.spinner();}
            if let Some(result)=&self.media_result{
                match result{
                    Ok(volumes) if volumes.is_empty()=>{ui.label(tr("blackchpok_device_none"));}
                    Ok(volumes)=>for v in volumes{
                        ui.horizontal_wrapped(|ui|{
                            ui.label(v.blackchpok_mount().display().to_string());
                            ui.label(format!("{}: {} MiB",tr("blackchpok_device_free"),v.blackchpok_available()/1_048_576));
                        });
                    },
                    Err(_)=>{ui.label(tr("blackchpok_device_unavailable"));}
                }
            }
        });
        self.device.blackchpok_show(ui,language);
        ui.separator();
        if self.args.is_none()&&self.cache_args.is_none()&&self.direct_cache_args.is_none(){
            ui.heading(tr("blackchpok_review_direct_cache_title"));
            ui.label(tr("blackchpok_review_direct_cache_notice"));
            for (i,key) in ["blackchpok_review_cache_folder","blackchpok_explorer_genesis","blackchpok_review_height","blackchpok_review_snapshot_pin"].into_iter().enumerate(){
                ui.label(tr(key));
                let limit=[4096,96,20,96][i];
                if ui.add(egui::TextEdit::singleline(&mut self.cache_draft[i]).char_limit(limit).desired_width(f32::INFINITY)).changed(){
                    self.cache_draft_error=false;
                }
            }
            if ui.button(tr("blackchpok_review_refresh")).clicked(){
                let args=self.cache_draft.iter().map(|s|OsString::from(s.as_str())).collect();
                self.cache_draft_error=!self.blackchpok_configure_direct_cache(args);
                if !self.cache_draft_error{self.blackchpok_start_cache(ui.ctx());}
            }
            if self.cache_draft_error{ui.label(tr("blackchpok_review_refused"));}
            if self.direct_cache_args.is_some(){return;}
            ui.separator();
            ui.collapsing(tr("blackchpok_review_local_session_setup"),|ui|{
                ui.label(tr("blackchpok_review_local_session_notice"));
                let keys=["blackchpok_review_local_exe","blackchpok_review_local_config","blackchpok_explorer_genesis",
                    "blackchpok_review_local_archive","blackchpok_review_local_anchor","blackchpok_review_height",
                    "blackchpok_review_block","blackchpok_review_state","blackchpok_review_record",
                    "blackchpok_review_local_asset","blackchpok_review_local_account"];
                let limits=[4096,4096,96,4096,4096,20,96,96,96,86,64];
                for (i,key) in keys.into_iter().enumerate(){
                    ui.label(tr(key));
                    if ui.add(egui::TextEdit::singleline(&mut self.session_draft[i]).char_limit(limits[i]).desired_width(f32::INFINITY)).changed(){
                        self.session_confirmed=false;self.session_draft_error=false;
                    }
                }
                ui.label(tr("blackchpok_review_local_exe_pin"));
                if ui.add(egui::TextEdit::singleline(&mut self.session_pin_draft).char_limit(64).desired_width(f32::INFINITY)).changed(){
                    self.session_confirmed=false;self.session_draft_error=false;
                }
                ui.checkbox(&mut self.session_confirmed,tr("blackchpok_review_local_confirm"));
                if ui.add_enabled(self.session_confirmed,egui::Button::new(tr("blackchpok_review_refresh"))).clicked(){
                    self.session_draft_error=!self.blackchpok_configure_pinned_session();
                    if !self.session_draft_error{self.blackchpok_start(ui.ctx());}
                }
                if self.session_draft_error{ui.label(tr("blackchpok_review_invalid"));}
            });
            return;
        }
        if self.cache_args.is_some()||self.direct_cache_args.is_some(){
            let direct=self.direct_cache_args.is_some();
            ui.label(tr(if direct{"blackchpok_review_direct_cache_notice"}else{"blackchpok_review_cache_notice"}));
            if direct{
                for (key,value) in ["blackchpok_review_cache_folder","blackchpok_explorer_genesis","blackchpok_review_height","blackchpok_review_snapshot_pin"]
                    .into_iter().zip(self.direct_cache_args.as_ref().unwrap()){
                    ui.label(tr(key));ui.add(egui::Label::new(value.to_string_lossy().into_owned()).selectable(true));
                }
                if ui.add_enabled(self.cache_job.is_none(),egui::Button::new(tr("blackchpok_review_change_cache"))).clicked(){
                    self.direct_cache_args=None;self.cache_result=None;self.cache_draft_error=false;return;
                }
            }
            if ui.add_enabled(self.cache_job.is_none(),egui::Button::new(tr("blackchpok_review_refresh"))).clicked(){
                self.blackchpok_start_cache(ui.ctx());
            }
            if let Some(job)=&self.cache_job{
                ui.spinner();
                if ui.button(tr("blackchpok_review_cancel")).clicked(){job.cancel.store(true,Ordering::Release);}
            }
            match &self.cache_result{
                Some(Ok(observation))=>{
                    let snapshot=&observation.projection;
                    ui.label(egui::RichText::new(tr("blackchpok_review_cache_match")).strong());
                    ui.horizontal_wrapped(|ui|{
                        ui.label(tr("blackchpok_review_height"));ui.heading(snapshot.height.as_str());
                    });
                    // Reuse exact integer display and the Explorer's existing
                    // localized vocabulary. This is a retained observation,
                    // never a claim of current supply or wallet authority.
                    ui.label(tr("blackchpok_explorer_review_notice"));
                    for (key,units) in [
                        "blackchpok_explorer_maximum","blackchpok_explorer_issued",
                        "blackchpok_explorer_burned","blackchpok_explorer_circulating",
                    ].into_iter().zip(snapshot.units){
                        ui.label(tr(key));
                        if let Ok(amount)=blackchpok_amount(&units.to_string(),usize::from(snapshot.decimals)){
                            ui.add(egui::Label::new(format!("{amount} CHPOK")).selectable(true));
                        }
                    }
                    ui.collapsing(tr("blackchpok_explorer_identity"),|ui|{
                        for (key,digest) in [
                            ("blackchpok_explorer_genesis",&snapshot.genesis),
                            ("blackchpok_review_block",&snapshot.digests[0]),
                            ("blackchpok_review_state",&snapshot.digests[1]),
                            ("blackchpok_review_record",&snapshot.digests[2]),
                        ]{
                            ui.label(tr(key));
                            ui.add(egui::Label::new(egui::RichText::new(digest.as_str()).monospace().small()).selectable(true));
                        }
                    });
                    ui.collapsing(tr("blackchpok_review_raw_snapshot"),|ui|{
                        // Exact retained JSON remains available as inert selectable text.
                        if let Ok(text)=std::str::from_utf8(&observation.bytes){ui.add(egui::Label::new(text).selectable(true));}
                    });
                }
                Some(Err(E::Cancelled))=>{ui.label(tr("blackchpok_review_cancelled"));}
                Some(Err(_))=>{ui.label(tr("blackchpok_review_refused"));}
                None=>{}
            }
            return;
        }
        if self.args.is_none() { ui.label(tr("blackchpok_review_unconfigured")); return; }
        if self.session_pin.is_some(){
            ui.label(tr("blackchpok_review_local_session_notice"));
            if let Some(args)=&self.args{
                for (key,value) in ["blackchpok_review_local_exe","blackchpok_review_local_config","blackchpok_explorer_genesis",
                    "blackchpok_review_local_archive","blackchpok_review_local_anchor","blackchpok_review_height",
                    "blackchpok_review_block","blackchpok_review_state","blackchpok_review_record",
                    "blackchpok_review_local_asset","blackchpok_review_local_account"].into_iter().zip(args){
                    ui.label(tr(key));ui.add(egui::Label::new(value.to_string_lossy().into_owned()).selectable(true));
                }
            }
            if ui.add_enabled(self.job.is_none(),egui::Button::new(tr("blackchpok_review_change_cache"))).clicked(){
                self.args=None;self.session_pin=None;self.result=None;self.session_confirmed=false;return;
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(self.job.as_ref().is_none_or(|job| !job.busy), egui::Button::new(tr("blackchpok_review_refresh"))).clicked() {
                self.blackchpok_start(ui.ctx());
            }
            if let Some(job) = &mut self.job {
                if job.busy {
                    if ui.button(tr("blackchpok_review_cancel")).clicked() { job.cancel.store(true, Ordering::Release); }
                } else if ui.button(tr("blackchpok_review_stop_session")).clicked()
                    && job.commands.try_send(BlackChpokSessionCommand::Stop).is_ok() {
                    job.closing = true;
                    job.busy = true;
                }
            }
        });
        ui.separator();
        if self.job.as_ref().is_some_and(|job| job.busy) {
            ui.horizontal(|ui| { ui.spinner(); ui.label(tr("blackchpok_review_running")); });
            return;
        }
        if self.job.is_some() { ui.label(tr("blackchpok_review_session_active")); }
        match &self.result {
            None => { ui.label(tr("blackchpok_review_idle")); }
            Some(Err(error)) => {
                let key = match error {
                    E::Arguments | E::Output => "blackchpok_review_invalid",
                    E::Launch => "blackchpok_review_launch_failed",
                    E::Timeout => "blackchpok_review_timeout",
                    E::Scope => "blackchpok_review_scope",
                    E::Cancelled => "blackchpok_review_cancelled",
                    E::Role(6) => "blackchpok_review_busy",
                    E::Role(7) => "blackchpok_review_unavailable",
                    E::Role(_) => "blackchpok_review_refused",
                };
                ui.label(tr(key));
            }
            Some(Ok(snapshot)) => {
                ui.label(egui::RichText::new(tr("blackchpok_review_verified")).strong());
                ui.horizontal_wrapped(|ui| { ui.label(tr("blackchpok_review_height")); ui.heading(snapshot.height.as_str()); });
                for (key, digest) in ["blackchpok_review_block", "blackchpok_review_state", "blackchpok_review_record"]
                    .into_iter().zip(&snapshot.digests) {
                    ui.label(tr(key));
                    ui.label(egui::RichText::new(digest.as_str()).monospace().small());
                }
                match &snapshot.balance {
                    BlackChpokBalance::NotRequested => { ui.label(tr("blackchpok_review_no_balance")); }
                    BlackChpokBalance::Unknown => { ui.label(tr("blackchpok_review_unknown_asset")); }
                    BlackChpokBalance::Known(amount, symbol) => {
                        ui.label(tr("blackchpok_review_balance"));
                        ui.heading(format!("{amount} {symbol}"));
                    }
                }
            }
        }
    }
}
impl Drop for BlackChpokReviewCabinet {
    fn drop(&mut self) {
        if let Some(job)=self.cache_job.take(){job.cancel.store(true,Ordering::Release);let _=job.worker.join();}
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Release);
            let _ = job.worker.join();
        }
    }
}
#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    #[test]
    fn blackchpok_cabinet_exact_units_and_unknown() {
        assert_eq!(blackchpok_amount("30", 2).unwrap(), "0.30");
        assert_eq!(blackchpok_amount("0", 8).unwrap(), "0.00000000");
        assert_eq!(blackchpok_amount("100", 2).unwrap(), "1.00");
        assert!(blackchpok_amount("1", 39).is_err());
        assert!(blackchpok_amount("1e2", 2).is_err());
        let head = format!("BLACKCHPOK_REVIEW_HEAD_V1 2 {} {} {}\n", "11".repeat(48), "22".repeat(48), "33".repeat(48));
        let unknown = BlackChpokSnapshot::blackchpok_parse((head.clone() + "BLACKCHPOK_REVIEW_BALANCE_V1 unknown\n").as_bytes()).unwrap();
        assert_eq!(unknown.balance, BlackChpokBalance::Unknown);
        let exact = BlackChpokSnapshot::blackchpok_parse((head + "BLACKCHPOK_REVIEW_BALANCE_V1 70 TEST 2 100 100 0 0\n").as_bytes()).unwrap();
        assert_eq!(exact.balance, BlackChpokBalance::Known("0.70".into(), "TEST".into()));
    }
    #[test]
    fn blackchpok_service_check_draft_preserves_paths_and_rejects_commands(){
        let root=std::env::temp_dir().canonicalize().unwrap();
        let exe=root.join(if cfg!(windows){"blackchpok_chain.exe"}else{"blackchpok_chain"});
        let text=format!("{}\n{}\nsegmented-offline\n{}\n{}\n{}\n{}\n100\n10\n0\n0\n{}\n{}\nconfirm-segmented-offline\n",
            "11".repeat(32),exe.display(),root.join("config with spaces").display(),"22".repeat(48),
            root.join("archive").display(),root.join("anchor").display(),"33".repeat(48),"44".repeat(48));
        let args=blackchpok_service_check_draft(&text).unwrap();
        assert_eq!(std::path::Path::new(&args[3]),root.join("config with spaces"));
        assert!(blackchpok_service_check_draft(&(text.clone()+"recover-target\n")).is_err());
        assert!(blackchpok_service_check_draft(&text.replace("segmented-offline","service")).is_err());
        assert!(blackchpok_service_check_draft(&text.replace("100\n","100; echo unsafe\n")).is_err());
        let mut cabinet=BlackChpokReviewCabinet::default();
        cabinet.service_check_draft=text;
        let ctx=egui::Context::default();
        cabinet.blackchpok_start_service_check(&ctx);
        assert!(cabinet.service_check_job.is_none());
        let cancel=Arc::new(AtomicBool::new(false));
        let worker=std::thread::spawn(||Ok(b"BLACKCHPOK_SERVICE_CHECK_V1 chain retained-only\n".to_vec()));
        cabinet.service_check_job=Some(BlackChpokServiceCheckJob{action:BlackChpokServiceAction::Check,cancel:cancel.clone(),worker});
        cabinet.blackchpok_close_review();
        assert!(cancel.load(Ordering::Acquire)&&cabinet.blackchpok_shutdown_busy());
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(5);
        while cabinet.service_check_job.is_some(){
            assert!(std::time::Instant::now()<deadline);
            cabinet.blackchpok_poll(&ctx);std::thread::yield_now();
        }
        assert_eq!(cabinet.service_check_result,Some(Err(E::Cancelled)));
    }
    #[test]
    fn blackchpok_cabinet_close_fences_hidden_session() {
        for busy in [false,true] {
            let (commands, receive) = mpsc::sync_channel(1);
            let (_send, replies) = mpsc::channel();
            let cancel = Arc::new(AtomicBool::new(false));
            let worker = std::thread::spawn(|| Ok(()));
            let mut cabinet = BlackChpokReviewCabinet::default();
            cabinet.job = Some(BlackChpokJob{cancel:cancel.clone(),commands,replies,worker,busy,closing:false});
            cabinet.blackchpok_close_review();
            cabinet.blackchpok_close_review();
            assert!(cabinet.job.as_ref().unwrap().busy && cabinet.job.as_ref().unwrap().closing);
            assert_eq!(cancel.load(Ordering::Acquire),busy);
            if busy { assert!(matches!(receive.try_recv(),Err(mpsc::TryRecvError::Empty))); }
            else { assert!(matches!(receive.try_recv(),Ok(BlackChpokSessionCommand::Stop))); }
            assert!(matches!(receive.try_recv(),Err(mpsc::TryRecvError::Empty)));
            cabinet.blackchpok_start(&egui::Context::default());
            assert!(matches!(receive.try_recv(),Err(mpsc::TryRecvError::Empty)));
        }
    }
    #[test]
    fn blackchpok_cabinet_cancel_wins_over_late_success() {
        let (commands, _receive) = mpsc::sync_channel(1);
        let (send, replies) = mpsc::channel();
        let (release, finish) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            finish.recv().unwrap();
            send.send((BlackChpokSnapshot {
                height: "2".into(), digests: ["a".into(), "b".into(), "c".into()],
                balance: BlackChpokBalance::NotRequested,
            }, false)).unwrap();
            Ok(())
        });
        let cancel = Arc::new(AtomicBool::new(true));
        let mut cabinet = BlackChpokReviewCabinet::default();
        cabinet.job = Some(BlackChpokJob {
            cancel, commands, replies, worker, busy: true, closing: false,
        });
        let ctx = egui::Context::default();
        cabinet.blackchpok_poll(&ctx);
        assert!(matches!(&cabinet.result, Some(Err(E::Cancelled))));
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while cabinet.job.as_ref().is_some_and(|job| !job.worker.is_finished()) {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        cabinet.blackchpok_poll(&ctx);
        assert!(cabinet.job.is_none());
        assert!(matches!(&cabinet.result, Some(Err(E::Cancelled))));
    }
    #[test]
    fn blackchpok_cabinet_requires_explicit_pinned_session_configuration(){
        let root=std::env::temp_dir().canonicalize().unwrap();
        let mut cabinet=BlackChpokReviewCabinet::default();
        cabinet.session_draft=[
            root.join(if cfg!(windows){"blackchpok_light_node.exe"}else{"blackchpok_light_node"}).display().to_string(),
            root.join("config").display().to_string(),"11".repeat(48),root.join("archive").display().to_string(),
            root.join("anchor").display().to_string(),"0".into(),"22".repeat(48),"33".repeat(48),"44".repeat(48),
            String::new(),String::new()];
        cabinet.session_pin_draft="55".repeat(32);
        assert!(!cabinet.blackchpok_configure_pinned_session());
        cabinet.session_confirmed=true;cabinet.session_draft[9]="native".into();
        assert!(!cabinet.blackchpok_configure_pinned_session());
        cabinet.session_draft[10]="01".repeat(32);
        assert!(cabinet.blackchpok_configure_pinned_session());
        assert_eq!(cabinet.args.as_ref().unwrap().len(),11);
        assert_eq!(cabinet.session_pin,Some([0x55;32]));
        assert!(!cabinet.session_confirmed&&cabinet.job.is_none());
        assert!(!cabinet.blackchpok_configure_pinned_session());
        let mut chain=BlackChpokReviewCabinet::default();
        chain.session_draft=cabinet.session_draft.clone();
        chain.session_draft[0]=root.join(if cfg!(windows){"blackchpok_chain.exe"}else{"blackchpok_chain"}).display().to_string();
        chain.session_pin_draft=cabinet.session_pin_draft.clone();
        chain.session_confirmed=true;
        assert!(!chain.blackchpok_configure_pinned_session());
        chain.session_draft[9].clear();chain.session_draft[10].clear();
        assert!(chain.blackchpok_configure_pinned_session());
        assert_eq!(chain.args.as_ref().unwrap().len(),9);
    }
    #[test]
    fn blackchpok_cabinet_unconfigured_never_launches() {
        let mut cabinet = BlackChpokReviewCabinet::default();
        cabinet.blackchpok_start(&egui::Context::default());
        assert!(cabinet.job.is_none() && cabinet.result.is_none());
        assert!(BlackChpokReviewCabinet::blackchpok_new(Some(Vec::new())).is_err());
        let cabinet=BlackChpokReviewCabinet::blackchpok_new(None).unwrap();
        assert!(cabinet.media_watch.is_none()&&cabinet.media_scan.is_none()&&!cabinet.media_pending);
    }
}
